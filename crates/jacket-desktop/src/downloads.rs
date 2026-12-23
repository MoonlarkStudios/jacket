//! Durable download recipes and receipts, independent of the editable draft.
mod storage;

pub use storage::{RetainedId, RetainedJob};

use crate::desktop::PublishedExport;
use crate::recovery::{self, Recovery};
use crate::reviews::CompletionIdentity;
use crate::Desktop;
use audio_engine::{ExportPlan, ExportResult, OrganizedOutput};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy)]
enum Removal {
    Entry,
    History,
    Unfinished,
}

#[derive(Clone, Debug)]
pub struct Download {
    pub recipe: Recovery,
    pub result: Option<ExportResult>,
    pub can_reveal: bool,
}

impl Download {
    pub fn saved(&self) -> bool {
        self.result.is_some() || self.recipe.progress.stage == "complete"
    }

    pub fn waiting(&self) -> bool {
        !self.saved()
            && matches!(
                self.recipe.progress.stage.as_str(),
                "queued" | "retry-queued"
            )
    }

    pub fn retryable(&self) -> bool {
        !self.waiting() && !self.saved() && self.recipe.plan.auth.managed_session.is_none()
    }
}

/// Only explicit corrections replace settings on a durable download.
#[derive(Clone, Debug, Default)]
pub struct RetryChanges {
    pub destination: Option<PathBuf>,
    pub access: Option<audio_engine::AuthOptions>,
}

pub struct SelectedDownload {
    pub identity: CompletionIdentity,
    pub plan: ExportPlan,
    pub destination: DownloadDestination,
}

#[derive(Clone)]
pub struct SelectionResult {
    pub identity: CompletionIdentity,
    pub result: Result<Download, String>,
}

#[derive(Clone)]
pub enum DownloadDestination {
    Picked(PathBuf),
    Organized(OrganizedOutput),
}

#[derive(Deserialize, Serialize)]
struct Receipt {
    result: ExportResult,
    published: Option<PublishedExport>,
}

#[derive(Default)]
pub(crate) struct Queue {
    active: Option<String>,
    // The instance lease gives us a single writer. Index only immutable identities,
    // since the worker can update progress and receipts outside the queue lock.
    by_review: HashMap<CompletionIdentity, String>,
    indexed: bool,
}

impl Queue {
    fn reload(&mut self, root: &Path) -> Result<Vec<Download>, String> {
        self.indexed = false;
        self.by_review.clear();
        check_directory(root)?;
        let entries = match fs::read_dir(root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.indexed = true;
                return Ok(Vec::new());
            }
            Err(error) => return Err(error.to_string()),
        };
        // Show readable jobs, but never cache a partial listing as complete.
        self.indexed = true;
        let mut items = Vec::new();
        for entry in entries {
            let Ok(entry) = entry else {
                self.indexed = false;
                continue;
            };
            if !entry
                .file_name()
                .to_str()
                .is_some_and(recovery::valid_job_id)
            {
                continue;
            }
            match load(&entry.path()) {
                Some(item) => items.push(item),
                None => self.indexed = false,
            }
        }
        // Operation identifiers order first by creation time, then by sequence.
        items.sort_by(|first, second| first.recipe.job_id.cmp(&second.recipe.job_id));
        for item in &items {
            if let Some(identity) = &item.recipe.review_identity {
                let previous = self
                    .by_review
                    .insert(identity.clone(), item.recipe.job_id.clone());
                // If the newest copy is removed, an older one can still match.
                if previous.is_some() {
                    self.indexed = false;
                }
            }
        }
        Ok(items)
    }
}

pub(crate) struct Claim {
    desktop: Desktop,
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Ok(mut queue) = self.desktop.download_queue() {
            queue.active = None;
        }
    }
}

const RECEIPT: &str = "receipt.json";

impl Desktop {
    pub(crate) fn downloads_root(&self) -> PathBuf {
        self.data_directory().join("downloads")
    }

    pub(crate) fn download_cache_root(&self) -> PathBuf {
        self.cache_directory().join("downloads")
    }

    pub fn downloads(&self) -> Result<Vec<Download>, String> {
        self.download_queue()?.reload(&self.downloads_root())
    }

    pub fn queue_download(
        &self,
        plan: ExportPlan,
        destination: DownloadDestination,
        identity: CompletionIdentity,
    ) -> Result<Download, String> {
        self.queue_selection(vec![SelectedDownload {
            identity,
            plan,
            destination,
        }])?
        .pop()
        .expect("one result per requested download")
        .result
    }

    /// Resolve retries once under the admission lock. A new occurrence of the
    /// same URL has its own session, even when pasted twice in the same batch.
    pub fn queue_selection(
        &self,
        entries: Vec<SelectedDownload>,
    ) -> Result<Vec<SelectionResult>, String> {
        let mut requested = HashSet::new();
        for entry in &entries {
            entry.identity.validate()?;
            if !requested.insert(&entry.identity.session_id) {
                return Err("Every selection entry needs a distinct identifier.".into());
            }
        }
        let mut queue = self.download_queue()?;
        // A caller may enqueue before the first history load. Rebuild on the next
        // submission if an I/O error left a recipe in an uncertain state.
        if !queue.indexed {
            queue.reload(&self.downloads_root())?;
        }
        let mut results = Vec::with_capacity(entries.len());
        for SelectedDownload {
            identity,
            plan,
            destination,
        } in entries
        {
            let result = self.admit_or_reuse(&mut queue, plan, destination, &identity);
            if result.is_err() {
                queue.indexed = false;
            }
            results.push(SelectionResult { identity, result });
        }
        // Only durable recipes may retire their saved revisions. Startup retries
        // this cleanup if the review store is temporarily unavailable.
        let _ = self.retire_queued_reviews(
            results
                .iter()
                .filter(|entry| entry.result.is_ok())
                .map(|entry| &entry.identity),
        );
        Ok(results)
    }

