//! Native destination selection and the review-to-export save boundary.
use super::destination_dialog::{self, Selection};
use super::{persistence, App, DefaultLocation, Message, Panel};
use audio_engine::{CollectionMode, ExportPlan, Metadata, OrganizedOutput, OutputKind};
use iced::Task;
use jacket_core::{MusicFolder, Review};
pub use jacket_desktop::DownloadDestination as ExportDestination;
use std::path::{Path, PathBuf};

impl App {
    pub(super) fn can_organize(&self) -> bool {
        self.review
            .as_ref()
            .is_some_and(|review| review.preferences.output_kind == OutputKind::File)
            || self.is_album_folder()
    }

    /// Resolve the same per-review destination for direct and selection submissions.
    pub(super) fn resolve_destination(
        &self,
        review: &Review,
        plan: &ExportPlan,
        once: Option<&Path>,
    ) -> Result<Option<ExportDestination>, String> {
        let saved = review.preferences.destination.as_ref();
        let organized = plan.output_kind == OutputKind::File
            || (plan.output_kind == OutputKind::Folder
                && plan.mode == CollectionMode::Album
                && review.inspection.suggested_mode == CollectionMode::Album);
        if once.is_none() && organized {
            let library = match saved {
                Some(settings) => settings.library.as_ref(),
                None => self.defaults.active_library(),
            };
            if let Some(library) = library {
                return organized_output(library, plan)
                    .map(ExportDestination::Organized)
                    .map(Some);
            }
        }
        let folder = once.or_else(|| self.folder_for(Some(review)));
        Ok(folder.map(|folder| {
            ExportDestination::Picked(folder.join(output_name(plan.output_kind, &plan.title)))
        }))
    }

    pub fn review_library(&self) -> Option<&MusicFolder> {
        if !self.can_organize() {
            return None;
        }
        let review = self.review.as_ref()?;
        match &review.preferences.destination {
            Some(saved) => saved.library.as_ref(),
            None => self.defaults.active_library(),
        }
    }

    pub fn library(&self) -> Option<&MusicFolder> {
        self.review_library()
            .filter(|_| self.destination.once.is_none())
    }

    pub fn ordinary_folder(&self) -> Option<&Path> {
        self.destination
            .once
            .as_deref()
            .or_else(|| self.default_folder())
    }

    pub fn default_folder(&self) -> Option<&Path> {
        self.folder_for(self.review.as_ref())
    }

    fn folder_for<'a>(&'a self, review: Option<&'a Review>) -> Option<&'a Path> {
        let saved = review.and_then(|review| review.preferences.destination.as_ref());
        match saved.map_or(&self.defaults.location, |saved| &saved.location) {
            DefaultLocation::Ask => None,
            DefaultLocation::Downloads => self.folders.downloads.as_deref(),
            DefaultLocation::Folder(path) => Some(path),
        }
    }

    /// Preview and queue use the same portable, sanitized output name.
    pub fn output_path(&self) -> Option<PathBuf> {
        let review = self.review.as_ref()?;
        if self.library().is_some() {
            return if self.is_album_folder() {
                self.music_album_path()
            } else {
                self.music_file_path()
            };
        }
        let prefs = &review.preferences;
        Some(
            self.ordinary_folder()?
                .join(output_name(prefs.output_kind, &prefs.title)),
        )
    }

    pub fn is_album_folder(&self) -> bool {
        self.review.as_ref().is_some_and(|review| {
            review.inspection.suggested_mode == CollectionMode::Album
                && review.preferences.mode == CollectionMode::Album
                && review.preferences.output_kind == OutputKind::Folder
        })
    }

    pub fn music_album_path(&self) -> Option<PathBuf> {
        if !self.is_album_folder() {
            return None;
        }
        let folder = self.library()?;
        let review = self.review.as_ref()?;
        let metadata = review.effective_metadata(*review.selected.iter().next()?)?;
        Some(folder.resolve(&metadata).parent()?.to_owned())
    }

    fn album_scan_is_current(&self) -> bool {
        self.is_album_folder()
            && self
                .album_scan_key
                .as_ref()
                .is_some_and(|(identity, folder)| {
                    self.library() == Some(folder)
                        && self
                            .review
                            .as_ref()
                            .is_some_and(|review| &review.identity() == identity)
                })
    }

