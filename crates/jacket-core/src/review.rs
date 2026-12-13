use crate::bulk_edit::{self, Change};
use crate::preferences;
use crate::{BulkEdits, BulkPreview, CompletionIdentity, Preferences, ReviewDraft};
use audio_engine::{
    ArtworkMode, AudioFormat, AuthOptions, CollectionMode, ExportPlan, Inspection, Metadata,
    OutputKind,
};
use std::collections::{BTreeMap, BTreeSet};

/// A review identifies playlist occurrences by position, never by source video ID.
#[derive(Clone, Debug)]
pub struct Review {
    pub inspection: Inspection,
    pub selected: BTreeSet<usize>,
    pub preferences: Preferences,
    session_id: String,
    revision: u64,
    bulk_undo: Vec<Change>,
    numbering_undo: Vec<NumberChange>,
    last_move: Option<TrackMove>,
}

#[derive(Clone, Copy, Debug)]
struct TrackMove {
    from: usize,
    to: usize,
}

impl TrackMove {
    fn index_after(self, index: usize) -> usize {
        if index == self.from {
            self.to
        } else if self.from < index && index <= self.to {
            index - 1
        } else if self.to <= index && index < self.from {
            index + 1
        } else {
            index
        }
    }
}

#[derive(Clone, Debug)]
struct NumberChange {
    index: usize,
    id: String,
    source_url: String,
    before: Option<u32>,
    after: Option<u32>,
}

impl Review {
    pub fn new(inspection: Inspection, format: AudioFormat) -> Self {
        Self::for_session(uuid::Uuid::new_v4(), inspection, format)
    }

    /// Keep the occurrence's identity when a lightweight selection is inspected.
    pub fn for_session(
        session: uuid::Uuid,
        mut inspection: Inspection,
        format: AudioFormat,
    ) -> Self {
        let preferences = Preferences::from_inspection(&inspection, format);
        if preferences.mode == CollectionMode::Album {
            fill_numbers(&mut inspection, false);
        }
        Self {
            selected: (0..inspection.tracks.len()).collect(),
            inspection,
            preferences,
            session_id: session.to_string(),
            revision: 1,
            bulk_undo: Vec::new(),
            numbering_undo: Vec::new(),
            last_move: None,
        }
    }

    /// Continue editing separately after removing the original selection.
    pub fn detach(&mut self) {
        self.session_id = uuid::Uuid::new_v4().to_string();
    }

    pub fn from_draft(draft: ReviewDraft) -> Result<Self, String> {
        draft.validate()?;
        Ok(Self {
            inspection: draft.inspection,
            selected: draft.selected.into_iter().collect(),
            preferences: draft.preferences,
            session_id: draft.session_id,
            revision: draft.revision,
            bulk_undo: Vec::new(),
            numbering_undo: Vec::new(),
            last_move: None,
        })
    }

    /// Recovery already contains the selected occurrences in their committed order.
    pub fn from_plan(plan: &ExportPlan) -> Self {
        Self {
            inspection: Inspection {
                title: plan.title.clone(),
                source_url: plan.source_url.clone(),
                suggested_mode: plan.mode,
                artwork_url: plan.shared_artwork_url.clone(),
                album_release_year: None,
                tracks: plan.tracks.clone(),
                warnings: Vec::new(),
            },
            selected: (0..plan.tracks.len()).collect(),
            preferences: Preferences::from_plan(plan),
            session_id: uuid::Uuid::new_v4().to_string(),
            revision: 1,
            bulk_undo: Vec::new(),
            numbering_undo: Vec::new(),
            last_move: None,
        }
    }

    pub fn draft(&self) -> ReviewDraft {
        ReviewDraft {
            schema_version: 1,
            session_id: self.session_id.clone(),
            revision: self.revision,
            url: self.inspection.source_url.clone(),
            inspection: self.inspection.clone(),
            selected: self.selected.iter().copied().collect(),
            preferences: self.preferences.clone(),
        }
    }

    pub fn identity(&self) -> CompletionIdentity {
        CompletionIdentity {
            session_id: self.session_id.clone(),
            revision: self.revision,
        }
    }

