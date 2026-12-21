//! Versioned semantic themes, resolved only when the appearance changes.
use iced::{Color, Theme};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;

pub const MAX_THEME_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    #[default]
    Dark,
    Light,
    CatppuccinMocha,
    CatppuccinLatte,
    Evergreen,
    Ember,
    Parchment,
    TokyoNight,
}

impl Preset {
    pub const ALL: [Self; 8] = [
        Self::Dark,
        Self::Light,
        Self::CatppuccinMocha,
        Self::CatppuccinLatte,
        Self::Evergreen,
        Self::Ember,
        Self::Parchment,
        Self::TokyoNight,
    ];

    pub fn shortcut(key: &str) -> Option<Self> {
        let [digit] = key.as_bytes() else {
            return None;
        };
        Self::ALL
            .get(usize::from(digit.checked_sub(b'1')?))
            .copied()
    }
}

impl std::fmt::Display for Preset {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Dark => "Jacket Dark",
            Self::Light => "Jacket Light",
            Self::CatppuccinMocha => "Catppuccin Mocha",
            Self::CatppuccinLatte => "Catppuccin Latte",
            Self::Evergreen => "Evergreen",
            Self::Ember => "Ember",
            Self::Parchment => "Parchment",
            Self::TokyoNight => "Tokyo Night",
        })
    }
}

/// A custom definition is kept with the preference, independent of its source file.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Selection {
    Preset { preset: Preset },
    Custom { name: String, source: String },
}

impl Default for Selection {
    fn default() -> Self {
        Self::Preset {
            preset: Preset::Dark,
        }
    }
}

impl Selection {
    pub fn resolve(&self, revision: u64) -> Result<ResolvedTheme, String> {
        match self {
            Self::Preset { preset } => Ok(ResolvedTheme::preset(*preset, revision)),
            Self::Custom { name, source } => {
                if name.trim().is_empty()
                    || name.chars().count() > 200
                    || name.chars().any(char::is_control)
                {
                    return Err("Give the custom theme a name of 1–200 characters.".into());
                }
                let mut resolved = ResolvedTheme::parse(source, revision)?;
                resolved.iced = crate::theme_iced::build(name, resolved.colors, resolved.derived);
                Ok(resolved)
            }
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Preset { preset } => preset.to_string(),
            Self::Custom { name, .. } => name.clone(),
        }
    }

    pub fn import(path: &Path) -> Result<Self, String> {
        let source = read_source(path)?;
        ResolvedTheme::parse(&source, 0).map_err(|error| format!("{}: {error}", path.display()))?;
        let name = path
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("Custom theme")
            .chars()
            .filter(|character| !character.is_control())
            .take(100)
            .collect::<String>();
        let selection = Self::Custom {
            name: if name.trim().is_empty() {
                "Custom theme".into()
            } else {
                name
            },
            source,
        };
        selection.resolve(0)?;
        Ok(selection)
    }
}

macro_rules! semantic_colors {
    ($($name:ident: [
        $dark:expr, $light:expr, $mocha:expr, $latte:expr,
        $evergreen:expr, $ember:expr, $parchment:expr, $tokyo:expr
    ]),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct Colors { $(pub $name: Color),+ }

        #[derive(Default, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        struct Overrides { $($name: Option<String>),+ }

        impl Colors {
            pub fn preset(preset: Preset) -> Self {
                match preset {
                    Preset::Dark => Self { $($name: rgb($dark)),+ },
                    Preset::Light => Self { $($name: rgb($light)),+ },
                    Preset::CatppuccinMocha => Self { $($name: rgb($mocha)),+ },
                    Preset::CatppuccinLatte => Self { $($name: rgb($latte)),+ },
                    Preset::Evergreen => Self { $($name: rgb($evergreen)),+ },
                    Preset::Ember => Self { $($name: rgb($ember)),+ },
                    Preset::Parchment => Self { $($name: rgb($parchment)),+ },
                    Preset::TokyoNight => Self { $($name: rgb($tokyo)),+ },
                }
            }

            fn apply(&mut self, overrides: Overrides) -> Result<(), String> {
                $(if let Some(value) = overrides.$name {
                    self.$name = parse_color(&value).map_err(|error| format!("colors.{}: {error}", stringify!($name)))?;
                })+
                Ok(())
            }
        }
    };
}

