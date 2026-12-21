//! MinPack Windows 11 Modern Explorer Shell Extension (`IExplorerCommand` COM DLL).
//!
//! Exports standard in-proc COM entrypoints (`DllGetClassObject`, `DllCanUnloadNow`)
//! implementing a context-aware, bilingual (VI/EN) cascading "MinPack" menu in
//! Windows 11 File Explorer's top-level context menu:
//!   - Open with MinPack (archives & directory background)
//!   - Smart Extract Here (archives only)
//!   - Extract to "<stem>\" (archives only)
//!   - Fix Vietnamese / Legacy UTF-8 ZIP (`.zip` only)
//!   - Test Archive Integrity (archives only)
//!   - Compress to .zip (Standard Deflate)
//!   - Compress to .zip (Zstd Multi-Core)
//!   - Compress to .7z (LZMA2 Solid)
//!   - Compress to .tar.zst (Multi-Core)
//!   - Encrypt with MinPack Vault (.mpk Argon2id)

use std::path::{Path, PathBuf};

pub const MINPACK_SHELL_CLSID_STR: &str = "{8F4B9E21-7D3A-4C6B-A2E1-95D4C8F10226}";

pub fn shell_extension_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiLang {
    En,
    Vi,
}

/// Fast zero-dependency extractor for `"language": "vi" | "en"` from `settings.json`.
pub fn parse_settings_language_json(raw: &str) -> Option<UiLang> {
    let idx = raw.find("\"language\"")?;
    let rest = &raw[idx + "\"language\"".len()..];
    let colon = rest.find(':')?;
    let after_colon = rest[colon + 1..].trim_start();
    if after_colon.starts_with("\"vi\"") || after_colon.starts_with("\"VI\"") {
        Some(UiLang::Vi)
    } else if after_colon.starts_with("\"en\"") || after_colon.starts_with("\"EN\"") {
        Some(UiLang::En)
    } else {
        None
    }
}

/// Returns true if `path` looks like a supported MinPack archive (including multi-volume `.001`/`.part1.rar`).
pub fn is_supported_archive_path(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    for compound in [
        ".tar.gz", ".tar.zst", ".tar.xz", ".tar.bz2", ".zip.001", ".7z.001", ".mpk.001",
    ] {
        if lower.ends_with(compound) {
            return true;
        }
    }
    if lower.ends_with(".rar") {
        return true;
    }
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let ext_lower = ext.to_ascii_lowercase();
    matches!(
        ext_lower.as_str(),
        "mpk"
            | "zip"
            | "7z"
            | "rar"
            | "tar"
            | "tgz"
            | "tzst"
            | "txz"
            | "tbz"
            | "tbz2"
            | "gz"
            | "zst"
            | "xz"
            | "bz2"
            | "iso"
    )
}

pub fn is_zip_path(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".zip") || lower.ends_with(".zip.001")
}

/// Extracts a clean display stem for `"Extract to <stem>\"` (strips compound extensions & caps width).
pub fn archive_stem_display(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Archive".to_string());
    let lower = name.to_ascii_lowercase();

    let mut stem = name.clone();
    for compound in [
        ".tar.gz", ".tar.zst", ".tar.xz", ".tar.bz2", ".zip.001", ".7z.001", ".mpk.001",
    ] {
        if lower.ends_with(compound) && name.len() > compound.len() {
            stem = name[..name.len() - compound.len()].to_string();
            break;
        }
    }

    if stem == name {
        // Strip `.partNN.rar`
        if lower.ends_with(".rar") {
            let without_rar = &name[..name.len() - 4];
            let without_rar_lower = without_rar.to_ascii_lowercase();
            if let Some(part_pos) = without_rar_lower.rfind(".part") {
                let digits = &without_rar[part_pos + 5..];
                if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
                    stem = without_rar[..part_pos].to_string();
                } else {
                    stem = without_rar.to_string();
                }
            } else {
                stem = without_rar.to_string();
            }
        } else if let Some(s) = path.file_stem() {
            stem = s.to_string_lossy().into_owned();
        }
    }

    let trimmed = stem.trim();
    let cleaned = if trimmed.is_empty() {
        "Archive"
    } else {
        trimmed
    };
    let chars: Vec<char> = cleaned.chars().collect();
    if chars.len() > 36 {
        let prefix: String = chars[..35].iter().collect();
        format!("{prefix}…")
    } else {
        cleaned.to_string()
    }
}

