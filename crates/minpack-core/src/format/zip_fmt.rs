use crate::error::{CoreError, CoreResult};
use crate::format::{ArchiveDriver, ArchiveFormat, RawEntry, SourceFileItem, collect_input_files};
use crate::progress::{
    CancelToken, CompressOptions, CompressReport, CreateFormat, ExtractOptions, ExtractReport,
    ProgressEvent, ProgressSink, VerifyReport,
};
use crate::security::{
    ZipBombGuard, is_os_junk_entry, plan_smart_extract, resolve_overwrite_path, safe_join,
    to_windows_long_path,
};
use rayon::prelude::*;
use std::fs::{self, File};
use std::io::{BufWriter, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use zip::result::ZipError;
use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, DateTime, ZipArchive, ZipWriter};

const ZIP_UTF8_FLAG_BIT: u16 = 0x0800;
const PARALLEL_IN_MEM_LIMIT: u64 = 32 * 1024 * 1024; // 32 MiB per-file parallel worker cap

pub struct ZipDriver {
    path: PathBuf,
    archive_size: u64,
    entries: Vec<RawEntry>,
    has_aes: bool,
    has_zipcrypto: bool,
}

impl ZipDriver {
    pub fn open(path: &Path) -> CoreResult<Self> {
        let long_path = to_windows_long_path(path);
        let file = File::open(&long_path)?;
        let archive_size = file.metadata().map(|m| m.len()).unwrap_or(0);
        let mut archive = ZipArchive::new(file).map_err(map_zip_err)?;

        let mut entries = Vec::with_capacity(archive.len());
        let mut has_aes = false;
        let mut has_zipcrypto = false;

        for i in 0..archive.len() {
            let f = archive.by_index_raw(i).map_err(map_zip_err)?;
            let is_utf8 = (f.flags().as_u16() & ZIP_UTF8_FLAG_BIT) != 0;
            let encrypted = f.encrypted();
            let comp = f.compression();
            if encrypted {
                if comp == CompressionMethod::Aes {
                    has_aes = true;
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
            path: path.to_path_buf(),
            archive_size,
            entries,
            has_aes,
            has_zipcrypto,
        })
    }
}

impl ArchiveDriver for ZipDriver {
    fn format(&self) -> ArchiveFormat {
        ArchiveFormat::Zip
    }

    fn archive_path(&self) -> &Path {
        &self.path
    }

    fn entries(&self) -> &[RawEntry] {
        &self.entries
    }

    fn encryption_summary(&self) -> Option<String> {
        if self.has_aes {
            Some("WinZip AES-256".to_string())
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

        let file = File::open(to_windows_long_path(&self.path))?;
        let mut archive = ZipArchive::new(file).map_err(map_zip_err)?;
        let mut zf = open_zip_entry(&mut archive, entry_id as usize, entry.encrypted, password)?;

        let mut buf = Vec::with_capacity((entry.uncompressed_size as usize).min(max_bytes));
        let mut limited = zf.by_ref().take(max_bytes as u64 + 1);
        limited.read_to_end(&mut buf)?;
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
            &self.path,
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
                // Skip symlinks for safe extraction
                continue;
            }
            if raw.is_dir {
                dir_entries.push(dec_path.as_str());
            } else {
                bytes_total = bytes_total.saturating_add(raw.uncompressed_size);
                file_entries.push((eid, dec_path.as_str(), raw.encrypted));
            }
        }

        // Create directories first sequentially to avoid race conditions
        let mut dirs_created = 0u64;
        for d in &dir_entries {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let target = safe_join(&plan.effective_dest, d)?;
            fs::create_dir_all(&target)?;
            dirs_created += 1;
        }
        // Also pre-create parent dirs for all files
        for (_, p, _) in &file_entries {
            let target = safe_join(&plan.effective_dest, p)?;
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
        }

        let files_total = file_entries.len() as u64;
        let files_done = AtomicU64::new(0);
        let bytes_done = AtomicU64::new(0);
        let skipped = AtomicU64::new(0);
        let bomb_guard = ZipBombGuard::new(self.archive_size, opts.allow_high_ratio);

        let pw_bytes: Option<Vec<u8>> = opts.password.as_ref().map(|p| p.as_bytes().to_vec());
        let threads = opts.threads.clamp(1, 32);

        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .map_err(|e| CoreError::Other(e.to_string()))?;

        let long_archive_path = to_windows_long_path(&self.path);
        let effective_dest = plan.effective_dest.clone();
        let overwrite = opts.overwrite;

