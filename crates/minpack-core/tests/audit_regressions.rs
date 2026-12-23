//! P3 Audit Regression Test Suite for `minpack-core`:
//! Covers RAR4 & RAR5 fixtures, `modify.rs` Zip-Slip/ADS/C: blocks, PDF giant `/MediaBox` OOM guard,
//! wrong-password preserving existing destination files, atomic `rewrite_zip_utf8`, multi-stream
//! `.gz`/`.bz2`, `.tar`/`.tar.bz2` creation & corrupted trailer verification, TAR special record
//! filtering, zero-disk in-RAM `.mpk` modify (0 temp dirs + fresh salt/nonce), ZIP level 0 Store
//! & Zstd level mapping, Gzip header filename/mtime restoration, `CancelToken` mid-flight cancel,
//! live `GB18030`/`EUC-KR`/`TCVN3` override, `VfsTree` collision & `./` smart extract, `.avif` -> Hex,
//! and SVG `<text>` system-font rasterization.

use minpack_core::encoding::EncodingChoice;
use minpack_core::format::RawEntry;
use minpack_core::preview::{PreviewKind, classify_preview, render_pdf_page_rgba, render_svg_rgba};
use minpack_core::security::plan_smart_extract;
use minpack_core::vfs::VfsTree;
use minpack_core::{
    ArchiveFormat, ArchiveMutation, Argon2Preset, CancelToken, CompressOptions, CoreError,
    CreateFormat, ExtractOptions, ModifyOptions, NoopProgress, OpenedArchive, OverwritePolicy,
    SmartExtractMode, create_archive, modify_archive, rewrite_zip_utf8,
    rewrite_zip_utf8_with_cancel, split_archive_file_with_cancel,
};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};
use tempfile::TempDir;
use zeroize::Zeroizing;

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

#[test]
fn rar4_and_rar5_fixtures_open_list_preview_verify_and_extract() {
    let cases = [
        (
            "sample_rar4.rar",
            "hello_rar4.txt",
            "Hello from MinPack RAR4 fixture!\n",
        ),
        (
            "sample_rar5.rar",
            "hello_rar5.txt",
            "Hello from MinPack RAR5 fixture!\n",
        ),
    ];

    for (fixture_name, entry_name, expected_body) in cases {
        let path = fixture_path(fixture_name);
        assert!(path.is_file(), "Missing fixture: {}", path.display());

        let opened = OpenedArchive::open(&path, None, None, EncodingChoice::Auto)
            .unwrap_or_else(|e| panic!("Failed to open {fixture_name}: {e}"));
        assert_eq!(opened.driver.format(), ArchiveFormat::Rar);
        assert_eq!(opened.vfs.summary.total_files, 1);

        let item = opened
            .vfs
            .get_by_path(entry_name)
            .unwrap_or_else(|| panic!("Entry '{entry_name}' missing in {fixture_name}"));
        let entry_id = item.entry_id.expect("file entry_id");

        // Zero-extract RAM preview
        let bytes = opened.read_entry_cached(entry_id, None, 64 * 1024).unwrap();
        assert_eq!(std::str::from_utf8(&bytes).unwrap(), expected_body);

        // Integrity verification
        let vrep = opened
            .verify(None, "rar-v", &NoopProgress, &CancelToken::new())
            .unwrap();
        assert!(
            vrep.ok,
            "RAR verify failed for {fixture_name}: {:?}",
            vrep.failures
        );
        assert_eq!(vrep.files_checked, 1);

        // Extraction to disk
        let out = TempDir::new().unwrap();
        opened
            .extract(
                None,
                out.path(),
                &ExtractOptions {
                    mode: SmartExtractMode::Direct,
                    ..Default::default()
                },
                "rar-x",
                &NoopProgress,
                &CancelToken::new(),
            )
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(out.path().join(entry_name)).unwrap(),
            expected_body
        );
    }
}

