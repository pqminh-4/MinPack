use minpack_core::encoding::{EncodingChoice, decode_archive_paths};
use minpack_core::format::RawEntry;
use minpack_core::security::{ZipBombGuard, plan_smart_extract, sanitize_archive_path};
use minpack_core::{
    CancelToken, CompressOptions, CoreError, CreateFormat, ExtractOptions, NoopProgress,
    OpenedArchive, SmartExtractMode, create_archive, rewrite_zip_utf8,
};
use std::fs;
use std::io::Write;
use std::path::Path;
use tempfile::tempdir;
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

/// Helper to encode a Unicode string into raw Windows-1258 bytes (matching legacy Windows Vietnamese ZIPs).
fn encode_cp1258(s: &str) -> Vec<u8> {
    // CP1258 represents Vietnamese tones as separate combining bytes following the base vowel!
    // Decompose NFD selectively for tone marks while keeping ă/â/ê/ô/ơ/ư/đ intact,
    // or use encoding_rs::WINDOWS_1258::encode on tone-decomposed text!
    let mut prepared = String::new();
    for c in s.chars() {
        let decomposed = match c {
            'à' => "a\u{0300}",
            'á' => "a\u{0301}",
            'ả' => "a\u{0309}",
            'ã' => "a\u{0303}",
            'ạ' => "a\u{0323}",
            'ằ' => "ă\u{0300}",
            'ắ' => "ă\u{0301}",
            'ẳ' => "ă\u{0309}",
            'ẵ' => "ă\u{0303}",
            'ặ' => "ă\u{0323}",
            'ầ' => "â\u{0300}",
            'ấ' => "â\u{0301}",
            'ẩ' => "â\u{0309}",
            'ẫ' => "â\u{0303}",
            'ậ' => "â\u{0323}",
            'è' => "e\u{0300}",
            'é' => "e\u{0301}",
            'ẻ' => "e\u{0309}",
            'ẽ' => "e\u{0303}",
            'ẹ' => "e\u{0323}",
            'ề' => "ê\u{0300}",
            'ế' => "ê\u{0301}",
            'ể' => "ê\u{0309}",
            'ễ' => "ê\u{0303}",
            'ệ' => "ê\u{0323}",
            'ì' => "i\u{0300}",
            'í' => "i\u{0301}",
            'ỉ' => "i\u{0309}",
            'ĩ' => "i\u{0303}",
            'ị' => "i\u{0323}",
            'ò' => "o\u{0300}",
            'ó' => "o\u{0301}",
            'ỏ' => "o\u{0309}",
            'õ' => "o\u{0303}",
            'ọ' => "o\u{0323}",
            'ồ' => "ô\u{0300}",
            'ố' => "ô\u{0301}",
            'ổ' => "ô\u{0309}",
            'ỗ' => "ô\u{0303}",
            'ộ' => "ô\u{0323}",
            'ờ' => "ơ\u{0300}",
            'ớ' => "ơ\u{0301}",
            'ở' => "ơ\u{0309}",
            'ỡ' => "ơ\u{0303}",
            'ợ' => "ơ\u{0323}",
            'ù' => "u\u{0300}",
            'ú' => "u\u{0301}",
            'ủ' => "u\u{0309}",
            'ũ' => "u\u{0303}",
            'ụ' => "u\u{0323}",
            'ừ' => "ư\u{0300}",
            'ứ' => "ư\u{0301}",
            'ử' => "ư\u{0309}",
            'ữ' => "ư\u{0303}",
            'ự' => "ư\u{0323}",
            'ỳ' => "y\u{0300}",
            'ý' => "y\u{0301}",
            'ỷ' => "y\u{0309}",
            'ỹ' => "y\u{0303}",
            'ỵ' => "y\u{0323}",
            'À' => "A\u{0300}",
            'Á' => "A\u{0301}",
            'Ả' => "A\u{0309}",
            'Ã' => "A\u{0303}",
            'Ạ' => "A\u{0323}",
            'Ằ' => "Ă\u{0300}",
            'Ắ' => "Ă\u{0301}",
            'Ẳ' => "Ă\u{0309}",
            'Ẵ' => "Ă\u{0303}",
            'Ặ' => "Ă\u{0323}",
            'Ầ' => "Â\u{0300}",
            'Ấ' => "Â\u{0301}",
            'Ẩ' => "Â\u{0309}",
            'Ẫ' => "Â\u{0303}",
            'Ậ' => "Â\u{0323}",
            'È' => "E\u{0300}",
            'É' => "E\u{0301}",
            'Ẻ' => "E\u{0309}",
            'Ẽ' => "E\u{0303}",
            'Ẹ' => "E\u{0323}",
            'Ề' => "Ê\u{0300}",
            'Ế' => "Ê\u{0301}",
            'Ể' => "Ê\u{0309}",
            'Ễ' => "Ê\u{0303}",
            'Ệ' => "Ê\u{0323}",
            'Ò' => "O\u{0300}",
            'Ó' => "O\u{0301}",
            'Ỏ' => "O\u{0309}",
            'Õ' => "O\u{0303}",
            'Ọ' => "O\u{0323}",
            'Ồ' => "Ô\u{0300}",
            'Ố' => "Ô\u{0301}",
            'Ổ' => "Ô\u{0309}",
            'Ỗ' => "Ô\u{0303}",
            'Ộ' => "Ô\u{0323}",
            'Ờ' => "Ơ\u{0300}",
            'Ớ' => "Ơ\u{0301}",
            'Ở' => "Ơ\u{0309}",
            'Ỡ' => "Ơ\u{0303}",
            'Ợ' => "Ơ\u{0323}",
            'Ù' => "U\u{0300}",
            'Ú' => "U\u{0301}",
            'Ủ' => "U\u{0309}",
            'Ũ' => "U\u{0303}",
            'Ụ' => "U\u{0323}",
            'Ừ' => "Ư\u{0300}",
            'Ứ' => "Ư\u{0301}",
            'Ử' => "Ư\u{0309}",
            'Ữ' => "Ư\u{0303}",
            'Ự' => "Ư\u{0323}",
            _ => {
                prepared.push(c);
                continue;
            }
        };
        prepared.push_str(decomposed);
    }
    let (cow, _, _) = encoding_rs::WINDOWS_1258.encode(&prepared);
    cow.into_owned()
}

