use minpack_core::CancelToken;
use minpack_updater::{
    AppSettings, ArtifactInfo, CheckOutcome, InstallMode, MANIFEST_SCHEMA_VERSION,
    ManifestArtifacts, SelectedArtifact, UPDATE_BACKUP_MARKER, UpdateError, UpdateManifest,
    check_min_supported_version, check_update_from_urls, cleanup_old_update_files,
    compute_dual_hashes, decode_hex_32, detect_install_mode, download_verified_artifact,
    execute_portable_swap, generate_release_keypair, is_newer_version, parse_manifest_at,
    select_artifact, sign_manifest_bytes, validate_allowed_download_url,
    validate_allowed_redirect_url, validate_allowed_release_url, verify_file_integrity,
    verify_manifest_signature,
};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use tempfile::tempdir;

#[test]
fn ed25519_v2_signature_accepts_valid_and_rejects_tampered_or_wrong_key() {
    let dir = tempdir().unwrap();
    let key1 = dir.path().join("k1.key");
    let key2 = dir.path().join("k2.key");

    let pub1_hex = generate_release_keypair(&key1).unwrap();
    let pub2_hex = generate_release_keypair(&key2).unwrap();
    let pub1 = decode_hex_32(&pub1_hex).unwrap();
    let pub2 = decode_hex_32(&pub2_hex).unwrap();

    let payload = br#"{"schemaVersion":2,"version":"0.2.2"}"#;
    let (sig_b64, returned_pub) = sign_manifest_bytes(payload, &key1).unwrap();
    assert_eq!(returned_pub, pub1_hex);

    verify_manifest_signature(payload, &sig_b64, &pub1).expect("valid v2 signature must pass");

    // 1-byte tampered payload MUST fail
    let tampered = br#"{"schemaVersion":2,"version":"0.2.3"}"#;
    let err = verify_manifest_signature(tampered, &sig_b64, &pub1).unwrap_err();
    assert!(matches!(err, UpdateError::SignatureInvalid(_)));

    // Wrong public key MUST fail
    let err2 = verify_manifest_signature(payload, &sig_b64, &pub2).unwrap_err();
    assert!(matches!(err2, UpdateError::SignatureInvalid(_)));
}