/// Computes a collision-free output archive path that never overwrites an existing file
/// or truncates one of the input paths (handles multi-selection, folders with dots, and drive roots).
pub fn default_archive_output(paths: &[PathBuf], ext: &str) -> PathBuf {
    let Some(first) = paths.first() else {
        return PathBuf::from(format!("Archive.{ext}"));
    };

    let parent = first
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(first);

    let base_name = if paths.len() > 1 {
        parent
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Archive".to_string())
    } else if first.is_dir() {
        first
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Archive".to_string())
    } else {
        first
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Archive".to_string())
    };

    let collides_with_input = |candidate: &Path| -> bool {
        let cand_lower = candidate.to_string_lossy().to_ascii_lowercase();
        paths
            .iter()
            .any(|p| p.to_string_lossy().to_ascii_lowercase() == cand_lower)
    };

    let first_candidate = parent.join(format!("{base_name}.{ext}"));
    if !first_candidate.exists() && !collides_with_input(&first_candidate) {
        return first_candidate;
    }

    for n in 2u32..=9999 {
        let candidate = parent.join(format!("{base_name} ({n}).{ext}"));
        if !candidate.exists() && !collides_with_input(&candidate) {
            return candidate;
        }
    }
    parent.join(format!("{base_name} (new).{ext}"))
}