        pool.install(|| -> CoreResult<()> {
            file_entries.par_iter().try_for_each_init(
                || -> CoreResult<ZipArchive<File>> {
                    let f = File::open(&long_archive_path)?;
                    ZipArchive::new(f).map_err(map_zip_err)
                },
                |archive_res, &(eid, dec_path, encrypted)| -> CoreResult<()> {
                    if cancel.is_cancelled() {
                        return Err(CoreError::Cancelled);
                    }
                    let archive = match archive_res {
                        Ok(a) => a,
                        Err(e) => return Err(CoreError::Other(e.to_string())),
                    };

                    let target = safe_join(&effective_dest, dec_path)?;
                    let Some(final_path) = resolve_overwrite_path(&target, overwrite)? else {
                        skipped.fetch_add(1, Ordering::Relaxed);
                        files_done.fetch_add(1, Ordering::Relaxed);
                        return Ok(());
                    };

                    let mut zf = open_zip_entry(
                        archive,
                        eid as usize,
                        encrypted,
                        pw_bytes.as_deref(),
                    )?;

                    let mut out = BufWriter::with_capacity(256 * 1024, File::create(&final_path)?);
                    let mut buf = [0u8; 64 * 1024];
                    loop {
                        if cancel.is_cancelled() {
                            drop(out);
                            let _ = fs::remove_file(&final_path);
                            return Err(CoreError::Cancelled);
                        }
                        let n = zf.read(&mut buf)?;
                        if n == 0 {
                            break;
                        }
                        bomb_guard.record(n as u64)?;
                        out.write_all(&buf[..n])?;
                        bytes_done.fetch_add(n as u64, Ordering::Relaxed);
                    }
                    out.flush()?;

                    let done_f = files_done.fetch_add(1, Ordering::Relaxed) + 1;
                    let done_b = bytes_done.load(Ordering::Relaxed);
                    emit_progress(
                        progress,
                        task_id,
                        "extracting",
                        dec_path,
                        done_f,
                        files_total,
                        done_b,
                        bytes_total,
                        started,
                    );
                    Ok(())
                },
            )
        })?;

        let final_bytes = bytes_done.load(Ordering::Relaxed);
        let final_skipped = skipped.load(Ordering::Relaxed);
        let final_files = files_done.load(Ordering::Relaxed).saturating_sub(final_skipped);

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
        let long_path = to_windows_long_path(&self.path);
        let pw_vec = password.map(|p| p.to_vec());

