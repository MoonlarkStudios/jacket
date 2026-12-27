<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="branding/jacket/svg/jacket-logo-dark.svg">
    <img src="branding/jacket/svg/jacket-logo-light.svg" alt="Jacket" width="360">
  </picture>
</p>

<p align="center"><strong>From link to neatly packed.</strong><br>Prepare tagged audio for your music library and Resonant.</p>

Jacket is a native desktop application from [Moonlark Studios](https://github.com/MoonlarkStudios).
Find an album or paste a YouTube or YouTube Music link. Review the tracks and
metadata, then save local audio. Jacket is the preparation companion to Resonant: export a recording,
then open it in Resonant for listening, practice and analysis.

Jacket uses **Rust and iced 0.14**, following the native direction of Resonant v2.
The app and development checks use Cargo through mise. See
[native port and qualification](docs/native-port.md) for migration and platform
acceptance.

## Run from source

Install [mise](https://mise.jdx.dev/getting-started.html) and your platform's native
build tools. macOS development uses Xcode Command Line Tools and Homebrew. On
Ubuntu, install the build and windowing dependencies described in
[CONTRIBUTING.md](CONTRIBUTING.md), plus FFmpeg and yt-dlp.

```sh
git clone https://github.com/MoonlarkStudios/jacket.git
cd jacket
mise trust
mise install
mise run setup
mise run dev
```

`rust-toolchain.toml` pins Rust with rustfmt and Clippy. mise also pins Python,
Node and the check tools. yt-dlp uses Node for JavaScript challenges. Development
runs discover FFmpeg, ffprobe and yt-dlp from your installation. `mise run doctor`
checks those prerequisites without changing the machine.

Explore fictional tracks with `mise run example` (the binary's `--example` flag).
The ordinary app has no example entry point. Example content is for interface
review; real downloads require an inspected source.

## Find music

Search YouTube Music for artists, albums, or songs as you type. Press Ctrl+K
(Command+K on macOS) to return to search, or Down to focus the first result.
Choose the Jacket logo to start over at **Find music**. Your selection and
downloads are kept, and Jacket asks before discarding saved edits.
Open an artist to browse their releases and top songs.

Open an album to choose tracks and edit tags on the release page. **Other
editions** compares releases, and selecting an artist opens their catalog.
For one download, check **Save to** and choose **Queue album**, **Queue song**
or **Queue 3 tracks**. The track count follows your selection. Back returns
to the previous page with the same filter, scroll position and focused result.

### Collect as you browse

Choose **+** beside a result or **Add to selection** on its detail page. On
wide windows the selection opens beside the music. In a compact window, choose
**Selected** in the header. **Paste links** accepts several YouTube links
separated by spaces or newlines. Repeated links stay separate, and a song link
with playlist context selects the song.

Open a selected result or choose **Edit** in the selection to change its tracks,
tags, format or cover. Choose the folder on a row to change just that item's
destination. Other albums keep their library matching. If you switch away from
an edited one-off, **Add & continue** keeps those edits in your selection.

Removed an item by mistake? Choose **Undo** to put it back in the same
position with its edits, cover and destination. Undo stays available even
after removing the last item. Use it before adding, removing or queueing
another item or opening another review.

- Queue from the detail page to send only that item to Downloads.
- The selection's queue button shows both items and tracks. **Queue 2 items ·
  4 tracks** might send one song and three tracks from an album. When other
  items need a folder, lookup or retry, the button counts only ready items.
- Each accepted item leaves the selection. Unresolved items wait for you
  to queue them, even after their lookup finishes.

Jacket saves up to 100 selections locally across restarts. Collecting or
editing music never starts a download.

## Prepare your audio

1. Paste an HTTPS YouTube or YouTube Music song, album or playlist link. When the
   link includes both a video and playlist, choose the song or the entire playlist.
2. Find tracks, choose the entries to keep, and correct their metadata. Selection
   follows each playlist occurrence, so repeated songs remain distinct.
3. Choose the format, output type and artwork behavior. Preview the effective tags
   and filenames before saving.
4. Check **Save to** and queue the selected audio. Jacket uses your system
   Downloads folder when available. To save this item somewhere else, open the
   destination, choose a folder, then check the updated path before queueing.
   You can keep browsing while Jacket downloads one item at a time.

### Follow your downloads

Open **Downloads** in the header to check progress without leaving the music.
The active download and items that need attention appear first. Choose **Open
Downloads** to see the full queue. You can cancel a waiting or running job and
retry it later, even after restarting Jacket.

While browsing, a save notice shows the final location and offers **Show in
folder** or **Open folder** when the result can be revealed. For a batch,
Jacket counts saved, cancelled and remaining items, and flags any that need
attention. Open Downloads for warnings and details.

- **Retry** uses the same tracks, tags, artwork, destination and access settings.
- **Retry options…** lets you choose another folder for just that download.
  Changing an organized album’s folder saves a separate copy of all selected
  tracks. For a connection problem, open **Access settings…** and connect a
  profile. Back in the job, choose the current profile and **Retry download**.
- Under **Saved**, choose **Open folder** or **Show in folder** to find the result.
  **Clear history…** removes saved entries from Jacket and keeps your files.

A single song can be saved as an audio file. Folder and ZIP outputs include tagged
tracks, optional artwork, a relative M3U playlist and a provenance manifest.
Existing destination files are preserved; name collisions produce numbered copies.
Unfinished reviews and interrupted exports are retained locally for restart.
Queued items keep the track selection, settings, and destination from review.

### Download settings

In **Settings → Downloads**, keep **Downloads**, select **Choose folder…** for
a different default, or choose **Ask every time**. If Jacket can't find the
system Downloads folder, it asks where to save. Set your preferred audio format
here too. **Save changes** updates new reviews. Choose **Apply to this review**
to use the latest changes on an open review. **Dismiss** keeps the review’s
existing location, library and format, even if you restart Jacket.

Turn on **Organize songs and albums** to file songs and album folders by tag.
Choose a library folder and check the example path. **Customize naming…** edits
the default rule `{{album_artist}}/{{album}}/{{song}}`. A missing album skips
that folder. A missing album artist falls back to the track artist. Jacket adds
the audio extension once it knows the codec.

The album preview shows matching recordings to keep, tracks to add and filenames
that need a numbered copy. Jacket preserves existing audio and sidecar files.
ZIPs and playlist folders still use the default location. Choosing another
folder in review creates a separate copy of all selected tracks. Reopen **Save to**
to return to your library or default location. Jacket remembers a folder chosen for a selected item across restarts. A
one-off folder outside the selection lasts for the current session.

Use Ctrl/Cmd+L to focus the source or search, Ctrl/Cmd+S to queue the open
item and Ctrl/Cmd+, to open settings. Ctrl/Cmd+S in the compact selection
queues its ready items. Ctrl/Cmd+Shift+S opens the native dialog and queues the item
when you accept. Escape closes an editor or returns from either Downloads view.
Cancel downloads from the queue.

| Format | Behavior |
| --- | --- |
| M4A / MP3 | Keeps AAC/ALAC in M4A; converts other source codecs to MP3 when needed. |
| Keep source codec | Preserves supported AAC, ALAC, MP3, Opus, Vorbis, FLAC and PCM audio streams. |
| MP3 | Produces MP3; existing MP3 audio can be copied without re-encoding. |

Preserving a codec retains the quality available from the source. WAV has limited
tag support; exports report metadata and artwork that cannot be embedded. See the
[manifest contract](docs/manifest.md) for original metadata, effective tags, codecs,
warnings and SHA-256 hashes.

## Native workspace and themes

The [native workspace](docs/screenshots/README.md) keeps album artwork and
release details above the track list. Track editors open beside the list in
wide windows and below it in narrow ones. A single song has its own view for
tags and artwork. Choose **Options…** to set the output type, format, and name,
then **Preview files** to check artwork, tags, and filenames before saving.

In **Preview export** and **Source notes**, scroll with Up, Down, Page Up or
Page Down. Home and End jump to either end, as do Ctrl/Cmd+Up and Ctrl/Cmd+Down.
In the preview, choose **Copy preview** or press Ctrl/Cmd+C to read the summary
in a text editor. The copy includes up to 200 audio filenames, 16 additional
files and the warnings shown in the preview. Tab reaches the retry buttons
if the cover or folder check fails. Press Enter or Space to try again.

When you leave a track editor with Escape or **Apply**, focus returns to that
track’s **Edit** button, including after **Apply & next**.

Open **Settings → Appearance** to preview eight themes. Click a card or press
**1–8** to switch. Jacket Dark and Jacket Light keep their copper accents.
Catppuccin Mocha, Catppuccin Latte, Evergreen, Ember, Parchment and Tokyo Night
share their palettes with Resonant v2. Both apps accept version 1 TOML themes.
Jacket saves imported definitions in its settings. Switching themes preserves
the review and export state. See [themes](docs/themes.md)
and the [native UI redesign](docs/ui-redesign.md). The latest artwork, editing and
export checks are recorded in the [workflow pass](docs/native-workflow-verification.md).

## Local data and access

Jacket has no application server or telemetry. The audio tools contact the source
service and image hosts. Optional downloader updates in **Settings → Advanced**
contact GitHub and update yt-dlp separately from Jacket. Whole-app automatic
updates are not configured.

Public access is the default. Choose an installed browser profile in
**Settings → Access** and select **Use profile**. Jacket checks the profile for
each operation. Cookie contents and credential paths are excluded from review
storage, export manifests and archives.
A successful public-link test does not establish access to private content.

The app keeps the `com.moonlark.audio-dl` data namespace for migration. Recovery
contains source URLs, metadata and export destinations, and is stored privately.
Open **Downloads → Open Downloads → Storage** to see how much space unfinished
jobs use and when they were last updated. Choose **Remove…** and confirm to
discard one job’s cached audio and recovery data. You lose the ability to
resume that job. Active and waiting jobs are protected. Cleanup leaves exported
music, folders and archives in place. See [native port](docs/native-port.md)
for compatibility and local data details.

Download only content you own or have permission to download, and follow the
source service's terms. Jacket does not bypass DRM or grant access to restricted
content. It is not affiliated with YouTube or Google.

## Install on Linux

Download the x86-64 Flatpak bundle, the DEB for Ubuntu or Debian, or the RPM
for Fedora Workstation.
The release notes list tested desktop versions and the signing fingerprints.
Use the instructions for your release tag to verify the download.
See the [Linux installation guide](docs/linux-preview.md).

## Build and verify

```sh
mise run check       # Native formatting, Clippy, unit tests, scripts and workflows
mise run test:media  # Offline FFmpeg exports, archives and independent tag checks
mise run build       # target/release/jacket
mise run qualify:ui  # Capture native workflow views; needs a display
```

Build output honors `CARGO_TARGET_DIR` when set. Local app candidates with a complete bundled audio runtime:

```sh
mise run package:mac    # target/native-candidates/Jacket.app, macOS only
mise run package:linux  # target/native-candidates/jacket-linux/, Linux x86_64
```

Packaging validates runtime checksums and includes exact target-specific Cargo
notices, dependency sources, the Geist font license, and native source snapshots. Linux also includes the corresponding audio-runtime sources.
The macOS bundle is ad-hoc signed for local qualification. Native installer
acceptance, public signing/notarization and final dependency/source compliance
must be completed before public distribution. The manual candidate workflow
uploads review artifacts; it does not publish a release.
See the [macOS packaging guide](docs/packaging-macos.md) and
[Linux packaging guide](docs/linux-preview.md) for platform prerequisites and validation.
The [Linux release checklist](docs/releasing.md) covers testing, signing, and
publishing the DEB, RPM, and Flatpak bundle.

macOS Apple Silicon and Linux x86_64 are the development/CI targets. CI checks
compilation and device-independent behavior; it does not establish interactive
desktop acceptance. Windows and other architectures need separate qualification.
See [CONTRIBUTING.md](CONTRIBUTING.md), [architecture](docs/architecture.md), and
[native qualification](docs/native-port.md).

Copyright © 2026 Moonlark Studios. Licensed under
[GPL-3.0-or-later](LICENSE); dependencies retain their own licenses. See
[third-party notices](THIRD_PARTY_NOTICES.md).
