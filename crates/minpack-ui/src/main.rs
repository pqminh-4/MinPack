#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod canvas;
mod handlers;
mod i18n;
mod message;
mod platform;
#[cfg(debug_assertions)]
mod sample_gen;
mod shader;
mod state;
mod telemetry;
mod theme;
mod views;

use iced::{Size, window};
use minpack_core::CreateFormat;
use minpack_updater::AppSettings;
use state::{MinPackApp, StartupAction};
use std::path::PathBuf;

fn load_app_icon() -> Option<window::Icon> {
    const ICON_PNG: &[u8] = include_bytes!("../assets/icons/128x128.png");
    let img = image::load_from_memory(ICON_PNG).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    window::icon::from_rgba(img.into_raw(), w, h).ok()
}

/// Fast headless handler for `--internal-apply-update` so standalone portable `MinPack.exe`
/// can atomically self-swap with ZERO `powershell.exe` or `mpk.exe` required!
fn try_handle_internal_apply_update() -> bool {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.iter().any(|a| a == "--internal-apply-update") {
        return false;
    }

    let mut wait_pid: Option<u32> = None;
    let mut source: Option<PathBuf> = None;
    let mut target: Option<PathBuf> = None;
    let mut relaunch_exe: Option<String> = None;
    let mut updated_from: Option<String> = None;

    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--wait-pid" => wait_pid = it.next().and_then(|v| v.parse().ok()),
            "--source" => source = it.next().map(PathBuf::from),
            "--target" => target = it.next().map(PathBuf::from),
            "--relaunch-exe" => relaunch_exe = it.next(),
            "--updated-from" => updated_from = it.next(),
            _ => {}
        }
    }

    if let (Some(src), Some(dst)) = (source, target) {
        let _ = minpack_updater::execute_portable_swap(
            wait_pid,
            &src,
            &dst,
            relaunch_exe.as_deref(),
            updated_from.as_deref(),
        );
    }
    true
}

fn parse_startup_args() -> (StartupAction, Option<String>) {
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut updated_from: Option<String> = None;
    let mut action: Option<String> = None;
    let mut out_path: Option<PathBuf> = None;

    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let s = arg.to_string_lossy();
        match s.as_ref() {
            "--updated-from" => {
                updated_from = args.next().map(|v| v.to_string_lossy().to_string());
            }
            "--action" => {
                action = args.next().map(|v| v.to_string_lossy().to_string());
            }
            "--out" => {
                out_path = args.next().map(PathBuf::from);
            }
            "--create-vault" => {
                action = Some("create-vault".to_string());
            }
            _ => {
                let p = PathBuf::from(arg);
                if p.exists() {
                    paths.push(p);
                }
            }
        }
    }

    let startup = match action.as_deref() {
        Some("smart-extract") => StartupAction::SmartExtract(paths),
        Some("extract-subfolder") => StartupAction::ExtractSubfolder(paths),
        Some("fix-utf8") => StartupAction::FixUtf8(paths),
        Some("verify") => StartupAction::Verify(paths),
        Some("create-vault") => StartupAction::CreateVault(paths),
        Some("compress-zip") if !paths.is_empty() => StartupAction::QuickCompress {
            format: CreateFormat::Zip,
            out: out_path.unwrap_or_else(|| default_quick_out(&paths[0], "zip")),
            inputs: paths,
        },
        Some("compress-zip-zstd") if !paths.is_empty() => StartupAction::QuickCompress {
            format: CreateFormat::ZipZstd,
            out: out_path.unwrap_or_else(|| default_quick_out(&paths[0], "zip")),
            inputs: paths,
        },
        Some("compress-7z") if !paths.is_empty() => StartupAction::QuickCompress {
            format: CreateFormat::SevenZ,
            out: out_path.unwrap_or_else(|| default_quick_out(&paths[0], "7z")),
            inputs: paths,
        },
        Some("compress-tar-zst") if !paths.is_empty() => StartupAction::QuickCompress {
            format: CreateFormat::TarZst,
            out: out_path.unwrap_or_else(|| default_quick_out(&paths[0], "tar.zst")),
            inputs: paths,
        },
        _ => StartupAction::OpenPaths(paths),
    };

    (startup, updated_from)
}

