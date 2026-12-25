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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiLang {
    En,
    Vi,
}

/// Zero-dependency top-level JSON field extractor for `"language": "vi" | "en"` in `settings.json`.
/// Properly skips string contents & nested arrays/objects so `"language"` inside `recentArchives`
/// paths can never fool detection.
pub fn parse_settings_language_json(raw: &str) -> Option<UiLang> {
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    let mut depth = 0i32;

    let read_json_string = |idx: &mut usize| -> Option<String> {
        if bytes.get(*idx) != Some(&b'"') {
            return None;
        }
        *idx += 1;
        let mut out = String::new();
        while *idx < bytes.len() {
            let b = bytes[*idx];
            if b == b'\\' {
                *idx += 2;
                continue;
            }
            if b == b'"' {
                *idx += 1;
                return Some(out);
            }
            let ch = raw[*idx..].chars().next()?;
            out.push(ch);
            *idx += ch.len_utf8();
        }
        None
    };

    while i < bytes.len() {
        match bytes[i] {
            b'{' | b'[' => {
                depth += 1;
                i += 1;
            }
            b'}' | b']' => {
                depth -= 1;
                i += 1;
            }
            b'"' => {
                let s = read_json_string(&mut i)?;
                if depth == 1 && s == "language" {
                    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    if bytes.get(i) == Some(&b':') {
                        i += 1;
                        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                            i += 1;
                        }
                        if let Some(val) = read_json_string(&mut i) {
                            let lower = val.trim().to_ascii_lowercase();
                            if lower == "vi" {
                                return Some(UiLang::Vi);
                            }
                            if lower == "en" {
                                return Some(UiLang::En);
                            }
                        }
                    }
                }
            }
            _ => i += 1,
        }
    }
    None
}

