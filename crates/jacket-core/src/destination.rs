//! Location choices captured with an unfinished review. Queued exports use resolved paths.
use crate::PathRule;
use audio_engine::{ExportPlan, Metadata, OrganizedOutput};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DefaultLocation {
    #[default]
    Downloads,
    Ask,
    Folder(PathBuf),
}

/// Only an enabled library affects a review. An inactive root belongs to settings.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewLocation {
    pub location: DefaultLocation,
    pub library: Option<MusicFolder>,
}

impl ReviewLocation {
    pub fn validate(&self) -> Result<(), String> {
        if matches!(&self.location, DefaultLocation::Folder(path) if !path.is_absolute())
            || self
                .library
                .as_ref()
                .is_some_and(|folder| !folder.root.is_absolute())
        {
            return Err("Choose an absolute folder path.".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MusicFolder {
    pub root: PathBuf,
    pub rule: PathRule,
}

impl MusicFolder {
    pub fn resolve(&self, metadata: &Metadata) -> PathBuf {
        self.root.join(self.rule.resolve(metadata))
    }

    pub fn album(&self, plan: &ExportPlan) -> Result<OrganizedOutput, String> {
        let mut paths = plan
            .tracks
            .iter()
            .map(|track| self.resolve(&track.metadata));
        let first = paths.next().ok_or("Select at least one track.")?;
        let directory = first.parent().expect("library filenames have a parent");
        let stems = std::iter::once(first.clone())
            .chain(paths)
            .map(|path| {
                if path.parent() != Some(directory) {
                    return Err("This rule puts album tracks in different folders. Use a shared rule such as {{album_artist}}/{{album}}/{{song}}, or choose another folder for this download.");
                }
                Ok(path.file_name().expect("resolved filename").to_string_lossy().into_owned())
            })
            .collect::<Result<Vec<_>, _>>()?;
        OrganizedOutput::album(self.root.clone(), directory.to_owned(), stems)
            .map_err(|error| error.to_string())
    }
}
