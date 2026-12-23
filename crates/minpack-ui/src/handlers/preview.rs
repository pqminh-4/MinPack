//! Zero-Extract RAM Preview Loader with Monotonic Anti-Race Request IDs,
//! Automatic Unlock Prompting for Encrypted Entries, PDF Zoom, Safe Markdown Links,
//! Full Syntect Language Mapping, and Swiss Porcelain RAM Thumbnail Cache.

use crate::handlers::archive::{classify_core_err, is_auth_failure, open_unlock_modal};
use crate::i18n::{Language, tr};
use crate::message::{LoadedPreviewPayload, Message, OpenFailureKind, PaneSlot};
use crate::platform::win_shell;
use crate::state::{MinPackApp, PendingProtectedAction, PreviewState, ThumbEntry};
use crate::theme::LayoutMode;
use iced::Task;
use iced::widget::{image, markdown, text_editor};
use minpack_core::{
    EncodingChoice, OpenedArchive, PreviewKind, classify_preview, decode_image_rgba,
    decode_preview_text, render_pdf_page_rgba,
};
use std::sync::Arc;
use std::time::Instant;
use zeroize::Zeroizing;

const MAX_PREVIEW_BYTES: usize = 20 * 1024 * 1024;
const MAX_TEXT_PREVIEW_CHARS: usize = 65_536;

pub fn reload_selected_preview(app: &mut MinPackApp) -> Task<Message> {
    let page = app.preview_pdf_page;
    match app.preview_source {
        PaneSlot::Secondary => {
            if let Some(sel) = app
                .secondary
                .as_archive()
                .and_then(|tb| tb.selection.primary.clone())
            {
                return spawn_preview_for_secondary(app, &sel, page);
            }
        }
        PaneSlot::Primary => {}
    }
    if let Some(sel) = app.active_tab().and_then(|tb| tb.selection.primary.clone()) {
        spawn_preview_for_path(app, &sel, page)
    } else {
        app.preview = PreviewState::Empty;
        Task::none()
    }
}

pub fn spawn_preview_for_path(
    app: &mut MinPackApp,
    entry_path: &str,
    pdf_page: usize,
) -> Task<Message> {
    let Some(tab) = app.active_tab() else {
        return Task::none();
    };
    let archive = tab.archive.clone();
    let password = tab.password.clone();
    let zoom = app.preview_pdf_zoom;
    app.preview_source = PaneSlot::Primary;
    spawn_preview_from_archive(
        app,
        PaneSlot::Primary,
        archive,
        password,
        entry_path,
        pdf_page,
        zoom,
    )
}

pub fn spawn_preview_for_secondary(
    app: &mut MinPackApp,
    entry_path: &str,
    pdf_page: usize,
) -> Task<Message> {
    let Some(sec) = app.secondary.as_archive() else {
        return Task::none();
    };
    let archive = sec.archive.clone();
    let password = sec.password.clone();
    let zoom = app.preview_pdf_zoom;
    app.preview_source = PaneSlot::Secondary;
    spawn_preview_from_archive(
        app,
        PaneSlot::Secondary,
        archive,
        password,
        entry_path,
        pdf_page,
        zoom,
    )
}

