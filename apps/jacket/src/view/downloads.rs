mod rows;
mod storage;

use super::focus_button;
use crate::app::DownloadGroup as Group;
use crate::app::{
    App, DownloadAction as Action, Message, Panel, DOWNLOADS_LIST_ID, DOWNLOADS_PANEL_ID,
};
use crate::icons::{self, Icon};
use crate::style;
use iced::widget::{button, column, container, row, rule, scrollable, space, text};
use iced::{Alignment, Element, Length};

fn progress_style(app: &App) -> iced::widget::progress_bar::Style {
    let colors = app.presentation().colors;
    iced::widget::progress_bar::Style {
        background: crate::theme::blend(colors.text_muted, colors.panel, 0.23).into(),
        bar: colors.accent.into(),
        border: iced::border::rounded(3),
    }
}

pub(super) fn trigger(app: &App) -> Element<'_, Message> {
    let count = app.downloads.outstanding();
    let attention = app.downloads.count(Group::Attention);
    let p = app.presentation();
    let active = app.downloads.is_open();
    let enabled = app.panel == Panel::Workspace;
    let color = if !enabled {
        p.derived.disabled
    } else if active {
        p.colors.accent
    } else {
        p.colors.text_muted
    };
    let mut label = column![text("Downloads").size(13)].spacing(2);
    if let Some(progress) = app
        .downloads
        .current_progress()
        .filter(|progress| progress.total > 1)
    {
        label = label.push(
            iced::widget::progress_bar(0.0..=progress.total as f32, progress.completed as f32)
                .length(70)
                .girth(2)
                .style(move |_| progress_style(app)),
        );
    }
    let mut content = row![icons::view(Icon::Download, color, 17.0), label]
        .spacing(5)
        .align_y(Alignment::Center);
    if count > 0 {
        content = content.push(
            container(text(count.to_string()).size(10).font(style::semibold()))
                .padding([1, 5])
                .style(move |_| container::Style {
                    background: Some(p.derived.selection_fill.into()),
                    text_color: Some(if enabled {
                        p.colors.accent
                    } else {
                        p.derived.disabled
                    }),
                    border: iced::Border {
                        radius: 8.0.into(),
                        ..iced::Border::default()
                    },
                    ..container::Style::default()
                }),
        );
    }
    if attention > 0 || app.downloads.error.is_some() {
        content = content.push(icons::view(Icon::Info, p.colors.warning, 17.0));
    }
    focus_button::wrap(
        "open-downloads",
        button(content).padding([6, 9]).style(move |theme, status| {
            if active {
                p.choice(true)(theme, status)
            } else {
                p.quiet()(theme, status)
            }
        }),
        enabled.then_some(Message::Downloads(Action::Toggle)),
        p.colors.accent,
    )
}