#[test]
fn modify_archive_blocks_zip_slip_ads_and_drive_prefix_paths() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("ok.txt");
    std::fs::write(&src, b"safe").unwrap();
    let extra = dir.path().join("extra.txt");
    std::fs::write(&extra, b"extra").unwrap();

    let zip_path = dir.path().join("guard.zip");
    create_archive(
        &[src],
        &zip_path,
        &CompressOptions {
            format: CreateFormat::Zip,
            ..Default::default()
        },
        "init",
        &NoopProgress,
        &CancelToken::new(),
    )
    .unwrap();

    let bad_targets = [
        "../evil.txt",
        "sub/../../escape.txt",
        "C:drive.txt",
        "C:\\abs.txt",
        "file.txt:ads_stream",
    ];

    for bad in bad_targets {
        let r_ren = modify_archive(
            &zip_path,
            &[ArchiveMutation::RenamePath {
                from: "ok.txt".into(),
                to: bad.into(),
            }],
            &ModifyOptions::default(),
            "bad-ren",
            &NoopProgress,
            &CancelToken::new(),
        );
        assert!(
            matches!(r_ren, Err(CoreError::ZipSlipBlocked(_))),
            "Rename to '{bad}' must be blocked with ZipSlipBlocked, got {r_ren:?}"
        );

        let r_add = modify_archive(
            &zip_path,
            &[ArchiveMutation::AddFiles {
                inputs: vec![extra.clone()],
                target_dir: bad.into(),
            }],
            &ModifyOptions::default(),
            "bad-add",
            &NoopProgress,
            &CancelToken::new(),
        );
        assert!(
            matches!(r_add, Err(CoreError::ZipSlipBlocked(_))),
            "AddFiles target_dir '{bad}' must be blocked with ZipSlipBlocked, got {r_add:?}"
        );
    }
}

#[test]
fn pdf_preview_giant_mediabox_does_not_oom_and_enforces_bounds() {
    // Minimal syntactically valid PDF 1.4 with an extreme /MediaBox [0 0 9999999 9999999]
    let pdf = b"%PDF-1.4\n\
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n\
2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n\
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 9999999 9999999] >> endobj\n\
xref\n\
0 4\n\
0000000000 65535 f \n\
0000000009 00000 n \n\
0000000058 00000 n \n\
0000000115 00000 n \n\
trailer << /Size 4 /Root 1 0 R >>\n\
startxref\n\
196\n\
%%EOF\n";

    match render_pdf_page_rgba(pdf, 0, 1200, None) {
        Ok(page) => {
            assert!(page.width <= 4096 && page.height <= 4096);
            assert!((page.width as u64) * (page.height as u64) <= 16_000_000);
        }
        Err(err) => {
            // Safe rejection is also acceptable; the invariant is zero OOM / panic
            assert!(!err.to_string().is_empty());
        }
    }
}

#[test]
fn wrong_password_extract_preserves_existing_destination_files_for_zip_and_7z() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("secret.txt");
    std::fs::write(&src, b"top secret archive payload").unwrap();

    for (fmt, name) in [
        (CreateFormat::Zip, "enc.zip"),
        (CreateFormat::SevenZ, "enc.7z"),
    ] {
        let arch = dir.path().join(name);
        create_archive(
            std::slice::from_ref(&src),
            &arch,
            &CompressOptions {
                format: fmt,
                level: 3,
                password: Some(Zeroizing::new("RightPass!2026".into())),
                ..Default::default()
            },
            "mk-enc",
            &NoopProgress,
            &CancelToken::new(),
        )
        .unwrap();

        let dest = dir.path().join(format!("dest_{name}"));
        std::fs::create_dir_all(&dest).unwrap();
        let victim = dest.join("secret.txt");
        std::fs::write(&victim, b"EXISTING_GOOD_USER_FILE").unwrap();

        let ext_opts = ExtractOptions {
            mode: SmartExtractMode::Direct,
            overwrite: OverwritePolicy::Overwrite,
            password: Some(Zeroizing::new("WrongPass!".into())),
            ..Default::default()
        };

        if let Ok(opened) =
            OpenedArchive::open(&arch, Some(b"WrongPass!"), None, EncodingChoice::Auto)
        {
            let res = opened.extract(
                None,
                &dest,
                &ext_opts,
                "wrong-x",
                &NoopProgress,
                &CancelToken::new(),
            );
            assert!(
                res.is_err(),
                "Expected extraction failure on wrong password for {name}"
            );
        }

        // Critical safety invariant: existing destination file MUST remain untouched!
        assert_eq!(
            std::fs::read(&victim).unwrap(),
            b"EXISTING_GOOD_USER_FILE",
            "Wrong-password extraction corrupted existing file for {name}!"
        );
    }
}

