//! Unified Windows Explorer Shell Context Menu & Per-User File Type Association Manager.
//!
//! Single source of truth shared by `minpack-setup` and `minpack-cli`:
//! - Unifies classic HKCU context menu root on `...\shell\MinPack` (never splits `MinPack` vs `MinPackMenu`)
//! - Automatically cleans all legacy keys (`MinPackMenu`, v0.1/v0.2 flat verbs, flat `MinPack.Archive\shell\01_Open..`)
//! - True Windows 11 fallback semantics: if the Win11 Sparse Package (`IExplorerCommand`) registers
//!   cleanly, classic HKCU menu keys are removed so Explorer never displays duplicate entries;
//!   otherwise clean HKCU cascading submenus calling `MinPack.exe --action ...` (zero console flash)
//!   are installed.
//! - Registers `HKCU\Software\RegisteredApplications` & `Software\MinPack\Capabilities\FileAssociations`
//!   so Windows 11 Default Apps Settings recognizes MinPack cleanly.

use crate::ARCHIVE_EXTENSIONS;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuVerbSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub command: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellPlan {
    pub icon_value: String,
    pub generic_file_verbs: Vec<MenuVerbSpec>,
    pub directory_verbs: Vec<MenuVerbSpec>,
    pub archive_verbs: Vec<(&'static str, Vec<MenuVerbSpec>)>,
}

#[derive(Debug, Clone)]
pub struct ShellInstallOptions<'a> {
    pub install_dir: &'a Path,
    pub gui_exe: &'a Path,
    pub register_context_menu: bool,
    pub register_file_associations: bool,
    pub try_win11_sparse: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ShellInstallOutcome {
    pub sparse_package_registered: bool,
    pub classic_context_menu_registered: bool,
    pub file_associations_registered: bool,
    pub notes: Vec<String>,
}

/// Strips Windows `\\?\` / `\\?\UNC\` extended prefixes from canonicalized executable paths
/// so Registry command strings remain compatible with ShellExecute and Explorer.
pub fn normalize_win_exe_path(path: &Path) -> PathBuf {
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

/// Formats `<exe>,0` for Explorer `Icon`/`DefaultIcon`, quoting the path if it contains a comma.
pub fn quote_icon_path(exe_path: &Path) -> String {
    let s = exe_path.to_string_lossy();
    if s.contains(',') {
        format!("\"{s}\",0")
    } else {
        format!("{s},0")
    }
}

/// Builds the complete declarative HKCU cascading menu plan using `MinPack.exe --action ...`
/// exclusively (zero console `mpk.exe` flash, and never showing "Open with MinPack" on non-archives).
pub fn build_shell_plan(gui_exe: &Path) -> ShellPlan {
    let gui_str = gui_exe.to_string_lossy();
    let icon_value = quote_icon_path(gui_exe);

    let compress_verbs = || {
        vec![
            MenuVerbSpec {
                id: "01_compress_zip",
                label: "Compress to .zip (Standard)",
                command: format!("\"{gui_str}\" --action compress-zip \"%1\""),
            },
            MenuVerbSpec {
                id: "02_compress_zip_zstd",
                label: "Compress to .zip (Zstd Multi-Core)",
                command: format!("\"{gui_str}\" --action compress-zip-zstd \"%1\""),
            },
            MenuVerbSpec {
                id: "03_compress_7z",
                label: "Compress to .7z (LZMA2 Solid)",
                command: format!("\"{gui_str}\" --action compress-7z \"%1\""),
            },
            MenuVerbSpec {
                id: "04_compress_tar_zst",
                label: "Compress to .tar.zst (Multi-Core)",
                command: format!("\"{gui_str}\" --action compress-tar-zst \"%1\""),
            },
            MenuVerbSpec {
                id: "05_vault",
                label: "Encrypt with MinPack Vault (.mpk)...",
                command: format!("\"{gui_str}\" --action create-vault \"%1\""),
            },
        ]
    };

    let archive_verbs = ARCHIVE_EXTENSIONS
        .iter()
        .map(|&ext| {
            let mut verbs = vec![
                MenuVerbSpec {
                    id: "01_open",
                    label: "Open with MinPack",
                    command: format!("\"{gui_str}\" \"%1\""),
                },
                MenuVerbSpec {
                    id: "02_smart_extract",
                    label: "Smart Extract Here",
                    command: format!("\"{gui_str}\" --action smart-extract \"%1\""),
                },
                MenuVerbSpec {
                    id: "03_extract_sub",
                    label: "Extract to Subfolder\\",
                    command: format!("\"{gui_str}\" --action extract-subfolder \"%1\""),
                },
                MenuVerbSpec {
                    id: "04_test",
                    label: "Test Archive Integrity",
                    command: format!("\"{gui_str}\" --action verify \"%1\""),
                },
            ];
            if ext == ".zip" {
                verbs.push(MenuVerbSpec {
                    id: "05_fix_utf8",
                    label: "Fix Legacy / Vietnamese UTF-8 (.zip)",
                    command: format!("\"{gui_str}\" --action fix-utf8 \"%1\""),
                });
            }
            (ext, verbs)
        })
        .collect();

    ShellPlan {
        icon_value,
        generic_file_verbs: compress_verbs(),
        directory_verbs: compress_verbs(),
        archive_verbs,
    }
}

pub fn windows_build_number() -> u32 {
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::*;
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        hklm.open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
            .ok()
            .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber").ok())
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(0)
    }
    #[cfg(not(windows))]
    {
        0
    }
}

pub fn notify_shell_assoc_changed() {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }
    }
}

