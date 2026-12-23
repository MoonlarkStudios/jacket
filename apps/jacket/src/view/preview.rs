//! The export snapshot: effective tags, chosen artwork, and the files to be saved.
use super::components::{self, CoverContext};
use crate::app::{App, Message};
use crate::icons::{self, Icon};
use crate::style::{self, Presentation};
use audio_engine::{AlbumTrackState, ArtworkMode, ExportPlan, ExportPreview, Metadata, OutputKind};
use iced::advanced::widget::{operate, operation, Id, Operation};
use iced::widget::{column, container, row, rule, text, Column};
use iced::{Alignment, Element, Length, Rectangle, Task};
use std::collections::HashSet;

#[cfg(test)]
mod keyboard_tests;

const MAX_AUDIO_ROWS: usize = 200;
const MAX_EXTRA_ROWS: usize = 16;
pub(super) const CONTENT_ID: &str = "export-preview-content";

/// Copy the same filenames, tag values and warnings as the preview, including
/// rows below the fold. Only traverse the preview body, never the rest of the app.
pub(crate) fn copy_preview() -> Task<Message> {
    operate(preview_text()).then(iced::clipboard::write)
}

fn preview_text() -> impl Operation<String> {
    operation::scope(Id::new(CONTENT_ID), PreviewText::default())
}

#[derive(Default)]
struct PreviewText {
    lines: Vec<String>,
    previous: Rectangle,
}

impl Operation<String> for PreviewText {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation<String>)) {
        visit(self);
    }

    fn text(&mut self, _: Option<&Id>, bounds: Rectangle, value: &str) {
        // Keep adjacent fields on one line, e.g. a filename and its extension.
        let adjacent = bounds.x >= self.previous.x + self.previous.width
            && bounds.y < self.previous.y + self.previous.height
            && bounds.y + bounds.height > self.previous.y;
        if let Some(line) = self.lines.last_mut().filter(|_| adjacent) {
            line.push(' ');
            line.push_str(value);
        } else {
            self.lines.push(value.to_owned());
        }
        self.previous = bounds;
    }

    fn finish(&self) -> operation::Outcome<String> {
        if self.lines.is_empty() {
            operation::Outcome::None
        } else {
            operation::Outcome::Some(self.lines.join("\n"))
        }
    }
}