    fn admit_or_reuse(
        &self,
        queue: &mut Queue,
        plan: ExportPlan,
        destination: DownloadDestination,
        review: &CompletionIdentity,
    ) -> Result<Download, String> {
        if let Some(id) = queue.by_review.get(review) {
            let path = self.download_path(id)?;
            match load(&path) {
                Some(item) if item.recipe.review_identity.as_ref() == Some(review) => {
                    return Ok(item);
                }
                None if path.try_exists().map_err(|error| error.to_string())? => {
                    return Err("The existing download could not be read. Try again.".into());
                }
                _ => {}
            }
            // A stale hit can mean the job now belongs to another review.
            // Refresh before admitting any more entries from this batch.
            let history = queue.reload(&self.downloads_root())?;
            if let Some(item) = history
                .into_iter()
                .rev()
                .find(|item| item.recipe.review_identity.as_ref() == Some(review))
            {
                return Ok(item);
            }
        }
        let (path, organized) = match &destination {
            DownloadDestination::Picked(path) => {
                if path
                    .parent()
                    .is_some_and(|parent| !crate::can_write_directory(parent))
                {
                    return Err("Jacket can’t save in this folder. Reconnect the drive or choose another folder.".into());
                }
                (path.as_path(), None)
            }
            DownloadDestination::Organized(output) => {
                let parent = output
                    .existing_parent()
                    .map_err(|error| error.to_string())?;
                if !crate::can_write_directory(&parent) {
                    // A fully matched album finishes without publishing any files.
                    let already_saved = output.album_stems().is_some()
                        && audio_engine::preview_album_output(&plan, output)
                            .is_ok_and(|preview| preview.kept() == plan.tracks.len());
                    if !already_saved {
                        return Err("Jacket can’t write to this library. Check folder permissions or choose another folder.".into());
                    }
                }
                (output.path(), Some(output))
            }
        };
        let mut recipe = Self::export_recipe(plan, path, organized, Some(review.clone()))?;
        let root = self.downloads_root();
        recovery::private_directory(&root).map_err(|error| error.to_string())?;
        crate::reviews::sync_directory(self.data_directory()).map_err(|error| error.to_string())?;
        let path =
            recovery::job_directory(&root, &recipe.job_id).map_err(|error| error.to_string())?;
        recipe.save(&path).map_err(|error| error.to_string())?;
        crate::reviews::sync_directory(&root).map_err(|error| error.to_string())?;
        queue
            .by_review
            .insert(review.clone(), recipe.job_id.clone());
        Ok(Download {
            recipe,
            result: None,
            can_reveal: false,
        })
    }

    pub(crate) fn claim_download(&self, id: &str) -> Result<(Recovery, Claim), String> {
        let mut queue = self.download_queue()?;
        if queue.active.is_some() {
            return Err("Wait for the active download to finish.".into());
        }
        let item = load(&self.download_path(id)?).ok_or("This download is no longer available.")?;
        if !item.waiting() {
            return Err("This download isn’t waiting to start.".into());
        }
        let resume = item.recipe.progress.stage == "retry-queued";
        if resume && item.recipe.plan.auth.managed_session.is_some() {
            return Err("Reconnect your session and queue a new review.".into());
        }
        queue.active = Some(id.to_owned());
        drop(queue);
        Ok((
            item.recipe,
            Claim {
                desktop: self.clone(),
            },
        ))
    }

    pub fn cancel_waiting_download(&self, id: &str) -> Result<Download, String> {
        let queue = self.download_queue()?;
        let path = self.download_path(id)?;
        let mut item = load(&path).ok_or("This download is no longer available.")?;
        if queue.active.as_deref() == Some(id) || !item.waiting() {
            return Err("This download is no longer waiting.".into());
        }
        item.recipe.progress.stage = "cancelled".into();
        item.recipe.error = None;
        item.recipe
            .save_checkpoint(&path)
            .map_err(|error| error.to_string())?;
        Ok(item)
    }

    pub fn retry_download(&self, id: &str) -> Result<Download, String> {
        self.retry_with_changes(id, RetryChanges::default())
    }

