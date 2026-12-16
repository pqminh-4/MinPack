use crate::error::{CoreError, CoreResult};
use crate::security::to_windows_long_path;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use hkdf::Hkdf;
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

#[derive(Zeroize, ZeroizeOnDrop)]
pub struct VaultKeys {
    pub data_key: [u8; 32],
    pub index_key: [u8; 32],
}

#[derive(Debug, Clone, Copy)]
pub struct Argon2ParamsConfig {
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

/// Fills a slice with cryptographically secure random bytes from the OS CSPRNG.
pub fn fill_random(dest: &mut [u8]) {
    rand::rng().fill_bytes(dest);
}

pub const MAX_ARGON2_MEM_KIB: u32 = 512 * 1024; // 512 MiB cap against DoS/OOM
pub const MAX_ARGON2_T_COST: u32 = 16;
pub const MAX_ARGON2_P_COST: u32 = 16;

/// Hashes an optional 2FA keyfile using BLAKE3 (streaming, constant zeroized RAM).
pub fn hash_keyfile(path: &Path) -> CoreResult<Zeroizing<[u8; 32]>> {
    let mut f = File::open(to_windows_long_path(path))?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = Zeroizing::new([0u8; 64 * 1024]);
    loop {
        let n = f.read(&mut buf[..])?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(Zeroizing::new(*hasher.finalize().as_bytes()))
}

/// Derives domain-separated AES-256-GCM subkeys (`data_key`, `index_key`) from a password,
/// optional keyfile digest, and 32-byte salt using Argon2id v1.3 + HKDF-SHA256 (MPK v2).
pub fn derive_vault_keys(
    password: &[u8],
    keyfile_hash: Option<&[u8; 32]>,
    salt: &[u8; 32],
    cfg: Argon2ParamsConfig,
) -> CoreResult<VaultKeys> {
    if cfg.m_cost_kib < 1024
        || cfg.m_cost_kib > MAX_ARGON2_MEM_KIB
        || cfg.t_cost == 0
        || cfg.t_cost > MAX_ARGON2_T_COST
        || cfg.p_cost == 0
        || cfg.p_cost > MAX_ARGON2_P_COST
    {
        return Err(CoreError::Crypto(
            "Invalid or excessive Argon2id parameter bounds in archive header".to_string(),
        ));
    }

    // Combine password + optional keyfile cleanly without ambiguity
    let mut combined_secret = Zeroizing::new(Vec::with_capacity(password.len() + 40));
    combined_secret.extend_from_slice(&(password.len() as u32).to_le_bytes());
    combined_secret.extend_from_slice(password);
    if let Some(kf) = keyfile_hash {
        combined_secret.push(1u8);
        combined_secret.extend_from_slice(kf);
    } else {
        combined_secret.push(0u8);
    }

    let params = Params::new(cfg.m_cost_kib, cfg.t_cost, cfg.p_cost, Some(32))
        .map_err(|e| CoreError::Crypto(format!("Argon2id params error: {e}")))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);

    let mut master_key = Zeroizing::new([0u8; 32]);
    argon2
        .hash_password_into(&combined_secret, salt, &mut *master_key)
        .map_err(|e| CoreError::Crypto(format!("Argon2id KDF failed: {e}")))?;

    // RFC 5869 HKDF-SHA256 domain separation (MPK v2)
    let hk = Hkdf::<Sha256>::from_prk(&*master_key)
        .map_err(|e| CoreError::Crypto(format!("HKDF error: {e}")))?;

    let mut keys = VaultKeys {
        data_key: [0u8; 32],
        index_key: [0u8; 32],
    };
    hk.expand(b"minpack-v2-data-aead", &mut keys.data_key)
        .map_err(|e| CoreError::Crypto(format!("HKDF expand data error: {e}")))?;
    hk.expand(b"minpack-v2-index-aead", &mut keys.index_key)
        .map_err(|e| CoreError::Crypto(format!("HKDF expand index error: {e}")))?;

    Ok(keys)
}

/// Derives a guaranteed-unique 96-bit nonce for chunk `chunk_index` under `base_nonce`.
pub fn chunk_nonce(base_nonce: &[u8; 12], chunk_index: u64) -> [u8; 12] {
    let mut out = *base_nonce;
    let idx_bytes = chunk_index.to_le_bytes();
    for i in 0..8 {
        out[4 + i] ^= idx_bytes[i];
    }
    out
}

/// Derives a distinct domain-separated 96-bit nonce specifically for the encrypted footer index.
pub fn index_nonce(base_nonce: &[u8; 12]) -> [u8; 12] {
    let mut out = *base_nonce;
    out[0] ^= 0xFF;
    out[1] ^= 0xA5;
    out
}

pub fn encrypt_aead(
    key_bytes: &[u8; 32],
    nonce_bytes: &[u8; 12],
    aad: &[u8],
    plaintext: &[u8],
) -> CoreResult<Vec<u8>> {
    let key_copy = Zeroizing::new(*key_bytes);
    let key = Key::<Aes256Gcm>::from(*key_copy);
    let cipher = Aes256Gcm::new(&key);
    let nonce = Nonce::from(*nonce_bytes);
    cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| CoreError::Crypto("AES-256-GCM encryption failed".to_string()))
}

