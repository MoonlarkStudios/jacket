//! Corrections are staged until the person explicitly retries the job.
use super::{DownloadAction as Action, Group};
use crate::app::{
    destination::output_name, destination_dialog, focus, persistence, App, Message, Panel,
};
use iced::{widget::operation, Task};
use jacket_desktop::RetryChanges;
use std::path::PathBuf;

pub struct Repair {
    pub id: String,
    pub destination: Option<PathBuf>,
    pub current_access: bool,
}

impl App {
    /// Test the job being repaired even when a different page is open underneath.
    pub fn access_target(&self) -> Result<String, String> {
        if let Some(edit) = &self.downloads.repair {
            let item = self
                .downloads
                .items
                .iter()
                .find(|item| item.recipe.job_id == edit.id)
                .ok_or("This download is no longer available.")?;
            let url = &item.recipe.plan.source_url;
            jacket_core::SourceLink::parse(url)?;
            return Ok(url.clone());
        }
        Ok(jacket_core::SourceLink::parse(&self.url)?
            .target(self.intent)
            .to_owned())
    }

    pub(super) fn repair_download(&mut self, action: Action) -> Task<Message> {
        match action {
            Action::Repair(id) => {
                if !self.can_repair(&id) {
                    return Task::none();
                }
                self.downloads.error = None;
                self.downloads.repair = Some(Repair {
                    id,
                    destination: None,
                    current_access: false,
                });
                return operation::focus("retry-folder").chain(focus::reveal());
            }
            Action::DismissRepair => {
                if let Some(edit) = self.downloads.repair.take() {
                    self.downloads.error = None;
                    return operation::focus(format!("fix-{}", edit.id)).chain(focus::reveal());
                }
            }
            Action::ChooseFolder if !self.busy() => {
                let Some(edit) = &self.downloads.repair else {
                    return Task::none();
                };
                let id = edit.id.clone();
                self.dialog_open = true;
                return Task::perform(
                    destination_dialog::pick(
                        "Choose a folder for this download",
                        self.folders.downloads.clone(),
                        destination_dialog::Selection::Folder,
                    ),
                    move |result| Message::Downloads(Action::FolderPicked(id.clone(), result)),
                );
            }
            Action::FolderPicked(id, result) => {
                self.dialog_open = false;
                if let Some(edit) = self.downloads.repair.as_mut().filter(|edit| edit.id == id) {
                    match result {
                        Ok(Some(folder)) => {
                            if let Some(item) = self
                                .downloads
                                .items
                                .iter()
                                .find(|item| item.recipe.job_id == id)
                            {
                                let plan = &item.recipe.plan;
                                let name = if item.recipe.uses_music_folder() {
                                    output_name(plan.output_kind, &plan.title)
                                } else {
                                    std::path::Path::new(&item.recipe.output_path)
                                        .file_name()
                                        .and_then(|name| name.to_str())
                                        .map_or_else(
                                            || output_name(plan.output_kind, &plan.title),
                                            str::to_owned,
                                        )
                                };
                                edit.destination = Some(folder.join(name));
                                self.downloads.error = None;
                            }
                        }
                        Ok(None) => {}
                        Err(error) => self.downloads.error = Some(error),
                    }
                    return operation::focus("retry-folder").chain(focus::reveal());
                }
            }
            Action::Access if self.downloads.repair.is_some() && !self.busy() => {
                if let Some(edit) = self.downloads.repair.as_mut() {
                    // A new profile requires a fresh opt-in for this job.
                    edit.current_access = false;
                }
                return self.open_settings(Panel::Access);
            }
            Action::UseCurrentAccess => {
                if let Some(edit) = &mut self.downloads.repair {
                    edit.current_access = !edit.current_access;
                }
            }
            Action::Cancel(id) => {
                if self.example
                    || self.close_after_job
                    || self.downloads.updating(&id)
                    || !self
                        .downloads
                        .items
                        .iter()
                        .any(|item| item.recipe.job_id == id && item.waiting())
                {
                    return Task::none();
                }
                let Some(desktop) = self.desktop.clone() else {
                    return Task::none();
                };
                self.downloads.updating.insert(id.clone());
                let stored_id = id.clone();
                return persistence::background(
                    move || desktop.cancel_waiting_download(&stored_id).map(Box::new),
                    move |result| Message::Downloads(Action::Changed(id, result)),
                );
            }
            Action::Retry(id) => {
                let Some(desktop) = self.desktop.clone() else {
                    return Task::none();
                };
                if !self.can_repair(&id) || self.example {
                    return Task::none();
                }
                let mut changes = RetryChanges::default();
                if let Some(edit) = self.downloads.repair.as_ref().filter(|edit| edit.id == id) {
                    changes.destination.clone_from(&edit.destination);
                    if edit.current_access {
                        changes.access = Some(self.auth.clone());
                    }
                }
                self.downloads.updating.insert(id.clone());
                self.downloads.error = None;
                let stored_id = id.clone();
                return persistence::background(
                    move || {
                        desktop
                            .retry_with_changes(&stored_id, changes)
                            .map(Box::new)
                    },
                    move |result| Message::Downloads(Action::Changed(id, result)),
                );
            }
            Action::Changed(id, result) => {
                self.downloads.updating.remove(&id);
                match result {
                    Ok(item) => {
                        let waiting = item.waiting();
                        self.downloads.insert(*item);
                        if waiting {
                            self.downloads.announce_retry(&id);
                        } else {
                            self.downloads.announce_outcome(&id);
                        }
                        if self
                            .downloads
                            .repair
                            .as_ref()
                            .is_some_and(|edit| edit.id == id)
                        {
                            self.downloads.repair = None;
                        }
                    }
                    Err(error) => self.downloads.error = Some(error),
                }
                if self.downloads.is_open() {
                    return operation::focus(self.downloads.initial_focus());
                }
            }
            _ => {}
        }
        Task::none()
    }

    fn can_repair(&self, id: &str) -> bool {
        !self.close_after_job
            && !self.dialog_open
            && !self.downloads.updating(id)
            && !self.downloads.cleaning
            && self.downloads.storage.is_none()
            && self.downloads.items.iter().any(|item| {
                item.recipe.job_id == id
                    && matches!(
                        self.downloads.group(item),
                        Group::Attention | Group::Stopped
                    )
            })
    }
}
