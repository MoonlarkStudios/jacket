use super::catalog::Catalog;
use super::persistence;
use super::state::SuspendedReview;
use super::{App, Message, Panel};
use iced::{widget::operation, Task};
use jacket_core::{Review, SourceIntent};

impl App {
    pub(super) fn change_review(
        &mut self,
        change: impl FnOnce(&mut Review) -> Result<(), String>,
    ) -> Task<Message> {
        if self.panel.inline_editor() {
            return Task::none();
        }
        if let Some(review) = &mut self.review {
            if let Err(error) = change(review) {
                self.error = Some(error);
                return Task::none();
            }
        }
        self.autosave()
    }

    pub(super) fn autosave(&mut self) -> Task<Message> {
        if self.current_selected() {
            return Task::batch([self.save_picks(), self.restore_scroll()]);
        }
        if self.example {
            return self.restore_scroll();
        }
        if let (Some(desktop), Some(review)) = (self.desktop.clone(), &self.review) {
            let draft = review.draft();
            self.save_pending += 1;
            let identity = review.identity();
            return Task::batch([
                persistence::background(
                    move || persistence::persist_review(&desktop, draft),
                    move |result| Message::Saved(identity, result),
                ),
                self.restore_scroll(),
            ]);
        }
        Task::none()
    }

    pub(super) fn prepare_preview(&mut self) -> Result<(), String> {
        let review = self
            .review
            .as_ref()
            .ok_or("Find a song or collection first.")?;
        let plan = review.plan(self.auth.clone())?;
        self.preview = Some(audio_engine::preview_export(&plan).map_err(|e| e.to_string())?);
        self.preview_cover = None;
        self.pending_plan = Some(plan);
        self.panel = Panel::Preview;
        Ok(())
    }

    pub(super) fn close(&mut self) -> Task<Message> {
        self.close_after_job = true;
        if self.job.is_some()
            || self.catalog_job.is_some()
            || self.selection.saving
            || self.selection.looking_up()
            || self.downloads.active().is_some()
            || self.downloads.writing()
            || self.dialog_open
            || self.loading
            || self.save_pending > 0
            || self.appearance_saving
        {
            return Task::none();
        }
        self.dialog_open = true;
        if !self.example {
            if let Some(desktop) = self.desktop.clone() {
                let draft = self
                    .review
                    .as_ref()
                    .filter(|_| self.needs_standalone_save())
                    .map(Review::draft);
                let appearance = self.appearance_valid.then(|| self.appearance.clone());
                let retry = self
                    .selection
                    .save_error
                    .as_ref()
                    .map(|_| self.selection.snapshot());
                return persistence::background(
                    move || {
                        if let Some(snapshot) = retry {
                            snapshot
                                .save(&desktop)
                                .map_err(|e| format!("Couldn’t save selection. {e}"))?;
                        }
                        persistence::persist_before_close(&desktop, draft, appearance)
                    },
                    Message::CloseReady,
                );
            }
        }
        Task::done(Message::CloseReady(Ok(())))
    }

    pub(super) fn suspend_review(&mut self) -> SuspendedReview {
        self.preview = None;
        self.preview_cover = None;
        self.pending_plan = None;
        SuspendedReview {
            review: self.review.take(),
            destination: std::mem::take(&mut self.destination),
            url: self.url.clone(),
            cover: self.cover.take(),
            source_cover: self.source_cover.take(),
            source_cover_error: self.source_cover_error.take(),
            track_scroll: self.track_scroll,
            result: self.result.take(),
            appearance: self.appearance.clone(),
        }
    }

    pub(super) fn restore_review(&mut self, previous: SuspendedReview) {
        self.review = previous.review;
        self.destination = previous.destination;
        self.url = previous.url;
        self.source_error = None;
        self.cover = previous.cover;
        self.source_cover = previous.source_cover;
        self.raster_refresh_pending = true;
        self.source_cover_error = previous.source_cover_error;
        self.preview_cover_error = None;
        self.crop_source = None;
        self.track_scroll = previous.track_scroll;
        self.result = previous.result;
        self.appearance = previous.appearance;
        if let Ok(theme) = self.appearance.theme.resolve(self.theme.revision + 1) {
            self.theme = theme;
        }
        self.preview = None;
        self.preview_cover = None;
        self.pending_plan = None;
    }