pub fn view(app: &App, compact: bool) -> Element<'_, Message> {
    let (Some(preview), Some(plan)) = (&app.preview, app.preview_plan()) else {
        return text("Select at least one track to review the export.")
            .size(13)
            .into();
    };
    let p = app.presentation();
    let summary = Summary::new(preview, plan);
    let mut heading = column![
        row![
            icons::view(
                components::output_icon(plan.output_kind),
                p.colors.text_muted,
                14.0
            ),
            text(format!(
                "{} · {}",
                output_label(plan.output_kind),
                components::track_count(preview.tracks.len())
            ))
            .size(12)
            .color(p.colors.text_muted),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
        text(summary.title.clone())
            .size(if compact { 22 } else { 26 })
            .font(style::semibold())
            .width(Length::Fill),
    ]
    .spacing(7)
    .width(Length::Fill);
    if let Some(artist) = &summary.artist {
        heading = heading.push(text(artist.clone()).size(14).color(p.colors.text_muted));
    }
    if let Some(year) = summary.year {
        heading = heading.push(text(year.to_string()).size(12).color(p.colors.text_muted));
    }
    let artwork_label = match plan.artwork_mode {
        ArtworkMode::Shared if preview.tracks.len() == 1 => "Song cover",
        ArtworkMode::Shared if plan.mode == audio_engine::CollectionMode::Album => "Album cover",
        ArtworkMode::Shared => "Shared cover",
        ArtworkMode::PerTrack if preview.tracks.len() == 1 => "Song cover",
        ArtworkMode::PerTrack => "Artwork from each track",
        ArtworkMode::None => "No artwork",
    };
    heading = heading.push(text(artwork_label).size(12).color(p.colors.text_muted));
    let hero: Element<'_, Message> = if matches!(plan.artwork_mode, ArtworkMode::None) {
        heading.into()
    } else {
        row![
            components::cover(
                app,
                if compact { 96.0 } else { 112.0 },
                CoverContext::Export
            ),
            heading,
        ]
        .spacing(18)
        .align_y(Alignment::Center)
        .into()
    };
    let mut body = column![hero].spacing(14).width(Length::Fill);
    if app.preview_cover_error.is_some() {
        body = body.push(components::action(
            p,
            "retry-preview-cover",
            "Retry cover preview",
            (!app.busy()).then_some(Message::RetryArtwork),
            components::Emphasis::Quiet,
        ));
    }
    if plan.output_kind == OutputKind::File {
        if let Some(track) = preview.tracks.first() {
            let metadata = &track.metadata;
            let mut tags = Column::new().spacing(7).width(Length::Fill);
            for (label, value) in [
                ("Album", nonempty(&metadata.album).map(str::to_owned)),
                (
                    "Album artist",
                    nonempty(&metadata.album_artist).map(str::to_owned),
                ),
                (
                    "Track",
                    metadata.track_number.map(|number| number.to_string()),
                ),
                (
                    "Disc",
                    metadata.disc_number.map(|number| number.to_string()),
                ),
            ] {
                if let Some(value) = value {
                    tags = tags.push(tag(label, value, p));
                }
            }
            if !metadata.album.trim().is_empty()
                || !metadata.album_artist.trim().is_empty()
                || metadata.track_number.is_some()
                || metadata.disc_number.is_some()
            {
                body = body.push(
                    container(tags)
                        .padding(12)
                        .width(Length::Fill)
                        .style(move |_| p.panel()),
                );
            }
        }
    }
    if let Some(stem) = app.music_file_path() {
        // The footer shortens long destinations. Keep the complete filename
        // available here and in the text preview.
        if let Some(name) = stem.file_name() {
            let name = super::destination::full_path(name.as_ref(), plan.format);
            body = body.push(tag("Audio file", name, p));
        }
        return with_warnings(body, preview, p).into();
    }
    let organized = app.is_album_folder() && app.library().is_some() && !app.example;
    let album = if organized {
        match app.album_folder_preview() {
            Some(Ok(album)) => Some(album),
            Some(Err(error)) => {
                return body
                    .push(text(error).size(13).color(p.colors.warning))
                    .push(components::action(
                        p,
                        "retry-preview-folder",
                        "Check folder again",
                        (!app.busy()).then_some(Message::ScanAlbumFolder),
                        components::Emphasis::Secondary,
                    ))
                    .into();
            }
            None => {
                return body
                    .push(
                        text("Checking your album folder…")
                            .size(13)
                            .color(p.colors.text_muted),
                    )
                    .into();
            }
        }
    } else {
        None
    };
    body = body.push(rule::horizontal(1).style(p.line()));
    let audio_heading = if album.is_some() {
        "Album tracks".to_owned()
    } else if plan.output_kind == OutputKind::File {
        "Audio file".to_owned()
    } else {
        format!("{}/", preview.root_name)
    };
    body = body.push(
        row![
            text(audio_heading)
                .size(13)
                .font(style::semibold())
                .width(Length::Fill),
            text(album.map_or_else(
                || "Files to save".to_owned(),
                |album| {
                    let kept = album.kept();
                    format!(
                        "{kept} already there · {} to add",
                        album.tracks.len() - kept
                    )
                }
            ))
            .size(11)
            .color(p.colors.text_muted)
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    );
    if album.is_some_and(|album| album.kept() > 0) {
        body = body.push(
            text("Kept tracks retain their format, tags, and artwork. Choose another folder to save a separate copy of every selected track.")
                .size(12)
                .color(p.colors.text_muted),
        );
    }
    let mut audio = Column::new().width(Length::Fill).spacing(0);
    for (index, track) in preview.tracks.iter().take(MAX_AUDIO_ROWS).enumerate() {
        let planned = album.and_then(|album| album.tracks.get(index));
        let (name, provisional) = planned.map_or(
            (track.relative_path.as_str(), track.extension_provisional),
            |planned| (planned.name.as_str(), planned.extension_provisional),
        );
        let (stem, extension) = display_filename(name, provisional);
        let mut filename = row![text(stem).size(14).width(Length::Fill)]
            .spacing(10)
            .align_y(Alignment::Center);
        if let Some(extension) = extension {
            filename = filename.push(
                container(text(extension).size(12).color(p.colors.text_muted))
                    .padding([3, 6])
                    .style(move |_| container::Style {
                        border: iced::border::rounded(5),
                        ..p.surface(p.colors.raised)
                    }),
            );
        }
        let mut labels = column![filename].spacing(4).width(Length::Fill);
        if let Some(planned) = planned {
            let (label, color) = match planned.state {
                AlbumTrackState::Keep => ("Keep existing file", p.colors.text_muted),
                AlbumTrackState::Add => ("Will add", p.colors.success),
                AlbumTrackState::AddCopy => ("Will add with a new filename", p.colors.warning),
            };
            labels = labels.push(text(label).size(12).color(color));
        }
        if plan.output_kind != OutputKind::File
            && !planned.is_some_and(|track| track.state == AlbumTrackState::Keep)
        {
            let detail = summary.track_detail(&track.metadata);
            if !detail.is_empty() {
                labels = labels.push(text(detail).size(12).color(p.colors.text_muted));
            }
        }
        let line = row![icons::view(Icon::Music, p.colors.accent, 17.0), labels]
            .spacing(10)
            .align_y(Alignment::Center);
        audio = audio.push(container(line).padding([10, 0]).width(Length::Fill));
    }
    body = body.push(audio);
    if preview.tracks.len() > MAX_AUDIO_ROWS {
        body = body.push(
            text(format!(
                "Showing the first {MAX_AUDIO_ROWS} of {} audio files.",
                preview.tracks.len()
            ))
            .size(12)
            .color(p.colors.text_muted),
        );
    }
    if album.is_some() {
        return body
            .push(
                text("Existing artwork files and playlists are preserved.")
                    .size(12)
                    .color(p.colors.text_muted),
            )
            .into();
    }
    let audio_paths = preview
        .tracks
        .iter()
        .map(|track| track.relative_path.as_str())
        .collect::<HashSet<_>>();
    let extras = preview
        .files
        .iter()
        .map(String::as_str)
        .filter(|file| !audio_paths.contains(file))
        .collect::<Vec<_>>();
    if !extras.is_empty() {
        body = body
            .push(rule::horizontal(1).style(p.line()))
            .push(text("Additional files").size(13).font(style::semibold()));
        // Keep portable playback and metadata receipts visible even when a
        // large playlist has thousands of per-track artwork images.
        let mut shown = Vec::new();
        for name in ["cover.jpg", "playlist.m3u", "manifest.json"] {
            if extras.contains(&name) {
                shown.push(name);
            }
        }
        for name in &extras {
            if shown.len() == MAX_EXTRA_ROWS {
                break;
            }
            if !shown.contains(name) {
                shown.push(name);
            }
        }
        for name in &shown {
            body = body.push(
                row![
                    icons::view(Icon::File, p.colors.text_muted, 14.0),
                    text(*name).size(12).color(p.colors.text_muted)
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            );
        }
        if extras.len() > shown.len() {
            body = body.push(
                text(format!(
                    "Showing {} of {} additional files.",
                    shown.len(),
                    extras.len()
                ))
                .size(11)
                .color(p.colors.text_muted),
            );
        }
    }
    with_warnings(body, preview, p).into()
}

fn with_warnings<'a>(
    mut body: Column<'a, Message>,
    preview: &'a ExportPreview,
    p: Presentation,
) -> Column<'a, Message> {
    if !preview.warnings.is_empty() {
        body = body.push(rule::horizontal(1).style(p.line()));
    }
    for warning in &preview.warnings {
        let color = if warning.starts_with("Audio extensions") {
            p.colors.text_muted
        } else {
            p.colors.warning
        };
        body = body.push(text(warning).size(12).color(color));
    }
    body
}