fn spawn_preview_from_archive(
    app: &mut MinPackApp,
    source: PaneSlot,
    archive: Arc<OpenedArchive>,
    password: Option<Zeroizing<String>>,
    entry_path: &str,
    pdf_page: usize,
    pdf_zoom: f32,
) -> Task<Message> {
    let Some(item) = archive.vfs.get_by_path(entry_path).cloned() else {
        return Task::none();
    };

    app.preview_request_id = app.preview_request_id.wrapping_add(1);
    let req_id = app.preview_request_id;

    if item.is_dir {
        let child_count = archive.vfs.list_dir(&item.path, app.hide_junk).len();
        let t = tr(app.lang);
        let detail = match app.lang {
            Language::Vi => format!("{child_count} mục bên trong '{}'", item.path),
            Language::En => format!("{child_count} items inside '{}'", item.path),
        };
        app.preview = PreviewState::Info {
            entry_name: item.name,
            title: t.folder_label.to_string(),
            detail,
        };
        return Task::none();
    }

    let Some(entry_id) = item.entry_id else {
        return Task::none();
    };

    app.preview = PreviewState::Loading {
        entry_name: item.name.clone(),
    };

    let ep = entry_path.to_string();
    let name = item.name.clone();
    let raw_size = item.size;
    let enc_choice = archive.encoding_choice;
    let pdf_max_dim = (880.0 * pdf_zoom.clamp(0.75, 2.5)) as u32;

    Task::perform(
        async move {
            let ep_clone = ep.clone();
            let res = tokio::task::spawn_blocking(move || {
                let t0 = Instant::now();
                let (kind_probe, _, _) = classify_preview(&name, &[]);
                if matches!(kind_probe, PreviewKind::NestedArchive) {
                    return Ok(LoadedPreviewPayload::NestedArchive {
                        entry_id,
                        virtual_name: name,
                        raw_size,
                    });
                }
                let bytes = archive
                    .read_entry_cached(
                        entry_id,
                        password.as_deref().map(|s| s.as_bytes()),
                        MAX_PREVIEW_BYTES,
                    )
                    .map_err(|e| classify_core_err(&e))?;
                let (kind, mime_detected, lang_opt) = classify_preview(&name, &bytes);
                let hash_hex = blake3::hash(&bytes).to_hex().to_string();
                let blake3_short = hash_hex[..12].to_string();

                match kind {
                    PreviewKind::Image => {
                        let img = decode_image_rgba(&bytes, &mime_detected, 1600)
                            .map_err(|e| classify_core_err(&e))?;
                        let mime = if mime_detected.contains("svg") {
                            "SVG Vector".to_string()
                        } else {
                            name.rsplit('.')
                                .next()
                                .unwrap_or("IMG")
                                .to_ascii_uppercase()
                        };
                        Ok(LoadedPreviewPayload::Image {
                            img,
                            mime,
                            raw_size,
                            decode_ms: t0.elapsed().as_millis() as u64,
                        })
                    }
                    PreviewKind::Pdf => {
                        let page = render_pdf_page_rgba(&bytes, pdf_page, pdf_max_dim, None)
                            .map_err(|e| classify_core_err(&e))?;
                        Ok(LoadedPreviewPayload::Pdf {
                            page,
                            raw_size,
                            decode_ms: t0.elapsed().as_millis() as u64,
                        })
                    }
                    PreviewKind::Markdown => {
                        let enc_opt = (enc_choice != EncodingChoice::Auto).then_some(enc_choice);
                        let (mut text, enc) = decode_preview_text(&bytes, enc_opt);
                        let truncated = text.chars().count() > MAX_TEXT_PREVIEW_CHARS;
                        if truncated {
                            text = text.chars().take(MAX_TEXT_PREVIEW_CHARS).collect();
                        }
                        Ok(LoadedPreviewPayload::Markdown {
                            text,
                            encoding: enc,
                            raw_size,
                            truncated,
                        })
                    }
                    PreviewKind::Code | PreviewKind::Json | PreviewKind::Csv => {
                        let language = lang_opt.unwrap_or_else(|| match kind {
                            PreviewKind::Json => "json".to_string(),
                            PreviewKind::Csv => "csv".to_string(),
                            _ => "txt".to_string(),
                        });
                        let enc_opt = (enc_choice != EncodingChoice::Auto).then_some(enc_choice);
                        let (mut text, enc) = decode_preview_text(&bytes, enc_opt);
                        let truncated = text.chars().count() > MAX_TEXT_PREVIEW_CHARS;
                        if truncated {
                            text = text.chars().take(MAX_TEXT_PREVIEW_CHARS).collect();
                        }
                        Ok(LoadedPreviewPayload::Code {
                            text,
                            language,
                            encoding: enc,
                            raw_size,
                            blake3_short,
                            truncated,
                        })
                    }
                    PreviewKind::NestedArchive => Ok(LoadedPreviewPayload::NestedArchive {
                        entry_id,
                        virtual_name: name,
                        raw_size,
                    }),
                    PreviewKind::Hex | PreviewKind::Audio | PreviewKind::Video => {
                        let (dump, truncated) = format_hex_dump(&bytes, 2048);
                        Ok(LoadedPreviewPayload::Hex {
                            dump,
                            raw_size,
                            blake3_short,
                            truncated,
                        })
                    }
                }
            })
            .await
            .unwrap_or_else(|e| Err((e.to_string(), OpenFailureKind::Other)));
            (req_id, source, ep_clone, res)
        },
        |(request_id, source, entry_path, result)| Message::PreviewLoaded {
            request_id,
            source,
            entry_path,
            result,
        },
    )
}

