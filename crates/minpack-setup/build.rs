use std::env;
use std::fs::File;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=MINPACK_SETUP_PAYLOAD_DIR");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let payload_out = out_dir.join("payload.tar.zst");

    let out_file = File::create(&payload_out).expect("create payload.tar.zst");
    let zstd_enc = zstd::stream::Encoder::new(out_file, 11).expect("zstd encoder");
    let mut tar_builder = tar::Builder::new(zstd_enc);

    if let Ok(payload_dir) = env::var("MINPACK_SETUP_PAYLOAD_DIR") {
        let dir_path = PathBuf::from(&payload_dir);
        println!("cargo:rerun-if-changed={}", dir_path.display());
        if dir_path.is_dir() {
            tar_builder
                .append_dir_all(".", &dir_path)
                .expect("pack setup payload into tar.zst");
        }
    }

    let zstd_enc = tar_builder.into_inner().expect("finish tar");
    zstd_enc.finish().expect("finish zstd");
}
