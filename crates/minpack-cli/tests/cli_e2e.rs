//! End-to-End Integration Tests for the `mpk` CLI (`minpack-cli`).

use std::process::Command;
use tempfile::TempDir;

fn mpk_bin() -> &'static str {
    env!("CARGO_BIN_EXE_mpk")
}

#[test]
fn cli_pack_list_info_cat_test_modify_extract_hash_and_completions() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir_all(src.join("docs")).unwrap();
    std::fs::write(src.join("hello.txt"), "Hello from MinPack CLI!").unwrap();
    std::fs::write(src.join("docs/guide.md"), "# Guide\nContent").unwrap();
    let extra = dir.path().join("extra.txt");
    std::fs::write(&extra, "Appended file!").unwrap();

    let zip_path = dir.path().join("bundle.zip");

    // 1. Create archive (`mpk a --json`)
    let out = Command::new(mpk_bin())
        .args(["a", "--json"])
        .arg(&zip_path)
        .arg(&src)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "mpk a failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let created_json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(created_json["filesArchived"].as_u64(), Some(2));

    // 2. List (`mpk l --json`) & Info (`mpk info --json`)
    let out_l = Command::new(mpk_bin())
        .args(["l", "--json"])
        .arg(&zip_path)
        .output()
        .unwrap();
    assert!(out_l.status.success());
    let list_json: serde_json::Value = serde_json::from_slice(&out_l.stdout).unwrap();
    assert_eq!(list_json["summary"]["totalFiles"].as_u64(), Some(2));

    let out_info = Command::new(mpk_bin())
        .args(["info", "--json"])
        .arg(&zip_path)
        .output()
        .unwrap();
    assert!(out_info.status.success());
    let info_json: serde_json::Value = serde_json::from_slice(&out_info.stdout).unwrap();
    assert_eq!(info_json["supportsModify"].as_bool(), Some(true));

    // 3. `mpk cat` single entry straight to stdout
    let out_cat = Command::new(mpk_bin())
        .arg("cat")
        .arg(&zip_path)
        .arg("src/hello.txt")
        .output()
        .unwrap();
    assert!(out_cat.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out_cat.stdout),
        "Hello from MinPack CLI!"
    );

    // 4. `mpk add`, `mpk rn`, `mpk rm`, and `mpk t --json`
    let out_add = Command::new(mpk_bin())
        .args(["add", "--in-dir", "added", "--json"])
        .arg(&zip_path)
        .arg(&extra)
        .output()
        .unwrap();
    assert!(
        out_add.status.success(),
        "mpk add failed: {}",
        String::from_utf8_lossy(&out_add.stderr)
    );

    let out_rn = Command::new(mpk_bin())
        .args(["rn", "--json"])
        .arg(&zip_path)
        .args(["src/hello.txt", "src/greeting.txt"])
        .output()
        .unwrap();
    assert!(out_rn.status.success());

    let out_rm = Command::new(mpk_bin())
        .args(["rm", "--json"])
        .arg(&zip_path)
        .arg("src/docs/guide.md")
        .output()
        .unwrap();
    assert!(out_rm.status.success());

    let out_t = Command::new(mpk_bin())
        .args(["t", "--json"])
        .arg(&zip_path)
        .output()
        .unwrap();
    assert!(out_t.status.success());
    let test_json: serde_json::Value = serde_json::from_slice(&out_t.stdout).unwrap();
    assert_eq!(test_json["ok"].as_bool(), Some(true));

    // 5. Selective glob extract (`mpk x`) + flat extract (`mpk e`)
    let ext_glob = dir.path().join("ext_glob");
    let out_x = Command::new(mpk_bin())
        .args(["x", "--mode", "direct", "-o"])
        .arg(&ext_glob)
        .arg(&zip_path)
        .arg("*/greeting.txt")
        .output()
        .unwrap();
    assert!(
        out_x.status.success(),
        "mpk x glob failed: {}",
        String::from_utf8_lossy(&out_x.stderr)
    );
    assert!(ext_glob.join("src/greeting.txt").is_file());
    assert!(!ext_glob.join("added/extra.txt").exists());

    let ext_flat = dir.path().join("ext_flat");
    let out_e = Command::new(mpk_bin())
        .args(["e", "-o"])
        .arg(&ext_flat)
        .arg(&zip_path)
        .output()
        .unwrap();
    assert!(out_e.status.success());
    assert!(ext_flat.join("greeting.txt").is_file());
    assert!(ext_flat.join("extra.txt").is_file());

    // 6. `mpk fix-utf8` in-place + `mpk hash --json` + `mpk completions powershell`
    let out_fix = Command::new(mpk_bin())
        .args(["fix-utf8", "--json"])
        .arg(&zip_path)
        .output()
        .unwrap();
    assert!(out_fix.status.success());

    let out_hash = Command::new(mpk_bin())
        .args(["hash", "--json"])
        .arg(&zip_path)
        .output()
        .unwrap();
    assert!(out_hash.status.success());
    let hash_json: serde_json::Value = serde_json::from_slice(&out_hash.stdout).unwrap();
    assert_eq!(hash_json[0]["sha256"].as_str().unwrap().len(), 64);
    assert_eq!(hash_json[0]["blake3"].as_str().unwrap().len(), 64);

    let out_comp = Command::new(mpk_bin())
        .args(["completions", "powershell"])
        .output()
        .unwrap();
    assert!(out_comp.status.success());
    assert!(String::from_utf8_lossy(&out_comp.stdout).contains("Register-ArgumentCompleter"));
}

