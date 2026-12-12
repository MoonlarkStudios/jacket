//! Destination controls shared by review and file preview.
use super::components::{self, track_count, Emphasis};
use super::{focus_button, options};
use crate::app::{App, DefaultLocation, FolderTarget, Message, Panel, SettingsAction};
use crate::icons::{self, Icon};
use crate::settings::{FormatChoice, OutputChoice};
use crate::style;
use audio_engine::{AlbumTrackState, AudioFormat, OutputKind};
use iced::widget::{button, column, container, row, rule, space, text, text_input, toggler};
use iced::{Alignment, Element, Length};
use jacket_core::PathRule;
use std::path::Path;

pub(super) fn shorten(path: &str, limit: usize) -> String {
    if path.chars().count() <= limit {
        return path.to_owned();
    }
    let start = limit / 3;
    let mut result: String = path.chars().take(start).collect();
    result.push('…');
    let tail: String = path.chars().rev().take(limit - start - 1).collect();
    result.extend(tail.chars().rev());
    result
}

fn display_path(app: &App) -> Option<String> {
    let review = app.review.as_ref()?;
    let path = app.output_path()?;
    if review.preferences.output_kind == OutputKind::File {
        Some(full_path(&path, review.preferences.format))
    } else {
        Some(path.display().to_string())
    }
}

