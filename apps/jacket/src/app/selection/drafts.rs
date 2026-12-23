//! A pick is either an unresolved source or a snapshot of an editable session.
//! Only the focused Review receives edits. Persist snapshots without export plans.
use super::{Pick, Removal, Source, MAX_PICKS};
use crate::app::{download_settings::DownloadSettings, App, CatalogAction, Message, Panel};
use audio_engine::Inspection;
use iced::{widget::operation, Task};
use jacket_core::{CompletionIdentity, Review};
use jacket_desktop::catalog::SearchKind;
use std::sync::Arc;

impl Pick {
    pub fn editable(&self) -> bool {
        self.draft.is_some()
    }

    pub fn track_count(&self) -> usize {
        self.draft
            .as_ref()
            .map_or(0, |draft| draft.inspection.tracks.len())
    }

    pub fn has_tracks(&self) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| !draft.selected.is_empty())
    }

    pub fn overridden(&self) -> bool {
        self.once.is_some()
    }

    pub(super) fn inspect(
        &self,
        inspection: Inspection,
        defaults: &DownloadSettings,
    ) -> Result<Review, String> {
        if self.editable() {
            return self.review();
        }
        let session = uuid::Uuid::parse_str(&self.id).map_err(|_| "Invalid selection ID.")?;
        let mut review = Review::for_session(session, inspection, defaults.format.into());
        review.preferences.destination = Some(defaults.review_location());
        Ok(review)
    }

    pub(super) fn review(&self) -> Result<Review, String> {
        let draft = self.draft.as_deref().ok_or("Still looking up this item.")?;
        Review::from_draft(draft.clone())
    }

    pub(super) fn consumed_by(&self, identity: &CompletionIdentity) -> bool {
        self.id == identity.session_id
            && self
                .draft
                .as_ref()
                .is_none_or(|draft| draft.revision <= identity.revision)
    }
}

impl Source {
    fn key(&self) -> Option<(SearchKind, &str)> {
        match self {
            Source::Song(song) => Some((SearchKind::Songs, &song.id)),
            Source::Album { id, .. } => Some((SearchKind::Albums, id)),
            Source::Link(_) => None,
        }
    }
}

impl App {
    pub fn current_selected(&self) -> bool {
        self.review.as_ref().is_some_and(|review| {
            let id = review.identity().session_id;
            self.selection.items.iter().any(|pick| pick.id == id)
        })
    }

    pub fn active_source(&self) -> Option<&Source> {
        let (id, source) = self.selection.active.as_ref()?;
        (self.review.as_ref()?.identity().session_id == *id).then_some(source)
    }

    // Opening a catalog page is inert. Explicit edits and existing standalone
    // reviews retain the single-review autosave and replacement safeguards.
    pub(in crate::app) fn needs_standalone_save(&self) -> bool {
        !self.current_selected()
            && self.review.as_ref().is_some_and(|review| {
                self.active_source().is_none()
                    || review.identity().revision > 1
                    || self.destination.once.is_some()
            })
    }

    pub(in crate::app) fn capture_selected(&mut self) {
        let Some(review) = &self.review else { return };
        let identity = review.identity();
        if let Some(pick) = self
            .selection
            .items
            .iter_mut()
            .find(|pick| pick.id == identity.session_id)
        {
            if pick.once != self.destination.once
                || pick
                    .draft
                    .as_ref()
                    .is_none_or(|draft| draft.revision != identity.revision)
            {
                pick.draft = Some(Arc::new(review.draft()));
                pick.once.clone_from(&self.destination.once);
                self.selection.prepared.remove(&identity.session_id);
                if self
                    .selection
                    .scan
                    .as_ref()
                    .is_some_and(|(_, id)| id == &identity.session_id)
                {
                    self.selection.scan = None;
                }
                if self.selection.in_sidebar() {
                    self.plan_pick(&identity.session_id);
                }
            }
        }
    }

    pub(in crate::app) fn consume_pick(&mut self, identity: &CompletionIdentity) -> bool {
        self.selection.dismiss_removal();
        self.capture_selected();
        if self
            .selection
            .items
            .iter()
            .any(|pick| pick.consumed_by(identity))
        {
            self.selection.remove(&identity.session_id);
            return true;
        }
        false
    }

    pub(super) fn remove_pick(&mut self, id: &str) -> Task<Message> {
        self.capture_selected();
        let Some((index, pick)) = self.selection.remove(id) else {
            return Task::none();
        };
        // A still-open editor becomes an independent one-off. Its old session
        // may have been retired when the review was added to the selection.
        let mut detached_session = None;
        let mut detach = Task::none();
        if let Some(review) = self
            .review
            .as_mut()
            .filter(|r| r.identity().session_id == id)
        {
            review.detach();
            let session = review.identity().session_id;
            self.selection.active = Some((session.clone(), pick.source.clone()));
            detached_session = Some(session);
            if self.needs_standalone_save() {
                detach = self.autosave();
            }
        }
        self.selection.removed = Some(Removal {
            index,
            pick,
            detached_session,
        });
        self.selection.error = None;
        self.selection.pending_edit = None;
        let close = if self.selection.items.is_empty() && self.panel == Panel::Selection {
            self.close_selection()
        } else {
            Task::none()
        };
        // The action becomes focusable once any standalone save finishes.
        let focus = Task::batch([close, detach]).chain(operation::focus("undo-selection-removal"));
        Task::batch([self.save_picks(), focus])
    }