    pub fn album_folder_preview(&self) -> Option<&Result<audio_engine::AlbumPreview, String>> {
        self.album_preview
            .as_ref()
            .filter(|_| self.album_scan_is_current())
    }

    pub(super) fn invalidate_album_scan(&mut self) {
        self.album_scan = self.album_scan.wrapping_add(1);
        self.album_scan_key = None;
        self.album_preview = None;
    }

    pub(super) fn sync_album_scan(&mut self) -> Task<Message> {
        if self.example
            || self.result.is_some()
            || !matches!(self.panel, Panel::Workspace | Panel::Preview)
            || !self.is_album_folder()
            || !self.can_preview()
            || self.album_scan_is_current()
            || (self.album_scan_key.is_some() && self.album_preview.is_none())
        {
            return Task::none();
        }
        let (Some(folder), Some(review)) = (self.library().cloned(), &self.review) else {
            return Task::none();
        };
        let identity = review.identity();
        let plan = review.plan(self.auth.clone());
        self.invalidate_album_scan();
        let album = plan.and_then(|plan| folder.album(&plan).map(|output| (plan, output)));
        self.album_scan_key = Some((identity, folder));
        let (plan, output) = match album {
            Ok(album) => album,
            Err(error) => {
                self.album_preview = Some(Err(error));
                return Task::none();
            }
        };
        let request = self.album_scan;
        persistence::background(
            move || scan_album(&plan, &output),
            move |result| Message::AlbumScanned(request, result),
        )
    }

    pub fn music_file_path(&self) -> Option<PathBuf> {
        let review = self.review.as_ref()?;
        if review.preferences.output_kind != OutputKind::File || review.selected.len() != 1 {
            return None;
        }
        let folder = self.library()?;
        let metadata = review.effective_metadata(*review.selected.iter().next()?)?;
        Some(folder.resolve(&metadata))
    }

    pub fn music_folder_sample(&self) -> Metadata {
        self.review
            .as_ref()
            .and_then(|review| {
                review
                    .selected
                    .iter()
                    .next()
                    .and_then(|index| review.effective_metadata(*index))
            })
            .unwrap_or_else(|| crate::example::album().tracks.remove(0).metadata)
    }

    pub(super) fn save_export(&mut self, save_as: bool) -> Task<Message> {
        if !save_as
            && self.is_album_folder()
            && self.library().is_some()
            && !matches!(self.album_folder_preview(), Some(Ok(_)))
        {
            return self.sync_album_scan();
        }
        let Some(review) = &self.review else {
            return Task::none();
        };
        let plan = if self.panel == Panel::Preview {
            let Some(plan) = self.pending_plan.clone() else {
                return Task::none();
            };
            plan
        } else {
            match review.plan(self.auth.clone()) {
                Ok(plan) => plan,
                Err(error) => {
                    self.error = Some(error);
                    return Task::none();
                }
            }
        };
        self.error = None;
        self.destination.queue_error = None;
        if !save_as {
            match self.resolve_destination(review, &plan, self.destination.once.as_deref()) {
                Ok(Some(destination)) => return self.begin_export(plan, destination),
                Ok(None) => (),
                Err(error) => {
                    self.error = Some(error);
                    return Task::none();
                }
            }
        }
        let library = self.library();
        let kind = plan.output_kind;
        let title = output_name(kind, &plan.title);
        let start_in = library
            .map(|folder| folder.root.clone())
            .or_else(|| self.ordinary_folder().map(Path::to_owned));
        self.pending_plan = Some(plan);
        self.dialog_open = true;
        let (title, selection, notice) = match kind {
            OutputKind::Folder => (
                "Choose where to create the folder",
                Selection::Folder,
                "Opening the system folder chooser…",
            ),
            OutputKind::Zip => (
                "Save ZIP archive",
                Selection::File(title),
                "Opening the system save dialog…",
            ),
            OutputKind::File => (
                "Save audio file",
                Selection::File(title),
                "Opening the system save dialog…",
            ),
        };
        self.notice = Some(notice.into());
        Task::perform(
            destination_dialog::pick(title, start_in, selection),
            Message::Destination,
        )
    }

