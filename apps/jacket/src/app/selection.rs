//! Collect source references while browsing. Review plans are transient and never
//! replace the user's separate, editable review.
use super::destination::{organized_output, output_name};
use super::destination_dialog::{self, Selection as DialogSelection};
use super::{persistence, App, DefaultLocation, DownloadAction, Message, Panel};
use audio_engine::{CollectionMode, ExportPlan, Inspection, OutputKind};
use iced::{widget::operation, Task};
use jacket_core::{Review, SourceIntent, SourceLink};
use jacket_desktop::catalog::SearchKind;
use jacket_desktop::youtube_music::{SearchItem, Song};
use jacket_desktop::{
    CatalogEvent, Desktop, Download, DownloadDestination, Event, Job, SelectedDownload,
    SelectionResult,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

#[cfg(test)]
mod tests;

const FILE: &str = "selection.json";
const MAX_BYTES: u64 = 4 * 1024 * 1024;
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
}

impl Pick {
    fn new(source: Source) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            source,
        }
    }
}

// The queue owns admitted picks even if Jacket stopped before the tray was saved.
pub(super) fn restore(desktop: &Desktop, downloads: &[Download]) -> Result<Vec<Pick>, String> {
    let mut picks: Vec<Pick> =
        persistence::read_preferences(desktop, FILE, MAX_BYTES, "saved selections")?
            .unwrap_or_default();
    let mut ids = HashSet::new();
    if picks.len() > MAX_PICKS
        || picks.iter().any(|pick| {
            uuid::Uuid::parse_str(&pick.id).is_err()
                || !ids.insert(&pick.id)
                || matches!(&pick.source, Source::Link(url) if SourceLink::parse(url).is_err())
        })
    {
        return Err("Couldn’t restore your selection.".into());
    }
    let queued: HashSet<_> = downloads
        .iter()
        .filter_map(|item| item.recipe.selection_id.as_deref())
        .collect();
    let before = picks.len();
    picks.retain(|pick| !queued.contains(pick.id.as_str()));
    if picks.len() != before {
        save(desktop, &picks)?;
    }
    Ok(picks)
}

fn save(desktop: &Desktop, picks: &[Pick]) -> Result<(), String> {
    if serde_json::to_vec(picks)
        .map_err(|error| error.to_string())?
        .len() as u64
        > MAX_BYTES
    {
        return Err("Your selection is too large to save. Remove some items and try again.".into());
    }
    persistence::write_preferences(desktop, FILE, &picks)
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
    Retry(String),
    Expand(String),
    Choose,
    Chosen(Result<Option<PathBuf>, String>),
    Reset,
    Queue,
    Queued(Result<Vec<SelectionResult>, String>),
    Saved(Result<(), String>),
    SaveAgain,
}

pub struct Prepared {
    pub plan: ExportPlan,
    pub destination: Result<Option<DownloadDestination>, String>,
}

#[derive(Default)]
pub struct Selection {
    pub items: Vec<Pick>,
    pub prepared: HashMap<String, Result<Prepared, String>>,
    pub folder: Option<PathBuf>,
    pub expanded: Option<String>,
    pub error: Option<String>,
    pub save_error: Option<String>,
    pub saving: bool,
    dirty: bool,
    job: Option<(String, Job)>,
}

impl Selection {
    pub fn contains(&self, kind: SearchKind, id: &str) -> bool {
        self.items.iter().any(|pick| pick.source.matches(kind, id))
    }

    pub fn artwork<'a>(&'a self, pick: &'a Pick) -> Option<&'a str> {
        self.prepared
            .get(&pick.id)
            .and_then(|result| result.as_ref().ok())
            .and_then(|item| item.plan.shared_artwork_url.as_deref())
            .or_else(|| pick.source.artwork())
    }

    pub fn looking_up(&self) -> bool {
        self.job.is_some()
    }

    pub fn ready(&self) -> usize {
        self.prepared
            .values()
            .filter(|result| {
                result
                    .as_ref()
                    .is_ok_and(|entry| matches!(entry.destination, Ok(Some(_))))
            })
            .count()
    }