pub fn save_bar(app: &App, compact: bool) -> Element<'_, Message> {
    let Some(review) = &app.review else {
        return space().into();
    };
    let p = app.presentation();
    let preview = app.panel == Panel::Preview;
    let library = app.library().is_some();
    let album = app.is_album_folder() && library;
    let kind = review.preferences.output_kind;
    let ask = !library && app.ordinary_folder().is_none();
    let path = if ask {
        "Choose a location when you queue".into()
    } else if let Some(path) = display_path(app) {
        format!(
            "Save to   {}",
            shorten(&path, if compact { 60 } else { 50 })
        )
    } else {
        "Choose tracks to see the destination".into()
    };
    let mut summary = if library {
        "Music library".into()
    } else {
        OutputChoice::from(kind).to_string()
    };
    let scan = app.album_folder_preview();
    if let Some(Ok(scan)) = scan {
        let kept = scan.kept();
        let renamed = scan
            .tracks
            .iter()
            .filter(|track| track.state == AlbumTrackState::AddCopy)
            .count();
        summary.push_str(&format!(
            " · {kept} to keep · {} to add",
            scan.tracks.len() - kept
        ));
        if renamed > 0 {
            summary.push_str(&format!(" · {renamed} with new filenames"));
        }
    } else if album && scan.is_none() && !app.example && !review.selected.is_empty() {
        summary.push_str(" · Checking album folder…");
    } else {
        let format = FormatChoice::from(review.preferences.format);
        summary.push_str(&format!(
            " · {} · {format}",
            track_count(review.selected.len())
        ));
        if app.destination.once.is_some() {
            summary.push_str(" · This download only");
        } else if kind == OutputKind::File && format != FormatChoice::Mp3 {
            summary.push_str(" · Extension confirmed after download");
        }
    }

    let location = focus_button::wrap(
        "review-location",
        button(
            row![
                icons::view(Icon::Folder, p.colors.accent, 19.0),
                column![
                    text(path)
                        .size(13)
                        .font(style::semibold())
                        .wrapping(text::Wrapping::WordOrGlyph),
                    text(summary).size(11).color(p.colors.text_muted),
                ]
                .spacing(3)
                .width(Length::Fill),
                icons::view(Icon::ChevronDown, p.colors.text_muted, 16.0),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([7, 11])
        .style(p.secondary()),
        (!app.busy()).then_some(Message::OpenPanel(Panel::Location)),
        p.colors.accent,
    );

    let mut actions = row![if preview {
        components::action(
            p,
            "back-to-review",
            "Back to review",
            (!app.dialog_open).then_some(Message::ClosePanel),
            Emphasis::Secondary,
        )
    } else {
        components::action(
            p,
            "export-options",
            "Options…",
            (!app.busy()).then_some(Message::OpenPanel(Panel::Options)),
            Emphasis::Secondary,
        )
    }]
    .spacing(8)
    .align_y(Alignment::Center);
    if !preview && (!app.example || app.active_source().is_some()) {
        actions = actions.push(components::action(
            p,
            "pick-current",
            if app.current_selected() {
                "✓ Selected"
            } else {
                "+ Add to selection"
            },
            (!app.busy()).then_some(Message::Selection(
                crate::app::SelectionAction::ToggleCurrent,
            )),
            Emphasis::Quiet,
        ));
    }
    if compact || preview {
        actions = actions.push(space::horizontal());
    }
    if album && !preview {
        actions = actions.push(components::action(
            p,
            "preview-files",
            "Preview files",
            app.can_preview().then_some(Message::Preview),
            Emphasis::Secondary,
        ));
    }
    let mut label = if review.is_song() {
        "Queue song".to_owned()
    } else if review.selected.len() == review.inspection.tracks.len()
        && review.inspection.suggested_mode == audio_engine::CollectionMode::Album
    {
        "Queue album".to_owned()
    } else {
        format!("Queue {}", track_count(review.selected.len()))
    };
    if ask {
        label.push('…');
    }
    actions = actions.push(components::action(
        p,
        "save-output",
        label,
        (app.can_export() && (!album || matches!(scan, Some(Ok(_))))).then_some(Message::Save),
        if !preview && app.current_selected() && app.selection.in_sidebar() {
            Emphasis::Secondary
        } else {
            Emphasis::Primary
        },
    ));

    let mut bar = column![].spacing(8).width(Length::Fill);
    if let Some(changes) = app.destination.offer_defaults.filter(|_| !preview) {
        let label = if app.changes_output(changes) && app.destination.once.is_some() {
            "Applying new defaults will replace this one-time folder."
        } else {
            match (changes.location, changes.library, changes.format) {
                (false, false, _) => "Audio format saved for new reviews.",
                (true, false, false) => "Default location saved for new reviews.",
                (false, true, false) => "Library settings saved for new reviews.",
                (true, true, false) => "Location and library saved for new reviews.",
                (true, false, true) => "Location and format saved for new reviews.",
                (false, true, true) => "Library and format saved for new reviews.",
                (true, true, true) => "Location, library and format saved for new reviews.",
            }
        };
        bar = bar.push(
            row![
                text(label).size(12).width(Length::Fill),
                components::action(
                    p,
                    "apply-defaults",
                    "Apply to this review",
                    (!app.busy()).then_some(Message::Settings(SettingsAction::ApplyDefaults)),
                    Emphasis::Secondary
                ),
                components::action(
                    p,
                    "keep-review",
                    "Dismiss",
                    Some(Message::Settings(SettingsAction::DismissDefaults)),
                    Emphasis::Quiet
                )
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }
    if let Some(error) = &app.destination.queue_error {
        bar = bar.push(
            row![
                text(error)
                    .size(12)
                    .color(p.colors.danger)
                    .width(Length::Fill)
                    .wrapping(text::Wrapping::WordOrGlyph),
                components::action(
                    p,
                    "change-destination",
                    "Choose another folder…",
                    (!app.busy()).then_some(Message::OpenPanel(Panel::Location)),
                    Emphasis::Secondary
                )
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }
    if let Some(Err(error)) = scan.filter(|_| !preview) {
        bar = bar.push(
            row![
                text(error)
                    .size(12)
                    .color(p.colors.warning)
                    .width(Length::Fill),
                components::action(
                    p,
                    "check-album-folder",
                    "Try again",
                    (!app.busy()).then_some(Message::ScanAlbumFolder),
                    Emphasis::Secondary
                )
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }
    if compact || preview {
        bar.push(location).push(actions)
    } else {
        bar.push(
            row![location, actions]
                .spacing(14)
                .align_y(Alignment::Center),
        )
    }
    .into()
}

pub fn location(app: &App) -> Element<'_, Message> {
    let p = app.presentation();
    let hint = if app.library().is_some() {
        "Choosing another folder saves a separate copy of every selected track. Your library stays unchanged."
    } else {
        "Choose a folder for this download only. Your default stays the same."
    };
    let mut body = column![text(hint).size(13).color(p.colors.text_muted)].spacing(10);
    if let Some(path) = display_path(app) {
        body = body.push(
            column![
                text("Current destination")
                    .size(12)
                    .color(p.colors.text_muted),
                text(path)
                    .size(13)
                    .font(style::semibold())
                    .wrapping(text::Wrapping::WordOrGlyph)
            ]
            .spacing(4),
        );
    }
    let choice = |id, name: &str, folder: Option<std::path::PathBuf>| {
        focus_button::wrap(
            id,
            button(
                row![
                    icons::view(Icon::Folder, p.colors.accent, 17.0),
                    text(name.to_owned())
                        .size(13)
                        .wrapping(text::Wrapping::WordOrGlyph)
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .padding([10, 12])
            .width(Length::Fill)
            .style(p.secondary()),
            (!app.busy()).then_some(Message::Settings(SettingsAction::UseOnce(folder))),
            p.colors.accent,
        )
    };
    if app.destination.once.is_some() {
        let reset = if let Some(library) = app.review_library() {
            format!("Use library · {}", library.root.display())
        } else if let Some(folder) = app.default_folder() {
            format!("Use default · {}", folder.display())
        } else {
            "Ask when queueing".into()
        };
        body = body.push(choice("use-default", &reset, None));
    }
    for (id, path) in folder_shortcuts(app) {
        body = body.push(choice(
            id,
            &path.display().to_string(),
            Some(path.to_owned()),
        ));
    }
    body.into()
}

fn folder_shortcuts(app: &App) -> Vec<(&'static str, &Path)> {
    let mut choices = Vec::new();
    for (id, folder) in [
        ("once-downloads", app.folders.downloads.as_deref()),
        ("once-music", app.folders.music.as_deref()),
    ] {
        let Some(path) = folder else { continue };
        if app.destination.once.as_deref() == Some(path)
            || (app.review_library().is_none() && app.default_folder() == Some(path))
            || choices.iter().any(|(_, existing)| *existing == path)
        {
            continue;
        }
        choices.push((id, path));
    }
    choices
}

pub fn location_actions(app: &App) -> Element<'_, Message> {
    let p = app.presentation();
    row![
        components::action(
            p,
            "cancel-location",
            "Cancel",
            (!app.dialog_open).then_some(Message::ClosePanel),
            Emphasis::Secondary
        ),
        space::horizontal(),
        components::action(
            p,
            "pick-once",
            "Choose folder…",
            (!app.busy()).then_some(Message::Settings(SettingsAction::Pick(FolderTarget::Once))),
            Emphasis::Primary
        )
    ]
    .spacing(8)
    .into()
}

pub fn settings(app: &App) -> Element<'_, Message> {
    let Some(draft) = &app.settings_draft else {
        return space().into();
    };
    let p = app.presentation();
    let values = &draft.values;
    let enabled = !app.busy();
    let choice = |id, label, selected, action| {
        focus_button::wrap(
            id,
            button(text(label).size(13).width(Length::Fill).center())
                .padding([9, 4])
                .width(Length::Fill)
                .style(p.choice(selected)),
            enabled.then_some(Message::Settings(action)),
            p.colors.accent,
        )
    };
    let current = match &values.location {
        DefaultLocation::Folder(path) => path.display().to_string(),
        DefaultLocation::Downloads => app.folders.downloads.as_ref().map_or_else(
            || "Downloads is unavailable. Jacket will ask where to save.".into(),
            |path| path.display().to_string(),
        ),
        DefaultLocation::Ask => "Choose a location when you queue.".into(),
    };
    let mut location = column![
        text(if values.organize {
            "ZIPs and playlist folders"
        } else {
            "Default location"
        })
        .size(15)
        .font(style::semibold()),
        row![
            choice(
                "use-downloads",
                "Downloads",
                values.location == DefaultLocation::Downloads,
                SettingsAction::Location(DefaultLocation::Downloads)
            ),
            choice(
                "ask-location",
                "Ask every time",
                values.location == DefaultLocation::Ask,
                SettingsAction::Location(DefaultLocation::Ask)
            ),
            choice(
                "pick-default",
                "Choose folder…",
                matches!(values.location, DefaultLocation::Folder(_)),
                SettingsAction::Pick(FolderTarget::Default)
            )
        ]
        .spacing(8),
        text(current)
            .size(12)
            .color(p.colors.text_muted)
            .wrapping(text::Wrapping::WordOrGlyph),
    ]
    .spacing(8);

    if !values.organize {
        location = location.push(
            text("You can choose a different folder for an individual download during review.")
                .size(12)
                .color(p.colors.text_muted),
        );
    }
    let toggle = |active| Message::Settings(SettingsAction::Organize(active));
    let organize = focus_button::wrap_control(
        "organize-music",
        toggler(values.organize)
            .on_toggle_maybe(enabled.then_some(toggle))
            .size(20)
            .into(),
        enabled.then_some(toggle(!values.organize)),
        p.colors.accent,
    );
    let mut library = column![row![
        column![
            text("Organize songs and albums")
                .size(15)
                .font(style::semibold()),
            text(if values.organize {
                "Songs and album folders go directly to your library."
            } else {
                "File music by artist and album. Keep matching tracks you already have."
            })
            .size(12)
            .color(p.colors.text_muted),
        ]
        .spacing(5)
        .width(Length::Fill),
        organize
    ]
    .spacing(12)
    .align_y(Alignment::Center)]
    .spacing(8);
    if values.organize {
        let path = values.library.as_ref().map_or_else(
            || "Choose a library folder.".into(),
            |folder| folder.root.display().to_string(),
        );
        let mut details = column![
            row![
                column![
                    text("Library folder").size(13).font(style::semibold()),
                    text(path).size(12).wrapping(text::Wrapping::WordOrGlyph)
                ]
                .spacing(4)
                .width(Length::Fill),
                components::action(
                    p,
                    "pick-library",
                    if values.library.is_some() {
                        "Change folder…"
                    } else {
                        "Choose folder…"
                    },
                    enabled.then_some(Message::Settings(SettingsAction::Pick(
                        FolderTarget::Library
                    ))),
                    Emphasis::Secondary
                )
            ]
            .align_y(Alignment::Center)
            .spacing(10),
            row![
                text("Example track")
                    .size(12)
                    .color(p.colors.text_muted)
                    .width(Length::Fill),
                components::action(
                    p,
                    "customize-path",
                    if draft.customize {
                        "Hide naming"
                    } else {
                        "Customize naming…"
                    },
                    enabled.then_some(Message::Settings(SettingsAction::Customize)),
                    Emphasis::Quiet
                )
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(4);
        if let Ok(rule) = draft.rule.parse::<PathRule>() {
            let relative = rule.resolve(&app.music_folder_sample());
            let path = values
                .library
                .as_ref()
                .map_or_else(|| relative.clone(), |folder| folder.root.join(&relative));
            details = details.push(
                text(full_path(&path, values.format.into()))
                    .size(13)
                    .wrapping(text::Wrapping::WordOrGlyph),
            );
        }
        if draft.customize {
            let input = text_input("{{album_artist}}/{{album}}/{{song}}", &draft.rule)
                .id("music-folder-rule")
                .style(p.input())
                .padding([8, 10])
                .size(13)
                .on_input_maybe(
                    enabled.then_some(|rule| Message::Settings(SettingsAction::Rule(rule))),
                );
            details = details
                .push(input)
                .push(text("Fields   {{artist}}   {{album_artist}}   {{album}}   {{song}}").size(12).color(p.colors.text_muted))
                .push(text("A missing album skips its folder. Jacket adds the extension after download.").size(12).color(p.colors.text_muted));
        }
        library = library.push(
            container(details)
                .width(Length::Fill)
                .padding(9)
                .style(move |_| p.panel()),
        );
    }
    let mut format = column![
        text("Audio format").size(15).font(style::semibold()),
        options::format_selector(app, values.format.into(), |value| Message::Settings(
            SettingsAction::Format(value)
        ))
    ]
    .spacing(8);
    if !values.organize {
        format = format.push(
            text(options::format_description(values.format.into()))
                .size(12)
                .color(p.colors.text_muted),
        );
    }
    column![
        location,
        rule::horizontal(1).style(p.line()),
        library,
        rule::horizontal(1).style(p.line()),
        format,
    ]
    .spacing(if values.organize { 10 } else { 18 })
    .into()
}

pub(super) fn full_path(stem: &Path, format: AudioFormat) -> String {
    let mut path = stem.display().to_string();
    if matches!(format, AudioFormat::Mp3) {
        path.push_str(".mp3");
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_shortcuts_exclude_current_and_reset_choices_and_duplicates() {
        let (mut app, _) = App::new();
        let downloads = std::env::temp_dir().join("Downloads");
        let music = std::env::temp_dir().join("Music");
        app.folders.downloads = Some(downloads.clone());
        app.folders.music = Some(music.clone());
        assert_eq!(
            folder_shortcuts(&app),
            vec![("once-music", music.as_path())]
        );
        app.destination.once = Some(music.clone());
        assert!(folder_shortcuts(&app).is_empty());
        app.defaults.location = DefaultLocation::Ask;
        app.folders.music = Some(downloads.clone());
        assert_eq!(
            folder_shortcuts(&app),
            vec![("once-downloads", downloads.as_path())]
        );
    }
}
