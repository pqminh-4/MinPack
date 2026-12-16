//! Windows Explorer HKCU Cascading Context Menu & File Type Association Manager
//! using direct `winreg` calls (zero `reg.exe` subprocesses) and `SHChangeNotify`.

use std::path::{Path, PathBuf};

const ARCHIVE_EXTENSIONS: &[&str] = &[
    ".mpk", ".zip", ".7z", ".rar", ".tar", ".tgz", ".tzst", ".txz", ".tbz2", ".gz", ".zst", ".xz",
    ".bz2", ".iso",
];

#[cfg(windows)]
fn normalize_win_exe_path(path: &Path) -> PathBuf {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = resolved.to_string_lossy();
    if let Some(stripped) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{stripped}"))
    } else if let Some(stripped) = s.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        resolved
    }
}

#[cfg(windows)]
fn notify_shell_assoc_changed() {
    use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
}

pub fn install_shell_menu(
    app_exe: Option<PathBuf>,
    register_file_assoc: bool,
    windows11: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(not(windows))]
    {
        let _ = (app_exe, register_file_assoc, windows11);
        println!("Windows Explorer Shell Integration is only available on Windows.");
        return Ok(());
    }

    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::*;

        let mpk_exe = normalize_win_exe_path(&std::env::current_exe()?);
        let gui_exe = match app_exe {
            Some(p) => normalize_win_exe_path(&p),
            None => mpk_exe
                .parent()
                .unwrap_or(Path::new("."))
                .join("MinPack.exe"),
        };

        let gui_str = gui_exe.to_string_lossy().to_string();
        let mpk_str = mpk_exe.to_string_lossy().to_string();
        let icon_str = format!("{gui_str},0");

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);

        // Remove legacy flat `*` entries if present from v0.1/v0.2.0
        for legacy in [
            r"Software\Classes\*\shell\MinPackOpen",
            r"Software\Classes\*\shell\MinPackSmartExtract",
            r"Software\Classes\Directory\shell\MinPackCompressZip",
            r"Software\Classes\Directory\shell\MinPackCompressZst",
        ] {
            let _ = hkcu.delete_subkey_all(legacy);
        }

        let write_cascading =
            |root_path: &str, items: &[(&str, &str, String)]| -> Result<(), std::io::Error> {
                let _ = hkcu.delete_subkey_all(root_path);
                let (root, _) = hkcu.create_subkey(root_path)?;
                root.set_value("MUIVerb", &"MinPack")?;
                root.set_value("Icon", &icon_str)?;
                root.set_value("SubCommands", &"")?;
                let (shell_dir, _) = root.create_subkey("shell")?;
                for (sub_id, label, cmd) in items {
                    let (item, _) = shell_dir.create_subkey(sub_id)?;
                    item.set_value("MUIVerb", label)?;
                    item.set_value("Icon", &icon_str)?;
                    let (cmd_key, _) = item.create_subkey("command")?;
                    cmd_key.set_value("", cmd)?;
                }
                Ok(())
            };

        // Files (`*`): Compress + Vault submenu
        let file_items: Vec<(&str, &str, String)> = vec![
            (
                "01_open",
                "Open with MinPack",
                format!("\"{gui_str}\" \"%1\""),
            ),
            (
                "02_compress_zip",
                "Compress to .zip (Standard)",
                format!("\"{mpk_str}\" a \"%1.zip\" \"%1\" --format zip"),
            ),
            (
                "03_compress_zip_zstd",
                "Compress to .zip (Zstd Multi-Core)",
                format!("\"{mpk_str}\" a \"%1.zip\" \"%1\" --format zip-zstd"),
            ),
            (
                "04_compress_7z",
                "Compress to .7z (LZMA2 Solid)",
                format!("\"{mpk_str}\" a \"%1.7z\" \"%1\" --format 7z"),
            ),
            (
                "05_compress_tar_zst",
                "Compress to .tar.zst (Multi-Core)",
                format!("\"{mpk_str}\" a \"%1.tar.zst\" \"%1\" --format tar.zst"),
            ),
            (
                "06_vault",
                "Encrypt with MinPack Vault (.mpk)...",
                format!("\"{gui_str}\" --action create-vault \"%1\""),
            ),
        ];
        write_cascading(r"Software\Classes\*\shell\MinPack", &file_items)?;

        // Directories (`Directory`): Compress + Vault submenu
        let dir_items: Vec<(&str, &str, String)> = vec![
            (
                "01_compress_zip",
                "Compress to .zip (Standard)",
                format!("\"{mpk_str}\" a \"%1.zip\" \"%1\" --format zip"),
            ),
            (
                "02_compress_zip_zstd",
                "Compress to .zip (Zstd Multi-Core)",
                format!("\"{mpk_str}\" a \"%1.zip\" \"%1\" --format zip-zstd"),
            ),
            (
                "03_compress_7z",
                "Compress to .7z (LZMA2 Solid)",
                format!("\"{mpk_str}\" a \"%1.7z\" \"%1\" --format 7z"),
            ),
            (
                "04_compress_tar_zst",
                "Compress to .tar.zst (Multi-Core)",
                format!("\"{mpk_str}\" a \"%1.tar.zst\" \"%1\" --format tar.zst"),
            ),
            (
                "05_vault",
                "Encrypt with MinPack Vault (.mpk)...",
                format!("\"{gui_str}\" --action create-vault \"%1\""),
            ),
        ];
        write_cascading(r"Software\Classes\Directory\shell\MinPack", &dir_items)?;

        // Archive-specific extract/test/fix-utf8 verbs under `SystemFileAssociations\<ext>`
        for ext in ARCHIVE_EXTENSIONS {
            let mut archive_items: Vec<(&str, &str, String)> = vec![
                (
                    "01_open",
                    "Open with MinPack",
                    format!("\"{gui_str}\" \"%1\""),
                ),
                (
                    "02_smart_extract",
                    "Smart Extract Here",
                    format!("\"{gui_str}\" --action smart-extract \"%1\""),
                ),
                (
                    "03_extract_sub",
                    "Extract to Subfolder\\",
                    format!("\"{gui_str}\" --action extract-subfolder \"%1\""),
                ),
                (
                    "04_test",
                    "Test Archive Integrity",
                    format!("\"{gui_str}\" --action verify \"%1\""),
                ),
            ];
            if *ext == ".zip" {
                archive_items.push((
                    "05_fix_utf8",
                    "Fix Legacy / Vietnamese UTF-8 (.zip)",
                    format!("\"{gui_str}\" --action fix-utf8 \"%1\""),
                ));
            }
            let root_key = format!(r"Software\Classes\SystemFileAssociations\{ext}\shell\MinPack");
            write_cascading(&root_key, &archive_items)?;
        }

        if register_file_assoc {
            let prog_id = "MinPack.Archive";
            let (pid_key, _) = hkcu.create_subkey(format!(r"Software\Classes\{prog_id}"))?;
            pid_key.set_value("", &"MinPack Archive")?;
            let (icon_key, _) = pid_key.create_subkey("DefaultIcon")?;
            icon_key.set_value("", &icon_str)?;
            let (open_cmd, _) = pid_key.create_subkey(r"shell\open\command")?;
            open_cmd.set_value("", &format!("\"{gui_str}\" \"%1\""))?;

            let (app_key, _) = hkcu.create_subkey(r"Software\Classes\Applications\MinPack.exe")?;
            app_key.set_value("FriendlyAppName", &"MinPack")?;
            let (app_cmd, _) = app_key.create_subkey(r"shell\open\command")?;
            app_cmd.set_value("", &format!("\"{gui_str}\" \"%1\""))?;
            let (supp, _) = app_key.create_subkey("SupportedTypes")?;

            for ext in ARCHIVE_EXTENSIONS {
                let _ = supp.set_value(ext, &"");
                let (owp, _) =
                    hkcu.create_subkey(format!(r"Software\Classes\{ext}\OpenWithProgids"))?;
                let _ = owp.set_value(prog_id, &"");
            }
            // `.mpk` is MinPack's native format — claim default ProgID in HKCU
            let (mpk_ext, _) = hkcu.create_subkey(r"Software\Classes\.mpk")?;
            mpk_ext.set_value("", &prog_id)?;
        }

        notify_shell_assoc_changed();
        println!("Installed clean cascading HKCU Explorer Context Menu for MinPack.");
        if register_file_assoc {
            println!("Registered HKCU File Associations (.mpk default + OpenWithProgids).");
        }
        if windows11 {
            let script = mpk_exe
                .parent()
                .map(|d| d.join("register-win11-shell.ps1"))
                .filter(|p| p.exists())
                .unwrap_or_else(|| PathBuf::from(r"scripts\register-win11-shell.ps1"));
            println!(
                "For native top-level Windows 11 Explorer menu (IExplorerCommand COM DLL), run:\n  powershell -ExecutionPolicy Bypass -File \"{}\"",
                script.display()
            );
        }
        Ok(())
    }
}