    /// Call after changing public preference fields as one committed edit.
    pub fn changed(&mut self) -> Result<(), String> {
        if self.revision >= 9_007_199_254_740_991 {
            return Err("This review has reached its revision limit. Start a new review.".into());
        }
        self.revision += 1;
        Ok(())
    }

    pub fn select(&mut self, index: usize, selected: bool) -> Result<(), String> {
        if index >= self.inspection.tracks.len() {
            return Err("This track is no longer in the review.".into());
        }
        if self.selected.contains(&index) != selected {
            self.changed()?;
            if selected {
                self.selected.insert(index);
            } else {
                self.selected.remove(&index);
            }
        }
        Ok(())
    }

    pub fn select_all(&mut self, selected: bool) -> Result<(), String> {
        self.changed()?;
        self.selected = if selected {
            (0..self.inspection.tracks.len()).collect()
        } else {
            BTreeSet::new()
        };
        Ok(())
    }

    /// Move an occurrence to its final zero-based position, carrying its selection
    /// and edit history with it even when multiple occurrences share a source.
    pub fn move_track(&mut self, from: usize, to: usize) -> Result<(), String> {
        if from.max(to) >= self.inspection.tracks.len() {
            return Err("Choose a position in the track list.".into());
        }
        if from != to {
            self.changed()?;
            let movement = TrackMove { from, to };
            self.reorder(movement);
            self.last_move = Some(movement);
        }
        Ok(())
    }

    pub fn can_undo_move(&self) -> bool {
        self.last_move.is_some()
    }

    pub fn undo_move(&mut self) -> Result<Option<usize>, String> {
        let Some(last) = self.last_move else {
            return Ok(None);
        };
        self.changed()?;
        self.reorder(TrackMove {
            from: last.to,
            to: last.from,
        });
        self.last_move = None;
        Ok(Some(last.from))
    }

    fn reorder(&mut self, movement: TrackMove) {
        let TrackMove { from, to } = movement;
        if from < to {
            self.inspection.tracks[from..=to].rotate_left(1);
        } else {
            self.inspection.tracks[to..=from].rotate_right(1);
        }
        self.selected = self
            .selected
            .iter()
            .map(|&index| movement.index_after(index))
            .collect();
        for change in &mut self.bulk_undo {
            change.index = movement.index_after(change.index);
        }
        for change in &mut self.numbering_undo {
            change.index = movement.index_after(change.index);
        }
    }

    pub fn edit_track(&mut self, index: usize, metadata: Metadata) -> Result<(), String> {
        validate_metadata(&metadata)?;
        let before = self
            .inspection
            .tracks
            .get(index)
            .ok_or("This track is no longer in the review.")?;
        if bulk_edit::same_metadata(&before.metadata, &metadata) {
            return Ok(());
        }
        let follows_song = self.inspection.tracks.len() == 1
            && self.preferences.mode == CollectionMode::Collection
            && self.preferences.title == preferences::song_title(before);
        self.changed()?;
        self.inspection.tracks[index].metadata = metadata;
        if follows_song {
            self.preferences.title = preferences::song_title(&self.inspection.tracks[index]);
        }
        Ok(())
    }

    pub fn set_mode(&mut self, mode: CollectionMode) -> Result<(), String> {
        if self.preferences.mode == mode {
            return Ok(());
        }
        self.changed()?;
        self.preferences.mode = mode;
        if mode == CollectionMode::Album {
            fill_numbers(&mut self.inspection, false);
        }
        Ok(())
    }

    pub fn update_album(
        &mut self,
        title: String,
        artist: String,
        year: Option<u32>,
    ) -> Result<(), String> {
        if year.is_some_and(|value| !(1000..=9999).contains(&value)) {
            return Err("Enter a year from 1000 to 9999, or leave it blank.".into());
        }
        let follows_album = self.inspection.suggested_mode == CollectionMode::Album
            && (self.preferences.title == self.preferences.album_title.trim()
                || self.preferences.title == self.inspection.title);
        self.changed()?;
        self.preferences.album_title = title;
        self.preferences.album_artist = artist;
        self.preferences.year = year;
        if follows_album {
            self.preferences.title = if self.preferences.album_title.trim().is_empty() {
                self.inspection.title.clone()
            } else {
                self.preferences.album_title.trim().into()
            };
        }
        Ok(())
    }

