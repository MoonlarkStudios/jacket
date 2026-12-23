use super::{
    App, Cleanup, DownloadAction as Action, DownloadSurface, Group, Message, Panel, RetainedId,
};
use jacket_desktop::RetainedJob;

fn downloads() -> App {
    let (mut app, _) = App::new();
    app.example = true;
    app.loading = false;
    app.downloads.example(DownloadSurface::Page);
    app
}

#[test]
fn active_and_attention_outrank_recent_saves_and_waiting_stays_fifo() {
    let mut app = downloads();
    let queue = &mut app.downloads;
    let mut another = queue.items.last().unwrap().clone();
    another.recipe.job_id = "example-5".into();
    queue.insert(another);
    assert_eq!(queue.position(), Some((3, 5)));
    let ids: Vec<_> = queue
        .ordered()
        .map(|item| item.recipe.job_id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "example-3",
            "example-2",
            "example-4",
            "example-5",
            "example-1"
        ]
    );
    queue.sample_active = None;
    queue.items[2].recipe.progress.stage = "cancelled".into();
    for job in &mut queue.items[3..] {
        job.recipe.progress.stage = "complete".into();
    }
    assert_eq!(queue.count(Group::Attention), 1);
    assert_eq!(queue.outstanding(), 0);
    assert_eq!(queue.ordered().next().unwrap().recipe.job_id, "example-2");
    assert_eq!(queue.count(Group::Stopped), 1);
    assert_eq!(queue.count(Group::Saved), 3);
}

#[test]
fn retry_options_are_local_until_confirmed_and_access_settings_return_to_the_job() {
    let mut app = downloads();
    let id = "example-2".to_owned();
    let original = app.downloads.items[1].recipe.output_path.clone();
    app.url = "https://www.youtube.com/watch?v=other000001".into();
    app.downloads.items[1].recipe.plan.source_url =
        "https://www.youtube.com/watch?v=track000001".into();
    let _ = app.update_downloads(Action::Repair(id.clone()));
    let _ = app.update_downloads(Action::FolderPicked(id.clone(), Ok(Some("/other".into()))));
    let _ = app.update_downloads(Action::FolderPicked(id, Ok(None)));
    let _ = app.update_downloads(Action::Access);
    assert_eq!(app.panel, Panel::Access);
    assert_eq!(
        app.access_target().unwrap(),
        app.downloads.items[1].recipe.plan.source_url
    );
    let _ = app.update(Message::Escape);
    assert_eq!(app.panel, Panel::Workspace);
    assert_eq!(app.downloads.surface, DownloadSurface::Page);
    assert!(!app.downloads.repair.as_ref().unwrap().current_access);
    let _ = app.update_downloads(Action::UseCurrentAccess);
    let edit = app.downloads.repair.as_ref().unwrap();
    assert!(edit.current_access);
    assert_eq!(
        edit.destination.as_ref().unwrap(),
        std::path::Path::new("/other/Along the River")
    );
    let _ = app.update(Message::Escape);
    assert!(app.downloads.repair.is_none());
    assert_eq!(app.downloads.items[1].recipe.output_path, original);
    assert_eq!(app.downloads.surface, DownloadSurface::Page);
}

#[test]
fn confirming_history_cannot_remove_a_new_completion_or_a_failed_job() {
    let mut app = downloads();
    app.downloads.announce_outcome("example-1");
    assert!(app.downloads.notice().unwrap().reveal.is_some());
    let _ = app.update_downloads(Action::ClearHistory);
    let Some(Cleanup::History(ids)) = &app.downloads.confirm else {
        panic!("confirmation")
    };
    assert_eq!(ids, &["example-1"]);
    app.downloads.items[3].recipe.progress.stage = "complete".into();
    let _ = app.update_downloads(Action::Cleared(Ok(vec![("example-1".into(), Ok(()))])));
    assert!(app.downloads.notice().is_none());
    assert_eq!(app.downloads.count(Group::Saved), 1);
    assert_eq!(app.downloads.count(Group::Attention), 1);
    assert_eq!(
        app.downloads.items.last().unwrap().recipe.job_id,
        "example-4"
    );
}

#[test]
fn failed_storage_cleanup_keeps_the_job_and_back_cancels_before_leaving() {
    let mut app = downloads();
    let id = RetainedId::Download("example-2".into());
    app.downloads.storage = Some(vec![RetainedJob {
        id: id.clone(),
        title: "Sample".into(),
        age: std::time::Duration::ZERO,
        bytes: 100,
    }]);
    let _ = app.update_downloads(Action::Delete(id.clone()));
    assert!(app.downloads.confirm.is_some());
    let _ = app.update(Message::Escape);
    assert!(app.downloads.confirm.is_none());
    assert!(app.downloads.storage.is_some());
    let _ = app.update_downloads(Action::Deleted(id, Err("Drive disconnected".into())));
    assert_eq!(app.downloads.count(Group::Attention), 1);
    assert_eq!(app.downloads.storage.as_ref().unwrap().len(), 1);
    assert!(app
        .downloads
        .error
        .as_deref()
        .unwrap()
        .contains("Drive disconnected"));
    let _ = app.update(Message::Escape);
    assert!(app.downloads.storage.is_none());
    assert_eq!(app.downloads.surface, DownloadSurface::Page);
}