    pub fn missing_folder(&self) -> bool {
        self.prepared.values().any(|result| {
            result
                .as_ref()
                .is_ok_and(|entry| matches!(entry.destination, Ok(None)))
        })
    }

    pub fn pending(&self) -> usize {
        self.items.len().saturating_sub(self.prepared.len())
    }

    fn remove(&mut self, id: &str) {
        if let Some((_, job)) = self.job.as_ref().filter(|(active, _)| active == id) {
            job.cancel();
        }
        self.items.retain(|pick| pick.id != id);
        self.prepared.remove(id);
        if self.expanded.as_deref() == Some(id) {
            self.expanded = None;
        }
    }

    pub(super) fn leave(&mut self) {
        if let Some((_, job)) = &self.job {
            job.cancel();
        }
        self.prepared.clear();
        self.expanded = None;
        self.folder = None;
        self.error = None;
    }
}

enum Lookup {
    Ready(Inspection),
    Pending(Job),
}

impl App {
    fn save_picks(&mut self) -> Task<Message> {
        let Some(desktop) = self.desktop.clone().filter(|_| !self.example) else {
            return Task::none();
        };
        // Serialize writes, coalescing rapid toggles into the newest snapshot.
        if self.selection.saving {
            self.selection.dirty = true;
            return Task::none();
        }
        self.selection.saving = true;
        let picks = self.selection.items.clone();
        persistence::background(
            move || save(&desktop, &picks),
            |result| Message::Selection(SelectionAction::Saved(result)),
        )
    }