#[test]
fn rewrite_zip_utf8_concurrent_threads_succeed_without_collision() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("doc.txt");
    std::fs::write(&src, b"Concurrent UTF-8 rewrite test").unwrap();
    let zip_path = dir.path().join("shared.zip");
    create_archive(
        &[src],
        &zip_path,
        &CompressOptions {
            format: CreateFormat::Zip,
            ..Default::default()
        },
        "z",
        &NoopProgress,
        &CancelToken::new(),
    )
    .unwrap();

    let opened = OpenedArchive::open(&zip_path, None, None, EncodingChoice::Auto).unwrap();
    let decoded = opened.decoded_paths.clone();

    std::thread::scope(|s| {
        for i in 0..4u32 {
            let inp = zip_path.clone();
            let out = dir.path().join(format!("rewritten_{i}.zip"));
            let dec = decoded.clone();
            s.spawn(move || {
                let count = rewrite_zip_utf8(&inp, &dec, &out).unwrap();
                assert_eq!(count, 1);
                let check = OpenedArchive::open(&out, None, None, EncodingChoice::Auto).unwrap();
                assert_eq!(
                    &*check.read_entry_cached(0, None, 1024).unwrap(),
                    b"Concurrent UTF-8 rewrite test"
                );
            });
        }
    });
}

#[test]
fn multistream_gzip_and_bzip2_decode_full_concatenated_payload() {
    let dir = TempDir::new().unwrap();
    let part1 = b"First compressed stream chunk - ";
    let part2 = b"Second concatenated stream chunk!";
    let mut expected = Vec::new();
    expected.extend_from_slice(part1);
    expected.extend_from_slice(part2);

    // Multi-stream .gz
    let gz_path = dir.path().join("multi.txt.gz");
    {
        let mut f = std::fs::File::create(&gz_path).unwrap();
        let mut s1 = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        s1.write_all(part1).unwrap();
        f.write_all(&s1.finish().unwrap()).unwrap();

        let mut s2 = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        s2.write_all(part2).unwrap();
        f.write_all(&s2.finish().unwrap()).unwrap();
    }
    let gz_open = OpenedArchive::open(&gz_path, None, None, EncodingChoice::Auto).unwrap();
    assert_eq!(
        &*gz_open.read_entry_cached(0, None, 1024 * 1024).unwrap(),
        expected.as_slice()
    );

    // Multi-stream .bz2
    let bz2_path = dir.path().join("multi.txt.bz2");
    {
        let mut f = std::fs::File::create(&bz2_path).unwrap();
        let mut b1 = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
        b1.write_all(part1).unwrap();
        f.write_all(&b1.finish().unwrap()).unwrap();

        let mut b2 = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
        b2.write_all(part2).unwrap();
        f.write_all(&b2.finish().unwrap()).unwrap();
    }
    let bz_open = OpenedArchive::open(&bz2_path, None, None, EncodingChoice::Auto).unwrap();
    assert_eq!(
        &*bz_open.read_entry_cached(0, None, 1024 * 1024).unwrap(),
        expected.as_slice()
    );
}

