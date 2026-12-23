use super::{control, Action, Group};
use crate::app::{App, Message, Thumbnail};
use crate::icons::{self, Icon};
use crate::style;
use crate::view::{
    catalog_search::thumbnail,
    components::{action, track_count, Emphasis},
    destination::shorten,
};
use iced::widget::{column, container, progress_bar, row, rule, space, text, tooltip};
use iced::{Alignment, Element, Length};
use jacket_desktop::Download;

pub(super) fn entry<'a>(app: &'a App, item: &'a Download, small: bool) -> Element<'a, Message> {
    let p = app.presentation();
    let queue = &app.downloads;
    let group = queue.group(item);
    let recipe = &item.recipe;
    let id = &recipe.job_id;
    let active = group == Group::Active;
    let editing = !small && queue.repair.as_ref().is_some_and(|edit| edit.id == *id);
    let enabled = !queue.updating(id) && !app.dialog_open;
    let mut actions = row![].spacing(6);
    let plan = &recipe.plan;
    let label = match group {
        Group::Active => {
            actions = actions.push(control(
                app,
                format!("cancel-{id}"),
                "Cancel".into(),
                Action::Cancel(id.clone()),
                !queue.cancelling(),
            ));
            if queue.cancelling() {
                "Cancelling…"
            } else if recipe.progress.stage == "starting" {
                "Preparing…"
            } else {
                recipe.progress.message.as_str()
            }
        }
        Group::Waiting => {
            if !small {
                actions = actions.push(control(
                    app,
                    format!("cancel-{id}"),
                    "Cancel".into(),
                    Action::Cancel(id.clone()),
                    enabled,
                ));
            }
            "Waiting"
        }
        Group::Saved => {
            if item.can_reveal {
                let reveal = if plan.output_kind == audio_engine::OutputKind::Folder {
                    "Open folder"
                } else {
                    "Show in folder"
                };
                actions = actions.push(control(
                    app,
                    format!("open-{id}"),
                    reveal.into(),
                    Action::Reveal(id.clone()),
                    enabled,
                ));
            }
            "Saved"
        }
        Group::Stopped | Group::Attention => {
            if !editing {
                if !small {
                    actions = actions.push(control(
                        app,
                        format!("fix-{id}"),
                        "Retry options…".into(),
                        Action::Repair(id.clone()),
                        enabled,
                    ));
                }
                if item.retryable() {
                    actions = actions.push(action(
                        p,
                        format!("retry-{id}"),
                        "Retry",
                        enabled.then(|| Message::Downloads(Action::Retry(id.clone()))),
                        Emphasis::Primary,
                    ));
                }
            }
            if group == Group::Stopped {
                "Cancelled"
            } else if recipe.progress.stage == "failed" {
                "Needs attention"
            } else {
                "Interrupted"
            }
        }
    };
    let art = crate::artwork::download_cover(plan);
    let image = match app.catalog.media.cover(art.as_deref()) {
        Thumbnail::Loading => Thumbnail::Missing,
        image => image,
    };
    let size = if small {
        40.0
    } else if active {
        62.0
    } else {
        46.0
    };
    let title = if small {
        shorten(&plan.title, 32)
    } else {
        plan.title.clone()
    };
    let mut details = column![text(title)
        .size(if small {
            14
        } else if active {
            19
        } else {
            16
        })
        .font(style::semibold())
        .wrapping(text::Wrapping::WordOrGlyph)]
    .spacing(4)
    .width(Length::Fill);
    if small || active {
        let color = match group {
            Group::Active => p.colors.accent,
            Group::Attention => p.colors.warning,
            Group::Saved => p.colors.success,
            _ => p.colors.text_muted,
        };
        details = details.push(
            text(label)
                .size(13)
                .color(color)
                .wrapping(text::Wrapping::WordOrGlyph),
        );
    }
    if !small {
        let path = &recipe.output_path;
        let count = item
            .result
            .as_ref()
            .and_then(|result| result.album_save.as_ref())
            .map_or_else(
                || track_count(plan.tracks.len()),
                |album| format!("{} added · {} already there", album.added, album.kept),
            );
        let path_label = if active {
            shorten(path, 58)
        } else {
            format!("{count}  ·  {}", shorten(path, 62))
        };
        details = details.push(tooltip(
            text(path_label)
                .size(12)
                .color(p.colors.text_muted)
                .wrapping(text::Wrapping::WordOrGlyph),
            container(text(path).size(12).wrapping(text::Wrapping::WordOrGlyph))
                .max_width(420)
                .padding(8)
                .style(move |_| p.panel()),
            tooltip::Position::Top,
        ));
    }
    let mut body = column![row![thumbnail(app, image, None, size), details, actions]
        .spacing(if small { 10 } else { 14 })
        .align_y(Alignment::Center)]
    .width(Length::Fill)
    .spacing(10);
    if active {
        let progress = &recipe.progress;
        let total = progress.total.max(1);
        let completed = progress.completed.min(total);
        if total > 1 {
            body = body.push(
                row![
                    container(
                        progress_bar(0.0..=total as f32, completed as f32)
                            .girth(5)
                            .style(move |_| super::progress_style(app))
                    )
                    .width(Length::Fill),
                    text(format!("{completed} of {total} tracks ready"))
                        .size(12)
                        .color(p.colors.text_muted)
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            );
        }
    }
    if small {
        return container(body).padding([10, 2]).width(Length::Fill).into();
    }
    if matches!(group, Group::Attention | Group::Stopped) {
        let reason = if !item.retryable() {
            Some("Choose current access in Retry options to reconnect this download.")
        } else if group == Group::Attention {
            Some(
                recipe
                    .error
                    .as_deref()
                    .unwrap_or("Interrupted. Check the destination before retrying."),
            )
        } else {
            None
        };
        if let Some(reason) = reason {
            body = body.push(
                text(reason)
                    .size(13)
                    .color(p.colors.text_muted)
                    .wrapping(text::Wrapping::WordOrGlyph),
            );
        }
        if editing {
            body = body.push(repair(app, item));
        }
    }
    if let Some(result) = &item.result {
        for warning in &result.warnings {
            body = body.push(text(warning).size(12).color(p.colors.warning));
        }
    }
    if active || editing {
        container(body)
            .width(Length::Fill)
            .padding(16)
            .style(move |_| p.panel())
            .into()
    } else {
        container(body).width(Length::Fill).padding([4, 0]).into()
    }
}

fn repair<'a>(app: &'a App, item: &'a Download) -> Element<'a, Message> {
    let p = app.presentation();
    let edit = app.downloads.repair.as_ref().expect("opened retry options");
    let enabled = !app.busy() && !app.downloads.updating(&edit.id);
    let access = if app.auth.browser.is_some() {
        "browser profile"
    } else {
        "public access"
    };
    let target = edit.destination.as_ref().map_or_else(
        || item.recipe.output_path.clone(),
        |path| path.display().to_string(),
    );
    let mut body = column![
        rule::horizontal(1).style(p.line()),
        text("Retry options").font(style::semibold()).size(14),
        row![
            icons::view(Icon::Folder, p.colors.text_muted, 16.0),
            text(target)
                .size(13)
                .width(Length::Fill)
                .wrapping(text::Wrapping::WordOrGlyph),
            control(
                app,
                "retry-folder",
                "Choose folder…".into(),
                Action::ChooseFolder,
                enabled
            ),
        ]
        .align_y(Alignment::Center)
        .spacing(8),
    ]
    .spacing(10);
    if edit.destination.is_some() && item.recipe.uses_music_folder() {
        body = body.push(
            text("This folder gets a separate copy of all selected tracks.")
                .size(12)
                .color(p.colors.text_muted),
        );
    }
    let original = &item.recipe.plan.auth;
    let same = original.browser == app.auth.browser
        && original.browser_profile == app.auth.browser_profile
        && original.managed_session == app.auth.managed_session;
    let access_control = if same {
        let label = if original.browser.is_some() {
            "Connected browser profile"
        } else {
            "Public access"
        };
        text(label).size(13).into()
    } else {
        let choice = if edit.current_access {
            format!("✓ Use {access}")
        } else {
            format!("Use {access}")
        };
        action(
            p,
            "retry-access",
            choice,
            enabled.then_some(Message::Downloads(Action::UseCurrentAccess)),
            if edit.current_access {
                Emphasis::Primary
            } else {
                Emphasis::Secondary
            },
        )
    };
    body = body.push(
        row![
            access_control,
            space::horizontal(),
            control(
                app,
                "download-access",
                "Access settings…".into(),
                Action::Access,
                enabled
            )
        ]
        .align_y(Alignment::Center),
    );
    if !same {
        body = body.push(
            text(if edit.current_access {
                "Retry uses your current access settings for this download."
            } else if !item.retryable() {
                "Choose current access to replace the expired connection."
            } else {
                "Retry keeps the original access settings."
            })
            .size(12)
            .color(p.colors.text_muted),
        );
    }
    body.push(
        row![
            space::horizontal(),
            control(
                app,
                "dismiss-retry",
                "Cancel".into(),
                Action::DismissRepair,
                enabled
            ),
            action(
                p,
                "apply-retry",
                "Retry download",
                (enabled && (item.retryable() || edit.current_access))
                    .then(|| Message::Downloads(Action::Retry(edit.id.clone()))),
                Emphasis::Primary
            )
        ]
        .spacing(8),
    )
    .into()
}
