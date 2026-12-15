#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod canvas;
mod i18n;
mod message;
mod platform;
mod sample_gen;
mod shader;
mod theme;
mod views;

use app::MinPackApp;
use iced::{Size, window};
use std::path::PathBuf;

fn load_app_icon() -> Option<window::Icon> {
    const ICON_PNG: &[u8] = include_bytes!("../assets/icons/128x128.png");
    let img = image::load_from_memory(ICON_PNG).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    window::icon::from_rgba(img.into_raw(), w, h).ok()
}

fn main() -> iced::Result {
    // Clean any `.old` / `.bak` binaries left over from a prior self-update
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            minpack_updater::cleanup_old_update_files(dir);
        }
    }

    let mut cli_paths: Vec<PathBuf> = Vec::new();
    let mut updated_from: Option<String> = None;

    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--updated-from" {
            updated_from = args.next().map(|v| v.to_string_lossy().to_string());
        } else {
            let p = PathBuf::from(arg);
            if p.exists() {
                cli_paths.push(p);
            }
        }
    }

    iced::application(
        move || MinPackApp::boot(cli_paths.clone(), updated_from.clone()),
        MinPackApp::update,
        MinPackApp::view,
    )
    .title(MinPackApp::title)
    .theme(MinPackApp::iced_theme)
    .subscription(MinPackApp::subscription)
    .window(window::Settings {
        size: Size::new(1380.0, 840.0),
        min_size: Some(Size::new(1040.0, 680.0)),
        position: window::Position::Centered,
        icon: load_app_icon(),
        ..Default::default()
    })
    .run()
}
