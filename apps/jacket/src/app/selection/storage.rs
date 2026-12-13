//! Recover and persist selection snapshots, retaining legacy source-only rows.
use super::{Pick, Source, MAX_PICKS};
use crate::app::persistence;
use jacket_core::{CompletionIdentity, SourceLink};
use jacket_desktop::{Desktop, Download};
use std::collections::HashSet;

const FILE: &str = "selection.json";
const MAX_BYTES: u64 = 32 * 1024 * 1024;
// The queue owns admitted picks even if Jacket stopped before the tray was saved.
pub(in crate::app) fn restore(
    desktop: &Desktop,
    downloads: &[Download],
) -> Result<Vec<Pick>, String> {
    let mut picks: Vec<Pick> =
        persistence::read_preferences(desktop, FILE, MAX_BYTES, "saved selections")?
            .unwrap_or_default();
    let mut ids = HashSet::new();
    if picks.len() > MAX_PICKS
        || picks.iter().any(|pick| {
            uuid::Uuid::parse_str(&pick.id).is_err()
                || !ids.insert(&pick.id)
                || pick.once.as_ref().is_some_and(|path| !path.is_absolute())
                || pick
                    .draft
                    .as_ref()
                    .is_some_and(|draft| draft.session_id != pick.id || draft.validate().is_err())
                || matches!(&pick.source, Source::Link(url) if SourceLink::parse(url).is_err())
        })
    {
        return Err("Couldn’t restore your selection.".into());
    }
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
    if picks.len() != before {
        save(desktop, &picks)?;
    }
    Ok(picks)
}

pub(in crate::app) fn save(desktop: &Desktop, picks: &[Pick]) -> Result<(), String> {
    if serde_json::to_vec(picks)
        .map_err(|error| error.to_string())?
        .len() as u64
        > MAX_BYTES
    {
        return Err("Your selection is too large to save. Remove some items and try again.".into());
    }
    persistence::write_preferences(desktop, FILE, &picks)?;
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
