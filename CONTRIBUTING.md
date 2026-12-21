# Contributing to Jacket

Jacket's native application follows the Rust and iced direction of Resonant v2.
Use mise for repository commands and the
[Google Rust Style Guide](https://google.github.io/styleguide/rustguide.html) for
Rust code. Apply its API guidance in the context of application code. Chromium-only
build, threading and flat-directory rules do not replace Cargo conventions.

## Development environment

Install mise, then run `mise trust`, `mise install`, `mise run setup`, and
`mise run dev`. `rust-toolchain.toml` pins the compiler, rustfmt and Clippy;
`mise.toml` pins the other tools and defines the quality gate. Run one-off commands
with `mise exec -- <command>`. Commit `Cargo.lock` with dependency changes and use
`--locked` for ordinary builds and checks.

On macOS, install Xcode Command Line Tools (`xcode-select --install`) and Homebrew.
The macOS runtime staging and local app target require Apple Silicon and macOS 26
or later. Public signing/notarization is not configured.

Ubuntu 24.04 build prerequisites:

```sh
sudo apt-get update
sudo apt-get install build-essential pkg-config libx11-dev libxkbcommon-dev \
  libwayland-dev libgl1-mesa-dev ffmpeg
```

Install yt-dlp using your trusted package manager. mise supplies Node, which yt-dlp
uses for JavaScript challenges. `mise run doctor` checks tool versions, windowing
headers and availability. Install Zenity on Linux to use the native folder and
save dialogs when running from source. The DEB and RPM install it automatically.
A graphical X11/Wayland session and suitable display drivers are required to launch
the app; the ordinary tests run without a display or live source account.

| Command | Purpose |
| --- | --- |
| `mise run dev` / `mise run desktop` | Launch the native iced app. |
| `mise run example` | Explore fictional tracks without downloading. |
| `mise run build` | Build the optimized `jacket` executable. |
| `mise run check` | Workflow/script checks, rustfmt, Clippy and all native unit tests. |
| `mise run check:workspace` | Compile-check all native targets. |
| `mise run lint:ci` | Validate GitHub Actions workflows and their embedded shell scripts. |
| `mise run test:media` | Offline exports with FFmpeg and an independent Mutagen reader. |
| `mise run bench:engine` | Measure release-mode planning, preview, queue and cached export times offline. |
| `mise run fmt` | Format native Rust code. |
| `mise run snapshot` | Capture an isolated fictional review and quit; requires a display. |
| `mise run qualify:ui` | Capture album, song, playlist and edge-case views across themes and sizes. |
| `mise run licenses:native` | Collect exact Cargo sources, native notices and an integrity manifest. |
| `mise run package:mac` | Build a local ad-hoc signed `.app` with staged tools. |
| `mise run package:linux` | Build a portable Linux candidate with pinned tools and source companion. |

The first dependency fetch and runtime staging need network access. Native unit
tests do not contact YouTube, access real browser databases or need an account.
Media integration tests synthesize their own recordings.

After `mise run fetch`, use `mise run bench:engine` to compare changes on the
same machine. Keep FFmpeg and ffprobe versions and both filesystems consistent.
Media and published folders use the system temporary directory. Desktop
records and progress checkpoints use a temporary directory under the workspace's
`target/` so their timings include synchronization on that filesystem.

The benchmark reports median elapsed times after one warm-up per case.

- Plan and preview playlists of 1,000 and 10,000 tracks with per-track artwork.
- Queue one new song with 1,000 downloads already loaded and no active draft.
  The timer includes the durable recipe write and excludes removal after each run.
- Replay 1,000 already retired download identities against an unrelated
  1,000-track draft. This isolates startup reconciliation after history loads.
- Export 12 cached three-minute AAC tracks with a shared cover, first without
  progress persistence and then with desktop progress checkpoints. Both cases
  include tagging, hashing and folder publication. The initial recipe save and
  terminal job cleanup are outside the timing.

Fixture generation and network downloads are excluded. Lower times are better.
These timings are for local comparisons and have no CI thresholds.

Packaged Jacket builds use YouTube Music search. The catalog tools
include the pinned Python libraries and use the bundled macOS interpreter or
the Linux package's system Python dependency. For development,
`mise run setup:youtube-music` prepares the interpreter used by the
`dev` and `desktop` tasks. Use a fresh `JACKET_DATA_DIR` to test with an empty
library and review history.

CI runs the native quality gate and offline media integrations on Linux and
macOS. Rust caches are separated by runner, architecture and toolchain, and are
refreshed when native dependency manifests, lockfiles or build configuration
change.
Only complete successful quality/media jobs save Rust caches. Cached Cargo
sources and selected debug build outputs exclude incremental directories and
packaging bundles. The security job caches the pinned auditor executable
separately, fetches current advisories on every run, and still scans secrets when
a dependency audit fails.

## Module boundaries and Rust conventions

| Path | Responsibility |
| --- | --- |
| `apps/jacket` | iced widgets, input handling, dialogs and native app coordination. |
| `crates/jacket-core` | Source intent, review state, metadata editing and export-plan construction. |
| `crates/jacket-desktop` | Local storage, recovery, browser profiles, artwork, downloader and supervised jobs. |
| `crates/audio-engine` | Inspection, subprocesses, codecs, tagging and transactional export publication. |
| `scripts/native_*` | Native prerequisite checks, packaging and offline script tests. |
| `apps/jacket/packaging` | Checked-in, app-specific platform packaging assets. |
| `target/native-runtime`, `target/native-candidates` | Generated runtimes and packaged builds. |

Keep reusable behavior outside iced. No native workspace crate may depend on
Tauri or a webview. The dependency-boundary script checks the native manifests.
Keep crate roots as module declarations and explicit re-exports; implementations
belong in leaf modules named for their main responsibility. Use ordinary module
paths and explicit imports, avoiding production glob imports or `#[path]`
overrides. Prefer concrete, readable code over speculative abstraction.

Use `Result` for expected I/O and validation failures. Reserve panics for broken
invariants with useful `expect` messages. Never recover a poisoned mutex's inner
state. Give each admitted operation its own cancellation token; do not reset or
reuse it. Keep slow I/O and subprocess work off the UI thread, bound progress
queues and supervise terminal worker outcomes. Cancel and join owned workers
before teardown. Preserve transactional publication, output collision protection,
original source metadata, duplicate playlist occurrences and exact review identity
when reconciling successful exports.

Keep unit tests beside their modules and integration tests in each crate's
`tests/` directory. Add tests for behavior and meaningful failure modes, including
cancellation, corrupt persistence and stale completion. Do not use live accounts,
cookies or restricted media as fixtures. Avoid including credentials, private
URLs, recordings or export destinations in logs and reports.

## Native presentation and themes

`apps/jacket/src/view/` separates the shell, workspace, export controls, preview,
preferences and shared components. `theme.rs` resolves the versioned semantic
palette; `theme_iced.rs` supplies iced's extended palette, and `style.rs` turns
that resolved snapshot into widget rules. Use semantic roles for surfaces, text,
status and controls rather than hardcoded light/dark color branches. Album
artwork remains literal image content when the surrounding theme changes.

Theme changes are application settings. Preserve review identity, metadata,
selection, recovery and admitted jobs while switching themes. New preferences
default to Jacket Dark; migration retains an explicit old `dark: false` as Jacket
Light and `dark: true` as Jacket Dark. Custom TOML definitions are copied into the
application preference after validation. See [theme authoring](docs/themes.md).

## Validation and pull requests

Run `mise run check`. For audio/tagging/export changes, also run
`mise run test:media`. Native interface changes need a visual review and keyboard
check at 600 × 600 and the 1180 × 800 default size in all eight presets. Check focus, resize, scrolling, dialog
cancellation, operation cancellation and closing while work is active. Record
which platform and display path were exercised; headless checks alone do not
establish desktop acceptance. Use the checklist in [native port](docs/native-port.md).

Keep feature tests, workspace membership, manifests, lockfile and mise changes in
the same independently buildable commit. Validate the exact staged tree; do not
rely on untracked files or later commits. Use semantic, single-line commit
subjects such as `feat(native): add cancellable track inspection`, without bodies
or trailers. See [AGENTS.md](AGENTS.md).

PR descriptions should explain the resulting behavior and relevant validation.
Public binary publication remains separate from candidate generation; complete
desktop acceptance, notices, corresponding source and signing before publishing.

Contributions are licensed under [GPL-3.0-or-later](LICENSE). Retain third-party
licenses and source provenance. Report security issues through [SECURITY.md](SECURITY.md).