#[test]
fn semver_anti_downgrade_expiry_min_supported_and_url_allowlist() {
    assert!(is_newer_version("0.1.0", "0.2.2").unwrap());
    assert!(is_newer_version("v0.2.1", "v0.2.2").unwrap());
    assert!(!is_newer_version("0.2.2", "0.2.2").unwrap());
    assert!(!is_newer_version("0.2.2", "0.2.1").unwrap());

    assert!(check_min_supported_version("0.2.2", Some("0.2.2")).is_ok());
    assert!(matches!(
        check_min_supported_version("0.2.1", Some("0.2.2")),
        Err(UpdateError::VersionUnsupported { .. })
    ));

    // Download URL structural checks
    assert!(
        validate_allowed_download_url(
            "https://github.com/pqminh-4/MinPack/releases/download/v0.2.2/MinPack.exe"
        )
        .is_ok()
    );
    assert!(
        validate_allowed_download_url(
            "http://github.com/pqminh-4/MinPack/releases/download/v0.2.2/MinPack.exe"
        )
        .is_err()
    );
    assert!(validate_allowed_download_url("https://evil.example/MinPack.exe").is_err());
    assert!(
        validate_allowed_download_url(
            "https://github.com/pqminh-4/MinPack/releases/download/%2e%2e/other/MinPack.exe"
        )
        .is_err()
    );

    // Release page URL blocks shell metacharacters & non-HTTPS
    assert!(
        validate_allowed_release_url("https://github.com/pqminh-4/MinPack/releases/tag/v0.2.2")
            .is_ok()
    );
    assert!(
        validate_allowed_release_url(
            "https://github.com/pqminh-4/MinPack/releases/tag/v0.2.2&calc.exe"
        )
        .is_err()
    );

    // Redirect host allowlist blocks plaintext HTTP & external SSRF hosts
    assert!(
        validate_allowed_redirect_url("https://objects.githubusercontent.com/asset/123").is_ok()
    );
    assert!(
        validate_allowed_redirect_url("http://objects.githubusercontent.com/asset/123").is_err()
    );
    assert!(validate_allowed_redirect_url("https://169.254.169.254/latest/meta-data").is_err());

    // Expired manifest MUST be rejected (anti-freeze)
    let expired_json = serde_json::json!({
        "schemaVersion": MANIFEST_SCHEMA_VERSION,
        "keyId": "main-2026",
        "version": "0.2.2",
        "publishedAt": "2026-01-01T00:00:00Z",
        "expiresAt": "2026-02-01T00:00:00Z",
        "releaseUrl": "https://github.com/pqminh-4/MinPack/releases/tag/v0.2.2",
        "artifacts": {}
    });
    let now = chrono::DateTime::parse_from_rfc3339("2026-12-16T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let err = parse_manifest_at(expired_json.to_string().as_bytes(), now).unwrap_err();
    assert!(matches!(err, UpdateError::ManifestExpired(_)));
}

#[test]
fn typed_artifact_selection_and_standalone_cli_detection_and_safe_cleanup() {
    let dir = tempdir().unwrap();

    // Standalone mpk.exe must detect PortableSingleCli, NEVER PortableSuite!
    let solo_cli_dir = dir.path().join("solo_cli");
    std::fs::create_dir_all(&solo_cli_dir).unwrap();
    let solo_mpk = solo_cli_dir.join("mpk.exe");
    std::fs::write(&solo_mpk, b"cli").unwrap();
    assert_eq!(
        detect_install_mode(&solo_mpk),
        InstallMode::PortableSingleCli
    );

    // PortableSuite only when GUI/DLL coexists with mpk.exe
    let suite_dir = dir.path().join("suite");
    std::fs::create_dir_all(&suite_dir).unwrap();
    let suite_mpk = suite_dir.join("mpk.exe");
    std::fs::write(&suite_mpk, b"cli").unwrap();
    std::fs::write(suite_dir.join("MinPack.exe"), b"gui").unwrap();
    assert_eq!(detect_install_mode(&suite_mpk), InstallMode::PortableSuite);

    // select_artifact MUST NOT fall back from SingleExe to PortableZip (would overwrite exe with zip!)
    let dummy_zip = ArtifactInfo {
        url: "https://github.com/pqminh-4/MinPack/releases/download/v0.2.2/suite.zip".into(),
        file_name: "suite.zip".into(),
        sha256: "0".repeat(64),
        blake3: "0".repeat(64),
        size_bytes: 100,
    };
    let manifest_zip_only = UpdateManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        key_id: "main-2026".into(),
        version: "0.2.2".into(),
        published_at: "2026-12-16T00:00:00Z".into(),
        expires_at: "2027-12-16T00:00:00Z".into(),
        min_supported_version: None,
        release_url: "https://github.com/pqminh-4/MinPack/releases/tag/v0.2.2".into(),
        notes_vi: String::new(),
        notes_en: String::new(),
        artifacts: ManifestArtifacts {
            windows_x64_setup: None,
            windows_x64_portable_zip: Some(dummy_zip),
            windows_x64_portable_exe: None,
            windows_x64_cli_exe: None,
        },
    };
    assert!(matches!(
        select_artifact(&manifest_zip_only, InstallMode::PortableSingleExe),
        Err(UpdateError::NoCompatibleArtifact(_))
    ));
    assert!(matches!(
        select_artifact(&manifest_zip_only, InstallMode::PortableSuite),
        Ok(SelectedArtifact::PortableZip(_))
    ));

    // cleanup_old_update_files MUST preserve user's unrelated .old / .bak files!
    let user_dir = dir.path().join("downloads");
    std::fs::create_dir_all(&user_dir).unwrap();
    let user_bak = user_dir.join("important_database.bak");
    let user_old = user_dir.join("thesis_draft.old");
    let minpack_bak = user_dir.join(format!("MinPack.exe{UPDATE_BACKUP_MARKER}123-1-0.old"));
    std::fs::write(&user_bak, b"keep-me").unwrap();
    std::fs::write(&user_old, b"keep-me-too").unwrap();
    std::fs::write(&minpack_bak, b"delete-me").unwrap();

    cleanup_old_update_files(&user_dir);
    assert!(user_bak.exists(), "User .bak file was wrongly deleted!");
    assert!(user_old.exists(), "User .old file was wrongly deleted!");
    assert!(
        !minpack_bak.exists(),
        "MinPack update backup was not cleaned!"
    );
}

