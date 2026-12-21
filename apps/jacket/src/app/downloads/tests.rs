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
    let _ = app.update_downloads(Action::ClearHistory);
    let Some(Cleanup::History(ids)) = &app.downloads.confirm else {
        panic!("confirmation")
    };
    assert_eq!(ids, &["example-1"]);
    app.downloads.items[3].recipe.progress.stage = "complete".into();
    let _ = app.update_downloads(Action::Cleared(Ok(vec![("example-1".into(), Ok(()))])));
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
