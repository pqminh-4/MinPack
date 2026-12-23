//! Thin CLI wrapper around `minpack-shared::win_shell_reg` for Windows Explorer
//! Context Menu (Win11 Sparse Package / HKCU cascading fallback) & File Type Associations.

use std::path::{Path, PathBuf};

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
        use minpack_shared::{ShellInstallOptions, install_windows_shell, normalize_win_exe_path};

        let mpk_exe = normalize_win_exe_path(&std::env::current_exe()?);
        let install_dir = mpk_exe
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let gui_exe = match app_exe {
            Some(p) => normalize_win_exe_path(&p),
            None => install_dir.join("MinPack.exe"),
        };

        let opts = ShellInstallOptions {
            install_dir: &install_dir,
            gui_exe: &gui_exe,
            register_context_menu: true,
            register_file_associations: register_file_assoc,
            try_win11_sparse: windows11,
        };
        let outcome = install_windows_shell(&opts)?;
        for note in &outcome.notes {
            println!("{note}");
        }
        if outcome.sparse_package_registered {
            println!("Registered Windows 11 Top-Level Explorer Context Menu (Sparse Package).");
        } else if outcome.classic_context_menu_registered {
            println!("Installed clean cascading HKCU Explorer Context Menu for MinPack.");
        }
        if outcome.file_associations_registered {
            println!(
                "Registered HKCU File Associations (.mpk default + OpenWithProgids + Windows Default Apps Capabilities)."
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
        minpack_shared::uninstall_windows_shell()?;
        println!(
            "Removed Explorer Context Menu (Win11 Sparse + HKCU) and File Association entries for MinPack."
        );
        Ok(())
    }
}
