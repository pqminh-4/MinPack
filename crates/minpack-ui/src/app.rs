//! Core Elm State Machine & Async Archive Engine Integration for MinPack Native Iced 0.14.

use crate::i18n::{Language, tr};
use crate::message::{LoadedPreviewPayload, Message, PaneSlot};
use crate::platform::win_effects;
use crate::sample_gen;
use crate::theme::{LayoutMode, ThemePreset, format_bytes};
use crate::views::layouts::view_root;
use crate::views::modals::build_palette_commands;
use iced::keyboard::{self, Key, Modifiers};
use iced::widget::{image, markdown, text_editor};
use iced::{Element, Event, Subscription, Task, Theme, time, window};
use minpack_core::{
    Argon2Preset, CancelToken, CompressOptions, CoreError, CreateFormat, EncodingChoice,
    ExtractOptions, FileCategory, OpenedArchive, PreviewKind, ProgressEvent, ProgressSink,
    SmartExtractMode, VfsItem, classify_preview, create_archive, decode_image_rgba,
    decode_preview_text, num_threads_default, render_pdf_page_rgba, rewrite_zip_utf8,
};
use minpack_updater::{
    AppSettings, CheckOutcome, DownloadProgress, UpdateOffer, check_official_update,
    detect_install_mode, download_verified_artifact, launch_update_apply, update_staging_root,
};
use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub struct ArchiveTab {
    pub path: PathBuf,
    pub title: String,
    pub archive: Arc<OpenedArchive>,
    pub password: Option<Zeroizing<String>>,
    pub keyfile: Option<PathBuf>,
    pub current_dir: String,
    pub miller_root_dir: Option<String>,
    pub selected_entry: Option<String>,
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
        width: u32,
        height: u32,
        mime: String,
        raw_size: u64,
        decode_ms: u64,
    },
    Pdf {
        entry_name: String,
        handle: image::Handle,
        page_index: usize,
        total_pages: usize,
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
    },
    Markdown {
        entry_name: String,
        content: markdown::Content,
        encoding: String,
        raw_size: u64,
    },
    Hex {
        entry_name: String,
        dump: String,
        raw_size: u64,
        blake3_short: String,
    },
    Info {
        entry_name: String,
        title: String,
        detail: String,
    },
}

pub enum ActiveModal {
    None,
    CommandPalette,
    CreateArchive,
    UnlockArchive {
        path: PathBuf,
        slot: PaneSlot,
        error: Option<String>,
    },
    Update,
}

pub enum UpdateState {
    Idle,
    Checking,
    Available {
        offer: UpdateOffer,
        notes_vi: markdown::Content,
        notes_en: markdown::Content,
    },
    Downloading {
        offer: UpdateOffer,
        notes_vi: markdown::Content,
        notes_en: markdown::Content,
        done: u64,
        total: u64,
        speed_bps: u64,
    },
    Error(String),
}

pub struct CreateArchiveForm {
    pub inputs: Vec<PathBuf>,
    pub format: CreateFormat,
    pub level: i32,
    pub password: String,
    pub argon_preset: Argon2Preset,
    pub keyfile_path: Option<PathBuf>,
}

impl Default for CreateArchiveForm {
    fn default() -> Self {
        Self {
            inputs: Vec::new(),
            format: CreateFormat::ZipZstd,
            level: 5,
            password: String::new(),
            argon_preset: Argon2Preset::Balanced,
            keyfile_path: None,
        }
    }
}

#[derive(Default)]
struct SharedProgress {
    speed_bps: u64,
    percent: f32,
    current_file: String,
}

struct LiveProgressSink(Arc<Mutex<SharedProgress>>);

impl ProgressSink for LiveProgressSink {
    fn on_progress(&self, event: ProgressEvent) {
        let mut g = self.0.lock();
        g.speed_bps = event.speed_bps;
        g.percent = event.percent;
        g.current_file = event.current_file;
    }
}

pub struct MinPackApp {
    pub theme: ThemePreset,
    pub layout: LayoutMode,
    pub lang: Language,
    pub hide_junk: bool,
    pub thread_count: usize,

    pub tabs: Vec<ArchiveTab>,
    pub active_tab: usize,
    pub secondary_tab: Option<ArchiveTab>,

    pub category_filter: Option<FileCategory>,
    pub search_query: String,

    pub preview: PreviewState,
    pub preview_pdf_page: usize,

    pub modal: ActiveModal,
    pub cmd_query: String,
    pub create_form: CreateArchiveForm,
    pub unlock_password: String,
    pub unlock_keyfile: Option<PathBuf>,

    pub busy_label: Option<String>,
    pub live_speed_bps: u64,
    pub core_loads: Vec<f32>,
    pub wave_samples: Vec<f32>,
    pub shader_time: f32,
    pub toast: Option<(String, bool)>,

    pub settings: AppSettings,
    pub update_state: UpdateState,
    update_progress: Arc<Mutex<DownloadProgress>>,
    update_cancel: Option<CancelToken>,

    progress_shared: Arc<Mutex<SharedProgress>>,
}

fn parse_saved_theme(name: &str) -> ThemePreset {
    match name {
        "ObsidianPrism" => ThemePreset::ObsidianPrism,
        "SwissPorcelain" => ThemePreset::SwissPorcelain,
        "HyperionVault" => ThemePreset::HyperionVault,
        _ => ThemePreset::CosmicAurora,
    }
}

fn theme_to_str(t: ThemePreset) -> &'static str {
    match t {
        ThemePreset::CosmicAurora => "CosmicAurora",
        ThemePreset::ObsidianPrism => "ObsidianPrism",
        ThemePreset::SwissPorcelain => "SwissPorcelain",
        ThemePreset::HyperionVault => "HyperionVault",
    }
}

fn parse_saved_layout(name: &str) -> LayoutMode {
    match name {
        "TreemapList" => LayoutMode::TreemapList,
        "SwissEditorial" => LayoutMode::SwissEditorial,
        "DualPane" => LayoutMode::DualPane,
        _ => LayoutMode::MillerColumns,
    }
}

fn layout_to_str(l: LayoutMode) -> &'static str {
    match l {
        LayoutMode::MillerColumns => "MillerColumns",
        LayoutMode::TreemapList => "TreemapList",
        LayoutMode::SwissEditorial => "SwissEditorial",
        LayoutMode::DualPane => "DualPane",
    }
}

