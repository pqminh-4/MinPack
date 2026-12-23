//! Archive lifecycle handlers: Open (with dedup & Recent Archives), Nested RAM Open,
//! Extract (Smart / Advanced Modal / Auto-Unlock), Create (all 7 formats + Solid + Split),
//! Direct Editing (`modify_archive` Add/Delete/Rename), Verify, UTF-8 Rewrite, and Dual-Pane transfer.

use crate::handlers::preview;
use crate::i18n::{Language, tr};
use crate::message::{Message, OpenFailureKind, PaneSlot};
use crate::state::{
    ActiveModal, ArchiveTab, FILE_LIST_SCROLL_ID, LiveProgressSink, MinPackApp,
    PendingProtectedAction, PreviewState, RENAME_INPUT_ID, SecondaryPane, UNLOCK_INPUT_ID,
    widget_id,
};
use crate::theme::format_bytes;
use iced::Task;
use iced::widget::operation;
use minpack_core::{
    ArchiveMutation, CancelToken, CompressOptions, CoreError, CreateFormat, EncodingChoice,
    ExtractOptions, ModifyOptions, NoopProgress, OpenedArchive, SmartExtractMode, create_archive,
    modify_archive, rewrite_zip_utf8,
};
use std::path::PathBuf;
use std::sync::Arc;
use zeroize::Zeroizing;

pub fn classify_core_err(err: &CoreError) -> (String, OpenFailureKind) {
    let kind = match err {
        CoreError::PasswordRequired { .. } => OpenFailureKind::PasswordRequired,
        CoreError::WrongPassword => OpenFailureKind::WrongPassword,
        CoreError::KeyfileRequired => OpenFailureKind::KeyfileRequired,
        _ => OpenFailureKind::Other,
    };
    (err.to_string(), kind)
}

pub fn is_auth_failure(kind: OpenFailureKind) -> bool {
    matches!(
        kind,
        OpenFailureKind::PasswordRequired
            | OpenFailureKind::WrongPassword
            | OpenFailureKind::KeyfileRequired
    )
}

pub fn open_unlock_modal(
    app: &mut MinPackApp,
    title: String,
    action: PendingProtectedAction,
    error: Option<String>,
) -> Task<Message> {
    app.unlock_password = Zeroizing::new(String::new());
    app.unlock_keyfile = None;
    app.modal = ActiveModal::UnlockArchive {
        title,
        action,
        error,
    };
    operation::focus(widget_id(UNLOCK_INPUT_ID))
}

pub fn spawn_open_archive(
    path: PathBuf,
    slot: PaneSlot,
    password: Option<Zeroizing<String>>,
    keyfile: Option<PathBuf>,
) -> Task<Message> {
    Task::perform(
        async move {
            let p_clone = path.clone();
            let pw_clone = password.clone();
            let kf_clone = keyfile.clone();
            let res = tokio::task::spawn_blocking(move || {
                OpenedArchive::open(
                    &p_clone,
                    pw_clone.as_deref().map(|s| s.as_bytes()),
                    kf_clone.as_deref(),
                    EncodingChoice::Auto,
                )
                .map(Arc::new)
                .map_err(|e| classify_core_err(&e))
            })
            .await
            .unwrap_or_else(|e| Err((e.to_string(), OpenFailureKind::Other)));

            (slot, path, res, password, keyfile)
        },
        |(slot, path, result, used_password, used_keyfile)| Message::ArchiveOpened {
            slot,
            path,
            result,
            used_password,
            used_keyfile,
        },
    )
}

/// Shell-extension launched Quick Smart/Subfolder Extract supporting multi-select archives
/// sequentially (zero file-lock race with `spawn_open_archive`, processes all selected archives!).
pub fn spawn_quick_shell_extract(
    app: &mut MinPackApp,
    archive_paths: Vec<PathBuf>,
    mode: SmartExtractMode,
) -> Task<Message> {
    let Some(first) = archive_paths.first().cloned() else {
        return Task::none();
    };
    let first_dest = first
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let opts = ExtractOptions {
        mode,
        overwrite: app.extract_form.overwrite,
        strip_os_junk: app.hide_junk,
        threads: app.thread_count,
        ..Default::default()
    };
    let cancel = CancelToken::new();
    app.active_cancel = Some(cancel.clone());
    app.busy_label = Some(tr(app.lang).extracting_now.to_string());
    app.reset_progress();
    let shared = app.progress_shared.clone();

    Task::perform(
        async move {
            let dest_out = first_dest.clone();
            let res = tokio::task::spawn_blocking(move || {
                let mut total_files = 0u64;
                let mut total_dirs = 0u64;
                let mut total_bytes = 0u64;
                let mut total_skipped = 0u64;
                let mut total_ms = 0u64;
                let mut last_dir = dest_out.to_string_lossy().into_owned();
                let mut created_sub = false;

                for archive_path in &archive_paths {
                    if cancel.is_cancelled() {
                        return Err((
                            minpack_core::CoreError::Cancelled.to_string(),
                            OpenFailureKind::Other,
                        ));
                    }
                    let dest_dir = archive_path
                        .parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .map(|p| p.to_path_buf())
                        .unwrap_or_else(|| PathBuf::from("."));
                    let opened =
                        OpenedArchive::open(archive_path, None, None, EncodingChoice::Auto)
                            .map_err(|e| classify_core_err(&e))?;
                    let sink = LiveProgressSink(shared.clone());
                    let rep = opened
                        .extract(None, &dest_dir, &opts, "shell-x", &sink, &cancel)
                        .map_err(|e| classify_core_err(&e))?;
                    total_files = total_files.saturating_add(rep.files_extracted);
                    total_dirs = total_dirs.saturating_add(rep.dirs_created);
                    total_bytes = total_bytes.saturating_add(rep.bytes_written);
                    total_skipped = total_skipped.saturating_add(rep.skipped_files);
                    total_ms = total_ms.saturating_add(rep.elapsed_ms);
                    last_dir = rep.output_dir;
                    created_sub |= rep.smart_folder_created;
                }

                Ok(minpack_core::ExtractReport {
                    output_dir: if archive_paths.len() > 1 {
                        format!("{} ({} archives)", dest_out.display(), archive_paths.len())
                    } else {
                        last_dir
                    },
                    files_extracted: total_files,
                    dirs_created: total_dirs,
                    bytes_written: total_bytes,
                    skipped_files: total_skipped,
                    elapsed_ms: total_ms,
                    smart_folder_created: created_sub,
                })
            })
            .await
            .unwrap_or_else(|e| Err((e.to_string(), OpenFailureKind::Other)));
            (res, first_dest)
        },
        |(result, dest_dir)| Message::ExtractFinished {
            tab_id: None,
            result,
            dest_dir,
            selected_only: false,
        },
    )
}

/// Runs in-place UTF-8 rewrite sequentially across all selected ZIPs BEFORE opening the first ZIP
/// (eliminates concurrent read/write sharing violations on Windows!).
pub fn spawn_quick_shell_fix_utf8(app: &mut MinPackApp, zip_paths: Vec<PathBuf>) -> Task<Message> {
    let Some(first) = zip_paths.first().cloned() else {
        return Task::none();
    };
    app.busy_label = Some(tr(app.lang).rewrite_utf8_zip.to_string());
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || {
                let mut total_count = 0u64;
                for zip_path in &zip_paths {
                    let opened = OpenedArchive::open(zip_path, None, None, EncodingChoice::Auto)
                        .map_err(|e| e.to_string())?;
                    let count = rewrite_zip_utf8(zip_path, &opened.decoded_paths, zip_path)
                        .map_err(|e| e.to_string())?;
                    total_count = total_count.saturating_add(count);
                }
                Ok((first, total_count))
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()))
        },
        |result| Message::RewriteUtf8Finished {
            result,
            open_after: true,
        },
    )
}

