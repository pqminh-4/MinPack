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
    let cli_paths: Vec<PathBuf> = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .collect();

    iced::application(
        move || MinPackApp::boot(cli_paths.clone()),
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
