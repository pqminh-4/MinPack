//! HTTPS Native-TLS Update Client (Windows SChannel + System Proxy, zero CMake/OpenSSL).

use crate::error::{UpdateError, UpdateResult};
use crate::manifest::{
    ArtifactInfo, CheckOutcome, DEFAULT_MANIFEST_URL, DEFAULT_SIGNATURE_URL, InstallMode,
    UpdateManifest, UpdateOffer, is_newer_version, parse_manifest, select_artifact,
};
use crate::verify::{
    embedded_public_key, encode_hex, validate_allowed_download_url, verify_manifest_signature,
};
use minpack_core::CancelToken;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
const MAX_SIG_BYTES: u64 = 4096;

#[derive(Debug, Clone, Copy)]
pub struct DownloadProgress {
    pub bytes_done: u64,
    pub total_bytes: u64,
    pub speed_bps: u64,
}

fn build_http_agent(timeout: Duration) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();

    let cfg = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(timeout))
        .user_agent(format!("MinPack-Updater/{}", env!("CARGO_PKG_VERSION")))
        .build();

    ureq::Agent::new_with_config(cfg)
}

/// Checks official GitHub Releases for a newer signed update manifest.
pub fn check_official_update(
    current_version: &str,
    install_mode: InstallMode,
    skipped_version: Option<&str>,
    manual: bool,
) -> UpdateResult<CheckOutcome> {
    let pubkey = embedded_public_key()?;
    check_update_from_urls(
        DEFAULT_MANIFEST_URL,
        DEFAULT_SIGNATURE_URL,
        &pubkey,
        current_version,
        install_mode,
        skipped_version,
        manual,
        true,
    )
}

/// Flexible update check supporting custom URLs & keys (used for unit/mock-server testing too).
#[allow(clippy::too_many_arguments)]
pub fn check_update_from_urls(
    manifest_url: &str,
    sig_url: &str,
    public_key: &[u8; 32],
    current_version: &str,
    install_mode: InstallMode,
    skipped_version: Option<&str>,
    manual: bool,
    enforce_github_host: bool,
) -> UpdateResult<CheckOutcome> {
    let manifest = fetch_and_verify_manifest(manifest_url, sig_url, public_key)?;

    if !is_newer_version(current_version, &manifest.version)? {
        return Ok(CheckOutcome::UpToDate {
            current_version: current_version.to_string(),
        });
    }

    if !manual {
        if let Some(skip) = skipped_version {
            if skip.trim().trim_start_matches('v') == manifest.version.trim().trim_start_matches('v')
            {
                return Ok(CheckOutcome::Skipped {
                    version: manifest.version,
                });
            }
        }
    }

    let artifact = select_artifact(&manifest, install_mode)?;
    if enforce_github_host {
        validate_allowed_download_url(&artifact.url)?;
    }

    Ok(CheckOutcome::UpdateAvailable(UpdateOffer {
        current_version: current_version.to_string(),
        manifest,
        install_mode,
        artifact,
        signature_verified: true,
    }))
}

pub fn fetch_and_verify_manifest(
    manifest_url: &str,
    sig_url: &str,
    public_key: &[u8; 32],
) -> UpdateResult<UpdateManifest> {
    let agent = build_http_agent(Duration::from_secs(15));

    let manifest_bytes = agent
        .get(manifest_url)
        .call()
        .map_err(|e| UpdateError::Network(format!("GET latest.json: {e}")))?
        .body_mut()
        .with_config()
        .limit(MAX_MANIFEST_BYTES)
        .read_to_vec()
        .map_err(|e| UpdateError::Network(format!("Read latest.json: {e}")))?;

    let sig_text = agent
        .get(sig_url)
        .call()
        .map_err(|e| UpdateError::Network(format!("GET latest.json.sig: {e}")))?
        .body_mut()
        .with_config()
        .limit(MAX_SIG_BYTES)
        .read_to_string()
        .map_err(|e| UpdateError::Network(format!("Read latest.json.sig: {e}")))?;

    verify_manifest_signature(&manifest_bytes, &sig_text, public_key)?;
    parse_manifest(&manifest_bytes)
}

/// Streams an update artifact to `staging_dir` while computing BOTH SHA-256 and BLAKE3 on the fly.
/// Any mismatch or cancellation immediately deletes the partial file.
pub fn download_verified_artifact<F>(
    artifact: &ArtifactInfo,
    staging_dir: &Path,
    enforce_github_host: bool,
    cancel: &CancelToken,
    mut on_progress: F,
) -> UpdateResult<PathBuf>
where
    F: FnMut(DownloadProgress),
{
    if enforce_github_host {
        validate_allowed_download_url(&artifact.url)?;
    }

    std::fs::create_dir_all(staging_dir)?;
    // Sanitize filename to prevent path traversal
    let safe_name = Path::new(&artifact.file_name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("minpack_update.bin");
    let dest_path = staging_dir.join(safe_name);
    let part_path = staging_dir.join(format!("{safe_name}.part"));

    let agent = build_http_agent(Duration::from_secs(300));
    let response = agent
        .get(&artifact.url)
        .call()
        .map_err(|e| UpdateError::Network(format!("Download artifact failed: {e}")))?;

    let mut reader = response.into_body().into_reader();
    let mut out = File::create(&part_path)?;
    let mut sha = Sha256::new();
    let mut b3 = blake3::Hasher::new();

    let mut buf = [0u8; 64 * 1024];
    let mut done = 0u64;
    let t0 = Instant::now();
    let mut last_emit = Instant::now();

    loop {
        if cancel.is_cancelled() {
            drop(out);
            let _ = std::fs::remove_file(&part_path);
            return Err(UpdateError::Cancelled);
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let slice = &buf[..n];
        out.write_all(slice)?;
        sha.update(slice);
        b3.update(slice);
        done = done.saturating_add(n as u64);

        if last_emit.elapsed() >= Duration::from_millis(75) || done >= artifact.size_bytes {
            let elapsed = t0.elapsed().as_secs_f64().max(0.001);
            on_progress(DownloadProgress {
                bytes_done: done,
                total_bytes: artifact.size_bytes.max(done),
                speed_bps: (done as f64 / elapsed) as u64,
            });
            last_emit = Instant::now();
        }
    }
    out.flush()?;
    drop(out);

    let sha_hex = encode_hex(&sha.finalize());
    let b3_hex = b3.finalize().to_hex().to_string();

    if done != artifact.size_bytes {
        let _ = std::fs::remove_file(&part_path);
        return Err(UpdateError::IntegrityMismatch {
            kind: "SIZE",
            expected: artifact.size_bytes.to_string(),
            actual: done.to_string(),
        });
    }
    if !sha_hex.eq_ignore_ascii_case(artifact.sha256.trim()) {
        let _ = std::fs::remove_file(&part_path);
        return Err(UpdateError::IntegrityMismatch {
            kind: "SHA-256",
            expected: artifact.sha256.to_lowercase(),
            actual: sha_hex,
        });
    }
    if !b3_hex.eq_ignore_ascii_case(artifact.blake3.trim()) {
        let _ = std::fs::remove_file(&part_path);
        return Err(UpdateError::IntegrityMismatch {
            kind: "BLAKE3",
            expected: artifact.blake3.to_lowercase(),
            actual: b3_hex,
        });
    }

    if dest_path.exists() {
        let _ = std::fs::remove_file(&dest_path);
    }
    std::fs::rename(&part_path, &dest_path)?;
    Ok(dest_path)
}
