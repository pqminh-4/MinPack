//! Zero-Extract RAM Preview Inspector Panel:
//! - Images 4K/WebP/PNG/SVG (`original_width × original_height`)
//! - Pure-Rust PDF (`hayro`) with pagination + Zoom controls
//! - Syntax-Highlighted Code with complete `syntect` extension mapping + truncation notice
//! - Native Markdown with safe HTTPS links (`ShellExecuteW`)
//! - Hex Dump with truncation notice
//! - Nested Archives with 1-click Pure-RAM Inspection (`OpenedArchive::open_from_bytes`)

use crate::i18n::tr;
use crate::message::Message;
use crate::state::{MinPackApp, PreviewState};
use crate::theme::{
    format_bytes, ghost_button, primary_button, slim_scrollable, surface_style, with_alpha,
};
use crate::views::icons;
use iced::widget::{
    button, column, container, image, markdown, mouse_area, row, scrollable, space, text,
    text_editor,
};
use iced::{Alignment, ContentFit, Element, Length};
use minstudio_ui::fonts::{MONO_MEDIUM, UI_SEMIBOLD};

pub(crate) fn map_language_to_syntect_ext(language: &str) -> &str {
    match language.to_ascii_lowercase().as_str() {
        "rust" | "rs" => "rs",
        "typescript" | "tsx" | "ts" => "ts",
        "javascript" | "jsx" | "js" => "js",
        "python" | "py" => "py",
        "markdown" | "md" => "md",
        "shell" | "bash" | "sh" | "zsh" => "sh",
        "powershell" | "ps1" => "ps1",
        "batch" | "bat" | "cmd" => "bat",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "json" | "jsonc" | "jsonl" => "json",
        "html" | "htm" | "vue" | "svelte" => "html",
        "css" | "scss" | "sass" => "css",
        "xml" | "svg" => "xml",
        "c" | "h" => "c",
        "cpp" | "cxx" | "cc" | "hpp" => "cpp",
        "csharp" | "cs" => "cs",
        "java" => "java",
        "kotlin" | "kt" => "kt",
        "swift" => "swift",
        "zig" => "zig",
        "go" => "go",
        "sql" => "sql",
        "php" => "php",
        "ruby" | "rb" => "rb",
        "lua" => "lua",
        "ini" | "cfg" | "conf" | "env" => "ini",
        "diff" | "patch" => "diff",
        "makefile" => "Makefile",
        "dockerfile" => "Dockerfile",
        "graphql" | "gql" => "graphql",
        "csv" | "tsv" => "csv",
        _ => "txt",
    }
}

