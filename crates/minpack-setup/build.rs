use std::env;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

fn scan_payload_dir(dir: &Path) -> (u64, usize) {
    let mut bytes = 0u64;
    let mut files = 0usize;
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            println!("cargo:rerun-if-changed={}", path.display());
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                let (b, f) = scan_payload_dir(&path);
                bytes = bytes.saturating_add(b);
                files = files.saturating_add(f);
            } else if meta.is_file() {
                bytes = bytes.saturating_add(meta.len());
                files = files.saturating_add(1);
            }
        }
    }
    (bytes, files)
}

fn compute_blake3_hex(path: &Path) -> String {
    let mut f = File::open(path).expect("open payload.tar.zst for BLAKE3");
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).expect("read payload.tar.zst");
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    hasher.finalize().to_hex().to_string()
}

fn main() {
    println!("cargo:rerun-if-env-changed=MINPACK_SETUP_PAYLOAD_DIR");
    println!("cargo:rerun-if-changed=../minpack-ui/assets/icons/icon.ico");
    println!("cargo:rerun-if-changed=../minpack-ui/assets/icons/128x128.png");
    println!("cargo:rerun-if-changed=../minpack-ui/assets/icons/128x128@2x.png");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let payload_out = out_dir.join("payload.tar.zst");

    let mut uncompressed_bytes = 0u64;
    let mut file_count = 0usize;

    let out_file = File::create(&payload_out).expect("create payload.tar.zst");
    let mut zstd_enc = zstd::stream::Encoder::new(out_file, 11).expect("zstd encoder");
    zstd_enc
        .include_checksum(true)
        .expect("enable Zstd frame checksum");
    let mut tar_builder = tar::Builder::new(zstd_enc);

    if let Ok(payload_dir) = env::var("MINPACK_SETUP_PAYLOAD_DIR") {
        let dir_path = PathBuf::from(&payload_dir);
        println!("cargo:rerun-if-changed={}", dir_path.display());
        if !dir_path.is_dir() {
            panic!(
                "MINPACK_SETUP_PAYLOAD_DIR='{}' does not exist or is not a directory",
                dir_path.display()
            );
        }
        let (b, f) = scan_payload_dir(&dir_path);
        if f == 0 {
            panic!(
                "MINPACK_SETUP_PAYLOAD_DIR='{}' is empty (0 files)",
                dir_path.display()
            );
        }
        uncompressed_bytes = b;
        file_count = f;
        tar_builder
            .append_dir_all(".", &dir_path)
            .expect("pack setup payload into tar.zst");
    } else {
        println!(
            "cargo:warning=MINPACK_SETUP_PAYLOAD_DIR is unset; minpack-setup built without embedded payload"
        );
    }

    let zstd_enc = tar_builder.into_inner().expect("finish tar");
    zstd_enc.finish().expect("finish zstd");

    let compressed_bytes = fs::metadata(&payload_out).map(|m| m.len()).unwrap_or(0);
    let blake3_hex = compute_blake3_hex(&payload_out);
    let meta_rs = format!(
        "pub const PAYLOAD_UNCOMPRESSED_BYTES: u64 = {uncompressed_bytes};\n\
         pub const PAYLOAD_COMPRESSED_BYTES: u64 = {compressed_bytes};\n\
         pub const PAYLOAD_FILE_COUNT: usize = {file_count};\n\
         pub const PAYLOAD_BLAKE3_HEX: &str = \"{blake3_hex}\";\n"
    );
    fs::write(out_dir.join("payload_meta.rs"), meta_rs).expect("write payload_meta.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("MANIFEST_DIR"));
        let ico_path = manifest_dir
            .join("..")
            .join("minpack-ui")
            .join("assets")
            .join("icons")
            .join("icon.ico");
        let pkg_ver = env!("CARGO_PKG_VERSION").to_string();
        let mut res = winresource::WindowsResource::new();
        if ico_path.exists() {
            res.set_icon(&ico_path.display().to_string());
        }
        res.set("ProductName", "MinPack Setup");
        res.set("FileDescription", "MinPack Installer & Maintenance Tool");
        res.set("CompanyName", "MinPack Contributors");
        res.set(
            "LegalCopyright",
            "Copyright (c) MinPack Contributors (MIT OR Apache-2.0)",
        );
        res.set(
            "OriginalFilename",
            &format!("MinPack_{pkg_ver}_x64-setup.exe"),
        );
        res.set("InternalName", "minpack-setup");
        res.set("ProductVersion", &pkg_ver);
        res.set("FileVersion", &pkg_ver);
        res.compile().expect("compile Windows PE resources");
    }
}