impl MinPackApp {
    pub fn boot(initial_paths: Vec<PathBuf>, updated_from: Option<String>) -> (Self, Task<Message>) {
        let settings = AppSettings::load_default();
        let theme = parse_saved_theme(&settings.theme);
        let layout = parse_saved_layout(&settings.layout);
        let lang = if settings.language.eq_ignore_ascii_case("en") {
            Language::En
        } else {
            Language::Vi
        };
        let hide_junk = settings.hide_os_junk;

        let threads = num_threads_default().clamp(4, 24);
        let initial_loads = (0..threads.min(16))
            .map(|i| 0.24 + ((i * 7 % 11) as f32) * 0.03)
            .collect();
        let initial_wave = vec![
            0.22, 0.26, 0.24, 0.30, 0.35, 0.32, 0.42, 0.48, 0.45, 0.56, 0.62, 0.58, 0.68, 0.72,
            0.66, 0.74, 0.78, 0.71, 0.76, 0.80,
        ];

        let welcome_toast = updated_from.map(|prev| {
            let cur = env!("CARGO_PKG_VERSION");
            let msg = match lang {
                Language::Vi => format!("Đã cập nhật thành công MinPack v{prev} → v{cur} ✓"),
                Language::En => format!("Successfully updated MinPack v{prev} → v{cur} ✓"),
            };
            (msg, false)
        });

        let should_auto = settings.should_auto_check(chrono::Utc::now().timestamp());

        let app = Self {
            theme,
            layout,
            lang,
            hide_junk,
            thread_count: threads,

            tabs: Vec::new(),
            active_tab: 0,
            secondary_tab: None,

            category_filter: None,
            search_query: String::new(),

            preview: PreviewState::Empty,
            preview_pdf_page: 0,

            modal: ActiveModal::None,
            cmd_query: String::new(),
            create_form: CreateArchiveForm::default(),
            unlock_password: String::new(),
            unlock_keyfile: None,

            busy_label: None,
            live_speed_bps: 0,
            core_loads: initial_loads,
            wave_samples: initial_wave,
            shader_time: 0.0,
            toast: welcome_toast,

            settings,
            update_state: UpdateState::Idle,
            update_progress: Arc::new(Mutex::new(DownloadProgress {
                bytes_done: 0,
                total_bytes: 0,
                speed_bps: 0,
            })),
            update_cancel: None,

            progress_shared: Arc::new(Mutex::new(SharedProgress::default())),
        };

        let mut tasks = vec![win_effects::apply_native_backdrop(
            app.theme.is_dark(),
            || Message::BackdropApplied,
        )];

        if should_auto {
            tasks.push(Task::perform(
                async {
                    tokio::time::sleep(Duration::from_millis(2500)).await;
                },
                |_| Message::CheckForUpdates(false),
            ));
        }

        if let Some(first_path) = initial_paths.into_iter().next() {
            if first_path.exists() {
                tasks.push(Task::done(Message::OpenArchivePath(
                    first_path,
                    PaneSlot::Primary,
                    None,
                    None,
                )));
            }
        }

        (app, Task::batch(tasks))
    }

    fn persist_settings(&mut self) {
        self.settings.theme = theme_to_str(self.theme).to_string();
        self.settings.layout = layout_to_str(self.layout).to_string();
        self.settings.language = match self.lang {
            Language::Vi => "vi".to_string(),
            Language::En => "en".to_string(),
        };
        self.settings.hide_os_junk = self.hide_junk;
        let _ = self.settings.save_default();
    }

    pub fn title(&self) -> String {
        let base = tr(self.lang).app_title;
        if let Some(tab) = self.active_tab() {
            format!("{} — {base}", tab.title)
        } else {
            base.to_string()
        }
    }

    pub fn iced_theme(&self) -> Theme {
        self.theme.iced_theme()
    }

    pub fn active_tab(&self) -> Option<&ArchiveTab> {
        self.tabs.get(self.active_tab)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut ArchiveTab> {
        self.tabs.get_mut(self.active_tab)
    }

    pub fn live_speed_label(&self) -> String {
        if self.live_speed_bps > 0 {
            format!("{:.1} MB/s", self.live_speed_bps as f64 / (1024.0 * 1024.0))
        } else {
            "2,909 MB/s max".to_string()
        }
    }

    pub fn visible_primary_items(&self) -> Vec<VfsItem> {
        let Some(tab) = self.active_tab() else {
            return Vec::new();
        };
        if !self.search_query.trim().is_empty() {
            return tab.archive.vfs.search(&self.search_query, self.hide_junk, 500);
        }
        if let Some(cat) = self.category_filter {
            return tab
                .archive
                .vfs
                .filter_by_category(Some(cat), self.hide_junk, 500);
        }
        tab.archive.vfs.list_dir(&tab.current_dir, self.hide_junk)
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![iced::event::listen().map(Message::SystemEvent)];

        // Smooth 30 FPS shader animation on welcome drop-zone, or fast progress polling while busy
        if self.tabs.is_empty() {
            subs.push(time::every(Duration::from_millis(33)).map(|_| Message::AnimationTick));
        } else if self.busy_label.is_some() {
            subs.push(time::every(Duration::from_millis(80)).map(|_| Message::PollProgress));
        }

        if matches!(self.update_state, UpdateState::Downloading { .. }) {
            subs.push(time::every(Duration::from_millis(90)).map(|_| Message::PollUpdateDownload));
        }

        Subscription::batch(subs)
    }

    pub fn view(&self) -> Element<'_, Message> {
        view_root(self)
    }

    pub fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::BackdropApplied => Task::none(),

            Message::AnimationTick => {
                self.shader_time = (self.shader_time + 0.033) % 1000.0;
                Task::none()
            }

            Message::PollProgress => {
                let snap = self.progress_shared.lock();
                self.live_speed_bps = snap.speed_bps;
                let mb_s = (snap.speed_bps as f64 / (1024.0 * 1024.0)) as f32;
                let norm = (mb_s / 1800.0).clamp(0.18, 0.96);
                self.wave_samples.push(norm);
                if self.wave_samples.len() > 28 {
                    self.wave_samples.remove(0);
                }
                let t = self.shader_time + 0.4;
                self.shader_time = t;
                for (i, v) in self.core_loads.iter_mut().enumerate() {
                    *v = (0.68 + 0.28 * (t + i as f32 * 0.7).sin().abs()).clamp(0.25, 0.98);
                }
                Task::none()
            }

