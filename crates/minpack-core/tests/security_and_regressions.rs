//! Comprehensive P0/P1/P2/P3 Security & Feature Regression Test Suite for `minpack-core`.

use minpack_core::encoding::EncodingChoice;
use minpack_core::format::zip_fmt::rewrite_zip_utf8;
use minpack_core::preview::render_svg_rgba;
use minpack_core::security::{is_os_junk_entry, safe_join_file};
use minpack_core::vfs::VfsTree;
use minpack_core::{
    ArchiveFormat, ArchiveMutation, Argon2Preset, CancelToken, CompressOptions, CoreError,
    CreateFormat, ExtractOptions, ModifyOptions, NoopProgress, OpenedArchive, OverwritePolicy,
    SmartExtractMode, create_archive, detect_split_volumes, modify_archive,
};
use std::io::Write;
use std::path::Path;
use tempfile::TempDir;
use zeroize::Zeroizing;

#[test]
fn sevenz_aes_then_lzma2_compresses_well_and_rejects_wrong_password() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("repetitive.txt");
    let content = "MinPack 7-Zip LZMA2 before AES-256-CBC verification payload!\n".repeat(4000);
    std::fs::write(&src, content.as_bytes()).unwrap();

    let out_7z = dir.path().join("secret.7z");
    let opts = CompressOptions {
        format: CreateFormat::SevenZ,
        level: 5,
        password: Some(Zeroizing::new("StrongPass!2026".to_string())),
        solid: true,
        ..Default::default()
    };
    let rep = create_archive(
        &[src],
        &out_7z,
        &opts,
        "test-7z",
        &NoopProgress,
        &CancelToken::new(),
    )
    .unwrap();

    // If AES ran BEFORE LZMA2 (the old bug), ciphertext is incompressible (~100% size).
    // With [AES, LZMA2] fixed, 240 KiB of repetitive text must compress well below 15%!
    assert!(
        rep.output_bytes < rep.input_bytes / 6,
        "7z encrypted archive failed to compress (input={}, output={}) — filter order bug!",
        rep.input_bytes,
        rep.output_bytes
    );

    // Wrong password must fail
    let wrong = OpenedArchive::open(&out_7z, Some(b"WrongPassword"), None, EncodingChoice::Auto);
    assert!(wrong.is_err());

    // Correct password must extract byte-identical content
    let opened = OpenedArchive::open(
        &out_7z,
        Some(b"StrongPass!2026"),
        None,
        EncodingChoice::Auto,
    )
    .unwrap();
    let ext_dir = dir.path().join("ext");
    let ext_opts = ExtractOptions {
        mode: SmartExtractMode::Direct,
        password: Some(Zeroizing::new("StrongPass!2026".to_string())),
        ..Default::default()
    };
    opened
        .extract(
            None,
            &ext_dir,
            &ext_opts,
            "test-7z-x",
            &NoopProgress,
            &CancelToken::new(),
        )
        .unwrap();
    let extracted = std::fs::read_to_string(ext_dir.join("repetitive.txt")).unwrap();
    assert_eq!(extracted, content);
}

#[test]
fn svg_preview_blocks_external_image_href_local_file_reads() {
    let dir = TempDir::new().unwrap();
    let secret_png = dir.path().join("secret.png");
    // Write a solid bright red 16x16 PNG on disk
    let mut red = image::RgbaImage::new(16, 16);
    for p in red.pixels_mut() {
        *p = image::Rgba([255, 0, 0, 255]);
    }
    red.save(&secret_png).unwrap();

    let href = secret_png.to_string_lossy().replace('\\', "/");
    let evil_svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32">
            <rect width="32" height="32" fill="#0000FF"/>
            <image href="{href}" width="32" height="32"/>
        </svg>"##
    );
    let rendered = render_svg_rgba(evil_svg.as_bytes(), 64).unwrap();
    // Every pixel must remain blue (#0000FF), NEVER red (#FF0000) from the external file!
    assert_eq!(rendered.original_width, 32);
    assert_eq!(rendered.original_height, 32);
    let has_red = rendered
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .any(|px| px[0] > 200 && px[2] < 50);
    assert!(
        !has_red,
        "SVG external <image href> leaked local disk image!"
    );
}

