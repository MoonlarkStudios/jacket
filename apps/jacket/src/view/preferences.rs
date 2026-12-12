use super::components::{self, Emphasis};
use super::focus_button;
use crate::app::{App, Message, Panel, SettingsAction};
use crate::settings::BrowserChoice;
use crate::style;
use crate::theme::{Colors, Preset, Selection};
use iced::widget::{button, checkbox, column, container, pick_list, row, rule, space, text};
use iced::{Alignment, Border, Element, Length};
use jacket_core::SourceLink;
use jacket_desktop::downloader_updates::Mode;

pub fn appearance(app: &App) -> Element<'_, Message> {
    let presentation = app.presentation();
    let mut body = column![
        section_title(&app.appearance.theme.label()),
        row(Preset::ALL.map(|preset| theme_card(app, preset)))
            .spacing(12)
            .width(Length::Fill)
    ]
    .spacing(20)
    .width(Length::Fill);

    body = body.push(
        text("Press 1 for Dark, 2 for Light or 3 for Mocha.")
            .size(13)
            .color(presentation.colors.text_muted),
    );
    if let Selection::Custom { name, .. } = &app.appearance.theme {
        body = body.push(
            container(
                column![
                    text("CUSTOM THEME")
                        .size(10)
                        .color(presentation.colors.text_muted),
                    text(name).size(14).font(style::semibold()),
                ]
                .spacing(6)
                .width(Length::Fill),
            )
            .padding(14)
            .width(Length::Fill)
            .style(move |_| presentation.panel()),
        );
    }

    body.push(rule::horizontal(1).style(presentation.line()))
        .push(
            row![
                column![
                    section_title("Custom theme"),
                    text("Choose a Jacket or Resonant v2 TOML file.")
                        .size(13)
                        .color(presentation.colors.text_muted),
                ]
                .spacing(5)
                .width(Length::Fill),
                components::action(
                    presentation,
                    "import-theme",
                    "Load theme file…",
                    (!app.dialog_open).then_some(Message::ImportTheme),
                    Emphasis::Secondary
                )
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .into()
}

fn theme_card(app: &App, preset: Preset) -> Element<'_, Message> {
    let presentation = app.presentation();
    let selected =
        matches!(&app.appearance.theme, Selection::Preset { preset: active } if *active == preset);
    let sample = Colors::preset(preset);
    let preview = column![
        container(space())
            .width(Length::Fill)
            .height(13)
            .style(move |_| presentation.surface(sample.chrome)),
        container(
            row![
                container(space())
                    .width(25)
                    .height(30)
                    .style(move |_| presentation.surface(sample.accent)),
                column![
                    container(space())
                        .width(Length::Fill)
                        .height(5)
                        .style(move |_| presentation.surface(sample.text_muted)),
                    container(space())
                        .width(Length::Fill)
                        .height(5)
                        .style(move |_| presentation.surface(sample.raised)),
                    container(space())
                        .width(Length::Fill)
                        .height(5)
                        .style(move |_| presentation.surface(sample.raised)),
                ]
                .spacing(6)
                .width(Length::Fill),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding(10)
        .width(Length::Fill)
        .height(57)
        .style(move |_| presentation.surface(sample.panel)),
    ]
    .width(Length::Fill);

    let card = button(
        column![
            container(preview)
                .width(Length::Fill)
                .clip(true)
                .style(move |_| container::Style {
                    border: Border {
                        color: sample.border,
                        width: 1.0,
                        radius: 4.0.into()
                    },
                    ..container::Style::default()
                }),
            text(preset.to_string()).size(12).font(style::semibold()),
            text(if selected { "Selected" } else { "Apply" })
                .size(11)
                .color(if selected {
                    presentation.colors.accent
                } else {
                    presentation.colors.text_muted
                }),
        ]
        .spacing(7)
        .width(Length::Fill),
    )
    .padding(10)
    .width(Length::Fill)
    .height(142)
    .style(move |_, status| button::Style {
        background: Some(
            if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                presentation.derived.hover
            } else {
                presentation.colors.panel
            }
            .into(),
        ),
        text_color: presentation.colors.text,
        border: Border {
            color: if selected {
                presentation.colors.accent
            } else {
                presentation.colors.border
            },
            width: if selected { 2.0 } else { 1.0 },
            radius: 7.0.into(),
        },
        ..button::Style::default()
    });
    focus_button::wrap(
        format!("theme-{preset}"),
        card,
        (!selected && !app.dialog_open).then_some(Message::ThemePreset(preset)),
        presentation.colors.accent,
    )
}

pub fn tabs(app: &App) -> Element<'_, Message> {
    let p = app.presentation();
    let sections = [
        ("tab-downloads", "Downloads", Panel::Settings),
        ("tab-appearance", "Appearance", Panel::Appearance),
        ("tab-access", "Access", Panel::Access),
        ("tab-advanced", "Advanced", Panel::Advanced),
    ];
    let tabs = row(sections.into_iter().map(|(id, label, panel)| {
        focus_button::wrap(
            id,
            button(text(label).size(13).width(Length::Fill).center())
                .padding([8, 4])
                .width(Length::Fill)
                .style(p.choice(app.panel == panel)),
            (!app.dialog_open).then_some(Message::OpenPanel(panel)),
            p.colors.accent,
        )
    }))
    .spacing(6);

    container(tabs).padding([2, 4]).into()
}

