//! Tab, Multi-Selection, Nested RAM Stack, and Dual-Pane Local Filesystem state.

use minpack_core::vfs::natural_cmp_ci;
use minpack_core::{OpenedArchive, VerifyReport};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use zeroize::Zeroizing;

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
}

pub struct ArchiveTab {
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
        Self {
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
        }
    }

    pub fn is_editable(&self) -> bool {
        !self.is_in_memory && self.archive.driver.format().supports_modify()
    }

    pub fn push_nested_ram(
        &mut self,
        virtual_name: String,
        nested: Arc<OpenedArchive>,
        password: Option<Zeroizing<String>>,
    ) {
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
            error,
        }
    }

    pub fn refresh(&mut self) {
        let prev_sel = self.selected.clone();
        *self = Self::read(self.dir.clone());
        if let Some(p) = prev_sel
            && self.entries.iter().any(|e| e.path == p)
        {
            self.selected = Some(p);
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
            | "jar"
            | "apk"
            | "cbz"
            | "cbr"
    )
}
