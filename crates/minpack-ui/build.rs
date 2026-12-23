fn main() {
    println!("cargo:rerun-if-changed=assets/icons/icon.ico");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        let ico = std::path::Path::new("assets/icons/icon.ico");
        if ico.exists() {
            res.set_icon("assets/icons/icon.ico");
        }
        let ver = env!("CARGO_PKG_VERSION");
        res.set("ProductName", "MinPack");
        res.set("ProductVersion", ver);
        res.set("FileVersion", ver);
        res.set(
            "FileDescription",
            "MinPack — Native Multi-Core Rust Archiver & Argon2id Vault",
        );
        res.set("CompanyName", "MinPack Contributors");
        res.set("OriginalFilename", "MinPack.exe");
        if let Err(err) = res.compile() {
            panic!("Failed to compile Windows PE icon/version resources for MinPack.exe: {err}");
        }
    }
}
