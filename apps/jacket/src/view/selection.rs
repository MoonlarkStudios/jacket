//! Selection stays out of the single-recording workflow until the first pick.
use super::catalog_search::thumbnail;
use super::components::{action, duration, Emphasis};
use super::{destination, focus_button};
use crate::app::selection::Pick;
use crate::app::{App, Message, SelectionAction as Action};
use crate::icons::{self, Icon};
use crate::style;
use audio_engine::{CollectionMode, OutputKind};
use iced::widget::{button, column, container, row, rule, scrollable, space, text, tooltip};
use iced::{Alignment, Element, Length};
use jacket_desktop::catalog::SearchKind;
use jacket_desktop::DownloadDestination;

pub(super) fn toggle(app: &App, kind: SearchKind, id: &str) -> Element<'static, Message> {
    let p = app.presentation();
    let selected = app.selection.contains(kind, id);
    let (icon, label) = if selected {
        (Icon::Check, "Remove from selection")
    } else {
        (Icon::Plus, "Add to selection")
    };
    let control = focus_button::wrap_inset(
        format!("select-{}-{id}", kind.label()),
        button(icons::view(
            icon,
            if selected {
                p.colors.accent
            } else {
                p.colors.text
            },
            17.0,
        ))
        .padding(7)
        .style(move |theme, status| {
            if selected {
                p.choice(true)(theme, status)
            } else {
                p.quiet()(theme, status)
            }
        }),
        (!app.busy() && !app.catalog.confirm_replace)
            .then(|| Message::Selection(Action::Toggle(kind, id.into()))),
        p.colors.accent,
        p.colors.background,
    );
    tooltip(control, text(label).size(12), tooltip::Position::Top)
        .delay(std::time::Duration::from_millis(400))
        .into()
}

pub(super) fn paste(app: &App) -> Element<'static, Message> {
    action(
        app.presentation(),
        "paste-links",
        "Paste links",
        (!app.busy()).then_some(Message::Selection(Action::Paste)),
        Emphasis::Quiet,
    )
}

pub(super) fn trigger(app: &App) -> Element<'static, Message> {
    let list = &app.selection;
    if list.items.is_empty() || app.panel != crate::app::Panel::Workspace || app.downloads.is_open()
    {
        return space().into();
    }
    let label = if list.save_error.is_some() {
        "Unsaved"
    } else {
        "Selected"
    };
    action(
        app.presentation(),
        "review-selection",
        format!("{label} ({})", list.items.len()),
        (!app.busy() && !app.catalog.confirm_replace).then_some(Message::Selection(Action::Open)),
        if list.in_sidebar() {
            Emphasis::Secondary
        } else {
            Emphasis::Quiet
        },
    )
}

pub(super) fn sidebar(app: &App) -> Element<'_, Message> {
    let p = app.presentation();
    let close = focus_button::wrap(
        "selection-back",
        button(icons::view(Icon::Close, p.colors.text_muted, 17.0))
            .padding(8)
            .style(p.quiet()),
        (!app.busy()).then_some(Message::Selection(Action::Open)),
        p.colors.accent,
    );
    let header = row![
        text("Selection")
            .size(18)
            .font(style::semibold())
            .width(Length::Fill),
        paste(app),
        tooltip(close, "Collapse selection", tooltip::Position::Left),
    ]
    .align_y(Alignment::Center);
    let items = scrollable(review(app))
        .id("selection-list")
        .height(Length::Fill)
        .style(p.scrollbar())
        .direction(style::scroll_direction());
    container(
        column![
            header,
            items,
            rule::horizontal(1).style(p.line()),
            actions(app)
        ]
        .spacing(14)
        .height(Length::Fill),
    )
    .width(346)
    .height(Length::Fill)
    .padding(16)
    .style(move |_| p.surface(p.colors.panel))
    .into()
}

