//! Resolve selected sources lazily and check organized albums before admission.
use super::{Prepared, SelectionAction, Source};
use crate::app::{destination, persistence, App, Message};
use audio_engine::Inspection;
use iced::Task;
use jacket_core::Review;
use jacket_desktop::{DownloadDestination, Event, Job, SelectionLookup};
use std::sync::Arc;

enum Lookup {
    Ready(Inspection),
    Pending(Job),
}

impl App {
    pub(super) fn prepare_pick(&mut self, id: String, inspection: Result<Inspection, String>) {
        let result = inspection.and_then(|inspection| {
            let pick = self
                .selection
                .items
                .iter_mut()
                .find(|pick| pick.id == id)
                .ok_or("This item is no longer selected.")?;
            if pick.draft.is_none() {
                let review = pick.inspect(inspection, &self.defaults)?;
                pick.draft = Some(Arc::new(review.draft()));
            }
            Ok(())
        });
        match result {
            Ok(()) => self.plan_pick(&id),
            Err(error) => {
                self.selection.prepared.insert(id, Err(error));
            }
        }
    }

    pub(super) fn plan_pick(&mut self, id: &str) {
        let Some(pick) = self.selection.items.iter().find(|pick| pick.id == id) else {
            return;
        };
        let plan = |review: &Review| {
            // Use the current access settings only at submission.
            let plan = review.plan(Default::default())?;
            let destination = self.resolve_destination(review, &plan, pick.once.as_deref());
            let checking = !self.example
                && matches!(&destination,
                Ok(Some(DownloadDestination::Organized(output))) if output.album_stems().is_some());
            Ok(Prepared {
                identity: review.identity(),
                plan,
                destination,
                checking,
                kept: None,
            })
        };
        let result = match &self.review {
            Some(review) if review.identity().session_id == id => plan(review),
            _ => pick.review().and_then(|review| plan(&review)),
        };
        self.selection.prepared.insert(id.to_owned(), result);
    }

    // Scan one library at a time off the UI thread. A closed or revised row
    // invalidates its request even if the same session is opened again.
    pub(in crate::app) fn scan_selection(&mut self) -> Task<Message> {
        if !self.showing_selection() || self.selection.scan.is_some() || self.close_after_job {
            return Task::none();
        }
        let Some(item) = self
            .selection
            .prepared
            .values()
            .flatten()
            .find(|item| item.checking)
        else {
            return Task::none();
        };
        let Ok(Some(DownloadDestination::Organized(output))) = &item.destination else {
            return Task::none();
        };
        let plan = item.plan.clone();
        let output = output.clone();
        self.selection.generation = self.selection.generation.wrapping_add(1);
        let token = self.selection.generation;
        self.selection.scan = Some((token, item.identity.session_id.clone()));
        persistence::background(
            move || destination::scan_album(&plan, &output).map(|preview| preview.kept()),
            move |result| Message::Selection(SelectionAction::Scanned(token, result)),
        )
    }

    fn lookup_pick(&self, source: &Source) -> Result<Lookup, String> {
        let lookup = match source {
            Source::Song(song) if !song.needs_details() => {
                return song.inspection().map(Lookup::Ready)
            }
            Source::Song(song) => SelectionLookup::Song(song.clone()),
            Source::Album { id, .. } => {
                if let Some(album) = self.catalog.album().filter(|album| &album.id == id) {
                    return Ok(Lookup::Ready(album.inspection.clone()));
                }
                SelectionLookup::Album(id.clone())
            }
            Source::Link(url) => SelectionLookup::Link(url.clone()),
        };
        self.desktop
            .as_ref()
            .ok_or("Music lookup is unavailable.")?
            .lookup_selection(lookup, self.auth.clone())
            .map(Lookup::Pending)
    }

    /// Drain cancelled workers before starting another lookup. Only a live
    /// occurrence may receive the result, including after closing and reopening.
    pub(in crate::app) fn tick_selection(&mut self) {
        if let Some((_, job)) = &mut self.selection.job {
            for _ in 0..64 {
                let inspection = match job.poll() {
                    None => return,
                    Some(Event::Track(_)) => continue,
                    Some(Event::Inspected(inspection)) => Ok(inspection),
                    Some(Event::Failed(error)) if error.trim_end().ends_with(':') => {
                        Err("Couldn’t load this link. Check the source or retry.".into())
                    }
                    Some(Event::Failed(error)) => Err(error),
                    Some(_) => Err("Unexpected result while looking up music.".into()),
                };
                let (Some(id), _) = self.selection.job.take().expect("active lookup") else {
                    break;
                };
                if self.showing_selection()
                    && self
                        .selection
                        .items
                        .iter()
                        .any(|pick| pick.id == id && !pick.editable())
                {
                    self.prepare_pick(id, inspection);
                }
                break;
            }
        }
        if !self.showing_selection() || self.selection.job.is_some() || self.close_after_job {
            return;
        }
        while let Some(pick) = self
            .selection
            .items
            .iter()
            .find(|pick| !self.selection.prepared.contains_key(&pick.id))
        {
            let id = pick.id.clone();
            if pick.draft.is_some() {
                self.plan_pick(&id);
                continue;
            }
            match self.lookup_pick(&pick.source) {
                Ok(Lookup::Pending(job)) => {
                    self.selection.job = Some((Some(id), job));
                    return;
                }
                Ok(Lookup::Ready(inspection)) => self.prepare_pick(id, Ok(inspection)),
                Err(error) => self.prepare_pick(id, Err(error)),
            }
        }
    }
}
