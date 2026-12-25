use crate::crypto::{
    Argon2ParamsConfig, MAX_ARGON2_MEM_KIB, MAX_ARGON2_P_COST, MAX_ARGON2_T_COST, VaultKeys,
    chunk_nonce, decrypt_aead, decrypt_aead_chunk, derive_vault_keys, encrypt_aead, fill_random,
    hash_keyfile, index_nonce,
};
use crate::error::{CoreError, CoreResult};
use crate::format::split::{BackingSource, SourceStream};
use crate::format::zip_fmt::emit_progress;
use crate::format::{
    ArchiveDriver, ArchiveFormat, PartialFileGuard, RawEntry, SourceFileItem, map_level_to_zstd,
    ratio_percent, system_time_to_unix_i64,
};
use crate::progress::{
    CancelToken, CompressOptions, CompressReport, ExtractOptions, ExtractReport, ProgressSink,
    VerifyReport, num_threads_default,
};
use crate::security::{
    ZipBombGuard, apply_mtime, is_os_junk_entry, open_output_file_atomic, plan_smart_extract,
    safe_join, safe_join_file, to_windows_long_path,
};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use zeroize::Zeroizing;

pub const MPK_MAGIC: &[u8; 4] = b"MPK2";
pub const MPK_LEGACY_MAGIC: &[u8; 4] = b"MPK1";
pub const MPK_TRAILER_MAGIC: &[u8; 8] = b"MPK2END\0";
pub const MPK_HEADER_LEN: usize = 64;
pub const MPK_TRAILER_LEN: usize = 20;
pub const MPK_VERSION: u16 = 2;
pub const MPK_FLAG_ZSTD: u16 = 0x0001;
pub const MPK_FLAG_KEYFILE: u16 = 0x0002;
pub const MPK_CHUNK_SIZE: usize = 1024 * 1024; // 1 MiB per authenticated chunk
/// Maximum total uncompressed size allowed for zero-disk in-RAM `.mpk` v2 modification (256 MiB).
pub const MAX_MPK_IN_RAM_MODIFY_BYTES: u64 = 256 * 1024 * 1024;
const MAX_MPK_FOOTER_CIPHER: usize = 64 * 1024 * 1024;
const MAX_MPK_FOOTER_PLAIN: usize = 64 * 1024 * 1024;
const MAX_MPK_CHUNK_CIPHER: usize = MPK_CHUNK_SIZE + 128 * 1024;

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
    pub(crate) fn encode(
        flags: u16,
        argon2: Argon2ParamsConfig,
        salt: [u8; 32],
        base_nonce: [u8; 12],
    ) -> Self {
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

    pub(crate) fn decode(raw: [u8; MPK_HEADER_LEN]) -> CoreResult<Self> {
        if &raw[0..4] == MPK_LEGACY_MAGIC {
            return Err(CoreError::UnsupportedVaultVersion(1));
        }
        if &raw[0..4] != MPK_MAGIC {
            return Err(CoreError::CorruptedArchive(
                "Invalid MPK2 magic header".to_string(),
            ));
        }
        let version = u16::from_le_bytes([raw[4], raw[5]]);
        if version != MPK_VERSION {
            return Err(CoreError::UnsupportedVaultVersion(version));
        }
        let flags = u16::from_le_bytes([raw[6], raw[7]]);
        let m_cost_kib = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]);
        let t_cost = u32::from_le_bytes([raw[12], raw[13], raw[14], raw[15]]);
        let p_cost = u32::from_le_bytes([raw[16], raw[17], raw[18], raw[19]]);
        if !(1024..=MAX_ARGON2_MEM_KIB).contains(&m_cost_kib)
            || t_cost == 0
            || t_cost > MAX_ARGON2_T_COST
            || p_cost == 0
            || p_cost > MAX_ARGON2_P_COST
        {
            return Err(CoreError::Crypto(
                "Invalid or excessive Argon2id parameters in MPK2 header".to_string(),
            ));
        }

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
pub(crate) struct MpkChunkRef {
    pub chunk_id: u64,
    pub offset: u64,
    pub cipher_len: u32,
    pub plain_len: u32,
    pub is_final: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct MpkFileEntry {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub compressed_size: u64,
    pub modified_ts: Option<i64>,
    pub blake3_hex: Option<String>,
    pub chunks: Vec<MpkChunkRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct MpkIndex {
    pub entries: Vec<MpkFileEntry>,
}

pub struct MpkDriver {
    source: BackingSource,
    archive_size: u64,
    footer_offset: u64,
    pub(crate) header: MpkHeader,
    pub(crate) index: MpkIndex,
    entries: Vec<RawEntry>,
    total_chunks: u64,
    /// Derived keys kept in `ZeroizeOnDrop` memory for this open tab session!
    pub(crate) keys: VaultKeys,
}

impl MpkDriver {
    pub fn open(
        path: &Path,
        password: Option<&[u8]>,
        keyfile_path: Option<&Path>,
    ) -> CoreResult<Self> {
        Self::open_source(BackingSource::from_path(path)?, password, keyfile_path)
    }

    pub fn open_source(
        source: BackingSource,
        password: Option<&[u8]>,
        keyfile_path: Option<&Path>,
    ) -> CoreResult<Self> {
        let mut file = source.open_stream()?;
        let archive_size = source.total_len();
        if archive_size >= 4 {
            let mut magic_probe = [0u8; 4];
            file.read_exact(&mut magic_probe)?;
            if &magic_probe == MPK_LEGACY_MAGIC {
                return Err(CoreError::UnsupportedVaultVersion(1));
            }
            file.seek(SeekFrom::Start(0))?;
        }
        if archive_size < (MPK_HEADER_LEN + MPK_TRAILER_LEN) as u64 {
            return Err(CoreError::CorruptedArchive(
                "Truncated MinPack Vault file".to_string(),
            ));
        }

        // 1. Validate header magic, version, and Argon2id parameter bounds BEFORE KDF
        let mut hdr_buf = [0u8; MPK_HEADER_LEN];
        file.read_exact(&mut hdr_buf)?;
        let header = MpkHeader::decode(hdr_buf)?;

        // 2. Validate 20-byte trailer & footer bounds BEFORE running expensive Argon2id!
        file.seek(SeekFrom::End(-(MPK_TRAILER_LEN as i64)))?;
        let mut trailer = [0u8; MPK_TRAILER_LEN];
        file.read_exact(&mut trailer)?;
        if &trailer[12..20] != MPK_TRAILER_MAGIC {
            return Err(CoreError::CorruptedArchive(
                "Invalid MPK2 trailer signature".to_string(),
            ));
        }

        let footer_offset = u64::from_le_bytes(trailer[0..8].try_into().unwrap());
        let footer_len = u32::from_le_bytes(trailer[8..12].try_into().unwrap()) as usize;
        let max_footer_end = archive_size - MPK_TRAILER_LEN as u64;
        let footer_end = footer_offset
            .checked_add(footer_len as u64)
            .ok_or_else(|| {
                CoreError::CorruptedArchive("Integer overflow in MPK2 footer bounds".to_string())
            })?;

        if footer_offset < MPK_HEADER_LEN as u64
            || footer_end > max_footer_end
            || footer_len == 0
            || footer_len > MAX_MPK_FOOTER_CIPHER
        {
            return Err(CoreError::CorruptedArchive(
                "Corrupted MPK2 footer bounds".to_string(),
            ));
        }

        // 3. Verify credentials presence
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
                    return Err(CoreError::KeyfileRequired);
                }
                None
            }
        };

