//! Crisp inline monoline & dual-tone SVG icon library (zero missing glyphs, zero emoji).

use iced::widget::{image, svg};
use iced::{Color, ContentFit, Element, Length};
use minpack_core::FileCategory;
use std::sync::OnceLock;

const BRAND_LOGO_PNG: &[u8] = include_bytes!("../../assets/icons/128x128.png");

fn decoded_brand_logo() -> &'static image::Handle {
    static HANDLE: OnceLock<image::Handle> = OnceLock::new();
    HANDLE.get_or_init(|| {
        if let Ok(img) = ::image::load_from_memory(BRAND_LOGO_PNG) {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            image::Handle::from_rgba(w, h, rgba.into_raw())
        } else {
            image::Handle::from_bytes(BRAND_LOGO_PNG)
        }
    })
}

fn make_svg<'a>(raw: &'static [u8], size: f32, color: Option<Color>) -> svg::Svg<'a> {
    let mut w = svg(svg::Handle::from_memory(raw)).width(size).height(size);
    if let Some(c) = color {
        w = w.style(move |_, _| svg::Style { color: Some(c) });
    }
    w
}

/// Official MinLogo v2.0 mark for MinPack (synchronous RGBA handle for immediate Frame-0 rendering).
pub fn logo_icon<'a, Message: 'a>(size: f32, _color: Color) -> Element<'a, Message> {
    image::Image::new(decoded_brand_logo().clone())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .content_fit(ContentFit::Contain)
        .into()
}

pub fn folder_icon<'a>(size: f32, color: Color) -> svg::Svg<'a> {
    const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
      <path d="M2.5 5.6C2.5 4.55 3.35 3.7 4.4 3.7H7.7C8.22 3.7 8.71 3.92 9.06 4.3L9.9 5.2C10.18 5.5 10.58 5.68 11 5.68H15.6C16.65 5.68 17.5 6.53 17.5 7.58V14.4C17.5 15.45 16.65 16.3 15.6 16.3H4.4C3.35 16.3 2.5 15.45 2.5 14.4V5.6Z" fill="currentColor" fill-opacity="0.18" stroke="currentColor" stroke-width="1.4"/>
    </svg>"#;
    make_svg(RAW, size, Some(color))
}

pub fn file_icon_for_category<'a>(cat: FileCategory, size: f32, color: Color) -> svg::Svg<'a> {
    match cat {
        FileCategory::SourceCode => {
            const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
              <path d="M5 2.8H11.8L15.8 6.8V16.2C15.8 17 15.2 17.6 14.4 17.6H5C4.2 17.6 3.6 17 3.6 16.2V4.2C3.6 3.4 4.2 2.8 5 2.8Z" fill="currentColor" fill-opacity="0.14" stroke="currentColor" stroke-width="1.35"/>
              <path d="M8.1 10.4L6.5 12L8.1 13.6M11.3 10.4L12.9 12L11.3 13.6" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>
            </svg>"#;
            make_svg(RAW, size, Some(color))
        }
        FileCategory::DocumentsAndPdf => {
            const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
              <path d="M5 2.8H11.8L15.8 6.8V16.2C15.8 17 15.2 17.6 14.4 17.6H5C4.2 17.6 3.6 17 3.6 16.2V4.2C3.6 3.4 4.2 2.8 5 2.8Z" fill="currentColor" fill-opacity="0.14" stroke="currentColor" stroke-width="1.35"/>
              <path d="M6.8 10.5H12.6M6.8 13.3H10.8" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>
            </svg>"#;
            make_svg(RAW, size, Some(color))
        }
        FileCategory::ImagesAndVector => {
            const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
              <rect x="3" y="3.5" width="14" height="13" rx="2.5" fill="currentColor" fill-opacity="0.15" stroke="currentColor" stroke-width="1.35"/>
              <circle cx="7.4" cy="7.6" r="1.3" fill="currentColor"/>
              <path d="M3.6 13.8L7.4 10.2L10.3 12.8L13.1 9.8L16.4 13.4" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"/>
            </svg>"#;
            make_svg(RAW, size, Some(color))
        }
        FileCategory::Vault => lock_icon(size, color),
        FileCategory::ArchivesAndIso => {
            const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
              <rect x="3.2" y="3.2" width="13.6" height="13.6" rx="2.8" fill="currentColor" fill-opacity="0.15" stroke="currentColor" stroke-width="1.35"/>
              <path d="M10 3.5V16.5" stroke="currentColor" stroke-width="1.3" stroke-dasharray="2 2"/>
              <rect x="8.2" y="7.8" width="3.6" height="3.2" rx="0.9" fill="currentColor"/>
            </svg>"#;
            make_svg(RAW, size, Some(color))
        }
        FileCategory::Other => {
            const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
              <path d="M5 2.8H11.8L15.8 6.8V16.2C15.8 17 15.2 17.6 14.4 17.6H5C4.2 17.6 3.6 17 3.6 16.2V4.2C3.6 3.4 4.2 2.8 5 2.8Z" fill="currentColor" fill-opacity="0.12" stroke="currentColor" stroke-width="1.35"/>
            </svg>"#;
            make_svg(RAW, size, Some(color))
        }
    }
}

