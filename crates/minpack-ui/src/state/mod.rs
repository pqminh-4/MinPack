//! Central Application State Composition for MinPack Native Iced 0.14 (v0.3.0).

pub mod modals;
pub mod tabs;
pub mod update;

pub use modals::{
    ActiveModal, ContextMenuState, ContextMenuTarget, CreateArchiveForm, ExtractOptionsForm,
    PendingProtectedAction, PropertiesState, PropertiesTarget, SplitPreset,
};
pub use tabs::{ArchiveTab, LocalDirState, SecondaryPane};
pub use update::UpdateState;

use crate::i18n::Language;
use crate::message::PaneSlot;
use crate::telemetry::cpu_win32::CpuTelemetrySampler;
use crate::theme::{LayoutMode, Palette, ThemePreset};
use iced::Point;
use iced::keyboard::Modifiers;
use iced::widget::{Id, image, markdown, text_editor};
use minpack_core::vfs::natural_cmp_ci;
use minpack_core::{CancelToken, FileCategory, ProgressEvent, ProgressSink, VfsItem};
use minpack_updater::{AppSettings, DownloadProgress};
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use zeroize::Zeroizing;

pub const PALETTE_INPUT_ID: &str = "minpack_palette_input";
pub const UNLOCK_INPUT_ID: &str = "minpack_unlock_input";
pub const SEARCH_INPUT_ID: &str = "minpack_search_input";
pub const RENAME_INPUT_ID: &str = "minpack_rename_input";
pub const FILE_LIST_SCROLL_ID: &str = "minpack_file_list_scroll";

