use super::download_settings::DownloadSettings;
use super::state::Boot;
use super::Message;
use crate::settings::Appearance;
use iced::Task;
use jacket_core::{DefaultLocation, MusicFolder, ReviewDraft};
use jacket_desktop::Desktop;

pub(super) fn background<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
    done: impl FnOnce(Result<T, String>) -> Message + Send + 'static,
) -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(work)
                .await
                .map_err(|_| {
                    "A background task stopped unexpectedly. Your saved files have been kept."
                        .to_owned()
                })
                .and_then(|r| r)
        },
        done,
    )
}

// The store rejects delayed revisions and retired sessions. An identical revision
// is already durable; a tombstone or a different snapshot must never count as saved.
pub(super) fn persist_review(desktop: &Desktop, draft: ReviewDraft) -> Result<bool, String> {
    if desktop.save_review(draft.clone())? {
        return Ok(true);
    }
    let stored = desktop.read_review()?.ok_or(
        "This review has already been discarded or exported. Start a new review before saving edits.",
    )?;
    if serde_json::to_vec(&stored).map_err(|error| error.to_string())?
        == serde_json::to_vec(&draft).map_err(|error| error.to_string())?
    {
        Ok(true)
    } else {
        Err("The saved review changed. Reopen Jacket before replacing it.".into())
    }
}

pub(super) fn load() -> Result<Boot, String> {
    let desktop = Desktop::new()?;
    let (downloads, download_warning) = match desktop.downloads() {
        Ok(items) => (items, None),
        Err(error) => (
            Vec::new(),
            Some(format!("Couldn’t read Downloads. {error}")),
        ),
    };
    // Durable downloads allow cleanup to retry on the next launch. A failed
    // cleanup must still let the user open any readable review.
    let _ = desktop.reconcile_downloads(&downloads);
    let (draft, mut warning) = match desktop.load_review() {
        Ok(draft) => (draft, download_warning),
        Err(error) => (None, Some(error)),
    };
    let (appearance, appearance_valid) = match read_appearance(&desktop) {
        Ok(value) => (value, true),
        Err(error) => {
            warning = Some(warning.map_or(error.clone(), |warning| format!("{warning} {error}")));
            (Appearance::default(), false)
        }
    };
    let defaults = match read_download_settings(&desktop, appearance.default_format) {
        Ok(value) => value,
        Err(error) => {
            warning = Some(warning.map_or(error.clone(), |warning| format!("{warning} {error}")));
            DownloadSettings {
                location: DefaultLocation::Ask,
                format: appearance.default_format,
                ..Default::default()
            }
        }
    };
    let picks = super::selection::restore(&desktop, &downloads);
    let selection_warning = match &picks {
        Err(error) => Some(format!(
            "Couldn’t restore your selection. {error} Jacket will back it up before saving new picks."
        )),
        Ok(restored) => restored
            .cleanup_error
            .as_ref()
            .map(|error| format!("Couldn’t update your saved selection. {error}")),
    };
    if let Some(error) = selection_warning {
        warning = Some(
            warning
                .take()
                .map_or(error.clone(), |warning| format!("{warning} {error}")),
        );
    }
    // A crash between writing the selection and retiring the one-off must
    // not reopen a stale editor for an occurrence already in the selection.
    let draft = draft.filter(|saved| {
        !picks.as_ref().is_ok_and(|restored| {
            restored
                .items
                .iter()
                .any(|pick| pick.id == saved.session_id)
        })
    });
    Ok(Boot {
        picks,
        recovery: desktop.pending_export(),
        downloads,
        downloader_preferences: desktop.downloader_preferences()?,
        desktop,
        draft,
        appearance,
        appearance_valid,
        defaults,
        folders: jacket_desktop::UserFolders::discover(),
        warning,
    })
}

pub(super) fn read_appearance(desktop: &Desktop) -> Result<Appearance, String> {
    let appearance: Appearance = read_preferences(
        desktop,
        "native-preferences.json",
        524288,
        "appearance preferences",
    )?
    .unwrap_or_default();
    appearance.theme.resolve(0)?;
    Ok(appearance)
}

