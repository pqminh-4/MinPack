//! Ed25519 v2 Auto-Update Handlers:
//! - Never saves `last_checked_unix` on network errors (retries next boot cleanly)
//! - Uses `SelectedArtifact` (`offer.selected`) & private per-user staging
//! - Non-blocking async `launch_update_apply` via `Task::perform`
//! - Non-error toast when user cancels download
//! - Opens GitHub release page via safe Win32 `ShellExecuteW` (`open_url_safe`)

use crate::i18n::{Language, tr};
use crate::message::Message;
use crate::platform::win_shell;
use crate::state::{ActiveModal, MinPackApp, UpdateState};
use iced::Task;
use iced::widget::markdown;
use minpack_core::CancelToken;
use minpack_updater::{
    CheckOutcome, DownloadProgress, UpdateError, check_official_update, create_private_staging_dir,
    detect_install_mode, download_verified_artifact, is_newer_version, launch_update_apply,
    validate_allowed_release_url,
};

pub fn handle_update_message(app: &mut MinPackApp, msg: Message) -> Task<Message> {
    let t = tr(app.lang);

    match msg {
        Message::CheckForUpdates(manual) => {
            if matches!(
                app.update_state,
                UpdateState::Checking | UpdateState::Downloading { .. } | UpdateState::Applying
            ) {
                return Task::none();
            }
            app.update_state = UpdateState::Checking;
            if manual {
                app.toast = Some((t.update_checking.to_string(), false));
            }
            let skipped = if manual {
                None
            } else {
                app.settings.skipped_version.clone()
            };
            Task::perform(
                async move {
                    let res = tokio::task::spawn_blocking(move || {
                        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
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
                    .unwrap_or_else(|e| Err(e.to_string()));
                    (manual, res)
                },
                |(manual, result)| Message::UpdateCheckFinished { manual, result },
            )
        }

        Message::UpdateCheckFinished { manual, result } => match result {
            Ok(CheckOutcome::UpdateAvailable(offer)) => {
                // Monotonic rollback/freeze guard: reject signed releases older than highest_seen_version!
                if let Some(ref highest) = app.settings.highest_seen_version
                    && is_newer_version(&offer.manifest.version, highest).unwrap_or(false)
                {
                    let err = match app.lang {
                        Language::Vi => format!(
                            "Từ chối bản cập nhật v{} vì cũ hơn phiên bản cao nhất đã biết (v{highest}).",
                            offer.manifest.version
                        ),
                        Language::En => format!(
                            "Rejected update v{} because it is older than highest seen version v{highest}.",
                            offer.manifest.version
                        ),
                    };
                    app.update_state = UpdateState::Error(err.clone());
                    if manual {
                        app.toast = Some((err, true));
                    }
                    return Task::none();
                }

                // Save last_checked_unix & highest_seen_version ONLY on valid successful check!
                app.settings.last_checked_unix = Some(chrono::Utc::now().timestamp());
                let should_bump_highest = app
                    .settings
                    .highest_seen_version
                    .as_deref()
                    .map(|prev| is_newer_version(prev, &offer.manifest.version).unwrap_or(false))
                    .unwrap_or(true);
                if should_bump_highest {
                    app.settings.highest_seen_version = Some(offer.manifest.version.clone());
                }
                app.save_settings_quietly();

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
                app.update_state = UpdateState::Available {
                    offer,
                    notes_vi,
                    notes_en,
                };
                if manual {
                    app.modal = ActiveModal::Update;
                    app.toast = None;
                } else {
                    let msg = match app.lang {
                        Language::Vi => format!("Có bản cập nhật MinPack v{ver} (Ed25519 v2) ✓"),
                        Language::En => format!("MinPack v{ver} update available (Ed25519 v2) ✓"),
                    };
                    app.toast = Some((msg, false));
                }
                Task::none()
            }
            Ok(CheckOutcome::UpToDate { current_version }) => {
                app.settings.last_checked_unix = Some(chrono::Utc::now().timestamp());
                app.save_settings_quietly();
                app.update_state = UpdateState::Idle;
                if manual {
                    app.toast = Some((
                        format!("{} (v{current_version}) ✓", t.update_up_to_date),
                        false,
                    ));
                }
                Task::none()
            }
            Ok(CheckOutcome::Skipped { .. }) => {
                app.settings.last_checked_unix = Some(chrono::Utc::now().timestamp());
                app.save_settings_quietly();
                app.update_state = UpdateState::Idle;
                Task::none()
            }
            Err(err) => {
                // Do NOT touch `last_checked_unix` on network failure so next launch retries!
                app.update_state = UpdateState::Error(err.clone());
                if manual {
                    app.toast = Some((err, true));
                }
                Task::none()
            }
        },

        Message::OpenUpdateModal => {
            app.modal = ActiveModal::Update;
            Task::none()
        }

        Message::StartUpdateDownload => {
            if app.busy_label.is_some() {
                app.toast = Some((t.busy_wait_toast.to_string(), true));
                return Task::none();
            }
            let (offer, notes_vi, notes_en) =
                match std::mem::replace(&mut app.update_state, UpdateState::Idle) {
                    UpdateState::Available {
                        offer,
                        notes_vi,
                        notes_en,
                    } => (offer, notes_vi, notes_en),
                    other => {
                        app.update_state = other;
                        return Task::none();
                    }
                };
            let info = offer.selected.info().clone();
            let total = info.size_bytes;
            *app.update_progress.lock() = DownloadProgress {
                bytes_done: 0,
                total_bytes: total,
                speed_bps: 0,
            };
            let cancel = CancelToken::new();
            app.update_cancel = Some(cancel.clone());
            let offer_for_task = offer.clone();
            let prog_arc = app.update_progress.clone();
            app.update_state = UpdateState::Downloading {
                offer,
                notes_vi,
                notes_en,
                done: 0,
                total,
                speed_bps: 0,
            };

            Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || {
                        let staging = create_private_staging_dir(&format!(
                            "v{}",
                            offer_for_task.manifest.version
                        ))
                        .map_err(|e| (e.to_string(), false))?;
                        let path =
                            download_verified_artifact(&info, &staging, true, &cancel, |p| {
                                *prog_arc.lock() = p;
                            })
                            .map_err(|e| {
                                let cancelled = matches!(e, UpdateError::Cancelled);
                                (e.to_string(), cancelled)
                            })?;
                        Ok((path, offer_for_task))
                    })
                    .await
                    .unwrap_or_else(|e| Err((e.to_string(), false)))
                },
                Message::UpdateDownloadFinished,
            )
        }

        Message::CancelUpdateDownload => {
            if let Some(c) = app.update_cancel.take() {
                c.cancel();
            }
            Task::none()
        }

        Message::PollUpdateDownload => {
            let p = *app.update_progress.lock();
            if let UpdateState::Downloading {
                done,
                total,
                speed_bps,
                ..
            } = &mut app.update_state
            {
                *done = p.bytes_done;
                if p.total_bytes > 0 {
                    *total = p.total_bytes;
                }
                *speed_bps = p.speed_bps;
            }
            Task::none()
        }

        Message::UpdateDownloadFinished(res) => {
            app.update_cancel = None;
            match res {
                Ok((downloaded_path, offer)) => {
                    // Apply update asynchronously so ZIP extraction / setup spawn never blocks UI thread!
                    app.update_state = UpdateState::Applying;
                    let selected = offer.selected.clone();
                    Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                                launch_update_apply(
                                    &downloaded_path,
                                    &selected,
                                    &exe,
                                    env!("CARGO_PKG_VERSION"),
                                    true,
                                )
                                .map_err(|e| e.to_string())
                            })
                            .await
                            .unwrap_or_else(|e| Err(e.to_string()))
                        },
                        Message::UpdateApplyFinished,
                    )
                }
                Err((err, cancelled)) => {
                    // Restore Available state so user can retry cleanly without re-checking!
                    if let UpdateState::Downloading {
                        offer,
                        notes_vi,
                        notes_en,
                        ..
                    } = std::mem::replace(&mut app.update_state, UpdateState::Idle)
                    {
                        app.update_state = UpdateState::Available {
                            offer,
                            notes_vi,
                            notes_en,
                        };
                    }
                    if cancelled {
                        app.toast = Some((t.update_cancelled_toast.to_string(), false));
                    } else {
                        app.toast = Some((err, true));
                    }
                    Task::none()
                }
            }
        }

        Message::UpdateApplyFinished(res) => match res {
            Ok(()) => {
                // Save current window settings before exiting for seamless relaunch
                app.settings.window_width = Some(app.window_size.0.max(1040) as f32);
                app.settings.window_height = Some(app.window_size.1.max(680) as f32);
                app.save_settings_quietly();
                iced::exit()
            }
            Err(err) => {
                app.update_state = UpdateState::Error(err.clone());
                app.toast = Some((err, true));
                Task::none()
            }
        },

        Message::SkipAvailableVersion => {
            if let UpdateState::Available { offer, .. } = &app.update_state {
                app.settings.skipped_version = Some(offer.manifest.version.clone());
                app.save_settings_quietly();
            }
            app.update_state = UpdateState::Idle;
            app.modal = ActiveModal::None;
            Task::none()
        }

        Message::ToggleAutoCheckUpdates => {
            app.settings.auto_check_updates = !app.settings.auto_check_updates;
            app.save_settings_quietly();
            Task::none()
        }

        Message::OpenReleasePage(url) => {
            if let Err(err) = validate_allowed_release_url(&url)
                .map_err(|e| e.to_string())
                .and_then(|_| win_shell::open_url_safe(&url))
            {
                app.toast = Some((err, true));
            }
            Task::none()
        }

        _ => Task::none(),
    }
}
