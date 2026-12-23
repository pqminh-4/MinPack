//! Tab, Multi-Selection, Cached Archive Analytics, Nested RAM Stack, and
//! Dual-Pane Local Filesystem Multi-Select state.

use minpack_core::vfs::natural_cmp_ci;
use minpack_core::{ArchiveFormat, CategoryStat, OpenedArchive, TreemapNode, VerifyReport};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use zeroize::Zeroizing;

static NEXT_TAB_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Default)]
pub struct SelectionState {
    pub primary: Option<String>,
    pub selected: BTreeSet<String>,
    pub anchor: Option<String>,
}

impl SelectionState {
    pub fn clear(&mut self) {
        self.primary = None;
        self.selected.clear();
        self.anchor = None;
    }

    pub fn select_single(&mut self, path: &str) {
        self.selected.clear();
        self.selected.insert(path.to_string());
        self.primary = Some(path.to_string());
        self.anchor = Some(path.to_string());
    }

    pub fn toggle(&mut self, path: &str) {
        if self.selected.contains(path) {
            self.selected.remove(path);
            if self.primary.as_deref() == Some(path) {
                self.primary = self.selected.iter().next().cloned();
            }
        } else {
            self.selected.insert(path.to_string());
            self.primary = Some(path.to_string());
            self.anchor = Some(path.to_string());
        }
    }

    pub fn select_range(&mut self, ordered_paths: &[String], target: &str) {
        let Some(target_idx) = ordered_paths.iter().position(|p| p == target) else {
            self.select_single(target);
            return;
        };
        let anchor_idx = self
            .anchor
            .as_deref()
            .and_then(|a| ordered_paths.iter().position(|p| p == a))
            .unwrap_or(target_idx);
        let (lo, hi) = if anchor_idx <= target_idx {
            (anchor_idx, target_idx)
        } else {
            (target_idx, anchor_idx)
        };
        self.selected.clear();
        for p in &ordered_paths[lo..=hi] {
            self.selected.insert(p.clone());
        }
        self.primary = Some(target.to_string());
    }

    pub fn select_all(&mut self, ordered_paths: &[String]) {
        self.selected.clear();
        for p in ordered_paths {
            self.selected.insert(p.clone());
        }
        if self.primary.is_none() {
            self.primary = ordered_paths.first().cloned();
        }
        if self.anchor.is_none() {
            self.anchor = ordered_paths.first().cloned();
        }
    }

    pub fn is_selected(&self, path: &str) -> bool {
        self.selected.contains(path) || self.primary.as_deref() == Some(path)
    }

    pub fn selected_paths(&self) -> Vec<String> {
        if !self.selected.is_empty() {
            self.selected.iter().cloned().collect()
        } else if let Some(ref p) = self.primary {
            vec![p.clone()]
        } else {
            Vec::new()
        }
    }

    pub fn count(&self) -> usize {
        if !self.selected.is_empty() {
            self.selected.len()
        } else if self.primary.is_some() {
            1
        } else {
            0
        }
    }
}

/// Precomputed per-tab archive analytics so 60fps UI draws never scan VFS nodes on every frame.
#[derive(Debug, Clone, Default)]
pub struct TabAnalyticsCache {
    pub categories_clean: Vec<CategoryStat>,
    pub categories_all: Vec<CategoryStat>,
    pub codecs: Vec<(String, usize)>,
    pub treemap_dir: String,
    pub treemap_hide_junk: bool,
    pub treemap_nodes: Vec<TreemapNode>,
}

impl TabAnalyticsCache {
    pub fn build(archive: &OpenedArchive, current_dir: &str, hide_junk: bool) -> Self {
        let categories_clean = archive.vfs.category_breakdown(true);
        let categories_all = archive.vfs.category_breakdown(false);
        let codecs = compute_codec_summary(archive);
        let treemap_nodes = archive.vfs.treemap_nodes(current_dir, hide_junk, 24);
        Self {
            categories_clean,
            categories_all,
            codecs,
            treemap_dir: current_dir.to_string(),
            treemap_hide_junk: hide_junk,
            treemap_nodes,
        }
    }

    pub fn categories(&self, hide_junk: bool) -> &[CategoryStat] {
        if hide_junk {
            &self.categories_clean
        } else {
            &self.categories_all
        }
    }

    pub fn refresh_treemap(&mut self, archive: &OpenedArchive, current_dir: &str, hide_junk: bool) {
        if self.treemap_dir == current_dir && self.treemap_hide_junk == hide_junk {
            return;
        }
        self.treemap_dir = current_dir.to_string();
        self.treemap_hide_junk = hide_junk;
        self.treemap_nodes = archive.vfs.treemap_nodes(current_dir, hide_junk, 24);
    }
}

