//! Storage cleanup and history have separate targets and confirmation steps.
use super::{DownloadAction as Action, DownloadSurface};
use crate::app::{focus, persistence, App, Message};
use iced::{widget::operation, Task};
use jacket_desktop::RetainedId;

pub(crate) enum Cleanup {
    History(Vec<String>),
    Retained(RetainedId),
}

impl App {
    pub(super) fn cleanup_downloads(&mut self, action: Action) -> Task<Message> {
        let downloads = &mut self.downloads;
        match action {
            Action::Storage if !downloads.measuring && !downloads.writing() => {
                downloads.error = None;
                downloads.repair = None;
                downloads.confirm = None;
                if self.example {
                    downloads.storage = Some(vec![jacket_desktop::RetainedJob {
                        id: RetainedId::Download("example-2".into()),
                        title: "Along the River".into(),
                        age: std::time::Duration::from_secs(720),
                        bytes: 32_400_000,
                    }]);
                    return operation::focus("downloads-back");
                }
                let Some(desktop) = self.desktop.clone() else {
                    return Task::none();
                };
                downloads.storage = Some(vec![]);
                downloads.measuring = true;
                return Task::batch([
                    operation::focus("downloads-back"),
                    persistence::background(
                        move || desktop.retained_jobs(),
                        |result| Message::Downloads(Action::Measured(result)),
                    ),
                ]);
            }
            Action::Measured(result) => {
                downloads.measuring = false;
                if let Some(jobs) = &mut downloads.storage {
                    match result {
                        Ok(entries) => *jobs = entries,
                        Err(error) => downloads.error = Some(error),
                    }
                }
            }
            Action::ClearHistory if !downloads.writing() => {
                let ids = downloads
                    .items
                    .iter()
                    .filter(|item| downloads.group(item) == super::Group::Saved)
                    .map(|item| item.recipe.job_id.clone())
                    .collect::<Vec<_>>();
                if !ids.is_empty() {
                    downloads.confirm = Some(Cleanup::History(ids));
                    return operation::focus("keep-downloads").chain(focus::reveal());
                }
            }
            Action::Delete(id) if !downloads.writing() => {
                if downloads
                    .storage
                    .as_ref()
                    .is_some_and(|jobs| jobs.iter().any(|job| job.id == id))
                {
                    downloads.confirm = Some(Cleanup::Retained(id));
                    return operation::focus("keep-downloads").chain(focus::reveal());
                }
            }
            Action::Keep => {
                let previous = downloads.confirm.take();
                let focus = match previous {
                    Some(Cleanup::History(_)) => "clear-history",
                    _ => "downloads-back",
                };
                return operation::focus(focus).chain(focus::reveal());
            }
            Action::Confirm if !downloads.writing() && !self.example && !self.close_after_job => {
                let Some(desktop) = self.desktop.clone() else {
                    return Task::none();
                };
                let Some(target) = downloads.confirm.take() else {
                    return Task::none();
                };
                downloads.cleaning = true;
                downloads.error = None;
                return match target {
                    Cleanup::History(ids) => persistence::background(
                        move || {
                            Ok(ids
                                .into_iter()
                                .map(|id| {
                                    let result = desktop.clear_saved_download(&id);
                                    (id, result)
                                })
                                .collect())
                        },
                        |result| Message::Downloads(Action::Cleared(result)),
                    ),
                    Cleanup::Retained(id) => {
                        let key = id.clone();
                        persistence::background(
                            move || desktop.delete_retained(&key),
                            move |result| Message::Downloads(Action::Deleted(id, result)),
                        )
                    }
                };
            }
            Action::Cleared(result) => {
                downloads.cleaning = false;
                match result {
                    Ok(results) => {
                        let mut cleared = std::collections::HashSet::new();
                        for (id, result) in results {
                            match result {
                                Ok(()) => {
                                    downloads.forget_reveal(&id);
                                    cleared.insert(id);
                                }
                                Err(error) => {
                                    downloads.error =
                                        Some(format!("Couldn’t clear all saved entries. {error}"))
                                }
                            }
                        }
                        downloads
                            .items
                            .retain(|item| !cleared.contains(&item.recipe.job_id));
                    }
                    Err(error) => downloads.error = Some(error),
                }
            }
            Action::Deleted(id, result) => {
                downloads.cleaning = false;
                match result {
                    Ok(()) => {
                        if let Some(jobs) = &mut downloads.storage {
                            jobs.retain(|job| job.id != id);
                        }
                        match id {
                            RetainedId::Download(id) => {
                                downloads.items.retain(|item| item.recipe.job_id != id)
                            }
                            RetainedId::Legacy(id)
                                if self.recovery.as_ref().is_some_and(|job| job.job_id == id) =>
                            {
                                self.recovery = None;
                            }
                            _ => {}
                        }
                    }
                    Err(error) => {
                        downloads.error = Some(format!("Couldn’t remove temporary files. {error}"))
                    }
                }
            }
            _ => return Task::none(),
        }
        if downloads.surface == DownloadSurface::Page {
            return operation::focus("downloads-back");
        }
        Task::none()
    }
}
