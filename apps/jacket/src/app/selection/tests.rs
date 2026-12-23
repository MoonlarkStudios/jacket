use super::*;
use crate::app::DefaultLocation;
use crate::app::SelectionAction as Action;
use audio_engine::{AudioFormat, OutputKind};
use jacket_core::{MusicFolder, PathRule, Review};
use jacket_desktop::Desktop;

mod recovery;

fn browser() -> App {
    let (mut app, _) = App::new();
    app.loading = false;
    app.example = true;
    app.folders.downloads = Some(std::env::temp_dir());
    app.catalog_snapshot("catalog-results");
    app
}

fn pick(app: &mut App, key: &str) {
    let _ = app.update(Message::Selection(Action::Toggle(
        SearchKind::Songs,
        key.into(),
    )));
}

#[test]
fn selections_survive_browsing_without_replacing_the_editable_review() {
    let mut app = browser();
    pick(&mut app, "abcdefghijk");
    let first = app.selection.items[0].id.clone();
    app.catalog_snapshot("catalog-artist");
    app.review = Some(Review::new(crate::example::album(), AudioFormat::Mp3));
    let active = app.review.as_ref().unwrap().identity();
    pick(&mut app, "bcdefghijkl");
    assert_eq!(app.selection.items[0].id, first);
    let _ = app.update_selection(Action::Open);
    assert_eq!(app.selection.ready(), 2);
    assert_eq!(
        app.selection.prepared[&first].as_ref().unwrap().plan.tracks[0]
            .metadata
            .title,
        "First Light"
    );
    assert!(!app.can_queue_selection()); // Example mode.
    let _ = app.update(Message::ClosePanel);
    assert!(app.selection.prepared.is_empty());
    assert_eq!(app.review.as_ref().unwrap().identity(), active);
    pick(&mut app, "abcdefghijk");
    assert_eq!(app.selection.items.len(), 1);
    assert!(app.selection.contains(SearchKind::Songs, "bcdefghijkl"));
}

#[test]
fn paste_preserves_occurrences_and_song_intent_and_rejects_incomplete_batches() {
    let song = "https://youtu.be/fixture0001";
    let list = "https://www.youtube.com/playlist?list=PLfixture001";
    let input = format!("{song}?list=PLfixture001\n{list}\r\n{song}");
    let picks = links(&input, 3).unwrap();
    assert_eq!(picks.len(), 3);
    assert_eq!(
        picks[0].source.title(),
        "https://www.youtube.com/watch?v=fixture0001"
    );
    assert_eq!(picks[1].source.title(), list);
    assert_eq!(picks[2].source.title(), picks[0].source.title());
    assert_ne!(picks[2].id, picks[0].id);
    assert!(links(&input, 2).is_err());
    let mut app = browser();
    pick(&mut app, "abcdefghijk");
    let _ = app.update_selection(Action::Pasted(format!("{song}\ninvalid")));
    assert!(app.catalog.error.as_ref().unwrap().contains("Link 2"));
    assert_eq!(app.selection.items.len(), 1);
}

#[test]
fn overriding_one_folder_preserves_the_other_library_destination() {
    let mut app = browser();
    app.defaults.location = DefaultLocation::Ask;
    let root = tempfile::tempdir().unwrap();
    app.defaults.library = Some(MusicFolder {
        root: root.path().canonicalize().unwrap(),
        rule: PathRule::default(),
    });
    app.defaults.organize = true;
    pick(&mut app, "abcdefghijk");
    app.catalog_snapshot("catalog-album");
    let album = app.catalog.album().unwrap().id.clone();
    let _ = app.update_selection(Action::Toggle(SearchKind::Albums, album));
    let _ = app.update_selection(Action::Open);
    assert_eq!(app.selection.ready(), 2);
    for (index, pick) in app.selection.items.iter().enumerate() {
        let prepared = app.selection.prepared[&pick.id].as_ref().unwrap();
        assert_eq!(
            prepared.plan.output_kind,
            [OutputKind::File, OutputKind::Folder][index]
        );
        assert!(matches!(
            prepared.destination,
            Ok(Some(DownloadDestination::Organized(_)))
        ));
    }
    let folder = root.path().join("One time");
    let song = app.selection.items[0].id.clone();
    let album = app.selection.items[1].id.clone();
    let _ = app.set_selection_folder(&song, folder.clone());
    assert!(
        matches!(&app.selection.prepared[&song].as_ref().unwrap().destination, Ok(Some(DownloadDestination::Picked(path))) if path.parent() == Some(folder.as_path()))
    );
    assert!(matches!(
        app.selection.prepared[&album].as_ref().unwrap().destination,
        Ok(Some(DownloadDestination::Organized(_)))
    ));
    let _ = app.update(Message::ClosePanel);
    let _ = app.update_selection(Action::Open);
    assert_eq!(app.selection.items[0].once, Some(folder.clone()));
    assert!(app.defaults.organize);
    assert!(app.destination.once.is_none());
    assert!(!folder.exists());
}