#[derive(Clone)]
pub enum ThumbEntry {
    Ready(image::Handle),
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DualDiffCacheKey {
    pub left_ptr: usize,
    pub right_ptr: usize,
    pub hide_junk: bool,
}

#[derive(Debug, Clone, Default)]
pub struct DualDiffSnapshot {
    pub key: Option<DualDiffCacheKey>,
    pub left_entries: HashMap<String, (u64, Option<u32>)>,
    pub only_left: usize,
    pub only_right: usize,
    pub modified: usize,
    pub identical: usize,
}

pub fn widget_id(name: &'static str) -> Id {
    Id::new(name)
}

#[derive(Debug, Clone)]
pub enum StartupAction {
    OpenPaths(Vec<PathBuf>),
    SmartExtract(Vec<PathBuf>),
    ExtractSubfolder(Vec<PathBuf>),
    FixUtf8(Vec<PathBuf>),
    Verify(Vec<PathBuf>),
    CreateVault(Vec<PathBuf>),
    QuickCompress {
        format: minpack_core::CreateFormat,
        out: PathBuf,
        inputs: Vec<PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortColumn {
    #[default]
    Name,
    Size,
    Packed,
    Ratio,
    Modified,
    Status,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortDir {
    #[default]
    Asc,
    Desc,
}

impl SortDir {
    pub fn flip(self) -> Self {
        match self {
            Self::Asc => Self::Desc,
            Self::Desc => Self::Asc,
        }
    }

    pub fn arrow(self) -> &'static str {
        match self {
            Self::Asc => "↑",
            Self::Desc => "↓",
        }
    }
}

pub enum PreviewState {
    Empty,
    Loading {
        entry_name: String,
    },
    Error {
        entry_name: String,
        error: String,
    },
    Image {
        entry_name: String,
        handle: image::Handle,
        original_width: u32,
        original_height: u32,
        mime: String,
        raw_size: u64,
        decode_ms: u64,
    },
    Pdf {
        entry_name: String,
        handle: image::Handle,
        page_index: usize,
        total_pages: usize,
        zoom: f32,
        raw_size: u64,
        decode_ms: u64,
    },
    Code {
        entry_name: String,
        content: text_editor::Content,
        language: String,
        encoding: String,
        raw_size: u64,
        blake3_short: String,
        truncated: bool,
    },
    Markdown {
        entry_name: String,
        content: Box<markdown::Content>,
        encoding: String,
        raw_size: u64,
        truncated: bool,
    },
    Hex {
        entry_name: String,
        dump: String,
        raw_size: u64,
        blake3_short: String,
        truncated: bool,
    },
    NestedArchive {
        entry_id: u32,
        entry_name: String,
        raw_size: u64,
    },
    Info {
        entry_name: String,
        title: String,
        detail: String,
    },
}

#[derive(Default, Clone)]
pub struct SharedProgress {
    pub speed_bps: u64,
    pub percent: f32,
    pub current_file: String,
    pub files_done: u64,
    pub files_total: u64,
    pub eta_seconds: Option<u64>,
}

pub struct LiveProgressSink(pub Arc<Mutex<SharedProgress>>);

impl ProgressSink for LiveProgressSink {
    fn on_progress(&self, event: ProgressEvent) {
        let mut g = self.0.lock();
        g.speed_bps = event.speed_bps;
        g.percent = event.percent;
        g.current_file = event.current_file;
        g.files_done = event.files_done;
        g.files_total = event.files_total;
        g.eta_seconds = event.eta_seconds;
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct FileListCacheKey {
    pub tab_index: usize,
    pub archive_ptr: usize,
    pub current_dir: String,
    pub search_query: String,
    pub category_filter: Option<FileCategory>,
    pub hide_junk: bool,
    pub sort_col: SortColumn,
    pub sort_dir: SortDir,
}

#[derive(Default)]
pub struct CachedFileList {
    pub key: Option<FileListCacheKey>,
    pub items: Vec<VfsItem>,
}

pub struct MinPackApp {
    pub theme: ThemePreset,
    pub layout: LayoutMode,
    pub lang: Language,
    pub hide_junk: bool,
    pub thread_count: usize,
    pub glass_mode: minstudio_ui::ThemeMode,
    pub backdrop_status: minstudio_ui::BackdropStatus,
    pub glass: minstudio_ui::GlassSettings,
    pub layout_preset: minstudio_ui::LayoutPreset,
    pub dock: minstudio_ui::FloatingDockState,
    pub inspector_open: bool,
    pub cursor_norm: [f32; 2],
    pub cursor_pos: Point,
    pub context_menu: Option<ContextMenuState>,
    pub window_focused: bool,
    pub window_size: (u32, u32),
    pub modifiers: Modifiers,

    pub tabs: Vec<ArchiveTab>,
    pub active_tab: usize,
    pub secondary: SecondaryPane,
    pub dual_diff_cache: DualDiffSnapshot,

    pub category_filter: Option<FileCategory>,
    pub search_query: String,
    pub sort_col: SortColumn,
    pub sort_dir: SortDir,
    pub file_list_cache: CachedFileList,
    pub file_list_scroll_y: f32,
    pub file_list_viewport_h: f32,

    pub preview: PreviewState,
    pub preview_source: PaneSlot,
    pub preview_pdf_page: usize,
    pub preview_pdf_zoom: f32,
    pub preview_request_id: u64,

    /// LRU RAM-cached thumbnails for Swiss Porcelain Filmstrip (`(archive_path, entry_path) -> ThumbEntry`)
    pub thumbnails: HashMap<(PathBuf, String), ThumbEntry>,
    pub thumb_lru: VecDeque<(PathBuf, String)>,
    pub thumb_inflight: HashSet<(PathBuf, String)>,

    pub modal: ActiveModal,
    pub cmd_query: String,
    pub palette_selected_idx: usize,
    pub create_form: CreateArchiveForm,
    pub extract_form: ExtractOptionsForm,
    pub unlock_password: Zeroizing<String>,
    pub unlock_keyfile: Option<PathBuf>,

    pub is_file_hovered: bool,
    pub busy_label: Option<String>,
    pub active_cancel: Option<CancelToken>,
    pub live_progress: SharedProgress,
    pub peak_speed_bps: u64,
    pub core_loads: Vec<f32>,
    pub cpu_sampler: CpuTelemetrySampler,
    pub wave_samples: Vec<f32>,
    pub shader_time: f32,
    pub toast: Option<(String, bool)>,

    pub settings: AppSettings,
    pub update_state: UpdateState,
    pub update_progress: Arc<Mutex<DownloadProgress>>,
    pub update_cancel: Option<CancelToken>,

    pub progress_shared: Arc<Mutex<SharedProgress>>,
}

impl MinPackApp {
    pub fn studio_theme(&self) -> minstudio_ui::StudioTheme {
        self.theme
            .studio_theme_with_glass(self.glass_mode, self.backdrop_status, self.glass)
    }

    pub fn palette(&self) -> Palette {
        let st = self.studio_theme();
        self.theme.palette_from_studio(st)
    }

    pub fn active_tab(&self) -> Option<&ArchiveTab> {
        self.tabs.get(self.active_tab)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut ArchiveTab> {
        self.tabs.get_mut(self.active_tab)
    }

    pub fn is_busy(&self) -> bool {
        self.busy_label.is_some()
            || matches!(
                self.update_state,
                UpdateState::Downloading { .. } | UpdateState::Applying
            )
    }

    /// Recomputes `file_list_cache` ONLY when one of the cache keys changes (eliminates `O(F * N)` per frame!).
    pub fn refresh_file_list_cache(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            self.file_list_cache.key = None;
            self.file_list_cache.items.clear();
            return;
        };
        let key = FileListCacheKey {
            tab_index: self.active_tab,
            archive_ptr: Arc::as_ptr(&tab.archive) as usize,
            current_dir: tab.current_dir.clone(),
            search_query: self.search_query.clone(),
            category_filter: self.category_filter,
            hide_junk: self.hide_junk,
            sort_col: self.sort_col,
            sort_dir: self.sort_dir,
        };
        if self.file_list_cache.key.as_ref() == Some(&key) {
            return;
        }

        let mut items: Vec<VfsItem> = if !self.search_query.trim().is_empty() {
            tab.archive
                .vfs
                .search(&self.search_query, self.hide_junk, 2000)
                .into_iter()
                .filter(|item| {
                    self.category_filter
                        .map(|c| FileCategory::classify(&item.extension, item.encrypted) == c)
                        .unwrap_or(true)
                })
                .collect()
        } else if let Some(cat) = self.category_filter {
            tab.archive
                .vfs
                .filter_by_category(Some(cat), self.hide_junk, 5000)
        } else {
            tab.archive.vfs.list_dir(&tab.current_dir, self.hide_junk)
        };

        sort_vfs_items(&mut items, self.sort_col, self.sort_dir);
        self.file_list_cache.key = Some(key);
        self.file_list_cache.items = items;
    }

    pub fn cached_items(&self) -> &[VfsItem] {
        &self.file_list_cache.items
    }

    pub fn invalidate_file_list_cache(&mut self) {
        self.file_list_cache.key = None;
    }

    pub fn refresh_dual_diff_cache(&mut self) {
        let (Some(left), Some(right)) =
            (self.tabs.get(self.active_tab), self.secondary.as_archive())
        else {
            self.dual_diff_cache.key = None;
            self.dual_diff_cache.left_entries.clear();
            return;
        };
        let key = DualDiffCacheKey {
            left_ptr: Arc::as_ptr(&left.archive) as usize,
            right_ptr: Arc::as_ptr(&right.archive) as usize,
            hide_junk: self.hide_junk,
        };
        if self.dual_diff_cache.key.as_ref() == Some(&key) {
            return;
        }
        let left_entries: HashMap<String, (u64, Option<u32>)> = left
            .archive
            .vfs
            .nodes
            .iter()
            .filter(|n| !n.is_dir && !(self.hide_junk && n.is_junk))
            .map(|n| (n.path.clone(), (n.size, n.crc32)))
            .collect();
        let mut only_right = 0usize;
        let mut modified = 0usize;
        let mut identical = 0usize;
        let mut seen_right = HashSet::new();
        for n in right
            .archive
            .vfs
            .nodes
            .iter()
            .filter(|n| !n.is_dir && !(self.hide_junk && n.is_junk))
        {
            seen_right.insert(n.path.as_str());
            match left_entries.get(&n.path) {
                None => only_right += 1,
                Some(&(lsz, lcrc)) => {
                    if lsz == n.size && (lcrc.is_none() || n.crc32.is_none() || lcrc == n.crc32) {
                        identical += 1;
                    } else {
                        modified += 1;
                    }
                }
            }
        }
        let only_left = left_entries
            .keys()
            .filter(|k| !seen_right.contains(k.as_str()))
            .count();
        self.dual_diff_cache = DualDiffSnapshot {
            key: Some(key),
            left_entries,
            only_left,
            only_right,
            modified,
            identical,
        };
    }

    pub fn insert_thumbnail_lru(&mut self, key: (PathBuf, String), entry: ThumbEntry) {
        const MAX_THUMBS: usize = 64;
        self.thumb_lru.retain(|k| k != &key);
        self.thumb_lru.push_back(key.clone());
        self.thumbnails.insert(key, entry);
        while self.thumbnails.len() > MAX_THUMBS {
            if let Some(evicted) = self.thumb_lru.pop_front() {
                self.thumbnails.remove(&evicted);
            } else {
                break;
            }
        }
    }

    pub fn evict_thumbnails_for_archive(&mut self, archive_path: &std::path::Path) {
        let needle = archive_path.to_string_lossy().to_string();
        self.thumbnails
            .retain(|(p, _), _| !p.to_string_lossy().eq_ignore_ascii_case(&needle));
        self.thumb_lru
            .retain(|(p, _)| !p.to_string_lossy().eq_ignore_ascii_case(&needle));
    }

    pub fn reset_progress(&mut self) {
        *self.progress_shared.lock() = SharedProgress::default();
        self.live_progress = SharedProgress::default();
    }

    pub fn save_settings_quietly(&self) {
        let _ = self.settings.save_default();
    }
}

pub fn sort_vfs_items(items: &mut [VfsItem], col: SortColumn, dir: SortDir) {
    items.sort_by(|a, b| {
        // Folders always come first for predictable navigation
        let dir_ord = b.is_dir.cmp(&a.is_dir);
        if dir_ord != std::cmp::Ordering::Equal {
            return dir_ord;
        }
        let ord = match col {
            SortColumn::Name => natural_cmp_ci(&a.name, &b.name),
            SortColumn::Size => a
                .size
                .cmp(&b.size)
                .then_with(|| natural_cmp_ci(&a.name, &b.name)),
            SortColumn::Packed => a
                .compressed_size
                .cmp(&b.compressed_size)
                .then_with(|| natural_cmp_ci(&a.name, &b.name)),
            SortColumn::Ratio => {
                let ra = ratio_score(a);
                let rb = ratio_score(b);
                ra.total_cmp(&rb)
                    .then_with(|| natural_cmp_ci(&a.name, &b.name))
            }
            SortColumn::Modified => a
                .modified_ts
                .cmp(&b.modified_ts)
                .then_with(|| natural_cmp_ci(&a.name, &b.name)),
            SortColumn::Status => a
                .encrypted
                .cmp(&b.encrypted)
                .then_with(|| natural_cmp_ci(&a.method, &b.method))
                .then_with(|| natural_cmp_ci(&a.name, &b.name)),
        };
        match dir {
            SortDir::Asc => ord,
            SortDir::Desc => ord.reverse(),
        }
    });
}

fn ratio_score(item: &VfsItem) -> f64 {
    if item.size == 0 || item.compressed_size >= item.size {
        0.0
    } else {
        1.0 - (item.compressed_size as f64 / item.size as f64)
    }
}