#[test]
fn zip_slip_blocks_dot_rename_and_reserved_windows_names() {
    let dir = TempDir::new().unwrap();
    assert!(safe_join_file(dir.path(), ".", false).is_err());
    assert!(safe_join_file(dir.path(), "/", false).is_err());
    assert!(safe_join_file(dir.path(), "./", false).is_err());
    assert!(safe_join_file(dir.path(), "../escape.txt", false).is_err());
    assert!(safe_join_file(dir.path(), "sub/../../escape.txt", false).is_err());

    // Windows reserved names with trailing space/dots must be neutralized
    let con_spaced = safe_join_file(dir.path(), "dir/CON .txt", false).unwrap();
    let fname = con_spaced.file_name().unwrap().to_string_lossy();
    assert!(
        fname.starts_with('_'),
        "Expected neutralized CON name, got {fname}"
    );

    let conin = safe_join_file(dir.path(), "CONIN$.log", false).unwrap();
    assert!(
        conin
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with('_')
    );

    // Case-insensitive OS junk detection
    assert!(is_os_junk_entry("__macosx/foo"));
    assert!(is_os_junk_entry("sub/THUMBS.DB"));
    assert!(is_os_junk_entry("folder/.ds_store"));
    assert!(!is_os_junk_entry("folder/normal.txt"));
}

