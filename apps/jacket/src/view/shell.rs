use super::{components, downloads, focus_button, workspace};
use crate::app::{App, DownloadAction, DownloadSurface, Message, Panel, SourceKind};
use crate::icons::{self, Icon};
use crate::style;
use iced::widget::{
    button, column, container, mouse_area, opaque, progress_bar, responsive, row, rule, scrollable,
    space, stack, svg, text, text_input,
};
use iced::{Alignment, Element, Length};
use jacket_core::{SourceIntent, SourceLink};

pub fn view(app: &App) -> Element<'_, Message> {
    stack![
        responsive(move |size| view_at(app, size)),
        Element::new(super::shortcuts::Shortcuts(app.panel))
    ]
    .into()
}

fn view_at(app: &App, size: iced::Size) -> Element<'_, Message> {
    let compact = size.width < 900.0;
    let p = app.presentation();
    if app.panel != Panel::Workspace && !app.panel.review_tool() {
        return super::modal::view(app, compact, size.height);
    }
    let body =
        column![header(app, compact), rule::horizontal(1).style(p.line())].height(Length::Fill);
    let content = if app.downloads.surface == DownloadSurface::Page && app.panel == Panel::Workspace
    {
        body.push(downloads::page(app, compact))
    } else {
        body.push(workspace_body(app, compact, size.width))
    };
    container(content)
        .height(Length::Fill)
        .width(Length::Fill)
        .style(move |_| p.surface(p.colors.background))
        .into()
}

fn workspace_body(app: &App, compact: bool, width: f32) -> Element<'_, Message> {
    let p = app.presentation();
    let show_catalog =
        app.catalog.visible && (app.panel == Panel::Workspace || app.reviewing_catalog_album());
    let sidebar = app.selection.in_sidebar() && app.panel == Panel::Workspace;
    let compact = compact || (sidebar && width < 1246.0);
    let mut body = column![].height(Length::Fill);
    if !show_catalog
        && !app.panel.review_tool()
        && app.review.is_some()
        && app.intake.is_none()
        && app.source_error.is_none()
        && !app.catalog.link_input()
        && app
            .review
            .as_ref()
            .is_some_and(|r| r.inspection.source_url == app.url)
    {
        body = body.push(
            container(components::action(
                p,
                "browse-music",
                "Back to music",
                (!app.busy()).then_some(Message::Catalog(crate::app::CatalogAction::Browse)),
                components::Emphasis::Quiet,
            ))
            .padding([6, 12]),
        );
    } else if !show_catalog && !app.panel.review_tool() {
        body = body
            .push(source(app, compact))
            .push(rule::horizontal(1).style(p.line()));
    }
    if !sidebar && app.panel == Panel::Workspace && !app.downloads.is_open() {
        if let Some(notice) = super::selection::removal_notice(app) {
            body = body.push(
                container(notice)
                    .padding([6, 18])
                    .style(move |_| p.surface(p.colors.panel)),
            );
        }
    }
    if let Some(error) = &app.error {
        body = body.push(notice(app, error, true));
    } else if let Some(note) = &app.notice {
        body = body.push(notice(app, note, false));
    }
    if let Some(recovery) = app.recovery.as_ref().filter(|_| !app.panel.review_tool()) {
        body = body.push(
            container(
                row![
                    column![
                        text("Resume download").font(style::semibold()).size(13),
                        text(format!(
                            "{} · {} of {} tracks prepared",
                            recovery.plan.title,
                            recovery.progress.completed,
                            recovery.progress.total
                        ))
                        .size(12)
                        .color(p.colors.text_muted)
                    ]
                    .spacing(4)
                    .width(Length::Fill),
                    focus_button::wrap(
                        "resume-recovery",
                        button("Resume").padding([7, 12]).style(p.primary()),
                        (!app.busy()).then_some(Message::Resume),
                        p.colors.accent,
                    ),
                    focus_button::wrap(
                        "dismiss-recovery",
                        button("Dismiss").padding([7, 10]).style(p.quiet()),
                        (!app.busy()).then_some(Message::DismissRecovery),
                        p.colors.accent,
                    ),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .padding([12, 18])
            .width(Length::Fill)
            .style(move |_| p.surface(p.colors.panel)),
        );
    }
    let workspace: Element<'_, Message> = if show_catalog {
        super::catalog::view(app, compact)
    } else {
        column![workspace::view(app, compact), status(app)]
            .height(Length::Fill)
            .into()
    };
    // Keep the results scrollable above the receipt, including while a
    // previous review is parked in the background.
    let mut main = column![workspace].height(Length::Fill);
    if app.panel == Panel::Workspace
        && !app.downloads.is_open()
        && (app.review.is_none() || (show_catalog && !app.reviewing_catalog_album()))
    {
        if let Some(notice) = downloads::notice(app) {
            main = main.push(rule::horizontal(1).style(p.line())).push(notice);
        }
    }
    let workspace = Element::from(main);
    let workspace = if sidebar {
        Element::from(
            row![
                container(workspace)
                    .width(Length::Fill)
                    .height(Length::Fill),
                rule::vertical(1).style(p.line()),
                super::selection::sidebar(app)
            ]
            .height(Length::Fill),
        )
    } else {
        workspace
    };
    let mut content = stack![workspace];
    if app.downloads.surface == DownloadSurface::Dropdown && app.panel == Panel::Workspace {
        content = content.push(stack![
            mouse_area(space().width(Length::Fill).height(Length::Fill))
                .on_press(Message::Downloads(DownloadAction::Close)),
            container(opaque(downloads::dropdown(app, width - 32.0)))
                .align_right(Length::Fill)
                .padding(iced::Padding {
                    top: 6.0,
                    right: 16.0,
                    ..iced::Padding::ZERO
                }),
        ]);
    }
    body.push(content).into()
}

