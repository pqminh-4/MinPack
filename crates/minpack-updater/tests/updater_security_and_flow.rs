use minpack_core::CancelToken;
use minpack_updater::{
    AppSettings, ArtifactInfo, CheckOutcome, InstallMode, ManifestArtifacts, UpdateError,
    UpdateManifest, check_update_from_urls, compute_dual_hashes, decode_hex_32,
    download_verified_artifact, execute_portable_swap, generate_release_keypair, is_newer_version,
    sign_manifest_bytes, validate_allowed_download_url, verify_file_integrity,
    verify_manifest_signature,
};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use tempfile::tempdir;

#[test]
fn ed25519_signature_accepts_valid_and_rejects_tampered_or_wrong_key() {
    let dir = tempdir().unwrap();
    let key1 = dir.path().join("k1.key");
    let key2 = dir.path().join("k2.key");

    let pub1_hex = generate_release_keypair(&key1).unwrap();
    let pub2_hex = generate_release_keypair(&key2).unwrap();
    let pub1 = decode_hex_32(&pub1_hex).unwrap();
    let pub2 = decode_hex_32(&pub2_hex).unwrap();

    let payload = br#"{"schemaVersion":1,"version":"0.2.0"}"#;
    let (sig_b64, returned_pub) = sign_manifest_bytes(payload, &key1).unwrap();
    assert_eq!(returned_pub, pub1_hex);

    // Valid signature passes
    verify_manifest_signature(payload, &sig_b64, &pub1).expect("valid signature must pass");

    // 1-byte tampered payload MUST fail
    let tampered = br#"{"schemaVersion":1,"version":"0.2.1"}"#;
    let err = verify_manifest_signature(tampered, &sig_b64, &pub1).unwrap_err();
    assert!(matches!(err, UpdateError::SignatureInvalid(_)));

    // Wrong public key MUST fail
    let err2 = verify_manifest_signature(payload, &sig_b64, &pub2).unwrap_err();
    assert!(matches!(err2, UpdateError::SignatureInvalid(_)));
}

#[test]
fn semver_anti_downgrade_and_url_allowlist() {
    assert!(is_newer_version("0.1.0", "0.2.0").unwrap());
    assert!(is_newer_version("v0.1.0", "v0.1.1").unwrap());
    assert!(!is_newer_version("0.2.0", "0.2.0").unwrap());
    assert!(!is_newer_version("0.2.0", "0.1.9").unwrap());

    assert!(validate_allowed_download_url(
        "https://github.com/pqminh-4/MinPack/releases/download/v0.2.0/MinPack.exe"
    )
    .is_ok());
    assert!(validate_allowed_download_url("http://github.com/pqminh-4/MinPack/releases/download/v0.2.0/MinPack.exe").is_err());
    assert!(validate_allowed_download_url("https://evil.example/MinPack.exe").is_err());
    assert!(validate_allowed_download_url(
        "https://github.com/pqminh-4/MinPack/releases/download/../other/MinPack.exe"
    )
    .is_err());
}

#[test]
fn settings_atomic_persistence_and_cooldown() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("settings.json");

    let mut s = AppSettings::default();
    assert!(s.should_auto_check(1_700_000_000));
    s.theme = "ObsidianPrism".into();
    s.layout = "TreemapList".into();
    s.language = "en".into();
    s.skipped_version = Some("0.2.0".into());
    s.last_checked_unix = Some(1_700_000_000);
    s.save_to(&path).unwrap();

    let loaded = AppSettings::load_from(&path);
    assert_eq!(loaded, s);
    // Within 6-hour cooldown -> false
    assert!(!loaded.should_auto_check(1_700_000_000 + 3600));
    // After 6-hour cooldown -> true
    assert!(loaded.should_auto_check(1_700_000_000 + 7 * 3600));
}

