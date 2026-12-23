//! Core Elm boot, update dispatcher, and adaptive Subscription scheduler.

pub mod archive;
pub mod navigation;
pub mod preview;
pub mod shortcuts;
pub mod update;

use crate::i18n::{Language, tr};
use crate::message::{Message, PaneSlot};
use crate::platform::{win_effects, win_shell};
use crate::state::{
    ActiveModal, CachedFileList, ContextMenuState, CreateArchiveForm, DualDiffSnapshot,
    ExtractOptionsForm, MinPackApp, PreviewState, PropertiesState, PropertiesTarget, SecondaryPane,
    SharedProgress, SortColumn, SortDir, StartupAction, UpdateState,
};
use crate::telemetry::cpu_win32::CpuTelemetrySampler;
use crate::theme::{LayoutMode, ThemePreset};
use crate::views::view_root;
use iced::keyboard::Modifiers;
use iced::{Element, Point, Subscription, Task, Theme, event, time, window};
use minpack_core::{OverwritePolicy, SmartExtractMode, num_threads_default};
use minpack_updater::{AppSettings, DownloadProgress, compute_dual_hashes, encode_hex};
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;
use zeroize::Zeroizing;

pub fn parse_glass_mode(s: &str) -> Option<minstudio_ui::ThemeMode> {
    match s {
        "VisionGlass" => Some(minstudio_ui::ThemeMode::VisionGlass),
        "VisionGlassLight" => Some(minstudio_ui::ThemeMode::VisionGlassLight),
        "ObsidianAurora" => Some(minstudio_ui::ThemeMode::ObsidianAurora),
        "LuminousPearl" => Some(minstudio_ui::ThemeMode::LuminousPearl),
        "OpticalLite" => Some(minstudio_ui::ThemeMode::OpticalLite),
        _ => None,
    }
}

pub fn glass_mode_to_str(m: minstudio_ui::ThemeMode) -> &'static str {
    match m {
        minstudio_ui::ThemeMode::VisionGlass => "VisionGlass",
        minstudio_ui::ThemeMode::VisionGlassLight => "VisionGlassLight",
        minstudio_ui::ThemeMode::ObsidianAurora => "ObsidianAurora",
        minstudio_ui::ThemeMode::LuminousPearl => "LuminousPearl",
        minstudio_ui::ThemeMode::OpticalLite => "OpticalLite",
    }
}

pub fn parse_blur_mode(s: &str) -> Option<minstudio_ui::BackdropBlurMode> {
    match s {
        "Win11Acrylic" => Some(minstudio_ui::BackdropBlurMode::Win11Acrylic),
        "ClearGlass" => Some(minstudio_ui::BackdropBlurMode::ClearGlass),
        _ => None,
    }
}

pub fn blur_mode_to_str(b: minstudio_ui::BackdropBlurMode) -> &'static str {
    match b {
        minstudio_ui::BackdropBlurMode::Win11Acrylic => "Win11Acrylic",
        minstudio_ui::BackdropBlurMode::ClearGlass => "ClearGlass",
    }
}

fn parse_extract_mode(s: &str) -> SmartExtractMode {
    match s {
        "direct" => SmartExtractMode::Direct,
        "subfolder" => SmartExtractMode::IntoSubfolder,
        _ => SmartExtractMode::Smart,
    }
}

pub fn extract_mode_to_str(m: SmartExtractMode) -> &'static str {
    match m {
        SmartExtractMode::Smart => "smart",
        SmartExtractMode::Direct => "direct",
        SmartExtractMode::IntoSubfolder => "subfolder",
    }
}

fn parse_overwrite(s: &str) -> OverwritePolicy {
    match s {
        "skip" => OverwritePolicy::Skip,
        "rename" => OverwritePolicy::Rename,
        _ => OverwritePolicy::Overwrite,
    }
}

pub fn overwrite_to_str(o: OverwritePolicy) -> &'static str {
    match o {
        OverwritePolicy::Overwrite => "overwrite",
        OverwritePolicy::Skip => "skip",
        OverwritePolicy::Rename => "rename",
    }
}

