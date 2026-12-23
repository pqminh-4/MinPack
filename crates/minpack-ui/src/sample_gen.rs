//! Debug-only Sample Archive Generator (gated behind `#[cfg(debug_assertions)]`,
//! excluded from release UI and uses `minpack-core::create_archive` with zero extra deps).

#![cfg(debug_assertions)]

use minpack_core::{CancelToken, CompressOptions, CreateFormat, NoopProgress, create_archive};
use std::path::PathBuf;

pub fn generate_vietnamese_demo_zip() -> Result<PathBuf, String> {
    let base = std::env::temp_dir().join(format!("minpack_debug_demo_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let src = base.join("src");
    std::fs::create_dir_all(src.join("Tài liệu Q4")).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(src.join("crates/minpack-core")).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(src.join("Hình ảnh Studio")).map_err(|e| e.to_string())?;

    std::fs::write(
        src.join("Tài liệu Q4/Ghi chú kiến trúc tiếng Việt.md"),
        "# MinPack v0.4.0 Native Rust Iced 0.14\n\n- 100% Native DirectX 12 (`wgpu`)\n- Real Win32 CPU Telemetry & Squarified Treemap\n- `.mpk` v2 Vault (Argon2id + HKDF-SHA256 + AES-256-GCM)\n",
    )
    .map_err(|e| e.to_string())?;

    std::fs::write(
        src.join("crates/minpack-core/parallel_engine.rs"),
        "pub fn minpack_v3() -> &'static str {\n    \"Multi-Core Rust Archiver\"\n}\n",
    )
    .map_err(|e| e.to_string())?;

    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="180" viewBox="0 0 320 180"><rect width="320" height="180" rx="16" fill="#0B1220"/><circle cx="160" cy="90" r="46" fill="#56D4E0" fill-opacity="0.28" stroke="#56D4E0" stroke-width="3"/></svg>"##;
    std::fs::write(src.join("Hình ảnh Studio/Sơ đồ MinPack.svg"), svg)
        .map_err(|e| e.to_string())?;

    let out_zip = base.join("MinPack_Debug_Demo.zip");
    let opts = CompressOptions {
        format: CreateFormat::Zip,
        level: 5,
        ..Default::default()
    };
    create_archive(
        std::slice::from_ref(&src),
        &out_zip,
        &opts,
        "debug-demo",
        &NoopProgress,
        &CancelToken::new(),
    )
    .map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&src);
    Ok(out_zip)
}