pub fn decrypt_aead(
    key_bytes: &[u8; 32],
    nonce_bytes: &[u8; 12],
    aad: &[u8],
    ciphertext: &[u8],
) -> CoreResult<Vec<u8>> {
    let key_copy = Zeroizing::new(*key_bytes);
    let key = Key::<Aes256Gcm>::from(*key_copy);
    let cipher = Aes256Gcm::new(&key);
    let nonce = Nonce::from(*nonce_bytes);
    cipher
        .decrypt(
            &nonce,
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| CoreError::WrongPassword)
}

/// Decrypts an authenticated vault data chunk after the footer key has already been verified.
/// Failure here indicates ciphertext tampering or disk corruption rather than a wrong password.
pub fn decrypt_aead_chunk(
    key_bytes: &[u8; 32],
    nonce_bytes: &[u8; 12],
    aad: &[u8],
    ciphertext: &[u8],
) -> CoreResult<Vec<u8>> {
    let key_copy = Zeroizing::new(*key_bytes);
    let key = Key::<Aes256Gcm>::from(*key_copy);
    let cipher = Aes256Gcm::new(&key);
    let nonce = Nonce::from(*nonce_bytes);
    cipher
        .decrypt(
            &nonce,
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| {
            CoreError::CorruptedArchive(
                "AEAD authentication tag verification failed on vault data chunk".to_string(),
            )
        })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasswordStrength {
    /// 0 (very weak) .. 4 (excellent)
    pub score: u8,
    pub entropy_bits: f32,
    pub label: String,
}

/// Fast entropy-based password strength estimator for the UI Compress / Vault dialog.
pub fn evaluate_password_strength(password: &str) -> PasswordStrength {
    if password.is_empty() {
        return PasswordStrength {
            score: 0,
            entropy_bits: 0.0,
            label: "empty".to_string(),
        };
    }

    let has_lower = password.chars().any(|c| c.is_ascii_lowercase());
    let has_upper = password.chars().any(|c| c.is_ascii_uppercase());
    let has_digit = password.chars().any(|c| c.is_ascii_digit());
    let has_symbol = password
        .chars()
        .any(|c| c.is_ascii_punctuation() || c == ' ');
    let has_unicode = !password.is_ascii();

    let mut pool = 0u32;
    if has_lower {
        pool += 26;
    }
    if has_upper {
        pool += 26;
    }
    if has_digit {
        pool += 10;
    }
    if has_symbol {
        pool += 33;
    }
    if has_unicode {
        pool += 100;
    }
    let pool = pool.max(10) as f32;

    let unique_chars = {
        let mut s: Vec<char> = password.chars().collect();
        s.sort_unstable();
        s.dedup();
        s.len()
    };
    let len = password.chars().count() as f32;
    let diversity_factor = (unique_chars as f32 / len.max(1.0)).clamp(0.4, 1.0);
    let entropy_bits = len * pool.log2() * diversity_factor;

    let (score, label) = if entropy_bits < 30.0 {
        (0, "veryWeak")
    } else if entropy_bits < 48.0 {
        (1, "weak")
    } else if entropy_bits < 68.0 {
        (2, "fair")
    } else if entropy_bits < 90.0 {
        (3, "strong")
    } else {
        (4, "excellent")
    };

    PasswordStrength {
        score,
        entropy_bits,
        label: label.to_string(),
    }
}