fn compute_codec_summary(archive: &OpenedArchive) -> Vec<(String, usize)> {
    let format = archive.driver.format();
    let mut map: BTreeMap<String, usize> = BTreeMap::new();
    for n in archive.vfs.nodes.iter().filter(|n| !n.is_dir) {
        let key = if n.method.trim().is_empty() {
            match format {
                ArchiveFormat::MpkVault => "AEAD+Zstd".to_string(),
                ArchiveFormat::SevenZ => "LZMA2".to_string(),
                ArchiveFormat::TarZst | ArchiveFormat::Zstd => "ZSTD".to_string(),
                ArchiveFormat::TarXz | ArchiveFormat::Xz => "XZ/LZMA".to_string(),
                ArchiveFormat::TarGz | ArchiveFormat::Gzip => "Deflate".to_string(),
                ArchiveFormat::TarBz2 | ArchiveFormat::Bzip2 => "BZip2".to_string(),
                ArchiveFormat::Rar => "RAR".to_string(),
                _ => format.display_name().to_string(),
            }
        } else {
            n.method.trim().to_string()
        };
        *map.entry(key).or_insert(0) += 1;
    }
    let mut list: Vec<(String, usize)> = map.into_iter().collect();
    list.sort_by_key(|a| std::cmp::Reverse(a.1));
    list
}

pub struct NestedFrame {
    pub title: String,
    pub archive: Arc<OpenedArchive>,
    pub password: Option<Zeroizing<String>>,
    pub keyfile: Option<PathBuf>,
    pub current_dir: String,
    pub miller_root_dir: Option<String>,
    pub selection: SelectionState,
    pub verified_report: Option<VerifyReport>,
    pub is_in_memory: bool,
    pub analytics: TabAnalyticsCache,
}

pub struct ArchiveTab {
    pub id: u64,
    pub path: PathBuf,
    pub title: String,
    pub archive: Arc<OpenedArchive>,
    pub password: Option<Zeroizing<String>>,
    pub keyfile: Option<PathBuf>,
    pub current_dir: String,
    pub miller_root_dir: Option<String>,
    pub selection: SelectionState,
    pub verified_report: Option<VerifyReport>,
    pub nested_stack: Vec<NestedFrame>,
    pub is_in_memory: bool,
    pub analytics: TabAnalyticsCache,
}

impl ArchiveTab {
    pub fn new(
        path: PathBuf,
        archive: Arc<OpenedArchive>,
        password: Option<Zeroizing<String>>,
        keyfile: Option<PathBuf>,
    ) -> Self {
        let title = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());
        let analytics = TabAnalyticsCache::build(&archive, "", true);
        Self {
            id: NEXT_TAB_ID.fetch_add(1, Ordering::Relaxed),
            path,
            title,
            archive,
            password,
            keyfile,
            current_dir: String::new(),
            miller_root_dir: None,
            selection: SelectionState::default(),
            verified_report: None,
            nested_stack: Vec::new(),
            is_in_memory: false,
            analytics,
        }
    }

    pub fn is_editable(&self) -> bool {
        !self.is_in_memory && self.archive.driver.format().supports_modify()
    }

    pub fn rebuild_analytics(&mut self, hide_junk: bool) {
        self.analytics = TabAnalyticsCache::build(&self.archive, &self.current_dir, hide_junk);
    }

    pub fn refresh_treemap(&mut self, hide_junk: bool) {
        self.analytics
            .refresh_treemap(&self.archive, &self.current_dir, hide_junk);
    }

    pub fn push_nested_ram(
        &mut self,
        virtual_name: String,
        nested: Arc<OpenedArchive>,
        password: Option<Zeroizing<String>>,
    ) {
        let new_analytics = TabAnalyticsCache::build(&nested, "", self.analytics.treemap_hide_junk);
        let frame = NestedFrame {
            title: std::mem::replace(&mut self.title, virtual_name),
            archive: std::mem::replace(&mut self.archive, nested),
            password: std::mem::replace(&mut self.password, password),
            keyfile: self.keyfile.take(),
            current_dir: std::mem::take(&mut self.current_dir),
            miller_root_dir: self.miller_root_dir.take(),
            selection: std::mem::take(&mut self.selection),
            verified_report: self.verified_report.take(),
            is_in_memory: self.is_in_memory,
            analytics: std::mem::replace(&mut self.analytics, new_analytics),
        };
        self.nested_stack.push(frame);
        self.is_in_memory = true;
    }

    pub fn pop_nested(&mut self) -> bool {
        let Some(frame) = self.nested_stack.pop() else {
            return false;
        };
        self.title = frame.title;
        self.archive = frame.archive;
        self.password = frame.password;
        self.keyfile = frame.keyfile;
        self.current_dir = frame.current_dir;
        self.miller_root_dir = frame.miller_root_dir;
        self.selection = frame.selection;
        self.verified_report = frame.verified_report;
        self.is_in_memory = frame.is_in_memory;
        self.analytics = frame.analytics;
        true
    }
}