    pub(super) fn begin_export(
        &mut self,
        plan: ExportPlan,
        destination: ExportDestination,
    ) -> Task<Message> {
        let (Some(desktop), Some(review)) = (self.desktop.clone(), &self.review) else {
            return Task::none();
        };
        let identity = review.identity();
        let queued_identity = identity.clone();
        self.invalidate_album_scan();
        self.dialog_open = true;
        self.notice = Some("Adding to Downloads…".into());
        persistence::background(
            move || {
                desktop
                    .queue_download(plan, destination, queued_identity)
                    .map(Box::new)
            },
            move |result| Message::DownloadQueued(identity, result),
        )
    }
}

pub(super) fn scan_album(
    plan: &ExportPlan,
    output: &OrganizedOutput,
) -> Result<audio_engine::AlbumPreview, String> {
    audio_engine::preview_album_output(plan, output).map_err(|error| error.to_string())
}

fn organized_output(folder: &MusicFolder, plan: &ExportPlan) -> Result<OrganizedOutput, String> {
    if plan.output_kind == OutputKind::Folder {
        folder.album(plan)
    } else {
        let stem = folder.resolve(&plan.tracks[0].metadata);
        OrganizedOutput::new(folder.root.clone(), stem).map_err(|error| error.to_string())
    }
}

pub(super) fn output_name(kind: OutputKind, title: &str) -> String {
    let mut name = audio_engine::export::sanitize_component(title);
    if kind == OutputKind::Zip && !is_zip(Path::new(&name)) {
        name.push_str(".zip");
    }
    name
}

fn is_zip(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
}

pub(super) fn resolve(kind: OutputKind, title: &str, picked: PathBuf) -> PathBuf {
    match kind {
        OutputKind::Folder => picked.join(audio_engine::export::sanitize_component(title)),
        OutputKind::File => {
            // The codec is resolved later. Accept a familiar suffix typed into
            // the picker without producing Song.mp3.m4a; preserve ordinary dots.
            let audio_suffix = picked
                .extension()
                .and_then(|value| value.to_str())
                .is_some_and(|value| {
                    [
                        "mp3", "m4a", "aac", "mp4", "opus", "ogg", "oga", "flac", "wav", "aiff",
                        "aif", "webm",
                    ]
                    .iter()
                    .any(|extension| value.eq_ignore_ascii_case(extension))
                });
            if audio_suffix {
                picked.with_extension("")
            } else {
                picked
            }
        }
        OutputKind::Zip => {
            if is_zip(&picked) {
                picked
            } else if let Some(name) = picked.file_name() {
                let mut name = name.to_os_string();
                name.push(".zip");
                picked.with_file_name(name)
            } else {
                picked
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{output_name, resolve};
    use audio_engine::OutputKind;
    use std::path::PathBuf;

    #[test]
    fn default_names_keep_track_titles_and_avoid_duplicate_archive_extensions() {
        assert_eq!(output_name(OutputKind::File, "Live.mp3"), "Live.mp3");
        assert_eq!(output_name(OutputKind::Folder, "Dr. Song"), "Dr. Song");
        assert_eq!(output_name(OutputKind::Zip, "Dr. Song"), "Dr. Song.zip");
        assert_eq!(output_name(OutputKind::Zip, "Album.ZIP"), "Album.ZIP");
    }

    #[test]
    fn audio_picker_accepts_typed_extensions_and_preserves_dotted_stems() {
        for (picked, expected) in [
            ("/music/Song.MP3", "/music/Song"),
            ("/music/Dr. Song.m4a", "/music/Dr. Song"),
            ("/music/Dr. Song", "/music/Dr. Song"),
            ("/music/Live at 7.30", "/music/Live at 7.30"),
        ] {
            assert_eq!(
                resolve(OutputKind::File, "unused", picked.into()),
                PathBuf::from(expected)
            );
        }
    }

    #[test]
    fn archive_picker_adds_the_suffix_without_replacing_dots() {
        for (picked, expected) in [
            ("/music/Dr. Song", "/music/Dr. Song.zip"),
            ("/music/Song.ZIP", "/music/Song.ZIP"),
        ] {
            assert_eq!(
                resolve(OutputKind::Zip, "unused", picked.into()),
                PathBuf::from(expected)
            );
        }
        assert_eq!(
            resolve(OutputKind::Folder, "Album / one", "/music".into()),
            PathBuf::from("/music/Album _ one")
        );
    }
}