            Message::SystemEvent(ev) => match ev {
                Event::Window(window::Event::FileDropped(path)) => {
                    self.update(Message::OpenArchivePath(path, PaneSlot::Primary, None, None))
                }
                Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                    self.handle_shortcut(key, modifiers)
                }
                _ => Task::none(),
            },

            Message::SelectTheme(preset) => {
                self.theme = preset;
                self.layout = preset.default_layout();
                self.persist_settings();
                win_effects::apply_native_backdrop(preset.is_dark(), || Message::BackdropApplied)
            }

            Message::CycleTheme => {
                let next = self.theme.next();
                self.update(Message::SelectTheme(next))
            }

            Message::SelectLayout(layout) => {
                self.layout = layout;
                self.persist_settings();
                Task::none()
            }

            Message::ToggleLanguage => {
                self.lang = self.lang.toggle();
                self.persist_settings();
                Task::none()
            }

            Message::ToggleHideJunk => {
                self.hide_junk = !self.hide_junk;
                self.persist_settings();
                Task::none()
            }

            Message::PickOpenArchive(slot) => Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .set_title("Chọn kho nén MinPack")
                        .add_filter(
                            "Archives",
                            &["zip", "7z", "rar", "zst", "gz", "xz", "bz2", "tar", "iso", "mpk"],
                        )
                        .pick_file()
                        .await
                        .map(|h| h.path().to_path_buf())
                },
                move |picked| match picked {
                    Some(p) => Message::OpenArchivePath(p, slot.clone(), None, None),
                    None => Message::BackdropApplied,
                },
            ),

            Message::OpenArchivePath(path, slot, password, keyfile) => {
                let pw_clone = password.clone();
                let kf_clone = keyfile.clone();
                let p_clone = path.clone();
                self.busy_label = Some(format!(
                    "Đang mở {}...",
                    path.file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| path.display().to_string())
                ));
                Task::perform(
                    async move {
                        let res = tokio::task::spawn_blocking(move || {
                            let pw_bytes = pw_clone.as_deref().map(|s| s.as_bytes());
                            OpenedArchive::open(
                                &p_clone,
                                pw_bytes,
                                kf_clone.as_deref(),
                                EncodingChoice::Auto,
                            )
                            .map(Arc::new)
                            .map_err(|e| {
                                let needs_pw = matches!(
                                    e,
                                    CoreError::PasswordRequired { .. } | CoreError::WrongPassword
                                );
                                (e.to_string(), needs_pw)
                            })
                        })
                        .await
                        .unwrap_or_else(|e| Err((e.to_string(), false)));
                        res
                    },
                    move |result| Message::ArchiveOpened {
                        slot: slot.clone(),
                        path: path.clone(),
                        result,
                        used_password: password.clone(),
                        used_keyfile: keyfile.clone(),
                    },
                )
            }

            Message::ArchiveOpened {
                slot,
                path,
                result,
                used_password,
                used_keyfile,
            } => {
                self.busy_label = None;
                match result {
                    Ok(archive) => {
                        let title = path
                            .file_name()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_else(|| path.display().to_string());

                        // Smart Miller Column auto-hydration: drill through nested folder tiers
                        // so Col 1 (root), Col 2 (subfolders), Col 3 (files) & RAM Preview populate immediately!
                        let root_items = archive.vfs.list_dir("", self.hide_junk);
                        let first_dir = root_items.iter().find(|i| i.is_dir).map(|i| i.path.clone());
                        let mut initial_dir = first_dir.clone().unwrap_or_default();

                        let mut dir_items = archive.vfs.list_dir(&initial_dir, self.hide_junk);
                        // If Col 2 only has subfolders (typical single-root archive), auto-open its first subfolder in Col 3!
                        if !dir_items.iter().any(|i| !i.is_dir) {
                            if let Some(sub) = dir_items.iter().find(|i| i.is_dir) {
                                initial_dir = sub.path.clone();
                                dir_items = archive.vfs.list_dir(&initial_dir, self.hide_junk);
                            }
                        }

                        // Pick first file inside active dir (or anywhere in VFS) for instant Zero-Extract RAM Preview
                        let first_file = dir_items
                            .iter()
                            .find(|i| !i.is_dir)
                            .or_else(|| root_items.iter().find(|i| !i.is_dir))
                            .or_else(|| archive.vfs.nodes.iter().find(|n| !n.is_dir && (!self.hide_junk || !n.is_junk)))
                            .map(|i| i.path.clone());

                        let tab = ArchiveTab {
                            path: path.clone(),
                            title: title.clone(),
                            archive: archive.clone(),
                            password: used_password.map(Zeroizing::new),
                            keyfile: used_keyfile,
                            current_dir: initial_dir,
                            miller_root_dir: first_dir,
                            selected_entry: first_file.clone(),
                        };

                        let repair_note = if archive.encoding_report.was_repaired {
                            format!(
                                " • Tự sửa tiếng Việt ({})",
                                archive.encoding_report.detected_encoding
                            )
                        } else {
                            String::new()
                        };
                        self.toast = Some((
                            format!(
                                "Đã mở {title} ({} tệp, {}){repair_note}",
                                archive.vfs.summary.total_files,
                                format_bytes(archive.vfs.summary.total_uncompressed)
                            ),
                            false,
                        ));
                        self.modal = ActiveModal::None;
                        self.unlock_password.clear();
                        self.unlock_keyfile = None;

                        match slot {
                            PaneSlot::Primary => {
                                self.tabs.push(tab);
                                self.active_tab = self.tabs.len() - 1;
                                self.category_filter = None;
                                self.search_query.clear();
                                if let Some(fp) = first_file {
                                    return self.trigger_ram_preview(fp, 0);
                                }
                            }
                            PaneSlot::Secondary => {
                                self.secondary_tab = Some(tab);
                            }
                        }
                        Task::none()
                    }
                    Err((err_msg, needs_pw)) => {
                        if needs_pw {
                            self.modal = ActiveModal::UnlockArchive {
                                path,
                                slot,
                                error: used_password.map(|_| err_msg),
                            };
                        } else {
                            self.toast = Some((format!("Lỗi mở kho: {err_msg}"), true));
                        }
                        Task::none()
                    }
                }
            }

            Message::GenerateDemoArchive => {
                self.busy_label = Some("Đang tạo kho mẫu tiếng Việt...".to_string());
                Task::perform(
                    async {
                        tokio::task::spawn_blocking(sample_gen::generate_vietnamese_demo_zip)
                            .await
                            .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    Message::DemoArchiveReady,
                )
            }

            Message::DemoArchiveReady(res) => {
                self.busy_label = None;
                match res {
                    Ok(path) => self.update(Message::OpenArchivePath(
                        path,
                        PaneSlot::Primary,
                        None,
                        None,
                    )),
                    Err(e) => {
                        self.toast = Some((e, true));
                        Task::none()
                    }
                }
            }

            Message::SwitchTab(idx) => {
                if idx < self.tabs.len() {
                    self.active_tab = idx;
                    self.category_filter = None;
                    self.search_query.clear();
                    if let Some(sel) = self
                        .active_tab()
                        .and_then(|t| t.selected_entry.clone())
                    {
                        return self.trigger_ram_preview(sel, 0);
                    }
                    self.preview = PreviewState::Empty;
                }
                Task::none()
            }

            Message::CloseTab(idx) => {
                if idx < self.tabs.len() {
                    self.tabs.remove(idx);
                    if self.active_tab >= self.tabs.len() && !self.tabs.is_empty() {
                        self.active_tab = self.tabs.len() - 1;
                    }
                    if self.tabs.is_empty() {
                        self.preview = PreviewState::Empty;
                    }
                }
                Task::none()
            }

            Message::NavigateDir(slot, dir) => {
                match slot {
                    PaneSlot::Primary => {
                        self.category_filter = None;
                        self.search_query.clear();
                        if let Some(tab) = self.active_tab_mut() {
                            tab.current_dir = dir.clone();
                            if !dir.is_empty() {
                                tab.miller_root_dir =
                                    dir.split('/').next().map(|s| s.to_string());
                            }
                        }
                    }
                    PaneSlot::Secondary => {
                        if let Some(ref mut tab) = self.secondary_tab {
                            tab.current_dir = dir;
                        }
                    }
                }
                Task::none()
            }

            Message::NavigateParent(slot) => {
                let parent = match slot {
                    PaneSlot::Primary => self
                        .active_tab()
                        .map(|t| parent_dir(&t.current_dir))
                        .unwrap_or_default(),
                    PaneSlot::Secondary => self
                        .secondary_tab
                        .as_ref()
                        .map(|t| parent_dir(&t.current_dir))
                        .unwrap_or_default(),
                };
                self.update(Message::NavigateDir(slot, parent))
            }

            Message::SelectMillerRootDir(dir) => {
                self.category_filter = None;
                self.search_query.clear();
                let hide_junk = self.hide_junk;
                let mut auto_preview = None;
                if let Some(tab) = self.active_tab_mut() {
                    tab.miller_root_dir = Some(dir.clone());
                    tab.current_dir = dir.clone();
                    let items = tab.archive.vfs.list_dir(&dir, hide_junk);
                    if let Some(first_file) = items.iter().find(|i| !i.is_dir) {
                        tab.selected_entry = Some(first_file.path.clone());
                        auto_preview = Some(first_file.path.clone());
                    }
                }
                if let Some(p) = auto_preview {
                    return self.trigger_ram_preview(p, 0);
                }
                Task::none()
            }

            Message::SelectMillerSubDir(dir) => {
                self.category_filter = None;
                self.search_query.clear();
                let hide_junk = self.hide_junk;
                let mut auto_preview = None;
                if let Some(tab) = self.active_tab_mut() {
                    tab.current_dir = dir.clone();
                    let items = tab.archive.vfs.list_dir(&dir, hide_junk);
                    if let Some(first_file) = items.iter().find(|i| !i.is_dir) {
                        tab.selected_entry = Some(first_file.path.clone());
                        auto_preview = Some(first_file.path.clone());
                    }
                }
                if let Some(p) = auto_preview {
                    return self.trigger_ram_preview(p, 0);
                }
                Task::none()
            }

            Message::SelectEntry(slot, path) => {
                match slot {
                    PaneSlot::Primary => {
                        if let Some(tab) = self.active_tab_mut() {
                            tab.selected_entry = Some(path.clone());
                        }
                        self.preview_pdf_page = 0;
                        return self.trigger_ram_preview(path, 0);
                    }
                    PaneSlot::Secondary => {
                        if let Some(ref mut tab) = self.secondary_tab {
                            tab.selected_entry = Some(path);
                        }
                    }
                }
                Task::none()
            }

            Message::SetCategoryFilter(cat) => {
                self.category_filter = cat;
                Task::none()
            }

            Message::SearchChanged(q) => {
                self.search_query = q;
                Task::none()
            }

            Message::TreemapClicked(path) => {
                let is_dir = self
                    .active_tab()
                    .and_then(|t| t.archive.vfs.get_by_path(&path))
                    .map(|n| n.is_dir)
                    .unwrap_or(false);
                if is_dir {
                    self.update(Message::NavigateDir(PaneSlot::Primary, path))
                } else {
                    self.update(Message::SelectEntry(PaneSlot::Primary, path))
                }
            }

            Message::SetEncoding(choice) => {
                if let Some(tab) = self.active_tab_mut() {
                    let path = tab.path.clone();
                    let pw = tab.password.as_ref().map(|s| s.to_string());
                    let kf = tab.keyfile.clone();
                    let new_arc = OpenedArchive::open(
                        &path,
                        pw.as_deref().map(|s| s.as_bytes()),
                        kf.as_deref(),
                        choice,
                    );
                    match new_arc {
                        Ok(opened) => {
                            let label = opened.encoding_report.applied_encoding.clone();
                            tab.archive = Arc::new(opened);
                            tab.current_dir.clear();
                            tab.selected_entry = None;
                            self.toast = Some((format!("Đã đổi bảng mã → {label}"), false));
                        }
                        Err(e) => {
                            self.toast = Some((e.to_string(), true));
                        }
                    }
                }
                Task::none()
            }

            Message::PreviewLoaded { entry_path, result } => {
                let entry_name = entry_path
                    .rsplit('/')
                    .next()
                    .unwrap_or(&entry_path)
                    .to_string();
                match result {
                    Ok(LoadedPreviewPayload::Image {
                        img,
                        mime,
                        raw_size,
                        decode_ms,
                    }) => {
                        let handle = image::Handle::from_rgba(img.width, img.height, img.rgba);
                        self.preview = PreviewState::Image {
                            entry_name,
                            handle,
                            width: img.width,
                            height: img.height,
                            mime,
                            raw_size,
                            decode_ms,
                        };
                    }
                    Ok(LoadedPreviewPayload::Pdf {
                        page,
                        raw_size,
                        decode_ms,
                    }) => {
                        let handle =
                            image::Handle::from_rgba(page.width, page.height, page.rgba);
                        self.preview_pdf_page = page.page_index;
                        self.preview = PreviewState::Pdf {
                            entry_name,
                            handle,
                            page_index: page.page_index,
                            total_pages: page.total_pages,
                            raw_size,
                            decode_ms,
                        };
                    }
                    Ok(LoadedPreviewPayload::Code {
                        text,
                        language,
                        encoding,
                        raw_size,
                        blake3_short,
                        ..
                    }) => {
                        self.preview = PreviewState::Code {
                            entry_name,
                            content: text_editor::Content::with_text(&text),
                            language,
                            encoding,
                            raw_size,
                            blake3_short,
                        };
                    }
                    Ok(LoadedPreviewPayload::Markdown {
                        text,
                        encoding,
                        raw_size,
                    }) => {
                        self.preview = PreviewState::Markdown {
                            entry_name,
                            content: markdown::Content::parse(&text),
                            encoding,
                            raw_size,
                        };
                    }
                    Ok(LoadedPreviewPayload::Hex {
                        dump,
                        raw_size,
                        blake3_short,
                    }) => {
                        self.preview = PreviewState::Hex {
                            entry_name,
                            dump,
                            raw_size,
                            blake3_short,
                        };
                    }
                    Ok(LoadedPreviewPayload::Info { title, detail, .. }) => {
                        self.preview = PreviewState::Info {
                            entry_name,
                            title,
                            detail,
                        };
                    }
                    Err(error) => {
                        self.preview = PreviewState::Error { entry_name, error };
                    }
                }
                Task::none()
            }

            Message::PdfPrevPage => {
                if self.preview_pdf_page > 0 {
                    let next = self.preview_pdf_page - 1;
                    if let Some(sel) = self.active_tab().and_then(|t| t.selected_entry.clone()) {
                        return self.trigger_ram_preview(sel, next);
                    }
                }
                Task::none()
            }

            Message::PdfNextPage => {
                let next = self.preview_pdf_page + 1;
                if let Some(sel) = self.active_tab().and_then(|t| t.selected_entry.clone()) {
                    return self.trigger_ram_preview(sel, next);
                }
                Task::none()
            }

            Message::CodeEditorAction(action) => {
                // Keep code preview strictly read-only while allowing scroll/selection/copy!
                if !action.is_edit() {
                    if let PreviewState::Code { content, .. } = &mut self.preview {
                        content.perform(action);
                    }
                }
                Task::none()
            }

            Message::MarkdownLinkClicked(_) => Task::none(),

            Message::PickSmartExtractAll => Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .set_title("Chọn thư mục giải nén thông minh")
                        .pick_folder()
                        .await
                        .map(|h| h.path().to_path_buf())
                },
                |picked| match picked {
                    Some(dir) => Message::RunExtract {
                        dest_dir: dir,
                        selected_only: false,
                    },
                    None => Message::BackdropApplied,
                },
            ),

            Message::PickExtractSelected => Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .set_title("Chọn thư mục giải nén tệp đang chọn")
                        .pick_folder()
                        .await
                        .map(|h| h.path().to_path_buf())
                },
                |picked| match picked {
                    Some(dir) => Message::RunExtract {
                        dest_dir: dir,
                        selected_only: true,
                    },
                    None => Message::BackdropApplied,
                },
            ),

            Message::RunExtract {
                dest_dir,
                selected_only,
            } => {
                let Some(tab) = self.active_tab() else {
                    return Task::none();
                };
                let archive = tab.archive.clone();
                let selected = if selected_only {
                    tab.selected_entry.clone().map(|s| vec![s])
                } else {
                    None
                };
                let opts = ExtractOptions {
                    mode: if selected_only {
                        SmartExtractMode::Direct
                    } else {
                        SmartExtractMode::Smart
                    },
                    password: tab.password.clone(),
                    keyfile_path: tab.keyfile.clone(),
                    strip_os_junk: self.hide_junk,
                    threads: self.thread_count,
                    ..Default::default()
                };
                self.busy_label = Some(tr(self.lang).extracting_now.to_string());
                let sink_arc = self.progress_shared.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let sink = LiveProgressSink(sink_arc);
                            archive
                                .extract(
                                    selected.as_deref(),
                                    &dest_dir,
                                    &opts,
                                    "ui-extract",
                                    &sink,
                                    &CancelToken::new(),
                                )
                                .map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    Message::ExtractFinished,
                )
            }

            Message::ExtractFinished(res) => {
                self.busy_label = None;
                match res {
                    Ok(rep) => {
                        self.toast = Some((
                            format!(
                                "Giải nén xong {} tệp ({}) trong {} ms → {}",
                                rep.files_extracted,
                                format_bytes(rep.bytes_written),
                                rep.elapsed_ms,
                                rep.output_dir
                            ),
                            false,
                        ));
                    }
                    Err(e) => self.toast = Some((format!("Lỗi giải nén: {e}"), true)),
                }
                Task::none()
            }

            Message::RewriteUtf8Zip => {
                let Some(tab) = self.active_tab() else {
                    return Task::none();
                };
                if !tab.archive.driver.format().supports_rewrite_utf8() {
                    self.toast = Some(("Tính năng lưu UTF-8 không nén lại chỉ hỗ trợ tệp .zip".into(), true));
                    return Task::none();
                }
                let src = tab.path.clone();
                let stem = src
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "archive".to_string());
                let out = src.with_file_name(format!("{stem}_UTF8.zip"));
                let decoded = tab.archive.decoded_paths.clone();
                self.busy_label = Some("Đang ghi lại ZIP chuẩn UTF-8 NFC...".to_string());
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let fixed = rewrite_zip_utf8(&src, &decoded, &out)
                                .map_err(|e| e.to_string())?;
                            Ok((out, fixed))
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    Message::RewriteUtf8Finished,
                )
            }

            Message::RewriteUtf8Finished(res) => {
                self.busy_label = None;
                match res {
                    Ok((out, count)) => {
                        self.toast = Some((
                            format!("Đã lưu bản ZIP chuẩn UTF-8 ({count} mục) → {}", out.display()),
                            false,
                        ));
                    }
                    Err(e) => self.toast = Some((format!("Lỗi ghi UTF-8 ZIP: {e}"), true)),
                }
                Task::none()
            }

            Message::VerifyIntegrity => {
                let Some(tab) = self.active_tab() else {
                    return Task::none();
                };
                let archive = tab.archive.clone();
                let pw = tab.password.clone();
                let sink_arc = self.progress_shared.clone();
                self.busy_label = Some(tr(self.lang).verifying_now.to_string());
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let sink = LiveProgressSink(sink_arc);
                            archive
                                .verify(
                                    pw.as_deref().map(|s| s.as_bytes()),
                                    "ui-verify",
                                    &sink,
                                    &CancelToken::new(),
                                )
                                .map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    Message::VerifyFinished,
                )
            }

            Message::VerifyFinished(res) => {
                self.busy_label = None;
                match res {
                    Ok(rep) => {
                        if rep.ok {
                            self.toast = Some((
                                format!(
                                    "Toàn vẹn 100% ✓ ({} tệp, {}, {} ms)",
                                    rep.files_checked,
                                    format_bytes(rep.bytes_checked),
                                    rep.elapsed_ms
                                ),
                                false,
                            ));
                        } else {
                            self.toast = Some((
                                format!("Phát hiện {} lỗi toàn vẹn!", rep.failures.len()),
                                true,
                            ));
                        }
                    }
                    Err(e) => self.toast = Some((format!("Lỗi kiểm tra: {e}"), true)),
                }
                Task::none()
            }

            Message::OpenCreateModal(fmt) => {
                self.create_form.format = fmt;
                self.modal = ActiveModal::CreateArchive;
                Task::none()
            }

            Message::CloseModal => {
                self.modal = ActiveModal::None;
                Task::none()
            }

            Message::CreateAddFiles => Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .set_title("Chọn các tệp cần nén")
                        .pick_files()
                        .await
                        .map(|list| list.into_iter().map(|h| h.path().to_path_buf()).collect())
                        .unwrap_or_default()
                },
                Message::CreateInputsPicked,
            ),

            Message::CreateAddFolder => Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .set_title("Chọn thư mục cần nén")
                        .pick_folder()
                        .await
                        .map(|h| vec![h.path().to_path_buf()])
                        .unwrap_or_default()
                },
                Message::CreateInputsPicked,
            ),

            Message::CreateInputsPicked(paths) => {
                for p in paths {
                    if !self.create_form.inputs.contains(&p) {
                        self.create_form.inputs.push(p);
                    }
                }
                Task::none()
            }

            Message::CreateFormatChanged(fmt) => {
                self.create_form.format = fmt;
                Task::none()
            }

            Message::CreateLevelChanged(lvl) => {
                self.create_form.level = lvl;
                Task::none()
            }

            Message::CreateArgonPresetChanged(preset) => {
                self.create_form.argon_preset = preset;
                Task::none()
            }

            Message::CreatePasswordChanged(pw) => {
                self.create_form.password = pw;
                Task::none()
            }

            Message::CreatePickKeyfile => Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .set_title("Chọn tệp khóa 2FA cho Két sắt .mpk")
                        .pick_file()
                        .await
                        .map(|h| h.path().to_path_buf())
                },
                Message::CreateKeyfilePicked,
            ),

            Message::CreateKeyfilePicked(kf) => {
                self.create_form.keyfile_path = kf;
                Task::none()
            }

            Message::CreateSubmit => {
                let default_ext = match self.create_form.format {
                    CreateFormat::Zip | CreateFormat::ZipZstd => "Archive_MinPack.zip",
                    CreateFormat::TarZst => "Archive_MinPack.tar.zst",
                    CreateFormat::TarGz => "Archive_MinPack.tar.gz",
                    CreateFormat::TarXz => "Archive_MinPack.tar.xz",
                    CreateFormat::SevenZ => "Archive_MinPack.7z",
                    CreateFormat::MpkVault => "KetSat_MinPack.mpk",
                };
                let name = default_ext.to_string();
                Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .set_title("Lưu kho nén mới")
                            .set_file_name(&name)
                            .save_file()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::CreateOutputPicked,
                )
            }

            Message::CreateOutputPicked(maybe_out) => {
                let Some(out_path) = maybe_out else {
                    return Task::none();
                };
                let inputs = self.create_form.inputs.clone();
                let opts = CompressOptions {
                    format: self.create_form.format,
                    level: self.create_form.level,
                    threads: self.thread_count,
                    password: (!self.create_form.password.is_empty())
                        .then(|| Zeroizing::new(self.create_form.password.clone())),
                    keyfile_path: self.create_form.keyfile_path.clone(),
                    encrypt_headers: true,
                    argon2_preset: self.create_form.argon_preset,
                    skip_os_junk: self.hide_junk,
                };
                self.modal = ActiveModal::None;
                self.busy_label = Some(tr(self.lang).compressing_now.to_string());
                let sink_arc = self.progress_shared.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let sink = LiveProgressSink(sink_arc);
                            create_archive(
                                &inputs,
                                &out_path,
                                &opts,
                                "ui-create",
                                &sink,
                                &CancelToken::new(),
                            )
                            .map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    Message::CreateFinished,
                )
            }

            Message::CreateFinished(res) => {
                self.busy_label = None;
                self.create_form.password.clear();
                match res {
                    Ok(rep) => {
                        self.toast = Some((
                            format!(
                                "Tạo kho thành công: {} tệp ({} → {}, −{:.1}%) trong {} ms",
                                rep.files_archived,
                                format_bytes(rep.input_bytes),
                                format_bytes(rep.output_bytes),
                                rep.ratio_percent.max(0.0),
                                rep.elapsed_ms
                            ),
                            false,
                        ));
                    }
                    Err(e) => self.toast = Some((format!("Lỗi nén kho: {e}"), true)),
                }
                Task::none()
            }

            Message::UnlockPasswordChanged(pw) => {
                self.unlock_password = pw;
                Task::none()
            }

            Message::UnlockPickKeyfile => Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .set_title("Chọn tệp khóa 2FA")
                        .pick_file()
                        .await
                        .map(|h| h.path().to_path_buf())
                },
                Message::UnlockKeyfilePicked,
            ),

            Message::UnlockKeyfilePicked(kf) => {
                self.unlock_keyfile = kf;
                Task::none()
            }

            Message::UnlockSubmit => {
                if let ActiveModal::UnlockArchive { path, slot, .. } = &self.modal {
                    let p = path.clone();
                    let s = slot.clone();
                    let pw = Some(self.unlock_password.clone());
                    let kf = self.unlock_keyfile.clone();
                    return self.update(Message::OpenArchivePath(p, s, pw, kf));
                }
                Task::none()
            }

            Message::ToggleCommandPalette => {
                self.modal = match self.modal {
                    ActiveModal::CommandPalette => ActiveModal::None,
                    _ => {
                        self.cmd_query.clear();
                        ActiveModal::CommandPalette
                    }
                };
                Task::none()
            }

            Message::CommandQueryChanged(q) => {
                self.cmd_query = q;
                Task::none()
            }

            Message::RunCommandIndex(idx) => {
                let cmds = build_palette_commands(self);
                self.modal = ActiveModal::None;
                if let Some(cmd) = cmds.into_iter().nth(idx) {
                    return self.update(cmd.message);
                }
                Task::none()
            }

            Message::CheckForUpdates(manual) => {
                if matches!(self.update_state, UpdateState::Checking | UpdateState::Downloading { .. }) {
                    return Task::none();
                }
                self.update_state = UpdateState::Checking;
                if manual {
                    self.toast = Some((tr(self.lang).update_checking.to_string(), false));
                }
                let skipped = self.settings.skipped_version.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let exe = std::env::current_exe().unwrap_or_default();
                            let mode = detect_install_mode(&exe);
                            check_official_update(
                                env!("CARGO_PKG_VERSION"),
                                mode,
                                skipped.as_deref(),
                                manual,
                            )
                            .map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    move |result| Message::UpdateCheckFinished { manual, result },
                )
            }

            Message::UpdateCheckFinished { manual, result } => {
                self.settings.last_checked_unix = Some(chrono::Utc::now().timestamp());
                self.persist_settings();

                match result {
                    Ok(CheckOutcome::UpdateAvailable(offer)) => {
                        let notes_vi = markdown::Content::parse(if offer.manifest.notes_vi.is_empty() {
                            &offer.manifest.notes_en
                        } else {
                            &offer.manifest.notes_vi
                        });
                        let notes_en = markdown::Content::parse(if offer.manifest.notes_en.is_empty() {
                            &offer.manifest.notes_vi
                        } else {
                            &offer.manifest.notes_en
                        });
                        let ver = offer.manifest.version.clone();
                        self.update_state = UpdateState::Available {
                            offer,
                            notes_vi,
                            notes_en,
                        };
                        if manual {
                            self.modal = ActiveModal::Update;
                        } else {
                            self.toast = Some((
                                match self.lang {
                                    Language::Vi => format!("Có bản cập nhật mới MinPack v{ver} (Ed25519 ✓)"),
                                    Language::En => format!("MinPack v{ver} update available (Ed25519 ✓)"),
                                },
                                false,
                            ));
                        }
                    }
                    Ok(CheckOutcome::UpToDate { current_version }) => {
                        self.update_state = UpdateState::Idle;
                        if manual {
                            self.toast = Some((
                                format!("{} (v{current_version}) ✓", tr(self.lang).update_up_to_date),
                                false,
                            ));
                        }
                    }
                    Ok(CheckOutcome::Skipped { .. }) => {
                        self.update_state = UpdateState::Idle;
                    }
                    Err(err) => {
                        self.update_state = UpdateState::Error(err.clone());
                        if manual {
                            self.toast = Some((format!("Update check: {err}"), true));
                        }
                    }
                }
                Task::none()
            }

            Message::OpenUpdateModal => {
                if matches!(
                    self.update_state,
                    UpdateState::Available { .. } | UpdateState::Downloading { .. }
                ) {
                    self.modal = ActiveModal::Update;
                } else {
                    return self.update(Message::CheckForUpdates(true));
                }
                Task::none()
            }

            Message::StartUpdateDownload => {
                let prev = std::mem::replace(&mut self.update_state, UpdateState::Idle);
                let UpdateState::Available {
                    offer,
                    notes_vi,
                    notes_en,
                } = prev
                else {
                    self.update_state = prev;
                    return Task::none();
                };

                let total = offer.artifact.size_bytes;
                let artifact = offer.artifact.clone();
                let offer_clone = offer.clone();
                let cancel = CancelToken::new();
                self.update_cancel = Some(cancel.clone());
                {
                    let mut p = self.update_progress.lock();
                    p.bytes_done = 0;
                    p.total_bytes = total;
                    p.speed_bps = 0;
                }
                self.update_state = UpdateState::Downloading {
                    offer,
                    notes_vi,
                    notes_en,
                    done: 0,
                    total,
                    speed_bps: 0,
                };
                let prog_arc = self.update_progress.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let staging = update_staging_root()
                                .join(format!("v{}", offer_clone.manifest.version));
                            let path = download_verified_artifact(
                                &artifact,
                                &staging,
                                true,
                                &cancel,
                                |p| {
                                    *prog_arc.lock() = p;
                                },
                            )
                            .map_err(|e| e.to_string())?;
                            Ok((path, offer_clone))
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    Message::UpdateDownloadFinished,
                )
            }

            Message::CancelUpdateDownload => {
                if let Some(tok) = self.update_cancel.take() {
                    tok.cancel();
                }
                Task::none()
            }

            Message::PollUpdateDownload => {
                let snap = *self.update_progress.lock();
                if let UpdateState::Downloading {
                    done,
                    total,
                    speed_bps,
                    ..
                } = &mut self.update_state
                {
                    *done = snap.bytes_done;
                    *total = snap.total_bytes;
                    *speed_bps = snap.speed_bps;
                }
                Task::none()
            }

            Message::UpdateDownloadFinished(res) => {
                self.update_cancel = None;
                match res {
                    Ok((downloaded_path, offer)) => {
                        let exe = std::env::current_exe().unwrap_or_default();
                        match launch_update_apply(
                            &downloaded_path,
                            offer.install_mode,
                            &exe,
                            env!("CARGO_PKG_VERSION"),
                            true,
                        ) {
                            Ok(()) => {
                                // Cleanly exit current process so setup/swapper replaces binary & relaunches!
                                return iced::exit();
                            }
                            Err(e) => {
                                self.toast = Some((format!("Lỗi áp dụng bản cập nhật: {e}"), true));
                                self.update_state = UpdateState::Error(e.to_string());
                            }
                        }
                    }
                    Err(err) => {
                        // Restore Available state if cancelled or failed
                        let prev = std::mem::replace(&mut self.update_state, UpdateState::Idle);
                        if let UpdateState::Downloading {
                            offer,
                            notes_vi,
                            notes_en,
                            ..
                        } = prev
                        {
                            self.update_state = UpdateState::Available {
                                offer,
                                notes_vi,
                                notes_en,
                            };
                        }
                        self.toast = Some((format!("Cập nhật: {err}"), true));
                    }
                }
                Task::none()
            }

            Message::SkipAvailableVersion => {
                if let UpdateState::Available { offer, .. } = &self.update_state {
                    let ver = offer.manifest.version.clone();
                    self.settings.skipped_version = Some(ver.clone());
                    self.persist_settings();
                    self.toast = Some((format!("Đã bỏ qua phiên bản v{ver}"), false));
                }
                self.update_state = UpdateState::Idle;
                self.modal = ActiveModal::None;
                Task::none()
            }

            Message::ToggleAutoCheckUpdates => {
                self.settings.auto_check_updates = !self.settings.auto_check_updates;
                self.persist_settings();
                Task::none()
            }

            Message::OpenReleasePage(url) => {
                #[cfg(windows)]
                {
                    let _ = std::process::Command::new("cmd")
                        .args(["/C", "start", "", &url])
                        .spawn();
                }
                Task::none()
            }

            Message::DismissToast => {
                self.toast = None;
                Task::none()
            }
        }
    }

    fn handle_shortcut(&mut self, key: Key, modifiers: Modifiers) -> Task<Message> {
        if key == Key::Named(keyboard::key::Named::Escape) {
            if !matches!(self.modal, ActiveModal::None) {
                self.modal = ActiveModal::None;
                return Task::none();
            }
        }
        if modifiers.control() {
            if let Key::Character(ref c) = key {
                let ch = c.to_ascii_lowercase();
                if ch == "k" {
                    return self.update(Message::ToggleCommandPalette);
                }
                if ch == "o" {
                    return self.update(Message::PickOpenArchive(PaneSlot::Primary));
                }
                if ch == "t" && modifiers.shift() {
                    return self.update(Message::CycleTheme);
                }
                if ch == "u" {
                    return self.update(Message::RewriteUtf8Zip);
                }
                if ch == "e" {
                    return self.update(Message::PickSmartExtractAll);
                }
            }
        }
        if modifiers.alt() {
            if let Key::Character(ref c) = key {
                match c.as_str() {
                    "1" => return self.update(Message::SelectLayout(LayoutMode::MillerColumns)),
                    "2" => return self.update(Message::SelectLayout(LayoutMode::TreemapList)),
                    "3" => return self.update(Message::SelectLayout(LayoutMode::SwissEditorial)),
                    "4" => return self.update(Message::SelectLayout(LayoutMode::DualPane)),
                    _ => {}
                }
            }
        }
        Task::none()
    }

    fn trigger_ram_preview(&mut self, entry_path: String, pdf_page: usize) -> Task<Message> {
        let Some(tab) = self.active_tab() else {
            return Task::none();
        };
        let Some(node) = tab.archive.vfs.get_by_path(&entry_path).cloned() else {
            return Task::none();
        };
        if node.is_dir {
            return Task::none();
        }
        let Some(entry_id) = node.entry_id else {
            return Task::none();
        };

        let archive = tab.archive.clone();
        let password = tab.password.clone();
        let name = node.name.clone();
        let raw_size = node.size;
        self.preview = PreviewState::Loading {
            entry_name: name.clone(),
        };

        Task::perform(
            async move {
                let ep = entry_path.clone();
                let res = tokio::task::spawn_blocking(move || {
                    let t0 = Instant::now();
                    // Read up to 24 MiB strictly inside RAM (0 temp files!)
                    let max_bytes = 24 * 1024 * 1024;
                    let bytes = archive
                        .read_entry_cached(
                            entry_id,
                            password.as_deref().map(|s| s.as_bytes()),
                            max_bytes,
                        )
                        .map_err(|e| e.to_string())?;

                    let sample_len = bytes.len().min(8192);
                    let (kind, mime, lang) = classify_preview(&name, &bytes[..sample_len]);
                    let b3 = blake3::hash(&bytes).to_hex();
                    let blake3_short = format!("{}…{}", &b3[..6], &b3[b3.len() - 4..]);

                    match kind {
                        PreviewKind::Image => {
                            let img = decode_image_rgba(&bytes, &mime, 1440)
                                .map_err(|e| e.to_string())?;
                            Ok(LoadedPreviewPayload::Image {
                                img,
                                mime,
                                raw_size,
                                decode_ms: t0.elapsed().as_millis() as u64,
                            })
                        }
                        PreviewKind::Pdf => {
                            let page = render_pdf_page_rgba(&bytes, pdf_page, 1100, None)
                                .map_err(|e| e.to_string())?;
                            Ok(LoadedPreviewPayload::Pdf {
                                page,
                                raw_size,
                                decode_ms: t0.elapsed().as_millis() as u64,
                            })
                        }
                        PreviewKind::Markdown => {
                            let slice = &bytes[..bytes.len().min(512 * 1024)];
                            let (text, encoding) = decode_preview_text(slice, None);
                            Ok(LoadedPreviewPayload::Markdown {
                                text,
                                encoding,
                                raw_size,
                            })
                        }
                        PreviewKind::Code | PreviewKind::Json | PreviewKind::Csv => {
                            let slice = &bytes[..bytes.len().min(256 * 1024)];
                            let (text, encoding) = decode_preview_text(slice, None);
                            Ok(LoadedPreviewPayload::Code {
                                text,
                                language: lang.unwrap_or_else(|| "txt".to_string()),
                                encoding,
                                raw_size,
                                blake3_short,
                            })
                        }
                        PreviewKind::NestedArchive => Ok(LoadedPreviewPayload::Info {
                            title: "Kho nén lồng nhau (Nested Archive)".to_string(),
                            detail: format!(
                                "Dung lượng: {} • BLAKE3: {blake3_short} • Giải nén tệp này để mở trực tiếp.",
                                format_bytes(raw_size)
                            ),
                        }),
                        PreviewKind::Audio | PreviewKind::Video => Ok(LoadedPreviewPayload::Info {
                            title: format!("Đa phương tiện ({mime})"),
                            detail: format!(
                                "Dung lượng: {} • BLAKE3: {blake3_short}",
                                format_bytes(raw_size)
                            ),
                        }),
                        PreviewKind::Hex => {
                            let dump = format_hex_dump(&bytes[..bytes.len().min(4096)]);
                            Ok(LoadedPreviewPayload::Hex {
                                dump,
                                raw_size,
                                blake3_short,
                            })
                        }
                    }
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
                (ep, res)
            },
            |(entry_path, result)| Message::PreviewLoaded { entry_path, result },
        )
    }
}

fn parent_dir(path: &str) -> String {
    path.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default()
}

fn format_hex_dump(bytes: &[u8]) -> String {
    let mut out = String::new();
    for (idx, chunk) in bytes.chunks(16).enumerate() {
        out.push_str(&format!("{:06X}  ", idx * 16));
        for i in 0..16 {
            if let Some(b) = chunk.get(i) {
                out.push_str(&format!("{b:02X} "));
            } else {
                out.push_str("   ");
            }
            if i == 7 {
                out.push(' ');
            }
        }
        out.push_str(" |");
        for &b in chunk {
            let ch = if (0x20..=0x7E).contains(&b) {
                b as char
            } else {
                '.'
            };
            out.push(ch);
        }
        out.push_str("|\n");
    }
    out
}
