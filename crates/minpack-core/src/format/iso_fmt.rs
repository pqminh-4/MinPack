use crate::error::{CoreError, CoreResult};
use crate::format::rar_fmt::{BoundedVecWriter, GuardedWriter};
use crate::format::split::BackingSource;
use crate::format::zip_fmt::emit_progress;
use crate::format::{ArchiveDriver, ArchiveFormat, PartialFileGuard, RawEntry};
use crate::progress::{CancelToken, ExtractOptions, ExtractReport, ProgressSink, VerifyReport};
use crate::security::{
    ZipBombGuard, is_os_junk_entry, open_output_file_atomic, plan_smart_extract, safe_join,
    safe_join_file, to_windows_long_path,
};
use isomage::{TreeNode, cat_node, detect_and_parse_filesystem};
use rayon::prelude::*;
use std::fs;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

const MAX_ISO_DIR_DEPTH: usize = 128;

#[derive(Debug, Clone)]
struct IsoEntryLoc {
    /// Only file entries hold a shallow `TreeNode` (with `children: Vec::new()`);
    /// directories store `None` to avoid O(depth * N) subtree deep-cloning.
    node: Option<TreeNode>,
    name: String,
}

pub struct IsoDriver {
    source: BackingSource,
    archive_size: u64,
    entries: Vec<RawEntry>,
    locs: Vec<IsoEntryLoc>,
}

impl IsoDriver {
    pub fn open(path: &Path) -> CoreResult<Self> {
        Self::open_source(BackingSource::from_path(path)?)
    }

    pub fn open_source(source: BackingSource) -> CoreResult<Self> {
        let mut file = source.open_stream()?;
        let archive_size = source.total_len();
        let fname = source
            .display_path()
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "disc.iso".to_string());

        let root = detect_and_parse_filesystem(&mut file, &fname)
            .map_err(|e| CoreError::CorruptedArchive(format!("ISO/UDF parse failed: {e}")))?;

        let mut entries = Vec::new();
        let mut locs = Vec::new();
        flatten_iso_tree(&root, "", 0, &mut entries, &mut locs)?;

        Ok(Self {
            source,
            archive_size,
            entries,
            locs,
        })
    }
}

fn flatten_iso_tree(
    node: &TreeNode,
    parent_prefix: &str,
    depth: usize,
    entries: &mut Vec<RawEntry>,
    locs: &mut Vec<IsoEntryLoc>,
) -> CoreResult<()> {
    if depth > MAX_ISO_DIR_DEPTH {
        return Err(CoreError::CorruptedArchive(
            "ISO directory nesting exceeds safety depth limit".to_string(),
        ));
    }
    for child in &node.children {
        let clean_name = child.name.trim_matches('/');
        if clean_name.is_empty() {
            continue;
        }
        let full_path = if parent_prefix.is_empty() {
            clean_name.to_string()
        } else {
            format!("{parent_prefix}/{clean_name}")
        };
        let id = entries.len() as u32;
        entries.push(RawEntry {
            id,
            raw_path_bytes: full_path.as_bytes().to_vec(),
            is_utf8_flagged: true,
            is_dir: child.is_directory,
            is_symlink: false,
            uncompressed_size: if child.is_directory { 0 } else { child.size },
            compressed_size: if child.is_directory { 0 } else { child.size },
            modified_ts: None,
            crc32: None,
            encrypted: false,
            compression_method: "ISO 9660 / UDF".to_string(),
        });
        let stored_node = if child.is_directory {
            None
        } else {
            let mut shallow = child.clone();
            shallow.children.clear();
            Some(shallow)
        };
        locs.push(IsoEntryLoc {
            node: stored_node,
            name: clean_name.to_string(),
        });
        if child.is_directory {
            flatten_iso_tree(child, &full_path, depth + 1, entries, locs)?;
        }
    }
    Ok(())
}

impl ArchiveDriver for IsoDriver {
    fn format(&self) -> ArchiveFormat {
        ArchiveFormat::Iso
    }

    fn archive_path(&self) -> &Path {
        self.source.display_path()
    }

    fn entries(&self) -> &[RawEntry] {
        &self.entries
    }