    pub(super) fn undo_removal(&mut self) -> Task<Message> {
        let Some(Removal {
            index,
            mut pick,
            detached_session,
        }) = self.selection.removed.take()
        else {
            return Task::none();
        };
        if let Some(session) = detached_session {
            // Rejoin the current review, including any edits made since removal.
            // added_pick captures it before the selection snapshot is saved.
            if self
                .review
                .as_ref()
                .is_none_or(|r| r.identity().session_id != session)
            {
                return Task::none();
            }
            pick.id = session;
            pick.draft = None;
            if self.selection.pending_edit.take().is_some() {
                self.selection.error = None;
            }
        }
        self.selection.items.insert(index, pick);
        let save = self.added_pick();
        let focus = if self.showing_selection() {
            "selection-back"
        } else {
            "review-selection"
        };
        Task::batch([save, operation::focus(focus)])
    }

    pub(in crate::app) fn toggle_current(&mut self) -> Task<Message> {
        let Some(review) = &self.review else {
            return Task::none();
        };
        let id = review.identity().session_id;
        if self.current_selected() {
            return self.remove_pick(&id);
        }
        if self.selection.items.len() >= MAX_PICKS {
            self.error = Some(format!("Your selection holds up to {MAX_PICKS} items."));
            return Task::none();
        }
        let source = self
            .active_source()
            .cloned()
            .unwrap_or_else(|| Source::Link(review.inspection.source_url.clone()));
        self.selection.active = Some((id.clone(), source.clone()));
        self.selection.items.push(Pick {
            id,
            source,
            draft: None,
            once: None,
        });
        self.added_pick()
    }

    pub(in crate::app) fn same_source(&self, source: &Source) -> bool {
        source.key().is_some_and(|(kind, key)| {
            self.active_source()
                .is_some_and(|active| active.matches(kind, key))
        })
    }

    pub(in crate::app) fn open_catalog_review(
        &mut self,
        source: Source,
        inspection: Inspection,
        scroll: f32,
    ) -> Task<Message> {
        self.capture_selected();
        let pick = source.key().and_then(|(kind, key)| {
            self.selection
                .items
                .iter()
                .find(|pick| pick.source.matches(kind, key))
        });
        let once = pick.and_then(|pick| pick.once.clone());
        if self.same_source(&source) {
            self.track_scroll = scroll;
            self.catalog.visible = false;
            return self.restore_scroll();
        }
        let new;
        let occurrence = match pick {
            Some(pick) => pick,
            None => {
                new = Pick::new(source.clone());
                &new
            }
        };
        let review = match occurrence.inspect(inspection, &self.defaults) {
            Ok(review) => review,
            Err(error) => {
                self.catalog.error = Some(error);
                return Task::none();
            }
        };
        self.selection.active = Some((review.identity().session_id, source));
        self.install_review(review, scroll, once)
    }

    pub(super) fn edit_pick(&mut self, id: &str) -> Task<Message> {
        let Some(pick) = self.selection.items.iter().find(|pick| pick.id == id) else {
            return Task::none();
        };
        if self
            .review
            .as_ref()
            .is_some_and(|review| review.identity().session_id == id)
        {
            let close = if self.selection.in_sidebar() {
                Task::none()
            } else {
                self.close_selection()
            };
            if self.reviewing_catalog_album() || !self.catalog.visible {
                return close;
            }
            return Task::batch([close, self.update_catalog(CatalogAction::ReturnToReview)]);
        }
        if self.needs_standalone_save() {
            self.selection.error =
                Some("Keep the current edits in your selection and switch items?".into());
            self.selection.pending_edit = Some(id.to_owned());
            return Task::none();
        }
        let review = match pick.review() {
            Ok(review) => review,
            Err(error) => {
                self.selection.error = Some(error);
                return Task::none();
            }
        };
        let once = pick.once.clone();
        let album = match &pick.source {
            Source::Album { id, .. } => Some((id.clone(), review.inspection.clone())),
            _ => None,
        };
        self.selection.active = Some((id.to_owned(), pick.source.clone()));
        if !self.selection.in_sidebar() {
            self.selection.leave();
        }
        self.panel = Panel::Workspace;
        self.url = review.inspection.source_url.clone();
        self.remember_browse_position("review-selection".into());
        let install = self.install_review(review, 0.0, once);
        if let Some((id, inspection)) = album {
            Task::batch([install, self.show_selected_album(id, inspection)])
        } else {
            Task::batch([install, operation::focus("review-location")])
        }
    }
}
