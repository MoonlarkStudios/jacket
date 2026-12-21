# Jacket themes

Open **Settings → Appearance** to preview all eight themes. Click a card or
press its number to apply the palette. The active preset has an outline and
a **Selected** label. Switching preserves the review, selected tracks, edits
and active operation.

| Key | Theme | TOML `base` |
| --- | --- | --- |
| 1 | Jacket Dark (default) | `dark` |
| 2 | Jacket Light | `light` |
| 3 | Catppuccin Mocha | `catppuccin_mocha` |
| 4 | Catppuccin Latte | `catppuccin_latte` |
| 5 | Evergreen | `evergreen` |
| 6 | Ember | `ember` |
| 7 | Parchment | `parchment` |
| 8 | Tokyo Night | `tokyo_night` |

Jacket Dark and Light keep their copper accents. The other six presets match
Resonant v2 across all 28 color roles. Mocha and Latte use the
[Catppuccin palettes](https://catppuccin.com/palette/). Tokyo Night uses the
[Night palette](https://github.com/tokyo-night/tokyo-night-vscode-theme#color-palette).

Choose **Load theme file…** to import a TOML definition. Jacket validates the
complete file before replacing the current theme. Cancelling or importing an
invalid file preserves the active theme. The imported definition is copied into
the application preference, so moving or deleting the original file does not
remove the selected appearance.

## Theme format

Jacket accepts Resonant v2's version 1 semantic theme format.

```toml
version = 1
base = "dark"

[colors]
accent = "#A7D9FF"
accent_text = "#101C28"
selection = "#A7D9FF"
```

Set `base` to any identifier in the table above. Omitted colors inherit that
preset. Definitions do not include other files or run code. Files must contain
UTF-8 text and be at most 64 KiB.

Every color is an opaque six-digit sRGB `#RRGGBB` value. Alpha, shorthand, named
colors, unknown fields and unsupported versions are rejected with a useful
error. Authoring controls semantic roles rather than individual widgets or
interaction states. Hover, pressed, selection and scrim colors are derived once
when a theme is selected. Text fields use a stronger selection highlight than
selected table rows, keeping editing selections visible. Overriding `accent` also
changes `accent_strong` unless the file supplies an explicit strong accent.

Jacket uses `background`, `chrome`, `panel`, `raised`, `border`, `text`,
`text_muted`, `accent`, `accent_strong`, `accent_text`, `success`, `warning`,
`danger` and `selection`. The shared schema also accepts Resonant's `grid`,
`playhead`, `loop_region`, `annotation`, `source`, `drums`, `bass`, `other`,
`vocals`, `keys`, `guitar`, `meter_low`, `meter_high` and `meter_clip` roles. Those
audio roles make a definition portable between the products; Jacket retains
their literal values without assigning them to unrelated interface elements.

The built-in themes test text and primary-action contrast. Custom colors remain
as authored, including low-contrast choices. Use at least 4.5:1 contrast for
control text and secondary labels, and at least 3:1 for interactive boundaries
against their actual surfaces. The operating system owns native window chrome
and file dialogs; these remain outside the application's theme palette.

## Keyboard controls

Open **Settings → Appearance** or press Ctrl/Cmd+Shift+, to open the theme chooser.
The **1–8** shortcuts apply only in Appearance. Tab moves between available
choices. Enter or Space applies a focused theme. Escape returns to the workspace.

Metadata forms focus the first editable field when opened. Tab and Shift+Tab move
between fields, and Ctrl/Cmd+S applies the form. Invalid values keep the form open
with the error. Ctrl/Cmd+S queues the current review or saves pending download
settings while the settings panel is open. Ctrl/Cmd+Shift+S opens the native
dialog for a one-time destination.
