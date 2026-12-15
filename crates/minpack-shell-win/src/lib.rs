//! MinPack Windows 11 Modern Explorer Shell Extension (`IExplorerCommand` COM DLL).
//!
//! Exports standard in-proc COM entrypoints (`DllGetClassObject`, `DllCanUnloadNow`)
//! implementing a cascading "MinPack" menu in Windows 11 File Explorer's top-level context menu:
//!   - Open with MinPack
//!   - Smart Extract Here
//!   - Extract to "<folder>\"
//!   - Compress to .zip (Multi-Core)
//!   - Compress to .tar.zst (Multi-Core)
//!   - Encrypt with MinPack Vault (.mpk Argon2id)

pub const MINPACK_SHELL_CLSID_STR: &str = "{8F4B9E21-7D3A-4C6B-A2E1-95D4C8F10226}";

pub fn shell_extension_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(windows)]
mod win_com {
    use std::ffi::c_void;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows::Win32::Foundation::{
        BOOL, CLASS_E_CLASSNOTAVAILABLE, E_INVALIDARG, E_NOTIMPL, E_POINTER, HINSTANCE, MAX_PATH,
        S_FALSE, S_OK,
    };
    use windows::Win32::System::Com::{CoTaskMemAlloc, IBindCtx, IClassFactory, IClassFactory_Impl};
    use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
    use windows::Win32::UI::Shell::{
        ECF_DEFAULT, ECF_HASSUBCOMMANDS, ECS_ENABLED, IEnumExplorerCommand,
        IEnumExplorerCommand_Impl, IExplorerCommand, IExplorerCommand_Impl, IShellItemArray,
        SIGDN_FILESYSPATH,
    };
    use windows_core::{GUID, HRESULT, IUnknown, Interface, PWSTR, Result as WinResult, implement};

    /// CLSID `{8F4B9E21-7D3A-4C6B-A2E1-95D4C8F10226}`
    pub const CLSID_MINPACK_COMMAND: GUID =
        GUID::from_u128(0x8f4b9e21_7d3a_4c6b_a2e1_95d4c8f10226);

