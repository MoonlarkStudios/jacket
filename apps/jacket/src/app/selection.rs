//! Ordered download occurrences. The editor and the selection share a review
//! session. Plans, authentication and filesystem checks are always transient.
use super::destination_dialog::{self, Selection as DialogSelection};
use super::{persistence, App, Message, Panel};
use audio_engine::ExportPlan;
use iced::{widget::operation, Task};
use jacket_core::{CompletionIdentity, ReviewDraft, SourceIntent, SourceLink};
use jacket_desktop::catalog::SearchKind;
use jacket_desktop::youtube_music::{SearchItem, Song};
use jacket_desktop::{DownloadDestination, Job, SelectedDownload, SelectionResult};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

mod drafts;
mod preparation;
mod storage;

pub(super) use storage::{restore, Restored};

#[cfg(test)]
mod tests;

const MAX_PICKS: usize = 100;

#[derive(Clone, Serialize, Deserialize)]
pub enum Source {
    Song(Song),
    Album {
        id: String,
        title: String,
        artist: String,
        artwork: Option<String>,
    },
    Link(String),
}

impl Source {
    pub fn title(&self) -> &str {
        match self {
            Self::Song(song) => &song.title,
            Self::Album { title, .. } => title,
            Self::Link(url) => url,
        }
    }

    fn artwork(&self) -> Option<&str> {
        match self {
            Self::Song(song) => song.artwork_url.as_deref(),
            Self::Album { artwork, .. } => artwork.as_deref(),
            Self::Link(_) => None,
        }
    }

    fn matches(&self, kind: SearchKind, key: &str) -> bool {
        match self {
            Self::Song(song) => kind == SearchKind::Songs && song.id == key,
            Self::Album { id, .. } => kind == SearchKind::Albums && id == key,
            Self::Link(_) => false,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Pick {
    pub id: String,
    pub source: Source,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    draft: Option<Arc<ReviewDraft>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    once: Option<PathBuf>,
}

impl Pick {
    fn new(source: Source) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            source,
            draft: None,
            once: None,
        }
    }
}

fn links(input: &str, available: usize) -> Result<Vec<Pick>, String> {
    let mut picks = Vec::new();
    for (index, value) in input.split_whitespace().enumerate() {
        if index >= available {
            return Err(format!(
                "Room for {available} more items. Paste fewer links."
            ));
        }
        let link = SourceLink::parse(value).map_err(|_| {
            format!(
                "Link {} isn’t a supported YouTube link. Nothing was added.",
                index + 1
            )
        })?;
        picks.push(Pick::new(Source::Link(
            link.target(SourceIntent::Song).into(),
        )));
    }
    if picks.is_empty() {
        return Err("Copy one or more YouTube links first.".into());
    }
    Ok(picks)
}

#[derive(Clone)]
pub enum SelectionAction {
    Toggle(SearchKind, String),
    Paste,
    Pasted(String),
    Open,
    Remove(String),
    UndoRemoval,
    DismissRemoval,
    Retry(String),
    Edit(String),
    ToggleCurrent,
    KeepAndEdit,
    Choose(String),
    Chosen(String, Result<Option<PathBuf>, String>),
    Scanned(u64, Result<usize, String>),
    Queue,
    Queued(Result<Vec<SelectionResult>, String>),
    Saved(Result<(), String>),
    SaveAgain,
}

pub struct Prepared {
    pub identity: CompletionIdentity,
    pub plan: ExportPlan,
    pub checking: bool,
    pub kept: Option<usize>,
    pub destination: Result<Option<DownloadDestination>, String>,
}

impl Prepared {
    fn ready_destination(&self) -> Option<&DownloadDestination> {
        if self.checking {
            return None;
        }
        self.destination.as_ref().ok()?.as_ref()
    }
}

// Only an explicit removal is reversible. Jobs that consumed a pick own it.
struct Removal {
    index: usize,
    pick: Pick,
    detached_session: Option<String>,
}

#[derive(Default)]
pub struct Selection {
    pub items: Vec<Pick>,
    pub prepared: HashMap<String, Result<Prepared, String>>,
    active: Option<(String, Source)>,
    removed: Option<Removal>,
    scan: Option<(u64, String)>,
    generation: u64,
    pub pending_edit: Option<String>,
    pub sidebar: bool,
    pub wide: bool,
    pub error: Option<String>,
    pub save_error: Option<String>,
    pub saving: bool,
    preserve_original: bool,
    dirty: bool,
    job: Option<(Option<String>, Job)>,
}

impl Selection {
    pub fn in_sidebar(&self) -> bool {
        self.sidebar && self.wide && !self.items.is_empty()
    }

    pub fn contains(&self, kind: SearchKind, id: &str) -> bool {
        self.items.iter().any(|pick| pick.source.matches(kind, id))
    }

