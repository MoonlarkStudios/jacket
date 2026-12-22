#!/usr/bin/env python3
"""Exercise Jacket's installed save workflow using Xvfb and real native dialogs."""
from contextlib import contextmanager
from hashlib import sha256
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import time

JACKET = '/usr/bin/jacket'
TOOLS = Path('/usr/libexec/jacket/resources/audio-tools/bin')
MEDIA_TAGS = {'title': 'First light', 'artist': 'The Paper Trails', 'album': 'Room to breathe'}


def run(*args, **kwargs):
    return subprocess.run(args, check=True, timeout=15, **kwargs)


def wait_for(description, predicate, timeout=20):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = predicate()
        if result:
            return result
        time.sleep(0.1)
    raise RuntimeError(f'Timed out waiting for {description}')


@contextmanager
def process(args, log, *, failure_image=None, **kwargs):
    app = subprocess.Popen(args, stdout=log, stderr=subprocess.STDOUT,
                           start_new_session=True, **kwargs)
    try:
        yield app
    except Exception:
        if failure_image:
            subprocess.run(['import', '-window', 'root', failure_image], timeout=5)
        raise
    finally:
        if app.poll() is None:
            os.killpg(app.pid, signal.SIGTERM)
            try:
                app.wait(timeout=5)
            except subprocess.TimeoutExpired:
                os.killpg(app.pid, signal.SIGKILL)
                app.wait(timeout=5)


def window(title, app):
    def find():
        if app.poll() is not None:
            raise RuntimeError(f'Jacket exited with status {app.returncode} while opening {title}')
        result = subprocess.run(['xdotool', 'search', '--onlyvisible', '--name', f'^{title}$'],
                                text=True, capture_output=True, timeout=5)
        if result.returncode == 0:
            return result.stdout.splitlines()[0]
        return None
    return wait_for(f'a visible {title} window', find)


def key(window_id, chord):
    run('xdotool', 'windowactivate', '--sync', window_id, 'key', '--clearmodifiers', chord)


def click(window_id, x, y):
    run('xdotool', 'windowactivate', '--sync', window_id, 'mousemove', '--window',
        window_id, str(x), str(y), 'click', '1')


def choose(dialog, path):
    time.sleep(0.55)
    key(dialog, 'ctrl+l')
    time.sleep(0.4)
    key(dialog, 'ctrl+a')
    run('xclip', '-selection', 'clipboard', input=str(path), text=True, stdout=subprocess.DEVNULL)
    key(dialog, 'ctrl+v')
    time.sleep(0.35)
    run('xdotool', 'key', 'Return')
    time.sleep(0.35)
    if run('xdotool', 'getactivewindow', capture_output=True, text=True).stdout.strip() == dialog:
        run('xdotool', 'key', 'Return')


def write_json(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value))


def prepare(home, *, legacy=True):
    data = home / '.local/share/com.moonlark.audio-dl'
    fixture = home / 'smoke'
    old = fixture / 'original'
    new = fixture / 'music'
    for directory in (old, new):
        directory.mkdir(parents=True)
    audio = fixture / 'offline.mp3'
    cover = fixture / 'cover.jpg'
    for source, options, output in [
        ('sine=frequency=440:duration=0.2', ['-c:a', 'libmp3lame'], audio),
        ('color=c=red:s=32x32', ['-frames:v', '1', '-threads', '1'], cover),
    ]:
        run(TOOLS / 'ffmpeg', '-hide_banner', '-loglevel', 'error', '-f', 'lavfi',
            '-i', source, *options, output)
    cover_id = sha256(cover.read_bytes()).hexdigest()
    artwork = data / 'review-library/artwork'
    artwork.mkdir(parents=True, exist_ok=True)
    (artwork / f'{cover_id}.jpg').write_bytes(cover.read_bytes())
    downloader = fixture / 'fixture-downloader'
    downloader.write_text('''#!/bin/sh
if [ "$1" = "--version" ] || [ "$2" = "--version" ]; then printf '2026.11.21\\n'; exit 0; fi
for source_url do :; done
case "$source_url" in
    *v=fixture0002)
        if [ -n "${JACKET_ALBUM_GATE:-}" ]; then
            touch "$JACKET_ALBUM_GATE.started"
            while [ ! -f "$JACKET_ALBUM_GATE" ]; do sleep 0.1; done
        fi
        ;;
esac
while [ "$#" -gt 1 ]; do
    if [ "$1" = "--output" ]; then
        output="$(dirname -- "$2")/source.mp3"
        cp -- "$JACKET_OFFLINE_RECORDING" "$output" || exit 1
        printf '%s\\n' "$output"
        exit 0
    fi
    shift
done
exit 1
''')
    downloader.chmod(0o700)
    write_json(data / 'downloader/preferences.json',
               {'mode': 'local', 'autoUpdate': False, 'localPath': str(downloader)})
    config = data / 'music-folder.json'
    if legacy:
        write_json(config, {'root': str(old), 'rule': '{{artist}}/{{album}}/{{song}}'})
    url = 'https://www.youtube.com/watch?v=fixture0001'
    tags = dict(MEDIA_TAGS, albumArtist=MEDIA_TAGS['artist'], trackNumber=1,
                discNumber=1, releaseYear=2026)
    track = {'id': 'fixture0001', 'sourceUrl': url, 'duration': 0.2, 'uploader': '',
             'sourceMetadata': tags, 'metadata': tags}
    preferences = {'title': 'One-off filename', 'mode': 'collection', 'albumTitle': '',
                   'albumArtist': '', 'format': 'mp3', 'artworkMode': 'shared',
                   'sharedArtworkAsset': cover_id, 'outputKind': 'file'}
    identity = {'schemaVersion': 1, 'sessionId': 'offline-review', 'revision': 1}
    inspection = {'title': tags['title'], 'sourceUrl': url, 'suggestedMode': 'collection',
                  'tracks': [track], 'warnings': []}
    draft = dict(identity, url=url, inspection=inspection, selected=[0], preferences=preferences)
    review = data / 'review-library/draft/review.json'
    write_json(review, dict(identity, retiredSessions=[], draft=draft))
    return audio, old, new, config, review


