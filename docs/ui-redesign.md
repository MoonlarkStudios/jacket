# Native UI redesign

Jacket's native workspace adopts Resonant v2's semantic surface hierarchy, Geist
typography, restrained borders and compact controls. Jacket retains its own
copper accent, while Catppuccin Mocha shares the same alternate palette. The
interface puts source review, metadata correction and export decisions in the
order people need them.

## Workspace

The [subsequent workflow pass](native-workflow-verification.md) adds the focused
song review, exact song album covers and export/cancellation corrections.

[Find music](screenshots/README.md) accepts search terms or a YouTube link.
The search field keeps keyboard focus as results appear. Press Down to focus
the first result, then Tab or Shift+Tab to move through controls. The list
scrolls to keep the focused control visible.

The header provides access to Settings and Downloads. Open
Downloads to see recent activity, then choose **Open Downloads** for the full
queue. Status icons and labels distinguish waiting, saved, and failed items.

When a link includes both a song and a playlist, Jacket offers both choices.
The review shows the album cover, title, artist, year, track count, and duration.
Repeated playlist entries can be selected and edited independently.

The review header offers shared album tags and cover controls. Playlists can keep
individual tags or apply shared album fields. Track edits open beside the list
at 1180 × 800 and below it at 600 × 600. Apply & next commits the edit and opens
the following track. Shared fields are edited together, and the selected-track
editor previews bulk changes before applying them.

Track order supports single-position moves and moving directly to a numbered
position. Moves retain the selection for each occurrence and can be undone while
the review is open. Numbering is a separate action that follows the list within
each disc. Choose **Options…** in the review footer to set the output type,
audio format, and name. **Preview files** opens the export preview.

The file preview shows the artwork selected for the export, effective metadata
and the actual naming plan. Provisional codec extensions are identified without
pretending a download has already resolved them. Audio files, folders and ZIPs
keep their distinct contents. Choosing no artwork suppresses the cover from the
export presentation. Modal actions remain outside the scrolling content.

## Collecting music

**+** adds a song or album while keeping the current results and scroll position.
The button becomes a checkmark. The selection tray appears on the first pick and
stays visible across search and artist pages. The release card and its selection
button are separate keyboard targets. **Paste links** also accepts one link per
line and validates the entire paste before adding anything.

**Review selection** shows one destination per source. **Details** expands a
source in place. The folder control applies to every entry in this selection.
When a lookup fails, the user can retry or remove that entry and still queue the
ready items. Closing the panel leaves an earlier song or album review untouched.

## Destinations and settings

The review and preview share a **Save to** control. It shows the output path
or explains when Jacket will ask for a location. **For this download** changes
only the current review. The new destination appears before queueing. A one-time
folder bypasses library matching. The dialog shows the current destination and
an option to return to the review’s original location. The queue keeps the
chosen destination through interruption and retry.

**Settings → Downloads** groups the ordinary location, optional music library
and audio format in one draft. A new profile uses the system Downloads folder
when available. Existing libraries keep their rule and ask where to put ZIPs
and playlist folders. The library example uses the first selected track's tags,
falling back to a sample when no track is selected.

The tabs and action footer stay visible as the settings scroll. A download error
stays in the footer across tabs, with **Review downloads** to return to the edit.
**Cancel** discards the download draft. **Appearance**, **Access** and **Advanced**
contain theme, browser access and downloader controls that take effect immediately.

**Apply to this review** offers only the location, library or format changes in
the latest save. **Dismiss** keeps the review’s choices across restarts. A format
change leaves a one-time folder in place. If applying a new location would
replace that folder, Jacket says so before the user applies the change.

## Appearance

Three compiled presets cover Jacket Dark, Jacket Light and Catppuccin Mocha.
The theme chooser previews each palette before selection. Custom themes use
Resonant v2's version 1 TOML format; the validated definition is embedded in the
application preference so the original file can move or be deleted. Imports
reject unknown fields, unsupported versions, malformed colors, oversized files
and invalid text. A failed import preserves the active appearance.

Theme changes recolor all application controls and panels while preserving the
review, selected tracks, metadata edits, recovery state and admitted operation.
Image pixels are not tinted by the theme. Legacy native `dark: false` settings
restore Light and `dark: true` settings restore Dark. New settings default to
Dark. A broken preference remains available for recovery until an explicit
settings change replaces it. See [theme authoring](themes.md).

## Verification

The snapshot runner covers search, artist and album pages, and Downloads.
In every preset, both window sizes
cover album and playlist workflows including shared tags, quick track edits and
order. They also cover song review, editing, crop, preview and options,
long-metadata song review, ordinary and organized destinations, all four settings sections,
song and album completion, and song and playlist lookup.
Normal-size welcome and 10,000-entry
list cases complete the matrix. Additional `--theme-file` captures exercise a
custom palette without modifying the ordinary preference. The dated results
below describe the initial redesign's smaller matrix, not this expanded workflow
audit.

Regenerate these with `mise run qualify:ui`. Use `mise run check` for the native
quality gate and `mise run test:media` when changing audio/export behavior.
Inspect artwork resolution, text contrast, reflow, modal actions and selection
at both window sizes. Native dialogs, assistive technology, AppKit behavior and
installed distribution still need their respective platform checks.

The [initial native verification](native-verification.md) records the earlier
port milestone. Its test and capture counts are not reused as redesign results.

## Redesign validation — November 3, 2026

Validated on Linux in a Wayland desktop session using iced's wgpu renderer:

- `mise run check` passed: rustfmt, strict workspace Clippy, workflow validation,
  11 native tooling tests, dependency notice checks and 188 Rust tests. The 10
  opt-in media integration tests are outside this ordinary gate; this redesign
  does not change the audio engine or export pipeline.
- The optimized release build passed. The final 47-test application suite also
  passed after the editor focus targets were connected.
- All 57 preset/size/scenario captures completed and were visually reviewed.
  Two additional captures exercised the bundled custom Studio theme in review
  and export preview; the release review capture confirms the blue accent
  reaches actions, selection and badges.
- Artwork was present in both review and export preview. The interior image
  region was pixel-identical across Dark, Light and Mocha review captures.
  Regression tests cover imported-cover precedence, selected-track artwork,
  explicit no-artwork mode and the isolated example's cover ownership.
- Application regressions cover legacy appearance migration, embedded custom
  themes, failed imports, serialized preference writes, corrupt-preference
  preservation, review/worker ownership and modal shortcut routing.

Captures are generated artifacts under `target/redesign-final/`, not source
fixtures. These results do not qualify macOS runtime behavior, native file
pickers, complete interactive Tab order, assistive technology or installed
signed distribution. Those checks remain part of platform release acceptance.