    pub fn artwork(&self, pick: &Pick) -> Option<String> {
        match self
            .prepared
            .get(&pick.id)
            .and_then(|entry| entry.as_ref().ok())
        {
            Some(item) => crate::artwork::download_cover(&item.plan),
            None => pick.source.artwork().map(str::to_owned),
        }
    }

    pub fn looking_up(&self) -> bool {
        self.job.is_some()
    }

    // Count and submit the same occurrences in selection order.
    fn ready_items(&self) -> impl Iterator<Item = (&Prepared, &DownloadDestination)> {
        self.items.iter().filter_map(|pick| {
            let item = self.prepared.get(&pick.id)?.as_ref().ok()?;
            Some((item, item.ready_destination()?))
        })
    }

    pub fn ready(&self) -> usize {
        self.ready_items().count()
    }

    pub fn queue_label(&self) -> String {
        let (items, tracks) = self
            .ready_items()
            .fold((0, 0), |(items, tracks), (item, _)| {
                (items + 1, tracks + item.plan.tracks.len())
            });
        if items == 0 {
            return "Queue selection".into();
        }
        let ready = if items < self.items.len() {
            "ready "
        } else {
            ""
        };
        let unit = if items == 1 { "item" } else { "items" };
        let track = if tracks == 1 { "track" } else { "tracks" };
        format!("Queue {items} {ready}{unit} · {tracks} {track}")
    }

    pub fn pending(&self) -> usize {
        self.items.len().saturating_sub(self.prepared.len())
            + self
                .prepared
                .values()
                .flatten()
                .filter(|item| item.checking)
                .count()
    }

    pub fn removed_title(&self) -> Option<&str> {
        let pick = &self.removed.as_ref()?.pick;
        let Some(draft) = &pick.draft else {
            return Some(match &pick.source {
                Source::Link(_) => "a link",
                source => source.title(),
            });
        };
        if let (audio_engine::OutputKind::File, [index]) =
            (draft.preferences.output_kind, draft.selected.as_slice())
        {
            if let Some(track) = draft.inspection.tracks.get(*index) {
                return Some(&track.metadata.title);
            }
        }
        Some(&draft.preferences.title)
    }

    pub(super) fn dismiss_removal(&mut self) {
        self.removed = None;
    }

    fn remove(&mut self, id: &str) -> Option<(usize, Pick)> {
        let index = self.items.iter().position(|pick| pick.id == id)?;
        if let Some((active, job)) = self
            .job
            .as_mut()
            .filter(|(active, _)| active.as_deref() == Some(id))
        {
            *active = None;
            job.cancel();
        }
        let pick = self.items.remove(index);
        if self.pending_edit.as_deref() == Some(id) {
            self.pending_edit = None;
            self.error = None;
        }
        if self.items.is_empty() {
            self.sidebar = false;
        }
        self.prepared.remove(id);
        if self.scan.as_ref().is_some_and(|(_, key)| key == id) {
            self.scan = None;
        }
        Some((index, pick))
    }

    pub(super) fn leave(&mut self) {
        self.sidebar = false;
        if let Some((active, job)) = &mut self.job {
            *active = None;
            job.cancel();
        }
        self.prepared.clear();
        self.scan = None;
        self.pending_edit = None;
        self.error = None;
    }
}

impl App {
    fn showing_selection(&self) -> bool {
        self.panel == Panel::Selection || self.selection.in_sidebar()
    }

    fn added_pick(&mut self) -> Task<Message> {
        self.selection.dismiss_removal();
        if self.selection.wide {
            self.selection.sidebar = true;
        }
        self.capture_selected();
        self.tick_selection();
        self.save_picks()
    }

    pub(super) fn save_picks(&mut self) -> Task<Message> {
        self.capture_selected();
        let Some(desktop) = self.desktop.clone().filter(|_| !self.example) else {
            return Task::none();
        };
        // Serialize writes, coalescing rapid toggles into the newest snapshot.
        if self.selection.saving {
            self.selection.dirty = true;
            return Task::none();
        }
        self.selection.saving = true;
        let snapshot = self.selection.snapshot();
        persistence::background(
            move || snapshot.save(&desktop),
            |result| Message::Selection(SelectionAction::Saved(result)),
        )
    }

    pub(super) fn catalog_source(&self, kind: SearchKind, key: &str) -> Option<Source> {
        if let Some(page) = self
            .catalog
            .album()
            .filter(|page| kind == SearchKind::Albums && page.id == key)
        {
            let album = &page.inspection;
            return Some(Source::Album {
                id: key.into(),
                title: album.title.clone(),
                artist: album
                    .tracks
                    .first()
                    .map(|track| track.metadata.artist.clone())
                    .unwrap_or_default(),
                artwork: album.artwork_url.clone(),
            });
        }
        match self.catalog.result(kind, key)? {
            SearchItem::Album(album) => Some(Source::Album {
                id: album.id,
                title: album.title,
                artist: album.artist,
                artwork: album.artwork_url,
            }),
            SearchItem::Song(song) => Some(Source::Song(song)),
            SearchItem::Artist(_) => None,
        }
    }