#[test]
fn mpk_v2_edge_sizes_verify_chunks_keyfile_and_dos_guards() {
    let dir = TempDir::new().unwrap();
    let src_dir = dir.path().join("src");
    std::fs::create_dir_all(&src_dir).unwrap();

    // 0-byte, exact 1 MiB boundary, and 1 MiB + 1 byte files
    let empty = Vec::new();
    let exact_1mib = vec![0x5Au8; 1024 * 1024];
    let over_1mib = vec![0xA5u8; 1024 * 1024 + 17];
    std::fs::write(src_dir.join("zero.bin"), &empty).unwrap();
    std::fs::write(src_dir.join("exact_1mib.bin"), &exact_1mib).unwrap();
    std::fs::write(src_dir.join("over_1mib.bin"), &over_1mib).unwrap();

    let keyfile = dir.path().join("vault.key");
    std::fs::write(&keyfile, b"top-secret-2fa-keyfile-material-2026").unwrap();

    let vault = dir.path().join("edge.mpk");
    let opts = CompressOptions {
        format: CreateFormat::MpkVault,
        level: 3,
        password: Some(Zeroizing::new("VaultEdge!2026".to_string())),
        keyfile_path: Some(keyfile.clone()),
        argon2_preset: Argon2Preset::Fast,
        ..Default::default()
    };
    create_archive(
        &[src_dir],
        &vault,
        &opts,
        "mpk-edge",
        &NoopProgress,
        &CancelToken::new(),
    )
    .unwrap();

    // Missing keyfile must return typed KeyfileRequired!
    let missing_kf =
        OpenedArchive::open(&vault, Some(b"VaultEdge!2026"), None, EncodingChoice::Auto);
    assert!(matches!(missing_kf, Err(CoreError::KeyfileRequired)));

    // Open with password + keyfile, verify real AEAD chunk counts, and extract byte-identical
    let opened = OpenedArchive::open(
        &vault,
        Some(b"VaultEdge!2026"),
        Some(&keyfile),
        EncodingChoice::Auto,
    )
    .unwrap();
    let total_chunks = opened.driver.total_aead_chunks();
    assert!(
        total_chunks >= 3,
        "Expected >=3 AEAD chunks, got {total_chunks}"
    );

    let vrep = opened
        .verify(
            Some(b"VaultEdge!2026"),
            "mpk-v",
            &NoopProgress,
            &CancelToken::new(),
        )
        .unwrap();
    assert!(vrep.ok, "MPK v2 verify failed: {:?}", vrep.failures);
    assert_eq!(vrep.chunks_total, total_chunks);
    assert_eq!(vrep.chunks_verified, total_chunks);

    let ext = dir.path().join("out");
    let ext_opts = ExtractOptions {
        mode: SmartExtractMode::Direct,
        password: Some(Zeroizing::new("VaultEdge!2026".to_string())),
        keyfile_path: Some(keyfile.clone()),
        ..Default::default()
    };
    opened
        .extract(
            None,
            &ext,
            &ext_opts,
            "mpk-x",
            &NoopProgress,
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(std::fs::read(ext.join("src/zero.bin")).unwrap(), empty);
    assert_eq!(
        std::fs::read(ext.join("src/exact_1mib.bin")).unwrap(),
        exact_1mib
    );
    assert_eq!(
        std::fs::read(ext.join("src/over_1mib.bin")).unwrap(),
        over_1mib
    );

    // Reject legacy MPK1 magic with UnsupportedVaultVersion(1)
    let v1_fake = dir.path().join("legacy.mpk");
    std::fs::write(&v1_fake, b"MPK1\x01\x00\x00\x00dummy-legacy-payload-bytes").unwrap();
    let v1_res = OpenedArchive::open(&v1_fake, Some(b"pw"), None, EncodingChoice::Auto);
    assert!(matches!(v1_res, Err(CoreError::UnsupportedVaultVersion(1))));

    // Reject crafted MPK2 header requesting 2 GiB Argon2id RAM (DoS cap = 512 MiB!)
    let mut raw_vault = std::fs::read(&vault).unwrap();
    // Argon2 m_cost_kib sits right after magic(4) + version(2) + flags(2) = offset 8..12
    raw_vault[8..12].copy_from_slice(&(2_000_000u32).to_le_bytes());
    let dos_vault = dir.path().join("dos.mpk");
    std::fs::write(&dos_vault, &raw_vault).unwrap();
    let dos_res = OpenedArchive::open(
        &dos_vault,
        Some(b"VaultEdge!2026"),
        Some(&keyfile),
        EncodingChoice::Auto,
    );
    assert!(
        matches!(dos_res, Err(CoreError::Crypto(_))),
        "Crafted 2 GiB Argon2id m_cost_kib header MUST be rejected before KDF, got {:?}",
        dos_res.err()
    );
}

#[test]
fn tar_rejects_encryption_and_rewrite_zip_utf8_in_place_is_safe() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("hello.txt");
    std::fs::write(&src, b"Hello MinPack!").unwrap();

    for fmt in [
        CreateFormat::TarZst,
        CreateFormat::TarGz,
        CreateFormat::TarXz,
    ] {
        let out = dir.path().join(format!("enc_{fmt:?}.tar.zst"));
        let opts = CompressOptions {
            format: fmt,
            password: Some(Zeroizing::new("pw".into())),
            ..Default::default()
        };
        let res = create_archive(
            std::slice::from_ref(&src),
            &out,
            &opts,
            "tar-enc",
            &NoopProgress,
            &CancelToken::new(),
        );
        assert!(matches!(
            res,
            Err(CoreError::EncryptionUnsupportedForFormat(_))
        ));
    }

    // Create a ZIP and rewrite UTF-8 strictly IN PLACE (`input == output`)
    let zip_path = dir.path().join("inplace.zip");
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
    let count = rewrite_zip_utf8(&zip_path, &opened.decoded_paths, &zip_path).unwrap();
    assert_eq!(count, 1);

    let reopened = OpenedArchive::open(&zip_path, None, None, EncodingChoice::Auto).unwrap();
    let data = reopened.read_entry_cached(0, None, 1024).unwrap();
    assert_eq!(&*data, b"Hello MinPack!");
}

