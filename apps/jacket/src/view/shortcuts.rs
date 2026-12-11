//! Handle application shortcuts before a focused text field can insert their
//! printable characters. Ordinary text and editing shortcuts pass through.
use crate::app::{CatalogAction, Message, Panel};
use iced::advanced::widget::Tree;
use iced::advanced::{layout, mouse, renderer, Clipboard, Layout, Shell, Widget};
use iced::keyboard::{self, Key, Modifiers};
use iced::{Event, Length, Rectangle, Renderer, Size, Theme};

pub(super) struct Shortcuts;

fn command(key: &str, modifiers: Modifiers) -> Option<Message> {
    if modifiers - Modifiers::SHIFT != Modifiers::COMMAND {
        return None;
    }
    match key {
        "k" | "K" => Some(Message::Catalog(CatalogAction::FocusSearch)),
        "l" | "L" => Some(Message::FocusSource),
        "q" | "Q" | "w" | "W" => Some(Message::Quit),
        "s" | "S" if modifiers.shift() => Some(Message::SaveAs),
        "s" | "S" => Some(Message::Save),
        "," | "<" if modifiers.shift() => Some(Message::OpenPanel(Panel::Appearance)),
        "," => Some(Message::OpenPanel(Panel::Settings)),
        _ => None,
    }
}

impl Widget<Message, Theme, Renderer> for Shortcuts {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, _: &layout::Limits) -> layout::Node {
        layout::Node::new(Size::ZERO)
    }

    fn update(
        &mut self,
        _: &mut Tree,
        event: &Event,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        let Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Character(key),
            modifiers,
            repeat,
            ..
        }) = event
        else {
            return;
        };
        if let Some(message) = command(key, *modifiers) {
            shell.capture_event();
            if !repeat {
                shell.publish(message);
            }
        }
    }

    fn draw(
        &self,
        _: &Tree,
        _: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use super::{command, Message, Modifiers, Panel};

    #[test]
    fn comma_shortcuts_open_their_panels_without_typing_into_search() {
        assert!(matches!(
            command(",", Modifiers::COMMAND),
            Some(Message::OpenPanel(Panel::Settings))
        ));
        for key in [",", "<"] {
            assert!(matches!(
                command(key, Modifiers::COMMAND | Modifiers::SHIFT),
                Some(Message::OpenPanel(Panel::Appearance))
            ));
        }
    }

    #[test]
    fn leaves_text_clipboard_and_altgr_shortcuts_to_the_field() {
        for key in [",", "k", "s", "w"] {
            assert!(command(key, Modifiers::NONE).is_none());
            assert!(command(key, Modifiers::SHIFT).is_none());
            assert!(command(key, Modifiers::CTRL | Modifiers::ALT).is_none());
        }
        for key in ["a", "c", "v", "x", "z"] {
            assert!(command(key, Modifiers::COMMAND).is_none());
        }
    }

    #[test]
    fn only_shift_selects_the_one_off_save_location() {
        assert!(matches!(
            command("s", Modifiers::COMMAND),
            Some(Message::Save)
        ));
        assert!(matches!(
            command("S", Modifiers::COMMAND | Modifiers::SHIFT),
            Some(Message::SaveAs)
        ));
    }
}