fn entry<'a>(app: &'a App, pick: &'a Pick) -> Element<'a, Message> {
    let p = app.presentation();
    let prepared = app.selection.prepared.get(&pick.id);
    let item = prepared.and_then(|result| result.as_ref().ok());
    let plan = item.map(|item| &item.plan);
    let active = app
        .review
        .as_ref()
        .is_some_and(|review| review.identity().session_id == pick.id)
        && (!app.catalog.visible || app.reviewing_catalog_album());
    let title = plan.map_or(pick.source.title(), |plan| {
        if plan.output_kind == OutputKind::File {
            &plan.tracks[0].metadata.title
        } else {
            &plan.title
        }
    });
    let mut details = column![text(title)
        .size(14)
        .font(style::semibold())
        .color(if active {
            p.colors.accent
        } else {
            p.colors.text
        })
        .wrapping(text::Wrapping::WordOrGlyph)]
    .width(Length::Fill)
    .spacing(3);
    let message = |action| (!app.busy()).then_some(Message::Selection(action));
    let mut controls = row![].spacing(4).align_y(Alignment::Center);
    if let Some(plan) = plan {
        let subtitle = if plan.output_kind == OutputKind::File {
            let track = &plan.tracks[0];
            [
                track.metadata.artist.clone(),
                track.duration.map(duration).unwrap_or_default(),
            ]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
        } else {
            let label = if plan.mode == CollectionMode::Album {
                "Album"
            } else {
                "Playlist"
            };
            format!(
                "{label} · {} of {} tracks",
                plan.tracks.len(),
                pick.track_count()
            )
        };
        details = details.push(
            text(subtitle)
                .size(12)
                .color(p.colors.text_muted)
                .wrapping(text::Wrapping::WordOrGlyph),
        );
    }
    if pick.editable() && (!active || !app.selection.in_sidebar()) {
        controls = controls.push(action(
            p,
            format!("edit-{}", pick.id),
            "Edit",
            message(Action::Edit(pick.id.clone())),
            Emphasis::Quiet,
        ));
    }
    let remove = focus_button::wrap(
        format!("remove-{}", pick.id),
        button(icons::view(Icon::Close, p.colors.text_muted, 16.0))
            .padding(8)
            .style(p.quiet()),
        message(Action::Remove(pick.id.clone())),
        p.colors.accent,
    );
    controls = controls.push(tooltip(
        remove,
        "Remove from selection",
        tooltip::Position::Left,
    ));
    let cover = thumbnail(
        app,
        app.catalog
            .media
            .cover(app.selection.artwork(pick).as_deref()),
        None,
        39.0,
    );
    let mut body = column![row![cover, details, controls]
        .spacing(8)
        .align_y(Alignment::Center)]
    .spacing(6);
    match prepared {
        None => {
            body = body.push(
                text("Looking up music…")
                    .size(12)
                    .color(p.colors.text_muted),
            )
        }
        Some(Err(error)) => {
            body = body.push(
                text(error)
                    .size(12)
                    .color(p.colors.danger)
                    .wrapping(text::Wrapping::WordOrGlyph),
            );
            if !pick.editable() || pick.has_tracks() {
                body = body.push(action(
                    p,
                    format!("retry-{}", pick.id),
                    "Retry",
                    message(Action::Retry(pick.id.clone())),
                    Emphasis::Quiet,
                ));
            }
        }
        Some(Ok(item)) => {
            let (label, color, hint) = match &item.destination {
                Ok(Some(target)) => {
                    let path = match target {
                        DownloadDestination::Picked(path) => path.as_path(),
                        DownloadDestination::Organized(output) => output.path(),
                    };
                    let path = if item.plan.output_kind == OutputKind::File {
                        destination::full_path(path, item.plan.format)
                    } else {
                        path.display().to_string()
                    };
                    let label = if item.checking {
                        "Checking album folder…".into()
                    } else if let Some(kept) = item.kept {
                        format!("{} · {kept} already saved", destination::shorten(&path, 28))
                    } else {
                        destination::shorten(
                            &path,
                            if app.selection.in_sidebar() { 40 } else { 65 },
                        )
                    };
                    let verb = if pick.overridden() {
                        "Change folder"
                    } else {
                        "Choose another folder"
                    };
                    (label, p.colors.text_muted, format!("{path} · {verb}"))
                }
                Ok(None) => (
                    "Choose folder…".into(),
                    p.colors.accent,
                    "Choose a folder for this item".to_owned(),
                ),
                Err(error) => (
                    error.clone(),
                    p.colors.danger,
                    "Choose another folder".to_owned(),
                ),
            };
            let folder = focus_button::wrap(
                format!("folder-{}", pick.id),
                button(
                    row![
                        icons::view(Icon::Folder, color, 15.0),
                        text(label)
                            .size(12)
                            .color(color)
                            .wrapping(text::Wrapping::WordOrGlyph)
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([5, 4])
                .style(p.quiet()),
                message(Action::Choose(pick.id.clone())),
                p.colors.accent,
            );
            body = body.push(tooltip(
                folder,
                container(text(hint).size(12).wrapping(text::Wrapping::WordOrGlyph)).max_width(280),
                tooltip::Position::Top,
            ));
        }
    }
    body.into()
}

pub(super) fn review(app: &App) -> Element<'_, Message> {
    let p = app.presentation();
    let mut body = column![].spacing(12).width(Length::Fill);
    if !app.selection.in_sidebar() {
        body = body.push(
            row![
                text(format!("{} selected", app.selection.items.len()))
                    .size(15)
                    .font(style::semibold())
                    .width(Length::Fill),
                paste(app)
            ]
            .align_y(Alignment::Center),
        );
    }
    for pick in &app.selection.items {
        body = body
            .push(rule::horizontal(1).style(p.line()))
            .push(entry(app, pick));
    }
    body.into()
}

pub(super) fn removal_notice(app: &App) -> Option<Element<'static, Message>> {
    let title = app.selection.removed_title()?;
    let p = app.presentation();
    let enabled = !app.busy() && !app.catalog.confirm_replace && !app.downloads.is_open();
    let title = destination::shorten(title, if app.selection.in_sidebar() { 21 } else { 45 });
    let undo = action(
        p,
        "undo-selection-removal",
        "Undo",
        enabled.then_some(Message::Selection(Action::UndoRemoval)),
        Emphasis::Secondary,
    );
    let dismiss = focus_button::wrap(
        "dismiss-selection-removal",
        button(icons::view(Icon::Close, p.colors.text_muted, 16.0))
            .padding(7)
            .style(p.quiet()),
        enabled.then_some(Message::Selection(Action::DismissRemoval)),
        p.colors.accent,
    );
    Some(
        row![
            text(format!("Removed {}", title.replace(['\r', '\n'], " ")))
                .size(13)
                .width(Length::Fill)
                .wrapping(text::Wrapping::WordOrGlyph),
            undo,
            tooltip(dismiss, "Dismiss", tooltip::Position::Left),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .into(),
    )
}

pub(super) fn actions(app: &App) -> Element<'_, Message> {
    let p = app.presentation();
    let list = &app.selection;
    let mut footer = column![].spacing(9);
    if let Some(notice) = removal_notice(app) {
        footer = footer.push(notice);
    }
    if let Some(error) = &list.save_error {
        footer = footer
            .push(
                text(format!("Selection not saved. {error}"))
                    .size(12)
                    .color(p.colors.danger),
            )
            .push(action(
                p,
                "retry-selection-save",
                "Retry save",
                (!app.busy()).then_some(Message::Selection(Action::SaveAgain)),
                Emphasis::Secondary,
            ));
    } else if let Some(error) = &list.error {
        footer = footer.push(text(error).size(12).color(p.colors.warning));
        if list.pending_edit.is_some() {
            footer = footer.push(action(
                p,
                "keep-current",
                "Add & continue",
                Some(Message::Selection(Action::KeepAndEdit)),
                Emphasis::Secondary,
            ));
        }
    }
    let ready = list.ready();
    let pending = list.pending();
    let blocked = list.items.len().saturating_sub(ready + pending);
    let mut statuses = vec![format!("{ready} ready")];
    if pending > 0 {
        statuses.push(format!("{pending} checking"));
    }
    if blocked > 0 {
        statuses.push(format!(
            "{blocked} need{} attention",
            if blocked == 1 { "s" } else { "" }
        ));
    }
    footer = footer.push(
        text(statuses.join(" · "))
            .size(13)
            .color(p.colors.text_muted),
    );
    let label = list.queue_label();
    let queue = focus_button::wrap(
        "queue-selection",
        button(
            text(label)
                .size(14)
                .align_x(Alignment::Center)
                .width(Length::Fill),
        )
        .padding([10, 12])
        .width(Length::Fill)
        .style(p.primary()),
        app.can_queue_selection()
            .then_some(Message::Selection(Action::Queue)),
        p.colors.accent,
    );
    if list.in_sidebar() {
        footer.push(queue).into()
    } else {
        footer
            .push(
                row![
                    action(
                        p,
                        "selection-back",
                        "Back",
                        (!app.dialog_open).then_some(Message::ClosePanel),
                        Emphasis::Secondary
                    ),
                    space::horizontal(),
                    queue
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .into()
    }
}