fn header(app: &App, compact: bool) -> Element<'_, Message> {
    let p = app.presentation();
    let utility = |id, icon, label: String, panel| {
        focus_button::wrap(
            id,
            button(
                row![
                    icons::view(icon, p.colors.text_muted, 17.0),
                    text(label).size(13),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            )
            .padding([7, 10])
            .style(p.quiet()),
            (!app.panel.review_tool()).then_some(Message::OpenPanel(panel)),
            p.colors.accent,
        )
    };
    let bar = container(
        row![
            focus_button::wrap(
                "home",
                button(
                    row![
                        svg(svg::Handle::from_memory(include_bytes!(
                            "../../../../branding/jacket/svg/jacket-mark.svg"
                        )))
                        .width(33)
                        .height(26),
                        text("Jacket")
                            .font(style::semibold())
                            .size(18)
                            .color(p.colors.text),
                    ]
                    .spacing(7)
                    .align_y(Alignment::Center),
                )
                .padding([4, 6])
                .style(p.quiet()),
                app.can_go_home().then_some(Message::Home),
                p.colors.accent,
            ),
            space::horizontal(),
            super::selection::trigger(app),
            utility(
                "settings",
                Icon::Settings,
                "Settings".into(),
                Panel::Settings
            ),
            container(rule::vertical(1).style(p.line()))
                .height(20)
                .padding([0, 5]),
            downloads::trigger(app),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
    )
    .padding(if compact { [8, 14] } else { [10, 24] })
    .width(Length::Fill)
    .style(move |_| p.surface(p.colors.chrome));
    let area = mouse_area(bar);
    if app.downloads.surface == DownloadSurface::Dropdown {
        area.on_press(Message::Downloads(DownloadAction::Close))
            .into()
    } else {
        area.into()
    }
}

fn source(app: &App, compact: bool) -> Element<'_, Message> {
    let p = app.presentation();
    let enabled = !app.busy() && app.intake.is_none() && !app.panel.review_tool();
    let link = SourceLink::parse(&app.url).ok();
    let label = if app.loading {
        "Starting…".into()
    } else if let Some(link) = &link {
        format!("Open {}", SourceKind::from_link(link, app.intent).label())
    } else {
        "Open link".into()
    };
    let input = text_input("YouTube or YouTube Music URL", &app.url)
        .id("source-url")
        .on_input_maybe(enabled.then_some(Message::Url))
        .on_paste_maybe(enabled.then_some(Message::Pasted))
        .on_submit_maybe(enabled.then_some(Message::Find))
        .padding([9, 12])
        .size(13)
        .style(p.input());
    let mut body = column![row![
        icons::view(Icon::Link, p.colors.text_muted, 16.0),
        input,
        focus_button::wrap(
            "open-source",
            button(
                row![
                    text(label).size(13),
                    icons::view(
                        Icon::ArrowRight,
                        if enabled && !app.url.trim().is_empty() {
                            p.colors.accent_text
                        } else {
                            p.derived.disabled
                        },
                        14.0
                    )
                ]
                .spacing(8)
                .align_y(Alignment::Center)
            )
            .padding([10, 13])
            .style(p.primary()),
            (enabled && !app.url.trim().is_empty()).then_some(Message::Find),
            p.colors.accent
        ),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .push(focus_button::wrap(
        "browse-albums",
        button("Find music").padding([8, 10]).style(p.secondary()),
        (enabled && !app.example).then_some(Message::Catalog(crate::app::CatalogAction::Browse)),
        p.colors.accent,
    ))]
    .spacing(10);
    if link.is_some_and(|link| link.has_playlist_context()) {
        let choice = |id, label, intent| {
            focus_button::wrap(
                id,
                button(text(label).size(12))
                    .padding([6, 9])
                    .style(p.choice(intent == app.intent)),
                enabled.then_some(Message::Intent(intent)),
                p.colors.accent,
            )
        };
        body = body.push(
            row![
                text("Link includes a song and a playlist")
                    .size(12)
                    .color(p.colors.text_muted),
                choice("choose-song", "This song", SourceIntent::Song),
                choice("choose-playlist", "Entire playlist", SourceIntent::Playlist),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        );
    }
    if let Some(error) = &app.source_error {
        body = body.push(
            container(
                scrollable(
                    text(error)
                        .size(12)
                        .color(p.colors.danger)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                        .width(Length::Fill),
                )
                .style(p.scrollbar())
                .direction(style::scroll_direction())
                .width(Length::Fill),
            )
            .max_height(68_u32),
        );
        if audio_engine::access::problem(error).is_some_and(|problem| problem.code != "rateLimited")
        {
            body = body.push(components::action(
                p,
                "access-settings",
                "Open Access settings",
                enabled.then_some(Message::OpenPanel(Panel::Access)),
                components::Emphasis::Secondary,
            ));
        }
    }
    if app.desktop.is_none() && !app.example && !app.loading {
        body = body.push(components::action(
            p,
            "retry-startup",
            "Retry startup",
            enabled.then_some(Message::RetryStartup),
            components::Emphasis::Secondary,
        ));
    }
    container(
        container(body)
            .padding(if compact { [9, 18] } else { [12, 26] })
            .width(Length::Fill)
            .max_width(workspace::review_width(app)),
    )
    .center_x(Length::Fill)
    .style(move |_| p.surface(p.colors.panel))
    .into()
}

fn status(app: &App) -> Element<'_, Message> {
    let p = app.presentation();
    if let Some(progress) = &app.progress {
        return container(
            column![
                row![
                    text(&progress.message).size(12).width(Length::Fill),
                    components::action(
                        p,
                        "cancel-progress",
                        "Cancel",
                        Some(Message::Cancel),
                        components::Emphasis::Secondary
                    )
                ]
                .spacing(12)
                .align_y(Alignment::Center),
                progress_bar(
                    0.0..=progress.total.max(1) as f32,
                    progress.completed as f32
                )
                .girth(3),
            ]
            .spacing(8),
        )
        .padding([10, 16])
        .width(Length::Fill)
        .style(move |_| p.surface(p.colors.chrome))
        .into();
    }
    let left = if app.save_failed {
        "Review not saved".to_owned()
    } else if app.save_pending > 0 {
        "Saving review…".into()
    } else if app.example {
        "Example · downloads disabled".into()
    } else if app.current_selected() {
        if app.selection.save_error.is_some() {
            "Selection not saved".into()
        } else {
            "In selection".into()
        }
    } else if app.active_source().is_some() {
        "Music details".into()
    } else if app.review.is_some() {
        "Review saved".into()
    } else if app.auth.browser.is_some() {
        "Browser session".into()
    } else {
        "Public access".into()
    };
    let right = if let Some(review) = app
        .review
        .as_ref()
        .filter(|_| app.result.is_none() && app.intake.is_none())
    {
        let seconds: f64 = review
            .selected
            .iter()
            .filter_map(|index| review.inspection.tracks.get(*index)?.duration)
            .sum();
        if review.is_song() {
            components::duration(seconds)
        } else {
            format!(
                "{} selected  ·  {}",
                review.selected.len(),
                components::duration(seconds)
            )
        }
    } else {
        String::new()
    };
    let mut bar = row![text(left).size(12).color(if app.save_failed {
        p.colors.warning
    } else {
        p.colors.text_muted
    })]
    .spacing(10)
    .align_y(Alignment::Center);
    if app.example && app.panel == Panel::Workspace && app.review.is_some() {
        bar = bar.push(focus_button::wrap(
            "close-example",
            button(text("Close example").size(12))
                .padding([2, 6])
                .style(p.quiet()),
            (!app.busy()).then_some(Message::ConfirmReset),
            p.colors.accent,
        ));
    }
    container(
        bar.push(space::horizontal())
            .push(text(right).size(12).color(p.colors.text_muted)),
    )
    .padding([6, 18])
    .width(Length::Fill)
    .style(move |_| p.surface(p.colors.chrome))
    .into()
}

fn notice<'a>(app: &App, message: &'a str, error: bool) -> Element<'a, Message> {
    let p = app.presentation();
    let color = if error {
        p.colors.danger
    } else {
        p.colors.text_muted
    };
    container(
        row![
            text(message).size(12).color(color).width(Length::Fill),
            focus_button::wrap(
                "dismiss-notice",
                button(icons::view(Icon::Close, p.colors.text_muted, 16.0))
                    .padding(6)
                    .style(p.quiet()),
                Some(Message::DismissError),
                p.colors.accent
            )
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding([10, 18])
    .width(Length::Fill)
    .style(move |_| p.surface(p.colors.panel))
    .into()
}