fn default_quick_out(first: &std::path::Path, ext: &str) -> PathBuf {
    let parent = first
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(first);
    let stem = first
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Archive".to_string());
    parent.join(format!("{stem}.{ext}"))
}

fn main() -> iced::Result {
    // 1. Handle headless portable update swap before booting GUI
    if try_handle_internal_apply_update() {
        return Ok(());
    }

    // 2. Clean ONLY MinPack's own `.minpack-upd-*.old` backup files (never user `*.old`!)
    if let Ok(exe) = std::env::current_exe() {
        minpack_updater::cleanup_old_update_files(&exe);
    }

    let (startup, updated_from) = parse_startup_args();
    let saved = AppSettings::load_default();
    let init_w = saved.window_width.unwrap_or(1380.0).clamp(1040.0, 3840.0);
    let init_h = saved.window_height.unwrap_or(840.0).clamp(680.0, 2160.0);

    #[cfg(target_os = "windows")]
    let platform_specific = window::settings::PlatformSpecific {
        drag_and_drop: true,
        skip_taskbar: false,
        undecorated_shadow: true,
        corner_preference: window::settings::platform::CornerPreference::Round,
    };

    #[cfg(not(target_os = "windows"))]
    let platform_specific = window::settings::PlatformSpecific::default();

    let mut app_builder = iced::application(
        move || MinPackApp::boot(startup.clone(), updated_from.clone()),
        MinPackApp::update,
        MinPackApp::view,
    )
    .title(MinPackApp::title)
    .theme(MinPackApp::iced_theme)
    .style(MinPackApp::style)
    .subscription(MinPackApp::subscription)
    .default_font(minstudio_ui::fonts::UI_REGULAR)
    .window(window::Settings {
        size: Size::new(init_w, init_h),
        min_size: Some(Size::new(1040.0, 680.0)),
        decorations: false,
        resizable: true,
        transparent: true,
        exit_on_close_request: false,
        position: window::Position::Centered,
        icon: load_app_icon(),
        platform_specific,
        ..Default::default()
    });

    for font_bytes in minstudio_ui::fonts::ALL_FONT_BYTES {
        app_builder = app_builder.font(*font_bytes);
    }

    app_builder.run()
}

#[cfg(test)]
mod tests {
    use crate::state::tabs::SelectionState;
    use crate::state::{SortColumn, SortDir, sort_vfs_items};
    use minpack_core::VfsItem;

    #[test]
    fn selection_state_supports_single_ctrl_toggle_and_shift_range() {
        let ordered = vec![
            "a.txt".to_string(),
            "b.txt".to_string(),
            "c.txt".to_string(),
            "d.txt".to_string(),
        ];
        let mut sel = SelectionState::default();
        sel.select_single("b.txt");
        assert_eq!(sel.count(), 1);
        assert!(sel.is_selected("b.txt"));

        sel.select_range(&ordered, "d.txt");
        assert_eq!(sel.count(), 3);
        assert!(sel.is_selected("b.txt"));
        assert!(sel.is_selected("c.txt"));
        assert!(sel.is_selected("d.txt"));
        assert!(!sel.is_selected("a.txt"));

        sel.toggle("c.txt");
        assert_eq!(sel.count(), 2);
        assert!(!sel.is_selected("c.txt"));

        sel.select_all(&ordered);
        assert_eq!(sel.count(), 4);
    }

    #[test]
    fn sort_vfs_items_keeps_dirs_first_and_natural_orders_files() {
        let mk = |name: &str, is_dir: bool, size: u64| VfsItem {
            node_id: 0,
            entry_id: None,
            path: name.to_string(),
            name: name.to_string(),
            parent_path: String::new(),
            is_dir,
            size,
            compressed_size: size / 2,
            modified_ts: None,
            crc32: None,
            encrypted: false,
            method: String::new(),
            extension: String::new(),
            child_count: 0,
            is_junk: false,
        };
        let mut items = vec![
            mk("file10.txt", false, 100),
            mk("file2.txt", false, 300),
            mk("zeta_dir", true, 0),
        ];
        sort_vfs_items(&mut items, SortColumn::Name, SortDir::Asc);
        assert_eq!(items[0].name, "zeta_dir");
        assert_eq!(items[1].name, "file2.txt");
        assert_eq!(items[2].name, "file10.txt");

        sort_vfs_items(&mut items, SortColumn::Size, SortDir::Desc);
        assert_eq!(items[0].name, "zeta_dir");
        assert_eq!(items[1].name, "file2.txt");
        assert_eq!(items[2].name, "file10.txt");
    }

