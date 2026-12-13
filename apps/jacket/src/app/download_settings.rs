//! Defaults belong to the application. Each review keeps its own routing snapshot.
use super::destination_dialog::{self, Selection};
use super::{focus, persistence, App, Message, Panel};
use crate::settings::{FormatChoice, FormatPreference};
use iced::{widget::operation, Task};
use jacket_core::{DefaultLocation, MusicFolder, PathRule, ReviewLocation};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DownloadSettings {
    pub location: DefaultLocation,
    pub organize: bool,
    pub library: Option<MusicFolder>,
    pub format: FormatPreference,
}

impl DownloadSettings {
    pub(super) fn active_library(&self) -> Option<&MusicFolder> {
        self.library.as_ref().filter(|_| self.organize)
    }

    pub(super) fn review_location(&self) -> ReviewLocation {
        ReviewLocation {
            location: self.location.clone(),
            library: self.active_library().cloned(),
        }
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        ReviewLocation {
            location: self.location.clone(),
            library: self.library.clone(),
        }
        .validate()?;
        if self.organize && self.library.is_none() {
            return Err("Choose a library folder first.".into());
        }
        Ok(())
    }

    fn check_changes(&mut self, old: &Self) -> Result<(), String> {
        self.validate()?;
        if old.location != self.location {
            if let DefaultLocation::Folder(folder) = &self.location {
                check_folder(folder)?;
            }
        }
        if self.organize && (!old.organize || old.library != self.library) {
            if let Some(library) = &mut self.library {
                library.root = check_folder(&library.root)?;
            }
        }
        Ok(())
    }
}

fn check_folder(path: &Path) -> Result<PathBuf, String> {
    path.canonicalize()
        .ok()
        .filter(|path| path.to_str().is_some() && jacket_desktop::can_write_directory(path))
        .ok_or_else(|| "Jacket can’t save in that folder. Choose a writable folder.".into())
}

/// Only offer the changes in the latest save. Earlier dismissals stay dismissed.
#[derive(Clone, Copy)]
pub struct DefaultChanges {
    pub location: bool,
    pub library: bool,
    pub format: bool,
}

#[derive(Clone, Default)]
pub struct ReviewDestination {
    pub once: Option<PathBuf>,
    pub offer_defaults: Option<DefaultChanges>,
    pub queue_error: Option<String>,
}

impl DefaultChanges {
    fn between(old: &DownloadSettings, new: &DownloadSettings) -> Self {
        Self {
            location: new.location != old.location,
            library: new.active_library() != old.active_library(),
            format: new.format != old.format,
        }
    }

    fn any(self) -> bool {
        self.location || self.library || self.format
    }
}

pub struct SettingsDraft {
    pub values: DownloadSettings,
    pub rule: String,
    pub customize: bool,
    pub error: Option<String>,
}

impl SettingsDraft {
    fn new(values: &DownloadSettings) -> Self {
        Self {
            values: values.clone(),
            rule: values
                .library
                .as_ref()
                .map(|folder| folder.rule.clone())
                .unwrap_or_default()
                .to_string(),
            customize: false,
            error: None,
        }
    }

    pub fn settings(&self, saved: &DownloadSettings) -> Result<DownloadSettings, String> {
        let mut settings = self.values.clone();
        if settings.organize {
            if let Some(folder) = &mut settings.library {
                folder.rule = self.rule.parse()?;
            }
        } else {
            // Hiding an unsaved library must not commit its folder or its naming rule.
            settings.library = saved.library.clone();
        }
        settings.validate()?;
        Ok(settings)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FolderTarget {
    Default,
    Library,
    Once,
}

impl FolderTarget {
    fn focus(self) -> &'static str {
        match self {
            Self::Default => "pick-default",
            Self::Library => "pick-library",
            Self::Once => "pick-once",
        }
    }
}

#[derive(Clone)]
pub enum SettingsAction {
    Location(DefaultLocation),
    Organize(bool),
    Format(FormatChoice),
    Customize,
    Rule(String),
    Pick(FolderTarget),
    Picked(FolderTarget, Result<Option<PathBuf>, String>),
    Save,
    Saved(Result<DownloadSettings, String>),
    ApplyDefaults,
    DismissDefaults,
    UseOnce(Option<PathBuf>),
}

impl App {
    pub(super) fn open_settings(&mut self, panel: Panel) -> Task<Message> {
        if !self.panel.settings() {
            self.settings_draft = Some(SettingsDraft::new(&self.defaults));
        }
        self.panel = panel;
        let id = match panel {
            Panel::Appearance => "tab-appearance",
            Panel::Access => "tab-access",
            Panel::Advanced => "tab-advanced",
            _ => "tab-downloads",
        };
        Task::batch([
            operation::focus(id),
            operation::scroll_to(
                "panel-body",
                iced::widget::scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
            ),
        ])
    }

    pub fn settings_changed(&self) -> bool {
        self.settings_draft
            .as_ref()
            .is_some_and(|draft| draft.settings(&self.defaults).as_ref() != Ok(&self.defaults))
    }