/// Returns true if `path` looks like a supported MinPack archive (including multi-volume `.001`..`.999`, `.r00`, `.part1.rar`).
pub fn is_supported_archive_path(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    // Strip trailing 3-digit split volume suffix (`.001`..`.999`) for inner extension check
    let check_name = if let Some((prefix, ext)) = lower.rsplit_once('.')
        && ext.len() == 3
        && ext.bytes().all(|b| b.is_ascii_digit())
        && !prefix.is_empty()
    {
        prefix
    } else {
        lower.as_str()
    };
    for compound in [".tar.gz", ".tar.zst", ".tar.xz", ".tar.bz2"] {
        if check_name.ends_with(compound) {
            return true;
        }
    }
    let Some((_, ext_lower)) = check_name.rsplit_once('.') else {
        return false;
    };
    // Legacy RAR split volumes `.r00`..`.r99`
    if ext_lower.len() == 3
        && ext_lower.starts_with('r')
        && ext_lower.as_bytes()[1..].iter().all(|b| b.is_ascii_digit())
    {
        return true;
    }
    matches!(
        ext_lower,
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
            | "udf"
            | "jar"
            | "apk"
            | "cbz"
            | "cbr"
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

fn to_long_fs_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let s = path.to_string_lossy();
        if !s.starts_with(r"\\?\")
            && !s.starts_with(r"\\.\")
            && path.is_absolute()
            && path.as_os_str().encode_wide().count() >= 240
        {
            let norm = s.replace('/', "\\");
            if let Some(unc) = norm.strip_prefix(r"\\") {
                return PathBuf::from(format!(r"\\?\UNC\{unc}"));
            }
            return PathBuf::from(format!(r"\\?\{norm}"));
        }
    }
    path.to_path_buf()
}

/// Computes a collision-free output archive path that never overwrites an existing file
/// or truncates/self-includes one of the input paths (handles multi-selection, folders with dots,
/// Unicode/Vietnamese casing, >260-char paths, and drive roots like `D:\`).
pub fn default_archive_output(paths: &[PathBuf], ext: &str) -> PathBuf {
    let Some(first) = paths.first() else {
        return PathBuf::from(format!("Archive.{ext}"));
    };

    let first_long = to_long_fs_path(first);
    let first_is_dir = first_long.is_dir();

    // If `first` is a drive root (parent is None or empty), writing inside `first` would cause
    // recursive self-inclusion; redirect to user's Desktop or temp directory instead!
    let is_drive_root = first.parent().is_none_or(|p| p.as_os_str().is_empty());
    let parent: PathBuf = if is_drive_root {
        std::env::var_os("USERPROFILE")
            .map(|u| PathBuf::from(u).join("Desktop"))
            .filter(|d| d.is_dir())
            .unwrap_or_else(std::env::temp_dir)
    } else {
        first
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| first.clone())
    };

    let base_name = if is_drive_root {
        let drive_letter: String = first
            .to_string_lossy()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        if drive_letter.is_empty() {
            "Drive_Archive".to_string()
        } else {
            format!("Drive_{drive_letter}")
        }
    } else if paths.len() > 1 {
        parent
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Archive".to_string())
    } else if first_is_dir {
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
        let cand_lower = candidate.to_string_lossy().to_lowercase();
        paths
            .iter()
            .any(|p| p.to_string_lossy().to_lowercase() == cand_lower)
    };

    let first_candidate = parent.join(format!("{base_name}.{ext}"));
    if !to_long_fs_path(&first_candidate).exists() && !collides_with_input(&first_candidate) {
        return first_candidate;
    }

    for n in 2u32..=9999 {
        let candidate = parent.join(format!("{base_name} ({n}).{ext}"));
        if !to_long_fs_path(&candidate).exists() && !collides_with_input(&candidate) {
            return candidate;
        }
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    parent.join(format!("{base_name} ({ts}).{ext}"))
}

#[cfg(windows)]
mod win_com {
    use super::{
        UiLang, archive_stem_display, default_archive_output, is_supported_archive_path,
        is_zip_path, parse_settings_language_json,
    };
    use std::ffi::{OsString, c_void};
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::process::CommandExt;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{
        BOOL, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_INVALIDARG, E_NOTIMPL,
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

    static LANG_CACHE: Mutex<Option<(Instant, UiLang)>> = Mutex::new(None);

    fn detect_ui_lang() -> UiLang {
        // Cache for 2 seconds so Explorer's UI thread never reads settings.json 11x per right-click
        if let Ok(guard) = LANG_CACHE.lock()
            && let Some((ts, cached)) = *guard
            && ts.elapsed() < Duration::from_secs(2)
        {
            return cached;
        }
        let resolved = detect_ui_lang_uncached();
        if let Ok(mut guard) = LANG_CACHE.lock() {
            *guard = Some((Instant::now(), resolved));
        }
        resolved
    }

    fn detect_ui_lang_uncached() -> UiLang {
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
                let p = PathBuf::from(OsString::from_wide(&buf[..len]));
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

    /// Returns `(filesystem_paths, raw_item_count)` using lossless UTF-16 `OsString::from_wide`.
    /// Distinguishes genuine background clicks (`raw_item_count == 0`) from virtual items like
    /// "This PC" / Recycle Bin (`raw_item_count > 0 && filesystem_paths.is_empty()`).
    fn extract_shell_paths(items: Option<&IShellItemArray>) -> (Vec<PathBuf>, u32) {
        let mut out = Vec::new();
        let Some(arr) = items else {
            return (out, 0);
        };
        let count = unsafe { arr.GetCount().unwrap_or(0) };
        for i in 0..count {
            if let Ok(item) = unsafe { arr.GetItemAt(i) }
                && let Ok(pwstr) = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }
            {
                let guard = CoTaskMemStr(pwstr);
                let slice = unsafe { guard.0.as_wide() };
                if !slice.is_empty() {
                    out.push(PathBuf::from(OsString::from_wide(slice)));
                }
            }
        }
        (out, count)
    }

    fn icon_resource_string() -> WinResult<PWSTR> {
        let dir = dll_directory().ok_or_else(|| WinError::from(E_NOTIMPL))?;
        let exe = dir.join("MinPack.exe");
        if !exe.is_file() {
            return Err(E_NOTIMPL.into());
        }
        let raw = exe.display().to_string();
        let icon = if raw.contains(',') {
            format!("\"{raw}\",0")
        } else {
            format!("{raw},0")
        };
        alloc_com_wstr(&icon)
    }

    #[implement(IExplorerCommand)]
    struct MinPackSubCommand {
        action: SubAction,
        _guard: ActiveObjectGuard,
    }

    impl IExplorerCommand_Impl for MinPackSubCommand_Impl {
        fn GetTitle(&self, psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
            catch_unwind(AssertUnwindSafe(|| {
                let (paths, _) = extract_shell_paths(psiitemarray);
                let title = self.action.title(&paths, detect_ui_lang());
                alloc_com_wstr(&title)
            }))
            .unwrap_or_else(|_| Err(E_FAIL.into()))
        }

        fn GetIcon(&self, _psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
            catch_unwind(AssertUnwindSafe(icon_resource_string))
                .unwrap_or_else(|_| Err(E_FAIL.into()))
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
            catch_unwind(AssertUnwindSafe(|| {
                let (paths, raw_count) = extract_shell_paths(psiitemarray);
                if raw_count > 0 && paths.is_empty() {
                    return Ok(ECS_HIDDEN.0 as u32);
                }
                Ok(self.action.state_for(&paths))
            }))
            .unwrap_or_else(|_| Err(E_FAIL.into()))
        }

        fn Invoke(
            &self,
            psiitemarray: Option<&IShellItemArray>,
            _pbc: Option<&IBindCtx>,
        ) -> WinResult<()> {
            catch_unwind(AssertUnwindSafe(|| {
                let (paths, raw_count) = extract_shell_paths(psiitemarray);
                if raw_count > 0 && paths.is_empty() {
                    return Ok(());
                }
                self.action.execute(&paths);
                Ok(())
            }))
            .unwrap_or_else(|_| Err(E_FAIL.into()))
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
            catch_unwind(AssertUnwindSafe(|| {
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
            }))
            .unwrap_or(E_FAIL)
        }

        fn Skip(&self, celt: u32) -> WinResult<()> {
            catch_unwind(AssertUnwindSafe(|| {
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
            }))
            .unwrap_or_else(|_| Err(E_FAIL.into()))
        }

        fn Reset(&self) -> WinResult<()> {
            self.cursor.store(0, Ordering::Release);
            Ok(())
        }

        fn Clone(&self) -> WinResult<IEnumExplorerCommand> {
            catch_unwind(AssertUnwindSafe(|| {
                let cloned = MinPackSubCommandEnum {
                    commands: self.commands.clone(),
                    cursor: AtomicU32::new(self.cursor.load(Ordering::Acquire)),
                    _guard: ActiveObjectGuard::new(),
                };
                Ok(cloned.into())
            }))
            .unwrap_or_else(|_| Err(E_FAIL.into()))
        }
    }

    #[implement(IExplorerCommand)]
    struct MinPackRootCommand {
        _guard: ActiveObjectGuard,
    }

    impl IExplorerCommand_Impl for MinPackRootCommand_Impl {
        fn GetTitle(&self, _psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
            catch_unwind(AssertUnwindSafe(|| alloc_com_wstr("MinPack")))
                .unwrap_or_else(|_| Err(E_FAIL.into()))
        }

        fn GetIcon(&self, _psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
            catch_unwind(AssertUnwindSafe(icon_resource_string))
                .unwrap_or_else(|_| Err(E_FAIL.into()))
        }

        fn GetToolTip(&self, _psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
            catch_unwind(AssertUnwindSafe(|| {
                let tip = match detect_ui_lang() {
                    UiLang::Vi => "Trình nén & bảo mật Rust đa nhân hiện đại",
                    UiLang::En => "Modern Multi-Core Rust Archiver",
                };
                alloc_com_wstr(tip)
            }))
            .unwrap_or_else(|_| Err(E_FAIL.into()))
        }

        fn GetCanonicalName(&self) -> WinResult<GUID> {
            Ok(CLSID_MINPACK_COMMAND)
        }

        fn GetState(
            &self,
            psiitemarray: Option<&IShellItemArray>,
            _foktobeslow: BOOL,
        ) -> WinResult<u32> {
            catch_unwind(AssertUnwindSafe(|| {
                let (paths, raw_count) = extract_shell_paths(psiitemarray);
                if raw_count > 0 && paths.is_empty() {
                    // Virtual items like "This PC" / Recycle Bin have no filesystem paths
                    return Ok(ECS_HIDDEN.0 as u32);
                }
                Ok(ECS_ENABLED.0 as u32)
            }))
            .unwrap_or_else(|_| Err(E_FAIL.into()))
        }

        fn Invoke(
            &self,
            psiitemarray: Option<&IShellItemArray>,
            _pbc: Option<&IBindCtx>,
        ) -> WinResult<()> {
            catch_unwind(AssertUnwindSafe(|| {
                let (paths, raw_count) = extract_shell_paths(psiitemarray);
                if raw_count > 0 && paths.is_empty() {
                    return Ok(());
                }
                SubAction::OpenGui.execute(&paths);
                Ok(())
            }))
            .unwrap_or_else(|_| Err(E_FAIL.into()))
        }

        fn GetFlags(&self) -> WinResult<u32> {
            Ok(ECF_HASSUBCOMMANDS.0 as u32)
        }

        fn EnumSubCommands(&self) -> WinResult<IEnumExplorerCommand> {
            catch_unwind(AssertUnwindSafe(|| {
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
            }))
            .unwrap_or_else(|_| Err(E_FAIL.into()))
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
            catch_unwind(AssertUnwindSafe(|| {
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
            }))
            .unwrap_or_else(|_| Err(E_FAIL.into()))
        }

        fn LockServer(&self, flock: BOOL) -> WinResult<()> {
            catch_unwind(AssertUnwindSafe(|| {
                if flock.as_bool() {
                    LOCK_COUNT.fetch_add(1, Ordering::AcqRel);
                } else {
                    let _ = LOCK_COUNT
                        .try_update(Ordering::AcqRel, Ordering::Acquire, |c| c.checked_sub(1));
                }
                Ok(())
            }))
            .unwrap_or_else(|_| Err(E_FAIL.into()))
        }
    }

    #[unsafe(no_mangle)]
    extern "system" fn DllMain(hinst: HINSTANCE, reason: u32, _reserved: *mut c_void) -> BOOL {
        catch_unwind(AssertUnwindSafe(|| {
            if reason == 1 && !hinst.is_invalid() {
                // DLL_PROCESS_ATTACH
                DLL_MODULE.store(hinst.0, Ordering::Release);
                unsafe {
                    let _ = DisableThreadLibraryCalls(HMODULE(hinst.0));
                }
            }
            BOOL(1)
        }))
        .unwrap_or(BOOL(0))
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn DllCanUnloadNow() -> HRESULT {
        catch_unwind(AssertUnwindSafe(|| {
            if LOCK_COUNT.load(Ordering::Acquire) == 0
                && ACTIVE_OBJECTS.load(Ordering::Acquire) == 0
            {
                S_OK
            } else {
                S_FALSE
            }
        }))
        .unwrap_or(S_FALSE)
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "system" fn DllGetClassObject(
        rclsid: *const GUID,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT {
        catch_unwind(AssertUnwindSafe(|| {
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
        }))
        .unwrap_or(E_FAIL)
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

    #[cfg(test)]
    pub(crate) fn test_dll_get_class_object_factory_and_lock_server() {
        let _com_lock = COM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let initial_objects = ACTIVE_OBJECTS.load(Ordering::Acquire);
        let initial_locks = LOCK_COUNT.load(Ordering::Acquire);

        // Null pointer guards
        let hr_null = unsafe {
            DllGetClassObject(
                &CLSID_MINPACK_COMMAND,
                &IClassFactory::IID,
                std::ptr::null_mut(),
            )
        };
        assert_eq!(hr_null, E_POINTER);

        // Wrong CLSID rejected
        let wrong_clsid = GUID::zeroed();
        let mut ppv: *mut c_void = std::ptr::null_mut();
        let hr_wrong = unsafe { DllGetClassObject(&wrong_clsid, &IClassFactory::IID, &mut ppv) };
        assert_eq!(hr_wrong, CLASS_E_CLASSNOTAVAILABLE);
        assert!(ppv.is_null());

        // Valid CLSID returns IClassFactory
        let hr_ok =
            unsafe { DllGetClassObject(&CLSID_MINPACK_COMMAND, &IClassFactory::IID, &mut ppv) };
        assert_eq!(hr_ok, S_OK);
        assert!(!ppv.is_null());
        let factory: IClassFactory = unsafe { IClassFactory::from_raw(ppv) };

        // LockServer(TRUE) increments lock count and prevents unload
        unsafe { factory.LockServer(BOOL(1)) }.expect("LockServer(TRUE)");
        assert_eq!(LOCK_COUNT.load(Ordering::Acquire), initial_locks + 1);
        assert_eq!(DllCanUnloadNow(), S_FALSE);

        // CreateInstance spawns IExplorerCommand
        let cmd: IExplorerCommand =
            unsafe { factory.CreateInstance(None) }.expect("CreateInstance");
        assert_eq!(ACTIVE_OBJECTS.load(Ordering::Acquire), initial_objects + 2);
        let flags = unsafe { cmd.GetFlags() }.expect("GetFlags");
        assert_eq!(flags, ECF_HASSUBCOMMANDS.0 as u32);

        // Cleanup restores exact ref & lock counts
        drop(cmd);
        unsafe { factory.LockServer(BOOL(0)) }.expect("LockServer(FALSE)");
        drop(factory);
        assert_eq!(LOCK_COUNT.load(Ordering::Acquire), initial_locks);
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

    #[cfg(windows)]
    #[test]
    fn com_dll_get_class_object_factory_and_lock_server_work() {
        win_com::test_dll_get_class_object_factory_and_lock_server();
    }

    #[test]
    fn adversarial_settings_language_json_ignores_nested_and_escaped_strings() {
        let adv = r#"{
            "recentArchives": ["C:\\users\\\"language\":\"en\"\\demo.zip"],
            "nested": { "language": "en" },
            "language": "vi"
        }"#;
        assert_eq!(parse_settings_language_json(adv), Some(UiLang::Vi));
    }

    #[test]
    fn default_archive_output_handles_drive_root_and_unicode_case_collision() {
        // Drive root `D:\` must redirect away from `D:\` to avoid recursive self-inclusion
        let drive_out = default_archive_output(&[PathBuf::from(r"D:\")], "zip");
        assert_ne!(drive_out.parent(), Some(Path::new(r"D:\")));
        assert!(
            drive_out
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("Drive_D")
        );

        // Vietnamese Unicode case collision check
        let tmp =
            std::env::temp_dir().join(format!("minpack_shell_vn_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let existing = tmp.join("Báo Cáo.zip");
        std::fs::write(&existing, b"existing").unwrap();
        let src_lower = tmp.join("báo cáo.txt");
        std::fs::write(&src_lower, b"src").unwrap();
        let out = default_archive_output(&[src_lower], "zip");
        assert_eq!(
            out.file_name().unwrap().to_string_lossy().to_lowercase(),
            "báo cáo (2).zip"
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn appx_manifest_matches_clsid_version_and_packaged_icons() {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let xml = std::fs::read_to_string(manifest_dir.join("sparse/AppxManifest.xml")).unwrap();
        let expected_ver = format!("Version=\"{}.0\"", env!("CARGO_PKG_VERSION"));
        assert!(
            xml.contains(&expected_ver),
            "AppxManifest.xml version mismatch: expected {expected_ver}"
        );
        assert!(xml.contains("8F4B9E21-7D3A-4C6B-A2E1-95D4C8F10226"));
        assert!(xml.contains("Executable=\"MinPack.exe\""));
        assert!(xml.contains(r"icons\32x32.png"));
        assert!(xml.contains(r"icons\128x128.png"));

        // Verify single source-of-truth icons exist in minpack-ui
        let icons_dir = manifest_dir.join("../minpack-ui/assets/icons");
        assert!(icons_dir.join("32x32.png").is_file());
        assert!(icons_dir.join("128x128.png").is_file());
    }
}
