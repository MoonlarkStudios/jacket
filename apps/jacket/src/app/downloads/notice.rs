//! In-session feedback for individual saves and explicit Queue all submissions.
use super::Downloads;
use audio_engine::OutputKind;
use jacket_desktop::Download;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

pub(crate) struct Notice {
    pub title: String,
    pub detail: Option<String>,
    pub reveal: Option<(String, OutputKind)>,
    pub warning: bool,
    pub(super) expires: Instant,
}

impl Notice {
    fn new(title: String) -> Self {
        Self {
            title,
            detail: None,
            reveal: None,
            warning: false,
            expires: Instant::now() + Duration::from_secs(8),
        }
    }

    fn single(item: &Download) -> Self {
        let recipe = &item.recipe;
        let name = match (recipe.plan.output_kind, recipe.plan.tracks.as_slice()) {
            (OutputKind::File, [track]) => &track.metadata.title,
            _ => &recipe.plan.title,
        };
        if item.waiting() {
            return Self {
                detail: Some(recipe.output_path.clone()),
                ..Self::new(format!("Queued {name}"))
            };
        }
        if !item.saved() {
            if recipe.progress.stage == "cancelled" {
                return Self::new(format!("Cancelled {name}"));
            }
            return Self {
                warning: true,
                ..Self::new(format!("{name} needs attention"))
            };
        }
        let result = item.result.as_ref();
        let warning = result.is_some_and(|output| !output.warnings.is_empty());
        let summary = result.and_then(|output| output.album_save.as_ref());
        let title = if warning {
            format!("{name} saved with warnings")
        } else if let Some(album) = summary {
            format!(
                "{name} · {} added · {} already there",
                album.added, album.kept
            )
        } else {
            format!("{name} saved")
        };
        Self {
            detail: Some(recipe.output_path.clone()),
            reveal: (item.can_reveal && !warning)
                .then(|| (recipe.job_id.clone(), recipe.plan.output_kind)),
            warning,
            ..Self::new(title)
        }
    }
}

// Keep counts even if earlier receipts are cleared before the last job finishes.
// The same source URL can occur several times, each with its own job ID.
#[derive(Default)]
pub(super) struct Batch {
    pending: BTreeSet<String>,
    saved: usize,
    stopped: BTreeSet<String>,
    failed: BTreeSet<String>,
    warnings: usize,
}

impl Batch {
    fn record(&mut self, item: &Download) {
        if item.saved() {
            self.saved += 1;
            if item
                .result
                .as_ref()
                .is_some_and(|output| !output.warnings.is_empty())
            {
                self.warnings += 1;
            }
        } else if item.recipe.progress.stage == "cancelled" {
            self.stopped.insert(item.recipe.job_id.clone());
        } else {
            self.failed.insert(item.recipe.job_id.clone());
        }
    }

    fn summary(&self) -> Notice {
        let mut parts = Vec::new();
        if self.saved > 0 {
            parts.push(format!("{} saved", self.saved));
        }
        if !self.failed.is_empty() {
            let verb = if self.failed.len() == 1 {
                "needs"
            } else {
                "need"
            };
            parts.push(format!("{} {verb} attention", self.failed.len()));
        }
        if !self.stopped.is_empty() {
            parts.push(format!("{} cancelled", self.stopped.len()));
        }
        if !self.pending.is_empty() {
            parts.push(format!("{} remaining", self.pending.len()));
        }
        Notice {
            warning: !self.failed.is_empty() || self.warnings > 0,
            detail: (self.warnings > 0).then(|| format!("Saved with warnings · {}", self.warnings)),
            ..Notice::new(parts.join(" · "))
        }
    }
}

impl Downloads {
    pub fn notice(&self) -> Option<&Notice> {
        self.notice.as_ref()
    }

    pub(super) fn forget_reveal(&mut self, id: &str) {
        if self
            .notice()
            .and_then(|n| n.reveal.as_ref())
            .is_some_and(|(target, _)| target == id)
        {
            self.notice = None;
        }
    }

    pub(super) fn announce_retry(&mut self, id: &str) {
        for batch in &mut self.batches {
            if batch.failed.remove(id) || batch.stopped.remove(id) {
                batch.pending.insert(id.to_owned());
                self.notice = Some(batch.summary());
                return;
            }
        }
        self.notice = self.find_item(id).map(Notice::single);
    }

    pub(in crate::app) fn announce_submission(&mut self, ids: Vec<String>) {
        if ids.len() == 1 {
            self.notice = self.find_item(&ids[0]).map(Notice::single);
            return;
        }
        let mut batch = Batch::default();
        for id in ids {
            if let Some(item) = self.find_item(&id) {
                if item.waiting() || self.active() == Some(&id) {
                    batch.pending.insert(id);
                } else {
                    batch.record(item);
                }
            }
        }
        self.notice = Some(
            if batch.pending.len() > 1
                && batch.saved == 0
                && batch.failed.is_empty()
                && batch.stopped.is_empty()
            {
                Notice::new(format!("Queued {} downloads", batch.pending.len()))
            } else {
                batch.summary()
            },
        );
        if !batch.pending.is_empty() {
            self.batches.push(batch);
        }
    }

    fn find_item(&self, id: &str) -> Option<&Download> {
        self.items
            .binary_search_by(|item| item.recipe.job_id.as_str().cmp(id))
            .ok()
            .map(|index| &self.items[index])
    }

    pub(super) fn announce_outcome(&mut self, id: &str) {
        let Some(item) = self.items.iter().find(|item| item.recipe.job_id == id) else {
            return;
        };
        self.notice = Some(
            if let Some(index) = self
                .batches
                .iter()
                .position(|batch| batch.pending.contains(id))
            {
                let batch = &mut self.batches[index];
                batch.pending.remove(id);
                batch.record(item);
                let notice = batch.summary();
                if batch.pending.is_empty() {
                    self.batches.remove(index);
                }
                notice
            } else {
                Notice::single(item)
            },
        );
    }
}
