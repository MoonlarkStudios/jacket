use super::components::{self, CoverContext, Emphasis};
use super::{collection_tools, cover_controls, focus_button};
use crate::app::{App, Message, Panel};
use crate::editor::Kind;
use crate::icons::{self, Icon};
use crate::settings::ModeChoice;
use crate::style;
use audio_engine::CollectionMode;
use iced::widget::{button, column, container, row, rule, space, text};
use iced::{Alignment, Element, Length};

pub(super) const COLLECTION_WIDTH: f32 = 1024.0;
pub(super) const SONG_WIDTH: f32 = 820.0;

pub(super) fn review_width(app: &App) -> f32 {
    if app.review.as_ref().is_some_and(|review| review.is_song()) {
        SONG_WIDTH
    } else {
        COLLECTION_WIDTH
    }
}

pub fn view(app: &App, compact: bool) -> Element<'_, Message> {
    if app.panel == Panel::SongEditor {
        let p = app.presentation();
        return column![
            super::song::view(app, compact),
            rule::horizontal(1).style(p.line()),
            container(
                container(super::song::edit_actions(app))
                    .max_width(SONG_WIDTH)
                    .padding(if compact { [10, 18] } else { [12, 26] })
                    .width(Length::Fill)
            )
            .center_x(Length::Fill)
            .style(move |_| p.surface(p.colors.panel)),
        ]
        .height(Length::Fill)
        .into();
    }
    if let Some(opening) = super::opening::view(app, compact) {
        return opening;
    }
    if let Some(receipt) = &app.result {
        return super::receipt::view(app, receipt, compact);
    }
    let content: Element<'_, Message> = if let Some(review) = &app.review {
        let left: Element<'_, Message> = if review.is_song() {
            super::song::view(app, compact)
        } else {
            collection(app, compact)
        };
        with_review_tools(app, compact, left)
    } else {
        empty_workspace(app, compact)
    };
    column![content, review_footer(app, compact)]
        .height(Length::Fill)
        .into()
}

pub(super) fn with_review_tools<'a>(
    app: &'a App,
    compact: bool,
    content: Element<'a, Message>,
) -> Element<'a, Message> {
    if compact || !matches!(app.panel, Panel::CollectionEditor | Panel::TrackOrder) {
        return content;
    }
    let p = app.presentation();
    let (inspector, width, padding) = if app.panel == Panel::CollectionEditor {
        (collection_tools::editor(app, false), 384, 0)
    } else {
        (collection_tools::order(app, false), 284, 20)
    };
    row![
        content,
        rule::vertical(1).style(p.line()),
        container(inspector)
            .width(width)
            .padding(padding)
            .height(Length::Fill)
            .style(move |_| p.surface(p.colors.panel)),
    ]
    .height(Length::Fill)
    .into()
}

pub(super) fn review_footer(app: &App, compact: bool) -> Element<'_, Message> {
    let p = app.presentation();
    match app.panel {
        Panel::CollectionEditor if compact => column![
            rule::horizontal(1).style(p.line()),
            collection_tools::editor(app, true)
        ]
        .into(),
        Panel::TrackOrder if compact => container(collection_tools::order(app, true))
            .padding([10, 16])
            .width(Length::Fill)
            .height(76)
            .align_y(Alignment::Center)
            .style(move |_| p.surface(p.colors.panel))
            .into(),
        Panel::Workspace if app.review.is_some() => {
            let bar = container(super::destination::save_bar(app, compact))
                .padding(if compact { [8, 18] } else { [14, 26] })
                .max_width(review_width(app))
                .width(Length::Fill);
            column![
                rule::horizontal(1).style(p.line()),
                container(bar)
                    .center_x(Length::Fill)
                    .style(move |_| p.surface(p.colors.panel)),
            ]
            .into()
        }
        _ => space().into(),
    }
}