/// Verifies all selected archives sequentially BEFORE opening the first archive (zero unlock race!).
pub fn spawn_quick_shell_verify(
    app: &mut MinPackApp,
    archive_paths: Vec<PathBuf>,
) -> Task<Message> {
    let Some(first) = archive_paths.first().cloned() else {
        return Task::none();
    };
    let cancel = CancelToken::new();
    app.active_cancel = Some(cancel.clone());
    app.busy_label = Some(tr(app.lang).verifying_now.to_string());
    app.reset_progress();
    let shared = app.progress_shared.clone();

    Task::perform(
        async move {
            let first_clone = first.clone();
            let res = tokio::task::spawn_blocking(move || {
                let mut total_files = 0u64;
                let mut total_bytes = 0u64;
                let mut total_ms = 0u64;
                let mut total_chunks_v = 0u64;
                let mut total_chunks_t = 0u64;
                let mut all_failures = Vec::new();
                for archive_path in &archive_paths {
                    if cancel.is_cancelled() {
                        return Err((
                            minpack_core::CoreError::Cancelled.to_string(),
                            OpenFailureKind::Other,
                        ));
                    }
                    let opened =
                        OpenedArchive::open(archive_path, None, None, EncodingChoice::Auto)
                            .map_err(|e| classify_core_err(&e))?;
                    let sink = LiveProgressSink(shared.clone());
                    let rep = opened
                        .verify(None, "shell-verify", &sink, &cancel)
                        .map_err(|e| classify_core_err(&e))?;
                    total_files = total_files.saturating_add(rep.files_checked);
                    total_bytes = total_bytes.saturating_add(rep.bytes_checked);
                    total_ms = total_ms.saturating_add(rep.elapsed_ms);
                    total_chunks_v = total_chunks_v.saturating_add(rep.chunks_verified);
                    total_chunks_t = total_chunks_t.saturating_add(rep.chunks_total);
                    if !rep.ok {
                        let fname = archive_path
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        for f in rep.failures {
                            all_failures.push(format!("[{fname}] {f}"));
                        }
                    }
                }
                Ok(minpack_core::VerifyReport {
                    ok: all_failures.is_empty(),
                    files_checked: total_files,
                    bytes_checked: total_bytes,
                    failures: all_failures,
                    elapsed_ms: total_ms,
                    chunks_verified: total_chunks_v,
                    chunks_total: total_chunks_t,
                })
            })
            .await
            .unwrap_or_else(|e| Err((e.to_string(), OpenFailureKind::Other)));
            (res, first_clone)
        },
        |(result, open_path)| Message::VerifyFinished {
            tab_id: None,
            result,
            open_after: Some(open_path),
        },
    )
}

pub fn spawn_quick_shell_compress(
    app: &mut MinPackApp,
    format: CreateFormat,
    out: PathBuf,
    inputs: Vec<PathBuf>,
) -> Task<Message> {
    let cancel = CancelToken::new();
    app.active_cancel = Some(cancel.clone());
    app.busy_label = Some(tr(app.lang).compressing_now.to_string());
    app.reset_progress();
    let shared = app.progress_shared.clone();
    let opts = CompressOptions {
        format,
        level: 5,
        threads: app.thread_count,
        skip_os_junk: app.hide_junk,
        solid: true,
        ..Default::default()
    };
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || {
                let sink = LiveProgressSink(shared);
                create_archive(&inputs, &out, &opts, "shell-pack", &sink, &cancel)
                    .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()))
        },
        Message::CreateFinished,
    )
}

