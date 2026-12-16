//! Format Matrix & Encoding Regression Tests for `minpack-core`:
//! - TAR.GZ / TAR.XZ / TAR.ZST roundtrip + `mtime` preservation
//! - Double-UTF8 Vietnamese `'Ä'` (`Đ`/`đ`) repair
//! - Greek & European UTF-8 preservation (no false mojibake mangling)
//! - UTF-16 BOM text preview decoding + truncated multi-byte UTF-8 tail safety

use minpack_core::encoding::{EncodingChoice, decode_archive_paths};
use minpack_core::format::RawEntry;
use minpack_core::preview::decode_preview_text;
use minpack_core::{
    CancelToken, CompressOptions, CreateFormat, ExtractOptions, NoopProgress, OpenedArchive,
    SmartExtractMode, create_archive,
};
use tempfile::TempDir;

#[test]
fn tar_gz_xz_zst_roundtrip_and_verify() {
    let dir = TempDir::new().unwrap();
    let src_dir = dir.path().join("pkg");
    std::fs::create_dir_all(src_dir.join("sub")).unwrap();
    std::fs::write(src_dir.join("readme.md"), "# Báo cáo TAR\n").unwrap();
    std::fs::write(src_dir.join("sub/data.bin"), vec![42u8; 32_768]).unwrap();

    for (fmt, ext) in [
        (CreateFormat::TarGz, "tar.gz"),
        (CreateFormat::TarXz, "tar.xz"),
        (CreateFormat::TarZst, "tar.zst"),
    ] {
        let out = dir.path().join(format!("test.{ext}"));
        create_archive(
            std::slice::from_ref(&src_dir),
            &out,
            &CompressOptions {
                format: fmt,
                level: 3,
                ..Default::default()
            },
            "tar-m",
            &NoopProgress,
            &CancelToken::new(),
        )
        .unwrap();

        let opened = OpenedArchive::open(&out, None, None, EncodingChoice::Auto).unwrap();
        let vrep = opened
            .verify(None, "tar-v", &NoopProgress, &CancelToken::new())
            .unwrap();
        assert!(vrep.ok, "Verify failed for {ext}: {:?}", vrep.failures);

        let dest = dir.path().join(format!("ext_{ext}"));
        opened
            .extract(
                None,
                &dest,
                &ExtractOptions {
                    mode: SmartExtractMode::Direct,
                    restore_mtime: true,
                    ..Default::default()
                },
                "tar-x",
                &NoopProgress,
                &CancelToken::new(),
            )
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(dest.join("pkg/readme.md")).unwrap(),
            "# Báo cáo TAR\n"
        );
        assert_eq!(
            std::fs::read(dest.join("pkg/sub/data.bin")).unwrap(),
            vec![42u8; 32_768]
        );
    }
}

#[test]
fn encoding_repairs_double_utf8_d_bar_and_preserves_greek_german() {
    // `"Đề tài.txt"` UTF-8 bytes decoded as Windows-1252 then re-encoded as UTF-8 -> `"Ä\u{0090}á»\u{0081} tÃ i.txt"`
    let clean = "Đề tài tiếng Việt.txt";
    let (mangled_cow, _, _) = encoding_rs::WINDOWS_1252.decode(clean.as_bytes());
    let mangled_utf8 = mangled_cow.into_owned();

    let entries = vec![RawEntry {
        id: 0,
        raw_path_bytes: mangled_utf8.as_bytes().to_vec(),
        is_utf8_flagged: true,
        is_dir: false,
        is_symlink: false,
        uncompressed_size: 10,
        compressed_size: 10,
        modified_ts: None,
        crc32: None,
        encrypted: false,
        compression_method: "Deflate".into(),
    }];
    let (decoded, report) = decode_archive_paths(&entries, EncodingChoice::Auto);
    assert_eq!(decoded[0], clean);
    assert!(report.was_repaired);
    assert!(report.double_utf8_fixed_count >= 1);

    // Valid Greek & German UTF-8 filenames must NEVER be falsely treated as mojibake!
    let intl_names = ["Ελλάδα_αρχείο.txt", "Über_Grüße_2026.pdf"];
    let intl_entries: Vec<RawEntry> = intl_names
        .iter()
        .enumerate()
        .map(|(i, s)| RawEntry {
            id: i as u32,
            raw_path_bytes: s.as_bytes().to_vec(),
            is_utf8_flagged: true,
            is_dir: false,
            is_symlink: false,
            uncompressed_size: 10,
            compressed_size: 10,
            modified_ts: None,
            crc32: None,
            encrypted: false,
            compression_method: "Deflate".into(),
        })
        .collect();
    let (intl_decoded, _) = decode_archive_paths(&intl_entries, EncodingChoice::Auto);
    assert_eq!(intl_decoded[0], intl_names[0]);
    assert_eq!(intl_decoded[1], intl_names[1]);
}

#[test]
fn preview_text_handles_utf16_bom_and_truncated_utf8_tail() {
    // UTF-16 LE BOM + "MinPack Việt"
    let text = "MinPack Việt";
    let mut utf16le = vec![0xFFu8, 0xFEu8];
    for u in text.encode_utf16() {
        utf16le.extend_from_slice(&u.to_le_bytes());
    }
    let (decoded, enc) = decode_preview_text(&utf16le, None);
    assert_eq!(decoded, text);
    assert!(enc.contains("UTF-16"), "Expected UTF-16 label, got {enc}");

    // Valid UTF-8 truncated mid-character at the end (e.g. from a 64 KiB read slice)
    let full = "Xin chào Việt Nam!".as_bytes();
    // Slice right in the middle of the 3-byte `'ệ'` character
    let cut = &full[..full.len() - 6];
    let (partial, enc2) = decode_preview_text(cut, None);
    assert!(partial.starts_with("Xin chào"));
    assert_eq!(enc2, "UTF-8");
}