    pub fn retry_with_changes(&self, id: &str, changes: RetryChanges) -> Result<Download, String> {
        let queue = self.download_queue()?;
        if queue.active.as_deref() == Some(id) {
            return Err("Wait for this download to stop first.".into());
        }
        let path = self.download_path(id)?;
        let mut item = load(&path).ok_or("This download is no longer available.")?;
        if item.saved() || item.waiting() {
            return Err("Only stopped downloads can be retried.".into());
        }
        if let Some(access) = changes.access {
            if access.managed_session.is_some() {
                return Err("Choose public access or an active browser profile.".into());
            }
            // A v1 album marker can only be verified with the original profile.
            // A different folder always starts an independent copy.
            if changes.destination.is_none() && item.recipe.music_album_stems.is_some() {
                let (_, output) = Self::export_paths(&item.recipe)?;
                let output = output.ok_or("The saved album folder is unavailable.")?;
                let root = self.download_cache_root();
                check_directory(&root)?;
                let workdir = recovery::job_directory(&root, id).map_err(|e| e.to_string())?;
                audio_engine::export::upgrade_album_publication(
                    &item.recipe.plan,
                    &output,
                    &workdir,
                )
                .map_err(|e| e.to_string())?;
            }
            item.recipe.plan.auth = access;
        }
        if !item.retryable() {
            return Err("Choose current access before retrying this download.".into());
        }
        if let Some(destination) = changes.destination {
            item.recipe.output_path = destination
                .to_str()
                .ok_or("The destination needs a Unicode path.")?
                .to_owned();
            // A one-time destination exports the selected tracks independently
            // of album matching. Keep the original track metadata and job ID.
            item.recipe.music_root = None;
            item.recipe.music_album_stems = None;
            Self::export_paths(&item.recipe)?;
            if !destination.parent().is_some_and(crate::can_write_directory) {
                return Err("Jacket can’t save in this folder. Choose another folder.".into());
            }
        }
        item.recipe.progress.stage = "retry-queued".into();
        item.recipe.error = None;
        // Replace the entire baseline atomically, fencing old progress checkpoints.
        item.recipe.save(&path).map_err(|error| error.to_string())?;
        Ok(item)
    }

    pub fn remove_download(&self, id: &str) -> Result<(), String> {
        self.remove_entry(id, Removal::Entry)
    }

    /// A history action must never discard recovery data or a new retry.
    pub fn clear_saved_download(&self, id: &str) -> Result<(), String> {
        self.remove_entry(id, Removal::History)
    }

    fn remove_entry(&self, id: &str, removal: Removal) -> Result<(), String> {
        let mut queue = self.download_queue()?;
        if queue.active.as_deref() == Some(id) {
            return Err("Cancel this active download before removing it.".into());
        }
        let path = self.download_path(id)?;
        if !path.try_exists().map_err(|error| error.to_string())? {
            return Ok(());
        }
        let item = load(&path).ok_or("This download is no longer available.")?;
        let changed = match removal {
            Removal::Entry => false,
            Removal::History => !item.saved(),
            Removal::Unfinished => item.saved() || item.waiting(),
        };
        if changed {
            return Err("This download changed. Check Downloads and try again.".into());
        }
        let identity = item.recipe.review_identity;
        if let Some(identity) = &identity {
            self.retire_queued_review(identity)?;
        }
        check_directory(&self.download_cache_root())?;
        let cache = recovery::job_directory(&self.download_cache_root(), id)
            .map_err(|error| error.to_string())?;
        if matches!(removal, Removal::History) {
            if cache.try_exists().map_err(|error| error.to_string())? {
                return Err(
                    "Remove leftover temporary files in Storage before clearing this entry.".into(),
                );
            }
        } else {
            remove_dir(&cache).map_err(|error| error.to_string())?;
        }
        remove_dir(&path)
            .and_then(|()| crate::reviews::sync_directory(&self.downloads_root()))
            .map_err(|error| error.to_string())?;
        if let Some(identity) = identity {
            if queue.by_review.get(&identity).is_some_and(|job| job == id) {
                queue.by_review.remove(&identity);
            }
        }
        Ok(())
    }

    pub fn reveal_download(&self, id: &str) -> Result<(), String> {
        let path = self.download_path(id)?;
        let receipt: Receipt = recovery::read_record(&path.join(RECEIPT))
            .ok_or("This download has no saved files to open.")?;
        let output = Path::new(&receipt.result.output_path);
        if !output.is_absolute()
            || receipt.published.as_ref()
                != Some(&PublishedExport::read(output, receipt.result.output_kind)?)
        {
            return Err("The saved files are no longer at that location.".into());
        }
        self.reveal_published(output, receipt.result.output_kind)
    }

    fn download_path(&self, id: &str) -> Result<PathBuf, String> {
        let root = self.downloads_root();
        check_directory(&root)?;
        recovery::job_directory(&root, id).map_err(|error| error.to_string())
    }
}

fn load(directory: &Path) -> Option<Download> {
    let mut recipe = recovery::load(directory)?;
    let receipt = recovery::read_record::<Receipt>(&directory.join(RECEIPT));
    let can_reveal = receipt
        .as_ref()
        .is_some_and(|receipt| receipt.published.is_some());
    let result = receipt.map(|receipt| receipt.result);
    if let Some(result) = &result {
        recipe.progress.stage = "complete".into();
        recipe.progress.completed = recipe.progress.total;
        recipe.error = None;
        recipe.output_path.clone_from(&result.output_path);
    }
    Some(Download {
        recipe,
        result,
        can_reveal,
    })
}

