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

    // Invalid compression level `0` must fail
    let bad_lvl = Command::new(mpk_bin())
        .args(["a", "-l", "0"])
        .arg(dir.path().join("lvl.zip"))
        .arg(&f)
        .output()
        .unwrap();
    assert!(!bad_lvl.status.success());
}
