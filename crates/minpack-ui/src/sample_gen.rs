//! Built-in realistic Vietnamese Archive Sample Generator for instant 1-click live testing
//! of Mojibake Auto-Repair, Zero-Extract RAM PDF/Image/SVG/Code Preview, Sunburst & Treemap.

use minpack_core::format::zip_fmt;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;

/// Generates a real multi-folder `.zip` archive containing:
/// - Legacy CP1258 / Double-UTF8 Vietnamese filenames (triggers live Mojibake Auto-Repair!)
/// - A real valid PDF document (rendered strictly in RAM by `hayro`)
/// - A real procedural high-res 3D-shaded PNG image (rendered strictly in RAM by `iced::widget::image`)
/// - A real vector SVG architecture diagram (rendered strictly in RAM by `resvg`)
/// - Real Rust source code (syntax-highlighted by `iced_highlighter`)
/// - Real Vietnamese Markdown documentation (rendered by `iced::widget::markdown`)
pub fn generate_vietnamese_demo_zip() -> Result<PathBuf, String> {
    let out_path = std::env::temp_dir().join("MinPack_Studio_2026_Demo.zip");

    let png_bytes = generate_studio_glass_png(520, 300);
    let pdf_bytes = generate_report_pdf();
    let svg_bytes = generate_architecture_svg();
    let rust_code = r#"use rayon::prelude::*;
use minpack_core::encoding::EncodingChoice;
use minpack_core::{ExtractOptions, OpenedArchive};

/// Giải nén đa nhân trực tiếp qua Rayon ThreadPool
/// Tự động chuẩn hóa tên tệp tiếng Việt CP1258 / NFD -> UTF-8 NFC
pub fn extract_fast_vietnamese(archive_path: &std::path::Path, dest: &std::path::Path) -> Result<u64, String> {
    let opened = OpenedArchive::open(archive_path, None, None, EncodingChoice::Auto)
        .map_err(|e| e.to_string())?;

    println!("Đã phát hiện bảng mã: {}", opened.encoding_report.detected_encoding);
    println!("Tổng số tệp: {}", opened.vfs.summary.total_files);

    let report = opened
        .extract(
            None,
            dest,
            &ExtractOptions::default(),
            "demo-extract",
            &minpack_core::NoopProgress,
            &minpack_core::CancelToken::new(),
        )
        .map_err(|e| e.to_string())?;

    Ok(report.files_extracted)
}
"#;
    let markdown_doc = "# Báo Cáo Kiến Trúc MinPack Native Iced 0.14\n\n\
## Điểm nổi bật kỹ thuật\n\n\
- **100% Native Rust + DirectX 12 (`wgpu`)**: Không dùng WebView2, khởi động dưới 120ms, RAM chỉ ~22 MB.\n\
- **Tự sửa lỗi vỡ font tiếng Việt**: Hỗ trợ CP1258, Double-UTF8 (CP1252/CP437), macOS NFD → NFC, Shift-JIS, GB18030, TCVN3.\n\
- **Xem trước trực tiếp trong RAM**: Ảnh 4K/WebP/PNG/SVG (`resvg`), PDF (`hayro`), mã nguồn 60+ ngôn ngữ (`iced_highlighter`) với **0 tệp rác** trên đĩa.\n\
- **Két sắt `.mpk` Argon2id + AES-256-GCM**: Phân khối 1 MiB AEAD, giấu hoàn toàn tên tệp, hỗ trợ 2FA Keyfile và `zeroize`.\n\n\
> Mẹo: Nhấn `Ctrl+Shift+T` để chuyển nóng giữa **COSMIC Aurora**, **Obsidian Prism**, **Swiss Porcelain**, và **Hyperion Vault**!\n";

    let contract_text = "CỘNG HÒA XÃ HỘI CHỦ NGHĨA VIỆT NAM\nĐộc lập - Tự do - Hạnh phúc\n\nHỢP ĐỒNG THIẾT KẾ PHẦN MỀM NATIVE RUST\nDự án: MinPack Archiver v0.1 (Iced 0.14 + DirectX 12)\nTrạng thái kiểm thử: 100% tiếng Việt chuẩn Unicode NFC.\n";

    let json_manifest = r#"{
  "project": "MinPack Native Iced 0.14",
  "engine": "wgpu-dx12",
  "webview2": false,
  "formats": ["zip", "7z", "rar", "tar.zst", "iso", "mpk"],
  "encodingRepair": ["CP1258", "Double-UTF8", "NFD->NFC", "Shift-JIS", "TCVN3"],
  "benchmarkMbPerSec": {
    "zipZstdUnpack": 2909.1,
    "zipDeflateUnpack": 3200.0,
    "tarZstUnpack": 1777.8,
    "mpkVaultUnpack": 1280.0
  }
}"#;

    // Build a genuine ZIP where Vietnamese entries intentionally carry Double-UTF8 mojibake
    // (exactly like archives created by mismatched CP1252 Windows tools) so our real
    // `minpack-core` Mojibake Auto-Repair engine detects and repairs them automatically!
    let file = File::create(&out_path).map_err(|e| format!("Không thể tạo kho mẫu: {e}"))?;
    let mut writer = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    // Double-encode a UTF-8 string through Windows-1252 so `try_reverse_double_utf8` detects & fixes it cleanly!
    let double_utf8 = |clean_vn: &str| -> String {
        let (cow, _, _) = encoding_rs::WINDOWS_1252.decode(clean_vn.as_bytes());
        cow.into_owned()
    };

    let entries: Vec<(String, Vec<u8>)> = vec![
        (
            double_utf8("Tài liệu Q4/Báo cáo tài chính Q4-2026.pdf"),
            pdf_bytes,
        ),
        (
            double_utf8("Tài liệu Q4/Hợp đồng thiết kế sản phẩm.txt"),
            contract_text.as_bytes().to_vec(),
        ),
        (
            double_utf8("Tài liệu Q4/Ghi chú kiến trúc tiếng Việt.md"),
            markdown_doc.as_bytes().to_vec(),
        ),
        (
            double_utf8("Hình ảnh Studio/Tĩnh vật Thủy tinh 3D 4K.png"),
            png_bytes,
        ),
        (
            double_utf8("Hình ảnh Studio/Sơ đồ kiến trúc MinPack.svg"),
            svg_bytes,
        ),
        (
            "crates/minpack-core/parallel_engine.rs".to_string(),
            rust_code.as_bytes().to_vec(),
        ),
        (
            "crates/minpack-core/manifest.json".to_string(),
            json_manifest.as_bytes().to_vec(),
        ),
        (
            "crates/minpack-core/README.md".to_string(),
            markdown_doc.as_bytes().to_vec(),
        ),
    ];

    for (name, data) in entries {
        writer
            .start_file(&name, opts)
            .map_err(|e| format!("Lỗi ghi mục ZIP: {e}"))?;
        writer
            .write_all(&data)
            .map_err(|e| format!("Lỗi ghi dữ liệu ZIP: {e}"))?;
    }
    writer.finish().map_err(|e| format!("Lỗi đóng ZIP: {e}"))?;
    let _ = zip_fmt::ZipDriver::open(&out_path).map_err(|e| e.to_string())?;
    Ok(out_path)
}