#[test]
fn cli_rejects_invalid_extensions_encryption_on_tar_and_self_inclusion() {
    let dir = TempDir::new().unwrap();
    let f = dir.path().join("sample.txt");
    std::fs::write(&f, b"abc").unwrap();

    // Unsupported `.rar` output must fail (not silently write ZIP!)
    let bad_rar = Command::new(mpk_bin())
        .arg("a")
        .arg(dir.path().join("out.rar"))
        .arg(&f)
        .output()
        .unwrap();
    assert!(!bad_rar.status.success());

    // Password on `.tar.zst` must fail
    let bad_tar_pw = Command::new(mpk_bin())
        .args(["a", "-p", "secret"])
        .arg(dir.path().join("enc.tar.zst"))
        .arg(&f)
        .output()
        .unwrap();
    assert!(!bad_tar_pw.status.success());

    // Self-inclusion (`mpk a dir/out.zip dir/`) must fail
    let self_inc = Command::new(mpk_bin())
        .arg("a")
        .arg(dir.path().join("inside.zip"))
        .arg(dir.path())
        .output()
        .unwrap();
    assert!(!self_inc.status.success());

    // Level `0` (Store mode) is supported for ZIP, while out-of-range level `10` must fail
    let store_zip = dir.path().join("store_lvl0.zip");
    let ok_lvl0 = Command::new(mpk_bin())
        .args(["a", "-l", "0"])
        .arg(&store_zip)
        .arg(&f)
        .output()
        .unwrap();
    assert!(ok_lvl0.status.success());

    let bad_lvl = Command::new(mpk_bin())
        .args(["a", "-l", "10"])
        .arg(dir.path().join("lvl.zip"))
        .arg(&f)
        .output()
        .unwrap();
    assert!(!bad_lvl.status.success());
}