#[test]
fn a_failed_lookup_can_be_removed_without_dropping_ready_songs() {
    let mut app = browser();
    app.defaults.location = DefaultLocation::Ask;
    pick(&mut app, "abcdefghijk");
    let _ = app.update_selection(Action::Pasted("https://youtu.be/fixture0001".into()));
    assert_eq!(app.panel, Panel::Selection);
    assert!(matches!(
        app.selection.prepared[&app.selection.items[0].id]
            .as_ref()
            .unwrap()
            .destination,
        Ok(None)
    ));
    assert_eq!(app.selection.ready(), 0);
    let failed = app.selection.items[1].id.clone();
    assert!(app.selection.prepared[&failed].is_err());
    let song = app.selection.items[0].id.clone();
    let _ = app.set_selection_folder(&song, std::env::temp_dir());
    assert_eq!(app.selection.ready(), 1);
    let _ = app.update_selection(Action::Remove(failed));
    assert_eq!(app.selection.items.len(), 1);
    assert_eq!(app.selection.ready(), 1);
    let _ = app.update_selection(Action::Remove(app.selection.items[0].id.clone()));
    assert_eq!(app.panel, Panel::Workspace);
    assert!(app.selection.items.is_empty());
}

#[test]
fn restore_reconciles_partial_queueing_without_changing_the_review() {
    let root = tempfile::tempdir().unwrap();
    let desktop = offline_desktop(root.path());
    let mut app = browser();
    pick(&mut app, "abcdefghijk");
    pick(&mut app, "bcdefghijkl");
    app.selection.snapshot().save(&desktop).unwrap();
    let previous = Review::new(crate::example::album(), AudioFormat::Mp3);
    desktop.save_review(previous.draft()).unwrap();
    let _ = app.update_selection(Action::Open);
    let first = &app.selection.items[0].id;
    let second = app.selection.items[1].id.clone();
    let job = SelectedDownload {
        identity: app.selection.prepared[first]
            .as_ref()
            .unwrap()
            .identity
            .clone(),
        plan: app.selection.prepared[first].as_ref().unwrap().plan.clone(),
        destination: DownloadDestination::Picked(root.path().join("First")),
    };
    let results = desktop.queue_selection(vec![job]).unwrap();
    assert!(results[0].result.is_ok());
    let picks = restore(&desktop, &desktop.downloads().unwrap())
        .unwrap()
        .items;
    assert_eq!(picks.len(), 1);
    assert_eq!(picks[0].id, second);
    assert_eq!(restore(&desktop, &[]).unwrap().items.len(), 1);
    assert_eq!(
        desktop.read_review().unwrap().unwrap().session_id,
        previous.identity().session_id
    );
    let _ = app.selection_queued(Ok(results));
    assert_eq!(app.downloads.items.len(), 1);
    assert_eq!(app.selection.items[0].id, second);
    assert_eq!(app.selection.ready(), 1);
}

#[test]
fn corrupt_selections_cannot_duplicate_an_existing_queue_identity() {
    let root = tempfile::tempdir().unwrap();
    let desktop = offline_desktop(root.path());
    let pick = Pick::new(Source::Link("https://youtu.be/fixture0001".into()));
    let invalid = Pick::new(Source::Link("file:///tmp/song".into()));
    for picks in [vec![pick.clone(), pick], vec![invalid]] {
        let selection = Selection {
            items: picks.clone(),
            ..Default::default()
        };
        assert!(selection.snapshot().save(&desktop).is_err());
        persistence::write_preferences(&desktop, "selection.json", &picks).unwrap();
        assert!(restore(&desktop, &[]).is_err());
    }
}

