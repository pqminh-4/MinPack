use crate::format::RawEntry;
use crate::security::is_os_junk_entry;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VfsItem {
    pub node_id: u32,
    /// Original entry ID inside archive driver (`None` for synthesized parent directories).
    pub entry_id: Option<u32>,
    pub name: String,
    pub path: String,
    pub parent_path: String,
    pub is_dir: bool,
    pub size: u64,
    pub compressed_size: u64,
    pub modified_ts: Option<i64>,
    pub crc32: Option<u32>,
    pub encrypted: bool,
    pub method: String,
    pub extension: String,
    pub child_count: u32,
    pub is_junk: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileCategory {
    ArchivesAndIso,
    Vault,
    DocumentsAndPdf,
    ImagesAndVector,
    SourceCode,
    Other,
}

impl FileCategory {
    pub fn classify(ext: &str, encrypted: bool) -> Self {
        if ext == "mpk" {
            return Self::Vault;
        }
        match ext {
            "zip" | "7z" | "rar" | "tar" | "zst" | "gz" | "tgz" | "xz" | "txz" | "bz2" | "iso"
            | "udf" | "cab" | "jar" | "apk" | "msi" | "exe" | "dll" => Self::ArchivesAndIso,
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "rtf" | "txt"
            | "md" | "markdown" | "csv" | "epub" => Self::DocumentsAndPdf,
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico" | "tif" | "tiff"
            | "avif" | "tga" | "qoi" | "psd" | "fig" | "exr" | "raw" | "heic" => {
                Self::ImagesAndVector
            }
            "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "py" | "go" | "c" | "h"
            | "cpp" | "hpp" | "cs" | "java" | "kt" | "swift" | "rb" | "php" | "html" | "css"
            | "scss" | "json" | "toml" | "yaml" | "yml" | "xml" | "sql" | "sh" | "ps1" | "bat"
            | "zig" | "lua" | "wgsl" | "glsl" => Self::SourceCode,
            _ if encrypted => Self::Vault,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryStat {
    pub category: FileCategory,
    pub file_count: u64,
    pub uncompressed_bytes: u64,
    pub compressed_bytes: u64,
    pub share_percent: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreemapNode {
    pub label: String,
    pub path: String,
    pub is_dir: bool,
    pub file_count: u64,
    pub uncompressed_bytes: u64,
    pub compressed_bytes: u64,
    pub savings_percent: f32,
    pub share_percent: f32,
    pub category: FileCategory,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveSummary {
    pub total_files: u64,
    pub total_dirs: u64,
    pub total_uncompressed: u64,
    pub total_compressed: u64,
    pub ratio_percent: f32,
    pub has_encrypted_entries: bool,
    pub junk_entries: u64,
}

/// Arena-indexed in-memory virtual filesystem supporting 500,000+ entries with O(1) folder lookup.
#[derive(Debug, Clone)]
pub struct VfsTree {
    pub nodes: Vec<VfsItem>,
    path_to_node: HashMap<String, u32>,
    children_by_parent: HashMap<String, Vec<u32>>,
    pub summary: ArchiveSummary,
}

impl VfsTree {
    pub fn build(raw_entries: &[RawEntry], decoded_paths: &[String]) -> Self {
        let mut nodes: Vec<VfsItem> = Vec::with_capacity(raw_entries.len() + 16);
        let mut path_to_node: HashMap<String, u32> = HashMap::with_capacity(raw_entries.len() + 16);
        let mut children_by_parent: HashMap<String, Vec<u32>> = HashMap::new();

        let mut total_files = 0u64;
        let mut total_dirs = 0u64;
        let mut total_uncompressed = 0u64;
        let mut total_compressed = 0u64;
        let mut has_encrypted_entries = false;
        let mut junk_entries = 0u64;

        let promote_file_to_dir = |existing_id: u32,
                                   nodes: &mut Vec<VfsItem>,
                                   path_to_node: &HashMap<String, u32>,
                                   total_files: &mut u64,
                                   total_dirs: &mut u64,
                                   total_uncompressed: &mut u64,
                                   total_compressed: &mut u64| {
            let old_size = nodes[existing_id as usize].size;
            let old_comp = nodes[existing_id as usize].compressed_size;
            let parent_path = nodes[existing_id as usize].parent_path.clone();

            let node = &mut nodes[existing_id as usize];
            node.is_dir = true;
            node.entry_id = None;
            node.size = 0;
            node.compressed_size = 0;
            node.extension.clear();

            *total_files = total_files.saturating_sub(1);
            *total_dirs += 1;
            *total_uncompressed = total_uncompressed.saturating_sub(old_size);
            *total_compressed = total_compressed.saturating_sub(old_comp);

            let mut cur_parent = parent_path.as_str();
            while !cur_parent.is_empty() {
                if let Some(&pid) = path_to_node.get(cur_parent) {
                    let pnode = &mut nodes[pid as usize];
                    if pnode.is_dir {
                        pnode.size = pnode.size.saturating_sub(old_size);
                        pnode.compressed_size = pnode.compressed_size.saturating_sub(old_comp);
                        pnode.child_count = pnode.child_count.saturating_sub(1);
                    }
                }
                cur_parent = cur_parent.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
            }
        };

        let ensure_dir = |dir_path: &str,
                          nodes: &mut Vec<VfsItem>,
                          path_to_node: &mut HashMap<String, u32>,
                          children_by_parent: &mut HashMap<String, Vec<u32>>,
                          total_files: &mut u64,
                          total_dirs: &mut u64,
                          total_uncompressed: &mut u64,
                          total_compressed: &mut u64| {
            let trimmed = dir_path.trim_matches('/');
            if trimmed.is_empty() {
                return;
            }
            if let Some(&existing) = path_to_node.get(trimmed)
                && nodes[existing as usize].is_dir
            {
                return;
            }
            // Build missing ancestor chain iteratively
            let mut acc = String::new();
            for part in trimmed.split('/') {
                if part.is_empty() || part == "." {
                    continue;
                }
                let parent = acc.clone();
                if !acc.is_empty() {
                    acc.push('/');
                }
                acc.push_str(part);
                if let Some(&existing) = path_to_node.get(&acc) {
                    if !nodes[existing as usize].is_dir {
                        promote_file_to_dir(
                            existing,
                            nodes,
                            path_to_node,
                            total_files,
                            total_dirs,
                            total_uncompressed,
                            total_compressed,
                        );
                    }
                    continue;
                }
                let nid = nodes.len() as u32;
                let is_junk = is_os_junk_entry(&acc);
                nodes.push(VfsItem {
                    node_id: nid,
                    entry_id: None,
                    name: part.to_string(),
                    path: acc.clone(),
                    parent_path: parent.clone(),
                    is_dir: true,
                    size: 0,
                    compressed_size: 0,
                    modified_ts: None,
                    crc32: None,
                    encrypted: false,
                    method: String::new(),
                    extension: String::new(),
                    child_count: 0,
                    is_junk,
                });
                path_to_node.insert(acc.clone(), nid);
                children_by_parent.entry(parent).or_default().push(nid);
                *total_dirs += 1;
            }
        };

        for (raw, decoded) in raw_entries.iter().zip(decoded_paths.iter()) {
            // Normalize slashes, collapse consecutive `//` and strip leading/embedded `.` segments
            let norm_segments: Vec<&str> = decoded
                .split(['/', '\\'])
                .filter(|s| !s.is_empty() && *s != ".")
                .collect();
            if norm_segments.is_empty() {
                continue;
            }
            let normalized = norm_segments.join("/");
            let trimmed = normalized.as_str();
            let is_junk = is_os_junk_entry(trimmed);
            if is_junk {
                junk_entries += 1;
            }
            if raw.encrypted {
                has_encrypted_entries = true;
            }

            let (parent_path, name) = match trimmed.rsplit_once('/') {
                Some((p, n)) => (p.to_string(), n.to_string()),
                None => (String::new(), trimmed.to_string()),
            };

            if !parent_path.is_empty() {
                ensure_dir(
                    &parent_path,
                    &mut nodes,
                    &mut path_to_node,
                    &mut children_by_parent,
                    &mut total_files,
                    &mut total_dirs,
                    &mut total_uncompressed,
                    &mut total_compressed,
                );
            }

            if raw.is_dir {
                if let Some(&existing_id) = path_to_node.get(trimmed) {
                    if !nodes[existing_id as usize].is_dir {
                        promote_file_to_dir(
                            existing_id,
                            &mut nodes,
                            &path_to_node,
                            &mut total_files,
                            &mut total_dirs,
                            &mut total_uncompressed,
                            &mut total_compressed,
                        );
                    }
                    let node = &mut nodes[existing_id as usize];
                    node.entry_id = Some(raw.id);
                    node.is_dir = true;
                    node.modified_ts = raw.modified_ts;
                    node.crc32 = raw.crc32;
                    node.encrypted = raw.encrypted;
                    node.method = raw.compression_method.clone();
                } else {
                    let nid = nodes.len() as u32;
                    nodes.push(VfsItem {
                        node_id: nid,
                        entry_id: Some(raw.id),
                        name,
                        path: trimmed.to_string(),
                        parent_path: parent_path.clone(),
                        is_dir: true,
                        size: 0,
                        compressed_size: 0,
                        modified_ts: raw.modified_ts,
                        crc32: raw.crc32,
                        encrypted: raw.encrypted,
                        method: raw.compression_method.clone(),
                        extension: String::new(),
                        child_count: 0,
                        is_junk,
                    });
                    path_to_node.insert(trimmed.to_string(), nid);
                    children_by_parent.entry(parent_path).or_default().push(nid);
                    total_dirs += 1;
                }
            } else {
                // Handle duplicate path cleanly: update existing file or never orphan an existing dir
                if let Some(&existing_id) = path_to_node.get(trimmed) {
                    if nodes[existing_id as usize].is_dir {
                        // Never overwrite a directory node in `path_to_node` (would orphan its subtree)
                        continue;
                    }
                    {
                        let old_size = nodes[existing_id as usize].size;
                        let old_comp = nodes[existing_id as usize].compressed_size;
                        let node = &mut nodes[existing_id as usize];
                        node.entry_id = Some(raw.id);
                        node.size = raw.uncompressed_size;
                        node.compressed_size = raw.compressed_size;
                        node.modified_ts = raw.modified_ts;
                        node.crc32 = raw.crc32;
                        node.encrypted = raw.encrypted;
                        node.method = raw.compression_method.clone();

                        total_uncompressed = total_uncompressed
                            .saturating_sub(old_size)
                            .saturating_add(raw.uncompressed_size);
                        total_compressed = total_compressed
                            .saturating_sub(old_comp)
                            .saturating_add(raw.compressed_size);

                        let mut cur_parent = parent_path.as_str();
                        while !cur_parent.is_empty() {
                            if let Some(&pid) = path_to_node.get(cur_parent) {
                                let pnode = &mut nodes[pid as usize];
                                if pnode.is_dir {
                                    pnode.size = pnode
                                        .size
                                        .saturating_sub(old_size)
                                        .saturating_add(raw.uncompressed_size);
                                    pnode.compressed_size = pnode
                                        .compressed_size
                                        .saturating_sub(old_comp)
                                        .saturating_add(raw.compressed_size);
                                    if raw.encrypted {
                                        pnode.encrypted = true;
                                    }
                                }
                            }
                            cur_parent = cur_parent.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
                        }
                        continue;
                    }
                }

                let ext = name
                    .rsplit_once('.')
                    .map(|(_, e)| e.to_ascii_lowercase())
                    .unwrap_or_default();
                let nid = nodes.len() as u32;
                nodes.push(VfsItem {
                    node_id: nid,
                    entry_id: Some(raw.id),
                    name,
                    path: trimmed.to_string(),
                    parent_path: parent_path.clone(),
                    is_dir: false,
                    size: raw.uncompressed_size,
                    compressed_size: raw.compressed_size,
                    modified_ts: raw.modified_ts,
                    crc32: raw.crc32,
                    encrypted: raw.encrypted,
                    method: raw.compression_method.clone(),
                    extension: ext,
                    child_count: 0,
                    is_junk,
                });
                path_to_node.insert(trimmed.to_string(), nid);
                children_by_parent
                    .entry(parent_path.clone())
                    .or_default()
                    .push(nid);

                total_files += 1;
                total_uncompressed = total_uncompressed.saturating_add(raw.uncompressed_size);
                total_compressed = total_compressed.saturating_add(raw.compressed_size);

                // Roll up size & file count into ancestor directories only
                let mut cur_parent = parent_path.as_str();
                while !cur_parent.is_empty() {
                    if let Some(&pid) = path_to_node.get(cur_parent) {
                        let pnode = &mut nodes[pid as usize];
                        if pnode.is_dir {
                            pnode.size = pnode.size.saturating_add(raw.uncompressed_size);
                            pnode.compressed_size =
                                pnode.compressed_size.saturating_add(raw.compressed_size);
                            pnode.child_count = pnode.child_count.saturating_add(1);
                            if raw.encrypted {
                                pnode.encrypted = true;
                            }
                        }
                    }
                    cur_parent = cur_parent.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
                }
            }
        }

        let ratio_percent = if total_uncompressed > 0 {
            (1.0 - (total_compressed as f64 / total_uncompressed as f64)) as f32 * 100.0
        } else {
            0.0
        };

        Self {
            nodes,
            path_to_node,
            children_by_parent,
            summary: ArchiveSummary {
                total_files,
                total_dirs,
                total_uncompressed,
                total_compressed,
                ratio_percent,
                has_encrypted_entries,
                junk_entries,
            },
        }
    }

    pub fn list_dir(&self, dir_path: &str, hide_junk: bool) -> Vec<VfsItem> {
        let key = dir_path.trim_matches('/');
        let mut items: Vec<VfsItem> = self
            .children_by_parent
            .get(key)
            .map(|ids| {
                ids.iter()
                    .map(|&id| self.nodes[id as usize].clone())
                    .filter(|item| !hide_junk || !item.is_junk)
                    .collect()
            })
            .unwrap_or_default();

        // Directories first, then true natural case-insensitive sort without per-cmp allocations
        items.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| natural_cmp_ci(&a.name, &b.name))
        });
        items
    }

    /// Instant case-insensitive & token-aware search across the entire archive.
    /// Supports extension filters (`*.pdf`, `.rs`) and size filters (`>10mb`).
    pub fn search(&self, query: &str, hide_junk: bool, limit: usize) -> Vec<VfsItem> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return self.list_dir("", hide_junk);
        }

        let mut ext_filter: Option<String> = None;
        let mut min_size: Option<u64> = None;
        let mut text_terms: Vec<String> = Vec::new();

        for token in q.split_whitespace() {
            if let Some(ext) = token.strip_prefix("*.") {
                if !ext.is_empty() {
                    ext_filter = Some(ext.to_string());
                }
            } else if let Some(ext) = token.strip_prefix('.') {
                if !ext.is_empty() && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
                    ext_filter = Some(ext.to_string());
                } else {
                    text_terms.push(token.to_string());
                }
            } else if let Some(sz) = token.strip_prefix('>') {
                min_size = parse_human_size(sz);
            } else {
                text_terms.push(token.to_string());
            }
        }

        let mut matches: Vec<&VfsItem> = self
            .nodes
            .iter()
            .filter(|n| !hide_junk || !n.is_junk)
            .filter(|n| {
                if let Some(ref ext) = ext_filter
                    && (n.is_dir || &n.extension != ext)
                {
                    return false;
                }
                if let Some(ms) = min_size
                    && n.size < ms
                {
                    return false;
                }
                if text_terms.is_empty() {
                    return true;
                }
                let hay = n.path.to_lowercase();
                text_terms.iter().all(|t| hay.contains(t))
            })
            .collect();

        // Sort BEFORE applying limit so results are deterministic and complete
        matches.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| natural_cmp_ci(&a.name, &b.name))
        });
        matches.truncate(limit);
        matches.into_iter().cloned().collect()
    }

    /// Collects all entry_ids recursively underneath a directory (or the single file itself)
    /// using O(subtree) adjacency traversal instead of O(N) full-tree scans.
    pub fn collect_entry_ids_for_paths(&self, selected_paths: &[String]) -> Vec<u32> {
        let mut ids = Vec::new();
        let mut stack: Vec<String> = Vec::new();

        for raw_p in selected_paths {
            let key = raw_p.trim_matches('/');
            if let Some(&nid) = self.path_to_node.get(key) {
                let node = &self.nodes[nid as usize];
                if let Some(eid) = node.entry_id {
                    ids.push(eid);
                }
                if node.is_dir {
                    stack.push(node.path.clone());
                }
            }
        }

        while let Some(dir_key) = stack.pop() {
            if let Some(children) = self.children_by_parent.get(&dir_key) {
                for &cid in children {
                    let child = &self.nodes[cid as usize];
                    if let Some(eid) = child.entry_id {
                        ids.push(eid);
                    }
                    if child.is_dir {
                        stack.push(child.path.clone());
                    }
                }
            }
        }

        ids.sort_unstable();
        ids.dedup();
        ids
    }

    pub fn get_by_path(&self, path: &str) -> Option<&VfsItem> {
        let key = path.trim_matches('/');
        self.path_to_node
            .get(key)
            .and_then(|&id| self.nodes.get(id as usize))
    }

    /// Computes storage breakdown by semantic file category for Sunburst & Composition charts.
    pub fn category_breakdown(&self, hide_junk: bool) -> Vec<CategoryStat> {
        let order = [
            FileCategory::ArchivesAndIso,
            FileCategory::Vault,
            FileCategory::DocumentsAndPdf,
            FileCategory::ImagesAndVector,
            FileCategory::SourceCode,
            FileCategory::Other,
        ];
        let mut counts = [0u64; 6];
        let mut raw_bytes = [0u64; 6];
        let mut packed_bytes = [0u64; 6];

        for node in &self.nodes {
            if node.is_dir || (hide_junk && node.is_junk) {
                continue;
            }
            let cat = FileCategory::classify(&node.extension, node.encrypted);
            let idx = match cat {
                FileCategory::ArchivesAndIso => 0,
                FileCategory::Vault => 1,
                FileCategory::DocumentsAndPdf => 2,
                FileCategory::ImagesAndVector => 3,
                FileCategory::SourceCode => 4,
                FileCategory::Other => 5,
            };
            counts[idx] += 1;
            raw_bytes[idx] = raw_bytes[idx].saturating_add(node.size);
            packed_bytes[idx] = packed_bytes[idx].saturating_add(node.compressed_size);
        }

        let grand_total: u64 = raw_bytes.iter().sum();
        let mut stats: Vec<CategoryStat> = order
            .into_iter()
            .enumerate()
            .filter(|(i, _)| counts[*i] > 0)
            .map(|(i, category)| CategoryStat {
                category,
                file_count: counts[i],
                uncompressed_bytes: raw_bytes[i],
                compressed_bytes: packed_bytes[i],
                share_percent: if grand_total > 0 {
                    (raw_bytes[i] as f64 / grand_total as f64 * 100.0) as f32
                } else {
                    0.0
                },
            })
            .collect();
        stats.sort_by_key(|a| std::cmp::Reverse(a.uncompressed_bytes));
        stats
    }

    /// Computes top proportional tiles for the interactive Space Treemap at `dir_path`.
    pub fn treemap_nodes(
        &self,
        dir_path: &str,
        hide_junk: bool,
        max_tiles: usize,
    ) -> Vec<TreemapNode> {
        let mut items = self.list_dir(dir_path, hide_junk);
        items.retain(|i| i.size > 0 || i.is_dir);
        items.sort_by_key(|a| std::cmp::Reverse(a.size));

        let total: u64 = items.iter().map(|i| i.size).sum();
        let mut nodes = Vec::new();

        for item in items.iter().take(max_tiles.max(1)) {
            let savings_percent = if item.size > 0 {
                ((1.0 - (item.compressed_size as f64 / item.size as f64)) * 100.0).clamp(0.0, 99.9)
                    as f32
            } else {
                0.0
            };
            let share_percent = if total > 0 {
                (item.size as f64 / total as f64 * 100.0) as f32
            } else {
                0.0
            };
            let cat = if item.is_dir {
                self.dominant_dir_category(&item.path, hide_junk)
            } else {
                FileCategory::classify(&item.extension, item.encrypted)
            };
            nodes.push(TreemapNode {
                label: if item.is_dir {
                    format!("{}/", item.name)
                } else {
                    item.name.clone()
                },
                path: item.path.clone(),
                is_dir: item.is_dir,
                file_count: if item.is_dir {
                    item.child_count as u64
                } else {
                    1
                },
                uncompressed_bytes: item.size,
                compressed_bytes: item.compressed_size,
                savings_percent,
                share_percent,
                category: cat,
            });
        }
        nodes
    }

    fn dominant_dir_category(&self, dir_path: &str, hide_junk: bool) -> FileCategory {
        let mut sums = [0u64; 6];
        let mut stack = vec![dir_path.trim_matches('/').to_string()];

        while let Some(cur) = stack.pop() {
            if let Some(children) = self.children_by_parent.get(&cur) {
                for &cid in children {
                    let n = &self.nodes[cid as usize];
                    if hide_junk && n.is_junk {
                        continue;
                    }
                    if n.is_dir {
                        stack.push(n.path.clone());
                    } else {
                        let idx = match FileCategory::classify(&n.extension, n.encrypted) {
                            FileCategory::ArchivesAndIso => 0,
                            FileCategory::Vault => 1,
                            FileCategory::DocumentsAndPdf => 2,
                            FileCategory::ImagesAndVector => 3,
                            FileCategory::SourceCode => 4,
                            FileCategory::Other => 5,
                        };
                        sums[idx] = sums[idx].saturating_add(n.size.max(1));
                    }
                }
            }
        }
        let best = sums
            .iter()
            .enumerate()
            .max_by_key(|(_, v)| **v)
            .map(|(i, _)| i)
            .unwrap_or(5);
        match best {
            0 => FileCategory::ArchivesAndIso,
            1 => FileCategory::Vault,
            2 => FileCategory::DocumentsAndPdf,
            3 => FileCategory::ImagesAndVector,
            4 => FileCategory::SourceCode,
            _ => FileCategory::Other,
        }
    }

    /// Filters all files across the archive by semantic `FileCategory` (for Smart Filter pills).
    /// Sorts by descending uncompressed size BEFORE applying `limit`.
    pub fn filter_by_category(
        &self,
        cat: Option<FileCategory>,
        hide_junk: bool,
        limit: usize,
    ) -> Vec<VfsItem> {
        let mut matches: Vec<&VfsItem> = self
            .nodes
            .iter()
            .filter(|n| !n.is_dir && (!hide_junk || !n.is_junk))
            .filter(|n| match cat {
                None => true,
                Some(c) => FileCategory::classify(&n.extension, n.encrypted) == c,
            })
            .collect();
        matches.sort_by_key(|a| std::cmp::Reverse(a.size));
        matches.truncate(limit);
        matches.into_iter().cloned().collect()
    }
}