pub fn lock_icon<'a>(size: f32, color: Color) -> svg::Svg<'a> {
    const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
      <rect x="4" y="8.4" width="12" height="8.6" rx="2.3" fill="currentColor" fill-opacity="0.18" stroke="currentColor" stroke-width="1.45"/>
      <path d="M6.8 8.4V6.4C6.8 4.63 8.23 3.2 10 3.2C11.77 3.2 13.2 4.63 13.2 6.4V8.4" stroke="currentColor" stroke-width="1.45" stroke-linecap="round"/>
      <circle cx="10" cy="12.5" r="1.25" fill="currentColor"/>
    </svg>"#;
    make_svg(RAW, size, Some(color))
}

pub fn extract_icon<'a>(size: f32, color: Color) -> svg::Svg<'a> {
    const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
      <path d="M10 3.5V12.5M10 12.5L6.5 9M10 12.5L13.5 9" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>
      <path d="M4 14.5V15.5C4 16.33 4.67 17 5.5 17H14.5C15.33 17 16 16.33 16 15.5V14.5" stroke="currentColor" stroke-width="1.65" stroke-linecap="round"/>
    </svg>"#;
    make_svg(RAW, size, Some(color))
}

pub fn search_icon<'a>(size: f32, color: Color) -> svg::Svg<'a> {
    const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
      <circle cx="9" cy="9" r="5.5" stroke="currentColor" stroke-width="1.6"/>
      <path d="M13.3 13.3L17 17" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/>
    </svg>"#;
    make_svg(RAW, size, Some(color))
}

pub fn sparkles_icon<'a>(size: f32, color: Color) -> svg::Svg<'a> {
    const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
      <path d="M10 2.5L11.7 7.5L16.7 9.2L11.7 10.9L10 15.9L8.3 10.9L3.3 9.2L8.3 7.5L10 2.5Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/>
    </svg>"#;
    make_svg(RAW, size, Some(color))
}

pub fn shield_icon<'a>(size: f32, color: Color) -> svg::Svg<'a> {
    const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
      <path d="M10 2.6L16.2 5.1V9.7C16.2 13.7 13.5 16.5 10 17.7C6.5 16.5 3.8 13.7 3.8 9.7V5.1L10 2.6Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/>
      <path d="M7.4 10.2L9.2 12L12.8 8.2" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>
    </svg>"#;
    make_svg(RAW, size, Some(color))
}

pub fn plus_icon<'a>(size: f32, color: Color) -> svg::Svg<'a> {
    const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
      <path d="M10 4.2V15.8M4.2 10H15.8" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/>
    </svg>"#;
    make_svg(RAW, size, Some(color))
}

pub fn arrow_right_icon<'a>(size: f32, color: Color) -> svg::Svg<'a> {
    const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
      <path d="M4.5 10H15.5M15.5 10L11 5.5M15.5 10L11 14.5" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>
    </svg>"#;
    make_svg(RAW, size, Some(color))
}