    /// A one-track source has one cover and one metadata presentation even when
    /// its source identified it as an album. Selection does not change intent.
    pub fn is_song(&self) -> bool {
        self.inspection.tracks.len() == 1
    }

    /// The provider image available when the review uses a shared cover.
    pub fn source_artwork_url(&self) -> Option<&str> {
        let first_track_cover = || {
            self.inspection
                .tracks
                .iter()
                .find_map(|track| track.artwork_url.as_deref())
        };
        self.preferences.shared_artwork.as_deref().or_else(|| {
            let inspection = self.inspection.artwork_url.as_deref();
            if self.is_song() {
                first_track_cover().or(inspection)
            } else {
                inspection.or_else(first_track_cover)
            }
        })
    }

    /// The tags used in the export, without changing the inspected or edited
    /// per-track values. Shared album values only override nonblank fields.
    pub fn effective_metadata(&self, index: usize) -> Option<Metadata> {
        let mut metadata = self.inspection.tracks.get(index)?.metadata.clone();
        self.apply_album_defaults(&mut metadata);
        Some(metadata)
    }

    fn apply_album_defaults(&self, metadata: &mut Metadata) {
        if self.preferences.mode != CollectionMode::Album {
            return;
        }
        let title = self.preferences.album_title.trim();
        if !title.is_empty() {
            title.clone_into(&mut metadata.album);
        }
        let artist = self.preferences.album_artist.trim();
        if !artist.is_empty() {
            artist.clone_into(&mut metadata.album_artist);
        }
        if let Some(year) = self.preferences.year {
            metadata.release_year = Some(year);
        }
    }

    pub fn plan(&self, auth: AuthOptions) -> Result<ExportPlan, String> {
        if self.preferences.title.trim().is_empty() {
            return Err("Enter a name for the export.".into());
        }
        if self.selected.is_empty() {
            return Err("Select at least one track to export.".into());
        }
        if self
            .selected
            .last()
            .is_some_and(|&index| index >= self.inspection.tracks.len())
        {
            return Err("Invalid track selection.".into());
        }
        if self.preferences.output_kind == OutputKind::File && self.selected.len() != 1 {
            return Err("Audio file output requires exactly one selected track.".into());
        }
        if self
            .preferences
            .year
            .is_some_and(|value| !(1000..=9999).contains(&value))
        {
            return Err("Enter a year from 1000 to 9999, or leave it blank.".into());
        }
        let mut tracks = Vec::with_capacity(self.selected.len());
        for &index in &self.selected {
            let mut track = self.inspection.tracks[index].clone();
            self.apply_album_defaults(&mut track.metadata);
            validate_metadata(&track.metadata)?;
            tracks.push(track);
        }
        // Older drafts used per-track artwork for a song. Resolve the same
        // single image as Shared so the simplified cover control, preview and
        // actual export agree without rewriting a saved draft on restoration.
        let artwork_mode =
            if self.is_song() && matches!(self.preferences.artwork_mode, ArtworkMode::PerTrack) {
                ArtworkMode::Shared
            } else {
                self.preferences.artwork_mode
            };
        let shared_artwork_url = self.source_artwork_url().map(str::to_owned);
        Ok(ExportPlan {
            title: self.preferences.title.clone(),
            source_url: self.inspection.source_url.clone(),
            mode: self.preferences.mode,
            format: self.preferences.format,
            artwork_mode,
            shared_artwork_url,
            shared_artwork_asset: self.preferences.shared_artwork_asset.clone(),
            shared_artwork_path: None,
            output_kind: self.preferences.output_kind,
            auth,
            tracks,
        })
    }

    pub fn preview_bulk(&self, edits: &BulkEdits) -> Result<BulkPreview, String> {
        bulk_edit::preview(&self.inspection.tracks, &self.selected, edits)
    }

