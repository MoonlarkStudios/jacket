//! Recover and persist selection snapshots, retaining legacy source-only rows.
use super::{Pick, Selection, Source, MAX_PICKS};
use crate::app::persistence;
use jacket_core::{CompletionIdentity, SourceLink};
use jacket_desktop::{Desktop, Download};
use std::collections::HashSet;
use std::fs;

const FILE: &str = "selection.json";
const MAX_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone, Default)]
pub(in crate::app) struct Restored {
    pub items: Vec<Pick>,
    pub cleanup_error: Option<String>,
}

impl Selection {
    pub(in crate::app) fn install(&mut self, restored: Result<Restored, String>) {
        self.preserve_original = restored.is_err();
        self.items = restored.unwrap_or_default().items;
        // Cleanup warnings are reported at startup. Only a failed user edit
        // should require another write before the window can close.
        self.save_error = None;
    }

    pub(in crate::app) fn snapshot(&self) -> Snapshot {
        Snapshot {
            items: self.items.clone(),
            preserve_original: self.preserve_original,
        }
    }
}

// Autosave and close retries must carry the same backup requirement.
pub(in crate::app) struct Snapshot {
    items: Vec<Pick>,
    preserve_original: bool,
}

// An unresolved source needs a UUID to create its first review. An edited
// occurrence already has a validated session, which can predate UUIDs.
fn validate(picks: &[Pick]) -> Result<(), String> {
    let mut ids = HashSet::new();
    if picks.len() > MAX_PICKS {
        return Err(format!("A selection holds up to {MAX_PICKS} items."));
    }
    for pick in picks {
        if !ids.insert(&pick.id) || pick.once.as_ref().is_some_and(|path| !path.is_absolute()) {
            return Err("Invalid selection item.".into());
        }
        if let Some(draft) = &pick.draft {
            if draft.session_id != pick.id {
                return Err("A saved selection item doesn’t match its review.".into());
            }
            draft.validate()?;
        } else {
            uuid::Uuid::parse_str(&pick.id).map_err(|_| "Invalid selection ID.")?;
        }
        if let Source::Link(url) = &pick.source {
            // A legacy review can retain a URL outside today's paste grammar.
            if pick
                .draft
                .as_ref()
                .is_none_or(|draft| draft.inspection.source_url != *url)
            {
                SourceLink::parse(url)?;
            }
        }
    }
    Ok(())
}

// The queue owns admitted picks even if Jacket stopped before the tray was saved.
pub(in crate::app) fn restore(
    desktop: &Desktop,
    downloads: &[Download],
) -> Result<Restored, String> {
    let mut picks: Vec<Pick> =
        persistence::read_preferences(desktop, FILE, MAX_BYTES, "saved selections")?
            .unwrap_or_default();
    validate(&picks)?;
    let before = picks.len();
    picks.retain(|pick| {
        !downloads.iter().any(|item| {
            // Older recipes used only a selection ID.
            item.recipe.selection_id.as_ref() == Some(&pick.id)
                || item
                    .recipe
                    .review_identity
                    .as_ref()
                    .is_some_and(|queued| pick.consumed_by(queued))
        })
    });
    // A failed rewrite must not throw away the other, readable occurrences.
    let cleanup_error = if picks.len() != before {
        save(desktop, &picks, false).err()
    } else {
        None
    };
    Ok(Restored {
        items: picks,
        cleanup_error,
    })
}

impl Snapshot {
    pub(in crate::app) fn save(self, desktop: &Desktop) -> Result<(), String> {
        save(desktop, &self.items, self.preserve_original)
    }
}

fn save(desktop: &Desktop, picks: &[Pick], preserve_original: bool) -> Result<(), String> {
    validate(picks)?;
    let bytes = serde_json::to_vec(picks).map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Your selection is too large to save. Remove some items and try again.".into());
    }
    if preserve_original {
        backup(desktop).map_err(|_| {
            "Couldn’t back up the unreadable selection. The original has been kept."
        })?;
    }
    persistence::write_bytes(desktop, FILE, &bytes)?;
    // Promotion is ordered: transfer ownership only after the new snapshot
    // is durable. Other sessions and later revisions remain untouched.
    if let Some(previous) = desktop.read_review()? {
        if picks.iter().any(|pick| {
            pick.id == previous.session_id
                && pick
                    .draft
                    .as_ref()
                    .is_some_and(|draft| draft.revision >= previous.revision)
        }) {
            desktop.retire_queued_review(&CompletionIdentity {
                session_id: previous.session_id,
                revision: previous.revision,
            })?;
        }
    }
    Ok(())
}

// Link the old file before atomic replacement. This retains the exact bytes
// without copying an oversized file or overwriting an earlier backup.
fn backup(desktop: &Desktop) -> std::io::Result<()> {
    let root = desktop.data_root();
    let original = root.join(FILE);
    if !original.symlink_metadata()?.is_file() {
        return Err(std::io::Error::other("Expected a saved selection file."));
    }
    let name = format!("selection-backup-{}.json", uuid::Uuid::new_v4());
    fs::hard_link(original, root.join(name))?;
    #[cfg(unix)]
    fs::File::open(root)?.sync_all()?;
    Ok(())
}