    #[test]
    fn i18n_vi_and_en_have_full_non_empty_parity() {
        use crate::i18n::{Language, tr};

        assert_eq!(Language::Vi.toggle(), Language::En);
        assert_eq!(Language::En.toggle(), Language::Vi);

        for lang in [Language::Vi, Language::En] {
            let s = tr(lang);
            let samples = [
                s.app_title,
                s.open_archive,
                s.create_archive,
                s.create_vault,
                s.smart_extract,
                s.extract_options,
                s.verify_integrity,
                s.rewrite_utf8_zip,
                s.settings_title,
                s.mode_miller,
                s.mode_treemap,
                s.mode_editorial,
                s.mode_dual,
                s.password_required_title,
                s.update_modal_title,
                s.extract_modal_title,
                s.verify_modal_title,
                s.drop_choice_title,
            ];
            for text in samples {
                assert!(!text.trim().is_empty(), "Empty i18n label for {lang:?}");
            }
        }
    }

    #[test]
    fn create_archive_form_reset_and_secret_zeroize_work() {
        use crate::state::modals::{CreateArchiveForm, SplitPreset};
        use minpack_core::CreateFormat;
        use std::path::PathBuf;
        use zeroize::Zeroizing;

        let mut form = CreateArchiveForm {
            password: Zeroizing::new("TopSecret123!".to_string()),
            keyfile_path: Some(PathBuf::from("secret.key")),
            split: SplitPreset::Mb700,
            solid: false,
            ..Default::default()
        };

        form.wipe_secrets();
        assert!(form.password.is_empty());
        assert!(form.keyfile_path.is_none());

        form.password = Zeroizing::new("AnotherSecret!".to_string());
        form.reset_for(CreateFormat::MpkVault, vec![PathBuf::from("doc.pdf")]);
        assert_eq!(form.format, CreateFormat::MpkVault);
        assert_eq!(form.inputs, vec![PathBuf::from("doc.pdf")]);
        assert_eq!(form.split, SplitPreset::None);
        assert!(form.solid);
        assert!(form.password.is_empty());
        assert!(form.keyfile_path.is_none());
    }

    #[test]
    fn close_tab_encoding_switch_and_modal_secret_wipe() {
        use crate::message::Message;
        use crate::state::{ActiveModal, ArchiveTab, MinPackApp, StartupAction};
        use minpack_core::{
            CancelToken, CompressOptions, CreateFormat, EncodingChoice, NoopProgress,
            OpenedArchive, create_archive,
        };
        use std::sync::Arc;
        use zeroize::Zeroizing;

        let tmp = tempfile::tempdir().expect("tempdir");
        let src = tmp.path().join("hello.txt");
        std::fs::write(&src, b"Hello MinPack v0.3.0!").unwrap();
        let zip_path = tmp.path().join("sample.zip");
        let opts = CompressOptions {
            format: CreateFormat::Zip,
            ..Default::default()
        };
        let cancel = CancelToken::new();
        create_archive(
            std::slice::from_ref(&src),
            &zip_path,
            &opts,
            "ui-test",
            &NoopProgress,
            &cancel,
        )
        .unwrap();

        let (mut app, _) = MinPackApp::boot(StartupAction::OpenPaths(Vec::new()), None);
        for idx in 0..3 {
            let opened =
                Arc::new(OpenedArchive::open(&zip_path, None, None, EncodingChoice::Auto).unwrap());
            let mut tab = ArchiveTab::new(zip_path.clone(), opened, None, None);
            tab.title = format!("tab_{idx}.zip");
            app.tabs.push(tab);
        }
        app.active_tab = 1;

        // Closing tab 0 while active_tab == 1 must shift active_tab to 0 so tab_1 remains active!
        let _ = app.update(Message::CloseTab(0));
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.active_tab, 0);
        assert_eq!(app.tabs[app.active_tab].title, "tab_1.zip");

