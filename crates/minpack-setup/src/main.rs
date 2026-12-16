#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Pure-Rust 1-File Windows Installer, Uninstaller & Silent Auto-Updater (`MinPack_X.Y.Z_x64-setup.exe`).
//! - Interactive UI: Native Iced 0.14 (`tiny-skia` CPU) Frameless COSMIC Aurora / Swiss Porcelain
//! - Silent Auto-Update (`--silent`): 100% Headless fast-path with saved preference preservation & logging
//! - Zero `powershell.exe` / Zero `cmd.exe` / Zero UAC / Zero NSIS / Zero WebView2

mod app;
mod backdrop;
mod engine;
mod i18n;
mod theme;
mod win_chrome;

use app::{SetupApp, WINDOW_WIDTH};
use engine::{
    APP_VERSION, InstallOptions, UninstallOptions, append_setup_log, detect_existing_install,
    detect_system_is_vietnamese, launch_minpack, load_install_manifest, parse_args,
    run_install_with_progress, run_uninstall_with_progress, run_uninstall_worker, show_message_box,
    spawn_self_cleanup_worker, wait_for_pid_exit,
};
use iced::{Size, window};

fn load_window_icon() -> Option<window::Icon> {
    const ICON_PNG: &[u8] = include_bytes!("../../minpack-ui/assets/icons/128x128.png");
    let img = image::load_from_memory(ICON_PNG).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    window::icon::from_rgba(img.into_raw(), w, h).ok()
}

fn main() {
    let args = parse_args();

    if args.show_help {
        show_message_box(
            &format!("MinPack Setup v{APP_VERSION}"),
            "Supported CLI flags:\n\
             --silent / /S / /quiet        Unattended install or uninstall\n\
             --target-dir <DIR> / /D=<DIR> Installation directory\n\
             --uninstall                   Uninstall MinPack\n\
             --remove-data                 Also delete %APPDATA%\\MinPack\n\
             --no-desktop                  Skip Desktop shortcut\n\
             --no-start-menu               Skip Start Menu shortcut\n\
             --no-path                     Skip adding mpk.exe to User PATH\n\
             --no-context-menu             Skip Explorer Context Menu\n\
             --no-assoc                    Skip file associations\n\
             --relaunch                    Launch MinPack after silent install",
            false,
        );
        return;
    }

    if args.show_version {
        show_message_box(
            "MinPack Setup",
            &format!("MinPack Setup v{APP_VERSION}"),
            false,
        );
        return;
    }

    // 1. Internal self-cleanup worker for removing Uninstall-MinPack.exe + empty install folder
    if args.uninstall_worker {
        run_uninstall_worker(&args);
        return;
    }

    // Wait for parent MinPack.exe process to exit if triggered by Auto-Updater
    if let Some(pid) = args.wait_pid {
        wait_for_pid_exit(pid, 15_000);
    }

    // 2. Headless fast-path for Auto-Update (`--silent` / `/S`) — zero GUI overhead!
    if args.silent {
        let existing = detect_existing_install();
        let resolved_target = if args.target_dir_explicit {
            args.target_dir.clone()
        } else if let Some(ref ex) = existing {
            ex.install_dir.clone()
        } else {
            args.target_dir.clone()
        };

        if args.uninstall {
            let opts = UninstallOptions {
                target_dir: resolved_target.clone(),
                remove_user_data: args.remove_data,
            };
            let mut needs_cleanup = false;
            match run_uninstall_with_progress(&opts, |ev| {
                if let engine::ProgressEvent::Completed {
                    needs_self_cleanup_worker,
                    ..
                } = ev
                {
                    needs_cleanup = needs_self_cleanup_worker;
                }
            }) {
                Ok(()) => {
                    append_setup_log(&format!(
                        "Silent uninstall succeeded for {}",
                        resolved_target.display()
                    ));
                    if needs_cleanup {
                        spawn_self_cleanup_worker(&resolved_target);
                    }
                }
                Err(err) => {
                    append_setup_log(&format!("Silent uninstall FAILED: {err}"));
                    std::process::exit(1);
                }
            }
        } else {
            // Preserve previous user install preferences from `.minpack-manifest.json` during silent upgrade!
            let mut opts = if let Some(manifest) = load_install_manifest(&resolved_target) {
                InstallOptions {
                    target_dir: resolved_target.clone(),
                    create_start_menu: manifest.create_start_menu,
                    create_desktop: manifest.create_desktop,
                    add_to_path: manifest.add_to_path,
                    register_context_menu: manifest.register_context_menu,
                    register_file_associations: manifest.register_file_associations,
                    language: manifest.language,
                }
            } else {
                InstallOptions::defaults_for(resolved_target.clone())
            };

            // Explicit CLI opt-out flags always win
            if args.no_start_menu {
                opts.create_start_menu = false;
            }
            if args.no_desktop {
                opts.create_desktop = false;
            }
            if args.no_path {
                opts.add_to_path = false;
            }
            if args.no_context_menu {
                opts.register_context_menu = false;
            }
            if args.no_assoc {
                opts.register_file_associations = false;
            }

            match run_install_with_progress(&opts, |_| {}) {
                Ok(()) => {
                    append_setup_log(&format!(
                        "Silent install/update v{APP_VERSION} succeeded at {}",
                        resolved_target.display()
                    ));
                    if args.relaunch {
                        launch_minpack(&resolved_target, args.updated_from.as_deref());
                    }
                }
                Err(err) => {
                    append_setup_log(&format!("Silent install/update FAILED: {err}"));
                    if args.relaunch {
                        // Relaunch previous MinPack.exe if still present so update doesn't vanish silently
                        launch_minpack(&resolved_target, None);
                    }
                    std::process::exit(1);
                }
            }
        }
        return;
    }

    // 3. Interactive Frameless Native Iced 0.14 (`tiny-skia`) Installer / Uninstaller GUI
    let init_h = SetupApp::initial_height(&args);
    let run_res = iced::application(
        move || SetupApp::boot(args.clone()),
        SetupApp::update,
        SetupApp::view,
    )
    .title(SetupApp::title)
    .theme(SetupApp::iced_theme)
    .subscription(SetupApp::subscription)
    .window(window::Settings {
        size: Size::new(WINDOW_WIDTH, init_h),
        resizable: false,
        decorations: false,
        transparent: false,
        exit_on_close_request: false,
        position: window::Position::Centered,
        icon: load_window_icon(),
        ..Default::default()
    })
    .run();

    if let Err(err) = run_res {
        let msg = if detect_system_is_vietnamese() {
            format!("Không thể khởi chạy giao diện cài đặt:\n{err}")
        } else {
            format!("Unable to start the installer interface:\n{err}")
        };
        show_message_box("MinPack Setup", &msg, true);
        std::process::exit(1);
    }
}