        // 4. Derive Argon2id + HKDF-SHA256 v2 keys and decrypt bounded footer
        let keys = derive_vault_keys(pw, kf_hash.as_deref(), &header.salt, header.argon2)?;

        file.seek(SeekFrom::Start(footer_offset))?;
        let mut footer_cipher = vec![0u8; footer_len];
        file.read_exact(&mut footer_cipher)?;

        let footer_aad = make_index_aad(&header.raw_bytes);
        let idx_nonce = index_nonce(&header.base_nonce);
        let footer_compressed =
            decrypt_aead(&keys.index_key, &idx_nonce, &footer_aad, &footer_cipher)?;

        let footer_json = decode_zstd_bounded(&footer_compressed, MAX_MPK_FOOTER_PLAIN)?;
        let index: MpkIndex = serde_json::from_slice(&footer_json)
            .map_err(|e| CoreError::CorruptedArchive(format!("Index JSON parse error: {e}")))?;

        let method_str = if header.is_zstd() {
            "Zstd + AES-256-GCM (v2)"
        } else {
            "Stored + AES-256-GCM (v2)"
        };

        let mut total_chunks = 0u64;
        let entries: Vec<RawEntry> = index
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| {
                total_chunks = total_chunks.saturating_add(e.chunks.len() as u64);
                RawEntry {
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
                }
            })
            .collect();

        Ok(Self {
            source,
            archive_size,
            footer_offset,
            header,
            index,
            entries,
            total_chunks,
            keys,
        })
    }

    /// Reads and decrypts a single authenticated chunk into a zeroized buffer with strict bounds.
    fn decrypt_chunk(
        &self,
        file: &mut SourceStream,
        cref: &MpkChunkRef,
    ) -> CoreResult<Zeroizing<Vec<u8>>> {
        let clen = cref.cipher_len as usize;
        if clen == 0 || clen > MAX_MPK_CHUNK_CIPHER {
            return Err(CoreError::CorruptedArchive(format!(
                "Chunk {} exceeds maximum ciphertext size ({clen} bytes)",
                cref.chunk_id
            )));
        }
        let end = cref.offset.checked_add(clen as u64).ok_or_else(|| {
            CoreError::CorruptedArchive("Chunk offset integer overflow".to_string())
        })?;
        if cref.offset < MPK_HEADER_LEN as u64 || end > self.footer_offset {
            return Err(CoreError::CorruptedArchive(format!(
                "Chunk {} out of data section bounds",
                cref.chunk_id
            )));
        }
        if cref.plain_len as usize > MPK_CHUNK_SIZE {
            return Err(CoreError::CorruptedArchive(format!(
                "Chunk {} declares invalid plaintext size {}",
                cref.chunk_id, cref.plain_len
            )));
        }

        file.seek(SeekFrom::Start(cref.offset))?;
        let mut cipher = vec![0u8; clen];
        file.read_exact(&mut cipher)?;

        let nonce = chunk_nonce(&self.header.base_nonce, cref.chunk_id);
        let aad = make_chunk_aad(&self.header.raw_bytes, cref.chunk_id, cref.is_final);
        let plain_or_zstd = decrypt_aead_chunk(&self.keys.data_key, &nonce, &aad, &cipher)?;

        let decoded = if self.header.is_zstd() {
            decode_zstd_bounded(&plain_or_zstd, MPK_CHUNK_SIZE)?
        } else {
            plain_or_zstd
        };

        if decoded.len() != cref.plain_len as usize {
            return Err(CoreError::CorruptedArchive(format!(
                "Chunk {} plaintext length mismatch (expected {}, got {})",
                cref.chunk_id,
                cref.plain_len,
                decoded.len()
            )));
        }
        Ok(decoded)
    }

    pub(crate) fn decrypt_entry_zeroized(
        &self,
        entry_idx: usize,
        cancel: &CancelToken,
    ) -> CoreResult<Zeroizing<Vec<u8>>> {
        let entry = self
            .index
            .entries
            .get(entry_idx)
            .ok_or(CoreError::EntryNotFound(entry_idx as u32))?;
        if entry.is_dir {
            return Ok(Zeroizing::new(Vec::new()));
        }
        Self::validate_entry_chunks(entry)?;

        let mut file = self.source.open_stream()?;
        let mut out = Zeroizing::new(Vec::with_capacity(entry.size as usize));
        let mut hasher = blake3::Hasher::new();

        for cref in &entry.chunks {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let chunk_bytes = self.decrypt_chunk(&mut file, cref)?;
            hasher.update(&chunk_bytes);
            out.extend_from_slice(&chunk_bytes);
        }

        if out.len() as u64 != entry.size {
            return Err(CoreError::CorruptedArchive(format!(
                "Truncated payload for {}",
                entry.path
            )));
        }
        if let Some(ref expected_hex) = entry.blake3_hex
            && hasher.finalize().to_hex().as_str() != expected_hex.as_str()
        {
            return Err(CoreError::CorruptedArchive(format!(
                "BLAKE3 integrity mismatch for {}",
                entry.path
            )));
        }
        Ok(out)
    }

    fn validate_entry_chunks(entry: &MpkFileEntry) -> CoreResult<()> {
        if entry.is_dir {
            return Ok(());
        }
        if entry.chunks.is_empty() {
            return Err(CoreError::CorruptedArchive(format!(
                "Vault entry {} has no authenticated chunks",
                entry.path
            )));
        }
        let last_idx = entry.chunks.len() - 1;
        let mut declared_total = 0u64;
        for (i, c) in entry.chunks.iter().enumerate() {
            let expected_final = i == last_idx;
            if c.is_final != expected_final {
                return Err(CoreError::CorruptedArchive(format!(
                    "Vault entry {} has invalid is_final flag on chunk {}",
                    entry.path, c.chunk_id
                )));
            }
            declared_total = declared_total.saturating_add(c.plain_len as u64);
        }
        if declared_total != entry.size {
            return Err(CoreError::CorruptedArchive(format!(
                "Vault entry {} size mismatch (declared {}, chunks sum {})",
                entry.path, entry.size, declared_total
            )));
        }
        Ok(())
    }
}