#[cfg(windows)]
fn is_developer_mode_enabled() -> bool {
    use winreg::RegKey;
    use winreg::enums::*;
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    hklm.open_subkey(r"SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock")
        .ok()
        .and_then(|k| {
            k.get_value::<u32, _>("AllowDevelopmentWithoutDevLicense")
                .ok()
        })
        .map(|v| v == 1)
        .unwrap_or(false)
}

#[cfg(windows)]
fn try_register_win11_sparse_package(install_dir: &Path) -> Result<bool, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    if windows_build_number() < 22000 || !is_developer_mode_enabled() {
        return Ok(false);
    }
    let manifest = install_dir.join("AppxManifest.xml");
    let dll = install_dir.join("minpack_shell_win.dll");
    if !manifest.is_file() || !dll.is_file() {
        return Ok(false);
    }

    // Pass paths strictly via environment variables to avoid shell interpolation/quoting hazards.
    let script = "Get-AppxPackage -Name 'MinPack.ShellExtension' -ErrorAction SilentlyContinue | Remove-AppxPackage -ErrorAction SilentlyContinue; Add-AppxPackage -Register $env:MINPACK_APPX_MANIFEST -ExternalLocation $env:MINPACK_APPX_DIR";
    let res = std::process::Command::new("powershell.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            script,
        ])
        .env("MINPACK_APPX_MANIFEST", &manifest)
        .env("MINPACK_APPX_DIR", install_dir)
        .output();

    match res {
        Ok(o) if o.status.success() => Ok(true),
        Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(windows)]
fn unregister_win11_sparse_package() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    if windows_build_number() < 22000 {
        return;
    }
    let script = "Get-AppxPackage -Name 'MinPack.ShellExtension' -ErrorAction SilentlyContinue | Remove-AppxPackage -ErrorAction SilentlyContinue";
    let _ = std::process::Command::new("powershell.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            script,
        ])
        .output();
}

#[cfg(windows)]
fn delete_classic_context_menu_keys() {
    use winreg::RegKey;
    use winreg::enums::*;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    for key in [
        r"Software\Classes\*\shell\MinPack",
        r"Software\Classes\*\shell\MinPackMenu",
        r"Software\Classes\*\shell\MinPackOpen",
        r"Software\Classes\*\shell\MinPackSmartExtract",
        r"Software\Classes\Directory\shell\MinPack",
        r"Software\Classes\Directory\shell\MinPackMenu",
        r"Software\Classes\Directory\shell\MinPackCompressZip",
        r"Software\Classes\Directory\shell\MinPackCompressZst",
    ] {
        let _ = hkcu.delete_subkey_all(key);
    }
    // Also purge any legacy flat verbs under MinPack.Archive\shell (keep only `open`)
    for legacy_prog_verb in [
        r"Software\Classes\MinPack.Archive\shell\01_Open",
        r"Software\Classes\MinPack.Archive\shell\02_SmartExtract",
        r"Software\Classes\MinPack.Archive\shell\03_ExtractSubfolder",
        r"Software\Classes\MinPack.Archive\shell\04_Test",
    ] {
        let _ = hkcu.delete_subkey_all(legacy_prog_verb);
    }
    for &ext in ARCHIVE_EXTENSIONS {
        let _ = hkcu.delete_subkey_all(format!(
            r"Software\Classes\SystemFileAssociations\{ext}\shell\MinPack"
        ));
        let _ = hkcu.delete_subkey_all(format!(
            r"Software\Classes\SystemFileAssociations\{ext}\shell\MinPackMenu"
        ));
    }
}

/// Unregisters both classic HKCU context menu entries (including legacy `MinPackMenu`) and
/// the Windows 11 Sparse Package (`MinPack.ShellExtension`).
pub fn unregister_context_menu_keys() {
    #[cfg(windows)]
    {
        delete_classic_context_menu_keys();
        unregister_win11_sparse_package();
    }
}