#[test]
fn selected_album_uses_the_tracks_checked_in_the_editor() {
    use crate::app::CatalogAction;
    let mut app = browser();
    app.catalog_snapshot("catalog-album");
    let album = app.catalog.album().unwrap();
    let source = album.inspection.clone();
    let _ = app.update_selection(Action::Toggle(SearchKind::Albums, album.id.clone()));
    let id = app.selection.items[0].id.clone();
    let _ = app.update_catalog(CatalogAction::Review);
    let _ = app.update(Message::Toggle(1, false));
    let _ = app.update(Message::Toggle(2, false));
    let edited = app.review.as_ref().unwrap().plan(app.auth.clone()).unwrap();
    let _ = app.update_catalog(CatalogAction::Back);
    let _ = app.update_selection(Action::Open);
    // Deliver the same edition as the provider response, using the offline source.
    app.prepare_pick(id.clone(), Ok(source));
    let batch = &app.selection.prepared[&id].as_ref().unwrap().plan;
    assert_eq!(edited.source_url, batch.source_url);
    assert_eq!(edited.tracks.len(), 3);
    assert_eq!(edited.tracks.len(), batch.tracks.len());
}

#[test]
fn corrected_song_tags_survive_returning_to_the_selection() {
    use crate::app::CatalogAction;
    let mut app = browser();
    pick(&mut app, "abcdefghijk");
    let id = app.selection.items[0].id.clone();
    let _ = app.update_catalog(CatalogAction::OpenResult(
        SearchKind::Songs,
        "abcdefghijk".into(),
    ));
    let review = app.review.as_mut().unwrap();
    let mut tags = review.inspection.tracks[0].metadata.clone();
    tags.title = "My corrected title".into();
    review.edit_track(0, tags).unwrap();
    let edited = review.plan(app.auth.clone()).unwrap();
    let _ = app.update_catalog(CatalogAction::Browse);
    let _ = app.update_selection(Action::Open);
    let batch = &app.selection.prepared[&id].as_ref().unwrap().plan;
    assert_eq!(edited.source_url, batch.source_url);
    assert_eq!(
        edited.tracks[0].metadata.title,
        batch.tracks[0].metadata.title
    );
}

#[test]
fn queueing_a_selected_song_directly_consumes_the_same_occurrence() {
    use crate::app::CatalogAction;
    let mut app = browser();
    let root = tempfile::tempdir().unwrap();
    let desktop = offline_desktop(root.path());
    pick(&mut app, "abcdefghijk");
    let _ = app.update_catalog(CatalogAction::OpenResult(
        SearchKind::Songs,
        "abcdefghijk".into(),
    ));
    let review = app.review.as_ref().unwrap();
    let identity = review.identity();
    let first = desktop
        .queue_download(
            review.plan(app.auth.clone()).unwrap(),
            DownloadDestination::Picked(root.path().join("First")),
            identity.clone(),
        )
        .unwrap();
    let _ = app.download_queued(identity, Ok(Box::new(first)));
    assert!(app.selection.items.is_empty());
    let queued = desktop.downloads().unwrap();
    assert_eq!(queued.len(), 1);
}

fn offline_desktop(root: &std::path::Path) -> Desktop {
    Desktop::with_directories(
        root.join("data"),
        root.join("cache"),
        root.join("resources"),
        root.join("home"),
    )
    .unwrap()
}

#[test]
fn removing_the_open_album_keeps_its_edited_one_off_and_navigation() {
    use crate::app::CatalogAction;
    let mut app = browser();
    app.selection.wide = true;
    app.catalog_snapshot("catalog-album");
    let _ = app.update_catalog(CatalogAction::Review);
    let _ = app.update(Message::Toggle(0, false));
    let _ = app.update_selection(Action::ToggleCurrent);
    assert!(app.current_selected());
    let id = app.selection.items[0].id.clone();
    assert_eq!(
        app.selection.prepared[&id]
            .as_ref()
            .unwrap()
            .plan
            .tracks
            .len(),
        4
    );
    let _ = app.update_selection(Action::Remove(id));
    assert!(app.reviewing_catalog_album());
    assert!(app.can_preview());
    assert!(!app.current_selected());
    assert_eq!(app.review.as_ref().unwrap().selected.len(), 4);
    let _ = app.update_catalog(CatalogAction::Back);
    let _ = app.update_catalog(CatalogAction::ReturnToReview);
    assert!(app.reviewing_catalog_album());
    assert_eq!(app.review.as_ref().unwrap().selected.len(), 4);
}

