use crate::error::{CoreError, CoreResult};
use crate::format::split::{BackingSource, SourceStream};
use crate::format::{
    ArchiveDriver, ArchiveFormat, PartialFileGuard, RawEntry, SourceFileItem, drain_with_cancel,
};
use crate::progress::{
    CancelToken, CompressOptions, CompressReport, CreateFormat, ExtractOptions, ExtractReport,
    ProgressEvent, ProgressSink, VerifyReport, num_threads_default,
};
use crate::security::{
    ZipBombGuard, apply_mtime, is_os_junk_entry, open_output_file_atomic, plan_smart_extract,
    safe_join, safe_join_file, to_windows_long_path,
};
use chrono::{Datelike, Timelike};
use rayon::prelude::*;
use std::fs::{self, File};
use std::io::{BufWriter, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use zeroize::Zeroizing;
use zip::result::ZipError;
use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, DateTime, ZipArchive, ZipWriter};

const ZIP_UTF8_FLAG_BIT: u16 = 0x0800;
const PARALLEL_IN_MEM_LIMIT: u64 = 32 * 1024 * 1024;
const MAX_PARALLEL_BATCH_BYTES: u64 = 128 * 1024 * 1024; // Hard 128 MiB cap across parallel batch

pub struct ZipDriver {
    source: BackingSource,
    archive_size: u64,
    entries: Vec<RawEntry>,
    aes_bits: Option<u16>,
    has_zipcrypto: bool,
}

impl ZipDriver {
    pub fn open(path: &Path) -> CoreResult<Self> {
        Self::open_source(BackingSource::from_path(path)?)
    }

    pub fn open_source(source: BackingSource) -> CoreResult<Self> {
        let stream = source.open_stream()?;
        let archive_size = source.total_len();
        let mut archive = ZipArchive::new(stream).map_err(map_zip_err)?;

        let mut entries = Vec::with_capacity(archive.len());
        let mut aes_bits: Option<u16> = None;
        let mut has_zipcrypto = false;

        for i in 0..archive.len() {
            let f = archive.by_index_raw(i).map_err(map_zip_err)?;
            let is_utf8 = (f.flags().as_u16() & ZIP_UTF8_FLAG_BIT) != 0;
            let encrypted = f.encrypted();
            let comp = f.compression();
            if encrypted {
                if comp == CompressionMethod::Aes {
                    let bits = parse_zip_aes_bits(f.extra_data().as_deref()).unwrap_or(256);
                    aes_bits = Some(aes_bits.map_or(bits, |cur| cur.max(bits)));
                } else {
                    has_zipcrypto = true;
                }
            }

            entries.push(RawEntry {
                id: i as u32,
                raw_path_bytes: f.name_raw().to_vec(),
                is_utf8_flagged: is_utf8,
                is_dir: f.is_dir(),
                is_symlink: f.is_symlink(),
                uncompressed_size: f.size(),
                compressed_size: f.compressed_size(),
                modified_ts: f.last_modified().and_then(dos_datetime_to_unix),
                crc32: Some(f.crc32()),
                encrypted,
                compression_method: format!("{comp:?}"),
            });
        }

        Ok(Self {
            source,
            archive_size,
            entries,
            aes_bits,
            has_zipcrypto,
        })
    }
}

impl ArchiveDriver for ZipDriver {
    fn format(&self) -> ArchiveFormat {
        ArchiveFormat::Zip
    }

    fn archive_path(&self) -> &Path {
        self.source.display_path()
    }

    fn entries(&self) -> &[RawEntry] {
        &self.entries
    }

    fn encryption_summary(&self) -> Option<String> {
        if let Some(bits) = self.aes_bits {
            Some(format!("WinZip AES-{bits}"))
        } else if self.has_zipcrypto {
            Some("ZipCrypto (Legacy)".to_string())
        } else {
            None
        }
    }

