use minpack_core::{
    Argon2Preset, CancelToken, CompressOptions, CoreError, CreateFormat, EncodingChoice,
    ExtractOptions, NoopProgress, OpenedArchive, create_archive, evaluate_password_strength,
};
use std::fs;
use tempfile::tempdir;
use zeroize::Zeroizing;

#[test]
fn test_mpk_vault_argon2id_aes256gcm_full_security_suite() {
    let dir = tempdir().unwrap();
    let src_dir = dir.path().join("Két sắt bí mật");
    fs::create_dir_all(&src_dir).unwrap();

    // File 1: Vietnamese sensitive document
    let doc_bytes = "Hợp đồng bảo mật tuyệt đối — AES-256-GCM + Argon2id!\n".repeat(120);
    fs::write(src_dir.join("Hợp đồng mật.txt"), &doc_bytes).unwrap();

    // File 2: Multi-chunk (> 2.5 MiB -> spans 3 authenticated 1 MiB chunks!)
    let big_bytes: Vec<u8> = (0..2_600_000u32)
        .map(|i| ((i.wrapping_mul(1103515245).wrapping_add(12345)) >> 16) as u8)
        .collect();
    fs::write(src_dir.join("TOP_SECRET_DATA.bin"), &big_bytes).unwrap();

    let expected_doc_hash = blake3::hash(doc_bytes.as_bytes());
    let expected_big_hash = blake3::hash(&big_bytes);

    let mpk_path = dir.path().join("vault.mpk");
    let opts = CompressOptions {
        format: CreateFormat::MpkVault,
        level: 3,
        threads: 4,
        password: Some(Zeroizing::new("SieuMatKhau@MinPack#2026".to_string())),
        argon2_preset: Argon2Preset::Fast, // 16 MiB for snappy CI test
        ..Default::default()
    };

    let report = create_archive(
        std::slice::from_ref(&src_dir),
        &mpk_path,
        &opts,
        "vault-create",
        &NoopProgress,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(report.files_archived, 2);

    // 1. Metadata confidentiality: raw .mpk file MUST NOT leak any filename or plaintext!
    let raw_vault = fs::read(&mpk_path).unwrap();
    assert!(raw_vault.starts_with(b"MPK2"));
    assert!(
        !raw_vault.windows(15).any(|w| w == b"TOP_SECRET_DATA"),
        "Vault leaked filename in cleartext!"
    );
    assert!(
        !raw_vault
            .windows("Hợp đồng mật".len())
            .any(|w| w == "Hợp đồng mật".as_bytes()),
        "Vault leaked Vietnamese filename in cleartext!"
    );

    // 2. Opening without password -> PasswordRequired { headers_encrypted: true }
    assert!(matches!(
        OpenedArchive::open(&mpk_path, None, None, EncodingChoice::Auto),
        Err(CoreError::PasswordRequired {
            headers_encrypted: true
        })
    ));

    // 3. Opening with wrong password -> WrongPassword
    assert!(matches!(
        OpenedArchive::open(
            &mpk_path,
            Some(b"WrongPassword!"),
            None,
            EncodingChoice::Auto
        ),
        Err(CoreError::WrongPassword)
    ));

    // 4. Opening with right password -> list, O(1) preview, verify, and multi-core extract
    let opened = OpenedArchive::open(
        &mpk_path,
        Some(b"SieuMatKhau@MinPack#2026"),
        None,
        EncodingChoice::Auto,
    )
    .unwrap();
    assert_eq!(opened.vfs.summary.total_files, 2);
    assert!(
        opened
            .driver
            .encryption_summary()
            .unwrap()
            .contains("Argon2id")
    );

    let doc_id = opened
        .vfs
        .nodes
        .iter()
        .find(|n| n.name == "Hợp đồng mật.txt")
        .unwrap()
        .entry_id
        .unwrap();
    let preview_doc = opened
        .read_entry_cached(doc_id, None, 10 * 1024 * 1024)
        .unwrap();
    assert_eq!(blake3::hash(&preview_doc), expected_doc_hash);

    let verify = opened
        .verify(None, "vault-verify", &NoopProgress, &CancelToken::new())
        .unwrap();
    assert!(verify.ok);
    assert_eq!(verify.files_checked, 2);

    let out_dir = dir.path().join("vault_out");
    opened
        .extract(
            None,
            &out_dir,
            &ExtractOptions::default(),
            "vault-extract",
            &NoopProgress,
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(
        blake3::hash(&fs::read(out_dir.join("Két sắt bí mật/TOP_SECRET_DATA.bin")).unwrap()),
        expected_big_hash
    );

    // 5. Bit-flip tamper test on encrypted payload chunk -> AEAD MUST detect and fail!
    let mut tampered_payload = raw_vault.clone();
    tampered_payload[100] ^= 0x01;
    let tampered_path = dir.path().join("tampered_payload.mpk");
    fs::write(&tampered_path, &tampered_payload).unwrap();
    let opened_tampered = OpenedArchive::open(
        &tampered_path,
        Some(b"SieuMatKhau@MinPack#2026"),
        None,
        EncodingChoice::Auto,
    )
    .unwrap();
    let v_tampered = opened_tampered
        .verify(None, "vt", &NoopProgress, &CancelToken::new())
        .unwrap();
    assert!(
        !v_tampered.ok,
        "Tampered ciphertext chunk was not rejected!"
    );

    // 6. Bit-flip tamper test on public header flags (AAD binding check!) -> MUST reject even opening index!
    let mut tampered_hdr = raw_vault.clone();
    tampered_hdr[6] ^= 0x80; // flip unused flag bit in public header
    let tampered_hdr_path = dir.path().join("tampered_hdr.mpk");
    fs::write(&tampered_hdr_path, &tampered_hdr).unwrap();
    assert!(matches!(
        OpenedArchive::open(
            &tampered_hdr_path,
            Some(b"SieuMatKhau@MinPack#2026"),
            None,
            EncodingChoice::Auto
        ),
        Err(CoreError::WrongPassword)
    ));
}

#[test]
fn test_mpk_vault_with_2fa_keyfile_and_password_strength() {
    let dir = tempdir().unwrap();
    let keyfile = dir.path().join("my_secret.key");
    fs::write(&keyfile, b"high-entropy-keyfile-material-2026-minpack").unwrap();

    let src_file = dir.path().join("notes.txt");
    fs::write(&src_file, b"2FA protected secret note").unwrap();

    let mpk_path = dir.path().join("2fa.mpk");
    let opts = CompressOptions {
        format: CreateFormat::MpkVault,
        level: 3,
        threads: 2,
        password: Some(Zeroizing::new("Pass1234!".to_string())),
        keyfile_path: Some(keyfile.clone()),
        argon2_preset: Argon2Preset::Fast,
        ..Default::default()
    };
    create_archive(
        &[src_file],
        &mpk_path,
        &opts,
        "kf1",
        &NoopProgress,
        &CancelToken::new(),
    )
    .unwrap();

    // Opening without keyfile MUST fail with KeyfileRequired even with right password
    assert!(matches!(
        OpenedArchive::open(&mpk_path, Some(b"Pass1234!"), None, EncodingChoice::Auto),
        Err(CoreError::KeyfileRequired)
    ));

    // Opening with right password + right keyfile MUST succeed
    let opened = OpenedArchive::open(
        &mpk_path,
        Some(b"Pass1234!"),
        Some(&keyfile),
        EncodingChoice::Auto,
    )
    .unwrap();
    let data = opened.read_entry_cached(0, None, 1024).unwrap();
    assert_eq!(data.as_slice(), b"2FA protected secret note");

    // Password strength sanity checks
    assert!(evaluate_password_strength("1234").score <= 1);
    assert!(evaluate_password_strength("Trường-MinPack!2026#Vault$").score >= 3);
}