pub(crate) fn finish(
    record_dir: &Path,
    workdir: &Path,
    record: &mut Recovery,
    result: &mut ExportResult,
) -> bool {
    record.progress.stage = "complete".into();
    record.progress.completed = record.progress.total;
    record.output_path.clone_from(&result.output_path);
    record.error = None;
    let checkpoint = record.save_checkpoint(record_dir);
    let published = PublishedExport::read(Path::new(&result.output_path), result.output_kind).ok();
    let can_reveal = published.is_some();
    let receipt = Receipt {
        result: result.clone(),
        published,
    };
    let saved = tempfile::NamedTempFile::new_in(record_dir)
        .and_then(|temporary| recovery::write_record(record_dir, RECEIPT, temporary, &receipt));
    if saved.is_err() && checkpoint.is_err() {
        result.warnings.push("Your files were saved, but Jacket couldn’t save their Downloads receipt. Check the destination before trying again.".into());
    } else if remove_dir(workdir).is_err() {
        result.warnings.push(
            "Your files were saved, but some temporary download files could not be removed.".into(),
        );
    }
    can_reveal && saved.is_ok()
}

fn check_directory(path: &Path) -> Result<(), String> {
    match path.symlink_metadata() {
        Ok(metadata) if !metadata.is_dir() => Err("The Downloads folder is unavailable.".into()),
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.to_string()),
        _ => Ok(()),
    }
}

