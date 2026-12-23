//! Defense-in-depth Cryptographic Verification (Ed25519 v2):
//! 1. Ed25519 strict signature (`latest.json.sig`) with explicit domain separation
//!    (`minpack-manifest-v2\0`) and rotatable embedded public key ring
//! 2. Structural HTTPS GitHub URL allowlist (download, manifest, release page, redirect hosts)
//! 3. Streaming Dual Hash verification (SHA-256 + BLAKE3) + exact file size check

use crate::error::{UpdateError, UpdateResult};
use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// Explicit domain separation prefix for MinPack Auto-Update v2 manifest signatures.
pub const MANIFEST_SIG_DOMAIN: &[u8] = b"minpack-manifest-v2\0";

/// Primary official MinPack Ed25519 Release Signing Key ID & Public Key (32 bytes, hex-encoded).
/// Corresponding private key lives strictly outside git at `%USERPROFILE%\.minpack-signing\release.key`.
pub const RELEASE_KEY_ID: &str = "main-2026";
pub const RELEASE_PUBLIC_KEY_HEX: &str =
    "359a500aa897926a79ae6115f00eb6e2b0b5bb9535f7ed0e8bd180346f634874";

/// Embedded public key ring enabling seamless key rotation in future releases.
pub const RELEASE_PUBLIC_KEYS: &[(&str, &str)] = &[(RELEASE_KEY_ID, RELEASE_PUBLIC_KEY_HEX)];

pub const ALLOWED_DOWNLOAD_PREFIX: &str = "https://github.com/pqminh-4/MinPack/releases/download/";
pub const ALLOWED_RELEASE_PAGE_PREFIX: &str = "https://github.com/pqminh-4/MinPack/releases/";
pub const ALLOWED_MANIFEST_PREFIX: &str = "https://github.com/pqminh-4/MinPack/releases/";
pub const ALLOWED_REDIRECT_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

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

pub fn embedded_public_keyring() -> UpdateResult<Vec<(&'static str, [u8; 32])>> {
    let mut ring = Vec::with_capacity(RELEASE_PUBLIC_KEYS.len());
    for &(id, hex) in RELEASE_PUBLIC_KEYS {
        ring.push((id, decode_hex_32(hex)?));
    }
    Ok(ring)
}

fn build_domain_separated_payload(manifest_bytes: &[u8]) -> Vec<u8> {
    let mut msg = Vec::with_capacity(MANIFEST_SIG_DOMAIN.len() + manifest_bytes.len());
    msg.extend_from_slice(MANIFEST_SIG_DOMAIN);
    msg.extend_from_slice(manifest_bytes);
    msg
}

/// Strictly verifies a Base64-encoded 64-byte Ed25519 v2 signature (domain-separated)
/// over raw `latest.json` bytes against a single 32-byte public key.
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

    let payload = build_domain_separated_payload(manifest_bytes);
    verifying_key
        .verify_strict(&payload, &signature)
        .map_err(|e| UpdateError::SignatureInvalid(format!("Signature mismatch: {e}")))
}

