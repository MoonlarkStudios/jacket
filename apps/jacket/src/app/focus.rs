//! Keyboard navigation in scrollable views.
use super::Message;
use iced::advanced::widget::{operate, operation, Id, Operation};
use iced::{Rectangle, Task, Vector};

pub(crate) const CATALOG_SCROLL_ID: &str = "album-browser";
pub(crate) const PANEL_SCROLL_ID: &str = "panel-body";
const FOCUS_MARGIN: f32 = 4.0;

pub(super) fn focus_and_reveal(id: String) -> Task<Message> {
    iced::widget::operation::focus(id).chain(reveal())
}

pub(super) fn reveal() -> Task<Message> {
    operate(RevealFocused::default()).discard()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanelScroll {
    Up,
    Down,
    PageUp,
    PageDown,
    Start,
    End,
}

impl Operation for PanelScroll {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
        visit(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        _translation: Vector,
        state: &mut dyn operation::Scrollable,
    ) {
        if id != Some(&Id::new(PANEL_SCROLL_ID)) {
            return;
        }
        // Keep about one filename in view between pages, even after resizing.
        let step = 40.0_f32.min(bounds.height / 2.0);
        let page = bounds.height - step;
        let y = match self {
            Self::Up => -step,
            Self::Down => step,
            Self::PageUp => -page,
            Self::PageDown => page,
            Self::Start => -content.height,
            Self::End => content.height,
        };
        state.scroll_by(
            operation::scrollable::AbsoluteOffset { x: 0.0, y },
            bounds,
            content,
        );
    }
}

#[derive(Clone, Copy)]
struct Viewport {
    bounds: Rectangle,
    scroll_y: f32,
}

impl Viewport {
    fn scroll_to_reveal(self, focused: Rectangle) -> f32 {
        let top = self.bounds.y + FOCUS_MARGIN;
        let bottom = self.bounds.y + self.bounds.height - FOCUS_MARGIN;
        let y = focused.y - self.scroll_y;
        let height = focused.height.min((bottom - top).max(0.0));
        if y < top {
            y - top
        } else {
            (y + height - bottom).max(0.0)
        }
    }
}

#[derive(Default)]
struct RevealFocused {
    viewport: Option<(Id, Viewport)>,
    next_viewport: Option<(Id, Viewport)>,
    scroll: Option<(Id, f32)>,
}

impl Operation for RevealFocused {
    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        _content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn operation::Scrollable,
    ) {
        self.next_viewport = id.map(|id| {
            (
                id.clone(),
                Viewport {
                    bounds,
                    scroll_y: translation.y,
                },
            )
        });
    }

    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
        if let Some(next) = self.next_viewport.take() {
            let parent = self.viewport.replace(next);
            visit(self);
            self.viewport = parent;
        } else {
            visit(self);
        }
    }

    fn focusable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        state: &mut dyn operation::Focusable,
    ) {
        if let Some((id, viewport)) = self.viewport.as_ref().filter(|_| state.is_focused()) {
            let offset = viewport.scroll_to_reveal(bounds);
            self.scroll = (offset != 0.0).then(|| (id.clone(), offset));
        }
    }

    fn finish(&self) -> operation::Outcome<()> {
        let Some((id, offset)) = &self.scroll else {
            return operation::Outcome::None;
        };
        operation::Outcome::Chain(Box::new(operation::scrollable::scroll_by(
            id.clone(),
            operation::scrollable::AbsoluteOffset { x: 0.0, y: *offset },
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::{RevealFocused, Viewport};
    use iced::advanced::widget::{operation::Focusable, Id, Operation};
    use iced::Rectangle;

    #[test]
    fn focus_scrolls_only_as_far_as_needed_in_either_direction() {
        let viewport = Viewport {
            bounds: Rectangle {
                x: 0.0,
                y: 200.0,
                width: 600.0,
                height: 400.0,
            },
            scroll_y: 120.0,
        };
        let row = |y| Rectangle {
            x: 18.0,
            y,
            width: 564.0,
            height: 56.0,
        };
        assert_eq!(viewport.scroll_to_reveal(row(300.0)), -24.0);
        assert_eq!(viewport.scroll_to_reveal(row(400.0)), 0.0);
        assert_eq!(viewport.scroll_to_reveal(row(700.0)), 40.0);
    }

    #[test]
    fn only_the_panel_containing_focus_scrolls() {
        struct Control;
        impl Focusable for Control {
            fn focus(&mut self) {}
            fn unfocus(&mut self) {}
            fn is_focused(&self) -> bool {
                true
            }
        }
        let viewport = Viewport {
            bounds: Rectangle::with_size(iced::Size::new(600.0, 200.0)),
            scroll_y: 50.0,
        };
        let panel = Id::new("panel-body");
        let mut operation = RevealFocused {
            next_viewport: Some((panel.clone(), viewport)),
            ..RevealFocused::default()
        };
        let control = Rectangle {
            x: 20.0,
            y: 250.0,
            width: 180.0,
            height: 32.0,
        };
        operation.traverse(&mut |child| child.focusable(None, control, &mut Control));
        assert_eq!(operation.scroll, Some((panel, 36.0)));

        operation.scroll = None;
        operation.focusable(None, control, &mut Control);
        assert!(
            operation.scroll.is_none(),
            "a sibling must not scroll the panel"
        );
    }
}