    pub fn apply_bulk(&mut self, edits: &BulkEdits) -> Result<usize, String> {
        let preview = self.preview_bulk(edits)?;
        if preview.changed_count == 0 {
            return Ok(0);
        }
        self.changed()?;
        let before_song = self.inspection.tracks.first().map(preferences::song_title);
        let follows_song = self.inspection.tracks.len() == 1
            && self.preferences.mode == CollectionMode::Collection
            && before_song.as_ref() == Some(&self.preferences.title);
        self.bulk_undo.clear();
        for row in preview.rows.into_iter().filter(|row| row.changed) {
            let track = &mut self.inspection.tracks[row.index];
            self.bulk_undo.push(Change {
                index: row.index,
                id: track.id.clone(),
                source_url: track.source_url.clone(),
                before: row.before,
                after: row.after.clone(),
            });
            track.metadata = row.after;
        }
        if follows_song {
            self.preferences.title = preferences::song_title(&self.inspection.tracks[0]);
        }
        Ok(preview.changed_count)
    }

    pub fn can_undo_bulk(&self) -> bool {
        !self.bulk_undo.is_empty()
    }

    pub fn undo_bulk(&mut self) -> Result<bool, String> {
        if self.bulk_undo.is_empty() {
            return Ok(false);
        }
        self.changed()?;
        let follows_song = self.inspection.tracks.len() == 1
            && self.preferences.mode == CollectionMode::Collection
            && self.preferences.title == preferences::song_title(&self.inspection.tracks[0]);
        let reverted = bulk_edit::undo(&mut self.inspection.tracks, &self.bulk_undo);
        self.bulk_undo.clear();
        if follows_song {
            self.preferences.title = preferences::song_title(&self.inspection.tracks[0]);
        }
        Ok(reverted)
    }

    pub fn number_album_tracks(&mut self) -> Result<(), String> {
        self.changed()?;
        let before = self
            .inspection
            .tracks
            .iter()
            .map(|track| track.metadata.track_number)
            .collect::<Vec<_>>();
        fill_numbers(&mut self.inspection, true);
        let changes: Vec<_> = self
            .inspection
            .tracks
            .iter()
            .enumerate()
            .filter(|(index, track)| before[*index] != track.metadata.track_number)
            .map(|(index, track)| NumberChange {
                index,
                id: track.id.clone(),
                source_url: track.source_url.clone(),
                before: before[index],
                after: track.metadata.track_number,
            })
            .collect();
        if !changes.is_empty() {
            self.numbering_undo = changes;
        }
        Ok(())
    }

    pub fn can_undo_numbering(&self) -> bool {
        !self.numbering_undo.is_empty()
    }

    pub fn undo_numbering(&mut self) -> Result<bool, String> {
        if self.numbering_undo.is_empty() {
            return Ok(false);
        }
        self.changed()?;
        let mut reverted = false;
        for change in self.numbering_undo.drain(..) {
            if let Some(track) = self.inspection.tracks.get_mut(change.index) {
                if track.id == change.id
                    && track.source_url == change.source_url
                    && track.metadata.track_number == change.after
                {
                    track.metadata.track_number = change.before;
                    reverted = true;
                }
            }
        }
        Ok(reverted)
    }
}

fn fill_numbers(inspection: &mut Inspection, replace: bool) {
    let mut next_by_disc = BTreeMap::<u32, u32>::new();
    for track in &mut inspection.tracks {
        let next = next_by_disc
            .entry(track.metadata.disc_number.unwrap_or(1))
            .or_default();
        *next += 1;
        if replace || track.metadata.track_number.is_none() {
            track.metadata.track_number = Some(*next);
        }
    }
}

fn validate_metadata(metadata: &Metadata) -> Result<(), String> {
    if metadata.title.trim().is_empty() {
        return Err("Enter a title for each selected track.".into());
    }
    if metadata
        .release_year
        .is_some_and(|value| !(1000..=9999).contains(&value))
    {
        return Err("Enter a year from 1000 to 9999, or leave it blank.".into());
    }
    if metadata.track_number == Some(0) || metadata.disc_number == Some(0) {
        return Err("Track and disc numbers must be positive.".into());
    }
    if [
        &metadata.title,
        &metadata.artist,
        &metadata.album,
        &metadata.album_artist,
    ]
    .iter()
    .any(|value| value.len() > 16_384)
    {
        return Err("A metadata field is too long.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