        file_entries.par_iter().try_for_each_init(
            || -> CoreResult<ZipArchive<File>> {
                let f = File::open(&long_path)?;
                ZipArchive::new(f).map_err(map_zip_err)
            },
            |archive_res, entry| -> CoreResult<()> {
                if cancel.is_cancelled() {
                    return Err(CoreError::Cancelled);
                }
                let archive = match archive_res {
                    Ok(a) => a,
                    Err(e) => return Err(CoreError::Other(e.to_string())),
                };
                match open_zip_entry(archive, entry.id as usize, entry.encrypted, pw_vec.as_deref())
                {
                    Ok(mut zf) => {
                        let mut sink = std::io::sink();
                        match std::io::copy(&mut zf, &mut sink) {
                            Ok(n) => {
                                bytes_done.fetch_add(n, Ordering::Relaxed);
                            }
                            Err(e) => {
                                failures.lock().push(format!(
                                    "Entry #{}: CRC/stream error ({e})",
                                    entry.id
                                ));
                            }
                        }
                    }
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

/// Multi-core ZIP archive creator:
/// Files <= 32 MiB are compressed in parallel across Rayon worker threads into mini in-memory ZIPs
/// and stitched losslessly via `raw_copy_file` with zero double-compression!
pub fn create_zip_archive(
    inputs: &[PathBuf],
    output_path: &Path,
    opts: &CompressOptions,
    task_id: &str,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> CoreResult<CompressReport> {
    let started = Instant::now();
    let items = collect_input_files(inputs, opts.skip_os_junk)?;
    let files_total = items.iter().filter(|i| !i.is_dir).count() as u64;
    let input_bytes: u64 = items.iter().map(|i| i.size).sum();

    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(to_windows_long_path(parent))?;
        }
    }

    let method = match opts.format {
        CreateFormat::ZipZstd => CompressionMethod::Zstd,
        _ => CompressionMethod::Deflated,
    };
    let zip_level = opts.level.clamp(1, 9) as i64;

    fn build_file_opts<'a>(
        method: CompressionMethod,
        zip_level: i64,
        pw: Option<&'a str>,
    ) -> zip::write::FileOptions<'a, 'a, ()> {
        let mut o = zip::write::FileOptions::default()
            .compression_method(method)
            .compression_level(Some(zip_level))
            .large_file(false);
        if let Some(p) = pw {
            if !p.is_empty() {
                o = o.with_aes_encryption(AesMode::Aes256, p);
            }
        }
        o
    }

    let out_file = File::create(to_windows_long_path(output_path))?;
    let mut writer = ZipWriter::new(BufWriter::with_capacity(512 * 1024, out_file));

    // Separate directories, parallelizable files, and huge streaming files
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

    let dir_opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for d in dirs {
        writer
            .add_directory(&d.archive_rel_path, dir_opts)
            .map_err(map_zip_err)?;
    }

    let files_done = AtomicU64::new(0);
    let bytes_done = AtomicU64::new(0);
    let pw_opt = opts.password.as_ref().map(|p| p.as_str().to_string());

    // Process parallel files in bounded batches (so peak RAM stays modest even for 50,000 files!)
    let threads = opts.threads.clamp(1, 32);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .map_err(|e| CoreError::Other(e.to_string()))?;

    let batch_size = (threads * 4).max(16);
    for chunk in parallel_files.chunks(batch_size) {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        let compressed_batch: CoreResult<Vec<(String, u64, Vec<u8>)>> = pool.install(|| {
            chunk
                .par_iter()
                .map(|item| -> CoreResult<(String, u64, Vec<u8>)> {
                    if cancel.is_cancelled() {
                        return Err(CoreError::Cancelled);
                    }
                    let mut buf_cursor = Cursor::new(Vec::with_capacity((item.size as usize).min(256 * 1024) + 128));
                    {
                        let mut mini = ZipWriter::new(&mut buf_cursor);
                        let fo = build_file_opts(method, zip_level, pw_opt.as_deref());
                        mini.start_file(&item.archive_rel_path, fo)
                            .map_err(map_zip_err)?;
                        let mut src = File::open(to_windows_long_path(&item.disk_path))?;
                        std::io::copy(&mut src, &mut mini)?;
                        mini.finish().map_err(map_zip_err)?;
                    }
                    Ok((item.archive_rel_path.clone(), item.size, buf_cursor.into_inner()))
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

    // Stream large files (>32 MiB) directly to keep RAM footprint bounded
    for item in large_files {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        let fo = build_file_opts(method, zip_level, pw_opt.as_deref()).large_file(item.size > 3_500_000_000);
        writer
            .start_file(&item.archive_rel_path, fo)
            .map_err(map_zip_err)?;
        let mut src = File::open(to_windows_long_path(&item.disk_path))?;
        let mut buf = [0u8; 256 * 1024];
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
        files_done.fetch_add(1, Ordering::Relaxed);
    }

    writer.finish().map_err(map_zip_err)?;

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
        files_archived: files_done.load(Ordering::Relaxed),
        input_bytes,
        output_bytes,
        ratio_percent,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

/// Permanently fixes broken Vietnamese/CJK filenames in a `.zip` archive without re-compressing
/// any file payload (copies raw compressed streams verbatim with clean UTF-8 NFC headers!).
pub fn rewrite_zip_utf8(
    source_zip: &Path,
    repaired_paths: &[String],
    output_zip: &Path,
) -> CoreResult<u64> {
    let src_file = File::open(to_windows_long_path(source_zip))?;
    let mut reader = ZipArchive::new(src_file).map_err(map_zip_err)?;

    let out_file = File::create(to_windows_long_path(output_zip))?;
    let mut writer = ZipWriter::new(BufWriter::with_capacity(512 * 1024, out_file));

    let count = reader.len();
    for i in 0..count {
        let entry = reader.by_index_raw(i).map_err(map_zip_err)?;
        let new_name = repaired_paths
            .get(i)
            .cloned()
            .unwrap_or_else(|| String::from_utf8_lossy(entry.name_raw()).into_owned());
        writer
            .raw_copy_file_rename(entry, new_name)
            .map_err(map_zip_err)?;
    }
    writer.finish().map_err(map_zip_err)?;
    Ok(count as u64)
}

fn open_zip_entry<'a>(
    archive: &'a mut ZipArchive<File>,
    idx: usize,
    encrypted: bool,
    password: Option<&[u8]>,
) -> CoreResult<zip::read::ZipFile<'a, File>> {
    if encrypted {
        let pw = password.ok_or(CoreError::PasswordRequired {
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

fn map_zip_err(err: ZipError) -> CoreError {
    match err {
        ZipError::InvalidPassword => CoreError::WrongPassword,
        ZipError::Io(e) => CoreError::Io(e),
        ZipError::InvalidArchive(msg) => CoreError::CorruptedArchive(msg.to_string()),
        ZipError::UnsupportedArchive(msg) => CoreError::UnsupportedFormat(msg.to_string()),
        other => CoreError::Other(other.to_string()),
    }
}

fn dos_datetime_to_unix(dt: DateTime) -> Option<i64> {
    let naive = chrono::NaiveDate::from_ymd_opt(
        dt.year() as i32,
        dt.month() as u32,
        dt.day() as u32,
    )?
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