#[test]
fn switching_from_an_edited_one_off_reuses_an_already_selected_song() {
    use crate::app::CatalogAction;
    let mut app = browser();
    pick(&mut app, "abcdefghijk");
    let id = app.selection.items[0].id.clone();
    let _ = app.update_catalog(CatalogAction::OpenResult(
        SearchKind::Songs,
        "bcdefghijkl".into(),
    ));
    let _ = app.update(Message::Toggle(0, false));
    let previous = app.review.as_ref().unwrap().identity();
    let _ = app.update_catalog(CatalogAction::Browse);
    let _ = app.update_catalog(CatalogAction::OpenResult(
        SearchKind::Songs,
        "abcdefghijk".into(),
    ));
    assert!(app.catalog.confirm_replace);
    let _ = app.update_catalog(CatalogAction::ConfirmReview);
    assert_eq!(app.review.as_ref().unwrap().identity().session_id, id);
    assert_eq!(app.selection.items.len(), 2);
    assert_eq!(app.selection.items[1].id, previous.session_id);
    assert!(!app.selection.items[1].has_tracks());
}

#[test]
fn switching_sidebar_items_restores_the_edited_album_when_browsing_again() {
    use crate::app::CatalogAction;
    let mut app = browser();
    app.selection.wide = true;
    pick(&mut app, "abcdefghijk");
    let song = app.selection.items[0].id.clone();
    app.catalog_snapshot("catalog-album");
    let _ = app.update_catalog(CatalogAction::Review);
    let _ = app.update_selection(Action::ToggleCurrent);
    let _ = app.update(Message::Toggle(2, false));
    let original = app.review.as_ref().unwrap().identity();
    let _ = app.update_selection(Action::Edit(song.clone()));
    assert_eq!(app.review.as_ref().unwrap().identity().session_id, song);
    let _ = app.update_catalog(CatalogAction::Browse);
    assert!(app.reviewing_catalog_album());
    let restored = app.review.as_ref().unwrap();
    assert_eq!(restored.identity(), original);
    assert!(!restored.selected.contains(&2));
}

#[test]
fn selection_restart_keeps_edits_and_folder_and_ignores_an_older_completion() {
    use crate::app::CatalogAction;
    let mut app = browser();
    let root = tempfile::tempdir().unwrap();
    let desktop = offline_desktop(root.path());
    app.catalog_snapshot("catalog-album");
    let _ = app.update_catalog(CatalogAction::Review);
    let before = app.review.as_ref().unwrap();
    let id = before.identity().session_id;
    desktop.save_review(before.draft()).unwrap();
    let _ = app.update_selection(Action::ToggleCurrent);
    let _ = app.update_selection(Action::Open);
    let old = app.ready_entries();
    let _ = app.update(Message::ClosePanel);
    let _ = app.update(Message::Toggle(1, false));
    let _ = app.update_selection(Action::Open);
    let _ = app.set_selection_folder(&id, root.path().to_owned());
    app.selection.snapshot().save(&desktop).unwrap();
    assert!(desktop.read_review().unwrap().is_none());
    let queued = desktop.queue_selection(old).unwrap();
    assert!(queued[0].result.is_ok());
    let _ = app.selection_queued(Ok(queued));
    assert!(app.current_selected());
    let mut restarted = browser();
    restarted
        .selection
        .install(restore(&desktop, &desktop.downloads().unwrap()));
    let _ = restarted.update_selection(Action::Open);
    assert_eq!(restarted.ready_entries()[0].plan.tracks.len(), 4);
    let _ = restarted.update_selection(Action::Edit(id));
    assert_eq!(restarted.destination.once.as_deref(), Some(root.path()));
    assert!(!restarted.review.as_ref().unwrap().selected.contains(&1));
}

#[test]
fn queue_ready_preserves_unresolved_items_and_uses_current_access() {
    let mut app = browser();
    let root = tempfile::tempdir().unwrap();
    let desktop = offline_desktop(root.path());
    app.auth.browser = Some(audio_engine::Browser::Firefox);
    app.defaults.location = DefaultLocation::Ask;
    pick(&mut app, "abcdefghijk");
    pick(&mut app, "bcdefghijkl");
    let _ = app.update_selection(Action::Open);
    let id = app.selection.items[0].id.clone();
    let unresolved = app.selection.items[1].id.clone();
    let _ = app.set_selection_folder(&id, root.path().to_owned());
    app.auth = Default::default();
    app.example = false;
    app.desktop = Some(desktop.clone());
    assert!(app.can_queue_selection());
    let entries = app.ready_entries();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].plan.auth.browser.is_none());
    let _ = app.selection_queued(desktop.queue_selection(entries));
    assert_eq!(app.selection.items.len(), 1);
    assert_eq!(app.selection.items[0].id, unresolved);
    assert_eq!(app.selection.ready(), 0);
    assert_eq!(app.panel, Panel::Selection);
}

