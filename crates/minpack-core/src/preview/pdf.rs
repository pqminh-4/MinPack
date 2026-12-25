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
    let pw_provided = password.is_some_and(|p| !p.is_empty());
    let pdf = match password {
        Some(pw) if !pw.is_empty() => hayro::hayro_syntax::Pdf::new_with_password(data, pw),
        _ => hayro::hayro_syntax::Pdf::new(data),
    }
    .map_err(|e| {
        let msg = format!("{e:?}");
        if msg.contains("Decryption") || msg.contains("Password") || msg.contains("Encrypted") {
            if pw_provided {
                CoreError::WrongPassword
            } else {
                CoreError::PasswordRequired {
                    headers_encrypted: true,
                }
            }
        } else {
            CoreError::Other(format!("Failed to decode PDF in RAM: {msg}"))
        }
    })?;

    let pages = pdf.pages();
    let total_pages = pages.len();
    if total_pages == 0 {
        return Err(CoreError::Other("PDF document has no pages".to_string()));
    }

    let clamped = page_index.min(total_pages - 1);
    let page = &pages[clamped];
    let (raw_w, raw_h) = page.render_dimensions();
    if !raw_w.is_finite() || !raw_h.is_finite() || raw_w <= 0.0 || raw_h <= 0.0 {
        return Err(CoreError::CorruptedArchive(
            "Invalid PDF page dimensions".to_string(),
        ));
    }

    // Strict pixel/memory ceiling prevents crafted giant `/MediaBox` OOM DoS
    const MAX_PDF_SIDE_PX: f32 = 4096.0;
    const MAX_PDF_PIXELS: f64 = 16_000_000.0; // <= 64 MiB RGBA
    let target_max = max_width.clamp(320, 2048) as f32;
    let max_side = raw_w.max(raw_h);
    let mut scale = (target_max / max_side)
        .min(MAX_PDF_SIDE_PX / max_side)
        .min(3.0);

    let est_pixels = (raw_w as f64 * scale as f64) * (raw_h as f64 * scale as f64);
    if est_pixels > MAX_PDF_PIXELS {
        scale *= (MAX_PDF_PIXELS / est_pixels).sqrt() as f32;
    }
    let out_w = (raw_w * scale).ceil();
    let out_h = (raw_h * scale).ceil();
    if !scale.is_finite()
        || scale <= 0.0
        || out_w < 1.0
        || out_h < 1.0
        || out_w > MAX_PDF_SIDE_PX + 1.0
        || out_h > MAX_PDF_SIDE_PX + 1.0
    {
        return Err(CoreError::CorruptedArchive(
            "PDF page dimensions exceed safe rasterization bounds".to_string(),
        ));
    }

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
