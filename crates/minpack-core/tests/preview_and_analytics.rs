use minpack_core::format::RawEntry;
use minpack_core::{
    FileCategory, VfsTree, decode_image_rgba, render_pdf_page_rgba, render_svg_rgba,
};

#[test]
fn svg_ram_rasterizer_produces_valid_rgba() {
    let svg =
        br##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="80" viewBox="0 0 120 80">
        <rect x="0" y="0" width="120" height="80" rx="12" fill="#2563EB"/>
        <circle cx="60" cy="40" r="22" fill="#56D4E0"/>
    </svg>"##;

    let rendered = render_svg_rgba(svg, 240).expect("render_svg_rgba should succeed");
    assert_eq!(rendered.width, 240);
    assert_eq!(rendered.height, 160);
    assert_eq!(rendered.rgba.len(), (240 * 160 * 4) as usize);

    // Center pixel should be cyan (#56D4E0)
    let cx = 120usize;
    let cy = 80usize;
    let off = (cy * 240 + cx) * 4;
    assert_eq!(rendered.rgba[off], 0x56);
    assert_eq!(rendered.rgba[off + 1], 0xD4);
    assert_eq!(rendered.rgba[off + 2], 0xE0);
    assert_eq!(rendered.rgba[off + 3], 0xFF);

    let via_unified = decode_image_rgba(svg, "image/svg+xml", 240).unwrap();
    assert_eq!(via_unified.width, 240);
}

#[test]
fn pdf_ram_rasterizer_renders_minimal_valid_pdf() {
    // Self-contained minimal 1-page valid PDF 1.4 drawing a colored rectangle
    let minimal_pdf = b"%PDF-1.4\n\
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n\
2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n\
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >> endobj\n\
4 0 obj << /Length 36 >> stream\n\
0.1 0.4 0.9 rg 20 20 160 60 re f\n\
endstream endobj\n\
xref\n\
0 5\n\
0000000000 65535 f \n\
0000000009 00000 n \n\
0000000058 00000 n \n\
0000000115 00000 n \n\
0000000198 00000 n \n\
trailer << /Size 5 /Root 1 0 R >>\n\
startxref\n\
284\n\
%%EOF\n";

    let page = render_pdf_page_rgba(minimal_pdf, 0, 400, None)
        .expect("hayro should render minimal PDF strictly in RAM");
    assert_eq!(page.total_pages, 1);
    assert_eq!(page.page_index, 0);
    assert!(page.width >= 320);
    assert!(page.height >= 160);
    assert_eq!(page.rgba.len(), (page.width * page.height * 4) as usize);
}

#[test]
fn vfs_category_breakdown_and_treemap_analytics() {
    let entries = vec![
        RawEntry {
            id: 0,
            raw_path_bytes: b"docs/report.pdf".to_vec(),
            is_utf8_flagged: true,
            is_dir: false,
            is_symlink: false,
            uncompressed_size: 400_000,
            compressed_size: 160_000,
            modified_ts: None,
            crc32: Some(1),
            encrypted: false,
            compression_method: "Zstd".into(),
        },
        RawEntry {
            id: 1,
            raw_path_bytes: b"src/engine.rs".to_vec(),
            is_utf8_flagged: true,
            is_dir: false,
            is_symlink: false,
            uncompressed_size: 100_000,
            compressed_size: 20_000,
            modified_ts: None,
            crc32: Some(2),
            encrypted: false,
            compression_method: "Zstd".into(),
        },
        RawEntry {
            id: 2,
            raw_path_bytes: b"vault/keys.mpk".to_vec(),
            is_utf8_flagged: true,
            is_dir: false,
            is_symlink: false,
            uncompressed_size: 500_000,
            compressed_size: 400_000,
            modified_ts: None,
            crc32: None,
            encrypted: true,
            compression_method: "AES-256-GCM".into(),
        },
    ];
    let decoded = vec![
        "docs/report.pdf".to_string(),
        "src/engine.rs".to_string(),
        "vault/keys.mpk".to_string(),
    ];

    let vfs = VfsTree::build(&entries, &decoded);
    let cats = vfs.category_breakdown(true);
    assert_eq!(cats.len(), 3);
    assert_eq!(cats[0].category, FileCategory::Vault);
    assert!((cats[0].share_percent - 50.0).abs() < 0.1);

    let tiles = vfs.treemap_nodes("", true, 8);
    assert_eq!(tiles.len(), 3);
    assert_eq!(tiles[0].label, "vault/");
    assert_eq!(tiles[1].label, "docs/");
    assert_eq!(tiles[2].label, "src/");

    let filtered = vfs.filter_by_category(Some(FileCategory::SourceCode), true, 100);
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].name, "engine.rs");
}