pub fn view_preview_body<'a>(app: &'a MinPackApp, compact: bool) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);

    if app.active_tab().is_none() {
        return container(text(t.ram_zero_junk).size(12).color(p.text_muted))
            .padding(16)
            .width(Length::Fill)
            .into();
    }

    match &app.preview {
        PreviewState::Empty => container(
            column![
                icons::eye_icon(24.0, p.text_muted),
                text(t.ram_preview_title)
                    .size(11.5)
                    .font(UI_SEMIBOLD)
                    .color(p.text_secondary),
                text(t.ram_zero_junk).size(11).color(p.text_muted),
            ]
            .spacing(6)
            .align_x(Alignment::Center),
        )
        .padding(18)
        .width(Length::Fill)
        .align_x(Alignment::Center)
        .style(surface_style(p.input_bg, p.border_subtle, 10.0))
        .into(),

        PreviewState::Loading { entry_name } => container(
            column![
                text(format!("{entry_name}…"))
                    .size(12)
                    .color(p.text_primary),
                text(t.ram_zero_junk).size(11).color(p.accent),
            ]
            .spacing(5)
            .align_x(Alignment::Center),
        )
        .padding(20)
        .width(Length::Fill)
        .align_x(Alignment::Center)
        .style(surface_style(p.input_bg, p.border_subtle, 10.0))
        .into(),

        PreviewState::Error { entry_name, error } => container(
            column![
                text(entry_name).size(12).color(p.danger),
                text(error).size(11).color(p.text_muted),
            ]
            .spacing(4),
        )
        .padding(12)
        .width(Length::Fill)
        .style(surface_style(
            p.danger_soft,
            with_alpha(p.danger, 0.35),
            10.0,
        ))
        .into(),

        PreviewState::Image {
            entry_name,
            handle,
            original_width,
            original_height,
            mime,
            raw_size,
            decode_ms,
        } => {
            let max_h = if compact { 176.0 } else { 270.0 };
            let img_stage = mouse_area(
                container(
                    image(handle.clone())
                        .width(Length::Fill)
                        .height(Length::Fixed(max_h))
                        .content_fit(ContentFit::Contain),
                )
                .padding(6)
                .width(Length::Fill)
                .style(surface_style(p.input_bg, p.border, 10.0)),
            )
            .on_press(Message::OpenImageLightbox);

            let meta_row = row![
                text(format!("{original_width} × {original_height} px"))
                    .size(10.5)
                    .font(MONO_MEDIUM)
                    .color(p.text_primary),
                space::horizontal(),
                text(format!(
                    "{mime} • {} • {decode_ms} ms",
                    format_bytes(*raw_size)
                ))
                .size(10.0)
                .font(MONO_MEDIUM)
                .color(p.success),
            ]
            .align_y(Alignment::Center);

            column![
                row![
                    text(entry_name)
                        .size(11.8)
                        .font(UI_SEMIBOLD)
                        .color(p.text_primary),
                    space::horizontal(),
                    text("RGBA8 GPU")
                        .size(9.5)
                        .font(MONO_MEDIUM)
                        .color(p.accent),
                    button(text(format!("⤢ {}", t.open_lightbox_btn)).size(9.8))
                        .padding([2, 7])
                        .style(ghost_button(p, 999.0))
                        .on_press(Message::OpenImageLightbox),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                img_stage,
                meta_row,
            ]
            .spacing(7)
            .into()
        }

        PreviewState::Pdf {
            entry_name,
            handle,
            page_index,
            total_pages,
            zoom,
            raw_size,
            decode_ms,
        } => {
            let stage_h = if compact { 215.0 } else { 320.0 };
            let base_w = if compact { 268.0 } else { 420.0 };
            let zoomed_w = (base_w * zoom.clamp(0.75, 2.25)).clamp(200.0, 980.0);
            let pdf_stage = container(
                scrollable(
                    container(
                        image(handle.clone())
                            .width(Length::Fixed(zoomed_w))
                            .content_fit(ContentFit::Contain),
                    )
                    .width(Length::Shrink)
                    .align_x(Alignment::Center),
                )
                .direction(scrollable::Direction::Both {
                    vertical: scrollable::Scrollbar::new().width(4).scroller_width(4),
                    horizontal: scrollable::Scrollbar::new().width(4).scroller_width(4),
                })
                .width(Length::Fill)
                .height(Length::Fixed(stage_h))
                .style(slim_scrollable(p)),
            )
            .padding(6)
            .width(Length::Fill)
            .style(surface_style(p.input_bg, p.border, 10.0));

            let page_display = if *total_pages == 0 {
                "0 / 0".to_string()
            } else {
                format!("{} / {}", page_index + 1, total_pages)
            };

            let nav_row = row![
                button(text(t.page_prev).size(10.0))
                    .padding([4, 8])
                    .style(ghost_button(p, 7.0))
                    .on_press_maybe((*page_index > 0).then_some(Message::PdfPrevPage)),
                space::horizontal(),
                text(page_display)
                    .size(10.5)
                    .font(MONO_MEDIUM)
                    .color(p.text_primary),
                space::horizontal(),
                button(text(t.page_next).size(10.0))
                    .padding([4, 8])
                    .style(ghost_button(p, 7.0))
                    .on_press_maybe(
                        (*total_pages > 0 && *page_index + 1 < *total_pages)
                            .then_some(Message::PdfNextPage)
                    ),
            ]
            .spacing(6)
            .align_y(Alignment::Center);

            let zoom_row = row![
                button(text("−").size(11))
                    .padding([2, 8])
                    .style(ghost_button(p, 6.0))
                    .on_press(Message::PdfZoomOut),
                text(format!("{:.0}%", zoom * 100.0))
                    .size(9.8)
                    .font(MONO_MEDIUM)
                    .color(p.accent),
                button(text("+").size(11))
                    .padding([2, 8])
                    .style(ghost_button(p, 6.0))
                    .on_press(Message::PdfZoomIn),
                space::horizontal(),
                text(format!("{} • {decode_ms} ms", format_bytes(*raw_size)))
                    .size(9.8)
                    .font(MONO_MEDIUM)
                    .color(p.text_secondary),
            ]
            .spacing(5)
            .align_y(Alignment::Center);

            column![
                row![
                    text(entry_name)
                        .size(11.8)
                        .font(UI_SEMIBOLD)
                        .color(p.text_primary),
                    space::horizontal(),
                    text("HAYRO RAM PDF")
                        .size(9.5)
                        .font(MONO_MEDIUM)
                        .color(p.success),
                ]
                .align_y(Alignment::Center),
                pdf_stage,
                nav_row,
                zoom_row,
            ]
            .spacing(6)
            .into()
        }

        PreviewState::Code {
            entry_name,
            content,
            language,
            encoding,
            raw_size,
            blake3_short,
            truncated,
        } => {
            let ed_h = if compact { 195.0 } else { 370.0 };
            let syntax_ext = map_language_to_syntect_ext(language);

            let editor = text_editor(content)
                .height(Length::Fixed(ed_h))
                .font(MONO_MEDIUM)
                .size(11.2)
                .highlight(syntax_ext, app.theme.highlighter_theme())
                .style(crate::theme::code_editor_style(p))
                .on_action(Message::CodeEditorAction);

            let mut col = column![
                row![
                    text(entry_name)
                        .size(11.8)
                        .font(UI_SEMIBOLD)
                        .color(p.text_primary),
                    space::horizontal(),
                    container(
                        text(language.to_uppercase())
                            .size(9.5)
                            .font(MONO_MEDIUM)
                            .color(p.purple),
                    )
                    .padding([2, 7])
                    .style(surface_style(
                        with_alpha(p.purple, 0.16),
                        with_alpha(p.purple, 0.34),
                        6.0
                    )),
                ]
                .align_y(Alignment::Center),
                editor,
            ]
            .spacing(7);

            if *truncated {
                col = col.push(
                    text(format!("⚠ {}", t.preview_truncated_note))
                        .size(10.5)
                        .color(p.warning),
                );
            }

            col = col.push(row![
                text(format!("{encoding} • {}", format_bytes(*raw_size)))
                    .size(10.0)
                    .font(MONO_MEDIUM)
                    .color(p.text_muted),
                space::horizontal(),
                text(format!("BLAKE3: {blake3_short} ✓"))
                    .size(10.0)
                    .font(MONO_MEDIUM)
                    .color(p.success),
            ]);
            col.into()
        }

        PreviewState::Markdown {
            entry_name,
            content,
            encoding,
            raw_size,
            truncated,
        } => {
            let max_h = if compact { 195.0 } else { 350.0 };
            let md_view = scrollable(
                container(
                    markdown::view(
                        content.items(),
                        markdown::Settings::with_text_size(12.2, app.iced_theme()),
                    )
                    .map(Message::MarkdownLinkClicked),
                )
                .padding(10),
            )
            .height(Length::Fixed(max_h))
            .style(slim_scrollable(p));

            let mut col = column![
                row![
                    text(entry_name)
                        .size(11.8)
                        .font(UI_SEMIBOLD)
                        .color(p.text_primary),
                    space::horizontal(),
                    text(format!(
                        "MARKDOWN • {encoding} • {}",
                        format_bytes(*raw_size)
                    ))
                    .size(9.5)
                    .font(MONO_MEDIUM)
                    .color(p.accent),
                ],
                container(md_view).width(Length::Fill).style(surface_style(
                    p.input_bg,
                    p.border_subtle,
                    10.0
                )),
            ]
            .spacing(7);

            if *truncated {
                col = col.push(
                    text(format!("⚠ {}", t.preview_truncated_note))
                        .size(10.5)
                        .color(p.warning),
                );
            }
            col.into()
        }

        PreviewState::Hex {
            entry_name,
            dump,
            raw_size,
            blake3_short,
            truncated,
        } => {
            let max_h = if compact { 175.0 } else { 310.0 };
            let hex_view = scrollable(
                container(
                    text(dump)
                        .font(MONO_MEDIUM)
                        .size(10.5)
                        .color(p.text_secondary),
                )
                .padding(10),
            )
            .height(Length::Fixed(max_h))
            .style(slim_scrollable(p));

            let mut col = column![
                row![
                    text(entry_name)
                        .size(11.8)
                        .font(UI_SEMIBOLD)
                        .color(p.text_primary),
                    space::horizontal(),
                    text(format!(
                        "HEX • {} • {blake3_short}",
                        format_bytes(*raw_size)
                    ))
                    .size(9.8)
                    .font(MONO_MEDIUM)
                    .color(p.warning),
                ],
                container(hex_view).width(Length::Fill).style(surface_style(
                    p.input_bg,
                    p.border_subtle,
                    10.0
                )),
            ]
            .spacing(7);

            if *truncated {
                col = col.push(
                    text(format!("⚠ {}", t.preview_truncated_note))
                        .size(10.5)
                        .color(p.warning),
                );
            }
            col.into()
        }

        PreviewState::NestedArchive {
            entry_id,
            entry_name,
            raw_size,
        } => container(
            column![
                icons::file_icon_for_category(
                    minpack_core::FileCategory::ArchivesAndIso,
                    28.0,
                    p.accent
                ),
                text(entry_name)
                    .size(12.5)
                    .font(UI_SEMIBOLD)
                    .color(p.text_primary),
                text(format_bytes(*raw_size))
                    .size(10.5)
                    .font(MONO_MEDIUM)
                    .color(p.text_muted),
                button(text(t.nested_open_ram).size(11.5))
                    .padding([8, 14])
                    .style(primary_button(p, 9.0))
                    .on_press(Message::OpenNestedArchiveRam {
                        entry_id: *entry_id,
                        virtual_name: entry_name.clone(),
                    }),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .padding(18)
        .width(Length::Fill)
        .align_x(Alignment::Center)
        .style(surface_style(p.input_bg, p.accent_border, 11.0))
        .into(),

        PreviewState::Info {
            entry_name,
            title,
            detail,
        } => container(
            column![
                text(entry_name)
                    .size(12.0)
                    .font(UI_SEMIBOLD)
                    .color(p.text_primary),
                text(title).size(11.2).color(p.accent),
                text(detail).size(10.8).color(p.text_muted),
            ]
            .spacing(5),
        )
        .padding(12)
        .width(Length::Fill)
        .style(surface_style(p.input_bg, p.border_subtle, 10.0))
        .into(),
    }
}

pub fn view_mojibake_card<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);

    let Some(tab) = app.active_tab() else {
        return space::vertical().height(0).into();
    };
    let report = &tab.archive.encoding_report;

    let mut body = column![
        row![
            icons::sparkles_icon(13.0, p.success),
            text(t.mojibake_title)
                .size(10.0)
                .font(UI_SEMIBOLD)
                .color(p.success),
            space::horizontal(),
            text(&report.applied_encoding)
                .size(9.8)
                .font(MONO_MEDIUM)
                .color(p.text_secondary),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    ]
    .spacing(5);

    if report.sample_fixes.is_empty() {
        body = body.push(
            text(format!(
                "{} ({})",
                t.mojibake_clean, report.detected_encoding
            ))
            .size(10.8)
            .color(p.text_secondary),
        );
    } else {
        for fix in report.sample_fixes.iter().take(2) {
            let orig_short = fix.original.rsplit('/').next().unwrap_or(&fix.original);
            let rep_short = fix.repaired.rsplit('/').next().unwrap_or(&fix.repaired);
            body = body.push(
                row![
                    text(orig_short)
                        .size(10.0)
                        .font(MONO_MEDIUM)
                        .color(p.danger),
                    text("→").size(10.0).color(p.text_muted),
                    text(rep_short)
                        .size(10.0)
                        .font(MONO_MEDIUM)
                        .color(p.success),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            );
        }
    }

    container(body)
        .padding([10, 12])
        .width(Length::Fill)
        .style(surface_style(
            p.success_soft,
            with_alpha(p.success, 0.30),
            11.0,
        ))
        .into()
}
