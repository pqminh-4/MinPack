#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Pure-Rust 1-File Windows Installer, Uninstaller & Silent Auto-Updater (`MinPack_X.Y.Z_x64-setup.exe`).
//! - Interactive UI: Native Iced 0.14 (`tiny-skia` CPU) Frameless COSMIC Aurora + Windows 11 Mica/Acrylic
//! - Silent Auto-Update (`--silent`): 100% Headless fast-path (never initializes GUI/windowing stack)
//! - Zero `powershell.exe` / Zero `cmd.exe` / Zero UAC / Zero NSIS / Zero WebView2

mod app;
mod backdrop;
mod engine;
mod i18n;
mod theme;
mod win_chrome;

use app::{SetupApp, WINDOW_WIDTH};
use engine::{
    InstallOptions, UninstallOptions, launch_minpack, parse_args, run_install_with_progress,
    run_uninstall_with_progress, run_uninstall_worker, show_message_box, wait_for_pid_exit,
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
        let res = if args.uninstall {
            let opts = UninstallOptions {
                target_dir: args.target_dir.clone(),
                remove_user_data: args.remove_data,
            };
            run_uninstall_with_progress(&opts, |_| {})
        } else {
            let opts = InstallOptions::defaults_for(args.target_dir.clone());
            run_install_with_progress(&opts, |_| {})
        };

        match res {
            Ok(()) => {
                if !args.uninstall && args.relaunch {
                    launch_minpack(&args.target_dir, args.updated_from.as_deref());
                }
            }
            Err(_) => {
                std::process::exit(1);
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
        transparent: true,
        position: window::Position::Centered,
        icon: load_window_icon(),
        ..Default::default()
    })
    .run();

    if let Err(err) = run_res {
        show_message_box(
            "MinPack Setup",
            &format!("Không thể khởi chạy giao diện cài đặt:\n{err}"),
            true,
        );
        std::process::exit(1);
    }
}
