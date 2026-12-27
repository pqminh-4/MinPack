#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Pure-Rust 1-File Windows Installer, Uninstaller & Silent Auto-Updater (`MinPack_X.Y.Z_x64-setup.exe`).
//! - Interactive UI: Native Iced 0.14 (`tiny-skia` CPU) Frameless Sequoia Dark / Warm Porcelain
//! - Silent Auto-Update (`--silent`): 100% Headless fast-path with saved preference preservation & logging
//! - Zero `cmd.exe` / Zero UAC / Zero NSIS / Zero WebView2

mod app;
mod backdrop;
mod engine;
mod i18n;
mod theme;
mod win_chrome;

use app::{SetupApp, WINDOW_WIDTH};
use engine::{
    APP_VERSION, InstallAction, InstallOptions, UninstallOptions, append_setup_log,
    classify_install_action, detect_existing_install, detect_existing_install_in_dir,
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

/// Attaches to the parent console (or detects an existing/redirected stdio handle) on Windows
/// so `--help`, `--version`, and CLI error messages print directly to stdout/stderr instead of
/// blocking CI/scripts on a modal `MessageBoxW` popup.
fn emit_cli_output(title: &str, text: &str, is_error: bool) {
    #[cfg(windows)]
    {
        use windows::Win32::System::Console::{
            ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
        };
        let std_id = if is_error {
            STD_ERROR_HANDLE
        } else {
            STD_OUTPUT_HANDLE
        };
        let has_std_handle = unsafe {
            GetStdHandle(std_id)
                .map(|h| !h.is_invalid() && !h.0.is_null())
                .unwrap_or(false)
        };
        let attached = has_std_handle || unsafe { AttachConsole(ATTACH_PARENT_PROCESS).is_ok() };
        if attached {
            if is_error {
                eprintln!("{text}");
            } else {
                println!("{text}");
            }
            return;
        }
    }
    #[cfg(not(windows))]
    {
        if is_error {
            eprintln!("{text}");
        } else {
            println!("{text}");
        }
        let _ = title;
        return;
    }
    #[cfg(windows)]
    show_message_box(title, text, is_error);
}

fn main() {
    let args = parse_args();

    if !args.unknown_args.is_empty() {
        let msg = format!(
            "Unknown or invalid CLI argument(s): {}\nRun with --help to see supported options.",
            args.unknown_args.join(", ")
        );
        append_setup_log(&msg);
        emit_cli_output("MinPack Setup", &msg, true);
        std::process::exit(2);
    }

    if args.show_help {
        emit_cli_output(
            &format!("MinPack Setup v{APP_VERSION}"),
            "Supported CLI flags:\n\
             --silent / /S / /quiet        Unattended install, repair, or uninstall\n\
             --target-dir <DIR> / /D=<DIR> Installation directory\n\
             --repair                      Reinstall / repair existing installation\n\
             --allow-downgrade             Allow installing an older version in silent mode\n\
             --uninstall                   Uninstall MinPack\n\
             --remove-data                 Also delete %APPDATA%\\MinPack and %LOCALAPPDATA%\\MinPack\n\
             --lang <vi|en>                Override installer UI & default language\n\
             --no-desktop                  Skip Desktop shortcut\n\
             --no-start-menu               Skip Start Menu shortcut\n\
             --no-path                     Skip adding mpk.exe to User PATH\n\
             --no-context-menu             Skip Explorer Context Menu\n\
             --no-assoc                    Skip file associations\n\
             --no-system-integration       Skip Registry, PATH, shortcuts & Shell registration\n\
             --relaunch                    Launch MinPack after silent install\n\
             --version / -v                Print installer version",
            false,
        );
        return;
    }

    if args.show_version {
        emit_cli_output(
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
        let existing = if args.no_system_integration {
            None
        } else {
            detect_existing_install()
        };
        let resolved_target = if args.target_dir_explicit {
            args.target_dir.clone()
        } else if let Some(ref ex) = existing {
            ex.install_dir.clone()
        } else {
            args.target_dir.clone()
        };
        let existing_at_target = detect_existing_install_in_dir(&resolved_target).or(existing);

        if args.uninstall {
            let opts = UninstallOptions {
                target_dir: resolved_target.clone(),
                remove_user_data: args.remove_data,
                skip_os_integration: args.no_system_integration,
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
                    emit_cli_output("MinPack Setup", &err, true);
                    std::process::exit(1);
                }
            }
        } else {
            // Refuse silent downgrade unless `--allow-downgrade` or `--repair` was explicitly passed
            if !args.allow_downgrade
                && !args.repair
                && let InstallAction::Downgrade { current } =
                    classify_install_action(existing_at_target.as_ref(), APP_VERSION)
            {
                let msg = format!(
                    "Refusing silent downgrade from v{current} to v{APP_VERSION} (pass --allow-downgrade to override)."
                );
                append_setup_log(&msg);
                emit_cli_output("MinPack Setup", &msg, true);
                std::process::exit(1);
            }

            // Preserve previous user install preferences from `.minpack-manifest.json` during silent upgrade!
            let mut opts = if let Some(manifest) = load_install_manifest(&resolved_target) {
                InstallOptions {
                    target_dir: resolved_target.clone(),
                    create_start_menu: manifest.create_start_menu,
                    create_desktop: manifest.create_desktop,
                    add_to_path: manifest.add_to_path,
                    register_context_menu: manifest.register_context_menu,
                    register_file_associations: manifest.register_file_associations,
                    skip_os_integration: args.no_system_integration,
                    language: args.lang_override.clone().unwrap_or(manifest.language),
                }
            } else {
                let mut d = InstallOptions::defaults_for(resolved_target.clone());
                d.skip_os_integration = args.no_system_integration;
                if let Some(ref lang) = args.lang_override {
                    d.language = lang.clone();
                }
                d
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
                    emit_cli_output("MinPack Setup", &err, true);
                    if args.relaunch {
                        launch_minpack(&resolved_target, None);
                    }
                    std::process::exit(1);
                }
            }
        }
        return;
    }

    // 3. Interactive Frameless Native Iced 0.14 (`tiny-skia`) Installer / Uninstaller GUI
    #[cfg(target_os = "windows")]
    let platform_specific = window::settings::PlatformSpecific {
        drag_and_drop: false,
        skip_taskbar: false,
        undecorated_shadow: true,
        corner_preference: window::settings::platform::CornerPreference::Round,
    };

    #[cfg(not(target_os = "windows"))]
    let platform_specific = window::settings::PlatformSpecific::default();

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
        platform_specific,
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
