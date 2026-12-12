use super::*;
use crate::app::SelectionAction as Action;
use audio_engine::AudioFormat;
use jacket_core::{MusicFolder, PathRule};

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
fn album_and_song_remain_separate_and_a_batch_folder_is_temporary() {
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
    app.set_selection_folder(Some(folder.clone()));
    for result in app.selection.prepared.values() {
        assert!(
            matches!(&result.as_ref().unwrap().destination,Ok(Some(DownloadDestination::Picked(path))) if path.parent() == Some(folder.as_path()))
        );
    }
    let _ = app.update(Message::ClosePanel);
    assert!(app.selection.folder.is_none());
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
    assert!(app.selection.missing_folder());
    assert_eq!(app.selection.ready(), 0);
    let failed = app.selection.items[1].id.clone();
    assert!(app.selection.prepared[&failed].is_err());
    app.set_selection_folder(Some(std::env::temp_dir()));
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
    let desktop = Desktop::with_directories(
        root.path().join("data"),
        root.path().join("cache"),
        root.path().join("resources"),
        root.path().join("home"),
    )
    .unwrap();
    let mut app = browser();
    pick(&mut app, "abcdefghijk");
    pick(&mut app, "bcdefghijkl");
    save(&desktop, &app.selection.items).unwrap();
    let previous = Review::new(crate::example::album(), AudioFormat::Mp3);
    desktop.save_review(previous.draft()).unwrap();
    let _ = app.update_selection(Action::Open);
    let first = &app.selection.items[0].id;
    let second = app.selection.items[1].id.clone();
    let job = SelectedDownload {
        id: first.clone(),
        plan: app.selection.prepared[first].as_ref().unwrap().plan.clone(),
        destination: DownloadDestination::Picked(root.path().join("First")),
    };
    let results = desktop.queue_selection(vec![job]).unwrap();
    assert!(results[0].result.is_ok());
    let picks = restore(&desktop, &desktop.downloads().unwrap()).unwrap();
    assert_eq!(picks.len(), 1);
    assert_eq!(picks[0].id, second);
    assert_eq!(restore(&desktop, &[]).unwrap().len(), 1);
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
    let desktop = Desktop::with_directories(
        root.path().join("data"),
        root.path().join("cache"),
        root.path().join("resources"),
        root.path().join("home"),
    )
    .unwrap();
    let pick = Pick::new(Source::Link("https://youtu.be/fixture0001".into()));
    save(&desktop, &[pick.clone(), pick]).unwrap();
    assert!(restore(&desktop, &[]).is_err());
    let invalid = Pick::new(Source::Link("file:///tmp/song".into()));
    save(&desktop, &[invalid]).unwrap();
    assert!(restore(&desktop, &[]).is_err());
}