        // Changing encoding updates active archive in RAM without disk I/O
        let _ = app.update(Message::SetEncoding(EncodingChoice::Cp1258));
        assert_eq!(
            app.tabs[app.active_tab].archive.encoding_choice,
            EncodingChoice::Cp1258
        );

        // CloseModal wipes both unlock_password and create_form secrets
        app.modal = ActiveModal::CreateArchive;
        app.unlock_password = Zeroizing::new("unlock_pw".to_string());
        app.create_form.password = Zeroizing::new("vault_pw".to_string());
        let _ = app.update(Message::CloseModal);
        assert!(matches!(app.modal, ActiveModal::None));
        assert!(app.unlock_password.is_empty());
        assert!(app.create_form.password.is_empty());
    }

    #[test]
    fn pro_workstation_boot_dock_inspector_and_profiles_work() {
        use crate::i18n::{Language, tr};
        use crate::message::Message;
        use crate::state::{ActiveModal, MinPackApp, StartupAction};
        use crate::theme::LayoutMode;
        use minpack_core::CreateFormat;
        use minstudio_ui::{DOCK_METRICS, LayoutPreset, ThemeMode};

        let (mut app, _) = MinPackApp::boot(StartupAction::OpenPaths(Vec::new()), None);

        // Option 3 Pro Workstation: pinned expanded left dock + open right inspector + ~92% frost
        assert_eq!(app.layout_preset, LayoutPreset::ProWorkstation);
        assert!(app.dock.pinned);
        assert_eq!(app.dock.width, DOCK_METRICS.expanded_width);
        assert!(app.inspector_open);
        assert!((app.glass.menu_expanded_frost - 0.92).abs() < 0.01);

        // User can unpin and re-pin dock cleanly
        let _ = app.update(Message::ToggleDockPin);
        assert!(!app.dock.pinned);
        let _ = app.update(Message::ToggleDockPin);
        assert!(app.dock.pinned);

        // Toggle right inspector
        let _ = app.update(Message::ToggleInspector);
        assert!(!app.inspector_open);
        let _ = app.update(Message::ToggleInspector);
        assert!(app.inspector_open);

        // Quick compression profile opens Create modal with chosen format & level
        let _ = app.update(Message::OpenQuickCompressProfile {
            format: CreateFormat::SevenZ,
            level: 9,
        });
        assert!(matches!(app.modal, ActiveModal::CreateArchive));
        assert_eq!(app.create_form.format, CreateFormat::SevenZ);
        assert_eq!(app.create_form.level, 9);

        // All 4 hot-switch layouts + all 5 ThemeModes work without panicking
        for layout in [
            LayoutMode::MillerColumns,
            LayoutMode::TreemapList,
            LayoutMode::SwissEditorial,
            LayoutMode::DualPane,
        ] {
            let _ = app.update(Message::SelectLayout(layout));
            assert_eq!(app.layout, layout);
        }
        for mode in ThemeMode::ALL {
            let _ = app.update(Message::SetGlassMode(mode));
            assert_eq!(app.glass_mode, mode);
            let _ = app.palette();
            let _ = app.studio_theme();
        }

        // Bilingual parity for Option 3 Workstation labels
        for lang in [Language::Vi, Language::En] {
            let s = tr(lang);
            for label in [
                s.ws_workspace_hdr,
                s.ws_vault_hdr,
                s.ws_profiles_hdr,
                s.ws_inspector_title,
                s.ws_codec_breakdown,
                s.ws_selected_meta,
                s.ws_copy_hash,
                s.ws_zip_slip_guard,
                s.ws_stream_telemetry,
                s.ws_workstation_specs,
            ] {
                assert!(
                    !label.trim().is_empty(),
                    "Empty workstation i18n label for {lang:?}"
                );
            }
        }
    }
}
