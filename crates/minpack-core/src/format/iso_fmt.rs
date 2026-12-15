use crate::error::{CoreError, CoreResult};
use crate::format::zip_fmt::emit_progress;
use crate::format::{ArchiveDriver, ArchiveFormat, RawEntry};
use crate::progress::{CancelToken, ExtractOptions, ExtractReport, ProgressSink, VerifyReport};
use crate::security::{
    is_os_junk_entry, plan_smart_extract, resolve_overwrite_path, safe_join, to_windows_long_path,
};
use isomage::{TreeNode, cat_node, detect_and_parse_filesystem};
use rayon::prelude::*;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

#[derive(Debug, Clone)]
struct IsoEntryLoc {
    node: TreeNode,
}

pub struct IsoDriver {
    path: PathBuf,
    entries: Vec<RawEntry>,
    locs: Vec<IsoEntryLoc>,
}

impl IsoDriver {
    pub fn open(path: &Path) -> CoreResult<Self> {
        let long_path = to_windows_long_path(path);
        let mut file = File::open(&long_path)?;
        let fname = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "disc.iso".to_string());

        let root = detect_and_parse_filesystem(&mut file, &fname)
            .map_err(|e| CoreError::CorruptedArchive(format!("ISO/UDF parse failed: {e}")))?;

        let mut entries = Vec::new();
        let mut locs = Vec::new();
        flatten_iso_tree(&root, "", &mut entries, &mut locs);

        Ok(Self {
            path: path.to_path_buf(),
            entries,
            locs,
        })
    }
}

fn flatten_iso_tree(
    node: &TreeNode,
    parent_prefix: &str,
    entries: &mut Vec<RawEntry>,
    locs: &mut Vec<IsoEntryLoc>,
) {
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
            uncompressed_size: child.size,
            compressed_size: child.size,
            modified_ts: None,
            crc32: None,
            encrypted: false,
            compression_method: "ISO 9660 / UDF".to_string(),
        });
        locs.push(IsoEntryLoc {
            node: child.clone(),
        });
        if child.is_directory {
            flatten_iso_tree(child, &full_path, entries, locs);
        }
    }
}

impl ArchiveDriver for IsoDriver {
    fn format(&self) -> ArchiveFormat {
        ArchiveFormat::Iso
    }

    fn archive_path(&self) -> &Path {
        &self.path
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

        let mut file = File::open(to_windows_long_path(&self.path))?;
        let mut out = Vec::with_capacity((meta.uncompressed_size as usize).min(max_bytes));
        cat_node(&mut file, &loc.node, &mut out)
            .map_err(|e| CoreError::CorruptedArchive(e.to_string()))?;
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
                let target = safe_join(&plan.effective_dest, dec_path)?;
                fs::create_dir_all(&target)?;
                dirs_created += 1;
            } else {
                let target = safe_join(&plan.effective_dest, dec_path)?;
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                bytes_total = bytes_total.saturating_add(raw.uncompressed_size);
                file_jobs.push((eid, dec_path.as_str()));
            }
        }

        let files_total = file_jobs.len() as u64;
        let files_done = AtomicU64::new(0);
        let bytes_done = AtomicU64::new(0);
        let skipped = AtomicU64::new(0);

        let threads = opts.threads.clamp(1, 16);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .map_err(|e| CoreError::Other(e.to_string()))?;

        let long_iso_path = to_windows_long_path(&self.path);
        let effective_dest = plan.effective_dest.clone();
        let overwrite = opts.overwrite;

        // Multi-core sector extraction: each Rayon thread owns its own ISO File handle!
        pool.install(|| -> CoreResult<()> {
            file_jobs.par_iter().try_for_each_init(
                || File::open(&long_iso_path),
                |file_res, &(eid, dec_path)| -> CoreResult<()> {
                    if cancel.is_cancelled() {
                        return Err(CoreError::Cancelled);
                    }
                    let iso_file = match file_res {
                        Ok(f) => f,
                        Err(e) => return Err(CoreError::Other(e.to_string())),
                    };
                    let loc = &self.locs[eid as usize];
                    let target = safe_join(&effective_dest, dec_path)?;
                    let Some(final_path) = resolve_overwrite_path(&target, overwrite)? else {
                        skipped.fetch_add(1, Ordering::Relaxed);
                        files_done.fetch_add(1, Ordering::Relaxed);
                        return Ok(());
                    };

                    let mut out = BufWriter::with_capacity(256 * 1024, File::create(&final_path)?);
                    if let (Some(offset), Some(length)) =
                        (loc.node.file_location, loc.node.file_length)
                    {
                        iso_file.seek(SeekFrom::Start(offset))?;
                        let mut remaining = length;
                        let mut buf = [0u8; 64 * 1024];
                        while remaining > 0 {
                            if cancel.is_cancelled() {
                                drop(out);
                                let _ = fs::remove_file(&final_path);
                                return Err(CoreError::Cancelled);
                            }
                            let chunk = (remaining as usize).min(buf.len());
                            iso_file.read_exact(&mut buf[..chunk])?;
                            out.write_all(&buf[..chunk])?;
                            remaining -= chunk as u64;
                            bytes_done.fetch_add(chunk as u64, Ordering::Relaxed);
                        }
                    } else {
                        cat_node(iso_file, &loc.node, &mut out)
                            .map_err(|e| CoreError::CorruptedArchive(e.to_string()))?;
                        bytes_done.fetch_add(loc.node.size, Ordering::Relaxed);
                    }
                    out.flush()?;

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
        let file_len = fs::metadata(to_windows_long_path(&self.path))
            .map(|m| m.len())
            .unwrap_or(0);
        let mut files_checked = 0u64;
        let mut bytes_checked = 0u64;
        let mut failures = Vec::new();
        let files_total = self.entries.iter().filter(|e| !e.is_dir).count() as u64;
        let bytes_total: u64 = self.entries.iter().map(|e| e.uncompressed_size).sum();

        for (idx, entry) in self.entries.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            if entry.is_dir {
                continue;
            }
            let loc = &self.locs[idx];
            if let (Some(offset), Some(length)) = (loc.node.file_location, loc.node.file_length) {
                if offset.saturating_add(length) > file_len {
                    failures.push(format!(
                        "{}: extent out of bounds ({offset}+{length} > {file_len})",
                        loc.node.name
                    ));
                } else {
                    bytes_checked += length;
                }
            }
            files_checked += 1;
            emit_progress(
                progress,
                task_id,
                "verifying",
                &loc.node.name,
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
        })
    }
}