#[test]
fn cli_mpk_keyfile_modify_7z_nosolid_split_tar_bz2_and_verify_exit_code() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("payload");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("báo_cáo.txt"), "Nội dung Tiếng Việt NFC ✓").unwrap();
    std::fs::write(src.join("notes.txt"), "Keep notes\n".repeat(400)).unwrap();

    // 1. `.mpk` vault with keyfile + Argon2 fast + `rn` + `rm` + verify
    let keyfile = dir.path().join("my.key");
    std::fs::write(&keyfile, b"cli-keyfile-secret-bytes-2026").unwrap();
    let mpk_path = dir.path().join("vault.mpk");
    let out_mk = Command::new(mpk_bin())
        .args([
            "a",
            "-p",
            "CliVault!26",
            "--keyfile",
            keyfile.to_str().unwrap(),
            "--argon2",
            "fast",
            "--json",
        ])
        .arg(&mpk_path)
        .arg(&src)
        .output()
        .unwrap();
    assert!(
        out_mk.status.success(),
        "mpk a .mpk failed: {}",
        String::from_utf8_lossy(&out_mk.stderr)
    );

    let out_rn = Command::new(mpk_bin())
        .args([
            "rn",
            "-p",
            "CliVault!26",
            "--keyfile",
            keyfile.to_str().unwrap(),
            "--json",
        ])
        .arg(&mpk_path)
        .args(["payload/notes.txt", "payload/renamed.txt"])
        .output()
        .unwrap();
    assert!(
        out_rn.status.success(),
        "mpk rn .mpk failed: {}",
        String::from_utf8_lossy(&out_rn.stderr)
    );

    let out_rm = Command::new(mpk_bin())
        .args([
            "rm",
            "-p",
            "CliVault!26",
            "--keyfile",
            keyfile.to_str().unwrap(),
            "--json",
        ])
        .arg(&mpk_path)
        .arg("payload/renamed.txt")
        .output()
        .unwrap();
    assert!(
        out_rm.status.success(),
        "mpk rm .mpk failed: {}",
        String::from_utf8_lossy(&out_rm.stderr)
    );

    // Unicode Vietnamese glob extraction from encrypted vault
    let ext_vn = dir.path().join("ext_vn");
    let out_xvn = Command::new(mpk_bin())
        .args([
            "x",
            "-p",
            "CliVault!26",
            "--keyfile",
            keyfile.to_str().unwrap(),
            "--mode",
            "direct",
            "-o",
        ])
        .arg(&ext_vn)
        .arg(&mpk_path)
        .arg("*báo_cáo*")
        .output()
        .unwrap();
    assert!(
        out_xvn.status.success(),
        "Unicode glob extract failed: {}",
        String::from_utf8_lossy(&out_xvn.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(ext_vn.join("payload/báo_cáo.txt")).unwrap(),
        "Nội dung Tiếng Việt NFC ✓"
    );

    // 2. `.7z` with `--no-solid`
    let sz_path = dir.path().join("nosolid.7z");
    let out_7z = Command::new(mpk_bin())
        .args(["a", "--no-solid", "--json"])
        .arg(&sz_path)
        .arg(&src)
        .output()
        .unwrap();
    assert!(
        out_7z.status.success(),
        "7z --no-solid failed: {}",
        String::from_utf8_lossy(&out_7z.stderr)
    );

    // 3. `.tar` & `.tar.bz2` creation + verify
    for name in ["plain.tar", "packed.tar.bz2"] {
        let p = dir.path().join(name);
        let mk = Command::new(mpk_bin())
            .args(["a", "--json"])
            .arg(&p)
            .arg(&src)
            .output()
            .unwrap();
        assert!(
            mk.status.success(),
            "mpk a {name} failed: {}",
            String::from_utf8_lossy(&mk.stderr)
        );
        let tv = Command::new(mpk_bin())
            .args(["t", "--json"])
            .arg(&p)
            .output()
            .unwrap();
        assert!(tv.status.success());
    }

    // 4. `--split` multi-volume creation + list
    let big_bin = dir.path().join("blob.bin");
    let mut rand_data = vec![0u8; 160 * 1024];
    let mut s = 0x1234_5678u32;
    for b in &mut rand_data {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        *b = (s >> 24) as u8;
    }
    std::fs::write(&big_bin, &rand_data).unwrap();
    let split_base = dir.path().join("chunked.zip");
    let out_sp = Command::new(mpk_bin())
        .args(["a", "-l", "0", "--split", "64K", "--json"])
        .arg(&split_base)
        .arg(&big_bin)
        .output()
        .unwrap();
    assert!(
        out_sp.status.success(),
        "mpk a --split failed: {}",
        String::from_utf8_lossy(&out_sp.stderr)
    );
    let vol1 = dir.path().join("chunked.zip.001");
    assert!(vol1.is_file());
    assert!(dir.path().join("chunked.zip.002").is_file());
    let out_spl = Command::new(mpk_bin())
        .args(["t", "--json"])
        .arg(&vol1)
        .output()
        .unwrap();
    assert!(out_spl.status.success());

    // 5. Corrupted ZIP returns exit code 2 on `mpk t`
    let bad_zip = dir.path().join("corrupt.zip");
    let mk_bad = Command::new(mpk_bin())
        .arg("a")
        .arg(&bad_zip)
        .arg(src.join("notes.txt"))
        .output()
        .unwrap();
    assert!(mk_bad.status.success());
    let mut raw = std::fs::read(&bad_zip).unwrap();
    // Flip a byte inside compressed payload (right after 30-byte local header + filename)
    if raw.len() > 60 {
        raw[55] ^= 0xFF;
    }
    std::fs::write(&bad_zip, &raw).unwrap();
    let bad_t = Command::new(mpk_bin())
        .arg("t")
        .arg(&bad_zip)
        .output()
        .unwrap();
    assert_eq!(
        bad_t.status.code(),
        Some(2),
        "Corrupted archive verification must exit with code 2"
    );

    // 6. `release-hash` and `release-sign` with temporary Ed25519 key
    let rel_key = dir.path().join("rel_test.key");
    let _pub = minpack_updater::generate_release_keypair(&rel_key).unwrap();
    let manifest_p = dir.path().join("latest.json");
    let now = chrono::Utc::now();
    let sample_manifest = serde_json::json!({
        "schemaVersion": 2,
        "keyId": "main-2026",
        "version": "0.4.0",
        "publishedAt": now.to_rfc3339(),
        "expiresAt": (now + chrono::Duration::days(180)).to_rfc3339(),
        "releaseUrl": "https://github.com/pqminh-4/MinPack/releases/tag/v0.4.0",
        "notesVi": "Ghi chú",
        "notesEn": "Notes",
        "artifacts": {}
    });
    std::fs::write(
        &manifest_p,
        serde_json::to_vec_pretty(&sample_manifest).unwrap(),
    )
    .unwrap();

    let out_rh = Command::new(mpk_bin())
        .arg("release-hash")
        .arg(&manifest_p)
        .output()
        .unwrap();
    assert!(
        out_rh.status.success(),
        "release-hash failed: {}",
        String::from_utf8_lossy(&out_rh.stderr)
    );
    let rh_json: serde_json::Value = serde_json::from_slice(&out_rh.stdout).unwrap();
    assert_eq!(rh_json["sha256"].as_str().unwrap().len(), 64);
    assert_eq!(rh_json["blake3"].as_str().unwrap().len(), 64);

    let sig_out = dir.path().join("latest.json.sig");
    let out_rs = Command::new(mpk_bin())
        .args(["release-sign", "--manifest"])
        .arg(&manifest_p)
        .arg("--key")
        .arg(&rel_key)
        .arg("--out")
        .arg(&sig_out)
        .arg("--allow-custom-key")
        .output()
        .unwrap();
    assert!(
        out_rs.status.success(),
        "release-sign failed: {}",
        String::from_utf8_lossy(&out_rs.stderr)
    );
    assert!(sig_out.is_file());
    assert!(!std::fs::read_to_string(&sig_out).unwrap().trim().is_empty());
}