    /// A library change cannot redirect a ZIP. Likewise an ordinary location
    /// change leaves organized output and any explicit override of it alone.
    pub fn changes_output(&self, changes: DefaultChanges) -> bool {
        (changes.library && self.can_organize())
            || (changes.location && self.review_library().is_none())
    }

    fn apply_defaults(&mut self) -> Task<Message> {
        let Some(changes) = self.destination.offer_defaults.take() else {
            return Task::none();
        };
        let replace_folder = self.changes_output(changes);
        let Some(review) = &mut self.review else {
            return Task::none();
        };
        if let Err(error) = review.changed() {
            self.error = Some(error);
            return Task::none();
        }
        if changes.location || changes.library {
            let saved = review
                .preferences
                .destination
                .get_or_insert_with(|| self.defaults.review_location());
            if changes.location {
                saved.location = self.defaults.location.clone();
            }
            if changes.library {
                saved.library = self.defaults.active_library().cloned();
            }
        }
        if changes.format {
            review.preferences.format = self.defaults.format.into();
        }
        if replace_folder {
            self.destination.once = None;
            self.destination.queue_error = None;
        }
        self.invalidate_album_scan();
        self.autosave().chain(operation::focus("review-location"))
    }

    pub(super) fn close_location(&mut self) -> Task<Message> {
        self.panel = if self.pending_plan.is_some() {
            Panel::Preview
        } else {
            Panel::Workspace
        };
        Task::batch([self.restore_scroll(), operation::focus("review-location")])
    }

    fn set_once(&mut self, folder: Option<PathBuf>) -> Task<Message> {
        self.destination.once = folder;
        // Picking a folder settles the location question, but the user can
        // still apply a separately saved audio format.
        if let Some(changes) = &mut self.destination.offer_defaults {
            changes.location = false;
            changes.library = false;
            if !changes.format {
                self.destination.offer_defaults = None;
            }
        }
        self.destination.queue_error = None;
        self.invalidate_album_scan();
        self.error = None;
        let save = if self.current_selected() {
            self.save_picks()
        } else {
            Task::none()
        };
        Task::batch([save, self.close_location()])
    }

    fn pick_folder(&mut self, target: FolderTarget) -> Task<Message> {
        let (title, start) = match target {
            FolderTarget::Once => (
                "Choose a folder for this download",
                self.ordinary_folder().map(Path::to_owned),
            ),
            FolderTarget::Default => {
                let current =
                    self.settings_draft
                        .as_ref()
                        .and_then(|draft| match &draft.values.location {
                            DefaultLocation::Folder(path) => Some(path.clone()),
                            _ => self.folders.downloads.clone(),
                        });
                ("Choose a default download folder", current)
            }
            FolderTarget::Library => {
                let folder = self
                    .settings_draft
                    .as_ref()
                    .and_then(|draft| draft.values.library.as_ref());
                (
                    "Choose your music folder",
                    folder
                        .map(|folder| folder.root.clone())
                        .or_else(|| self.folders.music.clone()),
                )
            }
        };
        self.dialog_open = true;
        self.notice = Some("Opening the system folder chooser…".into());
        Task::perform(
            destination_dialog::pick(title, start, Selection::Folder),
            move |result| Message::Settings(SettingsAction::Picked(target, result)),
        )
    }

    fn save_settings(&mut self) -> Task<Message> {
        let save_standalone = self.needs_standalone_save();
        let Some(draft) = &mut self.settings_draft else {
            return Task::none();
        };
        let mut values = match draft.settings(&self.defaults) {
            Ok(values) => values,
            Err(error) => {
                draft.error = Some(error);
                return self.open_settings(Panel::Settings);
            }
        };
        let changes = DefaultChanges::between(&self.defaults, &values);
        // Legacy reviews have no location snapshot. Capture their previous
        // destination before writing new defaults so a restart cannot apply them.
        let mut snapshot = None;
        if let Some(review) = self
            .review
            .as_mut()
            .filter(|_| changes.location || changes.library)
        {
            if review.preferences.destination.is_none() {
                if let Err(error) = review.changed() {
                    draft.error = Some(error);
                    return Task::none();
                }
                review.preferences.destination = Some(self.defaults.review_location());
            }
            if !self.example && save_standalone {
                snapshot = Some(review.draft());
            }
        }
        if self.example {
            return self.settings_saved(Ok(values));
        }
        let Some(desktop) = self.desktop.clone() else {
            return Task::none();
        };
        let previous = self.defaults.clone();
        self.dialog_open = true;
        self.notice = Some("Saving download settings…".into());
        persistence::background(
            move || {
                values.check_changes(&previous)?;
                if let Some(snapshot) = snapshot {
                    persistence::persist_review(&desktop, snapshot)?;
                }
                persistence::write_download_settings(&desktop, &values)?;
                Ok(values)
            },
            |result| Message::Settings(SettingsAction::Saved(result)),
        )
    }