pub fn arrow_left_icon<'a>(size: f32, color: Color) -> svg::Svg<'a> {
    const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
      <path d="M15.5 10H4.5M4.5 10L9 5.5M4.5 10L9 14.5" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>
    </svg>"#;
    make_svg(RAW, size, Some(color))
}

pub fn chevron_icon<'a>(size: f32, color: Color) -> svg::Svg<'a> {
    const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none">
      <path d="M6 3.8L10.2 8L6 12.2" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>
    </svg>"#;
    make_svg(RAW, size, Some(color))
}

pub fn eye_icon<'a>(size: f32, color: Color) -> svg::Svg<'a> {
    const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
      <path d="M2.4 10C4.1 6.7 6.8 5 10 5C13.2 5 15.9 6.7 17.6 10C15.9 13.3 13.2 15 10 15C6.8 15 4.1 13.3 2.4 10Z" stroke="currentColor" stroke-width="1.5"/>
      <circle cx="10" cy="10" r="2.4" stroke="currentColor" stroke-width="1.5"/>
    </svg>"#;
    make_svg(RAW, size, Some(color))
}

pub fn terminal_icon<'a>(size: f32, color: Color) -> svg::Svg<'a> {
    const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
      <rect x="2.8" y="4" width="14.4" height="12" rx="2.4" stroke="currentColor" stroke-width="1.5"/>
      <path d="M6.4 8.2L9.2 10.5L6.4 12.8M10.8 12.8H13.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>
    </svg>"#;
    make_svg(RAW, size, Some(color))
}

pub fn settings_icon<'a>(size: f32, color: Color) -> svg::Svg<'a> {
    const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
      <circle cx="10" cy="10" r="3.1" stroke="currentColor" stroke-width="1.5"/>
      <path d="M10 2.8V4.6M10 15.4V17.2M2.8 10H4.6M15.4 10H17.2M4.9 4.9L6.2 6.2M13.8 13.8L15.1 15.1M15.1 4.9L13.8 6.2M6.2 13.8L4.9 15.1" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>
    </svg>"#;
    make_svg(RAW, size, Some(color))
}

pub fn trash_icon<'a>(size: f32, color: Color) -> svg::Svg<'a> {
    const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
      <path d="M4.5 6H15.5M7.5 6V4.2C7.5 3.65 7.95 3.2 8.5 3.2H11.5C12.05 3.2 12.5 3.65 12.5 4.2V6M6 6L6.7 15.4C6.75 16.1 7.35 16.6 8.05 16.6H11.95C12.65 16.6 13.25 16.1 13.3 15.4L14 6" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>
    </svg>"#;
    make_svg(RAW, size, Some(color))
}

pub fn edit_icon<'a>(size: f32, color: Color) -> svg::Svg<'a> {
    const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
      <path d="M13.4 3.8L16.2 6.6L7.4 15.4L3.8 16.2L4.6 12.6L13.4 3.8Z" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round"/>
    </svg>"#;
    make_svg(RAW, size, Some(color))
}

pub fn hard_drive_icon<'a>(size: f32, color: Color) -> svg::Svg<'a> {
    const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
      <rect x="3" y="4.5" width="14" height="11" rx="2.4" fill="currentColor" fill-opacity="0.14" stroke="currentColor" stroke-width="1.45"/>
      <path d="M3 11.5H17" stroke="currentColor" stroke-width="1.35"/>
      <circle cx="14" cy="13.5" r="0.9" fill="currentColor"/>
    </svg>"#;
    make_svg(RAW, size, Some(color))
}

pub fn drag_icon<'a>(size: f32, color: Color) -> svg::Svg<'a> {
    const RAW: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none">
      <path d="M10 3V17M3 10H17M10 3L7.5 5.5M10 3L12.5 5.5M10 17L7.5 14.5M10 17L12.5 14.5M3 10L5.5 7.5M3 10L5.5 12.5M17 10L14.5 7.5M17 10L14.5 12.5" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>
    </svg>"#;
    make_svg(RAW, size, Some(color))
}
