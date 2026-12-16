fn main() {
    println!("cargo:rerun-if-changed=exports.def");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        let def_path = format!("{manifest_dir}\\exports.def");
        println!("cargo:rustc-cdylib-link-arg=/DEF:{def_path}");
    }
}
