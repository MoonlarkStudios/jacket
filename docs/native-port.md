# Native port and qualification

The native branch replaces the React/Tauri application with a Rust and iced 0.14
app. It follows Resonant v2's separation of application UI, review/domain logic,
native services and reusable audio engine, while preserving Jacket's GPL license.
The original implementation and installers remain available in the repository
history and published release tags.

## Development and candidates

Use the [README](../README.md) and [contribution guide](../CONTRIBUTING.md) for the
current setup and tasks. `mise run example` provides fictional tracks for visual
review and disables example downloads.

The `jacket` binary is in `target/debug` or `target/release`. Local candidates are
created by `mise run package:mac` or `mise run package:linux`. Existing candidate
directories are preserved: move or remove a generated candidate deliberately
before rebuilding it. An unchanged `target/native-dependencies` inventory is reused
after verifying its target, Cargo.lock, supplemental-notice identity and every retained file hash. A
stale or modified inventory is preserved with instructions to move or remove it
before recollecting. A staging failure or runtime manifest mismatch stops the
package operation. Packages do not silently substitute host audio tools.

macOS packaging produces an ad-hoc signed `Jacket.app` for local testing on Apple
Silicon macOS 26 or later. It is not notarized or signed with a distribution identity.
Linux packaging produces a portable `jacket-linux/` directory and a `.tar.gz`,
with the complete audio runtime. Run `bin/jacket` inside a graphical session.
System Python 3, CA certificates and native windowing/display drivers
remain prerequisites. `com.moonlark.audio-dl.desktop` is an installation template; adjust its
Exec/Icon paths or install the files into standard locations before using it.

The source archive beside the candidate snapshots the native build inputs,
including local source changes.
Exact resolved Cargo dependency sources/notices, the Geist OFL license, Linux
runtime sources and checksums accompany the candidate. `mise run licenses:native`
generates the target-specific Cargo inventory; collection fails on missing or
changed notices. Packaging verifies the inventory against the current Cargo.lock
and target. Before a public release, review the final binary closure and complete
corresponding source for all distributed GPL/LGPL components, including any macOS
Homebrew runtime components. Candidate generation is not publication.

## Migration and local data

The data and cache namespace is `com.moonlark.audio-dl`. On macOS, app data is
under `~/Library/Application Support/com.moonlark.audio-dl` and cache under
`~/Library/Caches/com.moonlark.audio-dl`. On Linux, XDG data/cache roots are used,
typically `~/.local/share/com.moonlark.audio-dl` and
`~/.cache/com.moonlark.audio-dl`. The native path service is the source of truth
when environment overrides are present.

Versioned Rust review/recovery JSON and opaque artwork IDs retain their format.
The native app does not import the webview's localStorage theme and other local
preferences. A restored unfinished review starts with public access; explicit
interrupted jobs retain the browser selection in their plan. Cookie contents and
resolved browser database paths are not serialized.

Before switching a real working library, retain a backup of local unfinished work
and exercise migration with a disposable data directory. Do not run legacy and
native apps against the same data/cache directories concurrently. The native app
holds an OS advisory lease for its data directory, preventing a second native
instance from editing it. The legacy app does not participate in that lease. `JACKET_DATA_DIR`,
`JACKET_CACHE_DIR` and `JACKET_RESOURCE_DIR` are native test/development overrides.
They should point to separate disposable directories for qualification.

## Native interface qualification

Jacket requests 1180 × 800 logical pixels on first launch. On a normal close it
saves the last windowed dimensions and maximized state in `window.json` in the
data directory. Each launch fits the window to the available desktop, relaxing
the usual 600 × 600 minimum when necessary. On Wayland the compositor chooses the
output, so the initial size must fit every reported display. `--compact` requests
600 × 600 for this launch. Compact, example and screenshot runs leave the normal
window preference untouched.

The Linux installer smoke test checks a 1366 × 768 desktop, a manual resize,
a compact launch and restoration. Also check maximizing, quitting and restoring
after disconnecting an external display.

Review,
Export options and the artwork-rich file preview share one semantic design
system with Resonant v2. The Appearance tab previews eight built-in presets
and imports custom TOML themes into application settings.
The older native `dark` preference migrates to the corresponding Dark or Light
preset. New settings default to Dark. See [themes](themes.md) and the
[UI redesign record](ui-redesign.md).