#[test]
fn end_to_end_local_http_signed_update_download_and_portable_swap() {
    let dir = tempdir().unwrap();
    let key_path = dir.path().join("release.key");
    let pub_hex = generate_release_keypair(&key_path).unwrap();
    let pub_bytes = decode_hex_32(&pub_hex).unwrap();

    // Prepare mock artifact payload on disk and compute real SHA-256 + BLAKE3
    let artifact_src = dir.path().join("payload.bin");
    let payload_bytes = b"MINPACK_V0_2_0_VERIFIED_NATIVE_BINARY_PAYLOAD".repeat(256);
    std::fs::write(&artifact_src, &payload_bytes).unwrap();
    let (sha256, blake3, size_bytes) = compute_dual_hashes(&artifact_src).unwrap();
    verify_file_integrity(&artifact_src, &sha256, &blake3, size_bytes).unwrap();

    // Start local ephemeral mock HTTP server
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");

    let manifest = UpdateManifest {
        schema_version: 1,
        version: "0.2.0".into(),
        published_at: "2026-12-16T00:00:00Z".into(),
        min_supported_version: Some("0.1.0".into()),
        release_url: format!("{base_url}/releases/v0.2.0"),
        notes_vi: "Bản cập nhật thử nghiệm".into(),
        notes_en: "Test update release".into(),
        artifacts: ManifestArtifacts {
            windows_x64_setup: None,
            windows_x64_portable_zip: None,
            windows_x64_portable_exe: Some(ArtifactInfo {
                url: format!("{base_url}/MinPack.exe"),
                file_name: "MinPack.exe".into(),
                sha256: sha256.clone(),
                blake3: blake3.clone(),
                size_bytes,
            }),
        },
    };
    let manifest_bytes = Arc::new(serde_json::to_vec_pretty(&manifest).unwrap());
    let (sig_b64, _) = sign_manifest_bytes(&manifest_bytes, &key_path).unwrap();
    let sig_bytes = Arc::new(sig_b64.into_bytes());
    let bin_bytes = Arc::new(payload_bytes.clone());

    let m_srv = manifest_bytes.clone();
    let s_srv = sig_bytes.clone();
    let b_srv = bin_bytes.clone();
    std::thread::spawn(move || {
        // Serve up to 6 requests cleanly
        for _ in 0..6 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut req_buf = [0u8; 2048];
            let n = stream.read(&mut req_buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&req_buf[..n]);
            let first_line = req.lines().next().unwrap_or("");
            let body: &[u8] = if first_line.contains("GET /latest.json.sig ") {
                &s_srv
            } else if first_line.contains("GET /latest.json ") {
                &m_srv
            } else if first_line.contains("GET /MinPack.exe ") {
                &b_srv
            } else {
                b""
            };
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(body);
            let _ = stream.flush();
        }
    });

    // 1) Background check respects skipped_version
    let skipped = check_update_from_urls(
        &format!("{base_url}/latest.json"),
        &format!("{base_url}/latest.json.sig"),
        &pub_bytes,
        "0.1.0",
        InstallMode::PortableSingleExe,
        Some("0.2.0"),
        false,
        false,
    )
    .unwrap();
    assert!(matches!(skipped, CheckOutcome::Skipped { .. }));

    // 2) Manual check returns verified UpdateOffer
    let outcome = check_update_from_urls(
        &format!("{base_url}/latest.json"),
        &format!("{base_url}/latest.json.sig"),
        &pub_bytes,
        "0.1.0",
        InstallMode::PortableSingleExe,
        Some("0.2.0"),
        true,
        false,
    )
    .unwrap();
    let offer = match outcome {
        CheckOutcome::UpdateAvailable(o) => o,
        other => panic!("Expected UpdateAvailable, got {other:?}"),
    };
    assert!(offer.signature_verified);

    // 3) Download & verify dual SHA-256 + BLAKE3
    let staging = dir.path().join("staging");
    let mut progress_hits = 0usize;
    let downloaded = download_verified_artifact(
        &offer.artifact,
        &staging,
        false,
        &CancelToken::new(),
        |p| {
            assert!(p.bytes_done <= p.total_bytes);
            progress_hits += 1;
        },
    )
    .unwrap();
    assert!(progress_hits >= 1);
    assert_eq!(std::fs::read(&downloaded).unwrap(), payload_bytes);

    // 4) Execute atomic portable swap into mock installation directory
    let src_tree = dir.path().join("unpacked_new");
    let dst_tree = dir.path().join("live_app");
    std::fs::create_dir_all(&src_tree).unwrap();
    std::fs::create_dir_all(&dst_tree).unwrap();
    std::fs::write(dst_tree.join("MinPack.exe"), b"OLD_V0_1_0_EXE").unwrap();
    std::fs::copy(&downloaded, src_tree.join("MinPack.exe")).unwrap();

    execute_portable_swap(None, &src_tree, &dst_tree, None, None).unwrap();
    assert_eq!(std::fs::read(dst_tree.join("MinPack.exe")).unwrap(), payload_bytes);
    assert!(!dst_tree.join("MinPack.exe.old").exists());
}
