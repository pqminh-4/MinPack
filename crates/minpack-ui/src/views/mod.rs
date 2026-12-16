//! Modular View Composition Root for MinPack Native Iced 0.14 (v0.3.0).

pub mod file_list;
pub mod hyperion;
pub mod icons;
pub mod miller;
pub mod modals;
pub mod porcelain;
pub mod preview_pane;
pub mod prism;
pub mod statusbar;
pub mod subbar;
pub mod topbar;
pub mod welcome;

use crate::i18n::tr;
use crate::message::Message;
use crate::state::MinPackApp;
use crate::theme::{LayoutMode, surface_style, with_alpha};
use iced::widget::{button, column, container, row, space, stack, text};
use iced::{Alignment, Color, Element, Font, Length};

pub fn view_root<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);

    let body: Element<'a, Message> = if app.tabs.is_empty() {
        welcome::view_welcome(app)
    } else {
        match app.layout {
            LayoutMode::MillerColumns => miller::view_miller(app),
            LayoutMode::TreemapList => prism::view_prism(app),
            LayoutMode::SwissEditorial => porcelain::view_porcelain(app),
            LayoutMode::DualPane => hyperion::view_hyperion(app),
        }
    };

    let shell = container(
        column![
            topbar::view_topbar(app),
            subbar::view_subbar(app),
            container(body).width(Length::Fill).height(Length::Fill),
            statusbar::view_statusbar(app),
        ]
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(surface_style(p.window_bg, Color::TRANSPARENT, 0.0));

    let mut layers: Vec<Element<'a, Message>> = vec![shell.into()];

    // Visual Drag-In Hover Overlay
    if app.is_file_hovered {
        let drop_overlay = container(
            container(
                column![
                    icons::logo_icon(42.0, p.accent),
                    text(t.drop_overlay_hint)
                        .size(16)
                        .font(Font {
                            weight: iced::font::Weight::Bold,
                            ..Font::DEFAULT
                        })
                        .color(p.text_primary),
                ]
                .spacing(12)
                .align_x(Alignment::Center),
            )
            .padding([28, 40])
            .style(surface_style(
                with_alpha(p.surface_elevated, 0.94),
                p.accent,
                16.0,
            )),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(surface_style(
            Color::from_rgba(0.0, 0.0, 0.0, 0.45),
            Color::TRANSPARENT,
            0.0,
        ));
        layers.push(drop_overlay.into());
    }

    // Floating Toast Banner (bottom-right)
    if let Some((ref msg, is_err)) = app.toast {
        let col = if is_err { p.danger } else { p.success };
        let bg = if is_err {
            p.danger_soft
        } else {
            p.success_soft
        };
        let toast = container(
            row![
                text(msg).size(12).color(p.text_primary),
                button(text("✕").size(11).color(col))
                    .padding([2, 6])
                    .style(crate::theme::ghost_button(p, 6.0))
                    .on_press(Message::DismissToast),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding([10, 14])
        .style(surface_style(bg, with_alpha(col, 0.55), 11.0));

        let toast_anchor = container(
            column![space::vertical(), row![space::horizontal(), toast],].padding([0, 18]),
        )
        .padding([0, 0])
        .padding(iced::Padding {
            top: 0.0,
            right: 16.0,
            bottom: 42.0,
            left: 0.0,
        })
        .width(Length::Fill)
        .height(Length::Fill);
        layers.push(toast_anchor.into());
    }

    // Modal overlay on top of everything
    if let Some(modal) = modals::view_modal_overlay(app) {
        layers.push(modal);
    }

    stack(layers)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