struct Summary {
    title: String,
    artist: Option<String>,
    album: Option<String>,
    year: Option<u32>,
}

impl Summary {
    fn new(preview: &ExportPreview, plan: &ExportPlan) -> Self {
        let shared_album = shared(
            preview
                .tracks
                .iter()
                .map(|track| track.metadata.album.trim()),
        )
        .and_then(nonempty)
        .map(str::to_owned);
        let artist = if plan.output_kind == OutputKind::File {
            preview
                .tracks
                .first()
                .and_then(|track| nonempty(&track.metadata.artist))
                .map(str::to_owned)
        } else {
            shared(
                preview
                    .tracks
                    .iter()
                    .map(|track| track.metadata.album_artist.trim()),
            )
            .and_then(nonempty)
            .or_else(|| {
                shared(
                    preview
                        .tracks
                        .iter()
                        .map(|track| track.metadata.artist.trim()),
                )
                .and_then(nonempty)
            })
            .map(str::to_owned)
            .or_else(|| {
                let first = preview
                    .tracks
                    .iter()
                    .find_map(|track| nonempty(&track.metadata.artist))?;
                preview
                    .tracks
                    .iter()
                    .filter_map(|track| nonempty(&track.metadata.artist))
                    .any(|artist| artist != first)
                    .then(|| "Various artists".to_owned())
            })
        };
        let title = if plan.output_kind == OutputKind::File {
            preview
                .tracks
                .first()
                .map(|track| track.metadata.title.clone())
                .unwrap_or_else(|| plan.title.clone())
        } else if plan.mode == audio_engine::CollectionMode::Album {
            shared_album.clone().unwrap_or_else(|| plan.title.clone())
        } else {
            plan.title.clone()
        };
        // A playlist may happen to contain songs from one album. Keep that
        // album on its track rows instead of presenting it as the playlist name.
        let album = (plan.mode == audio_engine::CollectionMode::Album
            || plan.output_kind == OutputKind::File)
            .then_some(shared_album)
            .flatten();
        let year = shared(
            preview
                .tracks
                .iter()
                .map(|track| track.metadata.release_year),
        )
        .flatten();
        Self {
            title,
            artist,
            album,
            year,
        }
    }

