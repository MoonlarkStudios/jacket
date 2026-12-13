use super::{control, Action};
use crate::app::{App, Cleanup, Message};
use crate::style;
use iced::widget::{column, container, row, rule, space, text, Column};
use iced::{Alignment, Element, Length};
use jacket_desktop::{RetainedId, RetainedJob};
use std::time::Duration;

fn size(bytes: u64) -> String {
    let (scale, unit) = match bytes {
        0..1_000 => return format!("{bytes} B"),
        1_000..1_000_000 => (1_000, "KB"),
        1_000_000..1_000_000_000 => (1_000_000, "MB"),
        _ => (1_000_000_000, "GB"),
    };
    format!("{:.1} {unit}", bytes as f64 / f64::from(scale))
}

fn age(duration: Duration) -> String {
    let minutes = duration.as_secs() / 60;
    match minutes {
        0 => "Just now".into(),
        1..60 => format!("{minutes} min ago"),
        60..1440 => format!("{} hr ago", minutes / 60),
        1440..2880 => "1 day ago".into(),
        _ => format!("{} days ago", minutes / 1440),
    }
}

pub(super) fn list<'a>(app: &'a App, jobs: &'a [RetainedJob]) -> Column<'a, Message> {
    let p = app.presentation();
    let queue = &app.downloads;
    if queue.measuring {
        return column![text("Checking temporary files…").size(14)];
    }
    if jobs.is_empty() {
        return if queue.error.is_some() {
            column![]
        } else {
            column![text("No temporary files to remove.")
                .size(14)
                .color(p.colors.text_muted)]
        };
    }
    let total = jobs
        .iter()
        .fold(0u64, |total, job| total.saturating_add(job.bytes));
    let mut list = column![
        text(format!("{} in temporary files",size(total))).size(18).font(style::semibold()),
        text("Jacket keeps unfinished downloads so you can retry them. Removing temporary files leaves your saved music intact.").size(14).color(p.colors.text_muted),
    ].spacing(14);
    for (i, job) in jobs.iter().enumerate() {
        let kind = match &job.id {
            RetainedId::Download(_) => "Unfinished download",
            RetainedId::Legacy(_) => "Earlier recovery",
            RetainedId::Leftover(_) => "Saved download",
        };
        list = list.push(rule::horizontal(1).style(p.line())).push(
            row![
                column![
                    text(&job.title)
                        .size(15)
                        .font(style::semibold())
                        .wrapping(text::Wrapping::WordOrGlyph),
                    text(format!("{kind}  ·  {}", age(job.age)))
                        .size(12)
                        .color(p.colors.text_muted),
                ]
                .spacing(4)
                .width(Length::Fill),
                text(size(job.bytes)).size(14),
                control(
                    app,
                    format!("remove-storage-{i}"),
                    "Remove…".into(),
                    Action::Delete(job.id.clone()),
                    !queue.writing() && queue.confirm.is_none()
                )
            ]
            .spacing(16)
            .align_y(Alignment::Center),
        );
        if matches!(&queue.confirm, Some(Cleanup::Retained(id)) if *id == job.id) {
            list = list.push(confirm(app));
        }
    }
    list
}

pub(super) fn confirm(app: &App) -> Element<'_, Message> {
    let p = app.presentation();
    let (description, label) = match &app.downloads.confirm {
        Some(Cleanup::History(ids)) => (
            format!("Clear {} saved {} from history? Your music and temporary files will stay on disk.",ids.len(),
                if ids.len() == 1 {"entry"} else {"entries"}), "Clear history"),
        Some(Cleanup::Retained(RetainedId::Leftover(_))) => ("Remove leftover temporary files? Your saved music and history will stay in place.".into(), "Remove files"),
        _ => ("Remove this download and its temporary files? You’ll lose its progress and won’t be able to resume it. Saved music stays on disk.".into(),"Remove download"),
    };
    container(
        column![
            text(description).size(14),
            row![
                space::horizontal(),
                control(app, "keep-downloads", "Cancel".into(), Action::Keep, true),
                control(
                    app,
                    "confirm-cleanup",
                    label.into(),
                    Action::Confirm,
                    !app.example
                )
            ]
            .spacing(10)
        ]
        .spacing(12),
    )
    .padding(14)
    .width(Length::Fill)
    .style(move |_| p.panel())
    .into()
}