fn remove_dir(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_engine::{
        AudioFormat, AuthOptions, CollectionMode, Inspection, Metadata, OutputKind, Track,
    };
    use jacket_core::Review;
    use std::time::{Duration, Instant};

    fn desktop(root: &Path) -> Desktop {
        Desktop::with_directories(
            root.join("data"),
            root.join("cache"),
            root.join("resources"),
            root.join("home"),
        )
        .unwrap()
    }

    fn assert_start_rejected(service: &Desktop, id: &str) {
        let mut job = service.start_download(id).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(event) = job.poll() {
                assert!(matches!(event, crate::Event::Failed(_)));
                assert!(job.is_finished());
                break;
            }
            assert!(Instant::now() < deadline, "stale download never rejected");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn startup_does_not_wait_for_the_queue_lock_and_early_cancel_is_durable() {
        let root = tempfile::tempdir().unwrap();
        let service = desktop(root.path());
        let first = queue(&service, &song("First"), root.path().join("First"));
        let next = queue(&service, &song("Second"), root.path().join("Second"));
        let lock = service.download_queue().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let starter = service.clone();
        let handle = std::thread::spawn(move || {
            tx.send(starter.start_download(&first.recipe.job_id))
                .unwrap();
        });
        let mut job = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("UI blocked acquiring queue lock")
            .unwrap();
        handle.join().unwrap();
        assert!(job.poll().is_none());
        job.cancel();
        assert!(service.start_download(&next.recipe.job_id).is_err());
        drop(lock);
        let deadline = Instant::now() + Duration::from_secs(5);
        while job.poll().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(job.is_finished());
        let saved = service.downloads().unwrap();
        assert_eq!(saved[0].recipe.progress.stage, "cancelled");
        assert!(saved[1].waiting());
        assert!(service.download_queue().unwrap().active.is_none());
    }

    fn song(title: &str) -> Review {
        let url = "https://www.youtube.com/watch?v=fixture0001".to_owned();
        let tags = Metadata {
            title: title.into(),
            artist: "Artist".into(),
            ..Metadata::default()
        };
        Review::new(
            Inspection {
                title: title.into(),
                source_url: url.clone(),
                suggested_mode: CollectionMode::Collection,
                artwork_url: None,
                album_release_year: None,
                tracks: vec![Track {
                    id: "fixture0001".into(),
                    source_url: url,
                    uploader: String::new(),
                    duration: None,
                    artwork_url: None,
                    source_metadata: tags.clone(),
                    metadata: tags,
                }],
                warnings: vec![],
            },
            AudioFormat::Mp3,
        )
    }

    fn queue(desktop: &Desktop, review: &Review, path: PathBuf) -> Download {
        desktop
            .queue_download(
                review.plan(AuthOptions::default()).unwrap(),
                DownloadDestination::Picked(path),
                review.identity(),
            )
            .unwrap()
    }

    #[test]
    fn failed_picks_do_not_block_other_sources_and_retries_keep_their_original_jobs() {
        let root = tempfile::tempdir().unwrap();
        let desktop = desktop(root.path());
        let make = |id: &str, file: &str| SelectedDownload {
            identity: CompletionIdentity {
                session_id: id.to_owned(),
                revision: 1,
            },
            plan: song("Repeated").plan(AuthOptions::default()).unwrap(),
            destination: DownloadDestination::Picked(root.path().join(file)),
        };
        let batch = desktop
            .queue_selection(vec![
                make("first", "First"),
                make("missing", "disconnected/Second"),
                make("repeat", "Third"),
            ])
            .unwrap();
        let first = batch[0].result.as_ref().unwrap();
        assert!(batch[1].result.is_err());
        assert!(batch[2].result.is_ok());
        assert_eq!(desktop.downloads().unwrap().len(), 2);
        let retried = desktop
            .queue_selection(vec![make("first", "Changed"), make("missing", "Recovered")])
            .unwrap();
        let original = retried[0].result.as_ref().unwrap();
        assert_eq!(original.recipe.job_id, first.recipe.job_id);
        assert_eq!(original.recipe.output_path, first.recipe.output_path);
        assert!(retried[1].result.is_ok());
        assert_eq!(desktop.downloads().unwrap().len(), 3);
    }

    #[test]
    fn indexed_retries_use_current_disk_state_before_and_after_restart() {
        let root = tempfile::tempdir().unwrap();
        let review = song("First");
        let original = root.path().join("Original");
        let item = queue(&desktop(root.path()), &review, original.clone());
        let id = item.recipe.job_id;
        let service = desktop(root.path());
        let retry = || queue(&service, &review, root.path().join("Other"));

        // A caller can enqueue before listing history on a fresh launch.
        assert_eq!(retry().recipe.job_id, id);
        let mut record = retry().recipe;
        record.progress.stage = "failed".into();
        record.error = Some("Interrupted".into());
        record
            .save_checkpoint(&service.download_path(&id).unwrap())
            .unwrap();
        let retried = retry();
        assert!(retried.retryable());
        assert_eq!(retried.recipe.error.as_deref(), Some("Interrupted"));
        assert_eq!(retried.recipe.output_path, original.to_string_lossy());

        service.remove_download(&id).unwrap();
        let replacement = retry();
        assert_ne!(replacement.recipe.job_id, id);
        assert_eq!(retry().recipe.job_id, replacement.recipe.job_id);
        assert_eq!(service.downloads().unwrap().len(), 1);
    }

    #[test]
    fn a_replaced_recipe_cannot_claim_a_different_review() {
        let root = tempfile::tempdir().unwrap();
        let service = desktop(root.path());
        let review = song("First");
        let mut record = queue(&service, &review, root.path().join("First")).recipe;
        let path = service.download_path(&record.job_id).unwrap();
        let other = song("Other");
        record.review_identity = Some(other.identity());
        record.save(&path).unwrap();

        let next = queue(&service, &review, root.path().join("Second"));
        assert_ne!(next.recipe.job_id, record.job_id);
        assert_eq!(next.recipe.review_identity, Some(review.identity()));
        assert_eq!(
            load(&path).unwrap().recipe.review_identity,
            record.review_identity
        );
        assert_eq!(
            queue(&service, &other, root.path().join("Third"))
                .recipe
                .job_id,
            record.job_id
        );
    }

    #[test]
    fn a_partial_history_scan_does_not_hide_a_restored_job() {
        let root = tempfile::tempdir().unwrap();
        let service = desktop(root.path());
        let review = song("First");
        let mut record = queue(&service, &review, root.path().join("First")).recipe;
        let path = service.download_path(&record.job_id).unwrap();
        fs::write(path.join("recovery.json"), b"unreadable").unwrap();
        assert!(service
            .queue_download(
                review.plan(AuthOptions::default()).unwrap(),
                DownloadDestination::Picked(root.path().join("Other")),
                review.identity(),
            )
            .is_err());
        assert!(service.downloads().unwrap().is_empty());
        record.save(&path).unwrap();
        let restored = queue(&service, &review, root.path().join("Other"));
        assert_eq!(restored.recipe.job_id, record.job_id);
        assert_eq!(service.downloads().unwrap().len(), 1);
    }

    #[test]
    fn removing_a_duplicate_restores_the_previous_job_for_that_revision() {
        let root = tempfile::tempdir().unwrap();
        let service = desktop(root.path());
        let review = song("First");
        let mut record = queue(&service, &review, root.path().join("First")).recipe;
        let first = record.job_id.clone();
        record.job_id = "newer".into();
        record
            .save(&service.download_path("newer").unwrap())
            .unwrap();
        assert_eq!(service.downloads().unwrap().len(), 2);
        let retry = || queue(&service, &review, root.path().join("Other"));
        assert_eq!(retry().recipe.job_id, "newer");
        service.remove_download("newer").unwrap();
        assert_eq!(retry().recipe.job_id, first);
    }

    #[test]
    fn one_and_many_share_a_durable_identity_but_a_new_revision_is_independent() {
        let root = tempfile::tempdir().unwrap();
        let desktop = desktop(root.path());
        let mut review = song("Encore");
        let first = queue(&desktop, &review, root.path().join("First"));
        let retry = desktop
            .queue_selection(vec![SelectedDownload {
                identity: review.identity(),
                plan: review.plan(AuthOptions::default()).unwrap(),
                destination: DownloadDestination::Picked(root.path().join("Second")),
            }])
            .unwrap();
        assert_eq!(
            first.recipe.job_id,
            retry[0].result.as_ref().unwrap().recipe.job_id
        );
        review.changed().unwrap();
        let next = queue(&desktop, &review, root.path().join("New"));
        assert_ne!(first.recipe.job_id, next.recipe.job_id);
        assert_eq!(desktop.downloads().unwrap().len(), 2);
    }

    #[test]
    fn publication_of_a_queue_recipe_retires_only_its_own_autosaved_revision() {
        let root = tempfile::tempdir().unwrap();
        let desktop = desktop(root.path());
        let first = song("First");
        let later = song("Later");
        assert!(desktop.save_review(first.draft()).unwrap());
        let queued = queue(&desktop, &first, root.path().join("First"));
        assert!(desktop.read_review().unwrap().is_none());
        assert!(desktop.save_review(later.draft()).unwrap());
        let duplicate = queue(&desktop, &first, root.path().join("Another location"));
        assert_eq!(duplicate.recipe.job_id, queued.recipe.job_id);
        assert_eq!(duplicate.recipe.output_path, queued.recipe.output_path);
        let _ = desktop.retire_queued_review(&first.identity()).unwrap();
        assert_eq!(
            desktop.read_review().unwrap().unwrap().session_id,
            later.identity().session_id
        );
    }

    #[test]
    fn restored_interrupted_downloads_wait_for_retry_and_removal_fences_stale_starts() {
        let root = tempfile::tempdir().unwrap();
        let service = desktop(root.path());
        let interrupted = queue(&service, &song("First"), root.path().join("First"));
        let next = queue(&service, &song("Second"), root.path().join("Second"));
        let id = interrupted.recipe.job_id.clone();
        let mut recipe = interrupted.recipe;
        recipe.progress.stage = "starting".into();
        recipe
            .save_checkpoint(&service.download_path(&id).unwrap())
            .unwrap();
        drop(service);

        let service = desktop(root.path());
        let restored = service.downloads().unwrap();
        assert_eq!(restored.len(), 2);
        assert_eq!(restored[0].recipe.job_id, id);
        assert!(!restored[0].waiting());
        assert!(restored[0].retryable());
        assert_eq!(restored[1].recipe.job_id, next.recipe.job_id);
        assert!(restored[1].waiting());
        assert_start_rejected(&service, &id);
        assert!(service.retry_download(&id).unwrap().waiting());
        service.remove_download(&next.recipe.job_id).unwrap();
        assert_start_rejected(&service, &next.recipe.job_id);
        assert_eq!(service.downloads().unwrap().len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn unwritable_folders_do_not_retire_reviews_or_create_library_subfolders() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let root = tempfile::tempdir().unwrap();
        if root.path().metadata().unwrap().uid() == 0 {
            return; // A privileged process can write regardless of these mode bits.
        }
        let service = desktop(root.path());
        let review = song("Locked");
        assert!(service.save_review(review.draft()).unwrap());
        let library = root.path().canonicalize().unwrap();
        let locked = library.join("Artist");
        fs::create_dir(&locked).unwrap();
        // A write bit for the group does not give the owner write access.
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o575)).unwrap();
        let organized = OrganizedOutput::new(library, locked.join("Album/Song")).unwrap();
        for destination in [
            DownloadDestination::Picked(locked.join("Song")),
            DownloadDestination::Organized(organized),
        ] {
            let result = service.queue_download(
                review.plan(AuthOptions::default()).unwrap(),
                destination,
                review.identity(),
            );
            assert!(result.is_err());
            assert!(service.downloads().unwrap().is_empty());
            assert!(service.read_review().unwrap().is_some());
            assert!(!locked.join("Album").exists());
        }
    }

    #[test]
    fn missing_destinations_leave_the_draft_and_queue_untouched() {
        let root = tempfile::tempdir().unwrap();
        let service = desktop(root.path());
        let review = song("Missing drive");
        assert!(service.save_review(review.draft()).unwrap());
        let missing = root.path().join("missing");
        let file = missing.join("Song");
        let organized = OrganizedOutput::new(missing.clone(), file.clone()).unwrap();
        for destination in [
            DownloadDestination::Picked(file),
            DownloadDestination::Organized(organized),
        ] {
            assert!(service
                .queue_download(
                    review.plan(AuthOptions::default()).unwrap(),
                    destination,
                    review.identity(),
                )
                .is_err());
            assert!(service.downloads().unwrap().is_empty());
            assert!(service.read_review().unwrap().is_some());
            assert!(!missing.exists());
        }
    }

    #[test]
    fn a_failed_destination_check_is_persisted_and_does_not_block_the_next_item() {
        let root = tempfile::tempdir().unwrap();
        let service = desktop(root.path());
        let removed = root.path().join("removed");
        fs::create_dir(&removed).unwrap();
        let failed = queue(&service, &song("First"), removed.join("First"));
        let next = queue(&service, &song("Second"), root.path().join("Second"));
        fs::remove_dir(removed).unwrap();

        let mut job = service.start_download(&failed.recipe.job_id).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while job.poll().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(job.is_finished());
        let saved = service.downloads().unwrap();
        assert_eq!(saved[0].recipe.progress.stage, "failed");
        assert!(saved[0].recipe.error.is_some());
        assert_eq!(saved[1].recipe.job_id, next.recipe.job_id);
        assert!(saved[1].waiting());
        assert!(service.pending_export().is_none());
    }

    fn failed(service: &Desktop, root: &Path) -> Recovery {
        let mut record = queue(service, &song("Edited title"), root.join("Old name")).recipe;
        record.progress.stage = "failed".into();
        record.error = Some("Unavailable drive".into());
        record
            .save_checkpoint(&service.download_path(&record.job_id).unwrap())
            .unwrap();
        record
    }

    #[test]
    fn corrected_retry_is_atomic_preserves_edits_and_fences_stale_checkpoints() {
        let root = tempfile::tempdir().unwrap();
        let service = desktop(root.path());
        let mut record = failed(&service, root.path());
        let job_id = record.job_id.clone();
        let id = &job_id;
        let dir = service.download_path(id).unwrap();
        record.plan.auth.managed_session = Some("old-session".into());
        record.save(&dir).unwrap();
        assert!(service.retry_download(id).is_err());
        let repair = |destination| RetryChanges {
            destination: Some(destination),
            access: Some(AuthOptions::default()),
        };
        assert!(service
            .retry_with_changes(id, repair(root.path().join("missing/Song")))
            .is_err());
        let still_failed = load(&dir).unwrap();
        assert_eq!(still_failed.recipe.error, record.error);
        assert_eq!(still_failed.recipe.output_path, record.output_path);
        assert!(still_failed.recipe.plan.auth.managed_session.is_some());
        let new_path = root.path().join("Recovered");
        let retry = service
            .retry_with_changes(id, repair(new_path.clone()))
            .unwrap();
        assert!(retry.waiting());
        record.save_checkpoint(&dir).unwrap();
        drop(service);
        let service = desktop(root.path());
        let restored = service.downloads().unwrap().pop().unwrap();
        assert!(restored.waiting() && restored.recipe.error.is_none());
        assert_eq!(restored.recipe.review_identity, record.review_identity);
        assert_eq!(restored.recipe.job_id, *id);
        assert_eq!(restored.recipe.output_path, new_path.to_string_lossy());
        assert_eq!(
            restored.recipe.plan.tracks[0].metadata.title,
            "Edited title"
        );
        assert!(restored.recipe.plan.auth.managed_session.is_none());
        assert!(service.retry_download(id).is_err());
    }

    #[test]
    fn changing_access_upgrades_only_the_original_album_publication() {
        use sha2::{Digest, Sha256};

        let root = tempfile::tempdir().unwrap();
        let service = desktop(root.path());
        let library = root.path().canonicalize().unwrap();
        let output =
            OrganizedOutput::album(library.clone(), library.join("Album"), vec!["Song".into()])
                .unwrap();
        let review = song("Song");
        let mut plan = review
            .plan(AuthOptions {
                browser: Some(audio_engine::Browser::Firefox),
                browser_profile: Some("previous".into()),
                ..AuthOptions::default()
            })
            .unwrap();
        plan.mode = CollectionMode::Album;
        plan.output_kind = OutputKind::Folder;
        let id = service
            .queue_download(
                plan.clone(),
                DownloadDestination::Organized(output.clone()),
                review.identity(),
            )
            .unwrap()
            .recipe
            .job_id;
        service.cancel_waiting_download(&id).unwrap();
        let workdir = service.download_cache_root().join(&id);
        fs::create_dir_all(&workdir).unwrap();
        let marker = workdir.join("album-publication");
        let retry = || {
            service.retry_with_changes(
                &id,
                RetryChanges {
                    access: Some(AuthOptions::default()),
                    destination: None,
                },
            )
        };
        fs::write(&marker, "different album").unwrap();
        assert!(retry().is_err());
        assert_eq!(fs::read_to_string(&marker).unwrap(), "different album");
        let original = service.downloads().unwrap().pop().unwrap();
        assert!(original.retryable());
        assert_eq!(
            original.recipe.plan.auth.browser_profile.as_deref(),
            Some("previous")
        );

        let legacy = hex::encode(Sha256::digest(
            serde_json::to_vec(&(
                "album-publication-v1",
                &plan,
                output.root().as_os_str().as_encoded_bytes(),
                output.path().as_os_str().as_encoded_bytes(),
                output.album_stems(),
            ))
            .unwrap(),
        ));
        fs::write(&marker, &legacy).unwrap();
        let item = retry().unwrap();
        assert!(item.waiting());
        assert!(item.recipe.plan.auth.browser.is_none());
        let upgraded = fs::read_to_string(&marker).unwrap();
        assert_ne!(upgraded, legacy);
        // The upgrade is idempotent on either side of a recipe replacement.
        for recipe in [&plan, &item.recipe.plan] {
            audio_engine::export::upgrade_album_publication(recipe, &output, &workdir).unwrap();
            assert_eq!(fs::read_to_string(&marker).unwrap(), upgraded);
        }
    }

    #[test]
    fn retry_in_a_different_folder_leaves_the_library_and_other_jobs_alone() {
        let root = tempfile::tempdir().unwrap();
        let service = desktop(root.path());
        let library = root.path().canonicalize().unwrap().join("Music");
        fs::create_dir(&library).unwrap();
        let mut records = Vec::new();
        for title in ["One", "Two"] {
            let review = song(title);
            let destination = OrganizedOutput::new(library.clone(), library.join(title)).unwrap();
            let mut recipe = service
                .queue_download(
                    review.plan(AuthOptions::default()).unwrap(),
                    DownloadDestination::Organized(destination),
                    review.identity(),
                )
                .unwrap()
                .recipe;
            recipe.progress.stage = "failed".into();
            recipe
                .save_checkpoint(&service.download_path(&recipe.job_id).unwrap())
                .unwrap();
            records.push(recipe);
        }
        let replacement = root.path().join("Alternate");
        let retry = service
            .retry_with_changes(
                &records[0].job_id,
                RetryChanges {
                    destination: Some(replacement.clone()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(!retry.recipe.uses_music_folder());
        assert_eq!(retry.recipe.output_path, replacement.to_string_lossy());
        let other = load(&service.download_path(&records[1].job_id).unwrap()).unwrap();
        assert!(other.recipe.uses_music_folder());
        assert_eq!(other.recipe.output_path, records[1].output_path);
        assert!(other.retryable());
    }

    #[test]
    fn storage_rechecks_the_claim_and_waiting_state_before_removal() {
        let root = tempfile::tempdir().unwrap();
        let service = desktop(root.path());
        let record = failed(&service, root.path());
        let id = &record.job_id;
        let entry = RetainedId::Download(id.clone());
        let cache = service.download_cache_root().join(id);
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join("sample.mp3"), [1; 500]).unwrap();
        let size = service.retained_jobs().unwrap()[0].bytes;
        assert!(size > 500);
        assert!(service.clear_saved_download(id).is_err());
        service.download_queue().unwrap().active = Some(id.clone());
        assert!(service.retained_jobs().unwrap().is_empty());
        assert!(service.delete_retained(&entry).is_err());
        assert!(service.retry_download(id).is_err());
        service.download_queue().unwrap().active = None;
        service.retry_download(id).unwrap();
        assert!(service.delete_retained(&entry).is_err());
        assert!(cache.join("sample.mp3").exists());
        assert!(service.retained_jobs().unwrap().is_empty());
        let stopped = service.cancel_waiting_download(id).unwrap();
        assert!(stopped.retryable());
        assert_start_rejected(&service, id);
        assert_eq!(service.retained_jobs().unwrap().len(), 1);
        assert!(service.retry_download(id).unwrap().waiting());
    }

    #[test]
    fn storage_removal_releases_the_review_for_a_new_download() {
        let root = tempfile::tempdir().unwrap();
        let service = desktop(root.path());
        let review = song("Retained");
        let first = queue(&service, &review, root.path().join("First"));
        let id = first.recipe.job_id;
        service.cancel_waiting_download(&id).unwrap();
        let retained = service.retained_jobs().unwrap().pop().unwrap();
        assert_eq!(retained.id, RetainedId::Download(id.clone()));
        service.delete_retained(&retained.id).unwrap();
        assert!(!service
            .download_queue()
            .unwrap()
            .by_review
            .contains_key(&review.identity()));
        let next = queue(&service, &review, root.path().join("Next"));
        assert_ne!(next.recipe.job_id, id);
        assert_eq!(service.downloads().unwrap().len(), 1);
    }

    #[test]
    fn storage_includes_dismissed_jobs_without_touching_outputs_or_following_links() {
        let root = tempfile::tempdir().unwrap();
        let service = desktop(root.path());
        let record = failed(&service, root.path());
        let cache = service.download_cache_root().join(&record.job_id);
        fs::create_dir_all(&cache).unwrap();
        let archive = root.path().join("Music.zip");
        fs::write(&archive, [1; 50000]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&archive, cache.join("external")).unwrap();
        let legacy = service.jobs_root().join("legacy");
        let mut previous = Recovery::new(
            "legacy".into(),
            record.plan.clone(),
            archive.to_string_lossy().into(),
        );
        previous.save(&legacy).unwrap();
        service.dismiss_recovery("legacy").unwrap();
        let entries = service.retained_jobs().unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().all(|entry| entry.bytes < 50000));
        let legacy_id = RetainedId::Legacy("legacy".into());
        let lease = service.recovery_lease().unwrap();
        assert!(service.delete_retained(&legacy_id).is_err());
        drop(lease);
        for entry in entries {
            service.delete_retained(&entry.id).unwrap();
        }
        assert!(!cache.exists() && !legacy.exists());
        assert!(service.downloads().unwrap().is_empty());
        assert_eq!(fs::metadata(archive).unwrap().len(), 50000);
    }

    #[test]
    fn saved_downloads_survive_restart_and_removal_preserves_the_output() {
        let root = tempfile::tempdir().unwrap();
        let service = desktop(root.path());
        let path = root.path().join("First.mp3");
        let queued = queue(&service, &song("First"), root.path().join("First"));
        let mut recipe = queued.recipe;
        let id = recipe.job_id.clone();
        let entry = service.download_path(&id).unwrap();
        let work = service.download_cache_root().join(&id);
        fs::create_dir_all(&work).unwrap();
        fs::write(&path, b"output").unwrap();
        let mut output = ExportResult {
            output_path: path.display().to_string(),
            output_kind: OutputKind::File,
            playlist_path: None,
            track_count: 1,
            album_save: None,
            warnings: vec![],
        };
        assert!(finish(&entry, &work, &mut recipe, &mut output));
        assert!(!work.exists());
        assert!(service.retry_download(&id).is_err());
        drop(service);

        let service = desktop(root.path());
        let completed = service.downloads().unwrap().pop().unwrap();
        assert!(completed.saved() && completed.can_reveal);
        assert_eq!(completed.recipe.output_path, path.to_string_lossy());
        fs::remove_file(entry.join(RECEIPT)).unwrap();
        let fallback = service.downloads().unwrap().pop().unwrap();
        assert!(fallback.saved());
        assert!(!fallback.retryable() && !fallback.can_reveal);
        assert_start_rejected(&service, &id);
        let leftover = service.download_cache_root().join(&id);
        fs::create_dir_all(&leftover).unwrap();
        assert!(service.clear_saved_download(&id).is_err());
        service
            .delete_retained(&RetainedId::Leftover(id.clone()))
            .unwrap();
        assert!(!leftover.exists());
        assert!(service.downloads().unwrap()[0].saved());
        service.clear_saved_download(&id).unwrap();
        assert!(service.downloads().unwrap().is_empty());
        assert_eq!(fs::read(path).unwrap(), b"output");
    }
}