fn make_raw_entry(id: u32, raw_bytes: Vec<u8>, is_utf8: bool) -> RawEntry {
    RawEntry {
        id,
        raw_path_bytes: raw_bytes,
        is_utf8_flagged: is_utf8,
        is_dir: false,
        is_symlink: false,
        uncompressed_size: 100,
        compressed_size: 50,
        modified_ts: None,
        crc32: None,
        encrypted: false,
        compression_method: "Deflated".to_string(),
    }
}

#[test]
fn test_vietnamese_cp1258_auto_repair() {
    let expected = vec![
        "Báo cáo tài chính/Hợp đồng thuê nhà.pdf",
        "Đề cương ôn tập/Tiếng Việt có dấu đầy đủ.txt",
        "Hồ sơ nhân sự/Nguyễn Văn Trường.docx",
    ];
    let entries: Vec<RawEntry> = expected
        .iter()
        .enumerate()
        .map(|(i, s)| make_raw_entry(i as u32, encode_cp1258(s), false))
        .collect();

    let (decoded, report) = decode_archive_paths(&entries, EncodingChoice::Auto);
    assert!(report.was_repaired, "Expected CP1258 repair flag");
    assert!(
        report.detected_encoding.contains("CP1258"),
        "Expected CP1258, got: {}",
        report.detected_encoding
    );
    assert_eq!(decoded, expected);
}