#[test]
fn settings_atomic_persistence_and_cooldown_and_clock_rollback() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("settings.json");

    let mut s = AppSettings::default();
    assert!(s.should_auto_check(1_700_000_000));
    s.theme = "ObsidianPrism".into();
    s.layout = "TreemapList".into();
    s.language = "en".into();
    s.skipped_version = Some("0.2.2".into());
    s.last_checked_unix = Some(1_700_000_000);
    s.record_recent_archive(r"D:\work\demo.zip");
    s.save_to(&path).unwrap();

    let loaded = AppSettings::load_from(&path);
    assert_eq!(loaded, s);
    assert!(!loaded.should_auto_check(1_700_000_000 + 3600));
    assert!(loaded.should_auto_check(1_700_000_000 + 7 * 3600));
    // Clock rollback below saved timestamp recovers cleanly instead of locking out updates
    assert!(loaded.should_auto_check(1_600_000_000));
}

#[test]
fn end_to_end_local_http_signed_update_download_and_portable_swap() {
    let dir = tempdir().unwrap();
    let key_path = dir.path().join("release.key");
    let pub_hex = generate_release_keypair(&key_path).unwrap();
    let pub_bytes = decode_hex_32(&pub_hex).unwrap();

    let artifact_src = dir.path().join("payload.bin");
    let payload_bytes = b"MINPACK_V0_2_2_VERIFIED_NATIVE_BINARY_PAYLOAD".repeat(256);
    std::fs::write(&artifact_src, &payload_bytes).unwrap();
    let (sha256, blake3, size_bytes) = compute_dual_hashes(&artifact_src).unwrap();
    verify_file_integrity(&artifact_src, &sha256, &blake3, size_bytes).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");

    let now = chrono::Utc::now();
    let manifest = UpdateManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        key_id: "main-2026".into(),
        version: "0.2.2".into(),
        published_at: now.to_rfc3339(),
        expires_at: (now + chrono::Duration::days(180)).to_rfc3339(),
        min_supported_version: Some("0.1.0".into()),
        release_url: format!("{base_url}/releases/v0.2.2"),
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
            windows_x64_cli_exe: None,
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
        "0.2.1",
        InstallMode::PortableSingleExe,
        Some("v0.2.2"),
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
        "0.2.1",
        InstallMode::PortableSingleExe,
        Some("0.2.2"),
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
    let downloaded =
        download_verified_artifact(&offer.artifact, &staging, false, &CancelToken::new(), |p| {
            assert!(p.bytes_done <= p.total_bytes);
            progress_hits += 1;
        })
        .unwrap();
    assert!(progress_hits >= 1);
    assert_eq!(std::fs::read(&downloaded).unwrap(), payload_bytes);

    // 4) Execute atomic portable swap into mock installation directory
    let src_tree = dir.path().join("unpacked_new");
    let dst_tree = dir.path().join("live_app");
    std::fs::create_dir_all(&src_tree).unwrap();
    std::fs::create_dir_all(&dst_tree).unwrap();
    std::fs::write(dst_tree.join("MinPack.exe"), b"OLD_V0_2_1_EXE").unwrap();
    std::fs::copy(&downloaded, src_tree.join("MinPack.exe")).unwrap();

    execute_portable_swap(None, &src_tree, &dst_tree, None, None).unwrap();
    assert_eq!(
        std::fs::read(dst_tree.join("MinPack.exe")).unwrap(),
        payload_bytes
    );
}