/// Spawns async RAM thumbnail decoding for up to 10 image/SVG/PDF files in the current folder
/// when Swiss Porcelain Editorial layout is active (0 temp files on disk!).
pub fn maybe_spawn_filmstrip_thumbnails(app: &mut MinPackApp) -> Task<Message> {
    if app.layout != LayoutMode::SwissEditorial {
        return Task::none();
    }
    let Some(tab) = app.active_tab() else {
        return Task::none();
    };
    let tab_path = tab.path.clone();
    let archive = tab.archive.clone();
    let pw = tab.password.clone();
    let dir = tab.current_dir.clone();

    let candidates: Vec<(String, String, u32)> = archive
        .vfs
        .list_dir(&dir, app.hide_junk)
        .into_iter()
        .filter(|n| {
            !n.is_dir
                && matches!(
                    classify_preview(&n.name, &[]).0,
                    PreviewKind::Image | PreviewKind::Pdf
                )
        })
        .take(10)
        .filter_map(|n| Some((n.path.clone(), n.name.clone(), n.entry_id?)))
        .collect();

    let mut tasks = Vec::new();
    for (entry_path, name, entry_id) in candidates {
        let key = (tab_path.clone(), entry_path.clone());
        if app.thumbnails.contains_key(&key) || app.thumb_inflight.contains(&key) {
            continue;
        }
        app.thumb_inflight.insert(key);
        let arch = archive.clone();
        let pass = pw.clone();
        let tp = tab_path.clone();
        tasks.push(Task::perform(
            async move {
                let ep = entry_path.clone();
                let rgba = tokio::task::spawn_blocking(move || {
                    let bytes = arch
                        .read_entry_cached(
                            entry_id,
                            pass.as_deref().map(|s| s.as_bytes()),
                            12 * 1024 * 1024,
                        )
                        .ok()?;
                    let (kind, mime, _) = classify_preview(&name, &bytes);
                    match kind {
                        PreviewKind::Image => decode_image_rgba(&bytes, &mime, 160).ok(),
                        PreviewKind::Pdf => {
                            let page = render_pdf_page_rgba(&bytes, 0, 160, None).ok()?;
                            Some(minpack_core::RenderedRgba {
                                width: page.width,
                                height: page.height,
                                original_width: page.width,
                                original_height: page.height,
                                rgba: page.rgba,
                            })
                        }
                        _ => None,
                    }
                })
                .await
                .ok()
                .flatten();
                (tp, ep, rgba)
            },
            |(tab_path, entry_path, rgba)| Message::ThumbnailLoaded {
                tab_path,
                entry_path,
                rgba,
            },
        ));
    }
    if tasks.is_empty() {
        Task::none()
    } else {
        Task::batch(tasks)
    }
}