#[test]
fn completed_job_replaces_the_queued_notice_with_its_final_path() {
    let mut app = downloads();
    let queue = &mut app.downloads;
    let id = queue.items[3].recipe.job_id.clone();
    queue.announce_submission(vec![id.clone()]);
    assert!(queue.notice().unwrap().title.starts_with("Queued"));
    let item = &mut queue.items[3];
    item.recipe.output_path = "Music/Northbound (2)".into();
    item.recipe.progress.stage = "complete".into();
    item.can_reveal = true;
    queue.announce_outcome(&id);
    let notice = queue.notice().unwrap();
    assert_eq!(notice.title, "Northbound saved");
    assert_eq!(notice.detail.as_deref(), Some("Music/Northbound (2)"));
    assert_eq!(notice.reveal.as_ref().unwrap().0, id);

    queue.items[3].can_reveal = false;
    queue.announce_outcome(&id);
    assert!(queue.notice().unwrap().reveal.is_none());
}

#[test]
fn overlapping_batches_keep_separate_counts_including_early_cancellation() {
    let mut app = downloads();
    let queue = &mut app.downloads;
    queue.sample_active = None;
    for item in &mut queue.items {
        item.recipe.progress.stage = "queued".into();
    }
    queue.announce_submission(vec!["example-1".into(), "example-2".into()]);
    queue.announce_submission(vec!["example-3".into(), "example-4".into()]);
    let mut stopped = queue.items[3].clone();
    stopped.recipe.progress.stage = "cancelled".into();
    let _ = app.update_downloads(Action::Changed("example-4".into(), Ok(Box::new(stopped))));
    let queue = &mut app.downloads;
    assert_eq!(queue.notice().unwrap().title, "1 cancelled · 1 remaining");
    queue.items[0].recipe.progress.stage = "complete".into();
    queue.announce_outcome("example-1");
    assert_eq!(queue.notice().unwrap().title, "1 saved · 1 remaining");
    queue.items.remove(0);
    queue.items[0].recipe.progress.stage = "failed".into();
    queue.announce_outcome("example-2");
    assert_eq!(queue.notice().unwrap().title, "1 saved · 1 needs attention");
    assert!(queue.notice().unwrap().warning);
    queue.items[1].recipe.progress.stage = "complete".into();
    queue.announce_outcome("example-3");
    assert_eq!(queue.notice().unwrap().title, "1 saved · 1 cancelled");
    assert!(queue.batches.is_empty());
}

#[test]
fn an_organized_save_reports_counts_and_warnings_link_to_downloads() {
    let mut app = downloads();
    let queue = &mut app.downloads;
    let item = &mut queue.items[0];
    item.result = Some(audio_engine::ExportResult {
        output_path: item.recipe.output_path.clone(),
        output_kind: audio_engine::OutputKind::Folder,
        playlist_path: None,
        track_count: 5,
        album_save: Some(audio_engine::AlbumSaveSummary { added: 2, kept: 3 }),
        warnings: vec![],
    });
    queue.announce_outcome("example-1");
    assert!(queue
        .notice()
        .unwrap()
        .title
        .ends_with("2 added · 3 already there"));
    queue.items[0]
        .result
        .as_mut()
        .unwrap()
        .warnings
        .push("Kept playlist".into());
    queue.announce_outcome("example-1");
    let notice = queue.notice().unwrap();
    assert!(notice.warning && notice.reveal.is_none());
}

#[test]
fn a_failed_reveal_from_the_notice_is_visible_in_the_workspace() {
    let mut app = downloads();
    app.downloads.surface = DownloadSurface::Closed;
    app.downloads.announce_outcome("example-1");
    assert!(app.downloads.notice().unwrap().reveal.is_some());
    let _ = app.update_downloads(Action::Revealed(
        "older-save".into(),
        Err("Earlier file missing".into()),
    ));
    assert!(app.downloads.notice().unwrap().reveal.is_some());
    let _ = app.update_downloads(Action::Revealed(
        "example-1".into(),
        Err("Folder moved".into()),
    ));
    assert!(app.downloads.notice().is_none());
    assert_eq!(app.error.as_deref(), Some("Folder moved"));
}

#[test]
fn retry_before_the_batch_finishes_replaces_the_previous_outcome() {
    let mut app = downloads();
    let queue = &mut app.downloads;
    queue.sample_active = None;
    let ids = ["example-1", "example-2", "example-3"];
    for item in &mut queue.items {
        item.recipe.progress.stage = "queued".into();
    }
    queue.announce_submission(ids.iter().map(|id| (*id).to_owned()).collect());
    for (index, stage) in ["failed", "cancelled"].into_iter().enumerate() {
        queue.items[index].recipe.progress.stage = stage.into();
        queue.announce_outcome(ids[index]);
        let mut retry = queue.items[index].clone();
        retry.recipe.progress.stage = "retry-queued".into();
        queue.insert(retry);
        queue.announce_retry(ids[index]);
    }
    assert_eq!(queue.notice().unwrap().title, "3 remaining");
    for (index, id) in ids.iter().enumerate() {
        queue.items[index].recipe.progress.stage = "complete".into();
        queue.announce_outcome(id);
    }
    assert_eq!(queue.notice().unwrap().title, "3 saved");
    assert!(queue.batches.is_empty());
}