#[test]
fn selected_discard_clears_only_the_active_occurrence() {
    use crate::app::CatalogAction;
    let mut app = browser();
    pick(&mut app, "abcdefghijk");
    pick(&mut app, "bcdefghijkl");
    let second = app.selection.items[1].id.clone();
    let _ = app.update_catalog(CatalogAction::OpenResult(
        SearchKind::Songs,
        "abcdefghijk".into(),
    ));
    app.example = false;
    let _ = app.update(Message::Reset);
    let _ = app.update(Message::ConfirmReset);
    assert!(app.review.is_none());
    assert_eq!(app.selection.items.len(), 1);
    assert_eq!(app.selection.items[0].id, second);
    assert!(app.catalog.visible);
}

#[test]
fn stale_album_scans_cannot_overwrite_the_explicit_destination() {
    use crate::app::CatalogAction;
    let mut app = browser();
    let root = tempfile::tempdir().unwrap();
    app.defaults.library = Some(MusicFolder {
        root: root.path().to_owned(),
        rule: PathRule::default(),
    });
    app.defaults.organize = true;
    app.catalog_snapshot("catalog-album");
    let _ = app.update_catalog(CatalogAction::Review);
    app.example = false;
    app.selection.wide = true;
    let _ = app.update_selection(Action::ToggleCurrent);
    assert_eq!(app.selection.ready(), 0);
    let _ = app.scan_selection();
    let (token, id) = app.selection.scan.clone().unwrap();
    let _ = app.set_selection_folder(&id, root.path().to_owned());
    let _ = app.update_selection(Action::Scanned(token, Err("old scan".into())));
    assert_eq!(app.selection.ready(), 1);
    assert!(matches!(
        app.ready_entries()[0].destination,
        DownloadDestination::Picked(_)
    ));
}

#[test]
fn an_album_edited_from_the_sidebar_uses_the_same_detail_page() {
    use crate::app::CatalogAction;
    let mut app = browser();
    app.selection.wide = true;
    app.catalog_snapshot("catalog-album");
    let album = app.catalog.album().unwrap().id.clone();
    let _ = app.update_selection(Action::Toggle(SearchKind::Albums, album.clone()));
    let id = app.selection.items[0].id.clone();
    let _ = app.update_catalog(CatalogAction::Back);
    let _ = app.update_selection(Action::Edit(id.clone()));
    assert!(app.reviewing_catalog_album());
    assert_eq!(app.catalog.album().unwrap().id, album);
    assert_eq!(app.review.as_ref().unwrap().identity().session_id, id);
    let _ = app.update(Message::Toggle(1, false));
    let _ = app.update_catalog(CatalogAction::Back);
    assert!(app.catalog.search_home());
    assert_eq!(app.ready_entries()[0].plan.tracks.len(), 4);
}

#[test]
fn malformed_links_stay_on_the_visible_selection_while_editing_a_song() {
    for wide in [false, true] {
        let mut app = browser();
        app.selection.wide = wide;
        pick(&mut app, "abcdefghijk");
        let _ = app.update_catalog(crate::app::CatalogAction::OpenResult(
            SearchKind::Songs,
            "abcdefghijk".into(),
        ));
        if !wide {
            let _ = app.update_selection(Action::Open);
        }
        assert!(app.showing_selection() && !app.catalog.visible);
        let _ = app.update_selection(Action::Pasted(
            "https://youtu.be/fixture0001\ninvalid".into(),
        ));
        assert_eq!(app.selection.items.len(), 1);
        assert!(app.selection.error.as_deref().unwrap().contains("Link 2"));
        assert!(app.catalog.error.is_none());
    }
}