def verify_export(destination, expected_tags=MEDIA_TAGS):
    wait_for(str(destination), destination.is_file)
    probe = run(TOOLS / 'ffprobe', '-v', 'error', '-show_format', '-show_streams',
                '-of', 'json', destination, capture_output=True, text=True)
    metadata = json.loads(probe.stdout)
    tags = metadata['format']['tags']
    assert all(tags.get(key) == value for key, value in expected_tags.items()), tags
    assert any(stream['disposition']['attached_pic'] and stream['width'] == 32
               and stream['height'] == 32 for stream in metadata['streams']), metadata
    print(f'Verified written file, tags and embedded artwork: {destination}', flush=True)


def new_review(started_review, session):
    # The queue deduplicates a review by its session and revision, including
    # after a restart. Give each independent save its own review identity.
    saved = json.loads(started_review)
    saved['sessionId'] = saved['draft']['sessionId'] = session
    return saved


def prepare_collection_review(review, started_review, *, album):
    mode = 'album' if album else 'collection'
    saved = new_review(started_review, f'offline-{mode}-review')
    draft = saved['draft']
    inspection = draft['inspection']
    first = inspection['tracks'][0]
    second_url = 'https://www.youtube.com/watch?v=fixture0002'
    second_tags = dict(first['metadata'], title='Second light', trackNumber=2)
    second = dict(first, id='fixture0002', sourceUrl=second_url,
                  sourceMetadata=second_tags, metadata=second_tags)
    title = MEDIA_TAGS['album'] if album else 'Evening rotation'
    url = ('https://music.youtube.com/playlist?list=OLAK5uy_fixture' if album
           else 'https://www.youtube.com/playlist?list=PLSample123456')
    draft.update(url=url, selected=[0, 1])
    inspection.update(title=title, sourceUrl=url, suggestedMode=mode,
                      tracks=[first, second])
    draft['preferences'].update(title=title, mode=mode, albumTitle=MEDIA_TAGS['album'],
                                albumArtist=MEDIA_TAGS['artist'], outputKind='folder')
    write_json(review, saved)


def cancelled_album(downloads):
    for baseline in downloads.glob('job-*/recovery.json'):
        record = json.loads(baseline.read_text())
        if not record.get('musicAlbumStems'):
            continue
        progress = baseline.with_name('recovery-progress.json')
        state = json.loads(progress.read_text()) if progress.is_file() else record
        if state['progress']['stage'] == 'cancelled':
            return baseline.parent
    return None


def focus_album_action(jacket):
    # Downloads focuses its footer. Tab wraps to the first row, which is
    # the active album (Cancel) or the most recent item after restart (Retry).
    click(jacket, 540, 24)
    time.sleep(0.3)
    key(jacket, 'Tab')
    time.sleep(0.2)


