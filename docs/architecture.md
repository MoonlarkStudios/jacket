# Native architecture

Jacket is a local Rust application rendered by iced 0.14. It prepares tagged audio
for a music library and for its sister product, Resonant. The native workspace has
no Tauri bridge, browser rendering layer, application server or telemetry.

## Boundaries

```text
apps/jacket (iced application)
    ├── jacket-core (review state and export planning)
    ├── jacket-desktop (native services, persistence and job ownership)
    └── audio-engine (shared transport/domain types)

jacket-core / jacket-desktop
    └── audio-engine
        └── yt-dlp + FFmpeg/ffprobe subprocesses
```

The app owns widget composition and messages. `jacket-core` represents the review
in Rust: selection is by playlist position, original metadata remains immutable,
shared album defaults are applied before export, and source intent distinguishes
an individual song from its playlist context. Export preview and publication use
the engine's canonical naming and metadata rules.

The app's `app/` modules separate state, startup, message handling, job events,
review lifecycle and persistence. Widget composition, metadata editors, crop
geometry and the virtualized track list live in their respective leaf modules.

`jacket-desktop` owns native paths, private review/recovery storage, exact browser
profile resolution, app-owned artwork and downloader selection. It supervises
background operations so slow filesystem, HTTP and process work does not run in
the iced event handler. Workers publish progress and one terminal result; each
admitted operation owns a distinct cancellation token. Closing the app cancels
active work and allows worker teardown rather than abandoning subprocesses.

`audio-engine` handles inspection, stream acquisition, codec/container selection,
tagging, artwork, hashes and transactional publication. It does not depend on
iced or desktop dialogs. Its existing media integration suite generates synthetic
audio and verifies exports independently with Mutagen.

Checked-in platform assets live under `apps/jacket/packaging/`. The scripts in
`scripts/` stage the audio runtimes under `target/native-runtime/` and build
candidates under `target/native-candidates/`.

## Presentation and artwork

The `view/` modules compose the shell, focused song review, ordered collection
track table, Export inspector, preview, preferences and shared components. At the default 1180 × 800 size, the
review and Export inspector share the workspace; at the 600 × 600 minimum, Export
options move to a separate panel. The track list keeps widget creation bounded
to visible occurrences and overscan. Modal content scrolls independently from
its persistent action footer.

The app owns one resolved theme snapshot: semantic colors, derived interaction
colors, iced's extended palette and a revision. The [eight presets](themes.md)
are compiled into the app. Custom definitions use the same version 1
TOML schema as Resonant v2. Theme imports are bounded, validated off the event
loop and retained in the appearance preference. Widgets receive resolved colors;
view construction does not parse files or regenerate the palette. Appearance
changes do not enter review history, export plans or recovery records.

Review and export preview resolve artwork for their own context. The preview
shows the chosen shared cover or applicable track artwork; choosing no artwork
omits the cover from that export presentation. Provider images load through a
bounded background request and decoding path. Imported artwork uses the app-owned
asset. Stale preview results cannot replace artwork for a different review or
selection. Theme switches recolor the surrounding controls and preserve image
pixels, source metadata and audio. Cover and crop images use cached Lanczos3
variants prepared for the actual display density on blocking workers; a view
never decodes or resizes an image. See [artwork quality](artwork-quality.md) for
the decoder comparison, filtering bounds and visual evidence.

Standalone song inspection can resolve an exact album-linked recording from the
public YouTube Music queue, with the original source image as a fallback. Source
images support JPEG, PNG and WebP. Normalization caps image size without enlarging
small originals. Remote crop preparation holds a separate staged source and
commits a chosen owned asset only after Apply. Native destination paths are
translated into the engine's stem/folder/archive contract before export admission.

## Collected sources

A catalog result starts as a source reference. Adding it assigns a session UUID,
or reuses the open editor’s identity. The reverse order works too. Opening a
selected result creates or restores the same core `Review`. Repeated pasted
links each receive an independent session. Browsing an untouched catalog item
does not create a saved one-off.

The app stores ordered occurrences in `selection.json`. Each can carry a
versioned `ReviewDraft` and an optional folder override. The focused editor
owns edits. Selection snapshots share immutable drafts across coalesced
background writes. Moving an edited one-off into the selection saves that
snapshot before retiring the original. Source-only rows from older builds are
still readable. Plans, access settings and filesystem checks stay transient.

Selection saves and restores use the same validation. A draft can keep a
legacy review identity. An unresolved source needs a UUID to start a review.
If a selection cannot be read, Jacket leaves the original in place until the
first new save. Before replacing it, Jacket keeps the old file under a unique
`selection-backup-<uuid>.json` name in the data directory. If a cleanup write
fails after a successful read, Jacket keeps the remaining picks in memory and
reports the failure.

The sidebar and compact selection use the same controller. One background
lookup can run alongside catalog navigation. A library scan must finish for
its album to be ready. Removing or changing the item invalidates a pending
result. The editor and selection use the same destination resolver and
album preview. A per-item folder choice bypasses matching only for that item.