pub fn settings(app: &App) -> Element<'_, Message> {
    match app.panel {
        Panel::Appearance => appearance(app),
        Panel::Access => access(app),
        Panel::Advanced => advanced(app),
        _ => super::destination::settings(app),
    }
}

pub fn actions(app: &App) -> Element<'_, Message> {
    let p = app.presentation();
    let Some(draft) = &app.settings_draft else {
        return space().into();
    };
    let pending = draft.settings(&app.defaults);
    let changed = pending.as_ref() != Ok(&app.defaults);
    let other_section = app.panel != Panel::Settings;
    let error = draft.error.as_ref().or_else(|| pending.as_ref().err());
    let hint = if let Some(error) = error {
        text(error.clone()).color(p.colors.danger)
    } else if changed && other_section {
        text("Only download defaults are pending. Changes here apply immediately.")
            .color(p.colors.text_muted)
    } else if other_section {
        text("Changes here take effect immediately.").color(p.colors.text_muted)
    } else {
        text("Download defaults apply to new reviews.").color(p.colors.text_muted)
    };
    let mut actions = row![hint
        .size(12)
        .wrapping(text::Wrapping::WordOrGlyph)
        .width(Length::Fill)]
    .spacing(8)
    .align_y(Alignment::Center);
    if changed {
        actions = actions.push(components::action(
            p,
            "cancel-defaults",
            "Cancel",
            (!app.dialog_open).then_some(Message::ClosePanel),
            Emphasis::Secondary,
        ));
    }
    let (label, message) = if !changed {
        ("Done", (!app.dialog_open).then_some(Message::ClosePanel))
    } else if other_section && error.is_some() {
        (
            "Review downloads",
            (!app.dialog_open).then_some(Message::OpenPanel(Panel::Settings)),
        )
    } else {
        let ready = !app.busy() && pending.is_ok();
        (
            if other_section {
                "Save downloads"
            } else {
                "Save changes"
            },
            ready.then_some(Message::Settings(SettingsAction::Save)),
        )
    };
    actions
        .push(components::action(
            p,
            "modal-apply",
            label,
            message,
            Emphasis::Primary,
        ))
        .into()
}

fn access(app: &App) -> Element<'_, Message> {
    let presentation = app.presentation();
    let enabled = !app.busy() && !app.example;
    let active = app.selected_profile_active();
    let browsers = BrowserChoice::ALL
        .iter()
        .copied()
        .filter(|browser| cfg!(target_os = "macos") || *browser != BrowserChoice::Safari)
        .collect::<Vec<_>>();
    let mut body = column![
        section_title("Browser access"),
        text(if active {
            "This profile is connected."
        } else if app.auth.browser.is_some() {
            "Your previous profile is still connected. Choose Use profile to switch."
        } else {
            "Connect a signed-in profile for links that require your account."
        })
        .size(12)
        .color(presentation.colors.text_muted),
        pick_list(browsers, Some(app.browser), Message::Browser)
            .style(presentation.pick_list())
            .text_size(13)
            .padding(10)
            .width(Length::Fill),
    ]
    .spacing(12)
    .width(Length::Fill);

    if app.browser != BrowserChoice::Public {
        body = body.push(
            pick_list(
                app.profiles.as_slice(),
                app.profile.as_ref(),
                Message::Profile,
            )
            .style(presentation.pick_list())
            .placeholder("Choose a profile")
            .text_size(13)
            .padding(10)
            .width(Length::Fill),
        );
        if let Some(notice) = &app.profile_notice {
            body = body.push(text(notice).size(12).color(presentation.colors.text_muted));
        }
        let mut actions = row![
            components::action(
                presentation,
                "use-profile",
                "Use profile",
                (enabled && !active && app.profile.is_some()).then_some(Message::UseSession),
                Emphasis::Primary
            ),
            components::action(
                presentation,
                "refresh-profiles",
                "Refresh profiles",
                enabled.then_some(Message::Browser(app.browser)),
                Emphasis::Secondary
            ),
        ]
        .spacing(8);
        if active && SourceLink::parse(&app.url).is_ok() {
            actions = actions.push(components::action(
                presentation,
                "test-access",
                "Test link",
                enabled.then_some(Message::TestAccess),
                Emphasis::Secondary,
            ));
        }
        body = body.push(actions);
    }
    if app.auth.browser.is_some() {
        body = body.push(components::action(
            presentation,
            "public-access",
            "Use public access",
            enabled.then_some(Message::PublicAccess),
            Emphasis::Quiet,
        ));
    }

    body.into()
}

