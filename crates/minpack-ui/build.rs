fn main() {
    println!("cargo:rerun-if-changed=assets/icons/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        let ico = std::path::Path::new("assets/icons/icon.ico");
        if ico.exists() {
            res.set_icon("assets/icons/icon.ico");
        }
        res.set("ProductName", "MinPack");
        res.set(
            "FileDescription",
            "MinPack — Native Multi-Core Rust Archiver & Argon2id Vault",
        );
        res.set("CompanyName", "MinPack Contributors");
        res.set("OriginalFilename", "MinPack.exe");
        let _ = res.compile();
    }
}