#[test]
fn a_selected_song_uses_its_imported_cover_and_respects_omission() {
    let mut app = browser();
    app.selection.wide = true;
    pick(&mut app, "abcdefghijk");
    let _ = app.update_catalog(crate::app::CatalogAction::OpenResult(
        SearchKind::Songs,
        "abcdefghijk".into(),
    ));
    let (asset, file) = crate::example::cover().unwrap();
    let expected = format!("owned-cover:{}", asset.id);
    let _ = app.update(Message::CoverImported(Ok((asset, file.path().to_owned()))));
    assert_eq!(
        app.selection.artwork(&app.selection.items[0]),
        Some(expected)
    );
    let _ = app.change_review(|review| {
        review.preferences.artwork_mode = audio_engine::ArtworkMode::None;
        review.changed()
    });
    assert_eq!(app.selection.artwork(&app.selection.items[0]), None);
}

#[test]
fn queue_label_counts_only_ready_occurrences_and_their_selected_tracks() {
    let mut app = browser();
    app.selection.wide = true;
    pick(&mut app, "defghijklmn");
    assert_eq!(app.selection.queue_label(), "Queue 1 item · 1 track");
    app.catalog_snapshot("catalog-album");
    let _ = app.update_catalog(crate::app::CatalogAction::Review);
    let _ = app.update_selection(Action::ToggleCurrent);
    for index in [3, 4] {
        let _ = app.update(Message::Toggle(index, false));
    }
    assert_eq!(app.selection.queue_label(), "Queue 2 items · 4 tracks");
    let id = &app.selection.items[1].id;
    app.selection
        .prepared
        .get_mut(id)
        .unwrap()
        .as_mut()
        .unwrap()
        .checking = true;
    assert_eq!(app.selection.queue_label(), "Queue 1 ready item · 1 track");
}

#[test]
fn undo_returns_the_exact_edited_occurrence_among_repeated_links() {
    let mut app = browser();
    let url = "https://youtu.be/fixture0001";
    let _ = app.update_selection(Action::Pasted(format!("{url} {url} {url}")));
    let middle = app.selection.items[1].id.clone();
    let mut album = crate::example::album();
    album.source_url = app.selection.items[1].source.title().to_owned();
    app.prepare_pick(middle.clone(), Ok(album));
    let _ = app.update_selection(Action::Edit(middle.clone()));
    let _ = app.update(Message::Toggle(0, false));
    let (asset, file) = crate::example::cover().unwrap();
    let _ = app.update(Message::CoverImported(Ok((asset, file.path().to_owned()))));
    let _ = app.update_selection(Action::Open);
    let _ = app.set_selection_folder(&middle, std::env::temp_dir());
    let first = app.selection.items[0].id.clone();
    app.prepare_pick(first.clone(), Ok(crate::example::album()));
    let _ = app.update_selection(Action::Edit(first.clone()));
    let _ = app.update_selection(Action::Open);
    let before = serde_json::to_vec(&app.selection.items).unwrap();

    let _ = app.update_selection(Action::Remove(middle.clone()));
    assert_eq!(app.selection.items.len(), 2);
    assert_eq!(app.selection.removed_title(), Some("Room to breathe"));
    let _ = app.update_selection(Action::UndoRemoval);
    assert_eq!(serde_json::to_vec(&app.selection.items).unwrap(), before);
    assert_eq!(app.review.as_ref().unwrap().identity().session_id, first);
    let restored = app.selection.prepared[&middle].as_ref().unwrap();
    assert_eq!(restored.plan.tracks.len(), 4);
    assert!(restored.plan.shared_artwork_asset.is_some());
    assert!(app.selection.items[1].overridden());
    assert!(app.selection.removed_title().is_none());
}

#[test]
fn undo_rejoins_the_detached_editor_with_its_latest_changes_in_place() {
    let mut app = browser();
    app.selection.wide = true;
    app.catalog_snapshot("catalog-album");
    let _ = app.update_catalog(crate::app::CatalogAction::Review);
    let _ = app.update_selection(Action::ToggleCurrent);
    let old = app.selection.items[0].id.clone();
    let _ = app.set_selection_folder(&old, std::env::temp_dir());
    let _ = app.update_selection(Action::Pasted("https://youtu.be/fixture0001".into()));
    let _ = app.update_selection(Action::ToggleCurrent);
    assert!(!app.current_selected());
    let _ = app.update(Message::Toggle(1, false));
    let current = app.review.as_ref().unwrap().identity();
    assert_ne!(current.session_id, old);
    let _ = app.update_selection(Action::UndoRemoval);
    assert!(app.current_selected());
    assert_eq!(app.selection.items[0].id, current.session_id);
    assert!(app.selection.items[0].overridden());
    assert_eq!(app.selection.items[0].review().unwrap().selected.len(), 4);
    assert_eq!(
        app.selection.prepared[&current.session_id]
            .as_ref()
            .unwrap()
            .identity,
        current
    );
    let _ = app.update_selection(Action::UndoRemoval);
    assert_eq!(app.selection.items.len(), 2);
}