#[test]
fn vfs_normalization_cancel_token_overwrite_policies_and_lru_over_300() {
    let dir = TempDir::new().unwrap();
    let batch_dir = dir.path().join("many");
    std::fs::create_dir_all(&batch_dir).unwrap();
    for i in 0..275usize {
        std::fs::write(
            batch_dir.join(format!("f_{i:03}.txt")),
            format!("payload-{i}"),
        )
        .unwrap();
    }

    let zip_path = dir.path().join("many.zip");
    create_archive(
        &[batch_dir],
        &zip_path,
        &CompressOptions {
            format: CreateFormat::Zip,
            ..Default::default()
        },
        "many",
        &NoopProgress,
        &CancelToken::new(),
    )
    .unwrap();

    // Exercise LRU preview cache past its 256-item capacity (regression for `put` vs `push` byte-accounting bug)
    let opened = OpenedArchive::open(&zip_path, None, None, EncodingChoice::Auto).unwrap();
    let file_ids: Vec<u32> = opened
        .vfs
        .nodes
        .iter()
        .filter_map(|n| (!n.is_dir).then_some(n.entry_id).flatten())
        .collect();
    assert_eq!(file_ids.len(), 275);
    for id in file_ids {
        let b = opened.read_entry_cached(id, None, 4096).unwrap();
        assert!(!b.is_empty());
    }

    // CancelToken pre-cancelled must abort cleanly
    let cancel = CancelToken::new();
    cancel.cancel();
    let cancel_out = dir.path().join("cancelled_out");
    let c_res = opened.extract(
        None,
        &cancel_out,
        &ExtractOptions::default(),
        "cancel-x",
        &NoopProgress,
        &cancel,
    );
    assert!(matches!(c_res, Err(CoreError::Cancelled)));

    // OverwritePolicy::Skip and OverwritePolicy::Rename
    let target = dir.path().join("ow_test");
    std::fs::create_dir_all(target.join("many")).unwrap();
    let existing = target.join("many/f_000.txt");
    std::fs::write(&existing, b"KEEP_ME").unwrap();

    opened
        .extract(
            Some(&["many/f_000.txt".to_string()]),
            &target,
            &ExtractOptions {
                mode: SmartExtractMode::Direct,
                overwrite: OverwritePolicy::Skip,
                ..Default::default()
            },
            "ow-skip",
            &NoopProgress,
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(std::fs::read(&existing).unwrap(), b"KEEP_ME");

    opened
        .extract(
            Some(&["many/f_000.txt".to_string()]),
            &target,
            &ExtractOptions {
                mode: SmartExtractMode::Direct,
                overwrite: OverwritePolicy::Rename,
                ..Default::default()
            },
            "ow-ren",
            &NoopProgress,
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(std::fs::read(&existing).unwrap(), b"KEEP_ME");
    assert_eq!(
        std::fs::read(target.join("many/f_000 (1).txt")).unwrap(),
        b"payload-0"
    );

    // VfsTree path normalization (`./a//b.txt`) and search sort-before-limit
    let entries = vec![
        minpack_core::format::RawEntry {
            id: 0,
            raw_path_bytes: b"./docs//report.txt".to_vec(),
            is_utf8_flagged: true,
            is_dir: false,
            is_symlink: false,
            uncompressed_size: 100,
            compressed_size: 50,
            modified_ts: None,
            crc32: None,
            encrypted: false,
            compression_method: "Deflate".into(),
        },
        minpack_core::format::RawEntry {
            id: 1,
            raw_path_bytes: b"docs/report_exact.txt".to_vec(),
            is_utf8_flagged: true,
            is_dir: false,
            is_symlink: false,
            uncompressed_size: 100,
            compressed_size: 50,
            modified_ts: None,
            crc32: None,
            encrypted: false,
            compression_method: "Deflate".into(),
        },
    ];
    let decoded = vec![
        "./docs//report.txt".to_string(),
        "docs/report_exact.txt".to_string(),
    ];
    let tree = VfsTree::build(&entries, &decoded);
    assert!(tree.nodes.iter().any(|n| n.path == "docs/report.txt"));
    let top1 = tree.search(".txt", true, 1);
    assert_eq!(top1.len(), 1);
}

#[test]
fn single_file_gz_zst_xz_bz2_open_preview_and_extract() {
    let dir = TempDir::new().unwrap();
    let payload = b"Pure single-file compressed payload (not a TAR archive)!\n".repeat(120);

    // .gz
    let gz_path = dir.path().join("notes.txt.gz");
    {
        let f = std::fs::File::create(&gz_path).unwrap();
        let mut enc = flate2::write::GzEncoder::new(f, flate2::Compression::default());
        enc.write_all(&payload).unwrap();
        enc.finish().unwrap();
    }
    // .zst
    let zst_path = dir.path().join("notes.txt.zst");
    {
        let f = std::fs::File::create(&zst_path).unwrap();
        let mut enc = zstd::stream::write::Encoder::new(f, 3).unwrap();
        enc.write_all(&payload).unwrap();
        enc.finish().unwrap();
    }
    // .xz
    let xz_path = dir.path().join("notes.txt.xz");
    {
        let f = std::fs::File::create(&xz_path).unwrap();
        let mut enc = liblzma::write::XzEncoder::new(f, 3);
        enc.write_all(&payload).unwrap();
        enc.finish().unwrap();
    }
    // .bz2
    let bz2_path = dir.path().join("notes.txt.bz2");
    {
        let f = std::fs::File::create(&bz2_path).unwrap();
        let mut enc = bzip2::write::BzEncoder::new(f, bzip2::Compression::default());
        enc.write_all(&payload).unwrap();
        enc.finish().unwrap();
    }

    for (path, expected_fmt) in [
        (&gz_path, ArchiveFormat::Gzip),
        (&zst_path, ArchiveFormat::Zstd),
        (&xz_path, ArchiveFormat::Xz),
        (&bz2_path, ArchiveFormat::Bzip2),
    ] {
        let opened = OpenedArchive::open(path, None, None, EncodingChoice::Auto).unwrap();
        assert_eq!(opened.driver.format(), expected_fmt);
        let bytes = opened.read_entry_cached(0, None, 1024 * 1024).unwrap();
        assert_eq!(&*bytes, &payload);

        let ext_dir = dir.path().join(format!("ext_{expected_fmt:?}"));
        opened
            .extract(
                None,
                &ext_dir,
                &ExtractOptions {
                    mode: SmartExtractMode::Direct,
                    ..Default::default()
                },
                "sf-x",
                &NoopProgress,
                &CancelToken::new(),
            )
            .unwrap();
        assert_eq!(std::fs::read(ext_dir.join("notes.txt")).unwrap(), payload);
    }
}

#[test]
fn split_volumes_roundtrip_for_zip_and_mpk() {
    let dir = TempDir::new().unwrap();
    // Create pseudo-random incompressible data (~190 KiB) so it spans 3 x 70 KiB volumes
    let mut data = vec![0u8; 190 * 1024];
    let mut state = 0xCAFE_BABEu32;
    for b in &mut data {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        *b = (state >> 24) as u8;
    }
    let src = dir.path().join("blob.bin");
    std::fs::write(&src, &data).unwrap();

    for (fmt, name, pw) in [
        (CreateFormat::Zip, "split.zip", None),
        (CreateFormat::MpkVault, "split.mpk", Some("SplitVault!2026")),
    ] {
        let out = dir.path().join(name);
        let opts = CompressOptions {
            format: fmt,
            level: 1,
            password: pw.map(|s| Zeroizing::new(s.to_string())),
            argon2_preset: Argon2Preset::Fast,
            split_size_bytes: Some(70 * 1024),
            ..Default::default()
        };
        let rep = create_archive(
            std::slice::from_ref(&src),
            &out,
            &opts,
            "split",
            &NoopProgress,
            &CancelToken::new(),
        )
        .unwrap();
        let vol1 = Path::new(&rep.output_path);
        assert!(vol1.to_string_lossy().ends_with(".001"));
        let vols = detect_split_volumes(vol1).unwrap();
        assert!(
            vols.len() >= 3,
            "Expected >=3 split volumes, got {}",
            vols.len()
        );

        let opened =
            OpenedArchive::open(vol1, pw.map(str::as_bytes), None, EncodingChoice::Auto).unwrap();
        let ext = dir.path().join(format!("ext_{name}"));
        opened
            .extract(
                None,
                &ext,
                &ExtractOptions {
                    mode: SmartExtractMode::Direct,
                    password: pw.map(|s| Zeroizing::new(s.to_string())),
                    ..Default::default()
                },
                "split-x",
                &NoopProgress,
                &CancelToken::new(),
            )
            .unwrap();
        assert_eq!(std::fs::read(ext.join("blob.bin")).unwrap(), data);
    }
}

#[test]
fn modify_archive_add_rename_delete_for_zip_mpk_and_7z() {
    let dir = TempDir::new().unwrap();
    let f1 = dir.path().join("a.txt");
    let f2 = dir.path().join("b.txt");
    let f3 = dir.path().join("c.txt");
    std::fs::write(&f1, b"alpha").unwrap();
    std::fs::write(&f2, b"beta").unwrap();
    std::fs::write(&f3, b"gamma").unwrap();

    for (fmt, fname, pw) in [
        (CreateFormat::Zip, "edit.zip", None),
        (CreateFormat::MpkVault, "edit.mpk", Some("EditVault!26")),
        (CreateFormat::SevenZ, "edit.7z", Some("Edit7z!26")),
    ] {
        let arch = dir.path().join(fname);
        create_archive(
            &[f1.clone(), f2.clone()],
            &arch,
            &CompressOptions {
                format: fmt,
                level: 3,
                password: pw.map(|s| Zeroizing::new(s.to_string())),
                argon2_preset: Argon2Preset::Fast,
                ..Default::default()
            },
            "init",
            &NoopProgress,
            &CancelToken::new(),
        )
        .unwrap();

        let mod_opts = ModifyOptions {
            level: 3,
            password: pw.map(|s| Zeroizing::new(s.to_string())),
            argon2_preset: Argon2Preset::Fast,
            ..Default::default()
        };
        let rep = modify_archive(
            &arch,
            &[
                ArchiveMutation::AddFiles {
                    inputs: vec![f3.clone()],
                    target_dir: "extra".to_string(),
                },
                ArchiveMutation::RenamePath {
                    from: "a.txt".to_string(),
                    to: "renamed_a.txt".to_string(),
                },
                ArchiveMutation::DeletePaths(vec!["b.txt".to_string()]),
            ],
            &mod_opts,
            "mod",
            &NoopProgress,
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(rep.added_count, 1);
        assert_eq!(rep.renamed_count, 1);
        assert_eq!(rep.deleted_count, 1);

        let opened =
            OpenedArchive::open(&arch, pw.map(str::as_bytes), None, EncodingChoice::Auto).unwrap();
        let names: Vec<&str> = opened
            .vfs
            .nodes
            .iter()
            .filter(|n| !n.is_dir)
            .map(|n| n.path.as_str())
            .collect();
        assert!(
            names.contains(&"renamed_a.txt"),
            "missing renamed_a.txt in {names:?}"
        );
        assert!(
            names.contains(&"extra/c.txt"),
            "missing extra/c.txt in {names:?}"
        );
        assert!(
            !names.contains(&"b.txt"),
            "b.txt should be deleted in {names:?}"
        );
    }
}

#[test]
fn nested_archive_opens_strictly_in_ram() {
    let dir = TempDir::new().unwrap();
    let secret = dir.path().join("inner_doc.txt");
    std::fs::write(&secret, b"Nested RAM archive works with zero temp files!").unwrap();

    let inner_zip = dir.path().join("inner.zip");
    create_archive(
        &[secret],
        &inner_zip,
        &CompressOptions {
            format: CreateFormat::Zip,
            ..Default::default()
        },
        "inner",
        &NoopProgress,
        &CancelToken::new(),
    )
    .unwrap();

    let outer_mpk = dir.path().join("outer.mpk");
    create_archive(
        &[inner_zip],
        &outer_mpk,
        &CompressOptions {
            format: CreateFormat::MpkVault,
            password: Some(Zeroizing::new("OuterPass!26".into())),
            argon2_preset: Argon2Preset::Fast,
            ..Default::default()
        },
        "outer",
        &NoopProgress,
        &CancelToken::new(),
    )
    .unwrap();

    let outer = OpenedArchive::open(
        &outer_mpk,
        Some(b"OuterPass!26"),
        None,
        EncodingChoice::Auto,
    )
    .unwrap();
    let inner_bytes = outer
        .read_entry_cached(0, Some(b"OuterPass!26"), 8 * 1024 * 1024)
        .unwrap();
    let nested =
        OpenedArchive::open_from_bytes("inner.zip", inner_bytes, None, None, EncodingChoice::Auto)
            .unwrap();
    let doc_bytes = nested.read_entry_cached(0, None, 1024 * 1024).unwrap();
    assert_eq!(
        &*doc_bytes,
        b"Nested RAM archive works with zero temp files!"
    );
}
