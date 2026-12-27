//! Native Windows OLE Drag-Out (`DoDragDrop` + `CF_HDROP` `IDataObject`) allowing users
//! to drag selected files out of an open archive directly into Windows File Explorer or Desktop.
//! Staging files live in a private per-user temp directory and are cleaned up on drop completion
//! or next startup.

use std::path::PathBuf;

/// Starts a native Windows OLE `DoDragDrop` session for `staged_files` (typically extracted
/// on-demand into a private staging directory). Returns `Ok(true)` if the drop target accepted
/// the files (Copy/Move), `Ok(false)` if cancelled.
pub fn start_ole_file_drag(staged_files: Vec<PathBuf>) -> Result<bool, String> {
    if staged_files.is_empty() {
        return Ok(false);
    }

    #[cfg(not(windows))]
    {
        let _ = staged_files;
        return Err("OLE Drag-Out is only supported on Windows".to_string());
    }

    #[cfg(windows)]
    {
        win_ole::run_hdrop_drag(staged_files)
    }
}

#[cfg(windows)]
mod win_ole {
    use std::ffi::c_void;
    use std::path::PathBuf;
    use windows::Win32::Foundation::{
        BOOL, DATA_S_SAMEFORMATETC, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP,
        DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC, DV_E_TYMED, E_INVALIDARG, E_NOTIMPL,
        E_OUTOFMEMORY, E_POINTER, HGLOBAL, POINT, S_FALSE, S_OK,
    };
    use windows::Win32::System::Com::{
        DVASPECT_CONTENT, FORMATETC, IAdviseSink, IDataObject, IDataObject_Impl, IEnumFORMATETC,
        IEnumFORMATETC_Impl, IEnumSTATDATA, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
    };
    use windows::Win32::System::Memory::{
        GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock,
    };
    use windows::Win32::System::Ole::{
        CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, DoDragDrop, IDropSource,
        IDropSource_Impl, OleInitialize, OleUninitialize,
    };
    use windows::Win32::UI::Shell::DROPFILES;
    use windows_core::{Error as WinError, HRESULT, Result as WinResult, implement};

    const MK_LBUTTON: u32 = 0x0001;