#[test]
fn test_macos_nfd_normalization() {
    let original_nfc = "Tài liệu tiếng Việt/Đồ án tốt nghiệp.pdf";
    let macos_nfd: String = original_nfc.nfd().collect();
    assert_ne!(macos_nfd, original_nfc);

    let entries = vec![make_raw_entry(0, macos_nfd.into_bytes(), true)];
    let (decoded, report) = decode_archive_paths(&entries, EncodingChoice::Auto);
    assert!(report.was_repaired);
    assert_eq!(report.nfd_normalized_count, 1);
    assert_eq!(decoded[0], original_nfc);
}

#[test]
fn test_double_encoded_utf8_cp1252_and_cp437_mojibake() {
    // Classic Windows/Zalo/Drive double-encoded UTF-8 via CP1252:
    let clean1 = "Tiếng Việt/Báo cáo tổng kết.docx";
    let (cp1252_mojibake, _, _) = encoding_rs::WINDOWS_1252.decode(clean1.as_bytes());
    assert_ne!(cp1252_mojibake.as_ref(), clean1);

    let entries1 = vec![make_raw_entry(0, cp1252_mojibake.as_bytes().to_vec(), true)];
    let (decoded1, report1) = decode_archive_paths(&entries1, EncodingChoice::Auto);
    assert!(report1.was_repaired);
    assert_eq!(report1.double_utf8_fixed_count, 1);
    assert_eq!(decoded1[0], clean1);

    // Classic DOS/7-Zip CP437 double-encoded UTF-8 (`Hß╗ìc tß║¡p`):
    let clean2 = "Học tập/Kết quả thi đại học.txt";
    let cp437_mojibake = minpack_core::encoding::codepages::decode_cp437(clean2.as_bytes());
    let entries2 = vec![make_raw_entry(0, cp437_mojibake.into_bytes(), true)];
    let (decoded2, report2) = decode_archive_paths(&entries2, EncodingChoice::Auto);
    assert!(report2.was_repaired);
    assert_eq!(decoded2[0], clean2);
}

#[test]
fn test_shift_jis_japanese_auto_repair() {
    let expected = vec!["資料/日本語ドキュメント.txt", "画像/東京タワー写真.png"];
    let entries: Vec<RawEntry> = expected
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let (sjis, _, _) = encoding_rs::SHIFT_JIS.encode(s);
            make_raw_entry(i as u32, sjis.into_owned(), false)
        })
        .collect();

    let (decoded, report) = decode_archive_paths(&entries, EncodingChoice::Auto);
    assert!(report.was_repaired);
    assert!(
        report.detected_encoding.contains("Shift-JIS"),
        "Expected Shift-JIS, got: {}",
        report.detected_encoding
    );
    assert_eq!(decoded, expected);
}

#[test]
fn test_security_zip_slip_and_smart_extract_and_zip_bomb() {
    // Zip-Slip path traversal must be blocked
    assert!(matches!(
        sanitize_archive_path("../../Windows/System32/evil.dll"),
        Err(CoreError::ZipSlipBlocked(_))
    ));
    assert!(matches!(
        sanitize_archive_path("C:/Users/evil.exe"),
        Err(CoreError::ZipSlipBlocked(_))
    ));
    assert!(matches!(
        sanitize_archive_path("normal.txt:Zone.Identifier"),
        Err(CoreError::ZipSlipBlocked(_))
    ));
    // Windows reserved device name gets safely prefixed
    let safe_con = sanitize_archive_path("folder/CON.txt").unwrap();
    assert!(safe_con.to_string_lossy().contains("_CON.txt"));

    // Smart extract: single root folder -> Direct
    let plan1 = plan_smart_extract(
        Path::new("C:/Out"),
        Path::new("C:/Down/project.zip"),
        &[
            "project/src/main.rs".to_string(),
            "project/Cargo.toml".to_string(),
            "__MACOSX/project/._Cargo.toml".to_string(),
        ],
        SmartExtractMode::Smart,
        true,
    );
    assert!(!plan1.created_subfolder);

    // Smart extract: multiple loose files -> auto subfolder
    let plan2 = plan_smart_extract(
        Path::new("C:/Out"),
        Path::new("C:/Down/photos.tar.zst"),
        &["a.jpg".to_string(), "b.jpg".to_string()],
        SmartExtractMode::Smart,
        true,
    );
    assert!(plan2.created_subfolder);
    assert!(plan2.effective_dest.ends_with("photos"));

    // Zip-Bomb guard
    let guard = ZipBombGuard::with_thresholds(1024, 10.0, 20_000, false);
    assert!(guard.record(15_000).is_ok());
    assert!(matches!(
        guard.record(10_000),
        Err(CoreError::ZipBombDetected { .. })
    ));
}