/// Unregisters Per-User File Type Associations, `RegisteredApplications`, `Capabilities`,
/// and cleans up empty `.mpk` / `OpenWithProgids` subkeys when MinPack was the sole occupant.
pub fn unregister_file_associations() {
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::*;

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let _ = hkcu.delete_subkey_all(r"Software\Classes\MinPack.Archive");
        let _ = hkcu.delete_subkey_all(r"Software\Classes\Applications\MinPack.exe");
        let _ = hkcu.delete_subkey_all(r"Software\MinPack\Capabilities");
        if let Ok(reg_apps) =
            hkcu.open_subkey_with_flags(r"Software\RegisteredApplications", KEY_SET_VALUE)
        {
            let _ = reg_apps.delete_value("MinPack");
        }

        for &ext in ARCHIVE_EXTENSIONS {
            let ow_path = format!(r"Software\Classes\{ext}\OpenWithProgids");
            if let Ok(ow) = hkcu.open_subkey_with_flags(&ow_path, KEY_READ | KEY_SET_VALUE) {
                let _ = ow.delete_value("MinPack.Archive");
                let empty = ow.enum_values().next().is_none() && ow.enum_keys().next().is_none();
                drop(ow);
                if empty {
                    let _ = hkcu.delete_subkey(&ow_path);
                }
            }
            if ext == ".mpk" {
                let ext_path = format!(r"Software\Classes\{ext}");
                if let Ok(ek) = hkcu.open_subkey_with_flags(&ext_path, KEY_READ | KEY_SET_VALUE) {
                    let cur: String = ek.get_value("").unwrap_or_default();
                    if cur == "MinPack.Archive" {
                        let _ = ek.delete_value("");
                    }
                    let empty =
                        ek.enum_values().next().is_none() && ek.enum_keys().next().is_none();
                    drop(ek);
                    if empty {
                        let _ = hkcu.delete_subkey(&ext_path);
                    }
                }
            }
        }
    }
}

/// Installs Windows Explorer Shell integration and/or Per-User File Associations in HKCU
/// with true Win11 Sparse Package vs HKCU fallback semantics (never duplicates menus!).
pub fn install_windows_shell(opts: &ShellInstallOptions<'_>) -> io::Result<ShellInstallOutcome> {
    #[cfg(not(windows))]
    {
        let _ = opts;
        Ok(ShellInstallOutcome::default())
    }

    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::*;

        let mut outcome = ShellInstallOutcome::default();
        let gui_norm = normalize_win_exe_path(opts.gui_exe);
        let plan = build_shell_plan(&gui_norm);
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);

        // Context Menu registration with true fallback:
        // Try Win11 Sparse Package first; if it succeeds, remove classic HKCU menu keys so Explorer
        // never shows duplicate "MinPack" entries. Otherwise install clean HKCU cascading menus.
        if opts.register_context_menu {
            let mut sparse_ok = false;
            if opts.try_win11_sparse {
                match try_register_win11_sparse_package(opts.install_dir) {
                    Ok(true) => {
                        sparse_ok = true;
                        outcome.sparse_package_registered = true;
                        outcome.notes.push(
                            "Registered Windows 11 Sparse Package (MinPack.ShellExtension).".into(),
                        );
                    }
                    Ok(false) => {
                        outcome.notes.push(
                            "Win11 Sparse Package not applicable (Win10, Developer Mode off, or DLL/Manifest absent); using HKCU cascading menu."
                                .into(),
                        );
                    }
                    Err(err) => {
                        outcome.notes.push(format!(
                            "Win11 Sparse Package skipped ({err}); falling back to HKCU cascading menu."
                        ));
                    }
                }
            }

            // Always remove legacy & stale HKCU context menu keys first
            delete_classic_context_menu_keys();

            if !sparse_ok {
                let write_cascading = |root_path: &str, items: &[MenuVerbSpec]| -> io::Result<()> {
                    let (root, _) = hkcu.create_subkey(root_path)?;
                    root.set_value("MUIVerb", &"MinPack")?;
                    root.set_value("Icon", &plan.icon_value)?;
                    root.set_value("SubCommands", &"")?;
                    let (shell_dir, _) = root.create_subkey("shell")?;
                    for spec in items {
                        let (item, _) = shell_dir.create_subkey(spec.id)?;
                        item.set_value("MUIVerb", &spec.label)?;
                        item.set_value("Icon", &plan.icon_value)?;
                        let (cmd_key, _) = item.create_subkey("command")?;
                        cmd_key.set_value("", &spec.command)?;
                    }
                    Ok(())
                };

                write_cascading(
                    r"Software\Classes\*\shell\MinPack",
                    &plan.generic_file_verbs,
                )?;
                write_cascading(
                    r"Software\Classes\Directory\shell\MinPack",
                    &plan.directory_verbs,
                )?;
                for (ext, verbs) in &plan.archive_verbs {
                    let root_key =
                        format!(r"Software\Classes\SystemFileAssociations\{ext}\shell\MinPack");
                    write_cascading(&root_key, verbs)?;
                }
                outcome.classic_context_menu_registered = true;
            }
        } else {
            unregister_context_menu_keys();
        }

        if opts.register_file_associations {
            let prog_id = "MinPack.Archive";
            let gui_str = gui_norm.to_string_lossy();
            let open_cmd_val = format!("\"{gui_str}\" \"%1\"");

            let (pid_key, _) = hkcu.create_subkey(format!(r"Software\Classes\{prog_id}"))?;
            pid_key.set_value("", &"MinPack Archive / Vault")?;
            let (icon_key, _) = pid_key.create_subkey("DefaultIcon")?;
            icon_key.set_value("", &plan.icon_value)?;
            let (open_cmd, _) = pid_key.create_subkey(r"shell\open\command")?;
            open_cmd.set_value("", &open_cmd_val)?;

            let (app_key, _) = hkcu.create_subkey(r"Software\Classes\Applications\MinPack.exe")?;
            app_key.set_value("FriendlyAppName", &"MinPack")?;
            let (app_cmd, _) = app_key.create_subkey(r"shell\open\command")?;
            app_cmd.set_value("", &open_cmd_val)?;
            let (supp, _) = app_key.create_subkey("SupportedTypes")?;

            // Windows 11 Default Apps Capabilities registration
            let (cap_key, _) = hkcu.create_subkey(r"Software\MinPack\Capabilities")?;
            cap_key.set_value("ApplicationName", &"MinPack")?;
            cap_key.set_value(
                "ApplicationDescription",
                &"Native Multi-Core Rust Archive Manager & Argon2id Vault",
            )?;
            let (cap_assoc, _) = cap_key.create_subkey("FileAssociations")?;
            if let Ok((reg_apps, _)) = hkcu.create_subkey(r"Software\RegisteredApplications") {
                let _ = reg_apps.set_value("MinPack", &r"Software\MinPack\Capabilities");
            }

            for &ext in ARCHIVE_EXTENSIONS {
                let _ = supp.set_value(ext, &"");
                let _ = cap_assoc.set_value(ext, &prog_id);
                let (owp, _) =
                    hkcu.create_subkey(format!(r"Software\Classes\{ext}\OpenWithProgids"))?;
                let _ = owp.set_value(prog_id, &"");
            }
            // `.mpk` is MinPack's own vault format — claim default ProgID in HKCU
            let (mpk_ext, _) = hkcu.create_subkey(r"Software\Classes\.mpk")?;
            mpk_ext.set_value("", &prog_id)?;
            outcome.file_associations_registered = true;
        } else {
            unregister_file_associations();
        }

        notify_shell_assoc_changed();
        Ok(outcome)
    }
}

