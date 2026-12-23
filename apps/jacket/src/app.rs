//! Native application state, controllers, and persistence orchestration.
mod artwork;
mod catalog;
mod catalog_media;
mod controller;
mod destination;
mod destination_dialog;
mod download_settings;
mod downloads;
mod focus;
mod intake;
mod jobs;
mod lifecycle;
mod persistence;
mod receipt;
mod review_tools;
pub(crate) mod selection;
mod startup;
mod state;
#[cfg(test)]
mod tests;
pub(crate) mod window_state;

pub use catalog::{
    artist_credit_id, edition_id, result_id, song_album_id, CatalogAction, CatalogPending,
};
pub use catalog_media::Thumbnail;
pub use download_settings::{FolderTarget, SettingsAction};
pub use downloads::DownloadAction;
pub(crate) use downloads::{
    Cleanup, DownloadSurface, Group as DownloadGroup, DOWNLOADS_LIST_ID, DOWNLOADS_PANEL_ID,
};
pub(crate) use focus::{PanelScroll, CATALOG_SCROLL_ID, PANEL_SCROLL_ID};
pub use intake::SourceKind;
pub use jacket_core::DefaultLocation;
pub use receipt::Receipt;
pub use selection::SelectionAction;
pub use state::{App, Message, Panel, ProfileChoice};
