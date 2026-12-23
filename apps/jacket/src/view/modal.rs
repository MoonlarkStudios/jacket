//! Shared frame, keyboard controls, and actions for modal panels.
use super::{components, destination, focus_button, options, preferences, preview};
use crate::app::{App, Message, Panel};
use crate::editor::Kind;
use crate::icons::{self, Icon};
use crate::style;
use iced::widget::{
    button, column, container, row, rule, scrollable, space, text, text_input, tooltip,
};
use iced::{Alignment, Element, Length};

pub(super) fn view(app: &App, compact: bool, height: f32) -> Element<'_, Message> {
    let p = app.presentation();
    let (title, body) = panel_content(app, compact);
    let editor = app.editor.as_ref().map(|editor| &editor.kind);

    let mut modal = column![
        row![
            text(title).size(20).font(style::semibold()),
            space::horizontal(),
            (app.panel == Panel::Preview).then(|| {
                components::action(
                    p,
                    "copy-preview",
                    "Copy preview",
                    (!app.dialog_open).then_some(Message::CopyPreview),
                    components::Emphasis::Quiet,
                )
            }),
            tooltip(
                focus_button::wrap(
                    "close-panel",
                    button(icons::view(Icon::Close, p.colors.text_muted, 18.0))
                        .padding(7)
                        .style(p.quiet()),
                    (!app.dialog_open).then_some(Message::ClosePanel),
                    p.colors.accent
                ),
                "Close",
                tooltip::Position::Bottom
            )
        ]
        .align_y(Alignment::Center),
        rule::horizontal(1).style(p.line()),
    ]
    .spacing(if compact && app.panel.settings() {
        10
    } else {
        16
    });
    if app.panel.settings() {
        modal = modal
            .push(preferences::tabs(app))
            .push(rule::horizontal(1).style(p.line()));
    }
    modal = modal.push(
        scrollable(container(body).width(Length::Fill).padding(iced::Padding {
            right: 14.0,
            ..iced::Padding::from(4)
        }))
        .id(crate::app::PANEL_SCROLL_ID)
        .width(Length::Fill)
        .style(p.scrollbar())
        .direction(crate::style::scroll_direction())
        .height(Length::Fill),
    );
    if let Some(error) = &app.error {
        modal = modal.push(text(error).size(12).color(p.colors.danger));
    } else if let Some(note) = &app.notice {
        modal = modal.push(text(note).size(12).color(p.colors.text_muted));
    }
    if let Some(actions) = actions(app) {
        modal = modal
            .push(rule::horizontal(1).style(p.line()))
            .push(actions);
    }
    let desired_height: f32 = match app.panel {
        Panel::Settings | Panel::Access | Panel::Advanced | Panel::Appearance => 625.0,
        Panel::Selection => 630.0,
        Panel::Location => 325.0,
        Panel::Replace | Panel::Discard | Panel::StartOver | Panel::Close => 226.0,
        Panel::Crop => 640.0,
        Panel::Cover => 470.0,
        Panel::Editor if matches!(editor, Some(Kind::OutputName | Kind::PlaylistName)) => 320.0,
        Panel::Options => 530.0,
        _ => 780.0,
    };
    let margin = if compact { 12.0 } else { 28.0 };
    let modal = container(modal)
        .padding(if compact { 18 } else { 24 })
        .width(Length::Fill)
        .max_width(match app.panel {
            Panel::Preview => 780,
            Panel::Replace | Panel::Discard | Panel::StartOver | Panel::Close => 520,
            _ => 680,
        })
        .height(desired_height.min(height - 2.0 * margin))
        .style(move |_| p.panel());
    container(modal)
        .center(Length::Fill)
        .padding(margin)
        .style(move |_| p.surface(p.colors.chrome))
        .into()
}

fn panel_content(app: &App, compact: bool) -> (&'static str, Element<'_, Message>) {
    let p = app.presentation();
    let explanation =
        |description: &'static str| text(description).size(14).color(p.colors.text_muted).into();
    match app.panel {
        Panel::Appearance | Panel::Settings | Panel::Access | Panel::Advanced => {
            ("Settings", preferences::settings(app))
        }
        Panel::Selection => ("Selection", super::selection::review(app)),
        Panel::Location => ("For this download", destination::location(app)),
        Panel::Options => ("Export options", options::view(app)),
        Panel::Preview => (
            "Preview export",
            container(preview::view(app, compact))
                .id(preview::CONTENT_ID)
                .width(Length::Fill)
                .into(),
        ),
        Panel::Cover => ("Edit cover", super::cover_controls::view(app)),
        Panel::Editor => {
            let (Some(editor), Some(review)) = (&app.editor, &app.review) else {
                return ("Edit tags", space().into());
            };
            let title = match editor.kind {
                Kind::OutputName => "Output name",
                Kind::Bulk => "Edit selected tracks",
                Kind::Track(_) => "Edit track tags",
                Kind::Album => "Shared album tags",
                Kind::PlaylistName => "Playlist name",
            };
            (title, editor.view(review, p))
        }
        Panel::Crop => ("Crop artwork", crop(app, compact)),
        Panel::SourceNotes => ("Source notes", source_notes(app)),
        Panel::Replace => (
            "Replace this review?",
            explanation("Your current review stays available until the new link has loaded."),
        ),
        Panel::Discard => (
            "Discard this review?",
            explanation("This removes your saved edits. Exported files stay in their destination."),
        ),
        Panel::StartOver => (
            "Start over?",
            explanation("This removes your saved edits. Exported files stay in their destination."),
        ),
        Panel::Close if app.catalog.pending.is_some() => (
            "Stop this lookup and close?",
            explanation("Any saved review will be available when you reopen Jacket."),
        ),
        Panel::Close if app.intake.is_some() => (
            "Stop looking up this link and close?",
            explanation(if app.review.is_some() {
                "Your saved review will be available when you reopen Jacket."
            } else {
                "You can paste the link again when you reopen Jacket."
            }),
        ),
        Panel::Close => (
            "Cancel the download and close?",
            explanation(
                "Jacket keeps your review and completed source downloads so you can resume later.",
            ),
        ),
        Panel::Workspace | Panel::SongEditor | Panel::CollectionEditor | Panel::TrackOrder => {
            ("Jacket", space().into())
        }
    }
}