    fn track_detail(&self, metadata: &Metadata) -> String {
        let mut fields = Vec::new();
        if let Some(artist) =
            nonempty(&metadata.artist).filter(|artist| Some(*artist) != self.artist.as_deref())
        {
            fields.push(artist.to_owned());
        }
        if let Some(album) =
            nonempty(&metadata.album).filter(|album| Some(*album) != self.album.as_deref())
        {
            fields.push(album.to_owned());
        }
        if let Some(year) = metadata
            .release_year
            .filter(|year| Some(*year) != self.year)
        {
            fields.push(year.to_string());
        }
        fields.join(" · ")
    }
}

fn tag(label: &'static str, value: String, p: Presentation) -> Element<'static, Message> {
    row![
        text(label).size(12).color(p.colors.text_muted).width(92),
        text(value).size(12).width(Length::Fill)
    ]
    .spacing(12)
    .into()
}

fn shared<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.all(|value| value == first).then_some(first)
}

fn nonempty(value: &str) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty()).then_some(value)
}

fn display_filename(path: &str, provisional: bool) -> (&str, Option<&'static str>) {
    if provisional {
        if let Some(stem) = path.strip_suffix(".mp3-or-m4a") {
            return (stem, Some(".m4a / .mp3"));
        }
        if let Some(stem) = path.strip_suffix(".audio") {
            return (stem, Some("source format"));
        }
    }
    (path, None)
}

fn output_label(kind: OutputKind) -> &'static str {
    match kind {
        OutputKind::File => "Audio file",
        OutputKind::Folder => "Folder",
        OutputKind::Zip => "ZIP archive",
    }
}

#[cfg(test)]
mod tests {
    use super::Summary;
    use audio_engine::{AudioFormat, AuthOptions, CollectionMode, OutputKind};
    use jacket_core::Review;

    #[test]
    fn a_playlists_common_album_does_not_replace_its_name_or_hide_track_albums() {
        let mut inspection = crate::example::album();
        inspection.suggested_mode = CollectionMode::Collection;
        inspection.title = "Evening rotation".into();
        let review = Review::new(inspection, AudioFormat::Mp3);
        let mut plan = review.plan(AuthOptions::default()).expect("playlist");
        for kind in [OutputKind::Folder, OutputKind::Zip] {
            plan.output_kind = kind;
            let preview = audio_engine::preview_export(&plan).expect("preview");
            let summary = Summary::new(&preview, &plan);
            assert_eq!(summary.title, "Evening rotation");
            assert!(summary
                .track_detail(&preview.tracks[0].metadata)
                .contains("Room to breathe"));
        }
        plan.mode = CollectionMode::Album;
        let preview = audio_engine::preview_export(&plan).expect("album preview");
        assert_eq!(Summary::new(&preview, &plan).title, "Room to breathe");
    }
}