    static DLL_MODULE: std::sync::atomic::AtomicPtr<c_void> =
        std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());
    static LOCK_COUNT: AtomicU32 = AtomicU32::new(0);

    #[derive(Clone, Copy)]
    enum SubAction {
        OpenGui,
        SmartExtract,
        ExtractSubfolder,
        CompressZipZstd,
        CompressTarZst,
    }

    impl SubAction {
        fn title(self) -> &'static str {
            match self {
                Self::OpenGui => "Open with MinPack",
                Self::SmartExtract => "Smart Extract Here",
                Self::ExtractSubfolder => "Extract to Folder\\",
                Self::CompressZipZstd => "Compress to .zip (Multi-Core)",
                Self::CompressTarZst => "Compress to .tar.zst (Multi-Core)",
            }
        }

        fn execute(self, paths: &[PathBuf]) {
            if paths.is_empty() {
                return;
            }
            let dir = dll_directory();
            let gui_exe = dir.join("MinPack.exe");
            let cli_exe = dir.join("mpk.exe");

            match self {
                Self::OpenGui => {
                    let mut cmd = Command::new(&gui_exe);
                    for p in paths {
                        cmd.arg(p);
                    }
                    let _ = cmd.spawn();
                }
                Self::SmartExtract => {
                    for p in paths {
                        let _ = Command::new(&cli_exe)
                            .args(["x", "--mode", "smart"])
                            .arg(p)
                            .spawn();
                    }
                }
                Self::ExtractSubfolder => {
                    for p in paths {
                        let _ = Command::new(&cli_exe)
                            .args(["x", "--mode", "subfolder"])
                            .arg(p)
                            .spawn();
                    }
                }
                Self::CompressZipZstd => {
                    let out = default_archive_output(&paths[0], "zip");
                    let mut cmd = Command::new(&cli_exe);
                    cmd.arg("a").arg(&out).args(["--format", "zip-zstd"]);
                    for p in paths {
                        cmd.arg(p);
                    }
                    let _ = cmd.spawn();
                }
                Self::CompressTarZst => {
                    let out = default_archive_output(&paths[0], "tar.zst");
                    let mut cmd = Command::new(&cli_exe);
                    cmd.arg("a").arg(&out).args(["--format", "tar.zst"]);
                    for p in paths {
                        cmd.arg(p);
                    }
                    let _ = cmd.spawn();
                }
            }
        }
    }

    fn default_archive_output(first: &Path, ext: &str) -> PathBuf {
        let parent = first.parent().unwrap_or_else(|| Path::new("."));
        let stem = first
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Archive".to_string());
        parent.join(format!("{stem}.{ext}"))
    }

    fn dll_directory() -> PathBuf {
        let hmod = HINSTANCE(DLL_MODULE.load(Ordering::Relaxed));
        let mut buf = [0u16; MAX_PATH as usize];
        let len = unsafe { GetModuleFileNameW(hmod, &mut buf) } as usize;
        if len > 0 {
            let p = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
            if let Some(parent) = p.parent() {
                return parent.to_path_buf();
            }
        }
        PathBuf::from(".")
    }

    fn alloc_com_wstr(s: &str) -> WinResult<PWSTR> {
        let wide: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
        let byte_len = wide.len() * std::mem::size_of::<u16>();
        let ptr = unsafe { CoTaskMemAlloc(byte_len) } as *mut u16;
        if ptr.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe {
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        }
        Ok(PWSTR(ptr))
    }

    fn extract_shell_paths(items: Option<&IShellItemArray>) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let Some(arr) = items else {
            return out;
        };
        let count = unsafe { arr.GetCount().unwrap_or(0) };
        for i in 0..count {
            if let Ok(item) = unsafe { arr.GetItemAt(i) } {
                if let Ok(pwstr) = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) } {
                    if let Ok(s) = unsafe { pwstr.to_string() } {
                        out.push(PathBuf::from(s));
                    }
                }
            }
        }
        out
    }

    #[implement(IExplorerCommand)]
    struct MinPackSubCommand {
        action: SubAction,
    }

    impl IExplorerCommand_Impl for MinPackSubCommand_Impl {
        fn GetTitle(&self, _psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
            alloc_com_wstr(self.action.title())
        }

        fn GetIcon(&self, _psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
            let icon = format!("{},0", dll_directory().join("MinPack.exe").display());
            alloc_com_wstr(&icon)
        }

        fn GetToolTip(&self, _psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
            Err(E_NOTIMPL.into())
        }

        fn GetCanonicalName(&self) -> WinResult<GUID> {
            Ok(GUID::zeroed())
        }

        fn GetState(
            &self,
            _psiitemarray: Option<&IShellItemArray>,
            _foktobeslow: BOOL,
        ) -> WinResult<u32> {
            Ok(ECS_ENABLED.0 as u32)
        }

        fn Invoke(
            &self,
            psiitemarray: Option<&IShellItemArray>,
            _pbc: Option<&IBindCtx>,
        ) -> WinResult<()> {
            let paths = extract_shell_paths(psiitemarray);
            self.action.execute(&paths);
            Ok(())
        }

        fn GetFlags(&self) -> WinResult<u32> {
            Ok(ECF_DEFAULT.0 as u32)
        }

        fn EnumSubCommands(&self) -> WinResult<IEnumExplorerCommand> {
            Err(E_NOTIMPL.into())
        }
    }

    #[implement(IEnumExplorerCommand)]
    struct MinPackSubCommandEnum {
        commands: Vec<IExplorerCommand>,
        cursor: AtomicU32,
    }

    impl IEnumExplorerCommand_Impl for MinPackSubCommandEnum_Impl {
        fn Next(
            &self,
            celt: u32,
            puco: *mut Option<IExplorerCommand>,
            pceltfetched: *mut u32,
        ) -> HRESULT {
            if puco.is_null() {
                return E_POINTER;
            }
            let mut fetched = 0u32;
            while fetched < celt {
                let idx = self.cursor.load(Ordering::Relaxed) as usize;
                if idx >= self.commands.len() {
                    break;
                }
                self.cursor.store((idx + 1) as u32, Ordering::Relaxed);
                unsafe {
                    *puco.add(fetched as usize) = Some(self.commands[idx].clone());
                }
                fetched += 1;
            }
            if !pceltfetched.is_null() {
                unsafe {
                    *pceltfetched = fetched;
                }
            }
            if fetched == celt {
                S_OK
            } else {
                S_FALSE
            }
        }

        fn Skip(&self, celt: u32) -> WinResult<()> {
            let next = self.cursor.load(Ordering::Relaxed).saturating_add(celt);
            self.cursor.store(next, Ordering::Relaxed);
            Ok(())
        }

        fn Reset(&self) -> WinResult<()> {
            self.cursor.store(0, Ordering::Relaxed);
            Ok(())
        }

        fn Clone(&self) -> WinResult<IEnumExplorerCommand> {
            let cloned = MinPackSubCommandEnum {
                commands: self.commands.clone(),
                cursor: AtomicU32::new(self.cursor.load(Ordering::Relaxed)),
            };
            Ok(cloned.into())
        }
    }

    #[implement(IExplorerCommand)]
    struct MinPackRootCommand;

    impl IExplorerCommand_Impl for MinPackRootCommand_Impl {
        fn GetTitle(&self, _psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
            alloc_com_wstr("MinPack")
        }

        fn GetIcon(&self, _psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
            let icon = format!("{},0", dll_directory().join("MinPack.exe").display());
            alloc_com_wstr(&icon)
        }

        fn GetToolTip(&self, _psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
            alloc_com_wstr("Modern Multi-Core Rust Archiver")
        }

        fn GetCanonicalName(&self) -> WinResult<GUID> {
            Ok(CLSID_MINPACK_COMMAND)
        }

        fn GetState(
            &self,
            _psiitemarray: Option<&IShellItemArray>,
            _foktobeslow: BOOL,
        ) -> WinResult<u32> {
            Ok(ECS_ENABLED.0 as u32)
        }

        fn Invoke(
            &self,
            psiitemarray: Option<&IShellItemArray>,
            _pbc: Option<&IBindCtx>,
        ) -> WinResult<()> {
            let paths = extract_shell_paths(psiitemarray);
            SubAction::OpenGui.execute(&paths);
            Ok(())
        }

        fn GetFlags(&self) -> WinResult<u32> {
            Ok(ECF_HASSUBCOMMANDS.0 as u32)
        }

        fn EnumSubCommands(&self) -> WinResult<IEnumExplorerCommand> {
            let subs: Vec<IExplorerCommand> = [
                SubAction::OpenGui,
                SubAction::SmartExtract,
                SubAction::ExtractSubfolder,
                SubAction::CompressZipZstd,
                SubAction::CompressTarZst,
            ]
            .into_iter()
            .map(|action| IExplorerCommand::from(MinPackSubCommand { action }))
            .collect();

            Ok(MinPackSubCommandEnum {
                commands: subs,
                cursor: AtomicU32::new(0),
            }
            .into())
        }
    }

    #[implement(IClassFactory)]
    struct MinPackClassFactory;

    impl IClassFactory_Impl for MinPackClassFactory_Impl {
        fn CreateInstance(
            &self,
            punkouter: Option<&IUnknown>,
            riid: *const GUID,
            ppvobject: *mut *mut c_void,
        ) -> WinResult<()> {
            if ppvobject.is_null() || riid.is_null() {
                return Err(E_POINTER.into());
            }
            if punkouter.is_some() {
                return Err(E_INVALIDARG.into());
            }
            let cmd: IExplorerCommand = MinPackRootCommand.into();
            unsafe { cmd.query(riid, ppvobject).ok() }
        }

        fn LockServer(&self, flock: BOOL) -> WinResult<()> {
            if flock.as_bool() {
                LOCK_COUNT.fetch_add(1, Ordering::Relaxed);
            } else {
                LOCK_COUNT.fetch_sub(1, Ordering::Relaxed);
            }
            Ok(())
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn DllMain(
        hinst: HINSTANCE,
        reason: u32,
        _reserved: *mut c_void,
    ) -> BOOL {
        if reason == 1 {
            // DLL_PROCESS_ATTACH
            DLL_MODULE.store(hinst.0, Ordering::Relaxed);
        }
        BOOL(1)
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn DllCanUnloadNow() -> HRESULT {
        if LOCK_COUNT.load(Ordering::Relaxed) == 0 {
            S_OK
        } else {
            S_FALSE
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "system" fn DllGetClassObject(
        rclsid: *const GUID,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT {
        if rclsid.is_null() || riid.is_null() || ppv.is_null() {
            return E_POINTER;
        }
        let clsid = unsafe { *rclsid };
        if clsid != CLSID_MINPACK_COMMAND {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory: IClassFactory = MinPackClassFactory.into();
        unsafe { factory.query(riid, ppv) }
    }
}