    fn read_entry_bytes(
        &self,
        entry_id: u32,
        password: Option<&[u8]>,
        max_bytes: usize,
    ) -> CoreResult<Vec<u8>> {
        let entry = self
            .entries
            .get(entry_id as usize)
            .ok_or(CoreError::EntryNotFound(entry_id))?;

        if entry.uncompressed_size > max_bytes as u64 {
            return Err(CoreError::PreviewTooLarge {
                size: entry.uncompressed_size,
                limit: max_bytes,
            });
        }

        let stream = self.source.open_stream()?;
        let mut archive = ZipArchive::new(stream).map_err(map_zip_err)?;
        let mut zf = open_zip_entry(&mut archive, entry_id as usize, entry.encrypted, password)?;

        let mut buf = Vec::with_capacity((entry.uncompressed_size as usize).min(max_bytes));
        let mut limited = zf.by_ref().take(max_bytes as u64 + 1);
        limited.read_to_end(&mut buf).map_err(|e| {
            if entry.encrypted
                && password.is_some_and(|p| !p.is_empty())
                && matches!(
                    e.kind(),
                    std::io::ErrorKind::InvalidData | std::io::ErrorKind::UnexpectedEof
                )
            {
                CoreError::WrongPassword
            } else {
                CoreError::Io(e)
            }
        })?;
        if buf.len() > max_bytes {
            return Err(CoreError::PreviewTooLarge {
                size: buf.len() as u64,
                limit: max_bytes,
            });
        }
        Ok(buf)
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

        let mut dir_entries = Vec::new();
        let mut file_entries = Vec::new();
        let mut bytes_total = 0u64;

        for &eid in entry_ids {
            let Some(raw) = self.entries.get(eid as usize) else {
                continue;
            };
            let Some(dec_path) = decoded_paths.get(eid as usize) else {
                continue;
            };
            if opts.strip_os_junk && is_os_junk_entry(dec_path) {
                continue;
            }
            if raw.is_symlink {
                continue;
            }
            if raw.is_dir {
                if !opts.flat_extract {
                    dir_entries.push(dec_path.as_str());
                }
            } else {
                bytes_total = bytes_total.saturating_add(raw.uncompressed_size);
                file_entries.push((
                    eid,
                    dec_path.as_str(),
                    raw.encrypted,
                    raw.uncompressed_size,
                    raw.modified_ts,
                ));
            }
        }

        let mut dirs_created = 0u64;
        for d in &dir_entries {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let target = safe_join(&plan.effective_dest, d)?;
            fs::create_dir_all(&target)?;
            dirs_created += 1;
        }
        for (_, p, _, _, _) in &file_entries {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let target = safe_join_file(&plan.effective_dest, p, opts.flat_extract)?;
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
        }

        let files_total = file_entries.len() as u64;
        let files_done = AtomicU64::new(0);
        let bytes_written = AtomicU64::new(0);
        let bytes_progress = AtomicU64::new(0);
        let skipped = AtomicU64::new(0);
        let bomb_guard = ZipBombGuard::new(self.archive_size, opts.allow_high_ratio);

        let pw_bytes: Option<Zeroizing<Vec<u8>>> = opts
            .password
            .as_ref()
            .filter(|p| !p.is_empty())
            .map(|p| Zeroizing::new(p.as_bytes().to_vec()));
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
            file_entries.par_iter().try_for_each_init(
                || -> CoreResult<ZipArchive<SourceStream>> {
                    let s = source.open_stream()?;
                    ZipArchive::new(s).map_err(map_zip_err)
                },
                |archive_res, &(eid, dec_path, encrypted, raw_size, mtime)| -> CoreResult<()> {
                    if cancel.is_cancelled() {
                        return Err(CoreError::Cancelled);
                    }
                    let archive = match archive_res {
                        Ok(a) => a,
                        Err(e) => return Err(CoreError::Other(e.to_string())),
                    };

                    let target = safe_join_file(&effective_dest, dec_path, flat)?;
                    let pw_ref = pw_bytes.as_deref().map(|v| v.as_slice());

                    // Open ZIP entry BEFORE creating output file so password errors never leave empty files
                    let mut zf = open_zip_entry(archive, eid as usize, encrypted, pw_ref)?;

                    let Some((out_file, final_path)) = open_output_file_atomic(&target, overwrite)?
                    else {
                        skipped.fetch_add(1, Ordering::Relaxed);
                        let done_f = files_done.fetch_add(1, Ordering::Relaxed) + 1;
                        let done_p =
                            bytes_progress.fetch_add(raw_size, Ordering::Relaxed) + raw_size;
                        emit_progress(
                            progress,
                            task_id,
                            "extracting",
                            dec_path,
                            done_f,
                            files_total,
                            done_p,
                            bytes_total,
                            started,
                        );
                        return Ok(());
                    };

                    let mut guard = PartialFileGuard::new(final_path);
                    let mut out = BufWriter::with_capacity(256 * 1024, out_file);
                    let mut buf = [0u8; 64 * 1024];
                    loop {
                        if cancel.is_cancelled() {
                            return Err(CoreError::Cancelled);
                        }
                        let n = zf.read(&mut buf).map_err(|e| {
                            if encrypted
                                && pw_ref.is_some()
                                && matches!(
                                    e.kind(),
                                    std::io::ErrorKind::InvalidData
                                        | std::io::ErrorKind::UnexpectedEof
                                )
                            {
                                CoreError::WrongPassword
                            } else {
                                CoreError::Io(e)
                            }
                        })?;
                        if n == 0 {
                            break;
                        }
                        bomb_guard.record(n as u64)?;
                        out.write_all(&buf[..n])?;
                        bytes_written.fetch_add(n as u64, Ordering::Relaxed);
                        bytes_progress.fetch_add(n as u64, Ordering::Relaxed);
                    }
                    out.flush()?;
                    let inner_file = out
                        .into_inner()
                        .map_err(|e| CoreError::Io(e.into_error()))?;
                    if restore_mtime {
                        apply_mtime(&inner_file, mtime);
                    }
                    drop(inner_file);
                    guard.defuse();

                    let done_f = files_done.fetch_add(1, Ordering::Relaxed) + 1;
                    let done_p = bytes_progress.load(Ordering::Relaxed);
                    emit_progress(
                        progress,
                        task_id,
                        "extracting",
                        dec_path,
                        done_f,
                        files_total,
                        done_p,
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

        let final_bytes = bytes_written.load(Ordering::Relaxed);
        let final_skipped = skipped.load(Ordering::Relaxed);
        let final_files = files_done
            .load(Ordering::Relaxed)
            .saturating_sub(final_skipped);

        Ok(ExtractReport {
            output_dir: plan.effective_dest.to_string_lossy().into_owned(),
            files_extracted: final_files,
            dirs_created,
            bytes_written: final_bytes,
            skipped_files: final_skipped,
            elapsed_ms: started.elapsed().as_millis() as u64,
            smart_folder_created: plan.created_subfolder,
        })
    }

    fn verify_integrity(
        &self,
        password: Option<&[u8]>,
        task_id: &str,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> CoreResult<VerifyReport> {
        let started = Instant::now();
        let file_entries: Vec<&RawEntry> = self.entries.iter().filter(|e| !e.is_dir).collect();
        let files_total = file_entries.len() as u64;
        let bytes_total: u64 = file_entries.iter().map(|e| e.uncompressed_size).sum();

        let files_done = AtomicU64::new(0);
        let bytes_done = AtomicU64::new(0);
        let failures = parking_lot::Mutex::new(Vec::new());
        let source = self.source.clone();
        let pw_vec: Option<Zeroizing<Vec<u8>>> = password
            .filter(|p| !p.is_empty())
            .map(|p| Zeroizing::new(p.to_vec()));

        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(num_threads_default().clamp(1, 32))
            .build()
            .map_err(|e| CoreError::Other(e.to_string()))?;

        pool.install(|| -> CoreResult<()> {
            file_entries.par_iter().try_for_each_init(
                || -> CoreResult<ZipArchive<SourceStream>> {
                    let s = source.open_stream()?;
                    ZipArchive::new(s).map_err(map_zip_err)
                },
                |archive_res, entry| -> CoreResult<()> {
                    if cancel.is_cancelled() {
                        return Err(CoreError::Cancelled);
                    }
                    let archive = match archive_res {
                        Ok(a) => a,
                        Err(e) => return Err(CoreError::Other(e.to_string())),
                    };
                    let pw_ref = pw_vec.as_deref().map(|v| v.as_slice());
                    match open_zip_entry(archive, entry.id as usize, entry.encrypted, pw_ref) {
                        Ok(mut zf) => match drain_with_cancel(&mut zf, cancel) {
                            Ok(n) => {
                                bytes_done.fetch_add(n, Ordering::Relaxed);
                            }
                            Err(CoreError::Cancelled) => return Err(CoreError::Cancelled),
                            Err(e) => {
                                if entry.encrypted && pw_ref.is_some() {
                                    return Err(CoreError::WrongPassword);
                                }
                                failures
                                    .lock()
                                    .push(format!("Entry #{}: CRC/stream error ({e})", entry.id));
                            }
                        },
                        Err(CoreError::WrongPassword) => return Err(CoreError::WrongPassword),
                        Err(CoreError::PasswordRequired { headers_encrypted }) => {
                            return Err(CoreError::PasswordRequired { headers_encrypted });
                        }
                        Err(e) => {
                            failures.lock().push(format!("Entry #{}: {e}", entry.id));
                        }
                    }
                    let done_f = files_done.fetch_add(1, Ordering::Relaxed) + 1;
                    emit_progress(
                        progress,
                        task_id,
                        "verifying",
                        &String::from_utf8_lossy(&entry.raw_path_bytes),
                        done_f,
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
            chunks_verified: 0,
            chunks_total: 0,
        })
    }
}

/// Multi-core ZIP archive creator with strict 128 MiB parallel batch RAM cap, preserved `mtime`,
/// explicit `BufWriter` flush, and RAII cleanup of partial output files on cancel/error.
pub fn create_zip_archive(
    inputs: &[PathBuf],
    output_path: &Path,
    opts: &CompressOptions,
    task_id: &str,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> CoreResult<CompressReport> {
    if opts.keyfile_path.is_some() {
        return Err(CoreError::EncryptionUnsupportedForFormat(
            "ZIP does not support keyfile 2FA (use MinPack Vault .mpk)".to_string(),
        ));
    }

    let started = Instant::now();
    let items = crate::format::collect_input_files_with_cancel(inputs, opts.skip_os_junk, cancel)?;
    let files_total = items.iter().filter(|i| !i.is_dir).count() as u64;
    let input_bytes: u64 = items.iter().map(|i| i.size).sum();

    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(to_windows_long_path(parent))?;
    }

    let (method, zip_level) = if opts.level <= 0 {
        (CompressionMethod::Stored, None)
    } else {
        match opts.format {
            CreateFormat::ZipZstd => (
                CompressionMethod::Zstd,
                Some(crate::format::map_level_to_zstd(opts.level) as i64),
            ),
            _ => (
                CompressionMethod::Deflated,
                Some(opts.level.clamp(1, 9) as i64),
            ),
        }
    };

    fn build_file_opts<'a>(
        method: CompressionMethod,
        zip_level: Option<i64>,
        pw: Option<&'a str>,
        mtime: Option<DateTime>,
    ) -> zip::write::FileOptions<'a, 'a, ()> {
        let mut o = zip::write::FileOptions::default()
            .compression_method(method)
            .compression_level(zip_level)
            .large_file(false);
        if let Some(dt) = mtime {
            o = o.last_modified_time(dt);
        }
        if let Some(p) = pw
            && !p.is_empty()
        {
            o = o.with_aes_encryption(AesMode::Aes256, p);
        }
        o
    }

    let long_out = to_windows_long_path(output_path);
    let mut partial_guard = PartialFileGuard::new(long_out.clone());
    let out_file = File::create(&long_out)?;
    let mut writer = ZipWriter::new(BufWriter::with_capacity(512 * 1024, out_file));

    let mut dirs = Vec::new();
    let mut parallel_files: Vec<&SourceFileItem> = Vec::new();
    let mut large_files: Vec<&SourceFileItem> = Vec::new();

    for item in &items {
        if item.is_dir {
            dirs.push(item);
        } else if item.size <= PARALLEL_IN_MEM_LIMIT {
            parallel_files.push(item);
        } else {
            large_files.push(item);
        }
    }

    for d in dirs {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        let mut dir_opts =
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        if let Some(dt) = file_mtime_zip(&d.disk_path) {
            dir_opts = dir_opts.last_modified_time(dt);
        }
        writer
            .add_directory(&d.archive_rel_path, dir_opts)
            .map_err(map_zip_err)?;
    }

    let files_done = AtomicU64::new(0);
    let bytes_done = AtomicU64::new(0);
    let pw_opt: Option<&str> = opts
        .password
        .as_ref()
        .map(|p| p.as_str())
        .filter(|s| !s.is_empty());

    let threads = opts.threads.clamp(1, 32);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .map_err(|e| CoreError::Other(e.to_string()))?;

    // Dynamic byte-bounded parallel batches (<= 128 MiB AND <= threads * 4 entries)
    let max_count = (threads * 4).max(16);
    let mut idx = 0usize;
    while idx < parallel_files.len() {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        let start = idx;
        let mut batch_bytes = 0u64;
        while idx < parallel_files.len()
            && (idx - start) < max_count
            && (idx == start || batch_bytes + parallel_files[idx].size <= MAX_PARALLEL_BATCH_BYTES)
        {
            batch_bytes += parallel_files[idx].size;
            idx += 1;
        }
        let chunk = &parallel_files[start..idx];

        let compressed_batch: CoreResult<Vec<(String, u64, Vec<u8>)>> = pool.install(|| {
            chunk
                .par_iter()
                .map(|item| -> CoreResult<(String, u64, Vec<u8>)> {
                    if cancel.is_cancelled() {
                        return Err(CoreError::Cancelled);
                    }
                    let mtime = file_mtime_zip(&item.disk_path);
                    let mut buf_cursor = Cursor::new(Vec::with_capacity(
                        (item.size as usize).min(256 * 1024) + 128,
                    ));
                    {
                        let mut mini = ZipWriter::new(&mut buf_cursor);
                        let fo = build_file_opts(method, zip_level, pw_opt, mtime);
                        mini.start_file(&item.archive_rel_path, fo)
                            .map_err(map_zip_err)?;
                        let mut src = File::open(to_windows_long_path(&item.disk_path))?;
                        std::io::copy(&mut src, &mut mini)?;
                        mini.finish().map_err(map_zip_err)?;
                    }
                    Ok((
                        item.archive_rel_path.clone(),
                        item.size,
                        buf_cursor.into_inner(),
                    ))
                })
                .collect()
        });

        for (rel_path, sz, mini_bytes) in compressed_batch? {
            let mut mini_reader = ZipArchive::new(Cursor::new(mini_bytes)).map_err(map_zip_err)?;
            let raw_entry = mini_reader.by_index_raw(0).map_err(map_zip_err)?;
            writer.raw_copy_file(raw_entry).map_err(map_zip_err)?;

            let df = files_done.fetch_add(1, Ordering::Relaxed) + 1;
            let db = bytes_done.fetch_add(sz, Ordering::Relaxed) + sz;
            emit_progress(
                progress,
                task_id,
                "compressing",
                &rel_path,
                df,
                files_total,
                db,
                input_bytes,
                started,
            );
        }
    }

    // Stream large files (>32 MiB) directly with throttled progress reporting
    for item in large_files {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        let mtime = file_mtime_zip(&item.disk_path);
        let fo =
            build_file_opts(method, zip_level, pw_opt, mtime).large_file(item.size > 3_500_000_000);
        writer
            .start_file(&item.archive_rel_path, fo)
            .map_err(map_zip_err)?;
        let mut src = File::open(to_windows_long_path(&item.disk_path))?;
        let mut buf = [0u8; 256 * 1024];
        let mut since_emit = 0u64;
        loop {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n])?;
            let db = bytes_done.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
            since_emit += n as u64;
            if since_emit >= 2 * 1024 * 1024 {
                since_emit = 0;
                emit_progress(
                    progress,
                    task_id,
                    "compressing",
                    &item.archive_rel_path,
                    files_done.load(Ordering::Relaxed),
                    files_total,
                    db,
                    input_bytes,
                    started,
                );
            }
        }
        let df = files_done.fetch_add(1, Ordering::Relaxed) + 1;
        emit_progress(
            progress,
            task_id,
            "compressing",
            &item.archive_rel_path,
            df,
            files_total,
            bytes_done.load(Ordering::Relaxed),
            input_bytes,
            started,
        );
    }

    let mut bw = writer.finish().map_err(map_zip_err)?;
    bw.flush()?;
    drop(bw);
    partial_guard.defuse();

    let output_bytes = fs::metadata(&long_out).map(|m| m.len()).unwrap_or(0);
    let ratio_percent = if input_bytes > 0 {
        (1.0 - (output_bytes as f64 / input_bytes as f64)) as f32 * 100.0
    } else {
        0.0
    };

    Ok(CompressReport {
        output_path: output_path.to_string_lossy().into_owned(),
        files_archived: files_done.load(Ordering::Relaxed),
        input_bytes,
        output_bytes,
        ratio_percent,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

/// Permanently fixes broken Vietnamese/CJK filenames in a `.zip` archive without re-compressing
/// any file payload. Safely writes to a temporary sibling file and atomically swaps so
/// `source_zip == output_zip` never truncates or destroys the source archive.
pub fn rewrite_zip_utf8(
    source_zip: &Path,
    repaired_paths: &[String],
    output_zip: &Path,
) -> CoreResult<u64> {
    rewrite_zip_utf8_with_cancel(source_zip, repaired_paths, output_zip, &CancelToken::new())
}

pub fn rewrite_zip_utf8_with_cancel(
    source_zip: &Path,
    repaired_paths: &[String],
    output_zip: &Path,
    cancel: &CancelToken,
) -> CoreResult<u64> {
    if let Some(parent) = output_zip.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(to_windows_long_path(parent))?;
    }

    let long_src = to_windows_long_path(source_zip);
    let long_dst = to_windows_long_path(output_zip);
    let tmp_path = crate::format::modify::sibling_temp_path(output_zip, "utf8");
    let long_tmp = to_windows_long_path(&tmp_path);

    let mut partial_guard = PartialFileGuard::new(long_tmp.clone());

    let count = {
        let src_file = File::open(&long_src)?;
        let mut reader = ZipArchive::new(src_file).map_err(map_zip_err)?;
        let count = reader.len();
        if !repaired_paths.is_empty() && repaired_paths.len() != count {
            return Err(CoreError::Other(format!(
                "Repaired path count ({}) does not match ZIP entry count ({count})",
                repaired_paths.len()
            )));
        }

        let out_file = File::create(&long_tmp)?;
        let mut writer = ZipWriter::new(BufWriter::with_capacity(512 * 1024, out_file));

        for i in 0..count {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let entry = reader.by_index_raw(i).map_err(map_zip_err)?;
            let new_name = repaired_paths
                .get(i)
                .cloned()
                .unwrap_or_else(|| String::from_utf8_lossy(entry.name_raw()).into_owned());
            writer
                .raw_copy_file_rename(entry, new_name)
                .map_err(map_zip_err)?;
        }
        let mut bw = writer.finish().map_err(map_zip_err)?;
        bw.flush()?;
        count
    };

    // Source reader is now closed; safely replace destination with rollback backup
    crate::format::modify::replace_file_atomic(&long_tmp, &long_dst)?;
    partial_guard.defuse();
    Ok(count as u64)
}

fn open_zip_entry<'a, R: Read + std::io::Seek>(
    archive: &'a mut ZipArchive<R>,
    idx: usize,
    encrypted: bool,
    password: Option<&[u8]>,
) -> CoreResult<zip::read::ZipFile<'a, R>> {
    if encrypted {
        let pw = password
            .filter(|p| !p.is_empty())
            .ok_or(CoreError::PasswordRequired {
                headers_encrypted: false,
            })?;
        match archive.by_index_decrypt(idx, pw) {
            Ok(zf) => Ok(zf),
            Err(ZipError::InvalidPassword) => Err(CoreError::WrongPassword),
            Err(ZipError::UnsupportedArchive(msg)) if msg.contains("Password") => {
                Err(CoreError::PasswordRequired {
                    headers_encrypted: false,
                })
            }
            Err(e) => Err(map_zip_err(e)),
        }
    } else {
        archive.by_index(idx).map_err(map_zip_err)
    }
}

/// Parses WinZip AES extra field (header ID `0x9901`) to report accurate 128/192/256-bit strength.
fn parse_zip_aes_bits(extra: Option<&[u8]>) -> Option<u16> {
    let data = extra?;
    let mut pos = 0usize;
    while pos + 4 <= data.len() {
        let header_id = u16::from_le_bytes([data[pos], data[pos + 1]]);
        let data_len = u16::from_le_bytes([data[pos + 2], data[pos + 3]]) as usize;
        pos += 4;
        if pos + data_len > data.len() {
            break;
        }
        if header_id == 0x9901 && data_len >= 7 {
            // Byte 4 inside AE-x payload is AES encryption strength: 1=128, 2=192, 3=256
            return match data[pos + 4] {
                1 => Some(128),
                2 => Some(192),
                3 => Some(256),
                _ => None,
            };
        }
        pos += data_len;
    }
    None
}

pub(crate) fn file_mtime_zip(path: &Path) -> Option<DateTime> {
    let modified = fs::metadata(to_windows_long_path(path))
        .ok()?
        .modified()
        .ok()?;
    let dt_utc: chrono::DateTime<chrono::Utc> = modified.into();
    let y = dt_utc.year().clamp(1980, 2107) as u16;
    DateTime::from_date_and_time(
        y,
        dt_utc.month() as u8,
        dt_utc.day() as u8,
        dt_utc.hour() as u8,
        dt_utc.minute() as u8,
        dt_utc.second() as u8,
    )
    .ok()
}

pub(crate) fn map_zip_err(err: ZipError) -> CoreError {
    match err {
        ZipError::InvalidPassword => CoreError::WrongPassword,
        ZipError::Io(e) => CoreError::Io(e),
        ZipError::InvalidArchive(msg) => CoreError::CorruptedArchive(msg.to_string()),
        ZipError::UnsupportedArchive(msg) => CoreError::UnsupportedFormat(msg.to_string()),
        other => CoreError::Other(other.to_string()),
    }
}

fn dos_datetime_to_unix(dt: DateTime) -> Option<i64> {
    let naive =
        chrono::NaiveDate::from_ymd_opt(dt.year() as i32, dt.month() as u32, dt.day() as u32)?
            .and_hms_opt(dt.hour() as u32, dt.minute() as u32, dt.second() as u32)?;
    Some(naive.and_utc().timestamp())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_progress(
    sink: &dyn ProgressSink,
    task_id: &str,
    phase: &str,
    current_file: &str,
    files_done: u64,
    files_total: u64,
    bytes_done: u64,
    bytes_total: u64,
    started: Instant,
) {
    let elapsed = started.elapsed().as_secs_f64().max(0.001);
    let speed_bps = (bytes_done as f64 / elapsed) as u64;
    let percent = if bytes_total > 0 {
        ((bytes_done as f64 / bytes_total as f64) * 100.0).clamp(0.0, 100.0) as f32
    } else if files_total > 0 {
        ((files_done as f64 / files_total as f64) * 100.0).clamp(0.0, 100.0) as f32
    } else {
        100.0
    };
    let eta_seconds = if speed_bps > 0 && bytes_total > bytes_done {
        Some((bytes_total - bytes_done) / speed_bps)
    } else {
        None
    };

    sink.on_progress(ProgressEvent {
        task_id: task_id.to_string(),
        phase: phase.to_string(),
        current_file: current_file.to_string(),
        files_done,
        files_total,
        bytes_done,
        bytes_total,
        speed_bps,
        eta_seconds,
        percent,
    });
}
