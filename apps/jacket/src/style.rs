//! Widget styles derived from the active semantic palette.
use crate::theme::{self, Colors, Derived};
use iced::widget::{button, container, pick_list, rule, scrollable, text_input};
use iced::{Background, Border, Color, Font, Theme};

#[derive(Clone, Copy)]
pub struct Presentation {
    pub colors: Colors,
    pub derived: Derived,
}

#[derive(Clone, Copy)]
pub enum CatalogSurface {
    Card,
    Flat,
}

pub fn semibold() -> Font {
    Font {
        weight: iced::font::Weight::Semibold,
        ..Font::with_name("Geist")
    }
}

pub fn scroll_direction() -> scrollable::Direction {
    // Keep a generous grab area while the visible scroller stays quiet.
    scrollable::Direction::Vertical(
        scrollable::Scrollbar::new()
            .width(10)
            .scroller_width(4)
            .margin(2),
    )
}

impl Presentation {
    pub fn surface(self, background: Color) -> container::Style {
        container::Style {
            background: Some(background.into()),
            text_color: Some(self.colors.text),
            ..container::Style::default()
        }
    }

    pub fn panel(self) -> container::Style {
        container::Style {
            border: Border {
                color: self.colors.border,
                width: 1.0,
                radius: 12.0.into(),
            },
            ..self.surface(self.colors.panel)
        }
    }

    pub fn line(self) -> impl Fn(&Theme) -> rule::Style {
        move |theme| {
            let mut style = rule::default(theme);
            style.color = self.colors.border;
            style
        }
    }

    pub fn catalog_result(
        self,
        surface: CatalogSurface,
    ) -> impl Fn(&Theme, button::Status) -> button::Style {
        let (base, resting, border_width) = match surface {
            CatalogSurface::Card => (self.colors.panel, Some(self.colors.panel), 1.0),
            CatalogSurface::Flat => (self.colors.background, None, 0.0),
        };
        move |_, status| button::Style {
            background: match status {
                button::Status::Hovered => Some(theme::blend(self.colors.text, base, 0.075)),
                button::Status::Pressed => Some(theme::blend(self.colors.text, base, 0.12)),
                _ => resting,
            }
            .map(Background::Color),
            text_color: if status == button::Status::Disabled {
                self.derived.disabled
            } else {
                self.colors.text
            },
            border: Border {
                color: self.colors.border,
                width: border_width,
                radius: 10.0.into(),
            },
            ..button::Style::default()
        }
    }

    pub fn primary(self) -> impl Fn(&Theme, button::Status) -> button::Style {
        move |_, status| {
            let background = match status {
                button::Status::Hovered => theme::blend(self.colors.accent, self.colors.text, 0.90),
                button::Status::Pressed => {
                    theme::blend(self.colors.accent, self.colors.background, 0.85)
                }
                button::Status::Disabled => self.colors.raised,
                button::Status::Active => self.colors.accent,
            };
            button::Style {
                background: Some(background.into()),
                text_color: if status == button::Status::Disabled {
                    self.derived.disabled
                } else {
                    self.colors.accent_text
                },
                border: Border {
                    radius: 7.0.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        }
    }

    pub fn secondary(self) -> impl Fn(&Theme, button::Status) -> button::Style {
        move |_, status| button::Style {
            background: Some(Background::Color(match status {
                button::Status::Hovered => self.derived.hover,
                button::Status::Pressed => self.derived.pressed,
                _ => self.colors.panel,
            })),
            text_color: if status == button::Status::Disabled {
                self.derived.disabled
            } else {
                self.colors.text
            },
            border: Border {
                color: self.colors.border,
                width: 1.0,
                radius: 7.0.into(),
            },
            ..button::Style::default()
        }
    }

    pub fn quiet(self) -> impl Fn(&Theme, button::Status) -> button::Style {
        move |_, status| button::Style {
            background: Some(
                match status {
                    button::Status::Hovered => self.derived.hover,
                    button::Status::Pressed => self.derived.pressed,
                    _ => Color::TRANSPARENT,
                }
                .into(),
            ),
            text_color: match status {
                button::Status::Disabled => self.derived.disabled,
                button::Status::Hovered | button::Status::Pressed => self.colors.text,
                _ => self.colors.text_muted,
            },
            border: Border {
                radius: 7.0.into(),
                ..Border::default()
            },
            ..button::Style::default()
        }
    }

    pub fn choice(self, active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
        move |_, status| button::Style {
            background: Some(
                if active {
                    self.derived.selection_fill
                } else if status == button::Status::Hovered {
                    self.derived.hover
                } else {
                    self.colors.panel
                }
                .into(),
            ),
            text_color: if status == button::Status::Disabled {
                self.derived.disabled
            } else if active {
                self.colors.accent
            } else {
                self.colors.text_muted
            },
            border: Border {
                color: if active {
                    self.colors.accent
                } else {
                    self.colors.border
                },
                width: 1.0,
                radius: 7.0.into(),
            },
            ..button::Style::default()
        }
    }

    pub fn filter(self, selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
        move |theme, status| {
            let mut style = self.choice(selected)(theme, status);
            style.border = iced::border::rounded(18);
            if !selected && status == button::Status::Active {
                style.background = Some(self.colors.raised.into());
            }
            style
        }
    }

    pub fn scrollbar(self) -> impl Fn(&Theme, scrollable::Status) -> scrollable::Style {
        move |theme, status| {
            let mut appearance = scrollable::default(theme, status);
            let color = if matches!(status, scrollable::Status::Dragged { .. }) {
                self.colors.text_muted
            } else {
                theme::blend(self.colors.text_muted, self.colors.panel, 0.60)
            };
            for rail in [
                &mut appearance.vertical_rail,
                &mut appearance.horizontal_rail,
            ] {
                rail.background = None;
                rail.border = Border::default();
                rail.scroller.background = color.into();
                rail.scroller.border = Border {
                    radius: 3.0.into(),
                    ..Border::default()
                };
            }
            appearance
        }
    }

    fn field_border(self, focused: bool, hovered: bool) -> Border {
        Border {
            color: if focused {
                self.colors.accent
            } else if hovered {
                self.colors.text_muted
            } else {
                theme::blend(self.colors.text_muted, self.colors.panel, 0.45)
            },
            width: if focused { 1.5 } else { 1.0 },
            radius: 7.0.into(),
        }
    }

    pub fn pick_list(self) -> impl Fn(&Theme, pick_list::Status) -> pick_list::Style {
        move |theme, status| pick_list::Style {
            background: self.colors.background.into(),
            border: self.field_border(
                matches!(status, pick_list::Status::Opened { .. }),
                status == pick_list::Status::Hovered,
            ),
            ..pick_list::default(theme, status)
        }
    }

    pub fn input(self) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
        move |_, status| text_input::Style {
            background: self.colors.background.into(),
            border: self.field_border(
                matches!(status, text_input::Status::Focused { .. }),
                status == text_input::Status::Hovered,
            ),
            icon: self.colors.text_muted,
            placeholder: self.colors.text_muted,
            value: if status == text_input::Status::Disabled {
                self.derived.disabled
            } else {
                self.colors.text
            },
            selection: self.derived.text_selection,
        }
    }
}
