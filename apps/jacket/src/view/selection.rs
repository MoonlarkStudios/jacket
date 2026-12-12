//! Selection stays out of the single-recording workflow until the first pick.
use super::catalog_search::thumbnail;
use super::components::{action, duration, track_count, Emphasis};
use super::{destination, focus_button};
use crate::app::selection::{Pick, Source};
use crate::app::{App, Message, SelectionAction as Action};
use crate::icons::{self, Icon};
use crate::settings::FormatChoice;
use crate::style;
use audio_engine::{CollectionMode, OutputKind};
use iced::widget::{button, column, container, row, rule, space, text, tooltip};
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

fn summary(app: &App) -> String {
    let mut counts = [0; 3];
    for pick in &app.selection.items {
        counts[match pick.source {
            Source::Song(_) => 0,
            Source::Album { .. } => 1,
            Source::Link(_) => 2,
        }] += 1;
    }
    counts
        .into_iter()
        .zip(["song", "album", "link"])
        .filter(|(count, _)| *count > 0)
        .map(|(count, label)| format!("{count} {label}{}", if count == 1 { "" } else { "s" }))
        .collect::<Vec<_>>()
        .join(" · ")
}

fn artwork(app: &App, pick: &Pick, size: f32) -> Element<'static, Message> {
    let url = app.selection.artwork(pick);
    thumbnail(app, app.catalog.media.cover(url), None, size)
}

pub(super) fn tray(app: &App, compact: bool) -> Element<'_, Message> {
    let p = app.presentation();
    let mut covers = row![].spacing(4);
    for pick in app.selection.items.iter().take(if compact { 2 } else { 3 }) {
        covers = covers.push(artwork(app, pick, 36.0));
    }
    let hint = if app.selection.save_error.is_some() {
        "Couldn’t save selection"
    } else {
        "Selected"
    };
    let content = row![
        covers,
        column![
            text(hint)
                .size(12)
                .color(if app.selection.save_error.is_some() {
                    p.colors.danger
                } else {
                    p.colors.text_muted
                }),
            text(summary(app)).font(style::semibold()).size(14)
        ]
        .spacing(3)
        .width(Length::Fill),
        action(
            p,
            "review-selection",
            format!("Review ({})", app.selection.items.len()),
            (!app.busy() && !app.catalog.confirm_replace)
                .then_some(Message::Selection(Action::Open)),
            Emphasis::Primary
        ),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    column![
        rule::horizontal(1).style(p.line()),
        container(container(content).width(Length::Fill).max_width(1280))
            .padding([12, if compact { 18 } else { 32 }])
            .center_x(Length::Fill)
            .style(move |_| p.surface(p.colors.panel)),
    ]
    .into()
}

fn entry<'a>(app: &'a App, pick: &'a Pick) -> Element<'a, Message> {
    let p = app.presentation();
    let prepared = app.selection.prepared.get(&pick.id);
    let item = prepared.and_then(|result| result.as_ref().ok());
    let plan = item.map(|item| &item.plan);
    let title = plan.map_or(pick.source.title(), |plan| {
        if plan.output_kind == OutputKind::File {
            &plan.tracks[0].metadata.title
        } else {
            &plan.title
        }
    });
    let mut details = column![text(title)
        .size(15)
        .font(style::semibold())
        .wrapping(text::Wrapping::WordOrGlyph)]
    .width(Length::Fill)
    .spacing(4);
    let mut controls = row![].spacing(4).align_y(Alignment::Center);
    let message = |action| (!app.dialog_open).then_some(Message::Selection(action));
    let expanded = app.selection.expanded.as_ref() == Some(&pick.id);
    if let Some(plan) = plan {
        let subtitle = if plan.output_kind == OutputKind::File {
            let track = &plan.tracks[0];
            let length = track.duration.map(duration).unwrap_or_default();
            [
                track.metadata.artist.as_str(),
                track.metadata.album.as_str(),
                &length,
            ]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
        } else {
            let label = match &pick.source {
                Source::Album { artist, .. } if !artist.is_empty() => artist.as_str(),
                _ if plan.mode == CollectionMode::Album => "Album",
                _ => "Playlist",
            };
            format!("{label} · {}", track_count(plan.tracks.len()))
        };
        if !subtitle.is_empty() {
            details = details.push(text(subtitle).size(13).color(p.colors.text_muted));
        }
        controls = controls.push(action(
            p,
            format!("details-{}", pick.id),
            if expanded { "Hide" } else { "Details" },
            message(Action::Expand(pick.id.clone())),
            Emphasis::Quiet,
        ));
    }
    match prepared {
        None => {
            details = details.push(
                text("Looking up music…")
                    .size(12)
                    .color(p.colors.text_muted),
            )
        }
        Some(Err(error)) => {
            details = details.push(
                text(error)
                    .size(12)
                    .color(p.colors.danger)
                    .wrapping(text::Wrapping::WordOrGlyph),
            );
            controls = controls.push(action(
                p,
                format!("retry-{}", pick.id),
                "Retry",
                message(Action::Retry(pick.id.clone())),
                Emphasis::Secondary,
            ));
        }
        Some(Ok(item)) => match &item.destination {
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
                let path = if expanded {
                    path
                } else {
                    destination::shorten(&path, 46)
                };
                details = details.push(
                    text(path)
                        .size(12)
                        .color(p.colors.text_muted)
                        .wrapping(text::Wrapping::WordOrGlyph),
                );
            }
            Ok(None) => {
                details = details.push(
                    text("Choose a folder below")
                        .size(12)
                        .color(p.colors.warning),
                )
            }
            Err(error) => details = details.push(text(error).size(12).color(p.colors.danger)),
        },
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
    let header = row![artwork(app, pick, 50.0), details, controls]
        .spacing(12)
        .align_y(Alignment::Center);
    let mut body = column![header].spacing(8);
    if let Some(plan) = plan.filter(|_| expanded) {
        body = body.push(
            text(&plan.source_url)
                .size(12)
                .color(p.colors.text_muted)
                .wrapping(text::Wrapping::WordOrGlyph),
        );
        if plan.output_kind == OutputKind::File {
            if plan.format != audio_engine::AudioFormat::Mp3 {
                body = body.push(
                    text("The file extension depends on the source codec.")
                        .size(12)
                        .color(p.colors.text_muted),
                );
            }
            return body.into();
        }
        for (i, track) in plan.tracks.iter().enumerate() {
            body = body.push(
                row![
                    text(format!(
                        "{:02}",
                        track
                            .metadata
                            .track_number
                            .map_or(i + 1, |number| number as usize)
                    ))
                    .width(32)
                    .size(12)
                    .color(p.colors.text_muted),
                    text(&track.metadata.title).size(13).width(Length::Fill),
                    text(&track.metadata.artist)
                        .size(12)
                        .width(Length::Fill)
                        .color(p.colors.text_muted),
                ]
                .spacing(8),
            );
        }
    }
    body.into()
}