`mise run qualify:ui` covers all eight presets, including catalog, queue,
album, playlist, song, long-metadata, editing and crop views. It exercises the
four settings sections, one-time location choices, ordinary and organized
reviews, previews, completion and lookup at both window sizes. Welcome and
10,000-occurrence list views use the normal window size. Outputs go under `target/native-snapshots`. A graphical session or
an explicitly configured virtual display is required. Inspect the rendered
images; a written PNG alone does not establish layout or accessibility acceptance.

For one capture, use `mise run snapshot`. The binary accepts
`--screenshot /absolute/path.png`,
`--panel preview|settings|appearance|access|advanced|location|options|editor|bulk|crop|shared-tags|track-order`, `--compact`,
`--dark`, `--light`, `--mocha`, `--latte`, `--evergreen`, `--ember`, `--parchment` and `--tokyo-night`.
`--song`, `--playlist`, `--empty` and `--stress` provide isolated scenario fixtures.
Use `--organized` for a sample library. Combine `--song --long` to inspect long title, artist and album metadata.
`mise run example` or `--example` opens fictional content explicitly; the ordinary
app does not expose a sample album link.
`--theme-file /absolute/path.toml` applies a custom theme only in the isolated
screenshot/example flow; it does not replace the ordinary saved appearance.
These modes use fictional data, leave real saved reviews in place and disable
downloads.

The native interface supports JPEG/PNG/WebP file selection or dropping an image onto
a review, source thumbnail previews, and a draggable square crop with a size
slider and exact numeric bounds. The native app uses the platform menus supplied
by winit. On macOS, Quit is routed through the same save-and-cancel close pipeline as closing the window.
App-specific menu commands remain future work.

Shortcuts include Ctrl/Cmd+L (source), Ctrl/Cmd+S (queue review or apply edits),
Ctrl/Cmd+Shift+S (choose destination and queue), Ctrl/Cmd+, (settings) and
Escape (close panel or cancel work). Ctrl/Cmd+Q and Ctrl/Cmd+W use the protected
close pipeline. Single-instance ownership is native; verify
second-launch and focus behavior on each target platform. A second native launch
currently reports that Jacket is already running; it does not activate the first
window. Cancelling a downloader update stops publication, although closing may
wait for a bounded HTTP request already in progress (up to 90 seconds).

## Acceptance record

See the [native workflow pass](native-workflow-verification.md) for the subsequent
song/album/playlist, artwork, metadata, theme and export fixes and their evidence.

See the [initial native port verification record](native-verification.md) for
the original port results and the [UI redesign record](ui-redesign.md) for the
subsequent presentation changes. The initial 166-test and 30-view record is
historical evidence for that port, rather than a result for the redesign.

Automated check results belong in the implementation handoff or PR and should
identify the tested commit/environment. This checklist describes required desktop
qualification; unchecked behavior must not be represented as verified.

| Area | Evidence required before native release |
| --- | --- |
| Build and startup | Clean checkout, locked dependencies, ordinary launch, missing-tool guidance, complete bundled runtime. |
| Visual layout | Minimum and normal window sizes, long metadata, large playlists, all eight presets, display scaling. |
| Keyboard and assistive access | Tab order, visible focus, text editing, dialog cancellation, shortcuts and screen-reader review. |
| Source intent | Song link, mixed song/playlist link, album and playlist, invalid URL, repeated entries and unavailable media. |
| Metadata and artwork | Individual/bulk edits, shared album fields, original metadata preservation, artwork import and export. |
| Output | Single audio file, music folder and ZIP; each format; preview agreement, collision handling and portable playlist. |
| Cancellation | Inspection, download, conversion, destination dialog and app close; no orphan tools or partial output. |
| Recovery | Restart after inspection/edit/export interruption, retry cached media, discard, successful completion and failed cleanup. |
| Account access | Explicit browser/profile, missing profile, locked database, expiry, private-link test and permission guidance. |
| Downloader | Managed/local selection, failed update, cancellation, idle activation and running-job executable stability. |
| Native shell | Platform menus, close/reopen, second instance, focus, file reveal and app identity/icon. |
| Distribution | Signing/notarization, notices, exact corresponding source, installed-runtime smoke and upgrade/uninstall. |

CI compiles and tests device-independent behavior on Linux and macOS. It does not
replace graphical, native-dialog, live-source or account testing. Windows, Intel
Macs and older macOS versions need separate build/runtime qualification. Old Tauri
screenshots and installer tests are historical evidence and do not qualify iced.

The manual candidate workflow builds and verifies archives on both platforms.
See the [release checklist](releasing.md) before publishing native binaries.