fn advanced(app: &App) -> Element<'_, Message> {
    let presentation = app.presentation();
    let enabled = !app.busy() && !app.example;
    let mode = app.downloader_preferences.mode;
    let mut body = column![section_title("Downloader")]
        .spacing(12)
        .width(Length::Fill)
        .push(
            row![
                text("yt-dlp").size(13).font(style::semibold()),
                space::horizontal(),
                text(if mode == Mode::Managed {
                    "Default downloader"
                } else {
                    "Local executable"
                })
                .size(12)
                .color(presentation.colors.text_muted),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        );
    if let Some(status) = &app.downloader {
        if !status.installed_version.trim().is_empty() {
            body = body.push(
                text(format!("Version {}", status.installed_version))
                    .size(12)
                    .color(presentation.colors.text_muted),
            );
        }
        if status.pending_activation {
            body = body.push(
                text("Update ready. It will be used after the current operation finishes.")
                    .size(12)
                    .color(presentation.colors.warning),
            );
        }
        if status.downgrade && status.update_available {
            body = body.push(
                text("The selected release is older than the installed version.")
                    .size(12)
                    .color(presentation.colors.warning),
            );
        }
        if let Some(error) = &status.error {
            body = body.push(text(error).size(12).color(presentation.colors.danger));
        }
    }
    if mode == Mode::Managed {
        body = body.push(focus_button::wrap_control(
            "auto-update",
            checkbox(app.downloader_preferences.auto_update)
                .label("Install downloader updates automatically")
                .text_size(13)
                .on_toggle_maybe(enabled.then_some(Message::AutoUpdate))
                .into(),
            enabled.then_some(Message::AutoUpdate(!app.downloader_preferences.auto_update)),
            presentation.colors.accent,
        ));
        let mut actions = row![components::action(
            presentation,
            "check-updates",
            "Check for updates",
            enabled.then_some(Message::CheckDownloader),
            Emphasis::Secondary
        ),]
        .spacing(8);
        if let Some(status) = app
            .downloader
            .as_ref()
            .filter(|status| status.update_available)
        {
            let label = status.latest_version.as_ref().map_or_else(
                || "Install update".into(),
                |version| format!("Install {version}"),
            );
            actions = actions.push(components::action(
                presentation,
                "install-update",
                label,
                enabled.then_some(Message::InstallDownloader),
                Emphasis::Primary,
            ));
        }
        body = body.push(actions);
    } else {
        if let Some(path) = &app.downloader_preferences.local_path {
            body = body.push(
                text(path)
                    .size(12)
                    .width(Length::Fill)
                    .color(presentation.colors.text_muted),
            );
        }
        body = body.push(
            text("Jacket does not update a local executable.")
                .size(12)
                .color(presentation.colors.text_muted),
        );
    }

    let mut advanced = row![components::action(
        presentation,
        "choose-executable",
        "Choose executable…",
        enabled.then_some(Message::PickDownloader),
        Emphasis::Quiet
    ),]
    .spacing(8);
    if mode == Mode::Local
        || app
            .downloader
            .as_ref()
            .is_some_and(|status| status.using_updated_copy)
    {
        advanced = advanced.push(components::action(
            presentation,
            "reset-downloader",
            "Reset downloader",
            enabled.then_some(Message::RestoreDownloader),
            Emphasis::Quiet,
        ));
    }

    body.push(advanced)
        .push(rule::horizontal(1).style(presentation.line()))
        .push(
            text(format!(
                "Jacket {} · GPL-3.0-or-later",
                env!("CARGO_PKG_VERSION")
            ))
            .size(11)
            .color(presentation.colors.text_muted),
        )
        .into()
}

fn section_title(title: &str) -> Element<'static, Message> {
    text(title.to_owned())
        .size(16)
        .font(style::semibold())
        .into()
}
