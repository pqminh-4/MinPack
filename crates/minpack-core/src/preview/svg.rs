use crate::error::{CoreError, CoreResult};
use std::sync::OnceLock;

static SYSTEM_FONT_RESOLVER: OnceLock<resvg::usvg::FontdbResolver> = OnceLock::new();

#[derive(Debug, Clone)]
pub struct RenderedRgba {
    pub width: u32,
    pub height: u32,
    pub original_width: u32,
    pub original_height: u32,
    /// Straight (unpremultiplied) RGBA8 pixel buffer ready for GPU upload.
    pub rgba: Vec<u8>,
}

/// Renders an SVG document strictly inside RAM using pure-Rust `resvg` (0 temp files written).
/// Uses a process-wide lazy `FontdbResolver::system()` so SVG `<text>` elements render accurately
/// while strictly disabling external `<image href="...">` string resolution to prevent local file
/// reads and Windows SMB Net-NTLMv2 credential leaks.
pub fn render_svg_rgba(svg_bytes: &[u8], max_dim: u32) -> CoreResult<RenderedRgba> {
    let opts = resvg::usvg::Options::default();
    let mut resolvers = resvg::usvg::Resolvers {
        font: SYSTEM_FONT_RESOLVER.get_or_init(resvg::usvg::FontdbResolver::system),
        ..Default::default()
    };
    // SECURITY: Block all external file/UNC/SMB path reads via <image href="...">
    resolvers.image_href.resolve_string = Box::new(|_, _, _| None);

    let tree = resvg::usvg::Tree::from_data(svg_bytes, &opts, &resolvers)
        .map_err(|e| CoreError::Other(format!("Failed to parse SVG in RAM: {e}")))?;

    let size = tree.size();
    let src_w = size.width().max(1.0);
    let src_h = size.height().max(1.0);
    let max_d = max_dim.clamp(64, 2048) as f32;
    let scale = (max_d / src_w.max(src_h)).min(8.0);

    let out_w = (src_w * scale).round().clamp(1.0, 2048.0) as u32;
    let out_h = (src_h * scale).round().clamp(1.0, 2048.0) as u32;

    let mut pixmap = resvg::tiny_skia::Pixmap::new(out_w, out_h).ok_or_else(|| {
        CoreError::Other("Insufficient memory to allocate SVG raster buffer".to_string())
    })?;

    let transform =
        resvg::tiny_skia::Transform::from_scale(out_w as f32 / src_w, out_h as f32 / src_h);
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    // Convert premultiplied RGBA8 -> straight RGBA8 for clean alpha compositing in Iced wgpu
    let mut rgba = pixmap.take();
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3];
        if a > 0 && a < 255 {
            let af = a as u16;
            px[0] = ((px[0] as u16 * 255 + af / 2) / af).min(255) as u8;
            px[1] = ((px[1] as u16 * 255 + af / 2) / af).min(255) as u8;
            px[2] = ((px[2] as u16 * 255 + af / 2) / af).min(255) as u8;
        }
    }

    Ok(RenderedRgba {
        width: out_w,
        height: out_h,
        original_width: src_w.round().max(1.0) as u32,
        original_height: src_h.round().max(1.0) as u32,
        rgba,
    })
}