    pub(super) fn clear_review(&mut self) {
        self.selection.dismiss_removal();
        self.catalog.clear_album_review();
        self.editor = None;
        self.collection_editor_anchor = None;
        self.arranged_track = None;
        self.track_position = None;
        self.raster_refresh_pending = false;
        self.review = None;
        self.destination = Default::default();
        self.invalidate_album_scan();
        self.url.clear();
        self.source_error = None;
        self.cover = None;
        self.source_cover = None;
        self.source_cover_error = None;
        self.preview_cover_error = None;
        self.crop_source = None;
        self.track_scroll = 0.0;
        self.track_viewport_height = 0.0;
        self.result = None;
        self.preview = None;
        self.preview_cover = None;
        self.pending_plan = None;
        self.save_failed = false;
    }

    /// Restart at the Find music screen, asking first if edits would be lost.
    pub(super) fn start_over(&mut self) -> Task<Message> {
        if self.example {
            // A standalone example has no live session to return to.
            let Some(previous) = self.example_previous.take() else {
                return self.go_home();
            };
            self.example = false;
            self.restore_review(previous);
        }
        if self.needs_standalone_save() {
            self.downloads.dismiss();
            self.panel = Panel::StartOver;
            return Task::none();
        }
        self.go_home()
    }

    pub(super) fn discard_and_go_home(&mut self) -> Task<Message> {
        let (Some(desktop), Some(review)) = (self.desktop.clone(), &self.review) else {
            return self.go_home();
        };
        let identity = review.identity();
        self.dialog_open = true;
        persistence::background(
            move || desktop.discard_review(&identity.session_id, identity.revision + 1),
            Message::ReviewDiscarded,
        )
    }

    /// Selected albums and queued downloads outlive the workflow being reset.
    pub(super) fn go_home(&mut self) -> Task<Message> {
        let save = if self.current_selected() {
            self.save_picks()
        } else {
            Task::none()
        };
        self.selection.leave();
        self.downloads.dismiss();
        self.clear_review();
        self.panel = Panel::Workspace;
        self.intent = SourceIntent::Song;
        self.error = None;
        self.notice = None;
        let mut media = std::mem::take(&mut self.catalog.media);
        media.clear_release_artwork();
        self.catalog = Catalog::new(true);
        self.catalog.media = media;
        Task::batch([
            save,
            operation::scroll_to(
                super::CATALOG_SCROLL_ID,
                iced::widget::scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
            ),
            operation::focus("album-search"),
        ])
    }

    pub(super) fn finish_resumed_review(&mut self, success: bool) {
        if let Some((mut previous, identity)) = self.resumed_previous.take() {
            if success
                && previous.review.as_ref().is_some_and(|review| {
                    identity.as_ref().is_some_and(|exported| {
                        review.identity().session_id == exported.session_id
                            && review.identity().revision <= exported.revision
                    })
                })
            {
                previous.review = None;
                previous.cover = None;
                previous.source_cover = None;
            }
            self.restore_review(previous);
        } else if success {
            self.clear_review();
        }
    }

    pub(super) fn save_appearance(&mut self) -> Task<Message> {
        if self.example {
            return Task::none();
        }
        // Explicit settings changes authorize replacing a failed restored preference.
        self.appearance_valid = true;
        self.appearance_dirty = true;
        self.flush_appearance()
    }

    pub(super) fn flush_appearance(&mut self) -> Task<Message> {
        if self.appearance_saving || !self.appearance_dirty || self.example {
            return Task::none();
        }
        if let Some(desktop) = self.desktop.clone() {
            self.appearance_saving = true;
            self.appearance_dirty = false;
            let prefs = self.appearance.clone();
            return persistence::background(
                move || persistence::write_appearance(&desktop, &prefs),
                Message::AppearanceSaved,
            );
        }
        Task::none()
    }
}
