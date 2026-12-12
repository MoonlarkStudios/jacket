//! Output settings for the current review and the default audio format.
use super::components::{self, Emphasis};
use super::focus_button;
use crate::app::{App, Message};
use crate::editor::Kind;
use crate::icons;
use crate::settings::{FormatChoice, OutputChoice};
use crate::style;
use audio_engine::{AudioFormat, OutputKind};
use iced::widget::{button, column, container, row, rule, space, text};
use iced::{Alignment, Element, Length};

pub(super) fn format_description(format: AudioFormat) -> &'static str {
    match format {
        AudioFormat::Compatible => "Use M4A for AAC and ALAC, and MP3 for other codecs.",
        AudioFormat::Preserve => "Keep the source audio codec for each new file.",
        AudioFormat::Mp3 => "Save all new tracks as MP3 files.",
    }
}

pub fn view(app: &App) -> Element<'_, Message> {
    let Some(review) = &app.review else {
        return space().into();
    };
    let p = app.presentation();
    let kind = review.preferences.output_kind;
    let format = review.preferences.format;
    let single = review.selected.len() == 1;
    let output = row(OutputChoice::ALL.iter().map(|&choice| {
        let selected = OutputChoice::from(kind) == choice;
        let enabled = !app.busy() && (choice != OutputChoice::File || single);
        let color = if !enabled {
            p.derived.disabled
        } else if selected {
            p.colors.accent
        } else {
            p.colors.text_muted
        };
        let label = row![
            icons::view(components::output_icon(choice.into()), color, 17.0),
            text(choice.to_string()).size(13),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        focus_button::wrap(
            format!("output-{choice}"),
            button(container(label).center_x(Length::Fill))
                .width(Length::Fill)
                .padding([12, 4])
                .style(p.choice(selected)),
            enabled.then_some(Message::Output(choice)),
            p.colors.accent,
        )
    }))
    .spacing(8);
    let mut output_section =
        column![text("Output type").size(15).font(style::semibold()), output,].spacing(8);
    if !single {
        output_section = output_section.push(
            text("Select one track to save a single audio file.")
                .size(12)
                .color(if kind == OutputKind::File {
                    p.colors.warning
                } else {
                    p.colors.text_muted
                }),
        );
    }
    let audio_section = column![
        text("Audio format").size(15).font(style::semibold()),
        format_selector(app, format, Message::Format),
        text(format_description(format))
            .size(12)
            .color(p.colors.text_muted),
    ]
    .spacing(8);
    let name = match kind {
        OutputKind::File => "Custom filename",
        OutputKind::Folder if app.is_album_folder() => "Custom folder name",
        OutputKind::Folder => "Folder name",
        OutputKind::Zip => "ZIP filename",
    };
    let filename: Element<'_, Message> = if app.library().is_some() {
        column![
            text("Library naming").size(14).font(style::semibold()),
            text("Jacket uses the track tags. Choose another folder in review to name a separate copy.")
                .size(12).color(p.colors.text_muted),
        ].spacing(5).into()
    } else {
        row![
            column![
                text(name).size(14).font(style::semibold()),
                text(&review.preferences.title)
                    .size(13)
                    .color(p.colors.text_muted)
                    .wrapping(text::Wrapping::WordOrGlyph),
            ]
            .spacing(5)
            .width(Length::Fill),
            components::action(
                p,
                "edit-output-name",
                "Edit name…",
                (!app.busy()).then_some(Message::OpenEditor(Kind::OutputName)),
                Emphasis::Secondary
            ),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .into()
    };
    let actions = row![
        focus_button::wrap(
            "discard-review",
            button(text("Discard review").color(p.colors.danger))
                .padding([7, 4])
                .style(p.quiet()),
            (!app.busy()).then_some(Message::Reset),
            p.colors.accent,
        ),
        space::horizontal()
    ]
    .align_y(Alignment::Center);
    column![
        output_section,
        audio_section,
        rule::horizontal(1).style(p.line()),
        filename,
        rule::horizontal(1).style(p.line()),
        actions,
    ]
    .spacing(16)
    .width(Length::Fill)
    .into()
}

pub(super) fn format_selector(
    app: &App,
    selected: AudioFormat,
    on_select: fn(FormatChoice) -> Message,
) -> Element<'static, Message> {
    let p = app.presentation();
    row(FormatChoice::ALL.iter().map(|&choice| {
        focus_button::wrap(
            format!("format-{choice}"),
            button(
                text(choice.to_string())
                    .size(13)
                    .width(Length::Fill)
                    .center(),
            )
            .width(Length::Fill)
            .padding([10, 4])
            .style(p.choice(choice == FormatChoice::from(selected))),
            (!app.busy()).then(|| on_select(choice)),
            p.colors.accent,
        )
    }))
    .spacing(8)
    .into()
}