pub fn handle_archive_message(app: &mut MinPackApp, msg: Message) -> Task<Message> {
    let t = tr(app.lang);

    match msg {
        Message::PickOpenArchive(slot) => Task::perform(
            async move {
                rfd::AsyncFileDialog::new()
                    .add_filter(
                        "Supported Archives",
                        &[
                            "zip", "7z", "rar", "mpk", "tar", "zst", "tzst", "gz", "tgz", "xz",
                            "txz", "bz2", "tbz2", "iso", "001",
                        ],
                    )
                    .pick_file()
                    .await
                    .map(|h| h.path().to_path_buf())
            },
            move |opt| match opt {
                Some(path) => Message::OpenArchivePath(path, slot, None, None),
                None => Message::NoOp,
            },
        ),

        Message::OpenArchivePath(path, slot, pw, kf) => {
            // Deduplicate already-open Primary tabs when opening without new credentials
            if slot == PaneSlot::Primary
                && pw.is_none()
                && kf.is_none()
                && let Some(existing_idx) = app.tabs.iter().position(|tab| {
                    tab.path
                        .to_string_lossy()
                        .eq_ignore_ascii_case(&path.to_string_lossy())
                })
            {
                app.active_tab = existing_idx;
                app.invalidate_file_list_cache();
                app.refresh_file_list_cache();
                return Task::batch([
                    preview::reload_selected_preview(app),
                    preview::maybe_spawn_filmstrip_thumbnails(app),
                ]);
            }
            spawn_open_archive(path, slot, pw, kf)
        }

        Message::ArchiveOpened {
            slot,
            path,
            result,
            used_password,
            used_keyfile,
        } => match result {
            Ok(opened) => {
                app.modal = ActiveModal::None;
                app.unlock_password = Zeroizing::new(String::new());
                app.unlock_keyfile = None;

                let repaired = opened.encoding_report.was_repaired;
                let applied = opened.encoding_report.applied_encoding.clone();
                let mut tab = ArchiveTab::new(path.clone(), opened, used_password, used_keyfile);
                tab.refresh_treemap(app.hide_junk);

                // Record in Recent Archives
                app.settings
                    .record_recent_archive(&path.display().to_string());
                app.save_settings_quietly();

                match slot {
                    PaneSlot::Primary => {
                        if let Some(existing) = app.tabs.iter().position(|tb| {
                            tb.path
                                .to_string_lossy()
                                .eq_ignore_ascii_case(&path.to_string_lossy())
                        }) {
                            app.tabs[existing] = tab;
                            app.active_tab = existing;
                        } else {
                            app.tabs.push(tab);
                            app.active_tab = app.tabs.len() - 1;
                        }
                        app.category_filter = None;
                        app.search_query.clear();
                        app.preview = PreviewState::Empty;
                        app.preview_pdf_page = 0;
                        app.file_list_scroll_y = 0.0;
                        app.refresh_dual_diff_cache();
                        app.invalidate_file_list_cache();
                        app.refresh_file_list_cache();

                        if repaired {
                            app.toast = Some((
                                format!("{} ({applied})", tr(app.lang).mojibake_repaired_banner),
                                false,
                            ));
                        }
                        Task::batch([
                            operation::snap_to(
                                widget_id(FILE_LIST_SCROLL_ID),
                                operation::RelativeOffset::START,
                            ),
                            preview::maybe_spawn_filmstrip_thumbnails(app),
                        ])
                    }
                    PaneSlot::Secondary => {
                        app.secondary = SecondaryPane::Archive(Box::new(tab));
                        app.refresh_dual_diff_cache();
                        Task::none()
                    }
                }
            }
            Err((err_msg, kind)) => {
                if is_auth_failure(kind) {
                    let title = path
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| path.display().to_string());
                    let shown_err = if matches!(app.modal, ActiveModal::UnlockArchive { .. })
                        || kind == OpenFailureKind::WrongPassword
                        || kind == OpenFailureKind::KeyfileRequired
                    {
                        Some(err_msg)
                    } else {
                        None
                    };
                    open_unlock_modal(
                        app,
                        title,
                        PendingProtectedAction::OpenArchive { path, slot },
                        shown_err,
                    )
                } else {
                    app.toast = Some((err_msg, true));
                    Task::none()
                }
            }
        },

        Message::OpenNestedArchiveRam {
            entry_id,
            virtual_name,
        } => {
            let Some(tab) = app.active_tab() else {
                return Task::none();
            };
            let tab_id = tab.id;
            let parent_archive = tab.archive.clone();
            let parent_pw = tab.password.clone();
            spawn_open_nested_ram(
                Some(tab_id),
                parent_archive,
                parent_pw,
                entry_id,
                virtual_name,
                None,
                None,
            )
        }

        Message::NestedArchiveOpened {
            tab_id,
            entry_id,
            virtual_name,
            result,
            used_password,
        } => match result {
            Ok(nested) => {
                app.modal = ActiveModal::None;
                app.unlock_password = Zeroizing::new(String::new());
                app.unlock_keyfile = None;
                let hide_junk = app.hide_junk;
                let target_tab = if let Some(tid) = tab_id {
                    app.tabs.iter_mut().find(|t| t.id == tid)
                } else {
                    app.active_tab_mut()
                };
                if let Some(tab) = target_tab {
                    tab.push_nested_ram(virtual_name.clone(), nested, used_password);
                    tab.refresh_treemap(hide_junk);
                }
                app.category_filter = None;
                app.search_query.clear();
                app.preview = PreviewState::Empty;
                app.file_list_scroll_y = 0.0;
                app.refresh_dual_diff_cache();
                app.invalidate_file_list_cache();
                app.refresh_file_list_cache();
                let msg = match app.lang {
                    Language::Vi => {
                        format!("Đã mở kho lồng nhau '{virtual_name}' trực tiếp trong RAM ✓")
                    }
                    Language::En => {
                        format!("Opened nested archive '{virtual_name}' directly in RAM ✓")
                    }
                };
                app.toast = Some((msg, false));
                Task::batch([
                    operation::snap_to(
                        widget_id(FILE_LIST_SCROLL_ID),
                        operation::RelativeOffset::START,
                    ),
                    preview::maybe_spawn_filmstrip_thumbnails(app),
                ])
            }
            Err((err_msg, kind)) => {
                if is_auth_failure(kind) {
                    open_unlock_modal(
                        app,
                        virtual_name.clone(),
                        PendingProtectedAction::OpenNestedRam {
                            tab_id,
                            entry_id,
                            virtual_name,
                        },
                        Some(err_msg),
                    )
                } else {
                    app.toast = Some((err_msg, true));
                    Task::none()
                }
            }
        },

        Message::PopNestedArchive => {
            let hide_junk = app.hide_junk;
            if let Some(tab) = app.active_tab_mut()
                && tab.pop_nested()
            {
                tab.refresh_treemap(hide_junk);
                app.category_filter = None;
                app.search_query.clear();
                app.preview = PreviewState::Empty;
                app.file_list_scroll_y = 0.0;
                app.refresh_dual_diff_cache();
                app.invalidate_file_list_cache();
                app.refresh_file_list_cache();
                return Task::batch([
                    operation::snap_to(
                        widget_id(FILE_LIST_SCROLL_ID),
                        operation::RelativeOffset::START,
                    ),
                    preview::reload_selected_preview(app),
                    preview::maybe_spawn_filmstrip_thumbnails(app),
                ]);
            }
            Task::none()
        }

        #[cfg(debug_assertions)]
        Message::GenerateDemoArchive => {
            app.busy_label = Some(t.demo_sample_btn.to_string());
            Task::perform(
                async {
                    tokio::task::spawn_blocking(crate::sample_gen::generate_vietnamese_demo_zip)
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                },
                Message::DemoArchiveReady,
            )
        }

        #[cfg(debug_assertions)]
        Message::DemoArchiveReady(res) => {
            app.busy_label = None;
            match res {
                Ok(path) => spawn_open_archive(path, PaneSlot::Primary, None, None),
                Err(e) => {
                    app.toast = Some((e, true));
                    Task::none()
                }
            }
        }

        Message::SwitchTab(idx) => {
            if idx < app.tabs.len() {
                app.active_tab = idx;
                let hide_junk = app.hide_junk;
                if let Some(tab) = app.active_tab_mut() {
                    tab.refresh_treemap(hide_junk);
                }
                app.preview = PreviewState::Empty;
                app.preview_pdf_page = 0;
                app.file_list_scroll_y = 0.0;
                app.refresh_dual_diff_cache();
                app.invalidate_file_list_cache();
                app.refresh_file_list_cache();
                return Task::batch([
                    operation::snap_to(
                        widget_id(FILE_LIST_SCROLL_ID),
                        operation::RelativeOffset::START,
                    ),
                    preview::reload_selected_preview(app),
                    preview::maybe_spawn_filmstrip_thumbnails(app),
                ]);
            }
            Task::none()
        }

        Message::CloseTab(idx) => {
            if idx < app.tabs.len() {
                let removed_path = app.tabs[idx].path.clone();
                app.tabs.remove(idx);
                // Keep active_tab pointing to the SAME tab when closing a tab to its left!
                if idx < app.active_tab {
                    app.active_tab = app.active_tab.saturating_sub(1);
                } else if app.active_tab >= app.tabs.len() && !app.tabs.is_empty() {
                    app.active_tab = app.tabs.len() - 1;
                }
                app.evict_thumbnails_for_archive(&removed_path);
                app.preview = PreviewState::Empty;
                app.preview_pdf_page = 0;
                app.file_list_scroll_y = 0.0;
                app.refresh_dual_diff_cache();
                app.invalidate_file_list_cache();
                app.refresh_file_list_cache();
                if !app.tabs.is_empty() {
                    let hide_junk = app.hide_junk;
                    if let Some(tab) = app.active_tab_mut() {
                        tab.refresh_treemap(hide_junk);
                    }
                    return Task::batch([
                        operation::snap_to(
                            widget_id(FILE_LIST_SCROLL_ID),
                            operation::RelativeOffset::START,
                        ),
                        preview::reload_selected_preview(app),
                        preview::maybe_spawn_filmstrip_thumbnails(app),
                    ]);
                }
            }
            Task::none()
        }

        Message::CloseSecondaryPane => {
            app.secondary = SecondaryPane::Empty;
            app.refresh_dual_diff_cache();
            Task::none()
        }

        // Extraction flows
        Message::PickSmartExtractAll => {
            if app.is_busy() {
                app.toast = Some((t.busy_wait_toast.to_string(), true));
                return Task::none();
            }
            let default_dir = app
                .active_tab()
                .and_then(|tb| tb.path.parent().map(|p| p.to_path_buf()));
            Task::perform(
                async move {
                    let mut dlg = rfd::AsyncFileDialog::new();
                    if let Some(d) = default_dir.filter(|p| p.exists()) {
                        dlg = dlg.set_directory(d);
                    }
                    dlg.pick_folder().await.map(|h| h.path().to_path_buf())
                },
                |opt| match opt {
                    Some(dest_dir) => Message::RunExtract {
                        dest_dir,
                        selected_only: false,
                    },
                    None => Message::NoOp,
                },
            )
        }

        Message::PickExtractSelected => {
            if app.is_busy() {
                app.toast = Some((t.busy_wait_toast.to_string(), true));
                return Task::none();
            }
            let default_dir = app
                .active_tab()
                .and_then(|tb| tb.path.parent().map(|p| p.to_path_buf()));
            Task::perform(
                async move {
                    let mut dlg = rfd::AsyncFileDialog::new();
                    if let Some(d) = default_dir.filter(|p| p.exists()) {
                        dlg = dlg.set_directory(d);
                    }
                    dlg.pick_folder().await.map(|h| h.path().to_path_buf())
                },
                |opt| match opt {
                    Some(dest_dir) => Message::RunExtract {
                        dest_dir,
                        selected_only: true,
                    },
                    None => Message::NoOp,
                },
            )
        }

        Message::OpenExtractOptionsModal { selected_only } => {
            if app.active_tab().is_none() {
                return Task::none();
            }
            if app.is_busy() {
                app.toast = Some((t.busy_wait_toast.to_string(), true));
                return Task::none();
            }
            if app.extract_form.dest_dir.as_os_str().is_empty()
                && let Some(parent) = app
                    .active_tab()
                    .and_then(|tb| tb.path.parent())
                    .filter(|p| p.exists())
            {
                app.extract_form.dest_dir = parent.to_path_buf();
            }
            app.extract_form.selected_only = selected_only;
            app.modal = ActiveModal::ExtractOptions;
            Task::none()
        }

        Message::ExtractModalPickDest => {
            let cur = app.extract_form.dest_dir.clone();
            Task::perform(
                async move {
                    let mut dlg = rfd::AsyncFileDialog::new();
                    if cur.exists() {
                        dlg = dlg.set_directory(cur);
                    }
                    dlg.pick_folder().await.map(|h| h.path().to_path_buf())
                },
                Message::ExtractModalDestPicked,
            )
        }
        Message::ExtractModalDestPicked(Some(dir)) => {
            app.extract_form.dest_dir = dir;
            Task::none()
        }
        Message::ExtractModalDestPicked(None) => Task::none(),
        Message::ExtractModalModeChanged(m) => {
            app.extract_form.mode = m;
            Task::none()
        }
        Message::ExtractModalOverwriteChanged(ow) => {
            app.extract_form.overwrite = ow;
            Task::none()
        }
        Message::ExtractModalToggleJunk(v) => {
            app.extract_form.strip_os_junk = v;
            Task::none()
        }
        Message::ExtractModalToggleHighRatio(v) => {
            app.extract_form.allow_high_ratio = v;
            Task::none()
        }
        Message::ExtractModalToggleMtime(v) => {
            app.extract_form.restore_mtime = v;
            Task::none()
        }
        Message::ExtractModalToggleFlat(v) => {
            app.extract_form.flat_extract = v;
            Task::none()
        }
        Message::ExtractModalThreadsChanged(n) => {
            app.extract_form.threads = n.clamp(1, 64);
            Task::none()
        }
        Message::ExtractModalSubmit => {
            let dest = app.extract_form.dest_dir.clone();
            let sel_only = app.extract_form.selected_only;
            if dest.as_os_str().is_empty() {
                return Task::none();
            }
            app.modal = ActiveModal::None;
            let opts = ExtractOptions {
                mode: app.extract_form.mode,
                overwrite: app.extract_form.overwrite,
                password: None,
                keyfile_path: None,
                strip_os_junk: app.extract_form.strip_os_junk,
                allow_high_ratio: app.extract_form.allow_high_ratio,
                threads: app.extract_form.threads,
                encoding_override: None,
                restore_mtime: app.extract_form.restore_mtime,
                flat_extract: app.extract_form.flat_extract,
            };
            spawn_extract_active(app, dest, sel_only, opts)
        }

        Message::RunExtract {
            dest_dir,
            selected_only,
        } => {
            let opts = ExtractOptions {
                mode: if selected_only {
                    SmartExtractMode::Direct
                } else {
                    app.extract_form.mode
                },
                overwrite: app.extract_form.overwrite,
                password: None,
                keyfile_path: None,
                strip_os_junk: app.hide_junk,
                allow_high_ratio: false,
                threads: app.thread_count,
                encoding_override: None,
                restore_mtime: app.extract_form.restore_mtime,
                flat_extract: false,
            };
            spawn_extract_active(app, dest_dir, selected_only, opts)
        }

        Message::ExtractFinished {
            tab_id,
            result,
            dest_dir,
            selected_only,
        } => {
            app.busy_label = None;
            app.active_cancel = None;
            match result {
                Ok(rep) => {
                    // Refresh Dual-Pane local folder asynchronously if active
                    let reload_local_task = app.secondary.as_local().map(|local| {
                        Task::done(Message::NavigateLocalDir(
                            PaneSlot::Secondary,
                            local.dir.clone(),
                        ))
                    });
                    let msg = match app.lang {
                        Language::Vi => format!(
                            "Đã giải nén {} tệp ({}) vào {} trong {} ms ✓",
                            rep.files_extracted,
                            format_bytes(rep.bytes_written),
                            rep.output_dir,
                            rep.elapsed_ms
                        ),
                        Language::En => format!(
                            "Extracted {} files ({}) to {} in {} ms ✓",
                            rep.files_extracted,
                            format_bytes(rep.bytes_written),
                            rep.output_dir,
                            rep.elapsed_ms
                        ),
                    };
                    app.toast = Some((msg, false));
                    reload_local_task.unwrap_or_else(Task::none)
                }
                Err((err_msg, kind)) => {
                    if is_auth_failure(kind) {
                        let title = tab_id
                            .and_then(|tid| app.tabs.iter().find(|tb| tb.id == tid))
                            .or_else(|| app.active_tab())
                            .map(|tb| tb.title.clone())
                            .unwrap_or_default();
                        let opts = ExtractOptions {
                            mode: if selected_only {
                                SmartExtractMode::Direct
                            } else {
                                app.extract_form.mode
                            },
                            overwrite: app.extract_form.overwrite,
                            strip_os_junk: app.extract_form.strip_os_junk,
                            allow_high_ratio: app.extract_form.allow_high_ratio,
                            restore_mtime: app.extract_form.restore_mtime,
                            flat_extract: app.extract_form.flat_extract,
                            threads: app.extract_form.threads,
                            ..Default::default()
                        };
                        open_unlock_modal(
                            app,
                            title,
                            PendingProtectedAction::Extract {
                                tab_id,
                                dest_dir,
                                selected_only,
                                opts,
                            },
                            if kind == OpenFailureKind::WrongPassword {
                                Some(err_msg)
                            } else {
                                None
                            },
                        )
                    } else {
                        app.toast = Some((err_msg, true));
                        Task::none()
                    }
                }
            }
        }

        Message::RewriteUtf8Zip => {
            if app.is_busy() {
                app.toast = Some((t.busy_wait_toast.to_string(), true));
                return Task::none();
            }
            let Some(tab) = app.active_tab() else {
                return Task::none();
            };
            if tab.is_in_memory || !tab.archive.driver.format().supports_rewrite_utf8() {
                return Task::none();
            }
            let src = tab.path.clone();
            let decoded = tab.archive.decoded_paths.clone();
            Task::perform(
                async move {
                    let default_name = format!(
                        "{}_utf8.zip",
                        src.file_stem()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_else(|| "archive".into())
                    );
                    let picked = rfd::AsyncFileDialog::new()
                        .set_file_name(default_name)
                        .add_filter("ZIP Archive", &["zip"])
                        .save_file()
                        .await
                        .map(|h| h.path().to_path_buf());
                    let Some(out) = picked else {
                        return Err(String::new());
                    };
                    tokio::task::spawn_blocking(move || {
                        let count =
                            rewrite_zip_utf8(&src, &decoded, &out).map_err(|e| e.to_string())?;
                        Ok((out, count))
                    })
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()))
                },
                |result| Message::RewriteUtf8Finished {
                    result,
                    open_after: false,
                },
            )
        }

        Message::RewriteUtf8Finished { result, open_after } => {
            app.busy_label = None;
            match result {
                Ok((out, count)) => {
                    let msg = match app.lang {
                        Language::Vi => {
                            format!("Đã lưu {count} mục chuẩn UTF-8 NFC → {} ✓", out.display())
                        }
                        Language::En => format!(
                            "Saved {count} clean UTF-8 NFC entries → {} ✓",
                            out.display()
                        ),
                    };
                    app.toast = Some((msg, false));
                    // Open after shell fix-utf8 or reload if rewritten in place
                    if open_after {
                        return spawn_open_archive(out, PaneSlot::Primary, None, None);
                    }
                    if let Some(tab) = app.active_tab()
                        && tab.path == out
                    {
                        return spawn_open_archive(
                            out,
                            PaneSlot::Primary,
                            tab.password.clone(),
                            tab.keyfile.clone(),
                        );
                    }
                    Task::none()
                }
                Err(e) if e.is_empty() => Task::none(),
                Err(e) => {
                    app.toast = Some((e, true));
                    Task::none()
                }
            }
        }

        Message::VerifyIntegrity => {
            if app.is_busy() {
                app.toast = Some((t.busy_wait_toast.to_string(), true));
                return Task::none();
            }
            spawn_verify_active(app, None)
        }

        Message::VerifyFinished {
            tab_id,
            result,
            open_after,
        } => {
            app.busy_label = None;
            app.active_cancel = None;
            match result {
                Ok(rep) => {
                    // Attach report strictly to originating tab (never clobber another tab!)
                    if let Some(tid) = tab_id
                        && let Some(tab) = app.tabs.iter_mut().find(|t| t.id == tid)
                    {
                        tab.verified_report = Some(rep.clone());
                    }
                    if rep.ok {
                        let chunk_note = if rep.chunks_total > 0 {
                            format!(" • {}/{} AEAD", rep.chunks_verified, rep.chunks_total)
                        } else {
                            String::new()
                        };
                        let msg = match app.lang {
                            Language::Vi => format!(
                                "Toàn vẹn 100%: {} tệp ({}{chunk_note}) trong {} ms ✓",
                                rep.files_checked,
                                format_bytes(rep.bytes_checked),
                                rep.elapsed_ms
                            ),
                            Language::En => format!(
                                "100% Verified: {} files ({}{chunk_note}) in {} ms ✓",
                                rep.files_checked,
                                format_bytes(rep.bytes_checked),
                                rep.elapsed_ms
                            ),
                        };
                        app.toast = Some((msg, false));
                    } else {
                        app.modal = ActiveModal::VerifyReport(rep);
                    }
                    if let Some(path) = open_after {
                        return spawn_open_archive(path, PaneSlot::Primary, None, None);
                    }
                    Task::none()
                }
                Err((err_msg, kind)) => {
                    if is_auth_failure(kind) {
                        let title = tab_id
                            .and_then(|tid| app.tabs.iter().find(|tb| tb.id == tid))
                            .or_else(|| app.active_tab())
                            .map(|tb| tb.title.clone())
                            .or_else(|| {
                                open_after
                                    .as_ref()
                                    .and_then(|p| p.file_name())
                                    .map(|s| s.to_string_lossy().into_owned())
                            })
                            .unwrap_or_default();
                        if let Some(path) = open_after
                            && tab_id.is_none()
                        {
                            return open_unlock_modal(
                                app,
                                title,
                                PendingProtectedAction::OpenArchive {
                                    path,
                                    slot: PaneSlot::Primary,
                                },
                                if kind == OpenFailureKind::WrongPassword {
                                    Some(err_msg)
                                } else {
                                    None
                                },
                            );
                        }
                        open_unlock_modal(
                            app,
                            title,
                            PendingProtectedAction::Verify { tab_id },
                            if kind == OpenFailureKind::WrongPassword {
                                Some(err_msg)
                            } else {
                                None
                            },
                        )
                    } else {
                        app.toast = Some((err_msg, true));
                        Task::none()
                    }
                }
            }
        }

        Message::OpenVerifyReportModal => {
            if let Some(rep) = app.active_tab().and_then(|tb| tb.verified_report.clone()) {
                app.modal = ActiveModal::VerifyReport(rep);
            }
            Task::none()
        }

        // Direct archive editing: Add / Delete / Rename
        Message::EditAddFiles => {
            if app.is_busy() {
                app.toast = Some((t.busy_wait_toast.to_string(), true));
                return Task::none();
            }
            if !app.active_tab().map(|tb| tb.is_editable()).unwrap_or(false) {
                return Task::none();
            }
            Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .pick_files()
                        .await
                        .map(|hs| hs.into_iter().map(|h| h.path().to_path_buf()).collect())
                        .unwrap_or_default()
                },
                Message::EditAddInputsPicked,
            )
        }

        Message::EditAddFolder => {
            if app.is_busy() {
                app.toast = Some((t.busy_wait_toast.to_string(), true));
                return Task::none();
            }
            if !app.active_tab().map(|tb| tb.is_editable()).unwrap_or(false) {
                return Task::none();
            }
            Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .pick_folder()
                        .await
                        .map(|h| vec![h.path().to_path_buf()])
                        .unwrap_or_default()
                },
                Message::EditAddInputsPicked,
            )
        }

        Message::EditAddInputsPicked(inputs) => {
            if inputs.is_empty() {
                return Task::none();
            }
            let Some(tab) = app.active_tab() else {
                return Task::none();
            };
            if !tab.is_editable() {
                return Task::none();
            }
            let archive_path = tab.path.clone();
            let target_dir = tab.current_dir.clone();
            let opts = ModifyOptions {
                level: 5,
                threads: app.thread_count,
                password: tab.password.clone(),
                keyfile_path: tab.keyfile.clone(),
                skip_os_junk: app.hide_junk,
                ..Default::default()
            };
            spawn_modify_archive(
                app,
                archive_path,
                vec![ArchiveMutation::AddFiles { inputs, target_dir }],
                opts,
            )
        }

        Message::EditDeleteSelected => {
            if app.is_busy() {
                app.toast = Some((t.busy_wait_toast.to_string(), true));
                return Task::none();
            }
            let Some(tab) = app.active_tab() else {
                return Task::none();
            };
            if !tab.is_editable() {
                return Task::none();
            }
            let paths = tab.selection.selected_paths();
            if paths.is_empty() {
                return Task::none();
            }
            app.modal = ActiveModal::ConfirmDelete {
                archive_path: tab.path.clone(),
                archive_name: tab.title.clone(),
                paths,
            };
            Task::none()
        }

        Message::ConfirmDeleteSubmit => {
            let (archive_path, paths) = match std::mem::replace(&mut app.modal, ActiveModal::None) {
                ActiveModal::ConfirmDelete {
                    archive_path,
                    paths,
                    ..
                } => (archive_path, paths),
                other => {
                    app.modal = other;
                    return Task::none();
                }
            };
            if paths.is_empty() {
                return Task::none();
            }
            let (pw, kf) = app
                .tabs
                .iter()
                .find(|tb| {
                    tb.path
                        .to_string_lossy()
                        .eq_ignore_ascii_case(&archive_path.to_string_lossy())
                })
                .map(|tb| (tb.password.clone(), tb.keyfile.clone()))
                .unwrap_or((None, None));
            let opts = ModifyOptions {
                threads: app.thread_count,
                password: pw,
                keyfile_path: kf,
                skip_os_junk: app.hide_junk,
                ..Default::default()
            };
            spawn_modify_archive(
                app,
                archive_path,
                vec![ArchiveMutation::DeletePaths(paths)],
                opts,
            )
        }

        Message::OpenRenameModal => {
            if app.is_busy() {
                return Task::none();
            }
            let Some(tab) = app.active_tab() else {
                return Task::none();
            };
            if !tab.is_editable() {
                return Task::none();
            }
            let Some(orig) = tab.selection.primary.clone() else {
                return Task::none();
            };
            app.modal = ActiveModal::RenameEntry {
                original_path: orig.clone(),
                new_path: orig,
            };
            operation::focus(widget_id(RENAME_INPUT_ID))
        }

        Message::RenameInputChanged(val) => {
            if let ActiveModal::RenameEntry { new_path, .. } = &mut app.modal {
                *new_path = val;
            }
            Task::none()
        }

        Message::RenameSubmit => {
            let (from, to) = match &app.modal {
                ActiveModal::RenameEntry {
                    original_path,
                    new_path,
                } => (original_path.clone(), new_path.trim().replace('\\', "/")),
                _ => return Task::none(),
            };
            if to.is_empty() || to == from {
                app.modal = ActiveModal::None;
                return Task::none();
            }
            let Some(tab) = app.active_tab() else {
                app.modal = ActiveModal::None;
                return Task::none();
            };
            let archive_path = tab.path.clone();
            let opts = ModifyOptions {
                threads: app.thread_count,
                password: tab.password.clone(),
                keyfile_path: tab.keyfile.clone(),
                ..Default::default()
            };
            app.modal = ActiveModal::None;
            spawn_modify_archive(
                app,
                archive_path,
                vec![ArchiveMutation::RenamePath { from, to }],
                opts,
            )
        }

        Message::ArchiveModified {
            archive_path,
            mutations,
            opts,
            result,
        } => {
            app.busy_label = None;
            app.active_cancel = None;
            match result {
                Ok(rep) => {
                    // Evict stale thumbnails for this modified archive!
                    app.evict_thumbnails_for_archive(&archive_path);
                    let msg = match app.lang {
                        Language::Vi => format!(
                            "Đã cập nhật kho nén (+{} / -{} / ✎{}, {}) trong {} ms ✓",
                            rep.added_count,
                            rep.deleted_count,
                            rep.renamed_count,
                            format_bytes(rep.output_bytes),
                            rep.elapsed_ms
                        ),
                        Language::En => format!(
                            "Updated archive (+{} / -{} / ✎{}, {}) in {} ms ✓",
                            rep.added_count,
                            rep.deleted_count,
                            rep.renamed_count,
                            format_bytes(rep.output_bytes),
                            rep.elapsed_ms
                        ),
                    };
                    app.toast = Some((msg, false));

                    // Reload whichever slot owns this archive!
                    if let Some(tab) = app.tabs.iter().find(|tb| {
                        tb.path
                            .to_string_lossy()
                            .eq_ignore_ascii_case(&archive_path.to_string_lossy())
                    }) {
                        return spawn_open_archive(
                            archive_path,
                            PaneSlot::Primary,
                            tab.password.clone(),
                            tab.keyfile.clone(),
                        );
                    }
                    if let Some(sec) = app.secondary.as_archive()
                        && sec
                            .path
                            .to_string_lossy()
                            .eq_ignore_ascii_case(&archive_path.to_string_lossy())
                    {
                        return spawn_open_archive(
                            archive_path,
                            PaneSlot::Secondary,
                            sec.password.clone(),
                            sec.keyfile.clone(),
                        );
                    }
                    Task::none()
                }
                Err((err_msg, kind)) => {
                    if is_auth_failure(kind) && !mutations.is_empty() {
                        let title = archive_path
                            .file_name()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_default();
                        open_unlock_modal(
                            app,
                            title,
                            PendingProtectedAction::Modify {
                                archive_path,
                                mutations,
                                opts,
                            },
                            Some(err_msg),
                        )
                    } else {
                        app.toast = Some((err_msg, true));
                        Task::none()
                    }
                }
            }
        }

        // Cross-Pane Dual-Pane Transfer
        Message::TransferLeftToRight => {
            if app.is_busy() {
                app.toast = Some((t.busy_wait_toast.to_string(), true));
                return Task::none();
            }
            let Some(left) = app.active_tab() else {
                return Task::none();
            };
            let sel = left.selection.selected_paths();
            match &app.secondary {
                SecondaryPane::Local(local) => {
                    let dest = local.dir.clone();
                    let opts = ExtractOptions {
                        mode: SmartExtractMode::Direct,
                        overwrite: app.extract_form.overwrite,
                        strip_os_junk: app.hide_junk,
                        restore_mtime: app.extract_form.restore_mtime,
                        threads: app.thread_count,
                        ..Default::default()
                    };
                    spawn_extract_active(app, dest, !sel.is_empty(), opts)
                }
                SecondaryPane::Archive(right) => {
                    if !right.is_editable() {
                        let msg = match app.lang {
                            Language::Vi => {
                                "Kho bên phải ở chế độ chỉ đọc (chỉ hỗ trợ ghi vào .zip, .mpk, .7z)."
                            }
                            Language::En => {
                                "Right archive is read-only (only .zip, .mpk, .7z support editing)."
                            }
                        };
                        app.toast = Some((msg.to_string(), true));
                        return Task::none();
                    }
                    // Extract selected from Left archive into TempDir, then AddFiles into Right archive
                    let src_arch = left.archive.clone();
                    let src_pw = left.password.clone();
                    let src_kf = left.keyfile.clone();
                    let right_path = right.path.clone();
                    let right_dir = right.current_dir.clone();
                    let right_pw = right.password.clone();
                    let right_kf = right.keyfile.clone();
                    let threads = app.thread_count;
                    let hide_junk = app.hide_junk;
                    let cancel = CancelToken::new();
                    app.active_cancel = Some(cancel.clone());
                    app.busy_label = Some(t.modifying_now.to_string());
                    app.reset_progress();
                    let shared = app.progress_shared.clone();

                    Task::perform(
                        async move {
                            let rp_clone = right_path.clone();
                            let res = tokio::task::spawn_blocking(move || {
                                let tmp = tempfile::Builder::new()
                                    .prefix("minpack_xpane_")
                                    .tempdir()
                                    .map_err(|e| (e.to_string(), OpenFailureKind::Other))?;
                                let ext_opts = ExtractOptions {
                                    mode: SmartExtractMode::Direct,
                                    password: src_pw,
                                    keyfile_path: src_kf,
                                    strip_os_junk: hide_junk,
                                    threads,
                                    ..Default::default()
                                };
                                let selected_slice = if sel.is_empty() {
                                    None
                                } else {
                                    Some(sel.as_slice())
                                };
                                src_arch
                                    .extract(
                                        selected_slice,
                                        tmp.path(),
                                        &ext_opts,
                                        "xpane-ext",
                                        &NoopProgress,
                                        &cancel,
                                    )
                                    .map_err(|e| classify_core_err(&e))?;
                                let staged_inputs: Vec<PathBuf> = std::fs::read_dir(tmp.path())
                                    .map_err(|e| (e.to_string(), OpenFailureKind::Other))?
                                    .flatten()
                                    .map(|e| e.path())
                                    .collect();
                                let mod_opts = ModifyOptions {
                                    threads,
                                    password: right_pw,
                                    keyfile_path: right_kf,
                                    skip_os_junk: hide_junk,
                                    ..Default::default()
                                };
                                let sink = LiveProgressSink(shared);
                                modify_archive(
                                    &rp_clone,
                                    &[ArchiveMutation::AddFiles {
                                        inputs: staged_inputs,
                                        target_dir: right_dir,
                                    }],
                                    &mod_opts,
                                    "xpane-add",
                                    &sink,
                                    &cancel,
                                )
                                .map_err(|e| classify_core_err(&e))
                            })
                            .await
                            .unwrap_or_else(|e| Err((e.to_string(), OpenFailureKind::Other)));
                            (right_path, res)
                        },
                        |(archive_path, result)| Message::ArchiveModified {
                            archive_path,
                            mutations: Vec::new(),
                            opts: ModifyOptions::default(),
                            result,
                        },
                    )
                }
                SecondaryPane::Empty => Task::none(),
            }
        }

        Message::TransferRightToLeft => {
            if app.is_busy() {
                app.toast = Some((t.busy_wait_toast.to_string(), true));
                return Task::none();
            }
            let Some(left) = app.active_tab() else {
                return Task::none();
            };
            if !left.is_editable() {
                let msg = match app.lang {
                    Language::Vi => {
                        "Kho bên trái không hỗ trợ thêm tệp trực tiếp (chỉ .zip, .mpk, .7z)."
                    }
                    Language::En => {
                        "Left archive does not support direct editing (only .zip, .mpk, .7z)."
                    }
                };
                app.toast = Some((msg.to_string(), true));
                return Task::none();
            }
            let left_path = left.path.clone();
            let left_dir = left.current_dir.clone();
            let left_pw = left.password.clone();
            let left_kf = left.keyfile.clone();

            match &app.secondary {
                SecondaryPane::Local(local) => {
                    let sel_paths = local.selected_paths();
                    if sel_paths.is_empty() {
                        let msg = match app.lang {
                            Language::Vi => "Hãy chọn tệp hoặc thư mục ở khung phải trước.",
                            Language::En => "Select a file or folder in the right pane first.",
                        };
                        app.toast = Some((msg.to_string(), true));
                        return Task::none();
                    }
                    let opts = ModifyOptions {
                        threads: app.thread_count,
                        password: left_pw,
                        keyfile_path: left_kf,
                        skip_os_junk: app.hide_junk,
                        ..Default::default()
                    };
                    spawn_modify_archive(
                        app,
                        left_path,
                        vec![ArchiveMutation::AddFiles {
                            inputs: sel_paths,
                            target_dir: left_dir,
                        }],
                        opts,
                    )
                }
                SecondaryPane::Archive(right) => {
                    let src_arch = right.archive.clone();
                    let src_pw = right.password.clone();
                    let src_kf = right.keyfile.clone();
                    let sel = right.selection.selected_paths();
                    let threads = app.thread_count;
                    let hide_junk = app.hide_junk;
                    let cancel = CancelToken::new();
                    app.active_cancel = Some(cancel.clone());
                    app.busy_label = Some(t.modifying_now.to_string());
                    app.reset_progress();
                    let shared = app.progress_shared.clone();
                    Task::perform(
                        async move {
                            let lp_clone = left_path.clone();
                            let res = tokio::task::spawn_blocking(move || {
                                let tmp = tempfile::Builder::new()
                                    .prefix("minpack_xpane_")
                                    .tempdir()
                                    .map_err(|e| (e.to_string(), OpenFailureKind::Other))?;
                                let ext_opts = ExtractOptions {
                                    mode: SmartExtractMode::Direct,
                                    password: src_pw,
                                    keyfile_path: src_kf,
                                    strip_os_junk: hide_junk,
                                    threads,
                                    ..Default::default()
                                };
                                let selected_slice = if sel.is_empty() {
                                    None
                                } else {
                                    Some(sel.as_slice())
                                };
                                src_arch
                                    .extract(
                                        selected_slice,
                                        tmp.path(),
                                        &ext_opts,
                                        "xpane-ext2",
                                        &NoopProgress,
                                        &cancel,
                                    )
                                    .map_err(|e| classify_core_err(&e))?;
                                let staged_inputs: Vec<PathBuf> = std::fs::read_dir(tmp.path())
                                    .map_err(|e| (e.to_string(), OpenFailureKind::Other))?
                                    .flatten()
                                    .map(|e| e.path())
                                    .collect();
                                let mod_opts = ModifyOptions {
                                    threads,
                                    password: left_pw,
                                    keyfile_path: left_kf,
                                    skip_os_junk: hide_junk,
                                    ..Default::default()
                                };
                                let sink = LiveProgressSink(shared);
                                modify_archive(
                                    &lp_clone,
                                    &[ArchiveMutation::AddFiles {
                                        inputs: staged_inputs,
                                        target_dir: left_dir,
                                    }],
                                    &mod_opts,
                                    "xpane-add2",
                                    &sink,
                                    &cancel,
                                )
                                .map_err(|e| classify_core_err(&e))
                            })
                            .await
                            .unwrap_or_else(|e| Err((e.to_string(), OpenFailureKind::Other)));
                            (left_path, res)
                        },
                        |(archive_path, result)| Message::ArchiveModified {
                            archive_path,
                            mutations: Vec::new(),
                            opts: ModifyOptions::default(),
                            result,
                        },
                    )
                }
                SecondaryPane::Empty => Task::none(),
            }
        }

        // Smart Drop-In Choice Modal
        Message::DropChoiceAddToCurrent => {
            let paths = match std::mem::replace(&mut app.modal, ActiveModal::None) {
                ActiveModal::DropFilesChoice { paths } => paths,
                other => {
                    app.modal = other;
                    return Task::none();
                }
            };
            handle_archive_message(app, Message::EditAddInputsPicked(paths))
        }
        Message::DropChoiceCreateNew => {
            let paths = match std::mem::replace(&mut app.modal, ActiveModal::None) {
                ActiveModal::DropFilesChoice { paths } => paths,
                other => {
                    app.modal = other;
                    return Task::none();
                }
            };
            app.create_form.reset_for(CreateFormat::ZipZstd, paths);
            app.modal = ActiveModal::CreateArchive;
            Task::none()
        }

        // Create Archive / Argon2id Vault Modal
        Message::OpenCreateModal(fmt) => {
            if app.is_busy() {
                app.toast = Some((t.busy_wait_toast.to_string(), true));
                return Task::none();
            }
            app.create_form.reset_for(fmt, Vec::new());
            app.modal = ActiveModal::CreateArchive;
            Task::none()
        }

        Message::CloseModal => {
            // Wipe modal secrets immediately from RAM!
            app.unlock_password = Zeroizing::new(String::new());
            app.unlock_keyfile = None;
            app.create_form.wipe_secrets();
            app.modal = ActiveModal::None;
            Task::none()
        }

        Message::CreateAddFiles => Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .pick_files()
                    .await
                    .map(|hs| hs.into_iter().map(|h| h.path().to_path_buf()).collect())
                    .unwrap_or_default()
            },
            Message::CreateInputsPicked,
        ),

        Message::CreateAddFolder => Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .pick_folder()
                    .await
                    .map(|h| vec![h.path().to_path_buf()])
                    .unwrap_or_default()
            },
            Message::CreateInputsPicked,
        ),

        Message::CreateInputsPicked(paths) => {
            for p in paths {
                if !app.create_form.inputs.contains(&p) {
                    app.create_form.inputs.push(p);
                }
            }
            Task::none()
        }
        Message::CreateRemoveInput(idx) => {
            if idx < app.create_form.inputs.len() {
                app.create_form.inputs.remove(idx);
            }
            Task::none()
        }
        Message::CreateClearInputs => {
            app.create_form.inputs.clear();
            Task::none()
        }
        Message::CreateFormatChanged(fmt) => {
            app.create_form.format = fmt;
            Task::none()
        }
        Message::CreateLevelChanged(lvl) => {
            app.create_form.level = lvl.clamp(0, 9);
            Task::none()
        }
        Message::CreateArgonPresetChanged(pr) => {
            app.create_form.argon_preset = pr;
            Task::none()
        }
        Message::CreateToggleSolid(v) => {
            app.create_form.solid = v;
            Task::none()
        }
        Message::CreateSplitChanged(sp) => {
            app.create_form.split = sp;
            Task::none()
        }
        Message::CreatePasswordChanged(pw) => {
            app.create_form.password = Zeroizing::new(pw);
            Task::none()
        }
        Message::CreatePickKeyfile => Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .pick_file()
                    .await
                    .map(|h| h.path().to_path_buf())
            },
            Message::CreateKeyfilePicked,
        ),
        Message::CreateKeyfilePicked(kf) => {
            app.create_form.keyfile_path = kf;
            Task::none()
        }
        Message::CreateClearKeyfile => {
            app.create_form.keyfile_path = None;
            Task::none()
        }

        Message::CreateSubmit => {
            if app.create_form.inputs.is_empty() {
                return Task::none();
            }
            let ext = match app.create_form.format {
                CreateFormat::Zip | CreateFormat::ZipZstd => "zip",
                CreateFormat::SevenZ => "7z",
                CreateFormat::Tar => "tar",
                CreateFormat::TarZst => "tar.zst",
                CreateFormat::TarGz => "tar.gz",
                CreateFormat::TarXz => "tar.xz",
                CreateFormat::TarBz2 => "tar.bz2",
                CreateFormat::MpkVault => "mpk",
            };
            let stem = app
                .create_form
                .inputs
                .first()
                .and_then(|p| p.file_stem())
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "Archive".into());
            let default_name = format!("{stem}.{ext}");
            Task::perform(
                async move {
                    rfd::AsyncFileDialog::new()
                        .set_file_name(default_name)
                        .save_file()
                        .await
                        .map(|h| h.path().to_path_buf())
                },
                Message::CreateOutputPicked,
            )
        }

        Message::CreateOutputPicked(None) => Task::none(),
        Message::CreateOutputPicked(Some(out_path)) => {
            let inputs = app.create_form.inputs.clone();
            let pw_opt = if app.create_form.password.is_empty() {
                None
            } else {
                Some(app.create_form.password.clone())
            };
            let opts = CompressOptions {
                format: app.create_form.format,
                level: app.create_form.level,
                threads: app.thread_count,
                password: pw_opt,
                keyfile_path: app.create_form.keyfile_path.clone(),
                encrypt_headers: true,
                argon2_preset: app.create_form.argon_preset,
                skip_os_junk: app.hide_junk,
                solid: app.create_form.solid,
                split_size_bytes: app.create_form.split.bytes(),
            };
            app.create_form.wipe_secrets();
            app.modal = ActiveModal::None;
            let cancel = CancelToken::new();
            app.active_cancel = Some(cancel.clone());
            app.busy_label = Some(t.compressing_now.to_string());
            app.reset_progress();
            let shared = app.progress_shared.clone();

            Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || {
                        let sink = LiveProgressSink(shared);
                        create_archive(&inputs, &out_path, &opts, "ui-create", &sink, &cancel)
                            .map_err(|e| e.to_string())
                    })
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()))
                },
                Message::CreateFinished,
            )
        }

        Message::CreateFinished(res) => {
            app.busy_label = None;
            app.active_cancel = None;
            match res {
                Ok(rep) => {
                    let msg = match app.lang {
                        Language::Vi => format!(
                            "Đã tạo {} ({} tệp, {} → {}, tiết kiệm {:.1}%) ✓",
                            rep.output_path,
                            rep.files_archived,
                            format_bytes(rep.input_bytes),
                            format_bytes(rep.output_bytes),
                            rep.ratio_percent
                        ),
                        Language::En => format!(
                            "Created {} ({} files, {} → {}, {:.1}% saved) ✓",
                            rep.output_path,
                            rep.files_archived,
                            format_bytes(rep.input_bytes),
                            format_bytes(rep.output_bytes),
                            rep.ratio_percent
                        ),
                    };
                    app.toast = Some((msg, false));
                    if let Some(local) = app.secondary.as_local() {
                        return Task::done(Message::NavigateLocalDir(
                            PaneSlot::Secondary,
                            local.dir.clone(),
                        ));
                    }
                    Task::none()
                }
                Err(e) => {
                    app.toast = Some((e, true));
                    Task::none()
                }
            }
        }

        // Unlock Modal (auto-resumes Open, Preview, Extract, Verify, Modify, Nested!)
        Message::UnlockPasswordChanged(pw) => {
            app.unlock_password = Zeroizing::new(pw);
            Task::none()
        }
        Message::UnlockPickKeyfile => Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .pick_file()
                    .await
                    .map(|h| h.path().to_path_buf())
            },
            Message::UnlockKeyfilePicked,
        ),
        Message::UnlockKeyfilePicked(kf) => {
            app.unlock_keyfile = kf;
            Task::none()
        }
        Message::UnlockClearKeyfile => {
            app.unlock_keyfile = None;
            Task::none()
        }
        Message::UnlockSubmit => {
            let pending = match std::mem::replace(&mut app.modal, ActiveModal::None) {
                ActiveModal::UnlockArchive { action, .. } => action,
                other => {
                    app.modal = other;
                    return Task::none();
                }
            };
            let pw = if app.unlock_password.is_empty() {
                None
            } else {
                Some(app.unlock_password.clone())
            };
            let kf = app.unlock_keyfile.clone();
            app.unlock_password = Zeroizing::new(String::new());
            app.unlock_keyfile = None;

            match pending {
                PendingProtectedAction::OpenArchive { path, slot } => {
                    spawn_open_archive(path, slot, pw, kf)
                }
                PendingProtectedAction::OpenNestedRam {
                    tab_id,
                    entry_id,
                    virtual_name,
                } => {
                    let tab_opt = tab_id
                        .and_then(|tid| app.tabs.iter().find(|t| t.id == tid))
                        .or_else(|| app.active_tab());
                    let Some(tab) = tab_opt else {
                        return Task::none();
                    };
                    spawn_open_nested_ram(
                        Some(tab.id),
                        tab.archive.clone(),
                        tab.password.clone(),
                        entry_id,
                        virtual_name,
                        pw,
                        kf,
                    )
                }
                PendingProtectedAction::PreviewEntry {
                    source,
                    entry_path,
                    pdf_page,
                } => match source {
                    PaneSlot::Secondary => {
                        if let Some(sec) = app.secondary.as_archive_mut() {
                            sec.password = pw;
                            if kf.is_some() {
                                sec.keyfile = kf;
                            }
                        }
                        preview::spawn_preview_for_secondary(app, &entry_path, pdf_page)
                    }
                    PaneSlot::Primary => {
                        if let Some(tab) = app.active_tab_mut() {
                            tab.password = pw;
                            if kf.is_some() {
                                tab.keyfile = kf;
                            }
                        }
                        preview::spawn_preview_for_path(app, &entry_path, pdf_page)
                    }
                },
                PendingProtectedAction::Extract {
                    tab_id,
                    dest_dir,
                    selected_only,
                    opts,
                } => {
                    let tab_mut = if let Some(tid) = tab_id {
                        app.tabs.iter_mut().find(|t| t.id == tid)
                    } else {
                        app.active_tab_mut()
                    };
                    if let Some(tab) = tab_mut {
                        tab.password = pw;
                        if kf.is_some() {
                            tab.keyfile = kf;
                        }
                    }
                    spawn_extract_for_tab(app, tab_id, dest_dir, selected_only, opts)
                }
                PendingProtectedAction::Verify { tab_id } => {
                    let tab_mut = if let Some(tid) = tab_id {
                        app.tabs.iter_mut().find(|t| t.id == tid)
                    } else {
                        app.active_tab_mut()
                    };
                    if let Some(tab) = tab_mut {
                        tab.password = pw;
                        if kf.is_some() {
                            tab.keyfile = kf;
                        }
                    }
                    spawn_verify_active(app, tab_id)
                }
                PendingProtectedAction::Modify {
                    archive_path,
                    mutations,
                    mut opts,
                } => {
                    if let Some(tab) = app.tabs.iter_mut().find(|tb| {
                        tb.path
                            .to_string_lossy()
                            .eq_ignore_ascii_case(&archive_path.to_string_lossy())
                    }) {
                        tab.password = pw.clone();
                        if kf.is_some() {
                            tab.keyfile = kf.clone();
                        }
                    }
                    if mutations.is_empty() {
                        return Task::none();
                    }
                    opts.password = pw;
                    opts.keyfile_path = kf;
                    spawn_modify_archive(app, archive_path, mutations, opts)
                }
            }
        }

        _ => Task::none(),
    }
}