    fn read_entry_bytes(
        &self,
        entry_id: u32,
        _password: Option<&[u8]>,
        max_bytes: usize,
    ) -> CoreResult<Vec<u8>> {
        let meta = self
            .entries
            .get(entry_id as usize)
            .ok_or(CoreError::EntryNotFound(entry_id))?;
        if meta.uncompressed_size > max_bytes as u64 {
            return Err(CoreError::PreviewTooLarge {
                size: meta.uncompressed_size,
                limit: max_bytes,
            });
        }
        let loc = self
            .locs
            .get(entry_id as usize)
            .ok_or(CoreError::EntryNotFound(entry_id))?;
        let node = loc
            .node
            .as_ref()
            .ok_or(CoreError::EntryNotFound(entry_id))?;

        let mut file = self.source.open_stream()?;
        let mut sink = BoundedVecWriter {
            buf: Vec::with_capacity((meta.uncompressed_size as usize).min(max_bytes)),
            max_bytes,
            overflowed: false,
        };
        let res = cat_node(&mut file, node, &mut sink);
        if sink.overflowed {
            return Err(CoreError::PreviewTooLarge {
                size: meta.uncompressed_size,
                limit: max_bytes,
            });
        }
        res.map_err(|e| CoreError::CorruptedArchive(e.to_string()))?;
        Ok(sink.buf)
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
            let Some(raw) = self.entries.get(eid as usize) else {
                continue;
            };
            let Some(dec_path) = decoded_paths.get(eid as usize) else {
                continue;
            };
            if opts.strip_os_junk && is_os_junk_entry(dec_path) {
                continue;
            }
            if raw.is_dir {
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
                bytes_total = bytes_total.saturating_add(raw.uncompressed_size);
                file_jobs.push((eid, dec_path.as_str(), raw.uncompressed_size));
            }
        }

        let files_total = file_jobs.len() as u64;
        let files_done = AtomicU64::new(0);
        let bytes_done = AtomicU64::new(0);
        let skipped = AtomicU64::new(0);
        let bomb_guard = ZipBombGuard::new(self.archive_size, opts.allow_high_ratio);

        let threads = opts.threads.clamp(1, 16);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .map_err(|e| CoreError::Other(e.to_string()))?;

        let source = self.source.clone();
        let effective_dest = plan.effective_dest.clone();
        let overwrite = opts.overwrite;
        let flat = opts.flat_extract;