/// Verifies a manifest signature against a key ring (supports key rotation).
pub fn verify_manifest_signature_with_keyring(
    manifest_bytes: &[u8],
    sig_text: &str,
    keyring: &[(&str, [u8; 32])],
) -> UpdateResult<String> {
    let mut last_err = UpdateError::SignatureInvalid("Empty keyring".to_string());
    for (key_id, pk) in keyring {
        match verify_manifest_signature(manifest_bytes, sig_text, pk) {
            Ok(()) => return Ok((*key_id).to_string()),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

/// Structurally validates an HTTPS URL against an exact prefix and rejects path traversal,
/// percent-encoded dot segments, backslashes, userinfo `@`, and shell metacharacters.
fn validate_https_github_prefix(url: &str, required_prefix: &str) -> UpdateResult<()> {
    let trimmed = url.trim();
    if trimmed != url || trimmed.is_empty() {
        return Err(UpdateError::DisallowedUrl(url.to_string()));
    }
    if !trimmed.starts_with(required_prefix) {
        return Err(UpdateError::DisallowedUrl(url.to_string()));
    }
    // Reject control chars, whitespace, backslashes, shell metacharacters, and userinfo
    if trimmed.bytes().any(|b| {
        b <= 0x20
            || matches!(
                b,
                b'\\' | b'"' | b'\'' | b'<' | b'>' | b'|' | b'&' | b'^' | b'`' | b'@'
            )
    }) {
        return Err(UpdateError::DisallowedUrl(url.to_string()));
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("..")
        || lower.contains("%2e")
        || lower.contains("%5c")
        || lower.contains("%2f")
    {
        return Err(UpdateError::DisallowedUrl(url.to_string()));
    }
    Ok(())
}

/// Enforces that manifest download URLs strictly point to official HTTPS GitHub Releases.
pub fn validate_allowed_download_url(url: &str) -> UpdateResult<()> {
    validate_https_github_prefix(url, ALLOWED_DOWNLOAD_PREFIX)
}

/// Enforces that manifest / signature metadata URLs point to official HTTPS GitHub Releases.
pub fn validate_allowed_manifest_url(url: &str) -> UpdateResult<()> {
    validate_https_github_prefix(url, ALLOWED_MANIFEST_PREFIX)
}

/// Enforces that `manifest.release_url` is a safe official HTTPS GitHub Releases page URL
/// (mitigates command/URI injection when opening in the user's browser).
pub fn validate_allowed_release_url(url: &str) -> UpdateResult<()> {
    validate_https_github_prefix(url, ALLOWED_RELEASE_PAGE_PREFIX)
}

/// Validates an HTTP redirect target URL: MUST be HTTPS on an official GitHub / GitHub Assets host.
/// When redirecting on `github.com`, also restricts the path to the official MinPack repository.
pub fn validate_allowed_redirect_url(url: &str) -> UpdateResult<()> {
    let lower_scheme = url
        .get(..8)
        .map(|s| s.eq_ignore_ascii_case("https://"))
        .unwrap_or(false);
    if !lower_scheme {
        return Err(UpdateError::DisallowedUrl(url.to_string()));
    }
    let rest = &url[8..];
    if url
        .bytes()
        .any(|b| b <= 0x20 || b == 0x7F || b == b'\\' || b == b'@')
    {
        return Err(UpdateError::DisallowedUrl(url.to_string()));
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let path_and_query = &rest[authority_end..];
    let host = if let Some((h, port)) = authority.split_once(':') {
        if port != "443" {
            return Err(UpdateError::DisallowedUrl(url.to_string()));
        }
        h
    } else {
        authority
    };
    if host.eq_ignore_ascii_case("github.com") {
        let lower_path = path_and_query.to_ascii_lowercase();
        if !lower_path.starts_with("/pqminh-4/minpack/")
            || lower_path.contains("..")
            || lower_path.contains("%2e")
        {
            return Err(UpdateError::DisallowedUrl(url.to_string()));
        }
        return Ok(());
    }
    if ALLOWED_REDIRECT_HOSTS
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
    {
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

/// Generates a fresh Ed25519 release signing keypair, storing the private key outside git.
/// Returns the 64-character hex-encoded public key.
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
    let key_b64 = Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(*secret));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(private_key_path)?;
    use std::io::Write;
    f.write_all(key_b64.as_bytes())?;
    f.sync_all()?;
    Ok(pub_hex)
}

fn load_signing_key(private_key_path: &Path) -> UpdateResult<SigningKey> {
    let key_b64 = Zeroizing::new(std::fs::read_to_string(private_key_path)?);
    let raw = Zeroizing::new(
        base64::engine::general_purpose::STANDARD
            .decode(key_b64.trim())
            .map_err(|e| UpdateError::SignatureInvalid(format!("Invalid private key file: {e}")))?,
    );
    let mut secret = Zeroizing::new([0u8; 32]);
    if raw.len() != 32 {
        return Err(UpdateError::SignatureInvalid(
            "Private key must decode to 32 bytes".to_string(),
        ));
    }
    secret.copy_from_slice(&raw);
    Ok(SigningKey::from_bytes(&secret))
}

/// Derives the hex-encoded public key from a local Ed25519 private key file without signing probe data.
pub fn public_key_hex_from_private_key(private_key_path: &Path) -> UpdateResult<String> {
    let signing_key = load_signing_key(private_key_path)?;
    Ok(encode_hex(signing_key.verifying_key().as_bytes()))
}

/// Signs raw `latest.json` bytes using the Ed25519 v2 domain-separated scheme.
/// Returns `(base64_signature, public_key_hex)`.
pub fn sign_manifest_bytes(
    manifest_bytes: &[u8],
    private_key_path: &Path,
) -> UpdateResult<(String, String)> {
    let signing_key = load_signing_key(private_key_path)?;
    let payload = build_domain_separated_payload(manifest_bytes);
    let sig = signing_key.sign(&payload);
    let sig_b64 = base64::engine::general_purpose::STANDARD.encode(sig.to_bytes());
    let pub_bytes = *signing_key.verifying_key().as_bytes();

    // Immediate self-verification cross-check
    verify_manifest_signature(manifest_bytes, &sig_b64, &pub_bytes)?;

    Ok((sig_b64, encode_hex(&pub_bytes)))
}
