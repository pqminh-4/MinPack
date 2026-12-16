pub mod pdf;
pub mod svg;

use crate::encoding::{EncodingChoice, decode_text_preview};
use crate::error::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};
use std::io::Cursor;

pub use pdf::{RenderedPdfPage, render_pdf_page_rgba};
pub use svg::{RenderedRgba, render_svg_rgba};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PreviewKind {
    Image,
    Code,
    Pdf,
    Markdown,
    Json,
    Csv,
    Audio,
    Video,
    NestedArchive,
    Hex,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewMetadata {
    pub entry_id: u32,
    pub path: String,
    pub name: String,
    pub size: u64,
    pub kind: PreviewKind,
    pub mime: String,
    pub language: Option<String>,
    pub text_encoding: Option<String>,
    pub truncated: bool,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
}

/// Classifies an entry for in-archive preview using both magic bytes and file extension.
pub fn classify_preview(name: &str, magic_sample: &[u8]) -> (PreviewKind, String, Option<String>) {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();

    // Check magic bytes first for accurate MIME detection
    if let Some(kind) = infer::get(magic_sample) {
        let mime = kind.mime_type();
        if mime == "application/pdf" {
            return (PreviewKind::Pdf, mime.to_string(), None);
        }
        if mime.starts_with("image/") {
            return (PreviewKind::Image, mime.to_string(), None);
        }
        if mime.starts_with("audio/") {
            return (PreviewKind::Audio, mime.to_string(), None);
        }
        if mime.starts_with("video/") {
            return (PreviewKind::Video, mime.to_string(), None);
        }
    }

    // Check nested archive extensions
    if matches!(
        ext.as_str(),
        "zip"
            | "7z"
            | "rar"
            | "tar"
            | "zst"
            | "tzst"
            | "gz"
            | "tgz"
            | "xz"
            | "txz"
            | "bz2"
            | "tbz2"
            | "iso"
            | "udf"
            | "mpk"
            | "jar"
            | "apk"
            | "cbz"
            | "cbr"
            | "docx"
            | "xlsx"
            | "pptx"
    ) {
        return (
            PreviewKind::NestedArchive,
            "application/x-archive".to_string(),
            None,
        );
    }

    match ext.as_str() {
        "pdf" => (PreviewKind::Pdf, "application/pdf".to_string(), None),
        "svg" => (PreviewKind::Image, "image/svg+xml".to_string(), None),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "bmp" | "ico" | "tif" | "tiff"
        | "tga" | "qoi" | "ppm" | "pgm" => {
            let mime = match ext.as_str() {
                "jpg" | "jpeg" => "image/jpeg",
                "gif" => "image/gif",
                "webp" => "image/webp",
                "avif" => "image/avif",
                "bmp" => "image/bmp",
                "ico" => "image/x-icon",
                "tif" | "tiff" => "image/tiff",
                "tga" => "image/x-tga",
                "qoi" => "image/qoi",
                "ppm" | "pgm" => "image/x-portable-anymap",
                _ => "image/png",
            };
            (PreviewKind::Image, mime.to_string(), None)
        }
        "mp3" | "wav" | "ogg" | "flac" | "m4a" | "aac" | "opus" => {
            (PreviewKind::Audio, format!("audio/{ext}"), None)
        }
        "mp4" | "webm" | "mkv" | "mov" | "ogv" => {
            let mime = if ext == "webm" {
                "video/webm"
            } else {
                "video/mp4"
            };
            (PreviewKind::Video, mime.to_string(), None)
        }
        "md" | "markdown" | "mdx" => (
            PreviewKind::Markdown,
            "text/markdown".to_string(),
            Some("markdown".to_string()),
        ),
        "json" | "jsonc" | "jsonl" => (
            PreviewKind::Json,
            "application/json".to_string(),
            Some("json".to_string()),
        ),
        "csv" | "tsv" => (
            PreviewKind::Csv,
            "text/csv".to_string(),
            Some("csv".to_string()),
        ),
        _ => {
            if let Some(lang) = extension_to_shiki_lang(&ext, name) {
                return (
                    PreviewKind::Code,
                    "text/plain; charset=utf-8".to_string(),
                    Some(lang.to_string()),
                );
            }
            // Heuristic: if sample looks like clean text (no NUL bytes, <5% control bytes), show as text!
            if is_likely_text(magic_sample) {
                return (
                    PreviewKind::Code,
                    "text/plain; charset=utf-8".to_string(),
                    Some("plaintext".to_string()),
                );
            }
            (
                PreviewKind::Hex,
                "application/octet-stream".to_string(),
                None,
            )
        }
    }
}

/// If the image format is not natively supported by WebView2 (TIFF, TGA, QOI, PNM),
/// transcodes it in RAM to PNG bytes without touching the disk.
pub fn normalize_image_for_webview(
    bytes: &[u8],
    mime: &str,
) -> (Vec<u8>, String, Option<(u32, u32)>) {
    if mime == "image/svg+xml" {
        return (bytes.to_vec(), mime.to_string(), None);
    }

    let dims = image::load_from_memory(bytes)
        .ok()
        .map(|img| (img.width(), img.height()));

    let natively_supported = matches!(
        mime,
        "image/png"
            | "image/jpeg"
            | "image/gif"
            | "image/webp"
            | "image/avif"
            | "image/bmp"
            | "image/x-icon"
    );

    if natively_supported {
        return (bytes.to_vec(), mime.to_string(), dims);
    }

    // Transcode TIFF / TGA / QOI / PNM in memory to PNG
    if let Ok(img) = image::load_from_memory(bytes) {
        let w = img.width();
        let h = img.height();
        let mut out = Cursor::new(Vec::new());
        if img.write_to(&mut out, image::ImageFormat::Png).is_ok() {
            return (out.into_inner(), "image/png".to_string(), Some((w, h)));
        }
    }

    (bytes.to_vec(), mime.to_string(), dims)
}

/// Decodes any supported raster or SVG image strictly in RAM into straight RGBA8 pixels
/// ready for zero-copy GPU texture upload (`iced::widget::image::Handle::from_rgba`).
/// Enforces strict image dimension & allocation limits to prevent image-bomb OOMs.
pub fn decode_image_rgba(bytes: &[u8], mime: &str, max_dim: u32) -> CoreResult<RenderedRgba> {
    if (mime == "image/svg+xml" || bytes.starts_with(b"<svg") || bytes.starts_with(b"<?xml"))
        && let Ok(svg_img) = render_svg_rgba(bytes, max_dim)
    {
        return Ok(svg_img);
    }

    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| CoreError::Other(format!("Failed to detect image format in RAM: {e}")))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);

    let dyn_img = reader
        .decode()
        .map_err(|e| CoreError::Other(format!("Failed to decode image in RAM: {e}")))?;

    let (orig_w, orig_h) = (dyn_img.width(), dyn_img.height());
    let limit = max_dim.clamp(128, 4096);
    let resized = if orig_w > limit || orig_h > limit {
        dyn_img.thumbnail(limit, limit)
    } else {
        dyn_img
    };

    let rgba_img = resized.to_rgba8();
    Ok(RenderedRgba {
        width: rgba_img.width(),
        height: rgba_img.height(),
        original_width: orig_w,
        original_height: orig_h,
        rgba: rgba_img.into_raw(),
    })
}