#[derive(Debug, Clone)]
pub struct LocalEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: u64,
    pub modified_ts: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct LocalDirState {
    pub dir: PathBuf,
    pub entries: Vec<LocalEntry>,
    pub selected: Option<PathBuf>,
    pub selected_set: BTreeSet<PathBuf>,
    pub anchor: Option<PathBuf>,
    pub error: Option<String>,
}

impl LocalDirState {
    pub fn read(dir: PathBuf) -> Self {
        let mut entries = Vec::new();
        let mut error = None;
        match std::fs::read_dir(&dir) {
            Ok(rd) => {
                for item in rd.flatten() {
                    let path = item.path();
                    let name = item.file_name().to_string_lossy().to_string();
                    let meta = item.metadata().ok();
                    let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
                    let size = if is_dir {
                        0
                    } else {
                        meta.as_ref().map(|m| m.len()).unwrap_or(0)
                    };
                    let modified_ts = meta
                        .as_ref()
                        .and_then(|m| m.modified().ok())
                        .and_then(|st| st.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64);
                    entries.push(LocalEntry {
                        name,
                        path,
                        is_dir,
                        size,
                        modified_ts,
                    });
                }
                entries.sort_by(|a, b| {
                    b.is_dir
                        .cmp(&a.is_dir)
                        .then_with(|| natural_cmp_ci(&a.name, &b.name))
                });
            }
            Err(e) => {
                error = Some(e.to_string());
            }
        }
        Self {
            dir,
            entries,
            selected: None,
            selected_set: BTreeSet::new(),
            anchor: None,
            error,
        }
    }

    pub fn select_single(&mut self, path: PathBuf) {
        self.selected_set.clear();
        self.selected_set.insert(path.clone());
        self.selected = Some(path.clone());
        self.anchor = Some(path);
    }

    pub fn toggle_select(&mut self, path: PathBuf) {
        if self.selected_set.contains(&path) {
            self.selected_set.remove(&path);
            if self.selected.as_ref() == Some(&path) {
                self.selected = self.selected_set.iter().next().cloned();
            }
        } else {
            self.selected_set.insert(path.clone());
            self.selected = Some(path.clone());
            self.anchor = Some(path);
        }
    }

    pub fn select_range(&mut self, target: &Path) {
        let Some(target_idx) = self.entries.iter().position(|e| e.path == target) else {
            self.select_single(target.to_path_buf());
            return;
        };
        let anchor_idx = self
            .anchor
            .as_deref()
            .and_then(|a| self.entries.iter().position(|e| e.path == a))
            .unwrap_or(target_idx);
        let (lo, hi) = if anchor_idx <= target_idx {
            (anchor_idx, target_idx)
        } else {
            (target_idx, anchor_idx)
        };
        self.selected_set.clear();
        for e in &self.entries[lo..=hi] {
            self.selected_set.insert(e.path.clone());
        }
        self.selected = Some(target.to_path_buf());
    }

    pub fn is_selected(&self, path: &Path) -> bool {
        self.selected_set.contains(path) || self.selected.as_deref() == Some(path)
    }

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        if !self.selected_set.is_empty() {
            self.selected_set.iter().cloned().collect()
        } else if let Some(ref p) = self.selected {
            vec![p.clone()]
        } else {
            Vec::new()
        }
    }

    pub fn default_home_dir() -> PathBuf {
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let p = PathBuf::from(profile);
            if p.is_dir() {
                return p;
            }
        }
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("C:\\"))
    }
}

pub enum SecondaryPane {
    Empty,
    Archive(Box<ArchiveTab>),
    Local(LocalDirState),
}

impl SecondaryPane {
    pub fn as_archive(&self) -> Option<&ArchiveTab> {
        match self {
            Self::Archive(t) => Some(t),
            _ => None,
        }
    }

    pub fn as_archive_mut(&mut self) -> Option<&mut ArchiveTab> {
        match self {
            Self::Archive(t) => Some(t),
            _ => None,
        }
    }

    pub fn as_local(&self) -> Option<&LocalDirState> {
        match self {
            Self::Local(l) => Some(l),
            _ => None,
        }
    }

    pub fn as_local_mut(&mut self) -> Option<&mut LocalDirState> {
        match self {
            Self::Local(l) => Some(l),
            _ => None,
        }
    }
}

pub fn looks_like_archive_path(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    for compound in [
        ".tar.gz", ".tar.zst", ".tar.xz", ".tar.bz2", ".zip.001", ".7z.001", ".mpk.001",
    ] {
        if lower.ends_with(compound) {
            return true;
        }
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "mpk"
            | "zip"
            | "7z"
            | "rar"
            | "tar"
            | "tgz"
            | "tzst"
            | "txz"
            | "tbz2"
            | "gz"
            | "zst"
            | "xz"
            | "bz2"
            | "iso"
            | "udf"
            | "jar"
            | "apk"
            | "cbz"
            | "cbr"
    )
}