const DOWNLOAD_SETTINGS: &str = "download-settings.json";

pub(super) fn read_download_settings(
    desktop: &Desktop,
    format: crate::settings::FormatPreference,
) -> Result<DownloadSettings, String> {
    let settings: Option<DownloadSettings> =
        read_preferences(desktop, DOWNLOAD_SETTINGS, 32768, "download settings")?;
    if let Some(settings) = settings {
        settings.validate()?;
        return Ok(settings);
    }
    // Existing libraries used the native picker for everything outside the library.
    let library = read_music_folder(desktop)?;
    Ok(DownloadSettings {
        location: if library.is_some() {
            DefaultLocation::Ask
        } else {
            DefaultLocation::Downloads
        },
        organize: library.is_some(),
        library,
        format,
    })
}

pub(super) fn write_download_settings(
    desktop: &Desktop,
    settings: &DownloadSettings,
) -> Result<(), String> {
    settings.validate()?;
    write_preferences(desktop, DOWNLOAD_SETTINGS, settings)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedMusicFolder {
    root: std::path::PathBuf,
    rule: jacket_core::PathRule,
    #[serde(default, rename = "schemaVersion")]
    schema_version: u8,
}

pub(super) fn read_music_folder(desktop: &Desktop) -> Result<Option<MusicFolder>, String> {
    let folder = read_preferences::<Option<SavedMusicFolder>>(
        desktop,
        "music-folder.json",
        8192,
        "music folder preferences",
    )
    .map_err(|_| {
        "Jacket couldn’t read the saved library. Choose a location when queueing or update Settings."
    })?
    .flatten();
    if folder
        .as_ref()
        .is_some_and(|folder| !folder.root.is_absolute())
    {
        return Err(
            "Jacket’s saved music folder needs an absolute path. Choose a music folder again."
                .into(),
        );
    }
    Ok(folder.map(|folder| MusicFolder {
        root: folder.root,
        rule: if folder.schema_version == 0 {
            folder.rule.migrate_saved_default()
        } else {
            folder.rule
        },
    }))
}

pub(super) fn read_preferences<T: serde::de::DeserializeOwned>(
    desktop: &Desktop,
    name: &str,
    max_bytes: u64,
    label: &str,
) -> Result<Option<T>, String> {
    read_file(&desktop.data_root().join(name), max_bytes, label)
}

pub(super) fn read_file<T: serde::de::DeserializeOwned>(
    path: &std::path::Path,
    max_bytes: u64,
    label: &str,
) -> Result<Option<T>, String> {
    use std::io::Read;
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let mut bytes = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > max_bytes {
        return Err(format!("Jacket’s {label} are too large."));
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|_| format!("Jacket’s {label} could not be read."))
}

pub(super) fn write_appearance(desktop: &Desktop, prefs: &Appearance) -> Result<(), String> {
    write_preferences(desktop, "native-preferences.json", prefs)
}

pub(super) fn write_preferences(
    desktop: &Desktop,
    name: &str,
    prefs: &impl serde::Serialize,
) -> Result<(), String> {
    let bytes = serde_json::to_vec(prefs).map_err(|e| e.to_string())?;
    write_bytes(desktop, name, &bytes)
}

pub(super) fn write_bytes(desktop: &Desktop, name: &str, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let root = desktop.data_root();
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let mut file = tempfile::NamedTempFile::new_in(root).map_err(|e| e.to_string())?;
    file.write_all(bytes).map_err(|e| e.to_string())?;
    file.as_file().sync_all().map_err(|e| e.to_string())?;
    file.persist(root.join(name)).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    std::fs::File::open(root)
        .and_then(|directory| directory.sync_all())
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Preserve a failed appearance restore until the user explicitly selects new settings.
pub(super) fn persist_before_close(
    desktop: &Desktop,
    draft: Option<ReviewDraft>,
    appearance: Option<Appearance>,
) -> Result<(), String> {
    if let Some(draft) = draft {
        persist_review(desktop, draft)?;
    }
    if let Some(appearance) = appearance {
        write_appearance(desktop, &appearance)?;
    }
    Ok(())
}
