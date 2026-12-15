use crate::crypto::{
    Argon2ParamsConfig, VaultKeys, chunk_nonce, decrypt_aead, derive_vault_keys, encrypt_aead,
    fill_random, hash_keyfile, index_nonce,
};
use crate::error::{CoreError, CoreResult};
use crate::format::zip_fmt::emit_progress;
use crate::format::{ArchiveDriver, ArchiveFormat, RawEntry, collect_input_files};
use crate::progress::{
    CancelToken, CompressOptions, CompressReport, ExtractOptions, ExtractReport, ProgressSink,
    VerifyReport,
};
use crate::security::{
    ZipBombGuard, is_os_junk_entry, plan_smart_extract, resolve_overwrite_path, safe_join,
    to_windows_long_path,
};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, UNIX_EPOCH};

pub const MPK_MAGIC: &[u8; 4] = b"MPK1";
pub const MPK_TRAILER_MAGIC: &[u8; 8] = b"MPK1END\0";
pub const MPK_HEADER_LEN: usize = 64;
pub const MPK_TRAILER_LEN: usize = 20;
pub const MPK_VERSION: u16 = 1;
pub const MPK_FLAG_ZSTD: u16 = 0x0001;
pub const MPK_FLAG_KEYFILE: u16 = 0x0002;
pub const MPK_CHUNK_SIZE: usize = 1024 * 1024; // 1 MiB per authenticated chunk

#[derive(Debug, Clone)]
pub struct MpkHeader {
    pub raw_bytes: [u8; MPK_HEADER_LEN],
    pub version: u16,
    pub flags: u16,
    pub argon2: Argon2ParamsConfig,
    pub salt: [u8; 32],
    pub base_nonce: [u8; 12],
}

impl MpkHeader {
    fn encode(flags: u16, argon2: Argon2ParamsConfig, salt: [u8; 32], base_nonce: [u8; 12]) -> Self {
        let mut raw = [0u8; MPK_HEADER_LEN];
        raw[0..4].copy_from_slice(MPK_MAGIC);
        raw[4..6].copy_from_slice(&MPK_VERSION.to_le_bytes());
        raw[6..8].copy_from_slice(&flags.to_le_bytes());
        raw[8..12].copy_from_slice(&argon2.m_cost_kib.to_le_bytes());
        raw[12..16].copy_from_slice(&argon2.t_cost.to_le_bytes());
        raw[16..20].copy_from_slice(&argon2.p_cost.to_le_bytes());
        raw[20..52].copy_from_slice(&salt);
        raw[52..64].copy_from_slice(&base_nonce);
        Self {
            raw_bytes: raw,
            version: MPK_VERSION,
            flags,
            argon2,
            salt,
            base_nonce,
        }
    }