fn spawn_extract_active(
    app: &mut MinPackApp,
    dest_dir: PathBuf,
    selected_only: bool,
    opts: ExtractOptions,
) -> Task<Message> {
    let tab_id = app.active_tab().map(|t| t.id);
    spawn_extract_for_tab(app, tab_id, dest_dir, selected_only, opts)
}

fn spawn_extract_for_tab(
    app: &mut MinPackApp,
    tab_id: Option<u64>,
    dest_dir: PathBuf,
    selected_only: bool,
    mut opts: ExtractOptions,
) -> Task<Message> {
    let tab_opt = tab_id
        .and_then(|tid| app.tabs.iter().find(|t| t.id == tid))
        .or_else(|| app.active_tab());
    let Some(tab) = tab_opt else {
        return Task::none();
    };
    let resolved_tab_id = Some(tab.id);
    let archive = tab.archive.clone();
    opts.password = tab.password.clone();
    opts.keyfile_path = tab.keyfile.clone();
    opts.encoding_override = Some(tab.archive.encoding_choice);

    let selected_paths = if selected_only {
        let paths = tab.selection.selected_paths();
        if paths.is_empty() { None } else { Some(paths) }
    } else {
        None
    };

    let cancel = CancelToken::new();
    app.active_cancel = Some(cancel.clone());
    app.busy_label = Some(tr(app.lang).extracting_now.to_string());
    app.reset_progress();
    let shared = app.progress_shared.clone();

    Task::perform(
        async move {
            let d_clone = dest_dir.clone();
            let res = tokio::task::spawn_blocking(move || {
                let sink = LiveProgressSink(shared);
                archive
                    .extract(
                        selected_paths.as_deref(),
                        &d_clone,
                        &opts,
                        "ui-extract",
                        &sink,
                        &cancel,
                    )
                    .map_err(|e| classify_core_err(&e))
            })
            .await
            .unwrap_or_else(|e| Err((e.to_string(), OpenFailureKind::Other)));
            (resolved_tab_id, res, dest_dir, selected_only)
        },
        |(tab_id, result, dest_dir, selected_only)| Message::ExtractFinished {
            tab_id,
            result,
            dest_dir,
            selected_only,
        },
    )
}

