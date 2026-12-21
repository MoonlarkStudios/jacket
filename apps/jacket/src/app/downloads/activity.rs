//! The popover and full page share ordering, state and progress.
use super::{DownloadSurface, Downloads};
use jacket_desktop::Download;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Group {
    Active,
    Attention,
    Waiting,
    Stopped,
    Saved,
}

impl Group {
    pub const ORDER: [Self; 5] = [
        Self::Active,
        Self::Attention,
        Self::Waiting,
        Self::Stopped,
        Self::Saved,
    ];

    pub fn heading(self) -> &'static str {
        match self {
            Self::Active => "Downloading",
            Self::Attention => "Needs attention",
            Self::Waiting => "Up next",
            Self::Stopped => "Cancelled",
            Self::Saved => "Saved",
        }
    }
}

impl Downloads {
    pub fn current(&self) -> Option<&str> {
        self.active().or(self.sample_active.as_deref())
    }

    pub fn current_progress(&self) -> Option<&audio_engine::ProgressEvent> {
        let id = self.current()?;
        self.items
            .iter()
            .find(|item| item.recipe.job_id == id)
            .map(|item| &item.recipe.progress)
    }

    pub fn group(&self, item: &Download) -> Group {
        if self.current() == Some(&item.recipe.job_id) {
            Group::Active
        } else if item.saved() {
            Group::Saved
        } else if item.waiting() {
            Group::Waiting
        } else if item.recipe.progress.stage == "cancelled" {
            Group::Stopped
        } else {
            Group::Attention
        }
    }

    pub fn count(&self, group: Group) -> usize {
        self.items
            .iter()
            .filter(|item| self.group(item) == group)
            .count()
    }

    pub fn ordered(&self) -> impl Iterator<Item = &Download> {
        Group::ORDER.into_iter().flat_map(move |group| {
            let mut items = self.items.iter();
            std::iter::from_fn(move || {
                if group == Group::Waiting {
                    items.find(|item| self.group(item) == group)
                } else {
                    items.rfind(|item| self.group(item) == group)
                }
            })
        })
    }

    pub fn position(&self) -> Option<(usize, usize)> {
        self.current()?;
        let total = self.finished_in_run + self.outstanding();
        (total > 1).then_some((self.finished_in_run + 1, total))
    }

    pub(in crate::app) fn example(&mut self, surface: DownloadSurface) {
        use audio_engine::{ArtworkMode, AudioFormat, AuthOptions, ProgressEvent};
        use jacket_desktop::recovery::Recovery;
        for (id, title, stage) in [
            ("example-1", "The Quiet Between", "complete"),
            ("example-2", "Along the River", "failed"),
            ("example-3", "Room to breathe", "downloading"),
            ("example-4", "Northbound", "queued"),
        ] {
            let mut plan = jacket_core::Review::new(crate::example::album(), AudioFormat::Mp3)
                .plan(AuthOptions::default())
                .expect("fictional album has a valid plan");
            plan.title = title.into();
            plan.artwork_mode = ArtworkMode::Shared;
            plan.shared_artwork_url = Some("https://i.ytimg.com/example.jpg".into());
            let mut recipe =
                Recovery::new(id.into(), plan, format!("Music/The Paper Trails/{title}"));
            recipe.progress.stage = stage.into();
            if stage == "failed" {
                recipe.error =
                    Some("The connection dropped. Try again when you’re back online.".into());
            } else if stage == "downloading" {
                recipe.progress = ProgressEvent {
                    stage: stage.into(),
                    message: "Downloading Small hours".into(),
                    completed: 2,
                    total: 5,
                };
                self.sample_active = Some(id.into());
                self.finished_in_run = 2;
            }
            self.insert(Download {
                recipe,
                result: None,
                can_reveal: stage == "complete",
            });
        }
        self.surface = surface;
    }
}
