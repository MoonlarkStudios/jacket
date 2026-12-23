use super::{browser, offline_desktop, pick, restore, Action, DownloadDestination, Message};
use audio_engine::AudioFormat;
use jacket_core::Review;
use std::fs;

#[test]
fn promoting_a_legacy_review_keeps_its_identity_alongside_other_picks() {
    let root = tempfile::tempdir().unwrap();
    let desktop = offline_desktop(root.path());
    let mut app = browser();
    pick(&mut app, "abcdefghijk");
    let first = app.selection.items[0].id.clone();
    app.selection.snapshot().save(&desktop).unwrap();
    let mut legacy = Review::new(crate::example::album(), AudioFormat::Mp3).draft();
    legacy.session_id = "legacy".into();
    legacy.selected = vec![1, 2];
    assert!(desktop.save_review(legacy).unwrap());
    app.review = Some(Review::from_draft(desktop.read_review().unwrap().unwrap()).unwrap());
    let _ = app.update_selection(Action::ToggleCurrent);
    app.selection.snapshot().save(&desktop).unwrap();
    assert!(desktop.read_review().unwrap().is_none());

    let restored = restore(&desktop, &[]).unwrap();
    assert_eq!(restored.items.len(), 2);
    assert_eq!(restored.items[0].id, first);
    let review = restored.items[1].review().unwrap();
    assert_eq!(review.identity().session_id, "legacy");
    assert_eq!(review.selected, [1, 2].into());
    desktop
        .queue_download(
            review.plan(Default::default()).unwrap(),
            DownloadDestination::Picked(root.path().join("Album")),
            review.identity(),
        )
        .unwrap();
    let remaining = restore(&desktop, &desktop.downloads().unwrap()).unwrap();
    assert_eq!(remaining.items.len(), 1);
    assert_eq!(remaining.items[0].id, first);
}

#[test]
fn invalid_promotion_neither_replaces_the_selection_nor_retires_the_original() {
    let root = tempfile::tempdir().unwrap();
    let desktop = offline_desktop(root.path());
    let mut app = browser();
    pick(&mut app, "abcdefghijk");
    app.selection.snapshot().save(&desktop).unwrap();
    let mut review = Review::new(crate::example::album(), AudioFormat::Mp3);
    let original = review.identity();
    assert!(desktop.save_review(review.draft()).unwrap());
    review.preferences.title = "x".repeat(16_385);
    review.changed().unwrap();
    app.review = Some(review);
    let _ = app.update_selection(Action::ToggleCurrent);
    assert!(app.selection.snapshot().save(&desktop).is_err());
    assert_eq!(restore(&desktop, &[]).unwrap().items.len(), 1);
    assert_eq!(
        desktop.read_review().unwrap().unwrap().session_id,
        original.session_id
    );
}

#[test]
fn first_add_after_an_unreadable_selection_preserves_the_original_across_restarts() {
    let root = tempfile::tempdir().unwrap();
    let desktop = offline_desktop(root.path());
    let path = desktop.data_root().join("selection.json");
    let damaged = b"[incomplete";
    fs::write(&path, damaged).unwrap();
    let mut app = browser();
    app.selection.install(restore(&desktop, &[]));
    assert!(app.selection.preserve_original);
    assert_eq!(fs::read(&path).unwrap(), damaged);
    pick(&mut app, "abcdefghijk");
    let result = app.selection.snapshot().save(&desktop);
    let _ = app.update(Message::Selection(Action::Saved(result)));
    assert!(!app.selection.preserve_original);
    assert!(app.selection.save_error.is_none());
    let mut restarted = browser();
    restarted.selection.install(restore(&desktop, &[]));
    assert_eq!(restarted.selection.items.len(), 1);
    pick(&mut restarted, "bcdefghijkl");
    restarted.selection.snapshot().save(&desktop).unwrap();
    assert_eq!(restore(&desktop, &[]).unwrap().items.len(), 2);
    let backups = fs::read_dir(desktop.data_root())
        .unwrap()
        .map(Result::unwrap)
        .filter(|file| {
            file.file_name()
                .to_string_lossy()
                .starts_with("selection-backup-")
        })
        .collect::<Vec<_>>();
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read(backups[0].path()).unwrap(), damaged);
}

#[test]
fn a_failed_backup_leaves_the_original_in_place_and_the_edit_unsaved() {
    let root = tempfile::tempdir().unwrap();
    let desktop = offline_desktop(root.path());
    let path = desktop.data_root().join("selection.json");
    fs::create_dir(&path).unwrap();
    let mut app = browser();
    app.selection.install(restore(&desktop, &[]));
    pick(&mut app, "abcdefghijk");
    let result = app.selection.snapshot().save(&desktop);
    let _ = app.update(Message::Selection(Action::Saved(result)));
    assert!(path.is_dir());
    assert!(app.selection.preserve_original);
    assert!(app.selection.save_error.unwrap().contains("back up"));
}

#[test]
fn failed_cleanup_keeps_readable_picks_and_retries_the_latest_snapshot() {
    let root = tempfile::tempdir().unwrap();
    let desktop = offline_desktop(root.path());
    let mut app = browser();
    pick(&mut app, "abcdefghijk");
    pick(&mut app, "bcdefghijkl");
    let _ = app.update_selection(Action::Open);
    app.selection.snapshot().save(&desktop).unwrap();
    let remaining = app.selection.items[1].id.clone();
    let mut entries = app.ready_entries();
    entries.truncate(1);
    assert!(desktop.queue_selection(entries).unwrap()[0].result.is_ok());
    let downloads = desktop.downloads().unwrap();
    // Fail the review reconciliation at the end of cleanup.
    let record = desktop.data_root().join("review-library/draft/review.json");
    let previous = fs::read(&record).unwrap();
    fs::write(&record, b"broken").unwrap();
    let mut restarted = browser();
    let restored = restore(&desktop, &downloads).unwrap();
    assert!(restored.cleanup_error.is_some());
    restarted.selection.install(Ok(restored));
    assert!(restarted.selection.save_error.is_none());
    assert!(!restarted.selection.preserve_original);
    assert_eq!(restarted.selection.items.len(), 1);
    assert_eq!(restarted.selection.items[0].id, remaining);
    fs::write(&record, previous).unwrap();
    pick(&mut restarted, "abcdefghijk");
    restarted.selection.snapshot().save(&desktop).unwrap();
    let restored = restore(&desktop, &downloads).unwrap();
    assert_eq!(restored.items.len(), 2);
    assert_eq!(restored.items[0].id, remaining);
    assert!(restored.cleanup_error.is_none());
}