impl ArchiveDriver for MpkDriver {
    fn format(&self) -> ArchiveFormat {
        ArchiveFormat::MpkVault
    }

    fn archive_path(&self) -> &Path {
        self.source.display_path()
    }

    fn entries(&self) -> &[RawEntry] {
        &self.entries
    }

    fn total_aead_chunks(&self) -> u64 {
        self.total_chunks
    }

    fn encryption_summary(&self) -> Option<String> {
        let mib = self.header.argon2.m_cost_kib / 1024;
        let kf = if self.header.requires_keyfile() {
            " + Keyfile"
        } else {
            ""
        };
        Some(format!(
            "MPK v2 • AES-256-GCM + Argon2id ({mib} MiB, t={}, p={}){kf}",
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
        Self::validate_entry_chunks(entry)?;

        if entry.size > max_bytes as u64 {
            return Err(CoreError::PreviewTooLarge {
                size: entry.size,
                limit: max_bytes,
            });
        }

        let mut file = self.source.open_stream()?;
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

        if out.len() as u64 != entry.size {
            return Err(CoreError::CorruptedArchive(format!(
                "Truncated payload for {}",
                entry.path
            )));
        }

        if let Some(ref expected_hex) = entry.blake3_hex
            && hasher.finalize().to_hex().as_str() != expected_hex.as_str()
        {
            return Err(CoreError::CorruptedArchive(format!(
                "BLAKE3 integrity mismatch for {}",
                entry.path
            )));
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
            self.source.display_path(),
            &selected_paths,
            opts.mode,
            opts.strip_os_junk,
        );
        fs::create_dir_all(to_windows_long_path(&plan.effective_dest))?;

        let mut dirs_created = 0u64;
        let mut file_jobs = Vec::new();
        let mut bytes_total = 0u64;

        for &eid in entry_ids {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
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
                if !opts.flat_extract {
                    let target = safe_join(&plan.effective_dest, dec_path)?;
                    fs::create_dir_all(&target)?;
                    dirs_created += 1;
                }
            } else {
                let target = safe_join_file(&plan.effective_dest, dec_path, opts.flat_extract)?;
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                bytes_total = bytes_total.saturating_add(entry.size);
                file_jobs.push((eid, dec_path.as_str()));
            }
        }

        let files_total = file_jobs.len() as u64;
        let files_done = AtomicU64::new(0);
        let bytes_written = AtomicU64::new(0);
        let bytes_progress = AtomicU64::new(0);
        let skipped = AtomicU64::new(0);
        let bomb_guard = ZipBombGuard::new(self.archive_size, opts.allow_high_ratio);

        let threads = opts.threads.clamp(1, 32);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .map_err(|e| CoreError::Other(e.to_string()))?;

        let source = self.source.clone();
        let effective_dest = plan.effective_dest.clone();
        let overwrite = opts.overwrite;
        let flat = opts.flat_extract;
        let restore_mtime = opts.restore_mtime;

        let extract_res = pool.install(|| -> CoreResult<()> {
            file_jobs.par_iter().try_for_each_init(
                || source.open_stream(),
                |file_res, &(eid, dec_path)| -> CoreResult<()> {
                    if cancel.is_cancelled() {
                        return Err(CoreError::Cancelled);
                    }
                    let src_file = match file_res {
                        Ok(f) => f,
                        Err(e) => return Err(CoreError::Other(e.to_string())),
                    };
                    let entry = &self.index.entries[eid as usize];
                    Self::validate_entry_chunks(entry)?;

                    let target = safe_join_file(&effective_dest, dec_path, flat)?;
                    let Some((out_file, final_path)) = open_output_file_atomic(&target, overwrite)?
                    else {
                        skipped.fetch_add(1, Ordering::Relaxed);
                        let df = files_done.fetch_add(1, Ordering::Relaxed) + 1;
                        let dp =
                            bytes_progress.fetch_add(entry.size, Ordering::Relaxed) + entry.size;
                        emit_progress(
                            progress,
                            task_id,
                            "extracting",
                            dec_path,
                            df,
                            files_total,
                            dp,
                            bytes_total,
                            started,
                        );
                        return Ok(());
                    };

                    let mut guard = PartialFileGuard::new(final_path);
                    let mut out = BufWriter::with_capacity(256 * 1024, out_file);
                    let mut hasher = blake3::Hasher::new();
                    let mut written = 0u64;

                    for cref in &entry.chunks {
                        if cancel.is_cancelled() {
                            return Err(CoreError::Cancelled);
                        }
                        let plain = self.decrypt_chunk(src_file, cref)?;
                        bomb_guard.record(plain.len() as u64)?;
                        hasher.update(&plain);
                        out.write_all(&plain)?;
                        written += plain.len() as u64;
                        bytes_written.fetch_add(plain.len() as u64, Ordering::Relaxed);
                        bytes_progress.fetch_add(plain.len() as u64, Ordering::Relaxed);
                    }
                    out.flush()?;
                    let inner_file = out
                        .into_inner()
                        .map_err(|e| CoreError::Io(e.into_error()))?;

                    if written != entry.size {
                        return Err(CoreError::CorruptedArchive(format!(
                            "Truncated output for {dec_path}"
                        )));
                    }
                    if let Some(ref expected_hex) = entry.blake3_hex
                        && hasher.finalize().to_hex().as_str() != expected_hex.as_str()
                    {
                        return Err(CoreError::CorruptedArchive(format!(
                            "BLAKE3 mismatch for {dec_path}"
                        )));
                    }
                    if restore_mtime {
                        apply_mtime(&inner_file, entry.modified_ts);
                    }
                    drop(inner_file);
                    guard.defuse();

                    let df = files_done.fetch_add(1, Ordering::Relaxed) + 1;
                    emit_progress(
                        progress,
                        task_id,
                        "extracting",
                        dec_path,
                        df,
                        files_total,
                        bytes_progress.load(Ordering::Relaxed),
                        bytes_total,
                        started,
                    );
                    Ok(())
                },
            )
        });
        if let Err(e) = extract_res {
            cancel.cancel();
            return Err(e);
        }

        let final_skipped = skipped.load(Ordering::Relaxed);
        Ok(ExtractReport {
            output_dir: plan.effective_dest.to_string_lossy().into_owned(),
            files_extracted: files_done
                .load(Ordering::Relaxed)
                .saturating_sub(final_skipped),
            dirs_created,
            bytes_written: bytes_written.load(Ordering::Relaxed),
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
        let chunks_verified = AtomicU64::new(0);
        let failures = parking_lot::Mutex::new(Vec::new());
        let source = self.source.clone();

        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(num_threads_default().clamp(1, 32))
            .build()
            .map_err(|e| CoreError::Other(e.to_string()))?;

        pool.install(|| -> CoreResult<()> {
            file_entries.par_iter().try_for_each_init(
                || source.open_stream(),
                |file_res, &(_, entry)| -> CoreResult<()> {
                    if cancel.is_cancelled() {
                        return Err(CoreError::Cancelled);
                    }
                    let src_file = match file_res {
                        Ok(f) => f,
                        Err(e) => return Err(CoreError::Other(e.to_string())),
                    };

                    if let Err(e) = Self::validate_entry_chunks(entry) {
                        failures.lock().push(format!("{}: {e}", entry.path));
                        files_done.fetch_add(1, Ordering::Relaxed);
                        return Ok(());
                    }

                    let mut hasher = blake3::Hasher::new();
                    let mut ok = true;
                    for cref in &entry.chunks {
                        if cancel.is_cancelled() {
                            return Err(CoreError::Cancelled);
                        }
                        match self.decrypt_chunk(src_file, cref) {
                            Ok(plain) => {
                                hasher.update(&plain);
                                bytes_done.fetch_add(plain.len() as u64, Ordering::Relaxed);
                                chunks_verified.fetch_add(1, Ordering::Relaxed);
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
                    if ok
                        && let Some(ref expected) = entry.blake3_hex
                        && hasher.finalize().to_hex().as_str() != expected.as_str()
                    {
                        failures
                            .lock()
                            .push(format!("{}: BLAKE3 digest mismatch", entry.path));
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
            )
        })?;

        let fails = failures.into_inner();
        Ok(VerifyReport {
            ok: fails.is_empty(),
            files_checked: files_done.load(Ordering::Relaxed),
            bytes_checked: bytes_done.load(Ordering::Relaxed),
            failures: fails,
            elapsed_ms: started.elapsed().as_millis() as u64,
            chunks_verified: chunks_verified.load(Ordering::Relaxed),
            chunks_total: self.total_chunks,
        })
    }
}

/// Creates a MinPack Vault v2 (`.mpk`) archive using Argon2id KDF + HKDF-SHA256 +
/// parallel multi-core Zstd & 1 MiB chunked AES-256-GCM AEAD + authenticated metadata footer.
/// Supports cross-file parallelism for small files and exact `is_final` markers for all sizes.
pub fn create_mpk_vault(
    inputs: &[PathBuf],
    output_path: &Path,
    opts: &CompressOptions,
    task_id: &str,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> CoreResult<CompressReport> {
    let started = Instant::now();

    let pw =
        opts.password
            .as_ref()
            .filter(|p| !p.is_empty())
            .ok_or(CoreError::PasswordRequired {
                headers_encrypted: true,
            })?;

    let items = crate::format::collect_input_files_with_cancel(inputs, opts.skip_os_junk, cancel)?;
    let files_total = items.iter().filter(|i| !i.is_dir).count() as u64;
    let input_bytes: u64 = items.iter().map(|i| i.size).sum();

    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(to_windows_long_path(parent))?;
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

    let long_out = to_windows_long_path(output_path);
    let mut partial_guard = PartialFileGuard::new(long_out.clone());
    let mut out = BufWriter::with_capacity(512 * 1024, File::create(&long_out)?);
    out.write_all(&header.raw_bytes)?;
    let mut current_offset = MPK_HEADER_LEN as u64;
    let mut next_chunk_id = 0u64;

    let zstd_level = map_level_to_zstd(opts.level);
    let threads = opts.threads.clamp(1, 32);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .map_err(|e| CoreError::Other(e.to_string()))?;

    let mut index_entries: Vec<MpkFileEntry> = Vec::with_capacity(items.len());
    let mut files_done = 0u64;
    let mut bytes_done = 0u64;

    // Partition directories, small files (<= 1 MiB for cross-file parallelism), and multi-chunk files
    let mut small_files: Vec<&SourceFileItem> = Vec::new();
    let mut large_files: Vec<&SourceFileItem> = Vec::new();

    for item in &items {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        if item.is_dir {
            let modified_ts = fs::metadata(to_windows_long_path(&item.disk_path))
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(system_time_to_unix_i64);
            index_entries.push(MpkFileEntry {
                path: item.archive_rel_path.trim_end_matches('/').to_string(),
                is_dir: true,
                size: 0,
                compressed_size: 0,
                modified_ts,
                blake3_hex: None,
                chunks: Vec::new(),
            });
        } else if item.size <= MPK_CHUNK_SIZE as u64 {
            small_files.push(item);
        } else {
            large_files.push(item);
        }
    }

    // 1. Cross-file parallel compression + AEAD encryption for small files (capped at <= 64 MiB/batch)
    let mut small_idx = 0usize;
    while small_idx < small_files.len() {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        let mut batch: Vec<(u64, &SourceFileItem)> = Vec::new();
        let mut batch_bytes = 0u64;
        let max_count = (threads * 8).max(32);
        while small_idx < small_files.len()
            && batch.len() < max_count
            && (batch.is_empty() || batch_bytes + small_files[small_idx].size <= 64 * 1024 * 1024)
        {
            let cid = next_chunk_id;
            next_chunk_id += 1;
            batch_bytes += small_files[small_idx].size;
            batch.push((cid, small_files[small_idx]));
            small_idx += 1;
        }

        enum SmallOutcome<'a> {
            Packed(String, Option<i64>, u64, String, u64, u32, Vec<u8>),
            Overflow(&'a SourceFileItem),
        }
        let results: CoreResult<Vec<SmallOutcome<'_>>> = pool.install(|| {
            batch
                .into_par_iter()
                .map(|(cid, item)| {
                    if cancel.is_cancelled() {
                        return Err(CoreError::Cancelled);
                    }
                    let disk = to_windows_long_path(&item.disk_path);
                    let modified_ts = fs::metadata(&disk)
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(system_time_to_unix_i64);
                    let mut plain = Zeroizing::new(Vec::with_capacity(item.size as usize));
                    let f = File::open(&disk)?;
                    f.take(MPK_CHUNK_SIZE as u64 + 1).read_to_end(&mut plain)?;
                    if plain.len() > MPK_CHUNK_SIZE {
                        // File grew past 1 MiB since walk: defer to multi-chunk streamer (zero truncation!)
                        return Ok(SmallOutcome::Overflow(item));
                    }
                    let actual_len = plain.len() as u64;
                    let digest = blake3::hash(&plain).to_hex().to_string();
                    let payload = Zeroizing::new(zstd::stream::encode_all(&plain[..], zstd_level)?);
                    let nonce = chunk_nonce(&header.base_nonce, cid);
                    let aad = make_chunk_aad(&header.raw_bytes, cid, true);
                    let cipher = encrypt_aead(&keys.data_key, &nonce, &aad, &payload)?;
                    Ok(SmallOutcome::Packed(
                        item.archive_rel_path.clone(),
                        modified_ts,
                        actual_len,
                        digest,
                        cid,
                        plain.len() as u32,
                        cipher,
                    ))
                })
                .collect()
        });

        for outcome in results? {
            let (rel_path, modified_ts, actual_len, digest, cid, plain_len, cipher) = match outcome
            {
                SmallOutcome::Overflow(item) => {
                    large_files.push(item);
                    continue;
                }
                SmallOutcome::Packed(a, b, c, d, e, f, g) => (a, b, c, d, e, f, g),
            };
            let clen = cipher.len() as u32;
            out.write_all(&cipher)?;
            let cref = MpkChunkRef {
                chunk_id: cid,
                offset: current_offset,
                cipher_len: clen,
                plain_len,
                is_final: true,
            };
            current_offset += clen as u64;
            bytes_done += actual_len;
            files_done += 1;

            index_entries.push(MpkFileEntry {
                path: rel_path.clone(),
                is_dir: false,
                size: actual_len,
                compressed_size: clen as u64,
                modified_ts,
                blake3_hex: Some(digest),
                chunks: vec![cref],
            });
            emit_progress(
                progress,
                task_id,
                "encrypting",
                &rel_path,
                files_done,
                files_total,
                bytes_done,
                input_bytes,
                started,
            );
        }
    }

    // 2. Multi-chunk parallel processing for files > 1 MiB with exact 1-byte carry lookahead
    //    so files whose size is an exact multiple of 1 MiB always mark the final chunk `is_final = true`.
    for item in large_files {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        let disk = to_windows_long_path(&item.disk_path);
        let modified_ts = fs::metadata(&disk)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(system_time_to_unix_i64);

        let mut src = File::open(&disk)?;
        let mut file_hasher = blake3::Hasher::new();
        let mut file_chunks_meta: Vec<MpkChunkRef> = Vec::new();
        let mut file_compressed_total = 0u64;
        let mut actual_file_size = 0u64;
        let batch_cap = (threads * 2).clamp(4, 32);

        let mut carry: Option<u8> = None;
        let mut eof = false;
        while !eof {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let mut raw_batch: Vec<(u64, Zeroizing<Vec<u8>>, bool)> = Vec::with_capacity(batch_cap);
            for _ in 0..batch_cap {
                let mut buf = Zeroizing::new(vec![0u8; MPK_CHUNK_SIZE + 1]);
                let mut filled = 0usize;
                if let Some(b) = carry.take() {
                    buf[0] = b;
                    filled = 1;
                }
                while filled < MPK_CHUNK_SIZE + 1 {
                    let n = src.read(&mut buf[filled..])?;
                    if n == 0 {
                        eof = true;
                        break;
                    }
                    filled += n;
                }
                let is_final = if filled > MPK_CHUNK_SIZE {
                    carry = Some(buf[MPK_CHUNK_SIZE]);
                    buf.truncate(MPK_CHUNK_SIZE);
                    false
                } else {
                    buf.truncate(filled);
                    eof = true;
                    true
                };

                file_hasher.update(&buf);
                actual_file_size += buf.len() as u64;
                let cid = next_chunk_id;
                next_chunk_id += 1;
                raw_batch.push((cid, buf, is_final));
                if is_final {
                    break;
                }
            }

            if raw_batch.is_empty() {
                break;
            }

            type EncryptedChunk = (u64, u32, bool, Vec<u8>);
            let encrypted_batch: CoreResult<Vec<EncryptedChunk>> = pool.install(|| {
                raw_batch
                    .into_par_iter()
                    .map(|(cid, plain, is_final)| {
                        let plain_len = plain.len() as u32;
                        let payload =
                            Zeroizing::new(zstd::stream::encode_all(&plain[..], zstd_level)?);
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
            size: actual_file_size,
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
    let index_json =
        Zeroizing::new(serde_json::to_vec(&index).map_err(|e| CoreError::Other(e.to_string()))?);
    let index_zstd = Zeroizing::new(zstd::stream::encode_all(&index_json[..], 6)?);
    let footer_aad = make_index_aad(&header.raw_bytes);
    let footer_nonce = index_nonce(&header.base_nonce);
    let footer_cipher = encrypt_aead(&keys.index_key, &footer_nonce, &footer_aad, &index_zstd)?;

    let footer_offset = current_offset;
    let footer_len = u32::try_from(footer_cipher.len())
        .map_err(|_| CoreError::Other("MPK2 footer exceeds 4 GiB limit".to_string()))?;
    out.write_all(&footer_cipher)?;

    // Write 20-byte trailer
    let mut trailer = [0u8; MPK_TRAILER_LEN];
    trailer[0..8].copy_from_slice(&footer_offset.to_le_bytes());
    trailer[8..12].copy_from_slice(&footer_len.to_le_bytes());
    trailer[12..20].copy_from_slice(MPK_TRAILER_MAGIC);
    out.write_all(&trailer)?;
    out.flush()?;
    drop(out);
    partial_guard.defuse();

    let output_bytes = fs::metadata(&long_out).map(|m| m.len()).unwrap_or(0);
    let ratio_percent = ratio_percent(input_bytes, output_bytes);

    Ok(CompressReport {
        output_path: output_path.to_string_lossy().into_owned(),
        files_archived: files_done,
        input_bytes,
        output_bytes,
        ratio_percent,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

pub(crate) struct RamMpkEntry {
    pub path: String,
    pub is_dir: bool,
    pub modified_ts: Option<i64>,
    pub data: Zeroizing<Vec<u8>>,
}

/// Writes a fresh `.mpk` v2 vault strictly from zeroized RAM buffers (0 plaintext bytes ever
/// touch `%TEMP%` or disk), always generating a fresh random `salt` + `base_nonce`.
pub(crate) fn write_mpk_from_ram_entries(
    entries: &[RamMpkEntry],
    output_path: &Path,
    opts: &CompressOptions,
    task_id: &str,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> CoreResult<CompressReport> {
    let started = Instant::now();

    let pw =
        opts.password
            .as_ref()
            .filter(|p| !p.is_empty())
            .ok_or(CoreError::PasswordRequired {
                headers_encrypted: true,
            })?;

    let files_total = entries.iter().filter(|e| !e.is_dir).count() as u64;
    let input_bytes: u64 = entries
        .iter()
        .filter(|e| !e.is_dir)
        .map(|e| e.data.len() as u64)
        .sum();

    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(to_windows_long_path(parent))?;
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

    let long_out = to_windows_long_path(output_path);
    let mut partial_guard = PartialFileGuard::new(long_out.clone());
    let mut out = BufWriter::with_capacity(512 * 1024, File::create(&long_out)?);
    out.write_all(&header.raw_bytes)?;
    let mut current_offset = MPK_HEADER_LEN as u64;
    let mut next_chunk_id = 0u64;

    let zstd_level = map_level_to_zstd(opts.level);
    let threads = opts.threads.clamp(1, 32);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .map_err(|e| CoreError::Other(e.to_string()))?;

    let mut index_entries: Vec<MpkFileEntry> = Vec::with_capacity(entries.len());
    let mut files_done = 0u64;
    let mut bytes_done = 0u64;

    for entry in entries {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        if entry.is_dir {
            index_entries.push(MpkFileEntry {
                path: entry.path.trim_end_matches('/').to_string(),
                is_dir: true,
                size: 0,
                compressed_size: 0,
                modified_ts: entry.modified_ts,
                blake3_hex: None,
                chunks: Vec::new(),
            });
            continue;
        }

        let raw = entry.data.as_slice();
        let digest = blake3::hash(raw).to_hex().to_string();
        let mut raw_chunks: Vec<(u64, &[u8], bool)> = Vec::new();
        if raw.is_empty() {
            let cid = next_chunk_id;
            next_chunk_id += 1;
            raw_chunks.push((cid, &[], true));
        } else {
            let num_chunks = raw.len().div_ceil(MPK_CHUNK_SIZE);
            for (idx, slice) in raw.chunks(MPK_CHUNK_SIZE).enumerate() {
                let cid = next_chunk_id;
                next_chunk_id += 1;
                raw_chunks.push((cid, slice, idx + 1 == num_chunks));
            }
        }

        type EncChunk = (u64, u32, bool, Vec<u8>);
        let encrypted: CoreResult<Vec<EncChunk>> = pool.install(|| {
            raw_chunks
                .into_par_iter()
                .map(|(cid, plain, is_final)| {
                    if cancel.is_cancelled() {
                        return Err(CoreError::Cancelled);
                    }
                    let payload = Zeroizing::new(zstd::stream::encode_all(plain, zstd_level)?);
                    let nonce = chunk_nonce(&header.base_nonce, cid);
                    let aad = make_chunk_aad(&header.raw_bytes, cid, is_final);
                    let cipher = encrypt_aead(&keys.data_key, &nonce, &aad, &payload)?;
                    Ok((cid, plain.len() as u32, is_final, cipher))
                })
                .collect()
        });

        let mut file_chunks_meta = Vec::new();
        let mut file_compressed_total = 0u64;
        for (cid, plain_len, is_final, cipher) in encrypted? {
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

        index_entries.push(MpkFileEntry {
            path: entry.path.clone(),
            is_dir: false,
            size: raw.len() as u64,
            compressed_size: file_compressed_total,
            modified_ts: entry.modified_ts,
            blake3_hex: Some(digest),
            chunks: file_chunks_meta,
        });

        files_done += 1;
        emit_progress(
            progress,
            task_id,
            "encrypting",
            &entry.path,
            files_done,
            files_total,
            bytes_done,
            input_bytes,
            started,
        );
    }

    let index = MpkIndex {
        entries: index_entries,
    };
    let index_json =
        Zeroizing::new(serde_json::to_vec(&index).map_err(|e| CoreError::Other(e.to_string()))?);
    let index_zstd = Zeroizing::new(zstd::stream::encode_all(&index_json[..], 6)?);
    let footer_aad = make_index_aad(&header.raw_bytes);
    let footer_nonce = index_nonce(&header.base_nonce);
    let footer_cipher = encrypt_aead(&keys.index_key, &footer_nonce, &footer_aad, &index_zstd)?;

    let footer_offset = current_offset;
    let footer_len = u32::try_from(footer_cipher.len())
        .map_err(|_| CoreError::Other("MPK2 footer exceeds 4 GiB limit".to_string()))?;
    out.write_all(&footer_cipher)?;

    let mut trailer = [0u8; MPK_TRAILER_LEN];
    trailer[0..8].copy_from_slice(&footer_offset.to_le_bytes());
    trailer[8..12].copy_from_slice(&footer_len.to_le_bytes());
    trailer[12..20].copy_from_slice(MPK_TRAILER_MAGIC);
    out.write_all(&trailer)?;
    out.flush()?;
    drop(out);
    partial_guard.defuse();

    let output_bytes = fs::metadata(&long_out).map(|m| m.len()).unwrap_or(0);
    let ratio_percent = ratio_percent(input_bytes, output_bytes);
    Ok(CompressReport {
        output_path: output_path.to_string_lossy().into_owned(),
        files_archived: files_done,
        input_bytes,
        output_bytes,
        ratio_percent,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

pub(crate) fn decode_zstd_bounded(
    compressed: &[u8],
    max_plain: usize,
) -> CoreResult<Zeroizing<Vec<u8>>> {
    let decoder = zstd::stream::read::Decoder::new(compressed)
        .map_err(|e| CoreError::CorruptedArchive(format!("Zstd init error: {e}")))?;
    let mut out = Zeroizing::new(Vec::new());
    let mut limited = decoder.take(max_plain as u64 + 1);
    limited
        .read_to_end(&mut out)
        .map_err(|e| CoreError::CorruptedArchive(format!("Zstd decode error: {e}")))?;
    if out.len() > max_plain {
        return Err(CoreError::CorruptedArchive(format!(
            "Decompressed Zstd payload exceeded safety cap ({max_plain} bytes)"
        )));
    }
    Ok(out)
}

pub(crate) fn make_chunk_aad(
    header_raw: &[u8; MPK_HEADER_LEN],
    chunk_id: u64,
    is_final: bool,
) -> [u8; 73] {
    let mut aad = [0u8; 73];
    aad[0..64].copy_from_slice(header_raw);
    aad[64..72].copy_from_slice(&chunk_id.to_le_bytes());
    aad[72] = u8::from(is_final);
    aad
}

pub(crate) fn make_index_aad(header_raw: &[u8; MPK_HEADER_LEN]) -> [u8; 70] {
    let mut aad = [0u8; 70];
    aad[0..64].copy_from_slice(header_raw);
    aad[64..70].copy_from_slice(b"INDEX2");
    aad
}