/// Decodes bytes to text with optional encoding override for the Code/Markdown/JSON/CSV viewers.
pub fn decode_preview_text(
    bytes: &[u8],
    encoding_override: Option<EncodingChoice>,
) -> (String, String) {
    decode_text_preview(bytes, encoding_override)
}

fn is_likely_text(sample: &[u8]) -> bool {
    if sample.is_empty() {
        return true;
    }
    // Recognize Windows UTF-16 LE/BE BOM text files before NUL-byte rejection
    if sample.starts_with(&[0xFF, 0xFE]) || sample.starts_with(&[0xFE, 0xFF]) {
        return true;
    }
    let check = &sample[..sample.len().min(4096)];
    if check.contains(&0) {
        return false;
    }
    let bad_ctrl = check
        .iter()
        .filter(|&&b| b < 0x20 && !matches!(b, b'\n' | b'\r' | b'\t' | 0x0C))
        .count();
    (bad_ctrl as f32 / check.len() as f32) < 0.03
}

fn extension_to_shiki_lang(ext: &str, name: &str) -> Option<&'static str> {
    let lower_name = name.to_ascii_lowercase();
    if lower_name == "dockerfile" || lower_name.ends_with(".dockerfile") {
        return Some("dockerfile");
    }
    if lower_name == "makefile" || lower_name == "cmakelists.txt" {
        return Some("makefile");
    }
    match ext {
        "rs" => Some("rust"),
        "ts" => Some("typescript"),
        "tsx" => Some("tsx"),
        "js" | "mjs" | "cjs" => Some("javascript"),
        "jsx" => Some("jsx"),
        "py" | "pyw" => Some("python"),
        "go" => Some("go"),
        "c" | "h" => Some("c"),
        "cpp" | "cc" | "cxx" | "hpp" | "hxx" => Some("cpp"),
        "cs" => Some("csharp"),
        "java" => Some("java"),
        "kt" | "kts" => Some("kotlin"),
        "swift" => Some("swift"),
        "rb" => Some("ruby"),
        "php" => Some("php"),
        "html" | "htm" => Some("html"),
        "css" => Some("css"),
        "scss" | "sass" => Some("scss"),
        "xml" | "plist" | "csproj" | "xaml" | "manifest" => Some("xml"),
        "yaml" | "yml" => Some("yaml"),
        "toml" => Some("toml"),
        "ini" | "cfg" | "conf" | "env" => Some("ini"),
        "sql" => Some("sql"),
        "sh" | "bash" | "zsh" => Some("bash"),
        "ps1" | "psm1" => Some("powershell"),
        "bat" | "cmd" => Some("bat"),
        "lua" => Some("lua"),
        "zig" => Some("zig"),
        "vue" => Some("vue"),
        "svelte" => Some("svelte"),
        "graphql" | "gql" => Some("graphql"),
        "diff" | "patch" => Some("diff"),
        "txt" | "log" | "gitignore" | "editorconfig" | "license" | "readme" => Some("plaintext"),
        _ => None,
    }
}
