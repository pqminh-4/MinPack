//! HTTPS Native-TLS Update Client (Windows SChannel + System Proxy, strict HTTPS & redirect allowlist).

use crate::error::{UpdateError, UpdateResult};
use crate::manifest::{
    ArtifactInfo, CheckOutcome, DEFAULT_MANIFEST_URL, DEFAULT_SIGNATURE_URL, InstallMode,
    UpdateManifest, UpdateOffer, check_min_supported_version, is_newer_version, parse_manifest,
    select_artifact, semver_equal,
};
use crate::verify::{
    embedded_public_keyring, encode_hex, validate_allowed_download_url,
    validate_allowed_manifest_url, validate_allowed_redirect_url, validate_allowed_release_url,
    verify_manifest_signature, verify_manifest_signature_with_keyring,
};
use minpack_core::CancelToken;
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
const MAX_SIG_BYTES: u64 = 4096;
const MAX_ARTIFACT_BYTES: u64 = 512 * 1024 * 1024; // Hard 512 MiB cap against disk-exhaustion DoS
const MAX_REDIRECT_HOPS: usize = 6;

#[derive(Debug, Clone, Copy)]
pub struct DownloadProgress {
    pub bytes_done: u64,
    pub total_bytes: u64,
    pub speed_bps: u64,
}

fn build_http_agent(timeout: Duration, https_only: bool) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();

    let cfg = ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(https_only)
        .max_redirects(0) // Redirects are validated hop-by-hop below
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .user_agent(format!("MinPack-Updater/{}", env!("CARGO_PKG_VERSION")))
        .build();

    ureq::Agent::new_with_config(cfg)
}

fn get_with_checked_redirects(
    agent: &ureq::Agent,
    initial_url: &str,
    enforce_github_host: bool,
) -> UpdateResult<(ureq::http::Response<ureq::Body>, String)> {
    let mut current_url = initial_url.to_string();

    for hop in 0..=MAX_REDIRECT_HOPS {
        let resp = agent
            .get(&current_url)
            .call()
            .map_err(|e| UpdateError::Network(format!("GET {current_url}: {e}")))?;

        let status = resp.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            if hop == MAX_REDIRECT_HOPS {
                return Err(UpdateError::Network(
                    "Too many HTTP redirects while fetching update".to_string(),
                ));
            }
            let loc = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| {
                    UpdateError::Network(format!("HTTP {status} redirect missing Location header"))
                })?;
            let next_url = resolve_redirect_url(&current_url, loc)?;
            if enforce_github_host {
                validate_allowed_redirect_url(&next_url)?;
            }
            current_url = next_url;
            continue;
        }

        if !(200..300).contains(&status) {
            return Err(UpdateError::Network(format!(
                "HTTP status {status} for {current_url}"
            )));
        }
        return Ok((resp, current_url));
    }

    Err(UpdateError::Network("Redirect loop aborted".to_string()))
}

fn resolve_redirect_url(base: &str, location: &str) -> UpdateResult<String> {
    let loc = location.trim();
    let lower = loc.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        return Ok(loc.to_string());
    }
    if let Some(rest) = loc.strip_prefix("//") {
        // Protocol-relative URL inherits scheme from base
        if let Some(scheme_end) = base.find("://") {
            let scheme = &base[..scheme_end];
            return Ok(format!("{scheme}://{rest}"));
        }
        return Err(UpdateError::DisallowedUrl(loc.to_string()));
    }
    if loc.starts_with('/') {
        // Resolve root-relative redirect against scheme + authority of base
        if let Some(scheme_end) = base.find("://") {
            let after_scheme = &base[scheme_end + 3..];
            let authority_len = after_scheme.find('/').unwrap_or(after_scheme.len());
            let origin = &base[..scheme_end + 3 + authority_len];
            return Ok(format!("{origin}{loc}"));
        }
    }
    Err(UpdateError::DisallowedUrl(loc.to_string()))
}

