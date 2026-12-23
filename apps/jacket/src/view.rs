//! Native workspace, inspectors, and modal composition.
mod catalog;
mod catalog_grid;
mod catalog_search;
mod catalog_song_menu;
mod collection_tools;
mod components;
mod cover_controls;
mod destination;
mod downloads;
pub(crate) mod focus_button;
mod modal;
mod opening;
mod options;
mod preferences;
mod preview;
mod receipt;
mod selection;
mod shell;
mod shortcuts;
mod song;
mod workspace;

pub(crate) use components::{duration, track_count};
pub(crate) use preview::copy_preview;
pub use shell::view;