pub(super) fn notice(app: &App) -> Option<Element<'static, Message>> {
    let notice = app.downloads.notice()?;
    let p = app.presentation();
    let (control_id, label, action) = if let Some((id, kind)) = &notice.reveal {
        let label = if *kind == audio_engine::OutputKind::Folder {
            "Open folder"
        } else {
            "Show in folder"
        };
        (
            format!("notice-reveal-{id}"),
            label,
            Action::Reveal(id.clone()),
        )
    } else {
        (
            "view-downloads".to_string(),
            "View Downloads",
            Action::OpenPage,
        )
    };
    let mut details = column![text(super::destination::shorten(&notice.title, 72))
        .size(14)
        .font(style::semibold())
        .wrapping(text::Wrapping::WordOrGlyph)]
    .spacing(4)
    .width(Length::Fill);
    if let Some(detail) = &notice.detail {
        details = details.push(
            text(super::destination::shorten(detail, 60))
                .size(12)
                .color(p.colors.text_muted)
                .wrapping(text::Wrapping::WordOrGlyph),
        );
    }
    let (icon, color) = if notice.warning {
        (Icon::Info, p.colors.warning)
    } else if notice.reveal.is_some() {
        (Icon::Check, p.colors.success)
    } else {
        (Icon::Download, p.colors.accent)
    };
    Some(
        container(
            row![
                icons::view(icon, color, 17.0),
                details,
                control(app, control_id, label.into(), action, !app.dialog_open),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding([12, 14])
        .width(Length::Fill)
        .style(move |_| p.surface(p.colors.panel))
        .into(),
    )
}

pub(super) fn dropdown(app: &App, width: f32) -> Element<'_, Message> {
    const RECENT_LIMIT: usize = 3;
    let p = app.presentation();
    let items = &app.downloads.items;
    let recent = app.downloads.ordered().take(RECENT_LIMIT);
    let mut list = column![].width(Length::Fill);
    if let Some(error) = &app.downloads.error {
        list = list.push(text(error).size(12).color(p.colors.danger));
    }
    if items.is_empty() {
        list = list.push(
            text("No downloads yet.")
                .size(13)
                .color(p.colors.text_muted),
        );
    }
    for (index, item) in recent.enumerate() {
        if index > 0 {
            list = list.push(rule::horizontal(1).style(p.line()));
        }
        list = list.push(rows::entry(app, item, true));
    }
    let footer = focus_button::wrap(
        "downloads-open-page",
        button(
            row![
                text("Open Downloads").size(13).width(Length::Fill),
                icons::view(Icon::ArrowRight, p.colors.text_muted, 15.0),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([8, 10])
        .style(p.quiet()),
        Some(Message::Downloads(Action::OpenPage)),
        p.colors.accent,
    );
    container(
        column![
            text("Downloads").size(16).font(style::semibold()),
            summary(app),
            scrollable(list)
                .id(DOWNLOADS_LIST_ID)
                .height(Length::Shrink)
                .width(Length::Fill)
                .direction(style::scroll_direction())
                .style(p.scrollbar()),
            rule::horizontal(1).style(p.line()),
            footer,
        ]
        .spacing(8),
    )
    .id(DOWNLOADS_PANEL_ID)
    .padding(16)
    .width(width.min(410.0))
    .style(move |_| container::Style {
        shadow: iced::Shadow {
            color: p.derived.scrim.scale_alpha(0.48),
            offset: iced::Vector::new(0.0, 5.0),
            blur_radius: 16.0,
        },
        ..p.panel()
    })
    .into()
}

fn summary(app: &App) -> Element<'static, Message> {
    let queue = &app.downloads;
    let p = app.presentation();
    let mut parts = vec![];
    if let Some((index, total)) = queue.position() {
        parts.push(format!("Downloading {index} of {total}"));
    } else if queue.current().is_some() {
        parts.push("Downloading".into());
    } else {
        let waiting = queue.count(Group::Waiting);
        if waiting > 0 {
            parts.push(format!("{waiting} waiting"));
        }
    }
    let saved = queue.count(Group::Saved);
    if saved > 0 {
        parts.push(format!("{saved} saved"));
    }
    let mut summary = row![].spacing(10).align_y(Alignment::Center);
    if !parts.is_empty() {
        summary = summary.push(
            text(parts.join("  ·  "))
                .size(13)
                .color(p.colors.text_muted),
        );
    }
    let attention = queue.count(Group::Attention);
    if attention > 0 {
        if !parts.is_empty() {
            summary = summary.push(text("·").size(13).color(p.colors.text_muted));
        }
        summary = summary.push(
            text(format!(
                "{attention} {} attention",
                if attention == 1 { "needs" } else { "need" }
            ))
            .size(13)
            .color(p.colors.warning),
        );
    }
    summary.into()
}

pub(super) fn page(app: &App, compact: bool) -> Element<'_, Message> {
    let p = app.presentation();
    let queue = &app.downloads;
    let storage = queue.storage.is_some();
    let mut heading = row![
        control(app, "downloads-back", "Back".into(), Action::Close, true),
        text(if storage { "Storage" } else { "Downloads" })
            .font(style::semibold())
            .size(25),
        space::horizontal(),
    ]
    .align_y(Alignment::Center)
    .spacing(12);
    if !storage {
        heading = heading.push(control(
            app,
            "storage",
            "Storage".into(),
            Action::Storage,
            !queue.writing() && !queue.measuring,
        ));
    }
    let mut body = column![heading].spacing(if compact { 9 } else { 12 });
    if let Some(error) = &queue.error {
        body = body.push(text(error).size(13).color(p.colors.danger));
    }
    let list = if let Some(jobs) = &queue.storage {
        storage::list(app, jobs)
    } else if queue.items.is_empty() {
        let empty = column![
            icons::view(Icon::Download, p.colors.accent, 32.0),
            text("No downloads yet").font(style::semibold()).size(19),
            text("Queue a song, album or playlist to track it here.")
                .size(14)
                .color(p.colors.text_muted)
        ]
        .spacing(12)
        .align_x(Alignment::Center);
        column![container(empty).center_x(Length::Fill).padding([64, 12])]
    } else {
        if queue.outstanding() > 0
            || (queue.count(Group::Saved) > 0 && queue.count(Group::Attention) > 0)
        {
            body = body.push(summary(app));
        }
        let mut list = column![]
            .spacing(if compact { 7 } else { 11 })
            .width(Length::Fill);
        let mut previous = None;
        for item in queue.ordered() {
            let group = queue.group(item);
            if previous != Some(group) {
                previous = Some(group);
                if group != Group::Active {
                    let color = if group == Group::Attention {
                        p.colors.warning
                    } else {
                        p.colors.text
                    };
                    let mut section = row![
                        icons::view(
                            match group {
                                Group::Waiting => Icon::Clock,
                                Group::Saved => Icon::Check,
                                Group::Stopped => Icon::Close,
                                _ => Icon::Info,
                            },
                            if group == Group::Saved {
                                p.colors.success
                            } else {
                                color
                            },
                            16.0
                        ),
                        text(group.heading())
                            .size(16)
                            .font(style::semibold())
                            .color(color),
                        text(queue.count(group).to_string())
                            .size(13)
                            .color(p.colors.text_muted),
                        space::horizontal(),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center);
                    if group == Group::Saved && queue.confirm.is_none() {
                        section = section.push(control(
                            app,
                            "clear-history",
                            "Clear history…".into(),
                            Action::ClearHistory,
                            !queue.writing(),
                        ));
                    }
                    list = list.push(
                        container(section).padding(iced::Padding::ZERO.top(if compact {
                            4
                        } else {
                            9
                        })),
                    );
                    if group == Group::Saved && queue.confirm.is_some() {
                        list = list.push(storage::confirm(app));
                    }
                }
            } else {
                list = list.push(rule::horizontal(1).style(p.line()));
            }
            list = list.push(rows::entry(app, item, false));
        }
        list
    };

    body = body.push(
        scrollable(
            list.padding(
                iced::Padding::ZERO
                    .right(14)
                    .bottom(if compact { 6 } else { 20 }),
            ),
        )
        .id(DOWNLOADS_LIST_ID)
        .height(Length::Fill)
        .width(Length::Fill)
        .direction(style::scroll_direction())
        .style(p.scrollbar()),
    );
    container(
        container(body)
            .id(DOWNLOADS_PANEL_ID)
            .padding(if compact { [14, 18] } else { [22, 24] })
            .max_width(880)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .center_x(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn control<'a>(
    app: &App,
    id: impl Into<iced::advanced::widget::Id>,
    label: String,
    action: Action,
    enabled: bool,
) -> Element<'a, Message> {
    let p = app.presentation();
    focus_button::wrap(
        id,
        button(text(label).size(13))
            .padding([7, 10])
            .style(p.secondary()),
        enabled.then_some(Message::Downloads(action)),
        p.colors.accent,
    )
}