#[cfg(windows)]
mod win_com {
    use super::{
        UiLang, archive_stem_display, default_archive_output, is_supported_archive_path,
        is_zip_path, parse_settings_language_json,
    };
    use std::ffi::c_void;
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
    use windows::Win32::Foundation::{
        BOOL, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_INVALIDARG, E_NOTIMPL,
        E_OUTOFMEMORY, E_POINTER, HINSTANCE, HMODULE, MAX_PATH, S_FALSE, S_OK,
    };
    use windows::Win32::Globalization::GetUserDefaultUILanguage;
    use windows::Win32::System::Com::{
        CoTaskMemAlloc, CoTaskMemFree, IBindCtx, IClassFactory, IClassFactory_Impl,
    };
    use windows::Win32::System::LibraryLoader::{DisableThreadLibraryCalls, GetModuleFileNameW};
    use windows::Win32::UI::Shell::{
        ECF_DEFAULT, ECF_HASSUBCOMMANDS, ECS_ENABLED, ECS_HIDDEN, IEnumExplorerCommand,
        IEnumExplorerCommand_Impl, IExplorerCommand, IExplorerCommand_Impl, IShellItemArray,
        SIGDN_FILESYSPATH,
    };
    use windows_core::{
        Error as WinError, GUID, HRESULT, IUnknown, Interface, PWSTR, Result as WinResult,
        implement,
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// Root CLSID `{8F4B9E21-7D3A-4C6B-A2E1-95D4C8F10226}`
    pub const CLSID_MINPACK_COMMAND: GUID = GUID::from_u128(0x8f4b9e21_7d3a_4c6b_a2e1_95d4c8f10226);

    static DLL_MODULE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    static LOCK_COUNT: AtomicU32 = AtomicU32::new(0);
    static ACTIVE_OBJECTS: AtomicU32 = AtomicU32::new(0);

    /// Tracks live COM object instances so `DllCanUnloadNow` never unloads the DLL while
    /// Explorer still holds a vtable pointer into this module (prevents UAF crashes).
    struct ActiveObjectGuard;

    impl ActiveObjectGuard {
        fn new() -> Self {
            ACTIVE_OBJECTS.fetch_add(1, Ordering::AcqRel);
            Self
        }
    }

    impl Drop for ActiveObjectGuard {
        fn drop(&mut self) {
            let _ = ACTIVE_OBJECTS
                .try_update(Ordering::AcqRel, Ordering::Acquire, |c| c.checked_sub(1));
        }
    }

    /// RAII guard ensuring `CoTaskMemFree` is always called on shell-allocated `PWSTR`.
    struct CoTaskMemStr(PWSTR);

    impl Drop for CoTaskMemStr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CoTaskMemFree(Some(self.0.0 as *const c_void));
                }
            }
        }
    }

    fn detect_ui_lang() -> UiLang {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let settings_path = PathBuf::from(appdata).join("MinPack").join("settings.json");
            if let Ok(raw) = std::fs::read_to_string(settings_path)
                && let Some(lang) = parse_settings_language_json(&raw)
            {
                return lang;
            }
        }
        let lang_id = unsafe { GetUserDefaultUILanguage() };
        // Primary language ID 0x2A == LANG_VIETNAMESE
        if (lang_id & 0x03FF) == 0x2A {
            UiLang::Vi
        } else {
            UiLang::En
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum SubAction {
        OpenGui,
        SmartExtract,
        ExtractSubfolder,
        FixUtf8Zip,
        TestArchive,
        CompressZipDeflate,
        CompressZipZstd,
        Compress7z,
        CompressTarZst,
        EncryptMpkVault,
    }

    impl SubAction {
        const ALL: [Self; 10] = [
            Self::OpenGui,
            Self::SmartExtract,
            Self::ExtractSubfolder,
            Self::FixUtf8Zip,
            Self::TestArchive,
            Self::CompressZipDeflate,
            Self::CompressZipZstd,
            Self::Compress7z,
            Self::CompressTarZst,
            Self::EncryptMpkVault,
        ];

        fn canonical_guid(self) -> GUID {
            match self {
                Self::OpenGui => GUID::from_u128(0x8f4b9e21_7d3a_4c6b_a2e1_95d4c8f10227),
                Self::SmartExtract => GUID::from_u128(0x8f4b9e21_7d3a_4c6b_a2e1_95d4c8f10228),
                Self::ExtractSubfolder => GUID::from_u128(0x8f4b9e21_7d3a_4c6b_a2e1_95d4c8f10229),
                Self::FixUtf8Zip => GUID::from_u128(0x8f4b9e21_7d3a_4c6b_a2e1_95d4c8f1022a),
                Self::TestArchive => GUID::from_u128(0x8f4b9e21_7d3a_4c6b_a2e1_95d4c8f1022b),
                Self::CompressZipDeflate => GUID::from_u128(0x8f4b9e21_7d3a_4c6b_a2e1_95d4c8f1022c),
                Self::CompressZipZstd => GUID::from_u128(0x8f4b9e21_7d3a_4c6b_a2e1_95d4c8f1022d),
                Self::Compress7z => GUID::from_u128(0x8f4b9e21_7d3a_4c6b_a2e1_95d4c8f1022e),
                Self::CompressTarZst => GUID::from_u128(0x8f4b9e21_7d3a_4c6b_a2e1_95d4c8f1022f),
                Self::EncryptMpkVault => GUID::from_u128(0x8f4b9e21_7d3a_4c6b_a2e1_95d4c8f10230),
            }
        }

        fn state_for(self, paths: &[PathBuf]) -> u32 {
            let has_archive = paths.iter().any(|p| is_supported_archive_path(p));
            let has_zip = paths.iter().any(|p| is_zip_path(p));
            let visible = match self {
                Self::OpenGui => paths.is_empty() || has_archive,
                Self::SmartExtract | Self::ExtractSubfolder | Self::TestArchive => has_archive,
                Self::FixUtf8Zip => has_zip,
                Self::CompressZipDeflate
                | Self::CompressZipZstd
                | Self::Compress7z
                | Self::CompressTarZst
                | Self::EncryptMpkVault => !paths.is_empty(),
            };
            if visible {
                ECS_ENABLED.0 as u32
            } else {
                ECS_HIDDEN.0 as u32
            }
        }

        fn title(self, paths: &[PathBuf], lang: UiLang) -> String {
            let vi = lang == UiLang::Vi;
            match self {
                Self::OpenGui => {
                    if paths.is_empty() {
                        if vi { "Mở MinPack" } else { "Open MinPack" }.to_string()
                    } else if vi {
                        "Mở bằng MinPack".to_string()
                    } else {
                        "Open with MinPack".to_string()
                    }
                }
                Self::SmartExtract => if vi {
                    "Giải nén thông minh tại đây"
                } else {
                    "Smart Extract Here"
                }
                .to_string(),
                Self::ExtractSubfolder => {
                    let archives: Vec<&PathBuf> = paths
                        .iter()
                        .filter(|p| is_supported_archive_path(p))
                        .collect();
                    if archives.len() == 1 {
                        let stem = archive_stem_display(archives[0]);
                        if vi {
                            format!("Giải nén vào \"{stem}\\\"")
                        } else {
                            format!("Extract to \"{stem}\\\"")
                        }
                    } else if vi {
                        "Giải nén mỗi tệp vào thư mục riêng\\".to_string()
                    } else {
                        "Extract each to separate folder\\".to_string()
                    }
                }
                Self::FixUtf8Zip => if vi {
                    "Sửa lỗi font Tiếng Việt / UTF-8 (.zip)"
                } else {
                    "Fix Legacy / Vietnamese UTF-8 (.zip)"
                }
                .to_string(),
                Self::TestArchive => if vi {
                    "Kiểm tra toàn vẹn kho nén"
                } else {
                    "Test Archive Integrity"
                }
                .to_string(),
                Self::CompressZipDeflate => if vi {
                    "Nén sang .zip (Chuẩn tương thích)"
                } else {
                    "Compress to .zip (Standard)"
                }
                .to_string(),
                Self::CompressZipZstd => if vi {
                    "Nén sang .zip (Zstd siêu nhanh)"
                } else {
                    "Compress to .zip (Zstd Multi-Core)"
                }
                .to_string(),
                Self::Compress7z => if vi {
                    "Nén sang .7z (LZMA2 siêu gọn)"
                } else {
                    "Compress to .7z (LZMA2 Solid)"
                }
                .to_string(),
                Self::CompressTarZst => if vi {
                    "Nén sang .tar.zst (Đa nhân)"
                } else {
                    "Compress to .tar.zst (Multi-Core)"
                }
                .to_string(),
                Self::EncryptMpkVault => if vi {
                    "Mã hóa Két sắt MinPack (.mpk Argon2id)..."
                } else {
                    "Encrypt with MinPack Vault (.mpk Argon2id)..."
                }
                .to_string(),
            }
        }

        fn execute(self, paths: &[PathBuf]) {
            let Some(dir) = dll_directory() else {
                return;
            };
            let gui_exe = dir.join("MinPack.exe");
            let cli_exe = dir.join("mpk.exe");

            let archives: Vec<&PathBuf> = paths
                .iter()
                .filter(|p| is_supported_archive_path(p))
                .collect();
            let zips: Vec<&PathBuf> = paths.iter().filter(|p| is_zip_path(p)).collect();

            match self {
                Self::OpenGui => {
                    if !gui_exe.is_file() {
                        return;
                    }
                    let mut cmd = Command::new(&gui_exe);
                    for p in &archives {
                        cmd.arg(p);
                    }
                    let _ = cmd.spawn();
                }
                Self::SmartExtract => {
                    if archives.is_empty() {
                        return;
                    }
                    if gui_exe.is_file() {
                        let mut cmd = Command::new(&gui_exe);
                        cmd.args(["--action", "smart-extract"]);
                        for p in &archives {
                            cmd.arg(p);
                        }
                        let _ = cmd.spawn();
                    } else if cli_exe.is_file() {
                        for p in &archives {
                            let _ = Command::new(&cli_exe)
                                .creation_flags(CREATE_NO_WINDOW)
                                .args(["x", "--mode", "smart"])
                                .arg(p)
                                .spawn();
                        }
                    }
                }
                Self::ExtractSubfolder => {
                    if archives.is_empty() {
                        return;
                    }
                    if gui_exe.is_file() {
                        let mut cmd = Command::new(&gui_exe);
                        cmd.args(["--action", "extract-subfolder"]);
                        for p in &archives {
                            cmd.arg(p);
                        }
                        let _ = cmd.spawn();
                    } else if cli_exe.is_file() {
                        for p in &archives {
                            let _ = Command::new(&cli_exe)
                                .creation_flags(CREATE_NO_WINDOW)
                                .args(["x", "--mode", "subfolder"])
                                .arg(p)
                                .spawn();
                        }
                    }
                }
                Self::FixUtf8Zip => {
                    if zips.is_empty() {
                        return;
                    }
                    if gui_exe.is_file() {
                        let mut cmd = Command::new(&gui_exe);
                        cmd.args(["--action", "fix-utf8"]);
                        for p in &zips {
                            cmd.arg(p);
                        }
                        let _ = cmd.spawn();
                    } else if cli_exe.is_file() {
                        for p in &zips {
                            let _ = Command::new(&cli_exe)
                                .creation_flags(CREATE_NO_WINDOW)
                                .arg("fix-utf8")
                                .arg(p)
                                .spawn();
                        }
                    }
                }
                Self::TestArchive => {
                    if archives.is_empty() || !gui_exe.is_file() {
                        return;
                    }
                    let mut cmd = Command::new(&gui_exe);
                    cmd.args(["--action", "verify"]);
                    for p in &archives {
                        cmd.arg(p);
                    }
                    let _ = cmd.spawn();
                }
                Self::CompressZipDeflate => {
                    if paths.is_empty() {
                        return;
                    }
                    let out = default_archive_output(paths, "zip");
                    spawn_compress(&gui_exe, &cli_exe, "compress-zip", "zip", &out, paths);
                }
                Self::CompressZipZstd => {
                    if paths.is_empty() {
                        return;
                    }
                    let out = default_archive_output(paths, "zip");
                    spawn_compress(
                        &gui_exe,
                        &cli_exe,
                        "compress-zip-zstd",
                        "zip-zstd",
                        &out,
                        paths,
                    );
                }
                Self::Compress7z => {
                    if paths.is_empty() {
                        return;
                    }
                    let out = default_archive_output(paths, "7z");
                    spawn_compress(&gui_exe, &cli_exe, "compress-7z", "7z", &out, paths);
                }
                Self::CompressTarZst => {
                    if paths.is_empty() {
                        return;
                    }
                    let out = default_archive_output(paths, "tar.zst");
                    spawn_compress(
                        &gui_exe,
                        &cli_exe,
                        "compress-tar-zst",
                        "tar.zst",
                        &out,
                        paths,
                    );
                }
                Self::EncryptMpkVault => {
                    if paths.is_empty() || !gui_exe.is_file() {
                        return;
                    }
                    let mut cmd = Command::new(&gui_exe);
                    cmd.args(["--action", "create-vault"]);
                    for p in paths {
                        cmd.arg(p);
                    }
                    let _ = cmd.spawn();
                }
            }
        }
    }

    fn spawn_compress(
        gui_exe: &PathBuf,
        cli_exe: &PathBuf,
        gui_action: &str,
        cli_format: &str,
        out: &PathBuf,
        paths: &[PathBuf],
    ) {
        if gui_exe.is_file() {
            let mut cmd = Command::new(gui_exe);
            cmd.args(["--action", gui_action]).arg("--out").arg(out);
            for p in paths {
                cmd.arg(p);
            }
            let _ = cmd.spawn();
        } else if cli_exe.is_file() {
            let mut cmd = Command::new(cli_exe);
            cmd.creation_flags(CREATE_NO_WINDOW)
                .arg("a")
                .arg(out)
                .args(["--format", cli_format]);
            for p in paths {
                cmd.arg(p);
            }
            let _ = cmd.spawn();
        }
    }

    /// Resolves the directory containing this DLL using a dynamically growing buffer (supports >MAX_PATH).
    /// Returns `None` if `DLL_MODULE` is null or lookup fails — never falls back to `"."`.
    fn dll_directory() -> Option<PathBuf> {
        let ptr = DLL_MODULE.load(Ordering::Acquire);
        if ptr.is_null() {
            return None;
        }
        let hmod = HMODULE(ptr);
        let mut cap = MAX_PATH as usize;
        loop {
            let mut buf = vec![0u16; cap];
            let len = unsafe { GetModuleFileNameW(hmod, &mut buf) } as usize;
            if len == 0 {
                return None;
            }
            if len < cap {
                let p = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
                return p.parent().map(|d| d.to_path_buf());
            }
            if cap >= 32_768 {
                return None;
            }
            cap = (cap * 2).min(32_768);
        }
    }

    fn alloc_com_wstr(s: &str) -> WinResult<PWSTR> {
        let wide: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
        let byte_len = wide.len().saturating_mul(std::mem::size_of::<u16>());
        let ptr = unsafe { CoTaskMemAlloc(byte_len) } as *mut u16;
        if ptr.is_null() {
            return Err(E_OUTOFMEMORY.into());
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
            if let Ok(item) = unsafe { arr.GetItemAt(i) }
                && let Ok(pwstr) = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }
            {
                let guard = CoTaskMemStr(pwstr);
                if let Ok(s) = unsafe { guard.0.to_string() }
                    && !s.is_empty()
                {
                    out.push(PathBuf::from(s));
                }
            }
        }
        out
    }

    fn icon_resource_string() -> WinResult<PWSTR> {
        let dir = dll_directory().ok_or_else(|| WinError::from(E_NOTIMPL))?;
        let icon = format!("{},0", dir.join("MinPack.exe").display());
        alloc_com_wstr(&icon)
    }

    #[implement(IExplorerCommand)]
    struct MinPackSubCommand {
        action: SubAction,
        _guard: ActiveObjectGuard,
    }

    impl IExplorerCommand_Impl for MinPackSubCommand_Impl {
        fn GetTitle(&self, psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
            let paths = extract_shell_paths(psiitemarray);
            let title = self.action.title(&paths, detect_ui_lang());
            alloc_com_wstr(&title)
        }

        fn GetIcon(&self, _psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
            icon_resource_string()
        }

        fn GetToolTip(&self, _psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
            Err(E_NOTIMPL.into())
        }

        fn GetCanonicalName(&self) -> WinResult<GUID> {
            Ok(self.action.canonical_guid())
        }

        fn GetState(
            &self,
            psiitemarray: Option<&IShellItemArray>,
            _foktobeslow: BOOL,
        ) -> WinResult<u32> {
            let paths = extract_shell_paths(psiitemarray);
            Ok(self.action.state_for(&paths))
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
        _guard: ActiveObjectGuard,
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
            if celt > 1 && pceltfetched.is_null() {
                return E_INVALIDARG;
            }
            if !pceltfetched.is_null() {
                unsafe {
                    *pceltfetched = 0;
                }
            }
            let total = self.commands.len() as u32;
            let mut fetched = 0u32;
            while fetched < celt {
                let prev = self
                    .cursor
                    .try_update(Ordering::AcqRel, Ordering::Acquire, |cur| {
                        if cur < total { Some(cur + 1) } else { None }
                    });
                let Ok(idx) = prev else {
                    break;
                };
                // CRITICAL: `puco` points to uninitialized caller memory — MUST use ptr::write,
                // never `*puco.add(...) = ...` (which would drop uninitialized garbage!).
                unsafe {
                    std::ptr::write(
                        puco.add(fetched as usize),
                        Some(self.commands[idx as usize].clone()),
                    );
                }
                fetched += 1;
            }
            if !pceltfetched.is_null() {
                unsafe {
                    *pceltfetched = fetched;
                }
            }
            if fetched == celt { S_OK } else { S_FALSE }
        }

        fn Skip(&self, celt: u32) -> WinResult<()> {
            let total = self.commands.len() as u32;
            let mut skipped_all = true;
            let _ = self
                .cursor
                .try_update(Ordering::AcqRel, Ordering::Acquire, |cur| {
                    let target = cur.saturating_add(celt);
                    if target > total {
                        skipped_all = false;
                        Some(total)
                    } else {
                        skipped_all = true;
                        Some(target)
                    }
                });
            if skipped_all {
                Ok(())
            } else {
                Err(WinError::from_hresult(S_FALSE))
            }
        }

        fn Reset(&self) -> WinResult<()> {
            self.cursor.store(0, Ordering::Release);
            Ok(())
        }

        fn Clone(&self) -> WinResult<IEnumExplorerCommand> {
            let cloned = MinPackSubCommandEnum {
                commands: self.commands.clone(),
                cursor: AtomicU32::new(self.cursor.load(Ordering::Acquire)),
                _guard: ActiveObjectGuard::new(),
            };
            Ok(cloned.into())
        }
    }

    #[implement(IExplorerCommand)]
    struct MinPackRootCommand {
        _guard: ActiveObjectGuard,
    }

    impl IExplorerCommand_Impl for MinPackRootCommand_Impl {
        fn GetTitle(&self, _psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
            alloc_com_wstr("MinPack")
        }

        fn GetIcon(&self, _psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
            icon_resource_string()
        }

        fn GetToolTip(&self, _psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
            let tip = match detect_ui_lang() {
                UiLang::Vi => "Trình nén & bảo mật Rust đa nhân hiện đại",
                UiLang::En => "Modern Multi-Core Rust Archiver",
            };
            alloc_com_wstr(tip)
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
            let subs: Vec<IExplorerCommand> = SubAction::ALL
                .into_iter()
                .map(|action| {
                    IExplorerCommand::from(MinPackSubCommand {
                        action,
                        _guard: ActiveObjectGuard::new(),
                    })
                })
                .collect();

            Ok(MinPackSubCommandEnum {
                commands: subs,
                cursor: AtomicU32::new(0),
                _guard: ActiveObjectGuard::new(),
            }
            .into())
        }
    }

    #[implement(IClassFactory)]
    struct MinPackClassFactory {
        _guard: ActiveObjectGuard,
    }

    impl IClassFactory_Impl for MinPackClassFactory_Impl {
        fn CreateInstance(
            &self,
            punkouter: Option<&IUnknown>,
            riid: *const GUID,
            ppvobject: *mut *mut c_void,
        ) -> WinResult<()> {
            if ppvobject.is_null() {
                return Err(E_POINTER.into());
            }
            unsafe {
                *ppvobject = std::ptr::null_mut();
            }
            if riid.is_null() {
                return Err(E_POINTER.into());
            }
            if punkouter.is_some() {
                return Err(CLASS_E_NOAGGREGATION.into());
            }
            let cmd: IExplorerCommand = MinPackRootCommand {
                _guard: ActiveObjectGuard::new(),
            }
            .into();
            unsafe { cmd.query(riid, ppvobject).ok() }
        }

        fn LockServer(&self, flock: BOOL) -> WinResult<()> {
            if flock.as_bool() {
                LOCK_COUNT.fetch_add(1, Ordering::AcqRel);
            } else {
                let _ = LOCK_COUNT
                    .try_update(Ordering::AcqRel, Ordering::Acquire, |c| c.checked_sub(1));
            }
            Ok(())
        }
    }

    #[unsafe(no_mangle)]
    extern "system" fn DllMain(hinst: HINSTANCE, reason: u32, _reserved: *mut c_void) -> BOOL {
        if reason == 1 && !hinst.is_invalid() {
            // DLL_PROCESS_ATTACH
            DLL_MODULE.store(hinst.0, Ordering::Release);
            unsafe {
                let _ = DisableThreadLibraryCalls(HMODULE(hinst.0));
            }
        }
        BOOL(1)
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn DllCanUnloadNow() -> HRESULT {
        if LOCK_COUNT.load(Ordering::Acquire) == 0 && ACTIVE_OBJECTS.load(Ordering::Acquire) == 0 {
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
        if ppv.is_null() {
            return E_POINTER;
        }
        unsafe {
            *ppv = std::ptr::null_mut();
        }
        if rclsid.is_null() || riid.is_null() {
            return E_POINTER;
        }
        let clsid = unsafe { *rclsid };
        if clsid != CLSID_MINPACK_COMMAND {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory: IClassFactory = MinPackClassFactory {
            _guard: ActiveObjectGuard::new(),
        }
        .into();
        unsafe { factory.query(riid, ppv) }
    }

    #[cfg(test)]
    static COM_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[cfg(test)]
    pub(crate) fn test_active_object_refcount_and_enum_next() {
        let _com_lock = COM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let initial_objects = ACTIVE_OBJECTS.load(Ordering::Acquire);
        let root: IExplorerCommand = MinPackRootCommand {
            _guard: ActiveObjectGuard::new(),
        }
        .into();
        assert_eq!(ACTIVE_OBJECTS.load(Ordering::Acquire), initial_objects + 1);
        assert_eq!(DllCanUnloadNow(), S_FALSE);

        let enum_cmd = unsafe { root.EnumSubCommands() }.expect("EnumSubCommands");
        // Verify E_INVALIDARG when celt > 1 and pceltfetched is null
        let mut slots: [Option<IExplorerCommand>; 2] = [None, None];
        let hr_invalid = unsafe { enum_cmd.Next(&mut slots, None) };
        assert_eq!(hr_invalid, E_INVALIDARG);

        // Verify raw uninitialized caller buffer via COM vtable does not drop garbage (ptr::write!)
        let mut raw_buf: [std::mem::MaybeUninit<Option<IExplorerCommand>>; 2] = [
            std::mem::MaybeUninit::new(None),
            std::mem::MaybeUninit::new(None),
        ];
        // Fill raw_buf with non-zero garbage pattern to prove ptr::write never drops old bits!
        unsafe {
            std::ptr::write_bytes(raw_buf.as_mut_ptr(), 0xAA, 2);
        }
        let mut fetched = 0u32;
        let hr_ok = unsafe {
            (enum_cmd.vtable().Next)(
                enum_cmd.as_raw(),
                2,
                raw_buf.as_mut_ptr() as *mut *mut c_void,
                &mut fetched,
            )
        };
        assert_eq!(hr_ok, S_OK);
        assert_eq!(fetched, 2);
        let first = unsafe { raw_buf[0].assume_init_read() }.expect("first subcmd");
        let second = unsafe { raw_buf[1].assume_init_read() }.expect("second subcmd");
        let g1 = unsafe { first.GetCanonicalName() }.expect("guid1");
        let g2 = unsafe { second.GetCanonicalName() }.expect("guid2");
        assert_ne!(g1, GUID::zeroed());
        assert_ne!(g2, GUID::zeroed());
        assert_ne!(g1, g2);

        drop(first);
        drop(second);
        drop(enum_cmd);
        drop(root);
        assert_eq!(ACTIVE_OBJECTS.load(Ordering::Acquire), initial_objects);
        if initial_objects == 0 && LOCK_COUNT.load(Ordering::Acquire) == 0 {
            assert_eq!(DllCanUnloadNow(), S_OK);
        }
    }

    #[cfg(test)]
    pub(crate) fn test_enum_skip_reset_clone_and_state_filter() {
        let _com_lock = COM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let initial_objects = ACTIVE_OBJECTS.load(Ordering::Acquire);
        let root: IExplorerCommand = MinPackRootCommand {
            _guard: ActiveObjectGuard::new(),
        }
        .into();
        let enum_cmd = unsafe { root.EnumSubCommands() }.expect("EnumSubCommands");

        // Skip 3 valid items -> Ok(())
        unsafe { enum_cmd.Skip(3) }.expect("Skip(3) within range");

        // Clone preserves current cursor independently (position 3)
        let cloned = unsafe { enum_cmd.Clone() }.expect("Clone");
        let mut slot_a: [Option<IExplorerCommand>; 1] = [None];
        let mut slot_b: [Option<IExplorerCommand>; 1] = [None];
        let mut f_a = 0u32;
        let mut f_b = 0u32;
        assert_eq!(unsafe { enum_cmd.Next(&mut slot_a, Some(&mut f_a)) }, S_OK);
        assert_eq!(unsafe { cloned.Next(&mut slot_b, Some(&mut f_b)) }, S_OK);
        assert_eq!(f_a, 1);
        assert_eq!(f_b, 1);
        let g_a = unsafe { slot_a[0].as_ref().unwrap().GetCanonicalName() }.unwrap();
        let g_b = unsafe { slot_b[0].as_ref().unwrap().GetCanonicalName() }.unwrap();
        assert_eq!(g_a, g_b);
        assert_eq!(g_a, SubAction::ALL[3].canonical_guid());

        // Skip past end returns COM S_FALSE (note: SUCCEEDED(S_FALSE) is true in COM, so inspect raw HRESULT!)
        let hr_skip_end = unsafe { (enum_cmd.vtable().Skip)(enum_cmd.as_raw(), 999) };
        assert_eq!(hr_skip_end, S_FALSE);
        let mut slot_eof: [Option<IExplorerCommand>; 1] = [None];
        let mut f_eof = 99u32;
        assert_eq!(
            unsafe { enum_cmd.Next(&mut slot_eof, Some(&mut f_eof)) },
            S_FALSE
        );
        assert_eq!(f_eof, 0);

        // Reset moves cursor back to 0 without affecting cloned cursor
        unsafe { enum_cmd.Reset() }.expect("Reset");
        let mut slot_reset: [Option<IExplorerCommand>; 1] = [None];
        let mut f_reset = 0u32;
        assert_eq!(
            unsafe { enum_cmd.Next(&mut slot_reset, Some(&mut f_reset)) },
            S_OK
        );
        assert_eq!(f_reset, 1);
        let g_reset = unsafe { slot_reset[0].as_ref().unwrap().GetCanonicalName() }.unwrap();
        assert_eq!(g_reset, SubAction::ALL[0].canonical_guid());

        // State filtering matrix: non-archive vs .zip vs .mpk vs directory background
        let enabled = ECS_ENABLED.0 as u32;
        let hidden = ECS_HIDDEN.0 as u32;

        let plain = [PathBuf::from("C:\\work\\report.docx")];
        assert_eq!(SubAction::OpenGui.state_for(&plain), hidden);
        assert_eq!(SubAction::SmartExtract.state_for(&plain), hidden);
        assert_eq!(SubAction::ExtractSubfolder.state_for(&plain), hidden);
        assert_eq!(SubAction::FixUtf8Zip.state_for(&plain), hidden);
        assert_eq!(SubAction::TestArchive.state_for(&plain), hidden);
        assert_eq!(SubAction::CompressZipDeflate.state_for(&plain), enabled);
        assert_eq!(SubAction::CompressZipZstd.state_for(&plain), enabled);
        assert_eq!(SubAction::Compress7z.state_for(&plain), enabled);
        assert_eq!(SubAction::CompressTarZst.state_for(&plain), enabled);
        assert_eq!(SubAction::EncryptMpkVault.state_for(&plain), enabled);

        let zip_sel = [PathBuf::from("C:\\work\\data.zip")];
        for action in SubAction::ALL {
            assert_eq!(action.state_for(&zip_sel), enabled);
        }

        let mpk_sel = [PathBuf::from("C:\\work\\secret.mpk")];
        assert_eq!(SubAction::OpenGui.state_for(&mpk_sel), enabled);
        assert_eq!(SubAction::SmartExtract.state_for(&mpk_sel), enabled);
        assert_eq!(SubAction::ExtractSubfolder.state_for(&mpk_sel), enabled);
        assert_eq!(SubAction::TestArchive.state_for(&mpk_sel), enabled);
        assert_eq!(SubAction::FixUtf8Zip.state_for(&mpk_sel), hidden);

        let empty_bg: [PathBuf; 0] = [];
        assert_eq!(SubAction::OpenGui.state_for(&empty_bg), enabled);
        for action in SubAction::ALL.into_iter().skip(1) {
            assert_eq!(action.state_for(&empty_bg), hidden);
        }

        drop(slot_a);
        drop(slot_b);
        drop(slot_reset);
        drop(cloned);
        drop(enum_cmd);
        drop(root);
        assert_eq!(ACTIVE_OBJECTS.load(Ordering::Acquire), initial_objects);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_archives_and_zips_accurately() {
        assert!(is_supported_archive_path(Path::new("backup.tar.zst")));
        assert!(is_supported_archive_path(Path::new("vault.mpk")));
        assert!(is_supported_archive_path(Path::new("split.zip.001")));
        assert!(is_supported_archive_path(Path::new("movie.part1.rar")));
        assert!(is_supported_archive_path(Path::new("single.gz")));
        assert!(!is_supported_archive_path(Path::new("report.docx")));
        assert!(!is_supported_archive_path(Path::new("photo.png")));

        assert!(is_zip_path(Path::new("notes.ZIP")));
        assert!(is_zip_path(Path::new("notes.zip.001")));
        assert!(!is_zip_path(Path::new("notes.7z")));
    }

    #[test]
    fn computes_clean_archive_stems() {
        assert_eq!(
            archive_stem_display(Path::new("C:\\work\\data.tar.zst")),
            "data"
        );
        assert_eq!(
            archive_stem_display(Path::new("C:\\work\\backup.part01.rar")),
            "backup"
        );
        assert_eq!(
            archive_stem_display(Path::new("C:\\work\\pack.zip.001")),
            "pack"
        );
        assert_eq!(
            archive_stem_display(Path::new("C:\\work\\photos.7z")),
            "photos"
        );
    }

    #[test]
    fn avoids_self_overwrite_and_handles_multi_selection() {
        let tmp =
            std::env::temp_dir().join(format!("minpack_shell_out_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let existing_zip = tmp.join("project.zip");
        std::fs::write(&existing_zip, b"existing").unwrap();

        // Compressing `project.zip` to `.zip` must NOT overwrite `project.zip`!
        let out = default_archive_output(std::slice::from_ref(&existing_zip), "zip");
        assert_eq!(out, tmp.join("project (2).zip"));

        // Multi-file selection uses parent folder name
        let f1 = tmp.join("a.txt");
        let f2 = tmp.join("b.txt");
        std::fs::write(&f1, b"a").unwrap();
        std::fs::write(&f2, b"b").unwrap();
        let multi = default_archive_output(&[f1, f2], "7z");
        let expected_name = format!("{}.7z", tmp.file_name().unwrap().to_string_lossy());
        assert_eq!(multi.file_name().unwrap().to_string_lossy(), expected_name);

        // Single directory with dots preserves full folder name
        let dot_dir = tmp.join("release.v1.2");
        std::fs::create_dir_all(&dot_dir).unwrap();
        let dir_out = default_archive_output(&[dot_dir], "zip");
        assert_eq!(dir_out, tmp.join("release.v1.2.zip"));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn parses_settings_language_json_cleanly() {
        assert_eq!(
            parse_settings_language_json(r#"{"theme":"dark","language":"vi"}"#),
            Some(UiLang::Vi)
        );
        assert_eq!(
            parse_settings_language_json(r#"{ "language" : "en" }"#),
            Some(UiLang::En)
        );
        assert_eq!(parse_settings_language_json(r#"{"theme":"dark"}"#), None);
    }

    #[cfg(windows)]
    #[test]
    fn com_active_object_refcount_and_enum_next_are_sound() {
        win_com::test_active_object_refcount_and_enum_next();
    }

    #[cfg(windows)]
    #[test]
    fn com_enum_skip_reset_clone_and_state_filtering_work() {
        win_com::test_enum_skip_reset_clone_and_state_filter();
    }
}