fn actions(app: &App) -> Option<Element<'_, Message>> {
    if app.panel.settings() {
        return Some(preferences::actions(app));
    }
    if app.panel == Panel::Selection {
        return Some(super::selection::actions(app));
    }
    if app.panel == Panel::Location {
        return Some(destination::location_actions(app));
    }
    if app.panel == Panel::Preview {
        return Some(destination::save_bar(app, true));
    }
    let p = app.presentation();
    let (label, message, enabled) = match app.panel {
        Panel::Editor => (
            "Apply changes",
            Message::Editor(crate::editor::Action::Apply),
            !app.busy(),
        ),
        Panel::Crop => (
            "Apply crop",
            Message::ApplyCrop,
            !app.busy() && !app.example,
        ),
        Panel::Replace => ("Open link", Message::ConfirmFind, true),
        Panel::Discard => ("Discard review", Message::ConfirmReset, true),
        Panel::StartOver => ("Discard and start over", Message::ConfirmHome, !app.busy()),
        Panel::Close if app.catalog.pending.is_some() || app.intake.is_some() => {
            ("Stop and close", Message::ConfirmClose, true)
        }
        Panel::Close => ("Cancel and close", Message::ConfirmClose, true),
        Panel::Options => ("Preview files", Message::Preview, app.can_preview()),
        Panel::Cover => ("Done", Message::ClosePanel, !app.busy()),
        Panel::SourceNotes => ("Done", Message::ClosePanel, true),
        _ => return None,
    };
    let back = match app.panel {
        Panel::Options => "Back to review",
        Panel::Replace | Panel::Discard | Panel::StartOver | Panel::Close => "Keep working",
        _ => "Cancel",
    };
    let back: Element<'_, Message> = if matches!(app.panel, Panel::Cover | Panel::SourceNotes) {
        space().into()
    } else {
        components::action(
            p,
            "modal-back",
            back,
            (!app.dialog_open).then_some(Message::ClosePanel),
            components::Emphasis::Secondary,
        )
    };
    Some(
        row![
            back,
            space::horizontal(),
            components::action(
                p,
                "modal-apply",
                label,
                enabled.then_some(message),
                components::Emphasis::Primary
            ),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .into(),
    )
}

fn crop(app: &App, compact: bool) -> Element<'_, Message> {
    let p = app.presentation();
    let mut body = column![
        text("Drag the square or enter exact values.")
            .size(13)
            .color(p.colors.text_muted),
        container(crate::crop_view::view(app, compact)).center_x(Length::Fill),
    ]
    .spacing(10)
    .width(Length::Fill);
    if let Some((asset, _)) = app.crop_asset() {
        body = body.push(row![
            text("Crop size").size(12).color(p.colors.text_muted),
            space::horizontal(),
            text(format!("{} px", app.crop_preview_size))
                .size(12)
                .color(p.colors.text_muted)
        ]);
        body = body.push(iced::widget::slider(
            1..=asset.width.min(asset.height),
            app.crop_preview_size,
            |size| Message::CropSize(size.to_string()),
        ));
    }
    body.push(
        row![
            column![
                text("Left").size(12).color(p.colors.text_muted),
                text_input("Pixels", &app.crop_x)
                    .id("crop-left")
                    .on_input_maybe((!app.busy()).then_some(Message::CropX))
                    .padding(8)
                    .size(13)
                    .style(p.input())
            ]
            .spacing(6),
            column![
                text("Top").size(12).color(p.colors.text_muted),
                text_input("Pixels", &app.crop_y)
                    .id("crop-top")
                    .on_input_maybe((!app.busy()).then_some(Message::CropY))
                    .padding(8)
                    .size(13)
                    .style(p.input())
            ]
            .spacing(6),
            column![
                text("Size").size(12).color(p.colors.text_muted),
                text_input("Pixels", &app.crop_size)
                    .id("crop-size")
                    .on_input_maybe((!app.busy()).then_some(Message::CropSize))
                    .padding(8)
                    .size(13)
                    .style(p.input())
            ]
            .spacing(6),
        ]
        .spacing(12),
    )
    .into()
}

fn source_notes(app: &App) -> Element<'_, Message> {
    let p = app.presentation();
    let mut body = iced::widget::Column::new().spacing(14).width(Length::Fill);
    if let Some(review) = &app.review {
        for warning in review.inspection.warnings.iter().take(200) {
            body = body.push(text(warning).size(13).color(p.colors.warning));
        }
        if review.inspection.warnings.len() > 200 {
            body = body.push(
                text(format!(
                    "Showing the first 200 of {} notes.",
                    review.inspection.warnings.len()
                ))
                .size(12)
                .color(p.colors.text_muted),
            );
        }
    }
    body.into()
}