/// Removes all MinPack HKCU context menus, Windows 11 Sparse Package, and File Associations.
pub fn uninstall_windows_shell() -> io::Result<()> {
    unregister_context_menu_keys();
    unregister_file_associations();
    notify_shell_assoc_changed();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_icon_path_handles_commas() {
        assert_eq!(
            quote_icon_path(Path::new(r"C:\Tools\MinPack\MinPack.exe")),
            r"C:\Tools\MinPack\MinPack.exe,0"
        );
        assert_eq!(
            quote_icon_path(Path::new(r"C:\Users\A, B\MinPack.exe")),
            "\"C:\\Users\\A, B\\MinPack.exe\",0"
        );
    }

    #[test]
    fn build_shell_plan_avoids_console_mpk_and_generic_open() {
        let plan = build_shell_plan(Path::new(r"C:\Apps\MinPack\MinPack.exe"));
        assert!(!plan.generic_file_verbs.iter().any(|v| v.id == "01_open"));
        assert!(
            plan.generic_file_verbs
                .iter()
                .all(|v| v.command.contains("MinPack.exe") && !v.command.contains("mpk.exe"))
        );
        assert!(
            plan.directory_verbs
                .iter()
                .all(|v| v.command.contains("MinPack.exe") && !v.command.contains("mpk.exe"))
        );

        let zip_entry = plan
            .archive_verbs
            .iter()
            .find(|(ext, _)| *ext == ".zip")
            .unwrap();
        assert!(zip_entry.1.iter().any(|v| v.id == "05_fix_utf8"));
        assert!(zip_entry.1.iter().any(|v| v.id == "01_open"));

        let rar_entry = plan
            .archive_verbs
            .iter()
            .find(|(ext, _)| *ext == ".rar")
            .unwrap();
        assert!(!rar_entry.1.iter().any(|v| v.id == "05_fix_utf8"));
        assert!(ARCHIVE_EXTENSIONS.contains(&".udf"));
        assert!(ARCHIVE_EXTENSIONS.contains(&".cbz"));
    }
}