A submission takes the ready occurrences in order and uses the current access
settings. Both single and batch submissions take the same admission lock and
reuse an existing recipe for the same session and revision. Loading Downloads
builds an in-memory index from each review identity to its job ID. The index
shares the admission lock and is rebuilt on demand after an admission error.
Retries reload the matching recipe and receipt from disk to see the latest
progress and verify the identity. Only successfully saved jobs consume their
drafts. Startup reconciles selections against saved
recipe identities, including legacy selection IDs, to cover interruption
between job admission and saving the remaining items.

## Review and recovery

Review storage records unfinished work, not an export history. The versioned
`review.json` contains the inspection, edited tags, selected occurrence indexes,
export choices, session identity and revision. Atomic replacement and directory
synchronization protect committed records. Tombstones and retired identities
prevent old saves from reviving discarded or completed work. At startup and
after batch admission, Jacket reconciles the durable jobs in order under the
review lock and writes the record once if it changed.

New reviews capture the default location and active library rule alongside the
audio format. Older reviews can omit the destination. Jacket saves their current
destination before writing new defaults so a restart cannot silently apply a
change. Standalone folder overrides live in memory until queueing. Before accepting
a job, the desktop service checks write access to the existing parent directory
without creating library folders. A fully matched album needs no new files.

The durable queue stores plans, progress and receipts under the data directory’s
`downloads` folder. Each job has a separate temporary directory under the cache.
Queue position counts attempts in the current run. Track progress counts prepared
tracks and comes from engine events. Waiting jobs stay in submission order.
The popover and page prioritize active and interrupted work over saved history.

Starting a queued download reserves a worker before it takes the queue lock.
The worker checks that the recipe is still waiting, claims it and records
startup before checking cancellation and the destination. Closing and Cancel
can signal the job even while another admission is writing to disk.

The worker forwards live progress to the UI and checkpoints changes to the
completed track count, packaging and terminal states. A restart during a track
can show the last completed count while its source remains available for retry.
After publication the worker records completion and removes temporary files.
Cleanup failures become warnings on the successful result. Legacy exports
retire only the saved review revision they exported.

Retry options live in the window until submission. The desktop service rechecks
the job under the download lock and atomically replaces its recovery record
with a fresh checkpoint key. The job ID, review identity, tracks, tags, artwork
and format survive. A new folder clears library matching for just this attempt.
A change to access requires an explicit choice. The source of a test in Access
settings comes from the job being repaired.

History cleanup snapshots the confirmed saved IDs and verifies each job again
before removing its record. Storage scans run off the UI thread and describe
known job directories by title, size and age. Deletion checks the active claim
and waiting state again. Saved jobs with leftover temporary files keep their
receipts during cache cleanup. Older jobs, including dismissed recoveries, use
the legacy worker lease. Neither operation traverses an export destination.

While preparing a track, the engine can fetch or probe the next source. Each
export runs at most one downloader at a time. It skips this overlap when the
next track is already in the library or uses the current track's cache entry.
The export worker reports progress, retries and failures in playlist order.
Cancelling the export stops both tasks. If preparation fails, the worker stops
and joins the pending download before reporting the original error.

Persistence retains the `com.moonlark.audio-dl` application namespace. Native
review and recovery records reuse the versioned Rust formats from the legacy
application. Browser cookie contents and resolved credential paths are skipped
by serialization. The old webview's localStorage preferences are not automatically
read by the native process. See [migration and qualification](native-port.md).

## Tools and credential boundaries

Native resources are discovered relative to the executable:

- macOS: `Jacket.app/Contents/Resources/audio-tools/`.
- Linux portable candidate: `resources/audio-tools/`, beside `bin/`.
- Development: installed trusted tools discovered from PATH when no resource tree exists.

A present but incomplete resource tree fails explicitly; tools are not silently
mixed between the bundle and host. The selected downloader executable is resolved
for each admitted job, so a managed update cannot change a running operation.
Runtime staging validates pinned inputs, tool execution and relocation; native
packaging rechecks the complete manifest and SHA-256 values before copying.

Public source access is the initial mode. Browser access requires an explicit
browser/profile selection. Resolution is repeated for each operation and never
falls back to another profile. Native-only credential paths remain outside review
JSON, manifests and archives. An access test that succeeds publicly does not prove
restricted-content access. The development-only owned-session experiment remains
legacy reference and is not a production sign-in flow.

The engine invokes tools with argument arrays, ignores ambient yt-dlp configuration,
validates supported HTTPS sources and owns process cancellation. Output naming,
path validation, size limits, atomic publication and non-overwrite behavior remain
engine responsibilities. See [SECURITY.md](../SECURITY.md).

## Build and qualification

mise selects the compiler and tools; Cargo.lock fixes the native dependency graph.
`mise run check` validates workflows, script behavior, dependency boundaries,
formatting, Clippy and Rust tests. `mise run test:media` exercises real local audio
exports without network or accounts. CI uses Ubuntu x86_64 and macOS Apple Silicon.

Native candidates bundle the complete audio runtime, notices and native source
snapshot. Linux also includes the staged runtime's corresponding-source companion.
Candidate workflows are manual and do not publish releases. Signing/notarization,
installer upgrades, live-account behavior and graphical acceptance need their own
platform evidence; the checklist is in [native port](native-port.md).