    pub fn can_queue_selection(&self) -> bool {
        !self.busy()
            && self.showing_selection()
            && !self.example
            && self.desktop.is_some()
            && !self.selection.saving
            && self.selection.save_error.is_none()
            && self.selection.ready() > 0
    }

    fn ready_entries(&self) -> Vec<SelectedDownload> {
        self.selection
            .ready_items()
            .map(|(prepared, destination)| SelectedDownload {
                identity: prepared.identity.clone(),
                plan: ExportPlan {
                    auth: self.auth.clone(),
                    ..prepared.plan.clone()
                },
                destination: destination.clone(),
            })
            .collect()
    }

    fn queue_selection(&mut self) -> Task<Message> {
        let Some(desktop) = self.desktop.clone().filter(|_| self.can_queue_selection()) else {
            return Task::none();
        };
        let entries = self.ready_entries();
        self.dialog_open = true;
        self.selection.error = None;
        persistence::background(
            move || desktop.queue_selection(entries),
            |result| Message::Selection(SelectionAction::Queued(result)),
        )
    }

    fn selection_queued(&mut self, results: Result<Vec<SelectionResult>, String>) -> Task<Message> {
        self.dialog_open = false;
        let mut submitted = Vec::new();
        let mut navigation = Task::none();
        match results {
            Ok(results) => {
                for entry in results {
                    match entry.result {
                        Ok(item) => {
                            submitted.push(item.recipe.job_id.clone());
                            self.downloads.insert(item);
                            self.consume_pick(&entry.identity);
                            if self
                                .review
                                .as_ref()
                                .is_some_and(|review| review.identity() == entry.identity)
                            {
                                navigation = self.finish_editor();
                            }
                        }
                        Err(error) => {
                            self.selection
                                .prepared
                                .insert(entry.identity.session_id, Err(error));
                        }
                    }
                }
            }
            Err(error) => self.selection.error = Some(error),
        }
        let count = submitted.len();
        let save = if count > 0 {
            self.downloads.announce_submission(submitted);
            self.save_picks()
        } else {
            Task::none()
        };
        let save = Task::batch([save, navigation]);
        if self.close_after_job {
            return Task::batch([save, self.close()]);
        }
        if count == 0 {
            return save;
        }
        if self.selection.items.is_empty() {
            return Task::batch([save, self.close_selection()]);
        }
        self.selection.error = Some(format!(
            "Queued {count}. The remaining items need attention."
        ));
        save
    }

    fn set_selection_folder(&mut self, id: &str, folder: PathBuf) -> Task<Message> {
        let Some(pick) = self.selection.items.iter_mut().find(|pick| pick.id == id) else {
            return Task::none();
        };
        pick.once = Some(folder.clone());
        if self
            .review
            .as_ref()
            .is_some_and(|review| review.identity().session_id == id)
        {
            self.destination.once = Some(folder);
            self.invalidate_album_scan();
        }
        if self
            .selection
            .scan
            .as_ref()
            .is_some_and(|(_, key)| key == id)
        {
            self.selection.scan = None;
        }
        self.plan_pick(id);
        self.selection.error = None;
        self.save_picks()
    }

    pub(super) fn close_selection(&mut self) -> Task<Message> {
        self.selection.leave();
        self.panel = Panel::Workspace;
        let focus = if !self.selection.items.is_empty() {
            "review-selection"
        } else if self.catalog.album().is_some() {
            "review-select-all"
        } else if self.catalog.artist().is_some() {
            "artist-back"
        } else {
            "album-search"
        };
        Task::batch([self.restore_discovery_scroll(), operation::focus(focus)])
    }