/// Raytraces a smooth 3D glass & vermilion ceramic still-life directly into PNG bytes in RAM.
fn generate_studio_glass_png(w: u32, h: u32) -> Vec<u8> {
    let mut img = image::RgbaImage::new(w, h);
    let norm = |v: [f32; 3]| -> [f32; 3] {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let light1 = norm([0.62, 0.92, 0.56]);
    let spheres = [
        ([-0.34f32, 0.12, -2.50], 0.78f32, [0.10f32, 0.48, 0.94], true),
        ([0.86, -0.20, -2.14], 0.44, [0.98, 0.28, 0.10], false),
        ([-1.14, -0.28, -2.90], 0.36, [0.22, 0.26, 0.34], false),
    ];

    let aspect = w as f32 / h as f32;
    for y in 0..h {
        for x in 0..w {
            let u = ((x as f32 + 0.5) / w as f32 * 2.0 - 1.0) * aspect * 0.54;
            let v = (1.0 - (y as f32 + 0.5) / h as f32 * 2.0) * 0.54;
            let ro = [0.0f32, 0.14, 0.35];
            let rd = norm([u, v - 0.04, -1.0]);

            let mut best_t = 1e9f32;
            let mut hit_idx: Option<usize> = None;
            let mut hit_n = [0.0f32; 3];

            for (i, (c, r, _, _)) in spheres.iter().enumerate() {
                let oc = [ro[0] - c[0], ro[1] - c[1], ro[2] - c[2]];
                let b = dot(oc, rd);
                let cv = dot(oc, oc) - r * r;
                let disc = b * b - cv;
                if disc > 0.0 {
                    let t = -b - disc.sqrt();
                    if t > 0.01 && t < best_t {
                        best_t = t;
                        hit_idx = Some(i);
                        let hit_p = [ro[0] + rd[0] * t, ro[1] + rd[1] * t, ro[2] + rd[2] * t];
                        hit_n = norm([hit_p[0] - c[0], hit_p[1] - c[1], hit_p[2] - c[2]]);
                    }
                }
            }

            let col = if let Some(idx) = hit_idx {
                let (_, _, base, glass) = spheres[idx];
                let ndl = dot(hit_n, light1).max(0.0);
                let view = [-rd[0], -rd[1], -rd[2]];
                let hvec = norm([light1[0] + view[0], light1[1] + view[1], light1[2] + view[2]]);
                let spec = dot(hit_n, hvec).max(0.0).powf(if glass { 96.0 } else { 36.0 });
                let fres = (1.0 - dot(hit_n, view).max(0.0)).powf(2.6);
                [
                    base[0] * (0.28 + 0.72 * ndl) + spec * 0.95 + fres * 0.25,
                    base[1] * (0.28 + 0.72 * ndl) + spec * 0.95 + fres * 0.35,
                    base[2] * (0.28 + 0.72 * ndl) + spec * 0.95 + fres * 0.45,
                ]
            } else if rd[1] < -0.001 {
                let tf = (-0.66 - ro[1]) / rd[1];
                let fp = [ro[0] + rd[0] * tf, -0.66, ro[2] + rd[2] * tf];
                let cd = ((fp[0] + 0.16).powi(2) + (fp[2] + 2.45).powi(2)).sqrt();
                let caustic = (-cd * cd * 4.5).exp() * 0.35;
                let fade = (-((fp[0].powi(2) + (fp[2] + 2.5).powi(2)).sqrt()) * 0.15).exp();
                [
                    (0.86 + caustic * 0.2) * fade + 0.92 * (1.0 - fade),
                    (0.88 + caustic * 0.55) * fade + 0.94 * (1.0 - fade),
                    (0.92 + caustic * 0.95) * fade + 0.97 * (1.0 - fade),
                ]
            } else {
                let t = (rd[1] * 0.5 + 0.5).clamp(0.0, 1.0);
                [0.86 + 0.11 * t, 0.89 + 0.09 * t, 0.94 + 0.05 * t]
            };

            let to_u8 = |v: f32| (v.clamp(0.0, 1.0).powf(1.0 / 2.1) * 255.0) as u8;
            img.put_pixel(x, y, image::Rgba([to_u8(col[0]), to_u8(col[1]), to_u8(col[2]), 255]));
        }
    }

    let mut out = std::io::Cursor::new(Vec::new());
    let _ = img.write_to(&mut out, image::ImageFormat::Png);
    out.into_inner()
}

/// Generates a clean 2-page valid PDF report rendered strictly in RAM by `hayro`.
fn generate_report_pdf() -> Vec<u8> {
    let page1_stream = "\
0.97 0.98 0.99 rg 0 0 595 842 re f\n\
0.05 0.09 0.16 rg 36 710 523 92 re f\n\
0.34 0.83 0.88 rg 56 768 180 6 re f\n\
BT /F1 20 Tf 1 1 1 rg 56 740 Td (MINPACK BENCHMARK REPORT 2026) Tj ET\n\
BT /F1 11 Tf 0.65 0.92 0.96 rg 56 722 Td (Native Rust Iced 0.14 + DirectX 12 wgpu | Zero WebView2) Tj ET\n\
0.15 0.39 0.92 rg 36 560 162 115 re f\n\
0.06 0.66 0.51 rg 216 560 162 115 re f\n\
0.96 0.72 0.25 rg 396 560 163 115 re f\n\
BT /F1 22 Tf 1 1 1 rg 52 630 Td (3,200 MB/s) Tj ET\n\
BT /F1 10 Tf 0.9 0.95 1 rg 52 606 Td (ZIP Deflate MT Unpack) Tj ET\n\
BT /F1 22 Tf 1 1 1 rg 232 630 Td (2,909 MB/s) Tj ET\n\
BT /F1 10 Tf 0.9 1 0.95 rg 232 606 Td (ZIP + Zstd MT Unpack) Tj ET\n\
BT /F1 22 Tf 0.1 0.06 0.02 rg 412 630 Td (1,280 MB/s) Tj ET\n\
BT /F1 10 Tf 0.15 0.1 0.04 rg 412 606 Td (Argon2id + AES-GCM) Tj ET\n\
0.88 0.91 0.95 rg 36 470 523 26 re f\n\
0.22 0.74 0.97 rg 36 470 475 26 re f\n\
BT /F1 11 Tf 0.08 0.12 0.20 rg 36 504 Td (Throughput Comparison - 16 CPU Threads Rust Core) Tj ET\n\
0.88 0.91 0.95 rg 36 425 523 26 re f\n\
0.51 0.55 0.97 rg 36 425 360 26 re f\n\
0.88 0.91 0.95 rg 36 380 523 26 re f\n\
0.96 0.72 0.25 rg 36 380 230 26 re f\n\
BT /F1 10 Tf 0.35 0.42 0.52 rg 36 72 Td (Page 1 of 2 - Rendered directly in RAM with pure-Rust hayro) Tj ET\n";

    let page2_stream = "\
0.97 0.98 0.99 rg 0 0 595 842 re f\n\
0.10 0.13 0.22 rg 36 710 523 92 re f\n\
0.96 0.72 0.25 rg 56 768 180 6 re f\n\
BT /F1 20 Tf 1 1 1 rg 56 740 Td (SECURITY & MOJIBAKE AUDIT) Tj ET\n\
BT /F1 11 Tf 0.99 0.86 0.48 rg 56 722 Td (Argon2id v1.3 + HKDF-SHA256 + 1 MiB AES-256-GCM + BLAKE3) Tj ET\n\
0.08 0.52 0.36 rg 36 560 523 110 re f\n\
BT /F1 16 Tf 1 1 1 rg 56 632 Td (ALL INTEGRITY CHECKS PASSED - ZERO TEMP FILES) Tj ET\n\
BT /F1 11 Tf 0.85 1 0.92 rg 56 604 Td (Zip-Slip Guard: ON | Zip-Bomb Guard: ON | CP1258 -> UTF-8 NFC: ON) Tj ET\n\
BT /F1 10 Tf 0.35 0.42 0.52 rg 36 72 Td (Page 2 of 2 - MinPack Core v0.1.0 Pure Rust) Tj ET\n";

    let mut pdf = Vec::new();
    let mut offsets = vec![0usize];

    pdf.extend_from_slice(b"%PDF-1.4\n");

    let push_obj = |buf: &mut Vec<u8>, offs: &mut Vec<usize>, num: usize, body: &str| {
        offs.push(buf.len());
        buf.extend_from_slice(format!("{num} 0 obj\n{body}\nendobj\n").as_bytes());
    };

    push_obj(&mut pdf, &mut offsets, 1, "<< /Type /Catalog /Pages 2 0 R >>");
    push_obj(&mut pdf, &mut offsets, 2, "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>");
    push_obj(
        &mut pdf,
        &mut offsets,
        3,
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 7 0 R >> >> /Contents 4 0 R >>",
    );
    push_obj(
        &mut pdf,
        &mut offsets,
        4,
        &format!("<< /Length {} >>\nstream\n{page1_stream}endstream", page1_stream.len()),
    );
    push_obj(
        &mut pdf,
        &mut offsets,
        5,
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 7 0 R >> >> /Contents 6 0 R >>",
    );
    push_obj(
        &mut pdf,
        &mut offsets,
        6,
        &format!("<< /Length {} >>\nstream\n{page2_stream}endstream", page2_stream.len()),
    );
    push_obj(
        &mut pdf,
        &mut offsets,
        7,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    );

    let xref_pos = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n", offsets.len()).as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for off in &offsets[1..] {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            offsets.len()
        )
        .as_bytes(),
    );
    pdf
}