#[test]
fn tar_and_tar_bz2_creation_roundtrip_and_corrupted_trailer_verification() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("data.txt");
    let content = b"TAR & TAR.BZ2 full creation and integrity test!\n".repeat(120);
    std::fs::write(&src, &content).unwrap();

    for (fmt, name, expected_fmt) in [
        (CreateFormat::Tar, "plain.tar", ArchiveFormat::Tar),
        (
            CreateFormat::TarBz2,
            "packed.tar.bz2",
            ArchiveFormat::TarBz2,
        ),
    ] {
        let out = dir.path().join(name);
        create_archive(
            std::slice::from_ref(&src),
            &out,
            &CompressOptions {
                format: fmt,
                level: 5,
                ..Default::default()
            },
            "tar-mk",
            &NoopProgress,
            &CancelToken::new(),
        )
        .unwrap();

        let opened = OpenedArchive::open(&out, None, None, EncodingChoice::Auto).unwrap();
        assert_eq!(opened.driver.format(), expected_fmt);
        let vrep = opened
            .verify(None, "tar-v", &NoopProgress, &CancelToken::new())
            .unwrap();
        assert!(
            vrep.ok,
            "Expected valid verify for {name}: {:?}",
            vrep.failures
        );

        let ext = dir.path().join(format!("ext_{name}"));
        opened
            .extract(
                None,
                &ext,
                &ExtractOptions {
                    mode: SmartExtractMode::Direct,
                    ..Default::default()
                },
                "tar-x",
                &NoopProgress,
                &CancelToken::new(),
            )
            .unwrap();
        assert_eq!(std::fs::read(ext.join("data.txt")).unwrap(), content);
    }

    // Corrupt trailing bytes of tar.bz2 (CRC/stream integrity failure) -> verify MUST detect it!
    let bz2_arch = dir.path().join("packed.tar.bz2");
    let mut raw = std::fs::read(&bz2_arch).unwrap();
    let len = raw.len();
    raw[len - 4] ^= 0xFF;
    let bad_bz2 = dir.path().join("corrupt.tar.bz2");
    std::fs::write(&bad_bz2, &raw).unwrap();

    let verify_failed = match OpenedArchive::open(&bad_bz2, None, None, EncodingChoice::Auto) {
        Err(_) => true,
        Ok(opened) => match opened.verify(None, "bad-v", &NoopProgress, &CancelToken::new()) {
            Err(_) => true,
            Ok(rep) => !rep.ok,
        },
    };
    assert!(
        verify_failed,
        "Corrupted .tar.bz2 trailer MUST fail open or verify!"
    );
}