fn spawn_verify_active(app: &mut MinPackApp, tab_id: Option<u64>) -> Task<Message> {
    let tab_opt = tab_id
        .and_then(|tid| app.tabs.iter().find(|t| t.id == tid))
        .or_else(|| app.active_tab());
    let Some(tab) = tab_opt else {
        return Task::none();
    };
    let resolved_tab_id = Some(tab.id);
    let archive = tab.archive.clone();
    let pw = tab.password.clone();
    let cancel = CancelToken::new();
    app.active_cancel = Some(cancel.clone());
    app.busy_label = Some(tr(app.lang).verifying_now.to_string());
    app.reset_progress();
    let shared = app.progress_shared.clone();

    Task::perform(
        async move {
            let res = tokio::task::spawn_blocking(move || {
                let sink = LiveProgressSink(shared);
                archive
                    .verify(
                        pw.as_deref().map(|s| s.as_bytes()),
                        "ui-verify",
                        &sink,
                        &cancel,
                    )
                    .map_err(|e| classify_core_err(&e))
            })
            .await
            .unwrap_or_else(|e| Err((e.to_string(), OpenFailureKind::Other)));
            (resolved_tab_id, res)
        },
        |(tab_id, result)| Message::VerifyFinished {
            tab_id,
            result,
            open_after: None,
        },
    )
}