        pool.install(|| -> CoreResult<()> {
            file_jobs.par_iter().try_for_each_init(
                || source.open_stream(),
                |file_res, &(eid, dec_path, raw_sz)| -> CoreResult<()> {
                    if cancel.is_cancelled() {
                        return Err(CoreError::Cancelled);
                    }
                    let iso_file = match file_res {
                        Ok(f) => f,
                        Err(e) => return Err(CoreError::Other(e.to_string())),
                    };
                    let loc = &self.locs[eid as usize];
                    let Some(node) = loc.node.as_ref() else {
                        return Ok(());
                    };
                    let target = safe_join_file(&effective_dest, dec_path, flat)?;
                    let Some((out_file, final_path)) = open_output_file_atomic(&target, overwrite)?
                    else {
                        skipped.fetch_add(1, Ordering::Relaxed);
                        let df = files_done.fetch_add(1, Ordering::Relaxed) + 1;
                        let db = bytes_done.fetch_add(raw_sz, Ordering::Relaxed) + raw_sz;
                        emit_progress(
                            progress,
                            task_id,
                            "extracting",
                            dec_path,
                            df,
                            files_total,
                            db,
                            bytes_total,
                            started,
                        );
                        return Ok(());
                    };

                    let mut guard = PartialFileGuard::new(final_path);
                    let mut out = BufWriter::with_capacity(256 * 1024, out_file);
                    if let (Some(offset), Some(length)) = (node.file_location, node.file_length) {
                        iso_file.seek(SeekFrom::Start(offset))?;
                        let mut remaining = length;
                        let mut buf = [0u8; 64 * 1024];
                        while remaining > 0 {
                            if cancel.is_cancelled() {
                                return Err(CoreError::Cancelled);
                            }
                            let chunk = (remaining as usize).min(buf.len());
                            iso_file.read_exact(&mut buf[..chunk])?;
                            bomb_guard.record(chunk as u64)?;
                            out.write_all(&buf[..chunk])?;
                            remaining -= chunk as u64;
                            bytes_done.fetch_add(chunk as u64, Ordering::Relaxed);
                        }
                    } else {
                        let mut guarded = GuardedWriter {
                            inner: &mut out,
                            guard: &bomb_guard,
                            cancel,
                            written: 0,
                            err: None,
                        };
                        let res = cat_node(iso_file, node, &mut guarded);
                        if let Some(err) = guarded.err.take() {
                            return Err(err);
                        }
                        res.map_err(|e| CoreError::CorruptedArchive(e.to_string()))?;
                        bytes_done.fetch_add(guarded.written, Ordering::Relaxed);
                    }
                    out.flush()?;
                    drop(out);
                    guard.defuse();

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
            files_extracted: files_done
                .load(Ordering::Relaxed)
                .saturating_sub(final_skipped),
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
        let mut iso_file = self.source.open_stream()?;
        let file_len = self.archive_size;

        let mut files_checked = 0u64;
        let mut bytes_checked = 0u64;
        let mut failures = Vec::new();
        let files_total = self.entries.iter().filter(|e| !e.is_dir).count() as u64;
        let bytes_total: u64 = self
            .entries
            .iter()
            .filter(|e| !e.is_dir)
            .map(|e| e.uncompressed_size)
            .sum();

        let mut buf = [0u8; 64 * 1024];
        for (idx, entry) in self.entries.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            if entry.is_dir {
                continue;
            }
            let loc = &self.locs[idx];
            if let Some(node) = loc.node.as_ref() {
                if let (Some(offset), Some(length)) = (node.file_location, node.file_length) {
                    if offset.checked_add(length).is_none_or(|end| end > file_len) {
                        failures.push(format!(
                            "{}: extent out of bounds ({offset}+{length} > {file_len})",
                            loc.name
                        ));
                    } else if let Err(e) = iso_file.seek(SeekFrom::Start(offset)) {
                        failures.push(format!("{}: seek error ({e})", loc.name));
                    } else {
                        let mut remaining = length;
                        let mut ok = true;
                        while remaining > 0 {
                            if cancel.is_cancelled() {
                                return Err(CoreError::Cancelled);
                            }
                            let chunk = (remaining as usize).min(buf.len());
                            match iso_file.read_exact(&mut buf[..chunk]) {
                                Ok(()) => {
                                    remaining -= chunk as u64;
                                    bytes_checked += chunk as u64;
                                }
                                Err(e) => {
                                    failures.push(format!("{}: read error ({e})", loc.name));
                                    ok = false;
                                    break;
                                }
                            }
                        }
                        let _ = ok;
                    }
                } else {
                    let mut sink = IsoVerifySink {
                        cancel,
                        written: 0,
                        cancelled: false,
                    };
                    match cat_node(&mut iso_file, node, &mut sink) {
                        Ok(()) => bytes_checked += sink.written,
                        Err(e) => {
                            if sink.cancelled || cancel.is_cancelled() {
                                return Err(CoreError::Cancelled);
                            }
                            failures.push(format!("{}: stream read error ({e})", loc.name));
                        }
                    }
                }
            }

            files_checked += 1;
            emit_progress(
                progress,
                task_id,
                "verifying",
                &loc.name,
                files_checked,
                files_total,
                bytes_checked,
                bytes_total,
                started,
            );
        }

        Ok(VerifyReport {
            ok: failures.is_empty(),
            files_checked,
            bytes_checked,
            failures,
            elapsed_ms: started.elapsed().as_millis() as u64,
            chunks_verified: 0,
            chunks_total: 0,
        })
    }
}

struct IsoVerifySink<'a> {
    cancel: &'a CancelToken,
    written: u64,
    cancelled: bool,
}

impl Write for IsoVerifySink<'_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.cancel.is_cancelled() {
            self.cancelled = true;
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
        }
        self.written += data.len() as u64;
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
