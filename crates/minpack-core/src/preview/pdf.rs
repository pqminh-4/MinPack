use crate::error::{CoreError, CoreResult};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct RenderedPdfPage {
    pub page_index: usize,
    pub total_pages: usize,
    pub width: u32,
    pub height: u32,
    /// Straight RGBA8 pixel buffer ready for GPU upload (`iced::widget::image::Handle::from_rgba`).
    pub rgba: Vec<u8>,
}

/// Renders a single PDF page strictly inside RAM using pure-Rust `hayro` (0 temp files written).
///
/// `page_index` is 0-based and clamped to the document's page count.
/// `max_width` scales the page proportionally so HiDPI previews remain razor-sharp without OOM.
pub fn render_pdf_page_rgba(
    pdf_bytes: &[u8],
    page_index: usize,
    max_width: u32,
    password: Option<&str>,
) -> CoreResult<RenderedPdfPage> {
    let data = Arc::new(pdf_bytes.to_vec());
    let pdf = match password {
        Some(pw) if !pw.is_empty() => hayro::hayro_syntax::Pdf::new_with_password(data, pw),
        _ => hayro::hayro_syntax::Pdf::new(data),
    }
    .map_err(|e| CoreError::Other(format!("Failed to decode PDF in RAM: {e:?}")))?;

    let pages = pdf.pages();
    let total_pages = pages.len();
    if total_pages == 0 {
        return Err(CoreError::Other("PDF document has no pages".to_string()));
    }

    let clamped = page_index.min(total_pages - 1);
    let page = &pages[clamped];
    let (raw_w, raw_h) = page.render_dimensions();
    let target_max = max_width.clamp(320, 2048) as f32;
    let max_side = raw_w.max(raw_h);
    let scale = if max_side.is_finite() && max_side > 1.0 {
        (target_max / max_side).clamp(0.01, 3.0)
    } else {
        1.5
    };

    let cache = hayro::RenderCache::new();
    let interp = hayro::hayro_interpret::InterpreterSettings::default();
    let render_settings = hayro::RenderSettings::default();
    let pixmap_settings = hayro::PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: hayro::vello_cpu::color::palette::css::WHITE,
    };

    let pixmap = hayro::render(page, &cache, &interp, &render_settings, &pixmap_settings);
    let width = pixmap.width() as u32;
    let height = pixmap.height() as u32;
    // Opaque white background ensures premultiplied RGBA == straight RGBA.
    let rgba = pixmap.data_as_u8_slice().to_vec();

    Ok(RenderedPdfPage {
        page_index: clamped,
        total_pages,
        width,
        height,
        rgba,
    })
}