fn spawn_modify_archive(
    app: &mut MinPackApp,
    archive_path: PathBuf,
    mutations: Vec<ArchiveMutation>,
    opts: ModifyOptions,
) -> Task<Message> {
    let cancel = CancelToken::new();
    app.active_cancel = Some(cancel.clone());
    app.busy_label = Some(tr(app.lang).modifying_now.to_string());
    app.reset_progress();
    let shared = app.progress_shared.clone();

    Task::perform(
        async move {
            let p_clone = archive_path.clone();
            let mut_clone = mutations.clone();
            let opts_clone = opts.clone();
            let res = tokio::task::spawn_blocking(move || {
                let sink = LiveProgressSink(shared);
                modify_archive(
                    &p_clone,
                    &mut_clone,
                    &opts_clone,
                    "ui-modify",
                    &sink,
                    &cancel,
                )
                .map_err(|e| classify_core_err(&e))
            })
            .await
            .unwrap_or_else(|e| Err((e.to_string(), OpenFailureKind::Other)));
            (archive_path, mutations, opts, res)
        },
        |(archive_path, mutations, opts, result)| Message::ArchiveModified {
            archive_path,
            mutations,
            opts,
            result,
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn spawn_open_nested_ram(
    tab_id: Option<u64>,
    parent_archive: Arc<OpenedArchive>,
    parent_pw: Option<Zeroizing<String>>,
    entry_id: u32,
    virtual_name: String,
    nested_pw: Option<Zeroizing<String>>,
    nested_kf: Option<PathBuf>,
) -> Task<Message> {
    const MAX_NESTED_RAM_BYTES: usize = 128 * 1024 * 1024;
    Task::perform(
        async move {
            let name_clone = virtual_name.clone();
            let pw_clone = nested_pw.clone();
            let res = tokio::task::spawn_blocking(move || {
                let bytes = parent_archive
                    .read_entry_cached(
                        entry_id,
                        parent_pw.as_deref().map(|s| s.as_bytes()),
                        MAX_NESTED_RAM_BYTES,
                    )
                    .map_err(|e| classify_core_err(&e))?;
                OpenedArchive::open_from_bytes(
                    &name_clone,
                    bytes,
                    pw_clone.as_deref().map(|s| s.as_bytes()),
                    nested_kf.as_deref(),
                    EncodingChoice::Auto,
                )
                .map(Arc::new)
                .map_err(|e| classify_core_err(&e))
            })
            .await
            .unwrap_or_else(|e| Err((e.to_string(), OpenFailureKind::Other)));
            (tab_id, entry_id, virtual_name, res, nested_pw)
        },
        |(tab_id, entry_id, virtual_name, result, used_password)| Message::NestedArchiveOpened {
            tab_id,
            entry_id,
            virtual_name,
            result,
            used_password,
        },
    )
}