pub(super) fn review(app: &App) -> Element<'_, Message> {
    let p = app.presentation();
    let mut body = column![row![
        text(summary(app))
            .size(15)
            .font(style::semibold())
            .width(Length::Fill),
        paste(app)
    ]
    .align_y(Alignment::Center)]
    .spacing(14);
    for pick in &app.selection.items {
        body = body
            .push(rule::horizontal(1).style(p.line()))
            .push(entry(app, pick));
    }
    body.into()
}

pub(super) fn actions(app: &App) -> Element<'_, Message> {
    let p = app.presentation();
    let list = &app.selection;
    let available = !app.dialog_open;
    let mut actions = column![].spacing(10);
    if let Some(error) = &list.save_error {
        actions = actions.push(
            row![
                text(format!("Selection not saved. {error}"))
                    .size(12)
                    .color(p.colors.danger)
                    .width(Length::Fill),
                action(
                    p,
                    "retry-selection-save",
                    "Retry save",
                    available.then_some(Message::Selection(Action::SaveAgain)),
                    Emphasis::Secondary
                )
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    } else if let Some(error) = &list.error {
        actions = actions.push(text(error).size(12).color(p.colors.warning));
    } else if list.pending() == 0 && list.prepared.values().any(Result::is_err) {
        actions = actions.push(
            text("Items with errors will stay here for you to retry.")
                .size(12)
                .color(p.colors.warning),
        );
    }
    let format = FormatChoice::from(audio_engine::AudioFormat::from(app.defaults.format));
    let hint = if list.folder.is_some() {
        format!("{format} · One folder for this selection only")
    } else if list.missing_folder() {
        format!("{format} · Choose a folder for all items")
    } else {
        format!("{format} · Using download defaults")
    };
    let mut location = row![text(hint)
        .size(12)
        .color(p.colors.text_muted)
        .width(Length::Fill)]
    .spacing(4)
    .align_y(Alignment::Center);
    if list.folder.is_some() {
        location = location.push(action(
            p,
            "reset-selection-folder",
            "Use defaults",
            available.then_some(Message::Selection(Action::Reset)),
            Emphasis::Quiet,
        ));
    }
    location = location.push(action(
        p,
        "selection-folder",
        if list.folder.is_some() {
            "Change folder…"
        } else {
            "Choose folder for all…"
        },
        available.then_some(Message::Selection(Action::Choose)),
        Emphasis::Secondary,
    ));
    let label = if app.dialog_open {
        "Please wait…".to_owned()
    } else if list.pending() > 0 {
        format!(
            "Checking {} of {}…",
            list.prepared.len() + 1,
            list.items.len()
        )
    } else if list.ready() == 0 || list.missing_folder() {
        "Queue downloads".to_owned()
    } else if list.ready() < list.items.len() {
        format!("Queue ready items ({})", list.ready())
    } else if list.ready() == 1 {
        "Queue download".to_owned()
    } else {
        format!("Queue {} downloads", list.ready())
    };
    actions
        .push(location)
        .push(
            row![
                action(
                    p,
                    "selection-back",
                    "Keep browsing",
                    available.then_some(Message::ClosePanel),
                    Emphasis::Secondary
                ),
                space::horizontal(),
                action(
                    p,
                    "queue-selection",
                    label,
                    app.can_queue_selection()
                        .then_some(Message::Selection(Action::Queue)),
                    Emphasis::Primary
                ),
            ]
            .spacing(8),
        )
        .into()
}
