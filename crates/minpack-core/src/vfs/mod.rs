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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderTreeNode {
    pub path: String,
    pub name: String,
    pub file_count: u32,
    pub total_size: u64,
    pub children: Vec<FolderTreeNode>,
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

        let ensure_dir = |dir_path: &str,
                          nodes: &mut Vec<VfsItem>,
                          path_to_node: &mut HashMap<String, u32>,
                          children_by_parent: &mut HashMap<String, Vec<u32>>,
                          total_dirs: &mut u64| {
            let trimmed = dir_path.trim_matches('/');
            if trimmed.is_empty() || path_to_node.contains_key(trimmed) {
                return;
            }
            // Build missing ancestor chain iteratively
            let mut acc = String::new();
            for part in trimmed.split('/') {
                if part.is_empty() {
                    continue;
                }
                let parent = acc.clone();
                if !acc.is_empty() {
                    acc.push('/');
                }
                acc.push_str(part);
                if !path_to_node.contains_key(&acc) {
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
            }
        };

        for (raw, decoded) in raw_entries.iter().zip(decoded_paths.iter()) {
            let norm = decoded.replace('\\', "/");
            let trimmed = norm.trim_matches('/');
            if trimmed.is_empty() {
                continue;
            }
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
                    &mut total_dirs,
                );
            }

            if raw.is_dir {
                if let Some(&existing_id) = path_to_node.get(trimmed) {
                    let node = &mut nodes[existing_id as usize];
                    node.entry_id = Some(raw.id);
                    node.modified_ts = raw.modified_ts;
                    node.encrypted = raw.encrypted;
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
                children_by_parent.entry(parent_path.clone()).or_default().push(nid);

                total_files += 1;
                total_uncompressed = total_uncompressed.saturating_add(raw.uncompressed_size);
                total_compressed = total_compressed.saturating_add(raw.compressed_size);

                // Roll up size & file count into ancestor directories
                let mut cur_parent = parent_path.as_str();
                while !cur_parent.is_empty() {
                    if let Some(&pid) = path_to_node.get(cur_parent) {
                        let pnode = &mut nodes[pid as usize];
                        pnode.size = pnode.size.saturating_add(raw.uncompressed_size);
                        pnode.compressed_size =
                            pnode.compressed_size.saturating_add(raw.compressed_size);
                        pnode.child_count = pnode.child_count.saturating_add(1);
                        if raw.encrypted {
                            pnode.encrypted = true;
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

        // Directories first, then natural case-insensitive sort
        items.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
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
                ext_filter = Some(ext.to_string());
            } else if let Some(sz) = token.strip_prefix('>') {
                min_size = parse_human_size(sz);
            } else {
                text_terms.push(token.to_string());
            }
        }

        let mut matches: Vec<VfsItem> = self
            .nodes
            .iter()
            .filter(|n| !hide_junk || !n.is_junk)
            .filter(|n| {
                if let Some(ref ext) = ext_filter {
                    if n.is_dir || &n.extension != ext {
                        return false;
                    }
                }
                if let Some(ms) = min_size {
                    if n.size < ms {
                        return false;
                    }
                }
                if text_terms.is_empty() {
                    return true;
                }
                let hay = n.path.to_lowercase();
                text_terms.iter().all(|t| hay.contains(t))
            })
            .take(limit)
            .cloned()
            .collect();

        matches.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        matches
    }

    /// Returns a nested directory tree for the left sidebar (capped at reasonable depth).
    pub fn folder_tree(&self, hide_junk: bool) -> Vec<FolderTreeNode> {
        self.build_folder_children("", hide_junk, 0)
    }

    fn build_folder_children(
        &self,
        parent: &str,
        hide_junk: bool,
        depth: usize,
    ) -> Vec<FolderTreeNode> {
        if depth > 16 {
            return Vec::new();
        }
        let mut dirs: Vec<&VfsItem> = self
            .children_by_parent
            .get(parent)
            .map(|ids| {
                ids.iter()
                    .map(|&id| &self.nodes[id as usize])
                    .filter(|n| n.is_dir && (!hide_junk || !n.is_junk))
                    .collect()
            })
            .unwrap_or_default();

        dirs.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        dirs.into_iter()
            .map(|d| FolderTreeNode {
                path: d.path.clone(),
                name: d.name.clone(),
                file_count: d.child_count,
                total_size: d.size,
                children: self.build_folder_children(&d.path, hide_junk, depth + 1),
            })
            .collect()
    }

    /// Collects all entry_ids recursively underneath a directory (or the single file itself).
    pub fn collect_entry_ids_for_paths(&self, selected_paths: &[String]) -> Vec<u32> {
        let mut ids = Vec::new();
        for raw_p in selected_paths {
            let key = raw_p.trim_matches('/');
            if let Some(&nid) = self.path_to_node.get(key) {
                let node = &self.nodes[nid as usize];
                if let Some(eid) = node.entry_id {
                    ids.push(eid);
                }
                if node.is_dir {
                    let prefix = format!("{key}/");
                    for other in &self.nodes {
                        if other.path.starts_with(&prefix) {
                            if let Some(eid) = other.entry_id {
                                ids.push(eid);
                            }
                        }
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
        stats.sort_by(|a, b| b.uncompressed_bytes.cmp(&a.uncompressed_bytes));
        stats
    }

    /// Computes top proportional tiles for the interactive Space Treemap at `dir_path`.
    pub fn treemap_nodes(&self, dir_path: &str, hide_junk: bool, max_tiles: usize) -> Vec<TreemapNode> {
        let mut items = self.list_dir(dir_path, hide_junk);
        items.retain(|i| i.size > 0 || i.is_dir);
        items.sort_by(|a, b| b.size.cmp(&a.size));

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
        let prefix = format!("{dir_path}/");
        let mut sums = [0u64; 6];
        for n in &self.nodes {
            if n.is_dir || (hide_junk && n.is_junk) || !n.path.starts_with(&prefix) {
                continue;
            }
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
    pub fn filter_by_category(
        &self,
        cat: Option<FileCategory>,
        hide_junk: bool,
        limit: usize,
    ) -> Vec<VfsItem> {
        let mut matches: Vec<VfsItem> = self
            .nodes
            .iter()
            .filter(|n| !n.is_dir && (!hide_junk || !n.is_junk))
            .filter(|n| match cat {
                None => true,
                Some(c) => FileCategory::classify(&n.extension, n.encrypted) == c,
            })
            .take(limit)
            .cloned()
            .collect();
        matches.sort_by(|a, b| b.size.cmp(&a.size));
        matches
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
    num.parse::<f64>().ok().map(|f| (f * mult as f64) as u64)
}