fn generate_architecture_svg() -> Vec<u8> {
    br##"<svg xmlns="http://www.w3.org/2000/svg" width="560" height="320" viewBox="0 0 560 320">
      <defs>
        <linearGradient id="bg" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0%" stop-color="#0B1220"/>
          <stop offset="100%" stop-color="#13203A"/>
        </linearGradient>
        <linearGradient id="acc" x1="0" y1="0" x2="1" y2="0">
          <stop offset="0%" stop-color="#56D4E0"/>
          <stop offset="100%" stop-color="#38BDF8"/>
        </linearGradient>
      </defs>
      <rect width="560" height="320" rx="18" fill="url(#bg)"/>
      <rect x="28" y="28" width="504" height="72" rx="12" fill="#17243D" stroke="#56D4E0" stroke-width="1.5"/>
      <circle cx="62" cy="64" r="16" fill="url(#acc)"/>
      <rect x="94" y="48" width="180" height="12" rx="6" fill="#E2E8F0"/>
      <rect x="94" y="68" width="260" height="8" rx="4" fill="#67E8F9" fill-opacity="0.7"/>
      <rect x="28" y="122" width="154" height="168" rx="12" fill="#131E33" stroke="#38BDF8" stroke-opacity="0.45"/>
      <rect x="202" y="122" width="156" height="168" rx="12" fill="#131E33" stroke="#A78BFA" stroke-opacity="0.45"/>
      <rect x="378" y="122" width="154" height="168" rx="12" fill="#131E33" stroke="#F5B942" stroke-opacity="0.45"/>
      <circle cx="105" cy="186" r="34" fill="none" stroke="#56D4E0" stroke-width="10" stroke-dasharray="150 64"/>
      <rect x="224" y="156" width="112" height="12" rx="4" fill="#A78BFA" fill-opacity="0.8"/>
      <rect x="224" y="180" width="90" height="10" rx="4" fill="#60A5FA" fill-opacity="0.65"/>
      <rect x="224" y="202" width="104" height="10" rx="4" fill="#34D399" fill-opacity="0.65"/>
      <rect x="406" y="160" width="98" height="74" rx="10" fill="#F5B942" fill-opacity="0.22" stroke="#F5B942" stroke-width="2"/>
      <circle cx="455" cy="197" r="12" fill="#F5B942"/>
    </svg>"##
        .to_vec()
}