#[test]
fn test_multicore_roundtrip_zip_tar_zst_and_7z_encrypted() {
    let dir = tempdir().unwrap();
    let src_dir = dir.path().join("Dự án MinPack");
    fs::create_dir_all(src_dir.join("Tài liệu")).unwrap();

    let payload_txt =
        "Xin chào MinPack — Lõi Rust đa nhân hỗ trợ tiếng Việt hoàn hảo!\n".repeat(400);
    let payload_bin: Vec<u8> = (0..32_768u32)
        .map(|i| ((i * 31) ^ (i >> 3)) as u8)
        .collect();

    fs::write(src_dir.join("Tài liệu/Báo cáo.txt"), &payload_txt).unwrap();
    fs::write(src_dir.join("sample.bin"), &payload_bin).unwrap();

    let expected_txt_hash = blake3::hash(payload_txt.as_bytes());
    let expected_bin_hash = blake3::hash(&payload_bin);

    // 1. Multi-core ZIP + Zstd + WinZip AES-256
    let zip_path = dir.path().join("test_aes.zip");
    let zip_opts = CompressOptions {
        format: CreateFormat::ZipZstd,
        level: 5,
        threads: 4,
        password: Some(Zeroizing::new("MatKhauSieuManh!2026".to_string())),
        ..Default::default()
    };
    let rep = create_archive(
        std::slice::from_ref(&src_dir),
        &zip_path,
        &zip_opts,
        "t1",
        &NoopProgress,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(rep.files_archived, 2);

    let opened_zip = OpenedArchive::open(&zip_path, None, None, EncodingChoice::Auto).unwrap();
    // Preview without password must ask for password
    let txt_entry_id = opened_zip
        .vfs
        .nodes
        .iter()
        .find(|n| n.name == "Báo cáo.txt")
        .unwrap()
        .entry_id
        .unwrap();
    assert!(matches!(
        opened_zip.read_entry_cached(txt_entry_id, None, 1024 * 1024),
        Err(CoreError::PasswordRequired { .. })
    ));
    // Preview with correct password in RAM
    let ram_bytes = opened_zip
        .read_entry_cached(txt_entry_id, Some(b"MatKhauSieuManh!2026"), 1024 * 1024)
        .unwrap();
    assert_eq!(blake3::hash(&ram_bytes), expected_txt_hash);

    // Extract ZIP
    let out_zip = dir.path().join("out_zip");
    let ext_opts = ExtractOptions {
        password: Some(Zeroizing::new("MatKhauSieuManh!2026".to_string())),
        ..Default::default()
    };
    opened_zip
        .extract(
            None,
            &out_zip,
            &ext_opts,
            "t2",
            &NoopProgress,
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(
        blake3::hash(&fs::read(out_zip.join("Dự án MinPack/sample.bin")).unwrap()),
        expected_bin_hash
    );

    // Test lossless UTF-8 rewrite on ZIP
    let rewritten_zip = dir.path().join("rewritten.zip");
    rewrite_zip_utf8(&zip_path, &opened_zip.decoded_paths, &rewritten_zip).unwrap();
    let reopened = OpenedArchive::open(&rewritten_zip, None, None, EncodingChoice::Auto).unwrap();
    assert_eq!(reopened.vfs.summary.total_files, 2);

    // 2. Multi-threaded TAR.ZST
    let tzst_path = dir.path().join("bundle.tar.zst");
    let tzst_opts = CompressOptions {
        format: CreateFormat::TarZst,
        level: 4,
        threads: 4,
        ..Default::default()
    };
    create_archive(
        std::slice::from_ref(&src_dir),
        &tzst_path,
        &tzst_opts,
        "t3",
        &NoopProgress,
        &CancelToken::new(),
    )
    .unwrap();
    let opened_tzst = OpenedArchive::open(&tzst_path, None, None, EncodingChoice::Auto).unwrap();
    assert_eq!(opened_tzst.vfs.summary.total_files, 2);
    let verify_tzst = opened_tzst
        .verify(None, "t3v", &NoopProgress, &CancelToken::new())
        .unwrap();
    assert!(verify_tzst.ok);

    // 3. Multi-threaded 7z (LZMA2 MT + AES-256 + Encrypted Headers!)
    let sz_path = dir.path().join("secret.7z");
    let sz_opts = CompressOptions {
        format: CreateFormat::SevenZ,
        level: 4,
        threads: 4,
        password: Some(Zeroizing::new("7zSecretPass!".to_string())),
        encrypt_headers: true,
        ..Default::default()
    };
    create_archive(
        std::slice::from_ref(&src_dir),
        &sz_path,
        &sz_opts,
        "t4",
        &NoopProgress,
        &CancelToken::new(),
    )
    .unwrap();

    // Opening header-encrypted 7z without password must request password
    assert!(matches!(
        OpenedArchive::open(&sz_path, None, None, EncodingChoice::Auto),
        Err(CoreError::PasswordRequired {
            headers_encrypted: true
        })
    ));

    // Opening with correct password works & previews cleanly
    let opened_sz =
        OpenedArchive::open(&sz_path, Some(b"7zSecretPass!"), None, EncodingChoice::Auto).unwrap();
    assert_eq!(opened_sz.vfs.summary.total_files, 2);
    let sz_bin_id = opened_sz
        .vfs
        .nodes
        .iter()
        .find(|n| n.name == "sample.bin")
        .unwrap()
        .entry_id
        .unwrap();
    let sz_ram = opened_sz
        .read_entry_cached(sz_bin_id, Some(b"7zSecretPass!"), 1024 * 1024)
        .unwrap();
    assert_eq!(blake3::hash(&sz_ram), expected_bin_hash);
}

#[test]
fn test_iso9660_minimal_image_open_preview_and_extract() {
    // Construct a spec-compliant minimal ISO 9660 disc image in 20 sectors (40 KiB)
    let dir = tempdir().unwrap();
    let iso_path = dir.path().join("mini.iso");
    let mut img = vec![0u8; 20 * 2048];

    // Sector 16: Primary Volume Descriptor (PVD)
    let pvd = &mut img[16 * 2048..17 * 2048];
    pvd[0] = 1; // Type: Primary
    pvd[1..6].copy_from_slice(b"CD001");
    pvd[6] = 1; // Version
    pvd[40..47].copy_from_slice(b"MINPACK");
    // Volume space size (20 sectors, both-endian)
    pvd[80..84].copy_from_slice(&20u32.to_le_bytes());
    pvd[84..88].copy_from_slice(&20u32.to_be_bytes());
    // Volume set size = 1, seq = 1
    pvd[120..122].copy_from_slice(&1u16.to_le_bytes());
    pvd[122..124].copy_from_slice(&1u16.to_be_bytes());
    pvd[124..126].copy_from_slice(&1u16.to_le_bytes());
    pvd[126..128].copy_from_slice(&1u16.to_be_bytes());
    // Logical block size = 2048
    pvd[128..130].copy_from_slice(&2048u16.to_le_bytes());
    pvd[130..132].copy_from_slice(&2048u16.to_be_bytes());
    // Root directory record at offset 156 (34 bytes), pointing to Sector 18
    let root = &mut pvd[156..190];
    root[0] = 34;
    root[2..6].copy_from_slice(&18u32.to_le_bytes());
    root[6..10].copy_from_slice(&18u32.to_be_bytes());
    root[10..14].copy_from_slice(&2048u32.to_le_bytes());
    root[14..18].copy_from_slice(&2048u32.to_be_bytes());
    root[25] = 0x02; // Directory flag
    root[32] = 1; // File identifier length
    root[33] = 0x00;

    // Sector 17: Volume Descriptor Set Terminator
    let term = &mut img[17 * 2048..18 * 2048];
    term[0] = 255;
    term[1..6].copy_from_slice(b"CD001");
    term[6] = 1;

    // Sector 18: Root directory entries (".", "..", and "HELLO.TXT;1" pointing to Sector 19)
    let file_data = b"Hello from MinPack ISO 9660 reader!";
    let rdir = &mut img[18 * 2048..19 * 2048];
    // "." entry (34 bytes)
    rdir[0] = 34;
    rdir[2..6].copy_from_slice(&18u32.to_le_bytes());
    rdir[6..10].copy_from_slice(&18u32.to_be_bytes());
    rdir[10..14].copy_from_slice(&2048u32.to_le_bytes());
    rdir[14..18].copy_from_slice(&2048u32.to_be_bytes());
    rdir[25] = 0x02;
    rdir[32] = 1;
    rdir[33] = 0x00;
    // ".." entry (34 bytes at offset 34)
    rdir[34] = 34;
    rdir[36..40].copy_from_slice(&18u32.to_le_bytes());
    rdir[40..44].copy_from_slice(&18u32.to_be_bytes());
    rdir[44..48].copy_from_slice(&2048u32.to_le_bytes());
    rdir[48..52].copy_from_slice(&2048u32.to_be_bytes());
    rdir[59] = 0x02;
    rdir[66] = 1;
    rdir[67] = 0x01;
    // "HELLO.TXT;1" (len 11, record len = 33 + 11 = 44 bytes at offset 68)
    let name = b"HELLO.TXT;1";
    let rec = &mut rdir[68..68 + 44];
    rec[0] = 44;
    rec[2..6].copy_from_slice(&19u32.to_le_bytes());
    rec[6..10].copy_from_slice(&19u32.to_be_bytes());
    rec[10..14].copy_from_slice(&(file_data.len() as u32).to_le_bytes());
    rec[14..18].copy_from_slice(&(file_data.len() as u32).to_be_bytes());
    rec[25] = 0x00; // Regular file
    rec[32] = name.len() as u8;
    rec[33..33 + name.len()].copy_from_slice(name);

    // Sector 19: file contents
    img[19 * 2048..19 * 2048 + file_data.len()].copy_from_slice(file_data);

    let mut f = fs::File::create(&iso_path).unwrap();
    f.write_all(&img).unwrap();

    let opened = OpenedArchive::open(&iso_path, None, None, EncodingChoice::Auto).unwrap();
    assert_eq!(opened.vfs.summary.total_files, 1);
    let eid = opened.vfs.nodes[0].entry_id.unwrap();
    let bytes = opened.read_entry_cached(eid, None, 1024 * 1024).unwrap();
    assert_eq!(bytes.as_slice(), file_data);

    let out = dir.path().join("iso_out");
    opened
        .extract(
            None,
            &out,
            &ExtractOptions::default(),
            "iso1",
            &NoopProgress,
            &CancelToken::new(),
        )
        .unwrap();
    let extracted_files: Vec<_> = fs::read_dir(&out).unwrap().collect();
    assert_eq!(extracted_files.len(), 1);
}