    fn catalog_source(&self, kind: SearchKind, key: &str) -> Option<Source> {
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

    fn selection_destination(
        &self,
        plan: &ExportPlan,
    ) -> Result<Option<DownloadDestination>, String> {
        let organized = plan.output_kind == OutputKind::File
            || (plan.output_kind == OutputKind::Folder && plan.mode == CollectionMode::Album);
        if let Some(library) = self
            .defaults
            .active_library()
            .filter(|_| organized && self.selection.folder.is_none())
        {
            return organized_output(library, plan)
                .map(DownloadDestination::Organized)
                .map(Some);
        }
        let folder = self
            .selection
            .folder
            .as_ref()
            .or(match &self.defaults.location {
                DefaultLocation::Downloads => self.folders.downloads.as_ref(),
                DefaultLocation::Folder(path) => Some(path),
                DefaultLocation::Ask => None,
            });
        Ok(folder.map(|folder| {
            DownloadDestination::Picked(folder.join(output_name(plan.output_kind, &plan.title)))
        }))
    }

    fn prepare_pick(&mut self, id: String, inspection: Result<Inspection, String>) {
        let result = inspection.and_then(|inspection| {
            let review = Review::new(inspection, self.defaults.format.into());
            let plan = review.plan(self.auth.clone())?;
            let destination = self.selection_destination(&plan);
            Ok(Prepared { plan, destination })
        });
        self.selection.prepared.insert(id, result);
    }

    fn lookup_pick(&self, source: &Source) -> Result<Lookup, String> {
        let desktop = || self.desktop.as_ref().ok_or("Music lookup is unavailable.");
        match source {
            Source::Song(song) if !song.needs_details() => song.inspection().map(Lookup::Ready),
            Source::Song(song) => desktop()?
                .open_youtube_music_song(song.clone())
                .map(Lookup::Pending),
            Source::Album { id, .. } => {
                if let Some(album) = self.catalog.album().filter(|album| &album.id == id) {
                    return Ok(Lookup::Ready(album.inspection.clone()));
                }
                desktop()?
                    .open_youtube_music_album(id.clone())
                    .map(Lookup::Pending)
            }
            Source::Link(url) => desktop()?
                .inspect(url.clone(), self.auth.clone())
                .map(Lookup::Pending),
        }
    }

    /// A lookup only runs while the selection is open. Drain cancelled workers
    /// before reusing the catalog or inspection service.
    pub(super) fn tick_selection(&mut self) {
        if let Some((_, job)) = &mut self.selection.job {
            for _ in 0..64 {
                let inspection = match job.poll() {
                    None => return,
                    Some(Event::Track(_)) => continue,
                    Some(Event::Catalog(CatalogEvent::Album(page))) => Ok(page.inspection),
                    Some(Event::Catalog(CatalogEvent::Song(song))) => Ok(*song),
                    Some(Event::Inspected(inspection)) => Ok(inspection),
                    Some(Event::Failed(error)) if error.trim_end().ends_with(':') => {
                        Err("Couldn’t load this link. Check the source or retry.".into())
                    }
                    Some(Event::Failed(error)) => Err(error),
                    Some(_) => Err("Unexpected result while looking up music.".into()),
                };
                let (id, _) = self.selection.job.take().expect("active lookup");
                if self.panel == Panel::Selection
                    && self.selection.items.iter().any(|pick| pick.id == id)
                {
                    self.prepare_pick(id, inspection);
                }
                break;
            }
        }
        if self.panel != Panel::Selection || self.selection.job.is_some() || self.close_after_job {
            return;
        }
        while let Some(pick) = self
            .selection
            .items
            .iter()
            .find(|pick| !self.selection.prepared.contains_key(&pick.id))
        {
            let id = pick.id.clone();
            match self.lookup_pick(&pick.source) {
                Ok(Lookup::Pending(job)) => {
                    self.selection.job = Some((id, job));
                    return;
                }
                Ok(Lookup::Ready(inspection)) => self.prepare_pick(id, Ok(inspection)),
                Err(error) => self.prepare_pick(id, Err(error)),
            }
        }
    }

    pub fn can_queue_selection(&self) -> bool {
        !self.busy()
            && !self.example
            && self.desktop.is_some()
            && !self.selection.saving
            && self.selection.save_error.is_none()
            && self.selection.pending() == 0
            && !self.selection.missing_folder()
            && self.selection.ready() > 0
    }

    fn queue_selection(&mut self) -> Task<Message> {
        let Some(desktop) = self.desktop.clone().filter(|_| self.can_queue_selection()) else {
            return Task::none();
        };
        let entries = self
            .selection
            .items
            .iter()
            .filter_map(|pick| {
                let prepared = self.selection.prepared.get(&pick.id)?.as_ref().ok()?;
                let destination = prepared.destination.as_ref().ok()?.as_ref()?;
                Some(SelectedDownload {
                    id: pick.id.clone(),
                    plan: prepared.plan.clone(),
                    destination: destination.clone(),
                })
            })
            .collect();
        self.dialog_open = true;
        self.selection.error = None;
        persistence::background(
            move || desktop.queue_selection(entries),
            |result| Message::Selection(SelectionAction::Queued(result)),
        )
    }

    fn selection_queued(&mut self, results: Result<Vec<SelectionResult>, String>) -> Task<Message> {
        self.dialog_open = false;
        let mut count = 0;
        match results {
            Ok(results) => {
                for entry in results {
                    match entry.result {
                        Ok(item) => {
                            self.downloads.insert(item);
                            self.selection.remove(&entry.id);
                            count += 1;
                        }
                        Err(error) => {
                            self.selection.prepared.insert(entry.id, Err(error));
                        }
                    }
                }
            }
            Err(error) => self.selection.error = Some(error),
        }
        let save = if count > 0 {
            self.save_picks()
        } else {
            Task::none()
        };
        if self.close_after_job {
            return Task::batch([save, self.close()]);
        }
        if self.panel != Panel::Selection || count == 0 {
            return save;
        }
        if self.selection.items.is_empty() {
            self.selection.leave();
            self.panel = Panel::Workspace;
            return Task::batch([save, self.update_downloads(DownloadAction::Toggle)]);
        }
        self.selection.error = Some(format!(
            "Queued {count}. The remaining items need attention."
        ));
        save
    }

    fn set_selection_folder(&mut self, folder: Option<PathBuf>) {
        self.selection.folder = folder;
        let mut prepared = std::mem::take(&mut self.selection.prepared);
        for entry in prepared.values_mut().flatten() {
            entry.destination = self.selection_destination(&entry.plan);
        }
        self.selection.prepared = prepared;
        self.selection.error = None;
    }

    pub(super) fn close_selection(&mut self) -> Task<Message> {
        self.selection.leave();
        self.panel = Panel::Workspace;
        let focus = if !self.selection.items.is_empty() {
            "review-selection"
        } else if self.catalog.album().is_some() {
            "review-album"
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
                if self.selection.items.is_empty() && self.selection.save_error.is_some() {
                    self.catalog.error = Some("Couldn’t update your saved selection. Previous picks may return after restarting.".into());
                }
                if std::mem::take(&mut self.selection.dirty) {
                    return self.save_picks();
                }
            }
            Action::Queued(result) => return self.selection_queued(result),
            Action::Chosen(result) => {
                self.dialog_open = false;
                if self.close_after_job {
                    return self.close();
                }
                if self.panel == Panel::Selection {
                    match result {
                        Ok(Some(path)) => self.set_selection_folder(Some(path)),
                        Ok(None) => (),
                        Err(error) => self.selection.error = Some(error),
                    }
                    return operation::focus("selection-folder");
                }
            }
            _ if self.busy()
                || !self.catalog.visible
                || self.downloads.is_open()
                || self.catalog.confirm_replace =>
            {
                return Task::none()
            }
            Action::SaveAgain => return self.save_picks(),
            Action::Toggle(kind, key) if self.panel == Panel::Workspace => {
                self.catalog.dismiss_song_menu();
                if let Some(item) = self
                    .selection
                    .items
                    .iter()
                    .find(|pick| pick.source.matches(kind, &key))
                {
                    let id = item.id.clone();
                    self.selection.remove(&id);
                } else if self.selection.items.len() >= MAX_PICKS {
                    self.catalog.error =
                        Some(format!("Review your {MAX_PICKS} picks before adding more."));
                    return Task::none();
                } else if let Some(source) = self.catalog_source(kind, &key) {
                    self.selection.items.push(Pick::new(source));
                } else {
                    return Task::none();
                }
                self.catalog.error = None;
                return self.save_picks();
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
                        self.selection.items.extend(batch);
                        let save = self.save_picks();
                        if self.panel == Panel::Workspace {
                            return Task::batch([save, self.update_selection(Action::Open)]);
                        }
                        return save;
                    }
                    Err(error) if self.panel == Panel::Selection => {
                        self.selection.error = Some(error)
                    }
                    Err(error) => self.catalog.error = Some(error),
                }
            }
            Action::Open if self.panel == Panel::Workspace && !self.selection.items.is_empty() => {
                self.catalog.dismiss_song_menu();
                self.panel = Panel::Selection;
                self.tick_selection();
                return operation::focus("selection-back");
            }
            _ if self.panel != Panel::Selection => (),
            Action::Remove(id) => {
                self.selection.remove(&id);
                self.selection.error = None;
                let save = self.save_picks();
                if self.selection.items.is_empty() {
                    return Task::batch([save, self.close_selection()]);
                }
                return save;
            }
            Action::Retry(id) => {
                self.selection.error = None;
                self.selection.prepared.remove(&id);
            }
            Action::Expand(id) => {
                self.selection.expanded =
                    (self.selection.expanded.as_ref() != Some(&id)).then_some(id);
                return super::focus::reveal();
            }
            Action::Choose => {
                self.dialog_open = true;
                let start = self
                    .selection
                    .folder
                    .clone()
                    .or_else(|| self.folders.downloads.clone());
                return Task::perform(
                    destination_dialog::pick(
                        "Choose a folder for this selection",
                        start,
                        DialogSelection::Folder,
                    ),
                    |result| Message::Selection(Action::Chosen(result)),
                );
            }
            Action::Reset => self.set_selection_folder(None),
            Action::Queue => return self.queue_selection(),
            _ => (),
        }
        Task::none()
    }
}