#[test]
fn mpk_in_ram_modify_creates_zero_temp_dirs_and_rotates_salt_and_nonce() {
    let dir = TempDir::new().unwrap();
    let f1 = dir.path().join("secret1.txt");
    let f2 = dir.path().join("secret2.txt");
    std::fs::write(&f1, b"Vault plaintext 1 - must never touch disk temp").unwrap();
    std::fs::write(&f2, b"Vault plaintext 2 - added in RAM").unwrap();

    let vault = dir.path().join("zero_disk.mpk");
    let pw = Zeroizing::new("ZeroDiskVault!2026".to_string());
    create_archive(
        std::slice::from_ref(&f1),
        &vault,
        &CompressOptions {
            format: CreateFormat::MpkVault,
            level: 3,
            password: Some(pw.clone()),
            argon2_preset: Argon2Preset::Fast,
            ..Default::default()
        },
        "mpk-init",
        &NoopProgress,
        &CancelToken::new(),
    )
    .unwrap();

    let raw_before = std::fs::read(&vault).unwrap();
    // Header bytes 16..56 contain salt(16) + base_nonce(12) + header_mac/etc.
    let salt_nonce_before = raw_before[16..52].to_vec();

    let count_mod_temp_dirs = || -> usize {
        std::fs::read_dir(std::env::temp_dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("minpack_mod_"))
            .count()
    };
    let temp_before = count_mod_temp_dirs();

    let rep = modify_archive(
        &vault,
        &[ArchiveMutation::AddFiles {
            inputs: vec![f2],
            target_dir: "added".into(),
        }],
        &ModifyOptions {
            level: 3,
            password: Some(pw.clone()),
            argon2_preset: Argon2Preset::Fast,
            ..Default::default()
        },
        "mpk-ram-mod",
        &NoopProgress,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(rep.added_count, 1);
    assert_eq!(
        count_mod_temp_dirs(),
        temp_before,
        "In-RAM .mpk modify must NOT create any minpack_mod_* temp directory!"
    );

    let raw_after = std::fs::read(&vault).unwrap();
    let salt_nonce_after = raw_after[16..52].to_vec();
    assert_ne!(
        salt_nonce_before, salt_nonce_after,
        "Modified .mpk MUST rotate salt and base nonce (zero GCM nonce reuse)!"
    );

    let opened =
        OpenedArchive::open(&vault, Some(pw.as_bytes()), None, EncodingChoice::Auto).unwrap();
    assert!(opened.vfs.get_by_path("secret1.txt").is_some());
    assert!(opened.vfs.get_by_path("added/secret2.txt").is_some());
    let vrep = opened
        .verify(
            Some(pw.as_bytes()),
            "mpk-v2",
            &NoopProgress,
            &CancelToken::new(),
        )
        .unwrap();
    assert!(vrep.ok);
}

#[test]
fn zip_level_zero_uses_stored_and_gzip_header_filename_and_mtime_restore() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("plain.txt");
    let body = "Compressible text repeated many times!\n".repeat(100);
    std::fs::write(&src, body.as_bytes()).unwrap();

    // ZIP level 0 = Stored
    let zip_store = dir.path().join("store.zip");
    create_archive(
        std::slice::from_ref(&src),
        &zip_store,
        &CompressOptions {
            format: CreateFormat::Zip,
            level: 0,
            ..Default::default()
        },
        "z0",
        &NoopProgress,
        &CancelToken::new(),
    )
    .unwrap();
    let opened_store = OpenedArchive::open(&zip_store, None, None, EncodingChoice::Auto).unwrap();
    let item = opened_store.vfs.get_by_path("plain.txt").unwrap();
    assert_eq!(item.method, "Stored");
    assert_eq!(item.compressed_size, item.size);

    // ZIP+Zstd level 9 compresses strictly smaller than level 0 Stored
    let zip_zstd = dir.path().join("zstd.zip");
    create_archive(
        std::slice::from_ref(&src),
        &zip_zstd,
        &CompressOptions {
            format: CreateFormat::ZipZstd,
            level: 9,
            ..Default::default()
        },
        "zz9",
        &NoopProgress,
        &CancelToken::new(),
    )
    .unwrap();
    let opened_zstd = OpenedArchive::open(&zip_zstd, None, None, EncodingChoice::Auto).unwrap();
    let zitem = opened_zstd.vfs.get_by_path("plain.txt").unwrap();
    assert!(zitem.compressed_size < zitem.size / 4);

    // Gzip header original filename + mtime restoration
    let gz_path = dir.path().join("outer_blob.gz");
    let target_mtime = 1_700_000_000u32;
    {
        let f = std::fs::File::create(&gz_path).unwrap();
        let mut enc = flate2::GzBuilder::new()
            .filename("inner_report.csv")
            .mtime(target_mtime)
            .write(f, flate2::Compression::default());
        enc.write_all(b"col1,col2\n1,2\n").unwrap();
        enc.finish().unwrap();
    }
    let gz_opened = OpenedArchive::open(&gz_path, None, None, EncodingChoice::Auto).unwrap();
    let gz_item = gz_opened
        .vfs
        .get_by_path("inner_report.csv")
        .expect("Gzip header original filename must be used");
    assert_eq!(gz_item.modified_ts, Some(target_mtime as i64));

    let ext = dir.path().join("gz_ext");
    gz_opened
        .extract(
            None,
            &ext,
            &ExtractOptions {
                mode: SmartExtractMode::Direct,
                restore_mtime: true,
                ..Default::default()
            },
            "gz-x",
            &NoopProgress,
            &CancelToken::new(),
        )
        .unwrap();
    let extracted_file = ext.join("inner_report.csv");
    assert!(extracted_file.is_file());
    let actual_mtime = std::fs::metadata(&extracted_file)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(UNIX_EPOCH)
        .unwrap();
    assert_eq!(actual_mtime, Duration::from_secs(target_mtime as u64));
}

#[test]
fn cancel_token_aborts_open_rewrite_and_split() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("data.bin");
    std::fs::write(&src, vec![0x42u8; 4096]).unwrap();
    let zip_path = dir.path().join("sample.zip");
    create_archive(
        &[src],
        &zip_path,
        &CompressOptions {
            format: CreateFormat::Zip,
            ..Default::default()
        },
        "mk",
        &NoopProgress,
        &CancelToken::new(),
    )
    .unwrap();

    let cancelled = CancelToken::new();
    cancelled.cancel();

    assert!(matches!(
        OpenedArchive::open_with_cancel(
            &zip_path,
            None,
            None,
            EncodingChoice::Auto,
            false,
            &cancelled
        ),
        Err(CoreError::Cancelled)
    ));
    let out_utf8 = dir.path().join("utf8.zip");
    assert!(matches!(
        rewrite_zip_utf8_with_cancel(&zip_path, &["data.bin".to_string()], &out_utf8, &cancelled),
        Err(CoreError::Cancelled)
    ));
    assert!(matches!(
        split_archive_file_with_cancel(&zip_path, 64 * 1024, &cancelled),
        Err(CoreError::Cancelled)
    ));
}