/// Checks official GitHub Releases for a newer Ed25519 v2 signed update manifest.
pub fn check_official_update(
    current_version: &str,
    install_mode: InstallMode,
    skipped_version: Option<&str>,
    manual: bool,
) -> UpdateResult<CheckOutcome> {
    let ring = embedded_public_keyring()?;
    validate_allowed_manifest_url(DEFAULT_MANIFEST_URL)?;
    validate_allowed_manifest_url(DEFAULT_SIGNATURE_URL)?;

    let (manifest_bytes, sig_text) =
        fetch_manifest_and_sig_raw(DEFAULT_MANIFEST_URL, DEFAULT_SIGNATURE_URL, true)?;
    let matched_key_id = verify_manifest_signature_with_keyring(&manifest_bytes, &sig_text, &ring)?;
    let manifest = parse_manifest(&manifest_bytes)?;
    if manifest.key_id.trim().is_empty() || manifest.key_id.trim() != matched_key_id {
        return Err(UpdateError::SignatureInvalid(format!(
            "Manifest keyId '{}' does not match verified signing key '{}'",
            manifest.key_id, matched_key_id
        )));
    }

    evaluate_manifest_offer(
        manifest,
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
    if enforce_github_host {
        validate_allowed_manifest_url(manifest_url)?;
        validate_allowed_manifest_url(sig_url)?;
    }

    let manifest =
        fetch_and_verify_manifest_opts(manifest_url, sig_url, public_key, enforce_github_host)?;

    evaluate_manifest_offer(
        manifest,
        current_version,
        install_mode,
        skipped_version,
        manual,
        enforce_github_host,
    )
}

fn evaluate_manifest_offer(
    manifest: UpdateManifest,
    current_version: &str,
    install_mode: InstallMode,
    skipped_version: Option<&str>,
    manual: bool,
    enforce_github_host: bool,
) -> UpdateResult<CheckOutcome> {
    if enforce_github_host {
        validate_allowed_release_url(&manifest.release_url)?;
    }

    if !is_newer_version(current_version, &manifest.version)? {
        return Ok(CheckOutcome::UpToDate {
            current_version: current_version.to_string(),
        });
    }

    check_min_supported_version(current_version, manifest.min_supported_version.as_deref())?;

    if !manual
        && let Some(skip) = skipped_version
        && semver_equal(skip, &manifest.version)
    {
        return Ok(CheckOutcome::Skipped {
            version: manifest.version,
        });
    }

    let selected = select_artifact(&manifest, install_mode)?;
    let artifact = selected.info().clone();
    if enforce_github_host {
        validate_allowed_download_url(&artifact.url)?;
    }

    Ok(CheckOutcome::UpdateAvailable(UpdateOffer {
        current_version: current_version.to_string(),
        manifest,
        install_mode,
        selected,
        artifact,
        signature_verified: true,
    }))
}

fn fetch_and_verify_manifest_opts(
    manifest_url: &str,
    sig_url: &str,
    public_key: &[u8; 32],
    enforce_github_host: bool,
) -> UpdateResult<UpdateManifest> {
    let (manifest_bytes, sig_text) =
        fetch_manifest_and_sig_raw(manifest_url, sig_url, enforce_github_host)?;
    verify_manifest_signature(&manifest_bytes, &sig_text, public_key)?;
    parse_manifest(&manifest_bytes)
}

fn fetch_manifest_and_sig_raw(
    manifest_url: &str,
    sig_url: &str,
    enforce_github_host: bool,
) -> UpdateResult<(Vec<u8>, String)> {
    let agent = build_http_agent(Duration::from_secs(15), enforce_github_host);

    let (mut manifest_resp, resolved_manifest_url) =
        get_with_checked_redirects(&agent, manifest_url, enforce_github_host)?;
    let manifest_bytes = manifest_resp
        .body_mut()
        .with_config()
        .limit(MAX_MANIFEST_BYTES)
        .read_to_vec()
        .map_err(|e| UpdateError::Network(format!("Read latest.json: {e}")))?;

    // If `/releases/latest/download/latest.json` resolved to a concrete version tag on github.com,
    // pin the `.sig` fetch to that same tag so a concurrent release publish never causes a race.
    let effective_sig_url = if sig_url == DEFAULT_SIGNATURE_URL
        && let Some(tag_prefix) = resolved_manifest_url.strip_suffix("/latest.json")
        && tag_prefix.starts_with(crate::verify::ALLOWED_DOWNLOAD_PREFIX)
    {
        format!("{tag_prefix}/latest.json.sig")
    } else {
        sig_url.to_string()
    };

    let (mut sig_resp, _) =
        get_with_checked_redirects(&agent, &effective_sig_url, enforce_github_host)?;
    let sig_text = sig_resp
        .body_mut()
        .with_config()
        .limit(MAX_SIG_BYTES)
        .read_to_string()
        .map_err(|e| UpdateError::Network(format!("Read latest.json.sig: {e}")))?;

    Ok((manifest_bytes, sig_text))
}

struct PartCleanupGuard {
    path: Option<PathBuf>,
}

impl PartCleanupGuard {
    fn new(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }
    fn defuse(&mut self) {
        self.path = None;
    }
}

impl Drop for PartCleanupGuard {
    fn drop(&mut self) {
        if let Some(p) = self.path.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Streams an update artifact to `staging_dir` while computing BOTH SHA-256 and BLAKE3 on the fly.
/// Aborts immediately if streamed bytes exceed `artifact.size_bytes` (or 512 MiB hard cap),
/// and guarantees `.part` cleanup on every error or cancellation path via RAII drop guard.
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
    if artifact.size_bytes == 0 || artifact.size_bytes > MAX_ARTIFACT_BYTES {
        return Err(UpdateError::IntegrityMismatch {
            kind: "SIZE",
            expected: format!("1..={MAX_ARTIFACT_BYTES}"),
            actual: artifact.size_bytes.to_string(),
        });
    }

    std::fs::create_dir_all(staging_dir)?;
    let safe_name = Path::new(&artifact.file_name)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| {
            !s.is_empty()
                && *s != "."
                && *s != ".."
                && !s.contains(':')
                && !s
                    .bytes()
                    .any(|b| b < 0x20 || matches!(b, b'<' | b'>' | b'"' | b'|' | b'?' | b'*'))
        })
        .unwrap_or("minpack_update.bin");
    let dest_path = staging_dir.join(safe_name);
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let part_path = staging_dir.join(format!("{safe_name}.{}.{nonce}.part", std::process::id()));
    let mut part_guard = PartCleanupGuard::new(part_path.clone());

    let agent = build_http_agent(Duration::from_secs(300), enforce_github_host);
    let (response, _) = get_with_checked_redirects(&agent, &artifact.url, enforce_github_host)?;

    let mut reader = response.into_body().into_reader();
    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part_path)?;
    let mut sha = Sha256::new();
    let mut b3 = blake3::Hasher::new();

    let mut buf = [0u8; 64 * 1024];
    let mut done = 0u64;
    let t0 = Instant::now();
    let mut last_emit = Instant::now();

    loop {
        if cancel.is_cancelled() {
            return Err(UpdateError::Cancelled);
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let next_done = done.saturating_add(n as u64);
        if next_done > artifact.size_bytes || next_done > MAX_ARTIFACT_BYTES {
            return Err(UpdateError::IntegrityMismatch {
                kind: "SIZE",
                expected: artifact.size_bytes.to_string(),
                actual: format!(">{next_done}"),
            });
        }
        let slice = &buf[..n];
        out.write_all(slice)?;
        sha.update(slice);
        b3.update(slice);
        done = next_done;

        if last_emit.elapsed() >= Duration::from_millis(75) || done >= artifact.size_bytes {
            let elapsed = t0.elapsed().as_secs_f64().max(0.001);
            on_progress(DownloadProgress {
                bytes_done: done,
                total_bytes: artifact.size_bytes,
                speed_bps: (done as f64 / elapsed) as u64,
            });
            last_emit = Instant::now();
        }
    }
    out.flush()?;
    out.sync_all()?;
    drop(out);

    let sha_hex = encode_hex(&sha.finalize());
    let b3_hex = b3.finalize().to_hex().to_string();

    if done != artifact.size_bytes {
        return Err(UpdateError::IntegrityMismatch {
            kind: "SIZE",
            expected: artifact.size_bytes.to_string(),
            actual: done.to_string(),
        });
    }
    if !sha_hex.eq_ignore_ascii_case(artifact.sha256.trim()) {
        return Err(UpdateError::IntegrityMismatch {
            kind: "SHA-256",
            expected: artifact.sha256.to_lowercase(),
            actual: sha_hex,
        });
    }
    if !b3_hex.eq_ignore_ascii_case(artifact.blake3.trim()) {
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
    part_guard.defuse();
    Ok(dest_path)
}