/// Natural case-insensitive comparison (`file2.txt` < `file10.txt`) without heap allocations.
pub fn natural_cmp_ci(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();

    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(ac), Some(bc)) if ac.is_ascii_digit() && bc.is_ascii_digit() => {
                let mut a_num: u128 = 0;
                let mut a_len: usize = 0;
                while let Some(&d) = ai.peek() {
                    if let Some(v) = d.to_digit(10) {
                        a_num = a_num.saturating_mul(10).saturating_add(v as u128);
                        a_len += 1;
                        ai.next();
                    } else {
                        break;
                    }
                }
                let mut b_num: u128 = 0;
                let mut b_len: usize = 0;
                while let Some(&d) = bi.peek() {
                    if let Some(v) = d.to_digit(10) {
                        b_num = b_num.saturating_mul(10).saturating_add(v as u128);
                        b_len += 1;
                        bi.next();
                    } else {
                        break;
                    }
                }
                match a_num.cmp(&b_num).then_with(|| a_len.cmp(&b_len)) {
                    std::cmp::Ordering::Equal => continue,
                    non_eq => return non_eq,
                }
            }
            (Some(_), Some(_)) => {
                let ac = ai.next().unwrap();
                let bc = bi.next().unwrap();
                let ord = ac.to_lowercase().cmp(bc.to_lowercase());
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

fn parse_human_size(s: &str) -> Option<u64> {
    let s = s.trim();
    let (num, mult) = if let Some(v) = s.strip_suffix("gb") {
        (v, 1024 * 1024 * 1024)
    } else if let Some(v) = s.strip_suffix("mb") {
        (v, 1024 * 1024)
    } else if let Some(v) = s.strip_suffix("kb") {
        (v, 1024)
    } else if let Some(v) = s.strip_suffix('b') {
        (v, 1)
    } else {
        (s, 1)
    };
    let f = num.parse::<f64>().ok()?;
    if !f.is_finite() || f < 0.0 {
        return None;
    }
    Some((f * mult as f64).min(u64::MAX as f64) as u64)
}
