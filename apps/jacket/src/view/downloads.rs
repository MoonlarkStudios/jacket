use super::focus_button;
use crate::app::{
    App, DownloadAction as Action, Message, Panel, DOWNLOADS_LIST_ID, DOWNLOADS_PANEL_ID,
};
use crate::icons::{self, Icon};
use crate::{style, theme};
use iced::widget::{button, column, container, progress_bar, row, rule, scrollable, space, text};
use iced::{Alignment, Element, Length};
use jacket_desktop::Download;

pub(super) fn trigger(app: &App) -> Element<'_, Message> {
    let count = app.downloads.outstanding();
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
    let mut content = row![
        icons::view(Icon::Download, color, 17.0),
        text("Downloads").size(13)
    ]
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

pub(super) fn notice(app: &App, label: &str) -> Element<'static, Message> {
    let p = app.presentation();
    container(
        row![
            text(super::destination::shorten(label, 94))
                .size(13)
                .width(Length::Fill)
                .wrapping(text::Wrapping::WordOrGlyph),
            control(
                app,
                "view-downloads",
                "View Downloads".into(),
                Action::OpenPage,
                true
            ),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding([8, 12])
    .width(Length::Fill)
    .max_width(520)
    .style(move |_| p.panel())
    .into()
}

pub(super) fn dropdown(app: &App, width: f32) -> Element<'_, Message> {
    const RECENT_LIMIT: usize = 3;
    let p = app.presentation();
    let active = app.downloads.active();
    let items = &app.downloads.items;
    let recent = items
        .iter()
        .filter(|item| active == Some(item.recipe.job_id.as_str()))
        .chain(
            items
                .iter()
                .rev()
                .filter(|item| active != Some(item.recipe.job_id.as_str())),
        )
        .take(RECENT_LIMIT);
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
        list = list.push(download_row(app, item, true));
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
            text("Recent downloads").size(15).font(style::semibold()),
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
    .width(width.min(390.0))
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

pub(super) fn page(app: &App, compact: bool) -> Element<'_, Message> {
    let p = app.presentation();
    let active = app.downloads.active();
    let items = &app.downloads.items;
    let mut list = column![].spacing(10).width(Length::Fill);
    if items.is_empty() {
        let empty = column![
            icons::view(Icon::Download, p.colors.accent, 32.0),
            text("No downloads yet").font(style::semibold()).size(19),
            text("Queue a song, album or playlist to track its progress here.")
                .size(14)
                .color(p.colors.text_muted),
        ]
        .spacing(12)
        .align_x(Alignment::Center);
        list = list.push(container(empty).center_x(Length::Fill).padding([64, 12]));
    }
    let ordered = items
        .iter()
        .filter(|item| active == Some(item.recipe.job_id.as_str()))
        .chain(items.iter().filter(|item| item.waiting()))
        .chain(
            items
                .iter()
                .rev()
                .filter(|item| !item.waiting() && active != Some(item.recipe.job_id.as_str())),
        );
    for item in ordered {
        list = list.push(download_row(app, item, false));
    }

    let mut body = column![
        control(app, "downloads-back", "Back".into(), Action::Close, true),
        row![
            text("Downloads").font(style::semibold()).size(28),
            space::horizontal(),
            text(match app.downloads.outstanding() {
                0 => String::new(),
                count => format!("{count} in queue"),
            })
            .size(13)
            .color(p.colors.text_muted)
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(14);
    if let Some(error) = &app.downloads.error {
        body = body.push(text(error).size(13).color(p.colors.danger));
    }
    body = body.push(
        scrollable(list.padding(iced::Padding::ZERO.right(12)))
            .id(DOWNLOADS_LIST_ID)
            .width(Length::Fill)
            .height(Length::Fill)
            .direction(style::scroll_direction())
            .style(p.scrollbar()),
    );
    container(
        container(body)
            .id(DOWNLOADS_PANEL_ID)
            .padding(if compact { [14, 18] } else { [20, 24] })
            .max_width(840)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .center_x(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn download_row<'a>(app: &'a App, item: &'a Download, compact: bool) -> Element<'a, Message> {
    let p = app.presentation();
    let recipe = &item.recipe;
    let id = &recipe.job_id;
    let active = app.downloads.active() == Some(id);
    let mut actions = Vec::new();
    let enabled = !app.downloads.updating(id);
    let mut action = |label: &str, key: &str, message, enabled| {
        actions.push(control(
            app,
            format!("download-{key}-{id}"),
            label.to_owned(),
            message,
            enabled,
        ));
    };
    let stage = if active {
        action(
            "Cancel",
            "cancel",
            Action::Cancel(id.clone()),
            !app.downloads.cancelling(),
        );
        if app.downloads.cancelling() {
            "Cancelling…".into()
        } else if recipe.progress.stage == "starting" {
            "Preparing…".into()
        } else {
            recipe.progress.message.clone()
        }
    } else {
        let status = if item.saved() {
            if item.can_reveal {
                action(
                    if item.recipe.plan.output_kind == audio_engine::OutputKind::Folder {
                        "Open folder"
                    } else {
                        "Show in folder"
                    },
                    "open",
                    Action::Reveal(id.clone()),
                    enabled,
                );
            }
            "Saved"
        } else if item.waiting() {
            "Waiting"
        } else {
            if item.retryable() {
                action("Retry", "retry", Action::Retry(id.clone()), enabled);
            }
            match recipe.progress.stage.as_str() {
                "failed" => "Needs attention",
                "cancelled" => "Cancelled",
                _ => "Interrupted",
            }
        };
        if !compact {
            action("Remove", "remove", Action::Remove(id.clone()), enabled);
        }
        status.into()
    };
    let (icon, color) = if active {
        (Icon::Download, p.colors.accent)
    } else if item.saved() {
        (Icon::Check, p.colors.success)
    } else if item.waiting() {
        (Icon::Clock, p.colors.text_muted)
    } else if recipe.progress.stage == "cancelled" {
        (Icon::Close, p.colors.text_muted)
    } else {
        (Icon::Info, p.colors.warning)
    };
    let marker = container(icons::view(icon, color, if compact { 16.0 } else { 20.0 }))
        .center(if compact { 30 } else { 40 })
        .style(move |_| container::Style {
            border: iced::border::rounded(24),
            ..p.surface(theme::blend(color, p.colors.panel, 0.12))
        });
    let wrapping = if compact {
        text::Wrapping::None
    } else {
        text::Wrapping::WordOrGlyph
    };
    let mut details = column![
        text(&recipe.plan.title)
            .size(if compact { 13 } else { 16 })
            .font(style::semibold())
            .wrapping(wrapping),
        text(stage)
            .size(if compact { 12 } else { 13 })
            .color(color)
            .wrapping(wrapping),
    ]
    .spacing(4);
    if compact {
        let path = super::destination::shorten(&recipe.output_path, 35);
        details = details.push(
            text(path)
                .size(11)
                .color(p.colors.text_muted)
                .wrapping(text::Wrapping::WordOrGlyph),
        );
    } else {
        details = details.push(
            text(&recipe.output_path)
                .size(12)
                .color(p.colors.text_muted)
                .wrapping(text::Wrapping::WordOrGlyph),
        );
    }
    let mut body = column![row![
        marker,
        container(details).width(Length::Fill).clip(true),
        row(actions).spacing(7),
    ]
    .spacing(if compact { 9 } else { 14 })
    .align_y(Alignment::Center)]
    .spacing(9)
    .width(Length::Fill);
    if active && recipe.progress.total > 0 && recipe.progress.completed > 0 {
        body = body.push(
            progress_bar(
                0.0..=recipe.progress.total as f32,
                recipe.progress.completed as f32,
            )
            .girth(4),
        );
    }
    if compact {
        return container(body).width(Length::Fill).padding([10, 4]).into();
    }
    if active && recipe.progress.total > 1 {
        body = body.push(
            text(format!(
                "{} of {} tracks ready",
                recipe.progress.completed, recipe.progress.total
            ))
            .size(11)
            .color(p.colors.text_muted),
        );
    }
    if let Some(error) = recipe
        .error
        .as_deref()
        .filter(|_| !active && !item.waiting())
    {
        body = body.push(
            text(error)
                .size(13)
                .color(p.colors.text_muted)
                .wrapping(text::Wrapping::WordOrGlyph),
        );
    }
    if let Some(result) = &item.result {
        for warning in &result.warnings {
            body = body.push(text(warning).size(12).color(p.colors.warning));
        }
    }
    if !active && !item.waiting() && !item.saved() && recipe.error.is_none() {
        body = body.push(
            text("Check the destination before retrying an interrupted download.")
                .size(12)
                .color(p.colors.text_muted),
        );
    }
    container(body)
        .padding(16)
        .width(Length::Fill)
        .style(move |_| p.panel())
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