pub fn handle_preview_message(app: &mut MinPackApp, msg: Message) -> Task<Message> {
    match msg {
        Message::PreviewLoaded {
            request_id,
            source,
            entry_path,
            result,
        } => {
            // Drop stale responses from superseded clicks/tab switches!
            if request_id != app.preview_request_id {
                return Task::none();
            }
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
                    app.preview = PreviewState::Image {
                        entry_name,
                        handle,
                        original_width: img.original_width,
                        original_height: img.original_height,
                        mime,
                        raw_size,
                        decode_ms,
                    };
                    Task::none()
                }
                Ok(LoadedPreviewPayload::Pdf {
                    page,
                    raw_size,
                    decode_ms,
                }) => {
                    let handle = image::Handle::from_rgba(page.width, page.height, page.rgba);
                    app.preview_pdf_page = page.page_index;
                    app.preview = PreviewState::Pdf {
                        entry_name,
                        handle,
                        page_index: page.page_index,
                        total_pages: page.total_pages,
                        zoom: app.preview_pdf_zoom,
                        raw_size,
                        decode_ms,
                    };
                    Task::none()
                }
                Ok(LoadedPreviewPayload::Code {
                    text,
                    language,
                    encoding,
                    raw_size,
                    blake3_short,
                    truncated,
                }) => {
                    app.preview = PreviewState::Code {
                        entry_name,
                        content: text_editor::Content::with_text(&text),
                        language,
                        encoding,
                        raw_size,
                        blake3_short,
                        truncated,
                    };
                    Task::none()
                }
                Ok(LoadedPreviewPayload::Markdown {
                    text,
                    encoding,
                    raw_size,
                    truncated,
                }) => {
                    app.preview = PreviewState::Markdown {
                        entry_name,
                        content: Box::new(markdown::Content::parse(&text)),
                        encoding,
                        raw_size,
                        truncated,
                    };
                    Task::none()
                }
                Ok(LoadedPreviewPayload::Hex {
                    dump,
                    raw_size,
                    blake3_short,
                    truncated,
                }) => {
                    app.preview = PreviewState::Hex {
                        entry_name,
                        dump,
                        raw_size,
                        blake3_short,
                        truncated,
                    };
                    Task::none()
                }
                Ok(LoadedPreviewPayload::NestedArchive {
                    entry_id,
                    virtual_name,
                    raw_size,
                }) => {
                    app.preview = PreviewState::NestedArchive {
                        entry_id,
                        entry_name: virtual_name,
                        raw_size,
                    };
                    Task::none()
                }
                Err((err_msg, kind)) => {
                    if is_auth_failure(kind) {
                        app.preview = PreviewState::Error {
                            entry_name: entry_name.clone(),
                            error: err_msg.clone(),
                        };
                        return open_unlock_modal(
                            app,
                            entry_name,
                            PendingProtectedAction::PreviewEntry {
                                source,
                                entry_path,
                                pdf_page: app.preview_pdf_page,
                            },
                            if kind == OpenFailureKind::WrongPassword {
                                Some(err_msg)
                            } else {
                                None
                            },
                        );
                    }
                    app.preview = PreviewState::Error {
                        entry_name,
                        error: err_msg,
                    };
                    Task::none()
                }
            }
        }

        Message::ThumbnailLoaded {
            tab_path,
            entry_path,
            rgba,
        } => {
            let key = (tab_path, entry_path);
            app.thumb_inflight.remove(&key);
            let entry = match rgba {
                Some(img) => {
                    ThumbEntry::Ready(image::Handle::from_rgba(img.width, img.height, img.rgba))
                }
                None => ThumbEntry::Failed,
            };
            app.insert_thumbnail_lru(key, entry);
            Task::none()
        }

        Message::PdfPrevPage => {
            if app.preview_pdf_page > 0 {
                app.preview_pdf_page -= 1;
                return reload_selected_preview(app);
            }
            Task::none()
        }

        Message::PdfNextPage => {
            let total = match &app.preview {
                PreviewState::Pdf { total_pages, .. } => *total_pages,
                _ => 0,
            };
            if app.preview_pdf_page + 1 < total {
                app.preview_pdf_page += 1;
                return reload_selected_preview(app);
            }
            Task::none()
        }

        Message::PdfZoomIn => {
            app.preview_pdf_zoom = (app.preview_pdf_zoom + 0.25).min(2.25);
            reload_selected_preview(app)
        }

        Message::PdfZoomOut => {
            app.preview_pdf_zoom = (app.preview_pdf_zoom - 0.25).max(0.75);
            reload_selected_preview(app)
        }

        Message::CodeEditorAction(action) => {
            // Read-only inspector: allow cursor navigation/selection/scroll, ignore text edits
            if !action.is_edit()
                && let PreviewState::Code { content, .. } = &mut app.preview
            {
                content.perform(action);
            }
            Task::none()
        }

        Message::MarkdownLinkClicked(uri) => {
            let url = uri.to_string();
            if let Err(err) = win_shell::open_url_safe(&url) {
                app.toast = Some((err, true));
            }
            Task::none()
        }

        _ => Task::none(),
    }
}

fn format_hex_dump(bytes: &[u8], limit: usize) -> (String, bool) {
    let truncated = bytes.len() > limit;
    let slice = &bytes[..bytes.len().min(limit)];
    let mut out = String::with_capacity(slice.len() * 4);
    for (row_idx, chunk) in slice.chunks(16).enumerate() {
        let offset = row_idx * 16;
        out.push_str(&format!("{offset:08X}  "));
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
    (out, truncated)
}