#[test]
fn rejects_schema_v1_key_id_mismatch_bad_redirects_and_cleans_part_files() {
    let dir = tempdir().unwrap();

    // 1. Schema v1 rejected
    let v1 = serde_json::json!({
        "schemaVersion": 1,
        "keyId": "main-2026",
        "version": "0.4.0",
        "publishedAt": "2026-12-16T00:00:00Z",
        "expiresAt": "2027-12-16T00:00:00Z",
        "releaseUrl": "https://github.com/pqminh-4/MinPack/releases/tag/v0.4.0",
        "artifacts": {}
    });
    let now = chrono::DateTime::parse_from_rfc3339("2026-12-20T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    assert!(parse_manifest_at(v1.to_string().as_bytes(), now).is_err());

    // 2. github.com redirect to a different repository MUST be blocked!
    assert!(
        validate_allowed_redirect_url("https://github.com/evil-org/MinPack/releases/download/v1/x")
            .is_err()
    );
    assert!(
        validate_allowed_redirect_url(
            "https://github.com/pqminh-4/MinPack/releases/download/v0.4.0/MinPack.exe"
        )
        .is_ok()
    );

    // 3. key_id mismatch in keyring check: signed with key1, manifest claims "other-key"
    let key1 = dir.path().join("k1.key");
    let pub1_hex = generate_release_keypair(&key1).unwrap();
    let pub1 = decode_hex_32(&pub1_hex).unwrap();
    let payload = br#"{"schemaVersion":2,"keyId":"other-key","version":"0.5.0"}"#;
    let (sig_b64, _) = sign_manifest_bytes(payload, &key1).unwrap();
    let matched_id = minpack_updater::verify_manifest_signature_with_keyring(
        payload,
        &sig_b64,
        &[("main-2026", pub1)],
    )
    .unwrap();
    assert_eq!(matched_id, "main-2026");
    assert_ne!(matched_id, "other-key");

    // 4. Shared Downloads directory non-suite guard: MinPack.exe + mpk.exe inside `Downloads`
    // must detect PortableSingleExe rather than PortableSuite!
    let dl_dir = dir.path().join("Downloads");
    std::fs::create_dir_all(&dl_dir).unwrap();
    let dl_gui = dl_dir.join("MinPack.exe");
    std::fs::write(&dl_gui, b"gui").unwrap();
    std::fs::write(dl_dir.join("mpk.exe"), b"cli").unwrap();
    assert_eq!(detect_install_mode(&dl_gui), InstallMode::PortableSingleExe);

    // 5. cleanup_old_update_files accepts EXE path directly and still preserves user files
    let exe_dir = dir.path().join("exe_cleanup");
    std::fs::create_dir_all(&exe_dir).unwrap();
    let exe_file = exe_dir.join("MinPack.exe");
    std::fs::write(&exe_file, b"exe").unwrap();
    let stale_old = exe_dir.join(format!("MinPack.exe{UPDATE_BACKUP_MARKER}99-1.old"));
    let user_old = exe_dir.join("notes.old");
    std::fs::write(&stale_old, b"old").unwrap();
    std::fs::write(&user_old, b"keep").unwrap();
    cleanup_old_update_files(&exe_file);
    assert!(!stale_old.exists());
    assert!(user_old.exists());

    // 6. Download hash mismatch & pre-cancelled download clean up `.part` files cleanly
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for _ in 0..2 {
            let Ok((mut s, _)) = listener.accept() else {
                break;
            };
            let mut req = [0u8; 512];
            let _ = s.read(&mut req);
            let body = b"CORRUPTED_BYTES";
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(hdr.as_bytes());
            let _ = s.write_all(body);
        }
    });

    let bad_info = ArtifactInfo {
        url: format!("http://{addr}/MinPack.exe"),
        file_name: "MinPack.exe".into(),
        sha256: "f".repeat(64),
        blake3: "f".repeat(64),
        size_bytes: 15,
    };
    let stage = dir.path().join("bad_stage");
    let err = download_verified_artifact(&bad_info, &stage, false, &CancelToken::new(), |_| {})
        .unwrap_err();
    assert!(matches!(err, UpdateError::IntegrityMismatch { .. }));
    assert!(!stage.join("MinPack.exe.part").exists());
    assert!(!stage.join("MinPack.exe").exists());

    let cancel = CancelToken::new();
    cancel.cancel();
    let c_err = download_verified_artifact(&bad_info, &stage, false, &cancel, |_| {}).unwrap_err();
    assert!(matches!(c_err, UpdateError::Cancelled));
    assert!(!stage.join("MinPack.exe.part").exists());
}