    fn hdrop_formatetc() -> FORMATETC {
        FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        }
    }

    fn build_hdrop_global(paths: &[PathBuf]) -> WinResult<HGLOBAL> {
        let mut wide_list: Vec<u16> = Vec::new();
        for p in paths {
            let s = p.to_string_lossy();
            let clean = s.strip_prefix(r"\\?\").unwrap_or(&s);
            wide_list.extend(clean.encode_utf16());
            wide_list.push(0);
        }
        wide_list.push(0); // double NUL terminator

        let header_size = std::mem::size_of::<DROPFILES>();
        let total_bytes = header_size + wide_list.len() * std::mem::size_of::<u16>();

        let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes) }
            .map_err(|_| WinError::from(E_OUTOFMEMORY))?;
        let ptr = unsafe { GlobalLock(hmem) } as *mut u8;
        if ptr.is_null() {
            return Err(E_OUTOFMEMORY.into());
        }
        unsafe {
            let header = DROPFILES {
                pFiles: header_size as u32,
                pt: POINT { x: 0, y: 0 },
                fNC: BOOL(0),
                fWide: BOOL(1),
            };
            std::ptr::write_unaligned(ptr as *mut DROPFILES, header);
            std::ptr::copy_nonoverlapping(
                wide_list.as_ptr() as *const u8,
                ptr.add(header_size),
                wide_list.len() * std::mem::size_of::<u16>(),
            );
            let _ = GlobalUnlock(hmem);
        }
        Ok(hmem)
    }

    #[implement(IEnumFORMATETC)]
    struct SingleFormatEnum {
        done: std::sync::atomic::AtomicBool,
    }

    impl IEnumFORMATETC_Impl for SingleFormatEnum_Impl {
        fn Next(&self, celt: u32, rgelt: *mut FORMATETC, pceltfetched: *mut u32) -> HRESULT {
            if rgelt.is_null() {
                return E_POINTER;
            }
            if celt > 1 && pceltfetched.is_null() {
                return E_INVALIDARG;
            }
            if !pceltfetched.is_null() {
                unsafe {
                    *pceltfetched = 0;
                }
            }
            if celt == 0 {
                return S_OK;
            }
            let already = self.done.swap(true, std::sync::atomic::Ordering::AcqRel);
            if already {
                return S_FALSE;
            }
            unsafe {
                std::ptr::write(rgelt, hdrop_formatetc());
                if !pceltfetched.is_null() {
                    *pceltfetched = 1;
                }
            }
            if celt == 1 { S_OK } else { S_FALSE }
        }

        fn Skip(&self, celt: u32) -> WinResult<()> {
            if celt == 0 {
                return Ok(());
            }
            let was_done = self.done.swap(true, std::sync::atomic::Ordering::AcqRel);
            if !was_done && celt == 1 {
                Ok(())
            } else {
                Err(WinError::from_hresult(S_FALSE))
            }
        }

        fn Reset(&self) -> WinResult<()> {
            self.done.store(false, std::sync::atomic::Ordering::Release);
            Ok(())
        }

        fn Clone(&self) -> WinResult<IEnumFORMATETC> {
            Ok(SingleFormatEnum {
                done: std::sync::atomic::AtomicBool::new(
                    self.done.load(std::sync::atomic::Ordering::Acquire),
                ),
            }
            .into())
        }
    }

    #[implement(IDataObject)]
    struct FileDropDataObject {
        paths: Vec<PathBuf>,
    }

    impl IDataObject_Impl for FileDropDataObject_Impl {
        fn GetData(&self, pformatetcin: *const FORMATETC) -> WinResult<STGMEDIUM> {
            if pformatetcin.is_null() {
                return Err(E_POINTER.into());
            }
            let fmt = unsafe { *pformatetcin };
            if fmt.cfFormat != CF_HDROP.0 || fmt.dwAspect != DVASPECT_CONTENT.0 {
                return Err(DV_E_FORMATETC.into());
            }
            if (fmt.tymed & (TYMED_HGLOBAL.0 as u32)) == 0 {
                return Err(DV_E_TYMED.into());
            }
            let hglobal = build_hdrop_global(&self.paths)?;
            Ok(STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: hglobal },
                pUnkForRelease: std::mem::ManuallyDrop::new(None),
            })
        }

        fn GetDataHere(
            &self,
            _pformatetc: *const FORMATETC,
            _pmedium: *mut STGMEDIUM,
        ) -> WinResult<()> {
            Err(E_NOTIMPL.into())
        }

        fn QueryGetData(&self, pformatetc: *const FORMATETC) -> HRESULT {
            if pformatetc.is_null() {
                return E_POINTER;
            }
            let fmt = unsafe { *pformatetc };
            if fmt.cfFormat != CF_HDROP.0 || fmt.dwAspect != DVASPECT_CONTENT.0 {
                return DV_E_FORMATETC;
            }
            if (fmt.tymed & (TYMED_HGLOBAL.0 as u32)) == 0 {
                return DV_E_TYMED;
            }
            S_OK
        }

        fn GetCanonicalFormatEtc(
            &self,
            _pformatectin: *const FORMATETC,
            pformatetcout: *mut FORMATETC,
        ) -> HRESULT {
            if !pformatetcout.is_null() {
                unsafe {
                    (*pformatetcout).ptd = std::ptr::null_mut();
                }
            }
            DATA_S_SAMEFORMATETC
        }

        fn SetData(
            &self,
            _pformatetc: *const FORMATETC,
            _pmedium: *const STGMEDIUM,
            _frelease: BOOL,
        ) -> WinResult<()> {
            Err(E_NOTIMPL.into())
        }

        fn EnumFormatEtc(&self, dwdirection: u32) -> WinResult<IEnumFORMATETC> {
            // DATADIR_GET = 1
            if dwdirection != 1 {
                return Err(E_NOTIMPL.into());
            }
            Ok(SingleFormatEnum {
                done: std::sync::atomic::AtomicBool::new(false),
            }
            .into())
        }

        fn DAdvise(
            &self,
            _pformatetc: *const FORMATETC,
            _advf: u32,
            _padvsink: Option<&IAdviseSink>,
        ) -> WinResult<u32> {
            Err(E_NOTIMPL.into())
        }

        fn DUnadvise(&self, _dwconnection: u32) -> WinResult<()> {
            Err(E_NOTIMPL.into())
        }

        fn EnumDAdvise(&self) -> WinResult<IEnumSTATDATA> {
            Err(E_NOTIMPL.into())
        }
    }

    #[implement(IDropSource)]
    struct SimpleDropSource;

    impl IDropSource_Impl for SimpleDropSource_Impl {
        fn QueryContinueDrag(
            &self,
            fescapepressed: BOOL,
            grfkeystate: windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS,
        ) -> HRESULT {
            if fescapepressed.as_bool() {
                return DRAGDROP_S_CANCEL;
            }
            if (grfkeystate.0 & MK_LBUTTON) == 0 {
                return DRAGDROP_S_DROP;
            }
            S_OK
        }

        fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
            DRAGDROP_S_USEDEFAULTCURSORS
        }
    }

    pub fn run_hdrop_drag(paths: Vec<PathBuf>) -> Result<bool, String> {
        let ole_hr = unsafe { OleInitialize(Some(std::ptr::null::<c_void>())) };
        let ole_inited = ole_hr.is_ok();

        let data_obj: IDataObject = FileDropDataObject { paths }.into();
        let drop_src: IDropSource = SimpleDropSource.into();
        let mut effect = DROPEFFECT_NONE;

        let hr = unsafe { DoDragDrop(&data_obj, &drop_src, DROPEFFECT_COPY, &mut effect) };

        if ole_inited {
            unsafe { OleUninitialize() };
        }

        if hr == DRAGDROP_S_DROP && effect != DROPEFFECT_NONE {
            Ok(true)
        } else if hr == DRAGDROP_S_CANCEL || hr == DRAGDROP_S_DROP {
            Ok(false)
        } else {
            Err(format!("DoDragDrop failed: 0x{:08X}", hr.0 as u32))
        }
    }
}
