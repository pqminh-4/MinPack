//! Defense-in-depth Cryptographic Verification:
//! 1. Ed25519 strict signature (`latest.json.sig`) against embedded 32-byte Public Key
//! 2. Official GitHub HTTPS download URL allowlist
//! 3. Streaming Dual Hash verification (SHA-256 + BLAKE3) + exact file size check

use crate::error::{UpdateError, UpdateResult};
use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// Official MinPack Ed25519 Release Signing Public Key (32 bytes, hex-encoded).
/// Corresponding private key lives strictly outside git at `%USERPROFILE%\.minpack-signing\release.key`.
pub const RELEASE_PUBLIC_KEY_HEX: &str =
    "359a500aa897926a79ae6115f00eb6e2b0b5bb9535f7ed0e8bd180346f634874";

pub const ALLOWED_DOWNLOAD_PREFIX: &str = "https://github.com/pqminh-4/MinPack/releases/download/";

pub fn default_private_key_path() -> PathBuf {
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        PathBuf::from(home)
            .join(".minpack-signing")
            .join("release.key")
    } else {
        PathBuf::from(".minpack-signing").join("release.key")
    }
}

pub fn decode_hex_32(hex_str: &str) -> UpdateResult<[u8; 32]> {
    let s = hex_str.trim();
    if s.len() != 64 {
        return Err(UpdateError::SignatureInvalid(format!(
            "Expected 64 hex chars for Ed25519 key, got {}",
            s.len()
        )));
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16)
            .map_err(|_| UpdateError::SignatureInvalid("Malformed hex public key".to_string()))?;
    }
    Ok(out)
}

pub fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn embedded_public_key() -> UpdateResult<[u8; 32]> {
    decode_hex_32(RELEASE_PUBLIC_KEY_HEX)
}

/// Strictly verifies a Base64-encoded 64-byte Ed25519 signature over raw `latest.json` bytes.
pub fn verify_manifest_signature(
    manifest_bytes: &[u8],
    sig_text: &str,
    public_key_bytes: &[u8; 32],
) -> UpdateResult<()> {
    let sig_raw = base64::engine::general_purpose::STANDARD
        .decode(sig_text.trim())
        .map_err(|e| UpdateError::SignatureInvalid(format!("Invalid Base64 signature: {e}")))?;
    let sig_arr: [u8; 64] = sig_raw.try_into().map_err(|_| {
        UpdateError::SignatureInvalid("Signature must be exactly 64 bytes".to_string())
    })?;
    let signature = Signature::from_bytes(&sig_arr);
    let verifying_key = VerifyingKey::from_bytes(public_key_bytes)
        .map_err(|e| UpdateError::SignatureInvalid(format!("Invalid Ed25519 public key: {e}")))?;

    verifying_key
        .verify_strict(manifest_bytes, &signature)
        .map_err(|e| UpdateError::SignatureInvalid(format!("Signature mismatch: {e}")))
}

/// Enforces that manifest download URLs strictly point to official HTTPS GitHub Releases.
pub fn validate_allowed_download_url(url: &str) -> UpdateResult<()> {
    if url.starts_with(ALLOWED_DOWNLOAD_PREFIX) && !url.contains("..") {
        Ok(())
    } else {
        Err(UpdateError::DisallowedUrl(url.to_string()))
    }
}

/// Computes both SHA-256 and BLAKE3 in a single streaming 64 KiB pass over a file on disk.
pub fn compute_dual_hashes(path: &Path) -> UpdateResult<(String, String, u64)> {
    let mut file = File::open(path)?;
    let mut sha = Sha256::new();
    let mut b3 = blake3::Hasher::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;

    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        sha.update(&buf[..n]);
        b3.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }

    let sha_hex = encode_hex(&sha.finalize());
    let b3_hex = b3.finalize().to_hex().to_string();
    Ok((sha_hex, b3_hex, total))
}

/// Verifies exact file size, SHA-256 digest, and BLAKE3 digest simultaneously.
pub fn verify_file_integrity(
    path: &Path,
    expected_sha256: &str,
    expected_blake3: &str,
    expected_size: u64,
) -> UpdateResult<()> {
    let (sha_hex, b3_hex, actual_size) = compute_dual_hashes(path)?;

    if actual_size != expected_size {
        return Err(UpdateError::IntegrityMismatch {
            kind: "SIZE",
            expected: expected_size.to_string(),
            actual: actual_size.to_string(),
        });
    }
    if !sha_hex.eq_ignore_ascii_case(expected_sha256.trim()) {
        return Err(UpdateError::IntegrityMismatch {
            kind: "SHA-256",
            expected: expected_sha256.to_lowercase(),
            actual: sha_hex,
        });
    }
    if !b3_hex.eq_ignore_ascii_case(expected_blake3.trim()) {
        return Err(UpdateError::IntegrityMismatch {
            kind: "BLAKE3",
            expected: expected_blake3.to_lowercase(),
            actual: b3_hex,
        });
    }
    Ok(())
}

/// Generates a fresh Ed25519 release signing keypair, storing the private key securely outside git.
/// Returns `(public_key_hex, private_key_path)`.
pub fn generate_release_keypair(private_key_path: &Path) -> UpdateResult<String> {
    let mut rng = rand::rng();
    let mut secret = Zeroizing::new([0u8; 32]);
    use rand::Rng;
    rng.fill_bytes(&mut *secret);
    let signing_key = SigningKey::from_bytes(&secret);
    let pub_hex = encode_hex(signing_key.verifying_key().as_bytes());

    if let Some(parent) = private_key_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let key_b64 = Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(&*secret));
    std::fs::write(private_key_path, key_b64.as_bytes())?;
    Ok(pub_hex)
}

/// Signs raw `latest.json` bytes using the local Ed25519 private key and returns Base64 signature + public key hex.
pub fn sign_manifest_bytes(
    manifest_bytes: &[u8],
    private_key_path: &Path,
) -> UpdateResult<(String, String)> {
    let key_b64 = Zeroizing::new(std::fs::read_to_string(private_key_path)?);
    let raw = Zeroizing::new(
        base64::engine::general_purpose::STANDARD
            .decode(key_b64.trim())
            .map_err(|e| UpdateError::SignatureInvalid(format!("Invalid private key file: {e}")))?,
    );
    let secret: [u8; 32] = raw.as_slice().try_into().map_err(|_| {
        UpdateError::SignatureInvalid("Private key must decode to 32 bytes".to_string())
    })?;
    let signing_key = SigningKey::from_bytes(&secret);
    let sig = signing_key.sign(manifest_bytes);
    let sig_b64 = base64::engine::general_purpose::STANDARD.encode(sig.to_bytes());
    let pub_bytes = *signing_key.verifying_key().as_bytes();

    // Immediate self-verification cross-check
    verify_manifest_signature(manifest_bytes, &sig_b64, &pub_bytes)?;

    Ok((sig_b64, encode_hex(&pub_bytes)))
}