fn collection(app: &App, compact: bool) -> Element<'_, Message> {
    let p = app.presentation();
    let Some(review) = &app.review else {
        return space().into();
    };
    let shared = review.preferences.mode == CollectionMode::Album;
    let album = review.inspection.suggested_mode == CollectionMode::Album;
    let title = if album && shared && !review.preferences.album_title.trim().is_empty() {
        review.preferences.album_title.as_str()
    } else if album {
        review.inspection.title.as_str()
    } else {
        review.preferences.title.as_str()
    };
    let artist = if shared && !review.preferences.album_artist.trim().is_empty() {
        review.preferences.album_artist.as_str()
    } else {
        ""
    };
    let duration: f64 = review
        .inspection
        .tracks
        .iter()
        .filter_map(|track| track.duration)
        .sum();
    let count = review.inspection.tracks.len();
    let metadata = [
        (!artist.is_empty()).then(|| artist.to_owned()),
        review
            .preferences
            .year
            .filter(|_| shared)
            .map(|year| year.to_string()),
        Some(components::track_count(count)),
        (duration > 0.0).then(|| components::duration(duration)),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("  ·  ");
    let mut details = column![
        text(if album { "ALBUM" } else { "PLAYLIST" })
            .font(style::semibold())
            .size(12)
            .color(p.colors.accent),
        iced::widget::tooltip(
            container(
                text(title)
                    .font(style::semibold())
                    .size(if compact { 23 } else { 32 })
                    .wrapping(iced::widget::text::Wrapping::None)
            )
            .width(Length::Fill)
            .height(if compact { 31 } else { 42 })
            .clip(true),
            container(text(title).size(13).width(360))
                .padding(10)
                .style(move |_| p.panel()),
            iced::widget::tooltip::Position::Bottom,
        ),
        container(
            text(metadata)
                .size(if compact { 13 } else { 15 })
                .color(p.colors.text_muted)
                .wrapping(iced::widget::text::Wrapping::None)
        )
        .width(Length::Fill)
        .height(21)
        .clip(true),
    ]
    .spacing(if compact { 6 } else { 8 })
    .width(Length::Fill);
    if !app.panel.review_tool() {
        details = details.push(collection_actions(app, review));
    }
    let hero = row![
        components::cover(
            app,
            if compact { 104.0 } else { 144.0 },
            CoverContext::Source
        ),
        details
    ]
    .spacing(if compact { 16 } else { 20 })
    .align_y(Alignment::Center);
    let heading = if compact && app.panel == Panel::CollectionEditor {
        container(
            text(title)
                .size(13)
                .font(style::semibold())
                .wrapping(iced::widget::text::Wrapping::None)
                .width(Length::Fill)
                .height(18),
        )
        .padding([8, 16])
        .width(Length::Fill)
        .clip(true)
    } else {
        container(hero)
            .padding(if compact { [12, 18] } else { [24, 26] })
            .width(Length::Fill)
    };
    let collection = column![
        heading,
        rule::horizontal(1).style(p.line()),
        container(crate::track_list::view(app, compact))
            .padding(if compact { [10, 18] } else { [16, 26] })
            .height(Length::Fill),
    ]
    .height(Length::Fill)
    .width(Length::Fill)
    .max_width(COLLECTION_WIDTH);
    container(collection).center_x(Length::Fill).into()
}

pub(super) fn collection_actions(
    app: &App,
    review: &jacket_core::Review,
) -> Element<'static, Message> {
    let p = app.presentation();
    let shared = review.preferences.mode == CollectionMode::Album;
    let idle = !app.busy() && app.panel == Panel::Workspace && !app.catalog.confirm_replace;
    let edit = |id, label: &str, kind| {
        components::action(
            p,
            id,
            label,
            idle.then_some(Message::OpenEditor(kind)),
            Emphasis::Secondary,
        )
    };
    let mut actions = row![].spacing(7).align_y(Alignment::Center);
    if shared {
        actions = actions.push(edit(
            "collection-edit-album",
            "Edit shared tags",
            Kind::Album,
        ));
    }
    if review.inspection.suggested_mode != CollectionMode::Album {
        actions = actions.push(edit(
            "collection-rename",
            "Rename playlist",
            Kind::PlaylistName,
        ));
    }
    let (label, mode) = if shared {
        ("Use individual tags", ModeChoice::Collection)
    } else {
        ("Use shared album tags", ModeChoice::Album)
    };
    actions = actions
        .push(cover_controls::edit_button(app))
        .push(components::action(
            p,
            "collection-tag-mode",
            label,
            idle.then_some(Message::Mode(mode)),
            Emphasis::Quiet,
        ));
    if !app.example && !review.inspection.warnings.is_empty() {
        actions = actions.push(focus_button::wrap(
            "collection-source-notes",
            button(text("Source notes").size(13).color(p.colors.warning))
                .padding([8, 10])
                .style(p.quiet()),
            idle.then_some(Message::OpenPanel(Panel::SourceNotes)),
            p.colors.accent,
        ));
    }
    actions.wrap().vertical_spacing(5).into()
}

fn empty_workspace(app: &App, compact: bool) -> Element<'_, Message> {
    let p = app.presentation();
    let emblem = components::record(compact);
    let title = text("Open a YouTube link").size(29).font(style::semibold());
    let description = text(
        "Add a song, album or playlist. Review its tags and artwork, then save the audio to your library.",
    )
    .size(14)
    .color(p.colors.text_muted)
    .align_x(Alignment::Center)
    .width(Length::Fill);
    let paste = focus_button::wrap(
        "paste-link",
        button(
            row![
                icons::view(Icon::Link, p.colors.accent_text, 15.0),
                text("Paste a link").size(13),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        )
        .padding([11, 18])
        .style(p.primary()),
        (!app.busy()).then_some(Message::PasteLink),
        p.colors.accent,
    );
    let mut content = column![emblem, title, description, paste]
        .spacing(18)
        .align_x(Alignment::Center)
        .max_width(450);
    // Fictional data is an explicit developer entry point, never an ordinary CTA.
    if app.example {
        content = content.push(
            button("Open example album")
                .on_press_maybe((!app.busy()).then_some(Message::Example))
                .style(p.quiet()),
        );
    }
    container(content).center(Length::Fill).padding(24).into()
}