#[test]
fn undo_works_after_removing_the_last_item_or_closing_the_sidebar() {
    for wide in [false, true] {
        let mut app = browser();
        app.selection.wide = wide;
        pick(&mut app, "abcdefghijk");
        let id = app.selection.items[0].id.clone();
        let _ = app.update_selection(Action::Open);
        if wide {
            assert!(!app.selection.in_sidebar());
            pick(&mut app, "abcdefghijk");
        } else {
            let _ = app.update_selection(Action::Remove(id.clone()));
        }
        assert!(app.selection.items.is_empty());
        assert_eq!(app.panel, Panel::Workspace);
        assert!(app.selection.removed_title().is_some());
        let _ = app.update(Message::Selection(Action::UndoRemoval));
        assert_eq!(app.selection.items[0].id, id);
        assert!(app.selection.removed_title().is_none());
    }
}

#[test]
fn dismissal_readding_and_queue_admission_invalidate_undo() {
    let mut app = browser();
    app.selection.wide = true;
    pick(&mut app, "abcdefghijk");
    let remove = |app: &mut App| {
        let id = app.selection.items[1].id.clone();
        let _ = app.update_selection(Action::Remove(id));
        assert!(app.selection.removed_title().is_some());
    };
    pick(&mut app, "bcdefghijkl");
    remove(&mut app);
    let _ = app.update_selection(Action::DismissRemoval);
    let _ = app.update_selection(Action::UndoRemoval);
    assert_eq!(app.selection.items.len(), 1);
    pick(&mut app, "bcdefghijkl");
    remove(&mut app);
    pick(&mut app, "bcdefghijkl");
    let _ = app.update_selection(Action::UndoRemoval);
    assert_eq!(app.selection.items.len(), 2);
    remove(&mut app);
    let root = tempfile::tempdir().unwrap();
    let desktop = offline_desktop(root.path());
    let _ = app.selection_queued(desktop.queue_selection(app.ready_entries()));
    assert!(app.selection.items.is_empty());
    let _ = app.update_selection(Action::UndoRemoval);
    assert!(app.selection.items.is_empty());
}

#[test]
fn discarding_the_detached_review_cannot_restore_its_removed_pick() {
    let mut app = browser();
    app.selection.wide = true;
    app.catalog_snapshot("catalog-album");
    let _ = app.update_catalog(crate::app::CatalogAction::Review);
    let _ = app.update_selection(Action::ToggleCurrent);
    let _ = app.update_selection(Action::ToggleCurrent);
    assert!(app.selection.removed_title().is_some());
    app.example = false;
    let _ = app.update(Message::Reset);
    let _ = app.update(Message::ConfirmReset);
    assert!(app.selection.removed_title().is_none());
    let _ = app.update_selection(Action::UndoRemoval);
    assert!(app.selection.items.is_empty());
}

#[test]
fn undo_clears_the_request_to_keep_an_already_restored_review() {
    let mut app = browser();
    app.selection.wide = true;
    pick(&mut app, "abcdefghijk");
    pick(&mut app, "bcdefghijkl");
    let first = app.selection.items[0].id.clone();
    let second = app.selection.items[1].id.clone();
    let _ = app.update_selection(Action::Edit(first.clone()));
    let _ = app.update(Message::Toggle(0, false));
    let _ = app.update_selection(Action::Remove(first));
    let _ = app.update_selection(Action::Edit(second.clone()));
    assert_eq!(app.selection.pending_edit.as_ref(), Some(&second));
    assert!(app.selection.error.is_some());

    let _ = app.update_selection(Action::UndoRemoval);
    assert!(app.current_selected());
    assert!(app.selection.pending_edit.is_none());
    assert!(app.selection.error.is_none());
    let _ = app.update_selection(Action::Edit(second.clone()));
    assert_eq!(app.review.as_ref().unwrap().identity().session_id, second);
    assert_eq!(app.selection.items.len(), 2);
}