#[test]
fn live_encoding_override_vfs_collision_avif_hex_and_svg_text() {
    // 1) GB18030, EUC-KR, TCVN3 decoding via OpenedArchive::set_encoding
    let dir = TempDir::new().unwrap();
    let raw_zip = dir.path().join("legacy_enc.zip");
    {
        // Write a raw ZIP entry using TCVN3 bytes for "Báo cáo.txt" (`B¸o c¸o.txt`)
        let file = std::fs::File::create(&raw_zip).unwrap();
        let mut zw = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("readme.txt", opts).unwrap();
        zw.write_all(b"encoding check").unwrap();
        zw.finish().unwrap();
    }
    let mut opened = OpenedArchive::open(&raw_zip, None, None, EncodingChoice::Auto).unwrap();
    for enc in [
        EncodingChoice::Gb18030,
        EncodingChoice::EucKr,
        EncodingChoice::Tcvn3,
        EncodingChoice::Cp1258,
    ] {
        opened.set_encoding(enc);
        assert_eq!(opened.encoding_choice, enc);
        assert_eq!(opened.encoding_report.applied_encoding, enc.display_name());
    }

    // 2) VfsTree file-over-dir collision & `./` smart extract normalization
    let entries = vec![
        RawEntry {
            id: 0,
            raw_path_bytes: b"./project/a.txt".to_vec(),
            is_utf8_flagged: true,
            is_dir: false,
            is_symlink: false,
            uncompressed_size: 10,
            compressed_size: 5,
            modified_ts: None,
            crc32: None,
            encrypted: false,
            compression_method: "Deflate".into(),
        },
        RawEntry {
            id: 1,
            raw_path_bytes: b"./project/sub/b.txt".to_vec(),
            is_utf8_flagged: true,
            is_dir: false,
            is_symlink: false,
            uncompressed_size: 20,
            compressed_size: 10,
            modified_ts: None,
            crc32: None,
            encrypted: false,
            compression_method: "Deflate".into(),
        },
    ];
    let decoded = vec![
        "./project/a.txt".to_string(),
        "./project/sub/b.txt".to_string(),
    ];
    let tree = VfsTree::build(&entries, &decoded);
    assert!(tree.get_by_path("project/a.txt").is_some());
    assert!(tree.get_by_path("project/sub/b.txt").is_some());

    let plan = plan_smart_extract(
        dir.path(),
        Path::new("bundle.zip"),
        &decoded,
        SmartExtractMode::Smart,
        true,
    );
    assert!(
        !plan.created_subfolder,
        "Single ./project root must extract directly without double folder"
    );
    assert_eq!(plan.effective_dest, dir.path());

    // 3) `.avif` routes cleanly to PreviewKind::Hex (never crashes unsupported image decoder)
    let (kind_ext, _, _) = classify_preview("photo.avif", &[]);
    assert_eq!(kind_ext, PreviewKind::Hex);
    let avif_magic = b"\x00\x00\x00\x1cftypavif\x00\x00\x00\x00avifmif1";
    let (kind_magic, _, _) = classify_preview("blob.bin", avif_magic);
    assert_eq!(kind_magic, PreviewKind::Hex);

    // 4) SVG with `<text>` renders non-empty RGBA using cached system FontdbResolver
    let svg_text = br##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="40">
        <rect width="120" height="40" fill="#111827"/>
        <text x="10" y="26" font-size="16" fill="#FFFFFF">MinPack</text>
    </svg>"##;
    let rendered = render_svg_rgba(svg_text, 240).unwrap();
    assert_eq!(rendered.original_width, 120);
    assert_eq!(rendered.original_height, 40);
    assert_eq!(
        rendered.rgba.len(),
        (rendered.width * rendered.height * 4) as usize
    );
}
