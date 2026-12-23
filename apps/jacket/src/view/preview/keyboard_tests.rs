use super::{preview_text, App, Id, Message, Operation, Rectangle};
use crate::app::{Panel, PanelScroll, PANEL_SCROLL_ID};
use audio_engine::AudioFormat;
use iced::advanced::{
    clipboard, layout,
    renderer::Headless as _,
    widget::{operation, Tree},
    Layout, Shell,
};
use iced::{keyboard, mouse, Event, Font, Pixels, Renderer, Size, Vector};
use jacket_core::{MusicFolder, Review};

fn album() -> App {
    let (mut app, _) = App::new();
    app.loading = false;
    app.example = false;
    app.catalog.visible = false;
    let mut inspection = crate::example::album();
    inspection.artwork_url = Some("https://i.ytimg.com/vi/fixture0001/hqdefault.jpg".into());
    app.review = Some(Review::new(inspection, AudioFormat::Compatible));
    app
}

fn renderer() -> Renderer {
    iced::futures::executor::block_on(Renderer::new(
        Font::DEFAULT,
        Pixels(13.0),
        Some("tiny-skia"),
    ))
    .expect("software renderer")
}

#[derive(Default)]
struct Position {
    y: f32,
    max: f32,
}

impl Operation for Position {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
        visit(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        translation: Vector,
        _: &mut dyn operation::Scrollable,
    ) {
        if id == Some(&Id::new(PANEL_SCROLL_ID)) {
            self.y = translation.y;
            self.max = (content.height - bounds.height).round();
        }
    }
}

#[test]
fn keyboard_and_copy_reach_the_last_file_and_warnings_at_both_window_sizes() {
    let mut app = album();
    let _ = app.update(Message::Preview);
    assert_eq!(app.panel, Panel::Preview);
    let renderer = renderer();
    for size in [Size::new(600., 600.), Size::new(1180., 800.)] {
        let mut modal = app.view();
        let mut tree = Tree::new(&modal);
        let node = modal.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        let mut operate = |op: &mut dyn Operation| {
            modal
                .as_widget_mut()
                .operate(&mut tree, Layout::new(&node), &renderer, op);
        };
        let mut copy = preview_text();
        operate(&mut operation::black_box(&mut copy));
        let operation::Outcome::Some(summary) = copy.finish() else {
            panic!("copy should produce the preview body");
        };
        for expected in [
            "Room to breathe",
            "Home again .m4a / .mp3",
            "cover.jpg",
            "playlist.m3u",
            "manifest.json",
            "Audio extensions",
            "Artwork is included",
        ] {
            assert!(
                summary.contains(expected),
                "{expected} missing from {summary}"
            );
        }
        for outside in ["Copy preview", "Back to review", "Save to", "https://"] {
            assert!(
                !summary.contains(outside),
                "unexpected {outside} in {summary}"
            );
        }
        let mut pos = Position::default();
        operate(&mut pos);
        assert!(pos.max > 0.);
        assert_eq!(pos.y, 0.);
        operate(&mut PanelScroll::Down);
        operate(&mut pos);
        assert!(pos.y > 0.);
        operate(&mut PanelScroll::End);
        operate(&mut pos);
        assert_eq!(pos.y, pos.max);
        operate(&mut PanelScroll::PageUp);
        operate(&mut pos);
        assert!(pos.y < pos.max);
        operate(&mut PanelScroll::Start);
        operate(&mut pos);
        assert_eq!(pos.y, 0.);
    }
}

#[test]
fn keyboard_can_activate_copy_and_retry_actions_in_preview() {
    let mut app = album();
    app.defaults.organize = true;
    app.defaults.library = Some(MusicFolder {
        root: "relative".into(),
        rule: jacket_core::PathRule::default(),
    });
    let _ = app.update(Message::Preview);
    assert!(matches!(app.album_folder_preview(), Some(Err(_))));
    app.preview_cover_error = Some("Cover unavailable".into());
    let renderer = renderer();
    let bounds = Rectangle::with_size(Size::new(600., 600.));
    let mut modal = app.view();
    let mut tree = Tree::new(&modal);
    let node = modal.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, bounds.size()),
    );
    let enter = keyboard::Key::Named(keyboard::key::Named::Enter);
    let press = Event::Keyboard(keyboard::Event::KeyPressed {
        key: enter.clone(),
        modified_key: enter,
        physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Enter),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::NONE,
        text: None,
        repeat: false,
    });
    let mut messages = vec![];
    // Press Tab, then Enter, without dispatching the selected action.
    for _ in 0..4 {
        let mut tab: Box<dyn Operation> = Box::new(operation::focusable::focus_next());
        loop {
            modal
                .as_widget_mut()
                .operate(&mut tree, Layout::new(&node), &renderer, tab.as_mut());
            let operation::Outcome::Chain(next) = tab.finish() else {
                break;
            };
            tab = next;
        }
        modal.as_widget_mut().update(
            &mut tree,
            &press,
            Layout::new(&node),
            mouse::Cursor::Unavailable,
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
            &bounds,
        );
    }
    assert!(matches!(
        messages.as_slice(),
        [
            Message::CopyPreview,
            Message::ClosePanel,
            Message::RetryArtwork,
            Message::ScanAlbumFolder
        ]
    ));
}