    fn decode(raw: [u8; MPK_HEADER_LEN]) -> CoreResult<Self> {
        if &raw[0..4] != MPK_MAGIC {
            return Err(CoreError::CorruptedArchive("Invalid MPK1 magic header".to_string()));
        }
        let version = u16::from_le_bytes([raw[4], raw[5]]);
        if version != MPK_VERSION {
            return Err(CoreError::UnsupportedFormat(format!(
                "Unsupported MinPack Vault version {version}"
            )));
        }
        let flags = u16::from_le_bytes([raw[6], raw[7]]);
        let m_cost_kib = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]);
        let t_cost = u32::from_le_bytes([raw[12], raw[13], raw[14], raw[15]]);
        let p_cost = u32::from_le_bytes([raw[16], raw[17], raw[18], raw[19]]);
        let mut salt = [0u8; 32];
        salt.copy_from_slice(&raw[20..52]);
        let mut base_nonce = [0u8; 12];
        base_nonce.copy_from_slice(&raw[52..64]);

        Ok(Self {
            raw_bytes: raw,
            version,
            flags,
            argon2: Argon2ParamsConfig {
                m_cost_kib,
                t_cost,
                p_cost,
            },
            salt,
            base_nonce,
        })
    }

    pub fn is_zstd(&self) -> bool {
        (self.flags & MPK_FLAG_ZSTD) != 0
    }

    pub fn requires_keyfile(&self) -> bool {
        (self.flags & MPK_FLAG_KEYFILE) != 0
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MpkChunkRef {
    chunk_id: u64,
    offset: u64,
    cipher_len: u32,
    plain_len: u32,
    is_final: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MpkFileEntry {
    path: String,
    is_dir: bool,
    size: u64,
    compressed_size: u64,
    modified_ts: Option<i64>,
    blake3_hex: Option<String>,
    chunks: Vec<MpkChunkRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MpkIndex {
    entries: Vec<MpkFileEntry>,
}

pub struct MpkDriver {
    path: PathBuf,
    archive_size: u64,
    header: MpkHeader,
    index: MpkIndex,
    entries: Vec<RawEntry>,
    /// Derived keys kept in `ZeroizeOnDrop` memory for this open tab session!
    keys: VaultKeys,
}

impl MpkDriver {
    pub fn open(
        path: &Path,
        password: Option<&[u8]>,
        keyfile_path: Option<&Path>,
    ) -> CoreResult<Self> {
        let long_path = to_windows_long_path(path);
        let mut file = File::open(&long_path)?;
        let archive_size = file.metadata()?.len();
        if archive_size < (MPK_HEADER_LEN + MPK_TRAILER_LEN) as u64 {
            return Err(CoreError::CorruptedArchive(
                "Truncated MinPack Vault file".to_string(),
            ));
        }

        let mut hdr_buf = [0u8; MPK_HEADER_LEN];
        file.read_exact(&mut hdr_buf)?;
        let header = MpkHeader::decode(hdr_buf)?;

        let pw = match password {
            Some(p) if !p.is_empty() => p,
            _ => {
                return Err(CoreError::PasswordRequired {
                    headers_encrypted: true,
                });
            }
        };

        let kf_hash = match keyfile_path {
            Some(p) => Some(hash_keyfile(p)?),
            None => {
                if header.requires_keyfile() {
                    return Err(CoreError::WrongPassword);
                }
                None
            }
        };

        let keys = derive_vault_keys(pw, kf_hash.as_deref(), &header.salt, header.argon2)?;

        // Read 20-byte trailer
        file.seek(SeekFrom::End(-(MPK_TRAILER_LEN as i64)))?;
        let mut trailer = [0u8; MPK_TRAILER_LEN];
        file.read_exact(&mut trailer)?;
        if &trailer[12..20] != MPK_TRAILER_MAGIC {
            return Err(CoreError::CorruptedArchive(
                "Invalid MPK1 trailer signature".to_string(),
            ));
        }

        let footer_offset = u64::from_le_bytes(trailer[0..8].try_into().unwrap());
        let footer_len = u32::from_le_bytes(trailer[8..12].try_into().unwrap()) as usize;

        if footer_offset < MPK_HEADER_LEN as u64
            || footer_offset + footer_len as u64 > archive_size - MPK_TRAILER_LEN as u64
            || footer_len > 128 * 1024 * 1024
        {
            return Err(CoreError::CorruptedArchive(
                "Corrupted MPK1 footer bounds".to_string(),
            ));
        }

        file.seek(SeekFrom::Start(footer_offset))?;
        let mut footer_cipher = vec![0u8; footer_len];
        file.read_exact(&mut footer_cipher)?;

        let footer_aad = make_index_aad(&header.raw_bytes);
        let idx_nonce = index_nonce(&header.base_nonce);
        let footer_compressed = decrypt_aead(&keys.index_key, &idx_nonce, &footer_aad, &footer_cipher)?;

        let footer_json = zstd::stream::decode_all(&footer_compressed[..])
            .map_err(|e| CoreError::CorruptedArchive(format!("Index zstd decode error: {e}")))?;
        let index: MpkIndex = serde_json::from_slice(&footer_json)
            .map_err(|e| CoreError::CorruptedArchive(format!("Index JSON parse error: {e}")))?;

        let method_str = if header.is_zstd() {
            "Zstd + AES-256-GCM"
        } else {
            "Stored + AES-256-GCM"
        };

        let entries: Vec<RawEntry> = index
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| RawEntry {
                id: i as u32,
                raw_path_bytes: e.path.as_bytes().to_vec(),
                is_utf8_flagged: true,
                is_dir: e.is_dir,
                is_symlink: false,
                uncompressed_size: e.size,
                compressed_size: e.compressed_size,
                modified_ts: e.modified_ts,
                crc32: None,
                encrypted: true,
                compression_method: method_str.to_string(),
            })
            .collect();

        Ok(Self {
            path: path.to_path_buf(),
            archive_size,
            header,
            index,
            entries,
            keys,
        })
    }

    /// Reads and decrypts a single authenticated chunk directly from the archive file.
    fn decrypt_chunk(&self, file: &mut File, cref: &MpkChunkRef) -> CoreResult<Vec<u8>> {
        file.seek(SeekFrom::Start(cref.offset))?;
        let mut cipher = vec![0u8; cref.cipher_len as usize];
        file.read_exact(&mut cipher)?;

        let nonce = chunk_nonce(&self.header.base_nonce, cref.chunk_id);
        let aad = make_chunk_aad(&self.header.raw_bytes, cref.chunk_id, cref.is_final);
        let plain_or_zstd = decrypt_aead(&self.keys.data_key, &nonce, &aad, &cipher)?;

        if self.header.is_zstd() {
            let decoded = zstd::stream::decode_all(&plain_or_zstd[..])
                .map_err(|e| CoreError::CorruptedArchive(format!("Zstd chunk error: {e}")))?;
            Ok(decoded)
        } else {
            Ok(plain_or_zstd)
        }
    }
}

impl ArchiveDriver for MpkDriver {
    fn format(&self) -> ArchiveFormat {
        ArchiveFormat::MpkVault
    }

    fn archive_path(&self) -> &Path {
        &self.path
    }

    fn entries(&self) -> &[RawEntry] {
        &self.entries
    }

    fn encryption_summary(&self) -> Option<String> {
        let mib = self.header.argon2.m_cost_kib / 1024;
        let kf = if self.header.requires_keyfile() {
            " + Keyfile"
        } else {
            ""
        };
        Some(format!(
            "AES-256-GCM + Argon2id ({mib} MiB, t={}, p={}){kf}",
            self.header.argon2.t_cost, self.header.argon2.p_cost
        ))
    }

    fn read_entry_bytes(
        &self,
        entry_id: u32,
        _password: Option<&[u8]>,
        max_bytes: usize,
    ) -> CoreResult<Vec<u8>> {
        let entry = self
            .index
            .entries
            .get(entry_id as usize)
            .ok_or(CoreError::EntryNotFound(entry_id))?;
        if entry.size > max_bytes as u64 {
            return Err(CoreError::PreviewTooLarge {
                size: entry.size,
                limit: max_bytes,
            });
        }

        // O(1) Random-Access: decrypt ONLY this file's authenticated chunks!
        let mut file = File::open(to_windows_long_path(&self.path))?;
        let mut out = Vec::with_capacity((entry.size as usize).min(max_bytes));
        let mut hasher = blake3::Hasher::new();

        for cref in &entry.chunks {
            let chunk_bytes = self.decrypt_chunk(&mut file, cref)?;
            if out.len() + chunk_bytes.len() > max_bytes {
                return Err(CoreError::PreviewTooLarge {
                    size: entry.size,
                    limit: max_bytes,
                });
            }
            hasher.update(&chunk_bytes);
            out.extend_from_slice(&chunk_bytes);
        }

        if let Some(ref expected_hex) = entry.blake3_hex {
            if hasher.finalize().to_hex().as_str() != expected_hex.as_str() {
                return Err(CoreError::CorruptedArchive(format!(
                    "BLAKE3 integrity mismatch for {}",
                    entry.path
                )));
            }
        }
        Ok(out)
    }

    fn extract_entries(
        &self,
        entry_ids: &[u32],
        decoded_paths: &[String],
        dest_dir: &Path,
        opts: &ExtractOptions,
        task_id: &str,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> CoreResult<ExtractReport> {
        let started = Instant::now();
        let selected_paths: Vec<String> = entry_ids
            .iter()
            .filter_map(|&id| decoded_paths.get(id as usize).cloned())
            .collect();
        let plan = plan_smart_extract(
            dest_dir,
            &self.path,
            &selected_paths,
            opts.mode,
            opts.strip_os_junk,
        );
        fs::create_dir_all(to_windows_long_path(&plan.effective_dest))?;

        let mut dirs_created = 0u64;
        let mut file_jobs = Vec::new();
        let mut bytes_total = 0u64;

        for &eid in entry_ids {
            let Some(entry) = self.index.entries.get(eid as usize) else {
                continue;
            };
            let Some(dec_path) = decoded_paths.get(eid as usize) else {
                continue;
            };
            if opts.strip_os_junk && is_os_junk_entry(dec_path) {
                continue;
            }
            if entry.is_dir {
                let target = safe_join(&plan.effective_dest, dec_path)?;
                fs::create_dir_all(&target)?;
                dirs_created += 1;
            } else {
                let target = safe_join(&plan.effective_dest, dec_path)?;
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                bytes_total = bytes_total.saturating_add(entry.size);
                file_jobs.push((eid, dec_path.as_str()));
            }
        }

        let files_total = file_jobs.len() as u64;
        let files_done = AtomicU64::new(0);
        let bytes_done = AtomicU64::new(0);
        let skipped = AtomicU64::new(0);
        let bomb_guard = ZipBombGuard::new(self.archive_size, opts.allow_high_ratio);

        let threads = opts.threads.clamp(1, 32);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .map_err(|e| CoreError::Other(e.to_string()))?;

        let long_path = to_windows_long_path(&self.path);
        let effective_dest = plan.effective_dest.clone();
        let overwrite = opts.overwrite;

        // Multi-core AES-256-GCM + Zstd parallel file extraction!
        pool.install(|| -> CoreResult<()> {
            file_jobs.par_iter().try_for_each_init(
                || File::open(&long_path),
                |file_res, &(eid, dec_path)| -> CoreResult<()> {
                    if cancel.is_cancelled() {
                        return Err(CoreError::Cancelled);
                    }
                    let src_file = match file_res {
                        Ok(f) => f,
                        Err(e) => return Err(CoreError::Other(e.to_string())),
                    };
                    let entry = &self.index.entries[eid as usize];
                    let target = safe_join(&effective_dest, dec_path)?;
                    let Some(final_path) = resolve_overwrite_path(&target, overwrite)? else {
                        skipped.fetch_add(1, Ordering::Relaxed);
                        files_done.fetch_add(1, Ordering::Relaxed);
                        return Ok(());
                    };

                    let mut out = BufWriter::with_capacity(256 * 1024, File::create(&final_path)?);
                    let mut hasher = blake3::Hasher::new();

                    for cref in &entry.chunks {
                        if cancel.is_cancelled() {
                            drop(out);
                            let _ = fs::remove_file(&final_path);
                            return Err(CoreError::Cancelled);
                        }
                        let plain = self.decrypt_chunk(src_file, cref)?;
                        bomb_guard.record(plain.len() as u64)?;
                        hasher.update(&plain);
                        out.write_all(&plain)?;
                        bytes_done.fetch_add(plain.len() as u64, Ordering::Relaxed);
                    }
                    out.flush()?;

                    if let Some(ref expected_hex) = entry.blake3_hex {
                        if hasher.finalize().to_hex().as_str() != expected_hex.as_str() {
                            let _ = fs::remove_file(&final_path);
                            return Err(CoreError::CorruptedArchive(format!(
                                "BLAKE3 mismatch for {dec_path}"
                            )));
                        }
                    }

                    let df = files_done.fetch_add(1, Ordering::Relaxed) + 1;
                    emit_progress(
                        progress,
                        task_id,
                        "extracting",
                        dec_path,
                        df,
                        files_total,
                        bytes_done.load(Ordering::Relaxed),
                        bytes_total,
                        started,
                    );
                    Ok(())
                },
            )
        })?;

        let final_skipped = skipped.load(Ordering::Relaxed);
        Ok(ExtractReport {
            output_dir: plan.effective_dest.to_string_lossy().into_owned(),
            files_extracted: files_done.load(Ordering::Relaxed).saturating_sub(final_skipped),
            dirs_created,
            bytes_written: bytes_done.load(Ordering::Relaxed),
            skipped_files: final_skipped,
            elapsed_ms: started.elapsed().as_millis() as u64,
            smart_folder_created: plan.created_subfolder,
        })
    }

    fn verify_integrity(
        &self,
        _password: Option<&[u8]>,
        task_id: &str,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> CoreResult<VerifyReport> {
        let started = Instant::now();
        let file_entries: Vec<(usize, &MpkFileEntry)> = self
            .index
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.is_dir)
            .collect();
        let files_total = file_entries.len() as u64;
        let bytes_total: u64 = file_entries.iter().map(|(_, e)| e.size).sum();

        let files_done = AtomicU64::new(0);
        let bytes_done = AtomicU64::new(0);
        let failures = parking_lot::Mutex::new(Vec::new());
        let long_path = to_windows_long_path(&self.path);

        file_entries.par_iter().try_for_each_init(
            || File::open(&long_path),
            |file_res, &(_, entry)| -> CoreResult<()> {
                if cancel.is_cancelled() {
                    return Err(CoreError::Cancelled);
                }
                let src_file = match file_res {
                    Ok(f) => f,
                    Err(e) => return Err(CoreError::Other(e.to_string())),
                };
                let mut hasher = blake3::Hasher::new();
                let mut ok = true;
                for cref in &entry.chunks {
                    match self.decrypt_chunk(src_file, cref) {
                        Ok(plain) => {
                            hasher.update(&plain);
                            bytes_done.fetch_add(plain.len() as u64, Ordering::Relaxed);
                        }
                        Err(e) => {
                            failures.lock().push(format!(
                                "{} (chunk {}): authentication failed ({e})",
                                entry.path, cref.chunk_id
                            ));
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    if let Some(ref expected) = entry.blake3_hex {
                        if hasher.finalize().to_hex().as_str() != expected.as_str() {
                            failures
                                .lock()
                                .push(format!("{}: BLAKE3 digest mismatch", entry.path));
                        }
                    }
                }
                let df = files_done.fetch_add(1, Ordering::Relaxed) + 1;
                emit_progress(
                    progress,
                    task_id,
                    "verifying",
                    &entry.path,
                    df,
                    files_total,
                    bytes_done.load(Ordering::Relaxed),
                    bytes_total,
                    started,
                );
                Ok(())
            },
        )?;

        let fails = failures.into_inner();
        Ok(VerifyReport {
            ok: fails.is_empty(),
            files_checked: files_done.load(Ordering::Relaxed),
            bytes_checked: bytes_done.load(Ordering::Relaxed),
            failures: fails,
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    }
}

/// Creates a MinPack Vault (`.mpk`) archive using Argon2id KDF + HKDF-SHA256 +
/// parallel multi-core Zstd & 1 MiB chunked AES-256-GCM AEAD + fully encrypted metadata footer.
pub fn create_mpk_vault(
    inputs: &[PathBuf],
    output_path: &Path,
    opts: &CompressOptions,
    task_id: &str,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> CoreResult<CompressReport> {
    let started = Instant::now();

    let pw = opts
        .password
        .as_ref()
        .filter(|p| !p.is_empty())
        .ok_or(CoreError::PasswordRequired {
            headers_encrypted: true,
        })?;

    let items = collect_input_files(inputs, opts.skip_os_junk)?;
    let files_total = items.iter().filter(|i| !i.is_dir).count() as u64;
    let input_bytes: u64 = items.iter().map(|i| i.size).sum();

    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(to_windows_long_path(parent))?;
        }
    }

    let (m_cost_kib, t_cost, p_cost) = opts.argon2_preset.params();
    let argon2_cfg = Argon2ParamsConfig {
        m_cost_kib,
        t_cost,
        p_cost,
    };

    let mut salt = [0u8; 32];
    let mut base_nonce = [0u8; 12];
    fill_random(&mut salt);
    fill_random(&mut base_nonce);

    let kf_hash = match &opts.keyfile_path {
        Some(p) => Some(hash_keyfile(p)?),
        None => None,
    };

    let mut flags = MPK_FLAG_ZSTD;
    if kf_hash.is_some() {
        flags |= MPK_FLAG_KEYFILE;
    }

    let header = MpkHeader::encode(flags, argon2_cfg, salt, base_nonce);
    let keys = derive_vault_keys(pw.as_bytes(), kf_hash.as_deref(), &salt, argon2_cfg)?;

    let mut out = BufWriter::with_capacity(512 * 1024, File::create(to_windows_long_path(output_path))?);
    out.write_all(&header.raw_bytes)?;
    let mut current_offset = MPK_HEADER_LEN as u64;
    let mut next_chunk_id = 0u64;

    let zstd_level = match opts.level.clamp(1, 9) {
        1 => 1,
        2 => 2,
        3 => 3,
        4 => 5,
        5 => 7,
        6 => 10,
        7 => 13,
        8 => 16,
        _ => 19,
    };

    let threads = opts.threads.clamp(1, 32);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .map_err(|e| CoreError::Other(e.to_string()))?;

    let mut index_entries: Vec<MpkFileEntry> = Vec::with_capacity(items.len());
    let mut files_done = 0u64;
    let mut bytes_done = 0u64;

    for item in &items {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        let modified_ts = fs::metadata(to_windows_long_path(&item.disk_path))
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64);

        if item.is_dir {
            index_entries.push(MpkFileEntry {
                path: item.archive_rel_path.trim_end_matches('/').to_string(),
                is_dir: true,
                size: 0,
                compressed_size: 0,
                modified_ts,
                blake3_hex: None,
                chunks: Vec::new(),
            });
            continue;
        }

        let mut src = File::open(to_windows_long_path(&item.disk_path))?;
        let mut file_hasher = blake3::Hasher::new();
        let mut file_chunks_meta: Vec<MpkChunkRef> = Vec::new();
        let mut file_compressed_total = 0u64;
        let batch_cap = (threads * 2).max(4);

        // Read bounded batches of 1 MiB plaintext chunks, compress + encrypt in parallel via Rayon!
        let mut eof = false;
        while !eof {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let mut raw_batch: Vec<(u64, Vec<u8>, bool)> = Vec::with_capacity(batch_cap);
            for _ in 0..batch_cap {
                let mut buf = vec![0u8; MPK_CHUNK_SIZE];
                let mut filled = 0;
                while filled < MPK_CHUNK_SIZE {
                    let n = src.read(&mut buf[filled..])?;
                    if n == 0 {
                        eof = true;
                        break;
                    }
                    filled += n;
                }
                buf.truncate(filled);
                if filled == 0 && (!raw_batch.is_empty() || !file_chunks_meta.is_empty()) {
                    break;
                }
                file_hasher.update(&buf);
                let cid = next_chunk_id;
                next_chunk_id += 1;
                raw_batch.push((cid, buf, eof));
                if eof {
                    break;
                }
            }

            if raw_batch.is_empty() {
                break;
            }

            let encrypted_batch: CoreResult<Vec<(u64, u32, bool, Vec<u8>)>> = pool.install(|| {
                raw_batch
                    .into_par_iter()
                    .map(|(cid, plain, is_final)| {
                        let plain_len = plain.len() as u32;
                        let payload = zstd::stream::encode_all(&plain[..], zstd_level)?;
                        let nonce = chunk_nonce(&header.base_nonce, cid);
                        let aad = make_chunk_aad(&header.raw_bytes, cid, is_final);
                        let cipher = encrypt_aead(&keys.data_key, &nonce, &aad, &payload)?;
                        Ok((cid, plain_len, is_final, cipher))
                    })
                    .collect()
            });

            for (cid, plain_len, is_final, cipher) in encrypted_batch? {
                let clen = cipher.len() as u32;
                out.write_all(&cipher)?;
                file_chunks_meta.push(MpkChunkRef {
                    chunk_id: cid,
                    offset: current_offset,
                    cipher_len: clen,
                    plain_len,
                    is_final,
                });
                current_offset += clen as u64;
                file_compressed_total += clen as u64;
                bytes_done += plain_len as u64;
            }
        }

        index_entries.push(MpkFileEntry {
            path: item.archive_rel_path.clone(),
            is_dir: false,
            size: item.size,
            compressed_size: file_compressed_total,
            modified_ts,
            blake3_hex: Some(file_hasher.finalize().to_hex().to_string()),
            chunks: file_chunks_meta,
        });

        files_done += 1;
        emit_progress(
            progress,
            task_id,
            "encrypting",
            &item.archive_rel_path,
            files_done,
            files_total,
            bytes_done,
            input_bytes,
            started,
        );
    }

    // Serialize, Zstd-compress, and AES-256-GCM encrypt the Central Index (Footer)
    let index = MpkIndex {
        entries: index_entries,
    };
    let index_json = serde_json::to_vec(&index).map_err(|e| CoreError::Other(e.to_string()))?;
    let index_zstd = zstd::stream::encode_all(&index_json[..], 6)?;
    let footer_aad = make_index_aad(&header.raw_bytes);
    let footer_nonce = index_nonce(&header.base_nonce);
    let footer_cipher = encrypt_aead(&keys.index_key, &footer_nonce, &footer_aad, &index_zstd)?;

    let footer_offset = current_offset;
    let footer_len = footer_cipher.len() as u32;
    out.write_all(&footer_cipher)?;

    // Write 20-byte trailer
    let mut trailer = [0u8; MPK_TRAILER_LEN];
    trailer[0..8].copy_from_slice(&footer_offset.to_le_bytes());
    trailer[8..12].copy_from_slice(&footer_len.to_le_bytes());
    trailer[12..20].copy_from_slice(MPK_TRAILER_MAGIC);
    out.write_all(&trailer)?;
    out.flush()?;

    let output_bytes = fs::metadata(to_windows_long_path(output_path))
        .map(|m| m.len())
        .unwrap_or(0);
    let ratio_percent = if input_bytes > 0 {
        (1.0 - (output_bytes as f64 / input_bytes as f64)) as f32 * 100.0
    } else {
        0.0
    };

    Ok(CompressReport {
        output_path: output_path.to_string_lossy().into_owned(),
        files_archived: files_done,
        input_bytes,
        output_bytes,
        ratio_percent,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

fn make_chunk_aad(header_raw: &[u8; MPK_HEADER_LEN], chunk_id: u64, is_final: bool) -> [u8; 73] {
    let mut aad = [0u8; 73];
    aad[0..64].copy_from_slice(header_raw);
    aad[64..72].copy_from_slice(&chunk_id.to_le_bytes());
    aad[72] = u8::from(is_final);
    aad
}

fn make_index_aad(header_raw: &[u8; MPK_HEADER_LEN]) -> [u8; 69] {
    let mut aad = [0u8; 69];
    aad[0..64].copy_from_slice(header_raw);
    aad[64..69].copy_from_slice(b"INDEX");
    aad
}
