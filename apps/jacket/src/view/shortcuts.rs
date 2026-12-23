//! Handle application shortcuts before a focused text field can insert their
//! printable characters. Ordinary text and editing shortcuts pass through.
use crate::app::{CatalogAction, Message, Panel, PanelScroll};
use iced::advanced::widget::Tree;
use iced::advanced::{layout, mouse, renderer, Clipboard, Layout, Shell, Widget};
use iced::keyboard::{self, key::Named, Key, Modifiers};
use iced::{Event, Length, Rectangle, Renderer, Size, Theme};

pub(super) struct Shortcuts(pub(super) Panel);

fn reading_key(panel: Panel, key: &Key, modifiers: Modifiers) -> Option<Message> {
    if !matches!(panel, Panel::Preview | Panel::SourceNotes) {
        return None;
    }
    if modifiers == Modifiers::COMMAND {
        return match key {
            Key::Character(c) if panel == Panel::Preview && c.eq_ignore_ascii_case("c") => {
                Some(Message::CopyPreview)
            }
            Key::Named(Named::ArrowUp) => Some(Message::ScrollPanel(PanelScroll::Start)),
            Key::Named(Named::ArrowDown) => Some(Message::ScrollPanel(PanelScroll::End)),
            _ => None,
        };
    }
    if !modifiers.is_empty() {
        return None;
    }
    Some(Message::ScrollPanel(match key {
        Key::Named(Named::ArrowUp) => PanelScroll::Up,
        Key::Named(Named::ArrowDown) => PanelScroll::Down,
        Key::Named(Named::PageUp) => PanelScroll::PageUp,
        Key::Named(Named::PageDown) => PanelScroll::PageDown,
        Key::Named(Named::Home) => PanelScroll::Start,
        Key::Named(Named::End) => PanelScroll::End,
        _ => return None,
    }))
}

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
            key,
            modifiers,
            repeat,
            ..
        }) = event
        else {
            return;
        };
        let shortcut = reading_key(self.0, key, *modifiers).or_else(|| match key {
            Key::Character(c) => command(c, *modifiers),
            _ => None,
        });
        if let Some(message) = shortcut {
            shell.capture_event();
            if !repeat || matches!(message, Message::ScrollPanel(_)) {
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
    use super::{command, reading_key, Key, Message, Modifiers, Named, Panel, PanelScroll};

    #[test]
    fn reading_keys_stay_in_read_only_panels() {
        let copy = Key::Character("c".into());
        assert!(matches!(
            reading_key(Panel::Preview, &copy, Modifiers::COMMAND),
            Some(Message::CopyPreview)
        ));
        assert!(reading_key(Panel::SourceNotes, &copy, Modifiers::COMMAND).is_none());
        for panel in [
            Panel::Workspace,
            Panel::Editor,
            Panel::SongEditor,
            Panel::Settings,
        ] {
            assert!(reading_key(panel, &copy, Modifiers::COMMAND).is_none());
            assert!(reading_key(panel, &Key::Named(Named::ArrowDown), Modifiers::NONE).is_none());
        }
        for panel in [Panel::Preview, Panel::SourceNotes] {
            for (key, movement) in [
                (Named::ArrowDown, PanelScroll::Down),
                (Named::ArrowUp, PanelScroll::Up),
                (Named::PageDown, PanelScroll::PageDown),
                (Named::PageUp, PanelScroll::PageUp),
                (Named::Home, PanelScroll::Start),
                (Named::End, PanelScroll::End),
            ] {
                assert!(
                    matches!(reading_key(panel, &Key::Named(key), Modifiers::NONE),
                    Some(Message::ScrollPanel(direction)) if movement == direction)
                );
                assert!(reading_key(panel, &Key::Named(key), Modifiers::ALT).is_none());
            }
            for (key, edge) in [
                (Named::ArrowUp, PanelScroll::Start),
                (Named::ArrowDown, PanelScroll::End),
            ] {
                assert!(
                    matches!(reading_key(panel, &Key::Named(key), Modifiers::COMMAND),
                    Some(Message::ScrollPanel(direction)) if edge == direction)
                );
            }
        }
    }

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