pub fn uninstall_shell_menu() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(not(windows))]
    {
        println!("Windows Explorer Shell Integration is only available on Windows.");
        return Ok(());
    }

    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::*;

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        for key in [
            r"Software\Classes\*\shell\MinPack",
            r"Software\Classes\*\shell\MinPackOpen",
            r"Software\Classes\*\shell\MinPackSmartExtract",
            r"Software\Classes\Directory\shell\MinPack",
            r"Software\Classes\Directory\shell\MinPackCompressZip",
            r"Software\Classes\Directory\shell\MinPackCompressZst",
            r"Software\Classes\MinPack.Archive",
            r"Software\Classes\Applications\MinPack.exe",
        ] {
            let _ = hkcu.delete_subkey_all(key);
        }
        for ext in ARCHIVE_EXTENSIONS {
            let _ = hkcu.delete_subkey_all(format!(
                r"Software\Classes\SystemFileAssociations\{ext}\shell\MinPack"
            ));
            if let Ok(owp) = hkcu.open_subkey_with_flags(
                format!(r"Software\Classes\{ext}\OpenWithProgids"),
                KEY_SET_VALUE,
            ) {
                let _ = owp.delete_value("MinPack.Archive");
            }
        }
        if let Ok(mpk_key) = hkcu.open_subkey_with_flags(r"Software\Classes\.mpk", KEY_ALL_ACCESS) {
            let cur: String = mpk_key.get_value("").unwrap_or_default();
            if cur == "MinPack.Archive" {
                let _ = mpk_key.delete_value("");
            }
        }

        notify_shell_assoc_changed();
        println!("Removed HKCU Explorer Context Menu and File Association entries for MinPack.");
        Ok(())
    }
}