    pub(super) fn update_selection(&mut self, action: SelectionAction) -> Task<Message> {
        use SelectionAction as Action;
        match action {
            Action::Saved(result) => {
                self.selection.saving = false;
                self.selection.save_error = result.err();
                if self.selection.save_error.is_none() {
                    self.selection.preserve_original = false;
                }
                if self.selection.items.is_empty() && self.selection.save_error.is_some() {
                    self.catalog.error = Some("Couldn’t update your saved selection. Previous picks may return after restarting.".into());
                }
                if std::mem::take(&mut self.selection.dirty) {
                    return self.save_picks();
                }
            }
            Action::Queued(result) => return self.selection_queued(result),
            Action::Scanned(token, result) => {
                if self
                    .selection
                    .scan
                    .as_ref()
                    .is_some_and(|(request, _)| *request == token)
                {
                    if let Some((_, id)) = self.selection.scan.take() {
                        if let Some(Ok(item)) = self.selection.prepared.get_mut(&id) {
                            item.checking = false;
                            match result {
                                Ok(kept) => item.kept = Some(kept),
                                Err(error) => item.destination = Err(error),
                            }
                        }
                    }
                    return self.scan_selection();
                }
            }
            Action::Chosen(id, result) => {
                self.dialog_open = false;
                if self.close_after_job {
                    return self.close();
                }
                if self.showing_selection() {
                    match result {
                        Ok(Some(path)) => return self.set_selection_folder(&id, path),
                        Ok(None) => (),
                        Err(error) => self.selection.error = Some(error),
                    }
                    return operation::focus(format!("folder-{id}"));
                }
            }
            _ if self.busy() || self.downloads.is_open() || self.catalog.confirm_replace => {
                return Task::none()
            }
            Action::SaveAgain => return self.save_picks(),
            Action::UndoRemoval if matches!(self.panel, Panel::Workspace | Panel::Selection) => {
                return self.undo_removal();
            }
            Action::DismissRemoval => self.selection.dismiss_removal(),
            Action::KeepAndEdit => {
                if let Some(id) = self.selection.pending_edit.take() {
                    self.selection.error = None;
                    let keep = if self.current_selected() {
                        Task::none()
                    } else {
                        self.toggle_current()
                    };
                    return Task::batch([keep, self.edit_pick(&id)]);
                }
            }
            Action::ToggleCurrent if self.panel == Panel::Workspace => {
                self.selection.pending_edit = None;
                self.selection.error = None;
                return self.toggle_current();
            }
            Action::Toggle(kind, key) if self.panel == Panel::Workspace => {
                self.catalog.dismiss_song_menu();
                if self
                    .active_source()
                    .is_some_and(|source| source.matches(kind, &key))
                {
                    return self.toggle_current();
                }
                if let Some(item) = self
                    .selection
                    .items
                    .iter()
                    .find(|pick| pick.source.matches(kind, &key))
                {
                    let id = item.id.clone();
                    self.catalog.error = None;
                    return self.remove_pick(&id);
                } else if self.selection.items.len() >= MAX_PICKS {
                    self.catalog.error =
                        Some(format!("Review your {MAX_PICKS} picks before adding more."));
                    return Task::none();
                } else if let Some(source) = self.catalog_source(kind, &key) {
                    self.selection.items.push(Pick::new(source));
                    self.catalog.error = None;
                    return self.added_pick();
                } else {
                    return Task::none();
                }
            }
            Action::Paste if matches!(self.panel, Panel::Selection | Panel::Workspace) => {
                return iced::clipboard::read()
                    .map(|links| Message::Selection(Action::Pasted(links.unwrap_or_default())));
            }
            Action::Pasted(input) if matches!(self.panel, Panel::Selection | Panel::Workspace) => {
                match links(&input, MAX_PICKS - self.selection.items.len()) {
                    Ok(batch) => {
                        self.catalog.error = None;
                        self.selection.error = None;
                        self.selection.dismiss_removal();
                        self.selection.items.extend(batch);
                        let save = self.save_picks();
                        if self.panel == Panel::Workspace && !self.selection.in_sidebar() {
                            return Task::batch([save, self.update_selection(Action::Open)]);
                        }
                        return save;
                    }
                    Err(error) if self.showing_selection() => self.selection.error = Some(error),
                    Err(error) => self.catalog.error = Some(error),
                }
            }
            Action::Open if self.panel == Panel::Workspace && !self.selection.items.is_empty() => {
                self.catalog.dismiss_song_menu();
                if self.selection.in_sidebar() {
                    return self.close_selection();
                }
                self.capture_selected();
                if self.selection.wide {
                    self.selection.sidebar = true;
                } else {
                    self.panel = Panel::Selection;
                }
                self.tick_selection();
                return operation::focus("selection-back");
            }
            _ if !self.showing_selection()
                || !matches!(self.panel, Panel::Selection | Panel::Workspace) => {}
            Action::Remove(id) => return self.remove_pick(&id),
            Action::Retry(id) => {
                self.selection.error = None;
                self.selection.prepared.remove(&id);
            }
            Action::Edit(id) => return self.edit_pick(&id),
            Action::Choose(id) => {
                let Some(pick) = self.selection.items.iter().find(|pick| pick.id == id) else {
                    return Task::none();
                };
                self.dialog_open = true;
                let start = pick.once.clone().or_else(|| self.folders.downloads.clone());
                return Task::perform(
                    destination_dialog::pick(
                        "Choose a folder for this download",
                        start,
                        DialogSelection::Folder,
                    ),
                    move |result| Message::Selection(Action::Chosen(id.clone(), result)),
                );
            }
            Action::Queue => return self.queue_selection(),
            _ => (),
        }
        Task::none()
    }
}