// The shared schema lets the same theme file work in Jacket and Resonant.
// Track/audio roles are retained even though Jacket does not draw a timeline.
semantic_colors! {
    //              Dark      Light     Mocha     Latte     Evergreen Ember     Parchment Tokyo Night
    background:    [0x151619, 0xf8f7f4, 0x1e1e2e, 0xeff1f5, 0x13261f, 0x251d1a, 0xfbf5e6, 0x1a1b26],
    chrome:        [0x101113, 0xffffff, 0x11111b, 0xdce0e8, 0x091612, 0x130f0e, 0xece2ce, 0x101119],
    panel:         [0x1e2024, 0xffffff, 0x181825, 0xe8ecf5, 0x0f1f1a, 0x1c1614, 0xf5ecd8, 0x16161e],
    raised:        [0x292c31, 0xeeeae5, 0x313244, 0xe1e5ee, 0x20362d, 0x342823, 0xefe4ce, 0x24283b],
    border:        [0x35373c, 0xdcd8d1, 0x45475a, 0xbcc0cc, 0x345146, 0x524035, 0xd2c4a7, 0x414868],
    text:          [0xf4f2ef, 0x262524, 0xcdd6f4, 0x33354b, 0xf1f1dc, 0xf6e4ce, 0x292538, 0xc0caf5],
    text_muted:    [0xaeb0b8, 0x605e5b, 0xa6adc8, 0x555870, 0xa8c1b3, 0xc8af99, 0x615b5a, 0xa9b1d6],
    accent:        [0xffa875, 0x9d431c, 0xcba6f7, 0x8032e0, 0x79e2b3, 0xffad66, 0x454291, 0x7aa2f7],
    accent_strong: [0xffa875, 0x9d431c, 0xcba6f7, 0x712ac8, 0x4cbd90, 0xe58b49, 0x383575, 0x7aa2f7],
    accent_text:   [0x20140d, 0xffffff, 0x1e1e2e, 0xffffff, 0x072318, 0x29150a, 0xfffbf1, 0x101119],
    success:       [0x83d5ab, 0x206842, 0xa6e3a1, 0x2f6d1e, 0xa9dc80, 0xb9d783, 0x326a45, 0x9ece6a],
    warning:       [0xffa94d, 0xa1560a, 0xf9e2af, 0x8e5307, 0xf7ca77, 0xffd066, 0x8b510e, 0xe0af68],
    danger:        [0xff6b6b, 0xbf343b, 0xf38ba8, 0xbf0d33, 0xff8c86, 0xff8280, 0xb52d39, 0xf7768e],
    grid:          [0x2c2e33, 0xdce1e3, 0x45475a, 0xccd0da, 0x2b473c, 0x47362d, 0xe4d9c2, 0x363e58],
    playhead:      [0xff4444, 0xc7363d, 0xf5e0dc, 0xd20f39, 0xff896c, 0x8de4ed, 0xbb3035, 0xff9e64],
    selection:     [0xffa875, 0x9d431c, 0x89b4fa, 0x1e66f5, 0x79e2b3, 0xffbe72, 0x5352a2, 0x7aa2f7],
    loop_region:   [0x22b8cf, 0x08778b, 0x94e2d5, 0x116e74, 0x9ecbff, 0x93cfc9, 0x217269, 0x73daca],
    annotation:    [0x22b8cf, 0x08778b, 0xb4befe, 0x7833d8, 0xd4b4ff, 0xf2a0b4, 0x89466e, 0xbb9af7],
    source:        [0x22b8cf, 0x08778b, 0x94e2d5, 0x0e6b71, 0x75ddc2, 0xffa566, 0x494889, 0x7dcfff],
    drums:         [0xf59f00, 0x9a5800, 0xfab387, 0xa94107, 0xf4bd64, 0xf6ce67, 0x925503, 0xe0af68],
    bass:          [0x339af0, 0x226db3, 0x89b4fa, 0x1b57d5, 0x83bdfb, 0x8fc5ee, 0x2260a0, 0x7aa2f7],
    other:         [0x51cf66, 0x2b783d, 0xa6e3a1, 0x2e6e1f, 0xacd87a, 0xb3d680, 0x366d39, 0x9ece6a],
    vocals:        [0xf06595, 0xb23868, 0xf5c2e7, 0xa72c86, 0xf698bf, 0xf38eaf, 0xa33261, 0xf7768e],
    keys:          [0xcc5de8, 0x8444a5, 0xb4befe, 0x4d53c5, 0xc0a2fa, 0xc8a5ef, 0x764392, 0xbb9af7],
    guitar:        [0xfab005, 0x8f6100, 0xf2cdcd, 0xb13541, 0xf1976e, 0xf88467, 0xaa4326, 0xff9e64],
    meter_low:     [0x51cf66, 0x2b783d, 0xa6e3a1, 0x337321, 0x9bdb82, 0xabda86, 0x346f48, 0x9ece6a],
    meter_high:    [0xfcc419, 0xad7200, 0xf9e2af, 0xac680d, 0xf7ca77, 0xffca59, 0x996105, 0xe0af68],
    meter_clip:    [0xff6b6b, 0xc7363d, 0xf38ba8, 0xd20f39, 0xff7970, 0xff7465, 0xb52d39, 0xf7768e],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    version: u32,
    base: Preset,
    #[serde(default)]
    colors: Overrides,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Derived {
    pub is_light: bool,
    pub hover: Color,
    pub pressed: Color,
    pub disabled: Color,
    pub selection_fill: Color,
    pub text_selection: Color,
    pub outline: Color,
    pub scrim: Color,
}

/// The application replaces this snapshot only after a theme resolves successfully.
#[derive(Clone, Debug)]
pub struct ResolvedTheme {
    pub colors: Colors,
    pub derived: Derived,
    pub iced: Theme,
    pub revision: u64,
}

impl ResolvedTheme {
    pub fn preset(preset: Preset, revision: u64) -> Self {
        Self::resolve(Colors::preset(preset), &preset.to_string(), revision)
    }

    pub fn parse(input: &str, revision: u64) -> Result<Self, String> {
        if input.len() > MAX_THEME_BYTES {
            return Err("Theme files must be 64 KiB or smaller.".into());
        }
        let definition: Definition = toml::from_str(input).map_err(|error| error.to_string())?;
        if definition.version != 1 {
            return Err(format!("version: expected 1, found {}", definition.version));
        }
        let follow_accent =
            definition.colors.accent.is_some() && definition.colors.accent_strong.is_none();
        let mut colors = Colors::preset(definition.base);
        colors.apply(definition.colors)?;
        if follow_accent {
            colors.accent_strong = colors.accent;
        }
        Ok(Self::resolve(colors, "Custom theme", revision))
    }

    fn resolve(colors: Colors, name: &str, revision: u64) -> Self {
        let is_light =
            contrast(colors.background, Color::BLACK) > contrast(colors.background, Color::WHITE);
        let derived = Derived {
            is_light,
            hover: blend(colors.text, colors.raised, 0.04),
            pressed: blend(colors.text, colors.raised, 0.08),
            disabled: blend(colors.text_muted, colors.panel, 0.70),
            selection_fill: blend(colors.selection, colors.panel, 0.10),
            text_selection: blend(colors.selection, colors.background, 0.30),
            outline: colors.text_muted,
            scrim: if is_light {
                Color {
                    a: 0.28,
                    ..colors.text
                }
            } else {
                Color::from_rgba(0.0, 0.0, 0.0, 0.65)
            },
        };
        Self {
            colors,
            derived,
            iced: crate::theme_iced::build(name, colors, derived),
            revision,
        }
    }
}

fn read_source(path: &Path) -> Result<String, String> {
    let metadata =
        std::fs::metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if !metadata.is_file() {
        return Err("Choose a regular TOML theme file.".into());
    }
    if metadata.len() > MAX_THEME_BYTES as u64 {
        return Err("Theme files must be 64 KiB or smaller.".into());
    }
    let file = std::fs::File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if !file
        .metadata()
        .map_err(|error| error.to_string())?
        .is_file()
    {
        return Err("Choose a regular TOML theme file.".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_THEME_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > MAX_THEME_BYTES {
        return Err("Theme files must be 64 KiB or smaller.".into());
    }
    String::from_utf8(bytes).map_err(|_| "Theme files must use UTF-8 text.".into())
}

pub fn rgb(value: u32) -> Color {
    Color::from_rgb8((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

fn parse_color(value: &str) -> Result<Color, String> {
    let digits = value.strip_prefix('#').ok_or("expected #RRGGBB")?;
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("{value:?}: expected #RRGGBB"));
    }
    u32::from_str_radix(digits, 16)
        .map(rgb)
        .map_err(|error| error.to_string())
}

pub fn blend(foreground: Color, background: Color, opacity: f32) -> Color {
    Color::from_rgb(
        foreground.r * opacity + background.r * (1.0 - opacity),
        foreground.g * opacity + background.g * (1.0 - opacity),
        foreground.b * opacity + background.b * (1.0 - opacity),
    )
}

pub fn contrast(first: Color, second: Color) -> f32 {
    fn luminance(color: Color) -> f32 {
        fn linear(channel: f32) -> f32 {
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }
    let (first, second) = (luminance(first), luminance(second));
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

#[cfg(test)]
mod tests;