def album_recovery(evidence, log, environment, recording, album, review, started_review, downloads):
    prepare_collection_review(review, started_review, album=True)
    first = album / 'First light.mp3'
    second = album / 'Second light.mp3'
    first_hash = sha256(first.read_bytes()).hexdigest()
    gate = recording.parent / 'allow-album-download'
    environment = dict(environment, JACKET_ALBUM_GATE=str(gate))
    failure = evidence / 'album-failure.png'
    with process([JACKET, '--compact'], log, failure_image=failure, env=environment) as app:
        jacket = window('Jacket', app)
        time.sleep(1)
        run('import', '-window', jacket, evidence / 'album-review.png')
        key(jacket, 'ctrl+s')
        wait_for('the missing album track to start', gate.with_suffix('.started').is_file)
        focus_album_action(jacket)
        run('import', '-window', jacket, evidence / 'album-cancel.png')
        key(jacket, 'Return')
        job = wait_for('the cancelled album checkpoint', lambda: cancelled_album(downloads))
        assert json.loads(review.read_text())['draft'] is None
        assert not second.exists() and not (album / 'playlist.m3u').exists()
        time.sleep(0.6)
        run('wmctrl', '-ic', hex(int(jacket)))
        assert app.wait(timeout=15) == 0

    gate.touch()
    with process([JACKET, '--compact'], log, failure_image=failure, env=environment) as app:
        jacket = window('Jacket', app)
        time.sleep(1)
        focus_album_action(jacket)
        run('import', '-window', jacket, evidence / 'album-resume.png')
        key(jacket, 'Return')
        verify_export(second, dict(MEDIA_TAGS, title='Second light'))
        wait_for('the retried download to record its receipt', (job / 'receipt.json').is_file)
        assert sha256(first.read_bytes()).hexdigest() == first_hash
        playlist = (album / 'playlist.m3u').read_text().splitlines()
        assert [entry for entry in playlist if not entry.startswith('#')] == [first.name, second.name]
        manifest = json.loads((album / 'manifest.json').read_text())
        assert [track['relativePath'] for track in manifest['tracks']] == [first.name, second.name]
        time.sleep(0.7)
        run('import', '-window', jacket, evidence / 'album-save.png')
        run('wmctrl', '-ic', hex(int(jacket)))
        assert app.wait(timeout=15) == 0


def playlist_export(evidence, log, environment, recording, review, started_review):
    prepare_collection_review(review, started_review, album=False)
    chosen = recording.parent / 'playlists'
    chosen.mkdir()
    with process([JACKET, '--compact'], log, failure_image=evidence / 'playlist-failure.png', env=environment) as app:
        jacket = window('Jacket', app)
        time.sleep(1)
        key(jacket, 'ctrl+s')
        choose(window('Choose where to create the folder', app), chosen)
        output = chosen / 'Evening rotation'
        manifest = output / 'manifest.json'
        wait_for('the playlist manifest', manifest.is_file)
        tracks = json.loads(manifest.read_text())['tracks']
        assert len(tracks) == 2
        for track, title in zip(tracks, ('First light', 'Second light'), strict=True):
            verify_export(output / track['relativePath'], dict(MEDIA_TAGS, title=title))
        wait_for('playlist export completion', lambda: json.loads(review.read_text())['draft'] is None)
        time.sleep(0.7)
        run('import', '-window', jacket, evidence / 'playlist-saved.png')
        run('wmctrl', '-ic', hex(int(jacket)))
        assert app.wait(timeout=15) == 0


def first_download(evidence, log, environment):
    profile = Path.home() / 'first-run'
    recording, _, _, config, review = prepare(profile, legacy=False)
    downloads = profile / 'Local downloads'
    downloads.mkdir()
    xdg = profile / 'config'
    xdg.mkdir()
    (xdg / 'user-dirs.dirs').write_text(f'XDG_DOWNLOAD_DIR="{downloads}"\n')
    environment = dict(environment, XDG_CONFIG_HOME=str(xdg), JACKET_DATA_DIR=str(config.parent),
                       JACKET_CACHE_DIR=str(profile / 'cache'), JACKET_OFFLINE_RECORDING=str(recording))
    with process([JACKET, '--compact'], log, failure_image=evidence / 'first-failure.png', env=environment) as app:
        jacket = window('Jacket', app)
        time.sleep(1)
        run('import', '-window', jacket, evidence / 'first-review.png')
        key(jacket, 'ctrl+s')
        verify_export(downloads / 'One-off filename.mp3')
        wait_for('first export completion', lambda: json.loads(review.read_text())['draft'] is None)
        assert not config.exists() and not config.with_name('download-settings.json').exists()
        time.sleep(0.7)
        run('wmctrl', '-ic', hex(int(jacket)))
        assert app.wait(timeout=15) == 0