    fn settings_saved(&mut self, result: Result<DownloadSettings, String>) -> Task<Message> {
        self.dialog_open = false;
        self.notice = None;
        match result {
            Ok(settings) => {
                let mut changes = DefaultChanges::between(&self.defaults, &settings);
                if let Some(review) = &self.review {
                    if let Some(saved) = &review.preferences.destination {
                        changes.location &= settings.location != saved.location;
                        changes.library &= settings.active_library() != saved.library.as_ref();
                    }
                    changes.format &= review.preferences.format != settings.format.into();
                }
                self.defaults = settings;
                self.destination.offer_defaults =
                    (self.review.is_some() && changes.any()).then_some(changes);
                if self.close_after_job {
                    return self.close();
                }
                if self.panel == Panel::Close {
                    self.settings_draft = None;
                    return Task::none();
                }
                self.update(Message::ClosePanel)
            }
            Err(error) => {
                self.close_after_job = false;
                if self.panel == Panel::Close {
                    self.error = Some(error);
                    return Task::none();
                }
                if let Some(draft) = &mut self.settings_draft {
                    draft.error = Some(error);
                }
                self.open_settings(Panel::Settings)
            }
        }
    }

    pub(super) fn update_settings(&mut self, action: SettingsAction) -> Task<Message> {
        use SettingsAction as Action;
        match action {
            Action::Saved(result) => return self.settings_saved(result),
            Action::Picked(target, result) => {
                self.dialog_open = false;
                self.notice = None;
                if self.close_after_job {
                    return self.close();
                }
                if self.panel == Panel::Close {
                    return Task::none();
                }
                match result {
                    Ok(Some(path)) if target == FolderTarget::Once => {
                        return self.set_once(Some(path))
                    }
                    Ok(Some(path)) => {
                        if let Some(draft) = &mut self.settings_draft {
                            draft.error = None;
                            if target == FolderTarget::Default {
                                draft.values.location = DefaultLocation::Folder(path);
                            } else {
                                draft.values.library = Some(MusicFolder {
                                    root: path,
                                    rule: PathRule::default(),
                                });
                            }
                        }
                    }
                    Ok(None) => (),
                    Err(error) => {
                        if let Some(draft) = &mut self.settings_draft {
                            draft.error = Some(error);
                        } else {
                            self.error = Some(error);
                        }
                    }
                }
                return operation::focus(target.focus()).chain(focus::reveal());
            }
            _ if self.busy() => return Task::none(),
            Action::Pick(FolderTarget::Once) if self.panel == Panel::Location => {
                return self.pick_folder(FolderTarget::Once)
            }
            Action::UseOnce(folder) if self.panel == Panel::Location => {
                return self.set_once(folder)
            }
            Action::ApplyDefaults if self.panel == Panel::Workspace => {
                return self.apply_defaults()
            }
            Action::DismissDefaults => self.destination.offer_defaults = None,
            Action::Save if self.panel.settings() && self.settings_changed() => {
                return self.save_settings()
            }
            Action::Pick(target)
                if self.panel == Panel::Settings && target != FolderTarget::Once =>
            {
                return self.pick_folder(target)
            }
            change if self.panel == Panel::Settings => {
                let Some(draft) = &mut self.settings_draft else {
                    return Task::none();
                };
                draft.error = None;
                match change {
                    Action::Location(location) => draft.values.location = location,
                    Action::Format(value) => draft.values.format = value.into(),
                    Action::Organize(enabled) => {
                        draft.values.organize = enabled;
                        if enabled && draft.values.library.is_none() {
                            draft.values.library =
                                self.folders.music.clone().map(|root| MusicFolder {
                                    root,
                                    rule: PathRule::default(),
                                });
                        }
                    }
                    Action::Customize => {
                        draft.customize = !draft.customize;
                        let id = if draft.customize {
                            "music-folder-rule"
                        } else {
                            "customize-path"
                        };
                        return operation::focus(id).chain(focus::reveal());
                    }
                    Action::Rule(rule) => draft.rule = rule,
                    _ => (),
                }
            }
            _ => (),
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_folders_reject_changes_without_blocking_unrelated_edits() {
        let root = tempfile::tempdir().unwrap();
        let missing = root.path().join("unmounted");
        let old = DownloadSettings::default();
        let mut draft = DownloadSettings {
            location: DefaultLocation::Folder(missing.clone()),
            ..old.clone()
        };
        assert!(draft.check_changes(&old).is_err());
        let saved = draft.clone();
        draft.format = FormatPreference::Mp3;
        assert!(draft.check_changes(&saved).is_ok());
        draft.organize = true;
        draft.library = Some(MusicFolder {
            root: missing.clone(),
            rule: PathRule::default(),
        });
        assert!(draft.check_changes(&saved).is_err());
        assert!(!missing.exists());
    }

    #[test]
    fn invalid_rules_leave_the_last_valid_library_intact() {
        let settings = DownloadSettings {
            organize: true,
            library: Some(MusicFolder {
                root: std::env::temp_dir(),
                rule: PathRule::default(),
            }),
            ..DownloadSettings::default()
        };
        let mut draft = SettingsDraft::new(&settings);
        draft.rule = "../{{song}}".into();
        assert!(draft.settings(&settings).is_err());
        assert_eq!(draft.values, settings);
    }
}
