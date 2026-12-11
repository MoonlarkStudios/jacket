use crate::app::{App, Message};
use crate::icons::Icon;
use crate::{artwork, icons, style::Presentation};
use audio_engine::{ArtworkMode, OutputKind};
use iced::widget::{button, column, container, image, svg, text};
use iced::{Border, Element, Length};

#[derive(Clone, Copy)]
pub(super) enum Emphasis {
    Primary,
    Secondary,
    Quiet,
}

/// Standard text actions share hit areas, keyboard activation, and focus rings.
pub(super) fn action(
    p: Presentation,
    id: impl Into<iced::advanced::widget::Id>,
    label: impl Into<String>,
    message: Option<Message>,
    emphasis: Emphasis,
) -> Element<'static, Message> {
    let control = button(text(label.into()).size(13)).padding([8, 12]);
    let control = match emphasis {
        Emphasis::Primary => control.style(p.primary()),
        Emphasis::Secondary => control.style(p.secondary()),
        Emphasis::Quiet => control.style(p.quiet()),
    };
    super::focus_button::wrap(id, control, message, p.colors.accent)
}

pub(super) fn output_icon(kind: OutputKind) -> Icon {
    match kind {
        OutputKind::File => Icon::File,
        OutputKind::Folder => Icon::Folder,
        OutputKind::Zip => Icon::Archive,
    }
}

pub fn track_count(count: usize) -> String {
    format!("{count} {}", if count == 1 { "track" } else { "tracks" })
}

pub fn record(compact: bool) -> Element<'static, Message> {
    let width = if compact { 336.0 } else { 444.0 };
    svg(svg::Handle::from_memory(include_bytes!("record.svg")))
        .width(width)
        .height(width / 3.0)
        .into()
}

#[derive(Clone, Copy)]
pub enum CoverContext {
    Source,
    Export,
}

pub fn cover(app: &App, size: f32, context: CoverContext) -> Element<'_, Message> {
    let p = app.presentation();
    let plan = app.preview_plan();
    let show = matches!(context, CoverContext::Source)
        || plan.is_some_and(|plan| !matches!(plan.artwork_mode, ArtworkMode::None));
    let imported = if matches!(context, CoverContext::Source) {
        app.cover.as_ref()
    } else {
        plan.filter(|plan| matches!(plan.artwork_mode, ArtworkMode::Shared))
            .and_then(|plan| {
                app.cover.as_ref().filter(|(asset, _)| {
                    plan.shared_artwork_asset.as_deref() == Some(asset.id.as_str())
                })
            })
    };
    let source = app.review.as_ref().and_then(artwork::source_url);
    let raster = if let Some((asset, _)) = imported {
        app.owned_raster(&asset.id)
    } else {
        match context {
            CoverContext::Source => app.source_cover.as_ref(),
            CoverContext::Export => app.preview_cover.as_ref().or_else(|| {
                if plan
                    .and_then(artwork::preview_url)
                    .is_some_and(|url| Some(url) == source)
                {
                    app.source_cover.as_ref()
                } else {
                    None
                }
            }),
        }
    };
    let content: Element<'_, Message> = if !show {
        container(icons::view(Icon::Music, p.colors.text_muted, 24.0))
            .center(Length::Fill)
            .into()
    } else if let Some(raster) = raster {
        return raster_cover(raster, size, p);
    } else {
        let error = match context {
            CoverContext::Source => app.source_cover_error.as_ref(),
            CoverContext::Export => app.preview_cover_error.as_ref().or(app
                .source_cover_error
                .as_ref()
                .filter(|_| imported.is_some())),
        };
        let has_url = imported.is_some()
            || match context {
                CoverContext::Source => source.is_some(),
                CoverContext::Export => plan.and_then(artwork::preview_url).is_some(),
            };
        container(
            column![
                icons::view(Icon::Music, p.colors.text_muted, 24.0),
                text(if error.is_some() {
                    "Cover unavailable"
                } else if has_url {
                    "Loading cover…"
                } else {
                    "No cover"
                })
                .size(10)
                .color(p.colors.text_muted),
            ]
            .spacing(10)
            .align_x(iced::Alignment::Center),
        )
        .center(Length::Fill)
        .padding(8)
        .into()
    };
    cover_frame(content, size, p)
}

pub fn raster_cover(
    raster: &artwork::Raster,
    size: f32,
    p: Presentation,
) -> Element<'static, Message> {
    cover_frame(
        image(raster.handle(size as u32))
            .width(size)
            .height(size)
            .content_fit(iced::ContentFit::Contain)
            .border_radius(8)
            .filter_method(iced::widget::image::FilterMethod::Linear)
            .into(),
        size,
        p,
    )
}

fn cover_frame(content: Element<'_, Message>, size: f32, p: Presentation) -> Element<'_, Message> {
    container(content)
        .width(size)
        .height(size)
        .clip(true)
        .style(move |_| container::Style {
            border: Border {
                color: p.colors.border,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..p.surface(p.colors.raised)
        })
        .into()
}

pub fn duration(seconds: f64) -> String {
    let seconds = if seconds.is_finite() && seconds >= 0.0 {
        seconds as u64
    } else {
        0
    };
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::duration;

    #[test]
    fn track_times_use_the_same_hour_boundary_as_the_review_total() {
        assert_eq!(duration(59.9), "0:59");
        assert_eq!(duration(60.0), "1:00");
        assert_eq!(duration(3599.0), "59:59");
        assert_eq!(duration(3600.0), "1:00:00");
        assert_eq!(duration(4029.0), "1:07:09");
    }
}