def check_window_size(evidence, log, environment, profile):
    """Check the mapped client on the 1366 × 768 installer desktop."""
    data = Path.home() / 'window-profile'
    # Use the offline fixture. A managed downloader checks for releases even
    # when automatic installation is disabled.
    preferences = 'downloader/preferences.json'
    write_json(data / preferences, json.loads((profile / preferences).read_text()))
    environment = dict(environment, JACKET_DATA_DIR=str(data), WINIT_X11_SCALE_FACTOR='1')

    def dimensions(jacket):
        result = run('xdotool', 'getwindowgeometry', '--shell', jacket,
                     capture_output=True, text=True)
        values = dict(line.split('=', 1) for line in result.stdout.splitlines())
        return int(values['WIDTH']), int(values['HEIGHT'])

    def close(jacket, app):
        # The window can map before Jacket polls the local version check.
        # While that job is active, a close request opens a confirmation.
        def request_close():
            if app.poll() is None:
                subprocess.run(['wmctrl', '-ic', hex(int(jacket))], timeout=5)
            try:
                app.wait(timeout=0.5)
            except subprocess.TimeoutExpired:
                return False
            return True

        wait_for('Jacket to close normally', request_close, timeout=15)
        assert app.returncode == 0

    failure = evidence / 'window-failure.png'
    with process([JACKET], log, failure_image=failure, env=environment) as app:
        jacket = window('Jacket', app)
        wait_for('a fitted window', lambda: dimensions(jacket) == (1180, 728))
        run('import', '-window', jacket, evidence / 'window-1366x768.png')
        run('xdotool', 'windowsize', '--sync', jacket, '950', '650')
        wait_for('user resize', lambda: dimensions(jacket) == (950, 650))
        close(jacket, app)

    for flags, expected in [(['--compact'], (600, 600)), ([], (950, 650))]:
        with process([JACKET, *flags], log, failure_image=failure, env=environment) as app:
            jacket = window('Jacket', app)
            wait_for(f'window size {expected}', lambda: dimensions(jacket) == expected)
            close(jacket, app)


def smoke(evidence):
    recording, original, selected, config, review = prepare(Path.home())
    environment = dict(os.environ, ICED_BACKEND='tiny-skia', GDK_BACKEND='x11',
                       LIBGL_ALWAYS_SOFTWARE='1', RUST_LOG='warn',
                       JACKET_OFFLINE_RECORDING=str(recording))
    started_review = review.read_bytes()
    with (evidence / 'desktop.log').open('w') as log, process(['openbox'], log):
        wait_for('the window manager', lambda: subprocess.run(
            ['wmctrl', '-m'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0)
        check_window_size(evidence, log, environment, config.parent)
        with process([JACKET, '--compact'], log, failure_image=evidence / 'failure.png', env=environment) as app:
            jacket = window('Jacket', app)
            time.sleep(1)
            key(jacket, 'ctrl+comma')
            time.sleep(0.4)
            # From Downloads, tab past the other sections, location choices and switch.
            for _ in range(8):
                key(jacket, 'Tab')
                time.sleep(0.1)
            key(jacket, 'Return')
            choose(window('Choose your music folder', app), selected)
            time.sleep(0.6)
            key(jacket, 'ctrl+s')
            settings = config.with_name('download-settings.json')
            wait_for('saved music folder', lambda: settings.exists() and
                     json.loads(settings.read_text())['library']['root'] == str(selected))
            assert json.loads(config.read_text())['root'] == str(original)

            def review_library():
                preferences = json.loads(review.read_text())['draft']['preferences']
                return preferences['destination']['library']['root']

            assert review_library() == str(original)
            time.sleep(0.5)
            key(jacket, 'Return')  # Apply to this review.
            wait_for('review library update', lambda: review_library() == str(selected))
            key(jacket, 'ctrl+shift+s')
            key(window('Save audio file', app), 'Escape')
            time.sleep(0.6)
            assert not list(selected.iterdir()) and not list(original.iterdir())
            key(jacket, 'ctrl+s')
            destination = selected / 'The Paper Trails/Room to breathe/First light.mp3'
            verify_export(destination)
            wait_for('organized export completion', lambda: json.loads(review.read_text())['draft'] is None)
            # The file and cleared draft are committed before the UI's next
            # worker poll displays the receipt and releases the close guard.
            time.sleep(0.7)
            run('import', '-window', jacket, evidence / 'organized-save.png')
            run('wmctrl', '-ic', hex(int(jacket)))
            assert app.wait(timeout=15) == 0
        first_download(evidence, log, environment)
        album_recovery(evidence, log, environment, recording, destination.parent, review,
                       started_review, config.parent / 'downloads')
        playlist_export(evidence, log, environment, recording, review, started_review)
        write_json(review, new_review(started_review, 'offline-one-off-review'))
        with process([JACKET, '--compact'], log, failure_image=evidence / 'failure.png', env=environment) as app:
            jacket = window('Jacket', app)
            time.sleep(1)
            key(jacket, 'ctrl+shift+s')
            one_off = recording.parent / 'one-off.mp3'
            choose(window('Save audio file', app), one_off)
            verify_export(one_off)
            wait_for('one-off export completion', lambda: json.loads(review.read_text())['draft'] is None)
            time.sleep(0.7)
            run('import', '-window', jacket, evidence / 'save-as.png')
            run('wmctrl', '-ic', hex(int(jacket)))
            assert app.wait(timeout=15) == 0


if __name__ == '__main__':
    smoke(Path(sys.argv[1]))