impl MinPackApp {
    pub fn boot(startup: StartupAction, updated_from: Option<String>) -> (Self, Task<Message>) {
        let settings = AppSettings::load_default();
        let theme = ThemePreset::from_key(&settings.theme);
        let layout = LayoutMode::from_key(&settings.layout);
        let lang = if settings.language.eq_ignore_ascii_case("en") {
            Language::En
        } else {
            Language::Vi
        };
        let hide_junk = settings.hide_os_junk;
        let default_threads = settings
            .threads
            .filter(|&t| t > 0)
            .unwrap_or_else(num_threads_default)
            .clamp(1, 64);

        let mut cpu_sampler = CpuTelemetrySampler::new();
        let initial_loads = cpu_sampler.sample_per_core(default_threads.min(16));
        // Real zero baseline — never fake throughput wave ramps!
        let initial_wave = vec![0.0_f32; 24];

        let welcome_toast = updated_from.map(|prev| {
            let cur = env!("CARGO_PKG_VERSION");
            let msg = match lang {
                Language::Vi => format!("Đã cập nhật thành công MinPack v{prev} → v{cur} ✓"),
                Language::En => format!("Successfully updated MinPack v{prev} → v{cur} ✓"),
            };
            (msg, false)
        });

        let should_auto = settings.should_auto_check(chrono::Utc::now().timestamp());
        let extract_form = ExtractOptionsForm {
            dest_dir: std::path::PathBuf::new(),
            selected_only: false,
            mode: parse_extract_mode(&settings.default_extract_mode),
            overwrite: parse_overwrite(&settings.default_overwrite),
            strip_os_junk: hide_junk,
            allow_high_ratio: false,
            restore_mtime: true,
            flat_extract: false,
            threads: default_threads,
        };
        let init_win_size = (
            settings
                .window_width
                .unwrap_or(1380.0)
                .clamp(1040.0, 3840.0)
                .round() as u32,
            settings
                .window_height
                .unwrap_or(840.0)
                .clamp(680.0, 2160.0)
                .round() as u32,
        );

        let initial_glass_mode = settings
            .glass_mode
            .as_deref()
            .and_then(parse_glass_mode)
            .unwrap_or(if theme.is_dark() {
                minstudio_ui::ThemeMode::VisionGlass
            } else {
                minstudio_ui::ThemeMode::VisionGlassLight
            });
        let mut initial_glass = minstudio_ui::GlassSettings::balanced()
            .with_menu_expanded_frost(settings.menu_expanded_frost.unwrap_or(0.92));
        if let Some(bf) = settings.backdrop_frost {
            initial_glass = initial_glass.with_backdrop_frost(bf);
        }
        if let Some(bm) = settings.blur_mode.as_deref().and_then(parse_blur_mode) {
            initial_glass.blur_mode = bm;
        }
        let layout_preset =
            minstudio_ui::LayoutPreset::default_for_app(minstudio_ui::AppId::MinPack);
        let initial_dock = match settings.dock_pinned {
            Some(pinned) => minstudio_ui::FloatingDockState::new(pinned),
            None => layout_preset.initial_dock_state(),
        };
        let initial_inspector_open = settings.inspector_open.unwrap_or(true);

        let mut app = Self {
            theme,
            layout,
            lang,
            hide_junk,
            thread_count: default_threads,
            glass_mode: initial_glass_mode,
            backdrop_status: minstudio_ui::BackdropStatus::Disabled,
            glass: initial_glass,
            layout_preset,
            dock: initial_dock,
            inspector_open: initial_inspector_open,
            cursor_norm: [-1.0, -1.0],
            cursor_pos: Point::ORIGIN,
            context_menu: None,
            window_focused: true,
            window_size: init_win_size,
            modifiers: Modifiers::empty(),

            tabs: Vec::new(),
            active_tab: 0,
            secondary: SecondaryPane::Empty,
            dual_diff_cache: DualDiffSnapshot::default(),

            category_filter: None,
            search_query: String::new(),
            sort_col: SortColumn::Name,
            sort_dir: SortDir::Asc,
            file_list_cache: CachedFileList::default(),
            file_list_scroll_y: 0.0,
            file_list_viewport_h: 600.0,

            preview: PreviewState::Empty,
            preview_source: PaneSlot::Primary,
            preview_pdf_page: 0,
            preview_pdf_zoom: 1.0,
            preview_request_id: 0,

            thumbnails: HashMap::new(),
            thumb_lru: VecDeque::new(),
            thumb_inflight: HashSet::new(),

            modal: ActiveModal::None,
            cmd_query: String::new(),
            palette_selected_idx: 0,
            create_form: CreateArchiveForm::default(),
            extract_form,
            unlock_password: Zeroizing::new(String::new()),
            unlock_keyfile: None,

            is_file_hovered: false,
            busy_label: None,
            active_cancel: None,
            live_progress: SharedProgress::default(),
            peak_speed_bps: 0,
            core_loads: initial_loads,
            cpu_sampler,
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

        let mut tasks = vec![win_effects::apply_vision_backdrop(
            app.glass_mode,
            app.glass.blur_mode,
            Message::BackdropStatusUpdated,
        )];
        if app.settings.window_maximized {
            tasks.push(window::oldest().then(|maybe_id| match maybe_id {
                Some(id) => window::maximize(id, true),
                None => Task::none(),
            }));
        }

        match startup {
            StartupAction::OpenPaths(paths) => {
                for path in paths {
                    if crate::state::tabs::looks_like_archive_path(&path) {
                        tasks.push(archive::spawn_open_archive(
                            path,
                            PaneSlot::Primary,
                            None,
                            None,
                        ));
                    }
                }
            }
            StartupAction::SmartExtract(paths) if !paths.is_empty() => {
                tasks.push(archive::spawn_quick_shell_extract(
                    &mut app,
                    paths,
                    SmartExtractMode::Smart,
                ));
            }
            StartupAction::ExtractSubfolder(paths) if !paths.is_empty() => {
                tasks.push(archive::spawn_quick_shell_extract(
                    &mut app,
                    paths,
                    SmartExtractMode::IntoSubfolder,
                ));
            }
            StartupAction::FixUtf8(paths) if !paths.is_empty() => {
                tasks.push(archive::spawn_quick_shell_fix_utf8(&mut app, paths));
            }
            StartupAction::Verify(paths) if !paths.is_empty() => {
                tasks.push(archive::spawn_quick_shell_verify(&mut app, paths));
            }
            StartupAction::SmartExtract(_)
            | StartupAction::ExtractSubfolder(_)
            | StartupAction::FixUtf8(_)
            | StartupAction::Verify(_) => {}
            StartupAction::CreateVault(paths) => {
                app.create_form
                    .reset_for(minpack_core::CreateFormat::MpkVault, paths);
                app.modal = ActiveModal::CreateArchive;
            }
            StartupAction::QuickCompress {
                format,
                out,
                inputs,
            } => {
                tasks.push(archive::spawn_quick_shell_compress(
                    &mut app, format, out, inputs,
                ));
            }
        }

        if should_auto {
            tasks.push(Task::done(Message::CheckForUpdates(false)));
        }

        (app, Task::batch(tasks))
    }

    pub fn title(&self) -> String {
        let t = tr(self.lang);
        if let Some(tab) = self.active_tab() {
            format!("{} — {} ({})", tab.title, t.app_title, self.theme.name())
        } else {
            format!("{} — {}", t.app_title, self.theme.name())
        }
    }

    pub fn iced_theme(&self) -> Theme {
        self.studio_theme().iced_theme()
    }

    pub fn style(&self, _theme: &Theme) -> iced::theme::Style {
        self.studio_theme().application_style()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            event::listen().map(Message::SystemEvent),
            window::close_requests().map(Message::WindowCloseRequested),
        ];

        if self.dock.is_animating() {
            subs.push(time::every(Duration::from_millis(16)).map(|_| Message::DockTick(0.016)));
        }

        // Animate WGSL shader ONLY when window is focused and either on Welcome screen or Obsidian Prism layout
        let shader_visible = !self.glass_mode.is_lite()
            && (self.tabs.is_empty()
                || (self.layout == LayoutMode::TreemapList
                    && self.theme == ThemePreset::ObsidianPrism));
        if self.window_focused && shader_visible {
            subs.push(time::every(Duration::from_millis(33)).map(|_| Message::AnimationTick));
        }

        // Real Win32 per-core CPU telemetry every 500ms ONLY when focused & telemetry inspector is visible
        if self.window_focused && (self.inspector_open || self.layout == LayoutMode::MillerColumns)
        {
            subs.push(time::every(Duration::from_millis(500)).map(|_| Message::TelemetryTick));
        }

        if self.busy_label.is_some() {
            subs.push(time::every(Duration::from_millis(60)).map(|_| Message::PollProgress));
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
            Message::BackdropStatusUpdated(status) => {
                self.backdrop_status = status;
                Task::none()
            }
            Message::SetGlassMode(mode) => {
                self.glass_mode = mode;
                if mode == minstudio_ui::ThemeMode::VisionGlassLight
                    || mode == minstudio_ui::ThemeMode::LuminousPearl
                {
                    self.theme = ThemePreset::SwissPorcelain;
                } else if self.theme == ThemePreset::SwissPorcelain {
                    self.theme = ThemePreset::ObsidianPrism;
                }
                self.settings.theme = self.theme.to_key().to_string();
                self.settings.glass_mode = Some(glass_mode_to_str(mode).to_string());
                self.save_settings_quietly();
                win_effects::apply_vision_backdrop(
                    self.glass_mode,
                    self.glass.blur_mode,
                    Message::BackdropStatusUpdated,
                )
            }
            Message::SetGlassPreset(preset) => {
                self.glass = preset;
                self.settings.backdrop_frost = Some(self.glass.backdrop_frost);
                self.settings.menu_expanded_frost = Some(self.glass.menu_expanded_frost);
                self.settings.blur_mode = Some(blur_mode_to_str(self.glass.blur_mode).to_string());
                self.save_settings_quietly();
                win_effects::apply_vision_backdrop(
                    self.glass_mode,
                    self.glass.blur_mode,
                    Message::BackdropStatusUpdated,
                )
            }
            Message::SetBackdropFrost(val) => {
                self.glass = self.glass.with_backdrop_frost(val);
                self.settings.backdrop_frost = Some(self.glass.backdrop_frost);
                self.save_settings_quietly();
                Task::none()
            }
            Message::SetMenuExpandedFrost(val) => {
                self.glass = self.glass.with_menu_expanded_frost(val);
                self.settings.menu_expanded_frost = Some(self.glass.menu_expanded_frost);
                self.save_settings_quietly();
                Task::none()
            }
            Message::SetBlurMode(blur) => {
                self.glass.blur_mode = blur;
                self.settings.blur_mode = Some(blur_mode_to_str(blur).to_string());
                self.save_settings_quietly();
                win_effects::apply_vision_backdrop(
                    self.glass_mode,
                    self.glass.blur_mode,
                    Message::BackdropStatusUpdated,
                )
            }
            Message::DockHover(hovered) => {
                self.dock.set_hovered(hovered);
                Task::none()
            }
            Message::ToggleDockPin => {
                self.dock.toggle_pin();
                self.settings.dock_pinned = Some(self.dock.pinned);
                self.save_settings_quietly();
                Task::none()
            }
            Message::DockTick(dt) => {
                self.dock.tick(dt);
                Task::none()
            }
            Message::ToggleInspector => {
                self.inspector_open = !self.inspector_open;
                self.settings.inspector_open = Some(self.inspector_open);
                self.save_settings_quietly();
                Task::none()
            }
            Message::OpenQuickCompressProfile { format, level } => {
                if self.is_busy() {
                    self.toast = Some((tr(self.lang).busy_wait_toast.to_string(), true));
                    return Task::none();
                }
                self.create_form.reset_for(format, Vec::new());
                self.create_form.level = level.clamp(1, 9);
                self.modal = ActiveModal::CreateArchive;
                Task::none()
            }
            Message::CopyHashToClipboard(hash) => {
                self.toast = Some((tr(self.lang).ws_hash_copied.to_string(), false));
                iced::clipboard::write(hash)
            }
            Message::WindowDrag => window::oldest().and_then(window::drag),
            Message::WindowMinimize => window::oldest().and_then(|id| window::minimize(id, true)),
            Message::WindowToggleMaximize => window::oldest().and_then(window::toggle_maximize),
            Message::WindowCloseClick => window::oldest().then(|maybe_id| match maybe_id {
                Some(id) => Task::done(Message::WindowCloseRequested(id)),
                None => iced::exit(),
            }),
            Message::WindowCloseRequested(id) => {
                if self.is_busy() {
                    if let Some(cancel) = self.active_cancel.take() {
                        cancel.cancel();
                    }
                    if let Some(cancel) = self.update_cancel.take() {
                        cancel.cancel();
                    }
                }
                window::is_maximized(id).map(move |is_max| Message::WindowCloseFinalize(id, is_max))
            }
            Message::WindowCloseFinalize(id, is_max) => {
                self.settings.window_maximized = is_max;
                if !is_max {
                    self.settings.window_width = Some(self.window_size.0.max(1040) as f32);
                    self.settings.window_height = Some(self.window_size.1.max(680) as f32);
                }
                self.save_settings_quietly();
                window::close(id)
            }
            Message::AnimationTick => {
                self.shader_time = (self.shader_time + 0.033) % 628.0;
                Task::none()
            }
            Message::TelemetryTick => {
                self.core_loads = self.cpu_sampler.sample_per_core(self.thread_count.min(16));
                Task::none()
            }
            Message::PollProgress => {
                let snap = self.progress_shared.lock().clone();
                self.live_progress = snap.clone();
                if snap.speed_bps > self.peak_speed_bps {
                    self.peak_speed_bps = snap.speed_bps;
                }
                let scale = (self.peak_speed_bps.max(100 * 1024 * 1024)) as f32;
                let norm = (snap.speed_bps as f32 / scale).clamp(0.0, 0.96);
                self.wave_samples.remove(0);
                self.wave_samples.push(norm);
                Task::none()
            }
            Message::CancelActiveJob => {
                if let Some(cancel) = self.active_cancel.take() {
                    cancel.cancel();
                    let msg = match self.lang {
                        Language::Vi => "Đang hủy tác vụ nền...",
                        Language::En => "Cancelling background task...",
                    };
                    self.toast = Some((msg.to_string(), false));
                }
                Task::none()
            }

            // Events & Keyboard shortcuts
            Message::SystemEvent(ev) => shortcuts::handle_system_event(self, ev),
            Message::CheckSearchFocusForShortcut(action, is_focused) => {
                shortcuts::dispatch_deferred_shortcut(self, action, is_focused)
            }

            // Theme, Layout, Language, Settings
            Message::SelectTheme(preset) => {
                self.theme = preset;
                self.layout = preset.default_layout();
                self.settings.theme = preset.to_key().to_string();
                self.settings.layout = self.layout.to_key().to_string();
                self.save_settings_quietly();
                if preset.is_dark()
                    && matches!(
                        self.glass_mode,
                        minstudio_ui::ThemeMode::VisionGlassLight
                            | minstudio_ui::ThemeMode::LuminousPearl
                    )
                {
                    self.glass_mode = if self.glass_mode.is_translucent() {
                        minstudio_ui::ThemeMode::VisionGlass
                    } else {
                        minstudio_ui::ThemeMode::ObsidianAurora
                    };
                } else if !preset.is_dark()
                    && matches!(
                        self.glass_mode,
                        minstudio_ui::ThemeMode::VisionGlass
                            | minstudio_ui::ThemeMode::ObsidianAurora
                    )
                {
                    self.glass_mode = if self.glass_mode.is_translucent() {
                        minstudio_ui::ThemeMode::VisionGlassLight
                    } else {
                        minstudio_ui::ThemeMode::LuminousPearl
                    };
                }
                self.settings.glass_mode = Some(glass_mode_to_str(self.glass_mode).to_string());
                self.save_settings_quietly();
                let thumb_task = preview::maybe_spawn_filmstrip_thumbnails(self);
                Task::batch([
                    win_effects::apply_vision_backdrop(
                        self.glass_mode,
                        self.glass.blur_mode,
                        Message::BackdropStatusUpdated,
                    ),
                    thumb_task,
                ])
            }
            Message::CycleTheme => {
                let next = self.theme.next();
                self.update(Message::SelectTheme(next))
            }
            Message::SelectLayout(mode) => {
                self.layout = mode;
                self.settings.layout = mode.to_key().to_string();
                self.save_settings_quietly();
                preview::maybe_spawn_filmstrip_thumbnails(self)
            }
            Message::ToggleLanguage => {
                self.lang = self.lang.toggle();
                self.settings.language = match self.lang {
                    Language::Vi => "vi".to_string(),
                    Language::En => "en".to_string(),
                };
                self.save_settings_quietly();
                Task::none()
            }
            Message::ToggleHideJunk => {
                self.hide_junk = !self.hide_junk;
                self.settings.hide_os_junk = self.hide_junk;
                self.extract_form.strip_os_junk = self.hide_junk;
                let hide_junk = self.hide_junk;
                if let Some(tab) = self.active_tab_mut() {
                    tab.refresh_treemap(hide_junk);
                }
                self.refresh_dual_diff_cache();
                self.invalidate_file_list_cache();
                self.refresh_file_list_cache();
                self.save_settings_quietly();
                Task::none()
            }
            Message::OpenSettingsModal => {
                self.context_menu = None;
                self.modal = ActiveModal::Settings;
                Task::none()
            }
            Message::OpenAboutModal => {
                self.context_menu = None;
                self.modal = ActiveModal::About;
                Task::none()
            }
            Message::OpenPropertiesForArchive => {
                self.context_menu = None;
                let Some(tab) = self.active_tab() else {
                    return Task::none();
                };
                let summary = &tab.archive.vfs.summary;
                let driver = &tab.archive.driver;
                let state = PropertiesState {
                    target: PropertiesTarget::Archive {
                        path: tab.path.clone(),
                        title: tab.title.clone(),
                        format: driver.format().display_name().to_string(),
                        total_files: summary.total_files,
                        total_dirs: summary.total_dirs,
                        uncompressed: summary.total_uncompressed,
                        compressed: tab.archive.archive_size,
                        ratio: summary.ratio_percent,
                        encryption: driver.encryption_summary(),
                        encoding: tab.archive.encoding_report.applied_encoding.clone(),
                        is_solid: driver.is_solid(),
                        aead_chunks: driver.total_aead_chunks(),
                        is_in_memory: tab.is_in_memory,
                    },
                    blake3: None,
                    sha256: None,
                    computing_hashes: false,
                    hash_error: None,
                };
                self.modal = ActiveModal::Properties(Box::new(state));
                Task::none()
            }
            Message::OpenPropertiesForEntry { slot, path } => {
                self.context_menu = None;
                let tab_opt = match slot {
                    PaneSlot::Primary => self.active_tab(),
                    PaneSlot::Secondary => self.secondary.as_archive(),
                };
                let Some(tab) = tab_opt else {
                    return Task::none();
                };
                let Some(item) = tab.archive.vfs.get_by_path(&path).cloned() else {
                    return Task::none();
                };
                let state = PropertiesState {
                    target: PropertiesTarget::Entry {
                        slot,
                        entry_id: item.entry_id,
                        name: item.name,
                        path: item.path,
                        is_dir: item.is_dir,
                        size: item.size,
                        compressed_size: item.compressed_size,
                        modified_ts: item.modified_ts,
                        crc32: item.crc32,
                        method: item.method,
                        encrypted: item.encrypted,
                        child_count: item.child_count,
                    },
                    blake3: None,
                    sha256: None,
                    computing_hashes: false,
                    hash_error: None,
                };
                self.modal = ActiveModal::Properties(Box::new(state));
                Task::none()
            }
            Message::ComputePropertiesHashes => {
                let target_clone = match &mut self.modal {
                    ActiveModal::Properties(st) => {
                        if st.computing_hashes {
                            return Task::none();
                        }
                        st.computing_hashes = true;
                        st.hash_error = None;
                        st.target.clone()
                    }
                    _ => return Task::none(),
                };
                match target_clone {
                    PropertiesTarget::Archive {
                        path, is_in_memory, ..
                    } => {
                        if is_in_memory {
                            return Task::done(Message::PropertiesHashesReady(Err(
                                match self.lang {
                                    Language::Vi => {
                                        "Kho lồng nhau trong RAM không có tệp trên đĩa.".to_string()
                                    }
                                    Language::En => {
                                        "In-memory nested archive has no file on disk.".to_string()
                                    }
                                },
                            )));
                        }
                        Task::perform(
                            async move {
                                tokio::task::spawn_blocking(move || {
                                    let (sha_hex, b3_hex, _) =
                                        compute_dual_hashes(&path).map_err(|e| e.to_string())?;
                                    Ok((b3_hex, sha_hex))
                                })
                                .await
                                .unwrap_or_else(|e| Err(e.to_string()))
                            },
                            Message::PropertiesHashesReady,
                        )
                    }
                    PropertiesTarget::Entry {
                        slot,
                        entry_id: Some(id),
                        is_dir: false,
                        ..
                    } => {
                        let tab_opt = match slot {
                            PaneSlot::Primary => self.active_tab(),
                            PaneSlot::Secondary => self.secondary.as_archive(),
                        };
                        let Some(tab) = tab_opt else {
                            return Task::done(Message::PropertiesHashesReady(Err(
                                "Archive tab no longer open.".to_string(),
                            )));
                        };
                        let archive = tab.archive.clone();
                        let password = tab.password.clone();
                        const MAX_HASH_RAM_BYTES: usize = 64 * 1024 * 1024;
                        Task::perform(
                            async move {
                                tokio::task::spawn_blocking(move || {
                                    let bytes = archive
                                        .read_entry_cached(
                                            id,
                                            password.as_deref().map(|s| s.as_bytes()),
                                            MAX_HASH_RAM_BYTES,
                                        )
                                        .map_err(|e| e.to_string())?;
                                    let b3_hex =
                                        blake3::hash(bytes.as_slice()).to_hex().to_string();
                                    let mut sha = Sha256::new();
                                    sha.update(bytes.as_slice());
                                    let sha_hex = encode_hex(&sha.finalize());
                                    Ok((b3_hex, sha_hex))
                                })
                                .await
                                .unwrap_or_else(|e| Err(e.to_string()))
                            },
                            Message::PropertiesHashesReady,
                        )
                    }
                    PropertiesTarget::Entry { .. } => {
                        Task::done(Message::PropertiesHashesReady(Err(match self.lang {
                            Language::Vi => "Không thể tính hash cho thư mục.".to_string(),
                            Language::En => "Cannot compute hashes for a folder.".to_string(),
                        })))
                    }
                }
            }
            Message::PropertiesHashesReady(res) => {
                if let ActiveModal::Properties(st) = &mut self.modal {
                    st.computing_hashes = false;
                    match res {
                        Ok((b3, sha)) => {
                            st.blake3 = Some(b3);
                            st.sha256 = Some(sha);
                            st.hash_error = None;
                        }
                        Err(e) => {
                            st.hash_error = Some(e);
                        }
                    }
                }
                Task::none()
            }
            Message::OpenImageLightbox => {
                self.context_menu = None;
                if let PreviewState::Image {
                    entry_name,
                    handle,
                    original_width,
                    original_height,
                    mime,
                    raw_size,
                    ..
                } = &self.preview
                {
                    self.modal = ActiveModal::ImageLightbox {
                        entry_name: entry_name.clone(),
                        handle: handle.clone(),
                        original_width: *original_width,
                        original_height: *original_height,
                        mime: mime.clone(),
                        raw_size: *raw_size,
                        zoom: 1.0,
                    };
                }
                Task::none()
            }
            Message::LightboxZoom(z) => {
                if let ActiveModal::ImageLightbox { zoom, .. } = &mut self.modal {
                    *zoom = z.clamp(0.25, 4.0);
                }
                Task::none()
            }
            Message::LightboxFit => {
                if let ActiveModal::ImageLightbox { zoom, .. } = &mut self.modal {
                    *zoom = 1.0;
                }
                Task::none()
            }
            Message::OpenContextMenu(target) => {
                self.context_menu = Some(ContextMenuState {
                    target,
                    position: self.cursor_pos,
                });
                Task::none()
            }
            Message::CloseContextMenu => {
                self.context_menu = None;
                Task::none()
            }
            Message::CopyTextToClipboard(val) => {
                self.context_menu = None;
                self.toast = Some((tr(self.lang).path_copied_toast.to_string(), false));
                iced::clipboard::write(val)
            }
            Message::SettingsExtractModeChanged(mode) => {
                self.extract_form.mode = mode;
                self.settings.default_extract_mode = extract_mode_to_str(mode).to_string();
                self.save_settings_quietly();
                Task::none()
            }
            Message::SettingsOverwriteChanged(ow) => {
                self.extract_form.overwrite = ow;
                self.settings.default_overwrite = overwrite_to_str(ow).to_string();
                self.save_settings_quietly();
                Task::none()
            }
            Message::SettingsThreadsChanged(n) => {
                let clamped = n.clamp(1, 64);
                self.thread_count = clamped;
                self.extract_form.threads = clamped;
                self.settings.threads = Some(clamped);
                self.save_settings_quietly();
                Task::none()
            }
            Message::ClearRecentArchives => {
                self.settings.recent_archives.clear();
                self.save_settings_quietly();
                Task::none()
            }

            // Archive lifecycle, extract, create, verify, modify, Dual-Pane transfer
            Message::PickOpenArchive(_)
            | Message::OpenArchivePath(..)
            | Message::ArchiveOpened { .. }
            | Message::OpenNestedArchiveRam { .. }
            | Message::NestedArchiveOpened { .. }
            | Message::PopNestedArchive
            | Message::SwitchTab(_)
            | Message::CloseTab(_)
            | Message::CloseSecondaryPane
            | Message::PickSmartExtractAll
            | Message::PickExtractSelected
            | Message::OpenExtractOptionsModal { .. }
            | Message::ExtractModalPickDest
            | Message::ExtractModalDestPicked(_)
            | Message::ExtractModalModeChanged(_)
            | Message::ExtractModalOverwriteChanged(_)
            | Message::ExtractModalToggleJunk(_)
            | Message::ExtractModalToggleHighRatio(_)
            | Message::ExtractModalToggleMtime(_)
            | Message::ExtractModalToggleFlat(_)
            | Message::ExtractModalThreadsChanged(_)
            | Message::ExtractModalSubmit
            | Message::RunExtract { .. }
            | Message::ExtractFinished { .. }
            | Message::RewriteUtf8Zip
            | Message::RewriteUtf8Finished { .. }
            | Message::VerifyIntegrity
            | Message::VerifyFinished { .. }
            | Message::OpenVerifyReportModal
            | Message::EditAddFiles
            | Message::EditAddFolder
            | Message::EditAddInputsPicked(_)
            | Message::EditDeleteSelected
            | Message::ConfirmDeleteSubmit
            | Message::OpenRenameModal
            | Message::RenameInputChanged(_)
            | Message::RenameSubmit
            | Message::ArchiveModified { .. }
            | Message::DropChoiceAddToCurrent
            | Message::DropChoiceCreateNew
            | Message::OpenCreateModal(_)
            | Message::CloseModal
            | Message::CreateAddFiles
            | Message::CreateAddFolder
            | Message::CreateInputsPicked(_)
            | Message::CreateRemoveInput(_)
            | Message::CreateClearInputs
            | Message::CreateFormatChanged(_)
            | Message::CreateLevelChanged(_)
            | Message::CreateArgonPresetChanged(_)
            | Message::CreateToggleSolid(_)
            | Message::CreateSplitChanged(_)
            | Message::CreatePasswordChanged(_)
            | Message::CreatePickKeyfile
            | Message::CreateKeyfilePicked(_)
            | Message::CreateClearKeyfile
            | Message::CreateSubmit
            | Message::CreateOutputPicked(_)
            | Message::CreateFinished(_)
            | Message::UnlockPasswordChanged(_)
            | Message::UnlockPickKeyfile
            | Message::UnlockKeyfilePicked(_)
            | Message::UnlockClearKeyfile
            | Message::UnlockSubmit
            | Message::TransferLeftToRight
            | Message::TransferRightToLeft => {
                self.context_menu = None;
                archive::handle_archive_message(self, msg)
            }

            #[cfg(debug_assertions)]
            Message::GenerateDemoArchive | Message::DemoArchiveReady(_) => {
                archive::handle_archive_message(self, msg)
            }

            // Navigation, Multi-Select, Sort, Virtual Scroll, Local Dual-Pane, OLE Drag-Out
            Message::PickLocalFolder(_)
            | Message::NavigateLocalDir(..)
            | Message::LocalDirLoaded { .. }
            | Message::NavigateLocalParent(_)
            | Message::SelectLocalEntry(..)
            | Message::NavigateDir(..)
            | Message::NavigateParent(_)
            | Message::SelectMillerRootDir(_)
            | Message::SelectMillerSubDir(_)
            | Message::SelectEntry(..)
            | Message::SelectAllEntries
            | Message::ToggleSortColumn(_)
            | Message::FileListScrolled(_)
            | Message::SetCategoryFilter(_)
            | Message::SearchChanged(_)
            | Message::TreemapClicked(_)
            | Message::SetEncoding(_)
            | Message::EncodingReopened { .. }
            | Message::StartDragOutSelected
            | Message::DragOutFinished(_)
            | Message::ToggleCommandPalette
            | Message::CommandQueryChanged(_)
            | Message::PaletteMoveSelection(_)
            | Message::RunCommandIndex(_) => {
                if !matches!(msg, Message::FileListScrolled(_)) {
                    self.context_menu = None;
                }
                navigation::handle_navigation_message(self, msg)
            }

            // RAM Previews, PDF zoom, Markdown links, Filmstrip Thumbnails
            Message::PreviewLoaded { .. }
            | Message::ThumbnailLoaded { .. }
            | Message::PdfPrevPage
            | Message::PdfNextPage
            | Message::PdfZoomIn
            | Message::PdfZoomOut
            | Message::CodeEditorAction(_)
            | Message::MarkdownLinkClicked(_) => preview::handle_preview_message(self, msg),

            // Ed25519 v2 Auto-Update
            Message::CheckForUpdates(_)
            | Message::UpdateCheckFinished { .. }
            | Message::OpenUpdateModal
            | Message::StartUpdateDownload
            | Message::CancelUpdateDownload
            | Message::PollUpdateDownload
            | Message::UpdateDownloadFinished(_)
            | Message::UpdateApplyFinished(_)
            | Message::SkipAvailableVersion
            | Message::ToggleAutoCheckUpdates
            | Message::OpenReleasePage(_) => update::handle_update_message(self, msg),

            Message::OpenFolderInExplorer(dir) => {
                self.context_menu = None;
                if let Err(e) = win_shell::open_folder_in_explorer(&dir) {
                    self.toast = Some((e, true));
                }
                Task::none()
            }
            Message::DismissToast => {
                self.toast = None;
                Task::none()
            }
            Message::NoOp => Task::none(),
        }
    }
}
