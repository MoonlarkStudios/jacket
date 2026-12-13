//! Offline synchronization tests for bounded acquisition during export.
#![cfg(unix)]

use audio_engine::{
    export_collection, ArtworkMode, AudioFormat, AuthOptions, Cancellation, CollectionMode,
    EngineError, ExportPlan, Metadata, OutputKind, Toolchain, Track,
};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

fn tools(dir: &Path) -> Toolchain {
    // Each side of the handshake has a deadline so a serial implementation fails
    // without hanging. Abort tests deliberately withhold one signal.
    let script = |name: &str, body: &str| {
        let path = dir.join(name);
        let setup = r#"#!/bin/sh
set -eu
cd "${0%/*}"
wait_for() {
    remaining=250
    while [ ! -f "$1" ]; do
        if [ "$remaining" -eq 0 ]; then
            echo "$1" > timed-out
            echo "missing signal $1" >&2
            exit 1
        fi
        remaining=$((remaining - 1))
        sleep 0.02
    done
}
"#;
        fs::write(&path, [setup, body].concat()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        path
    };
    Toolchain {
        yt_dlp: script(
            "download",
            r#"
while [ "$1" != --output ]; do shift; done
source="${2%/*}/source.wav"
for url do :; done
id=${url##*=}
echo "$id" >> attempts
# A second concurrent downloader would fail this atomic mkdir.
mkdir acquiring
trap 'rmdir acquiring' EXIT
case "$id" in
    second)
        if [ -f fail-download ]; then
            if [ ! -f retry ]; then
                touch retry
                echo "HTTP Error 502" >&2
                exit 1
            fi
            echo "second failed" >&2
            touch fetching-second
            exit 1
        fi
        echo "$$" > second-pid
        touch fetching-second
        if [ -f fail-preparation ] || [ -f block-download ]; then wait_for never; fi
        wait_for preparing-first
        ;;
    third) test -f prepared-first ;;
esac
printf '%s' "$id" > "$source"
printf '%s\n' "$source"
"#,
        ),
        // The WAV path leaves all tagging to FFmpeg, so the stand-ins can
        // carry a track's identity as its entire payload.
        ffprobe: script("probe", "echo pcm_s16le"),
        ffmpeg: script(
            "prepare",
            r#"
while [ "$1" != -i ]; do shift; done
source=$2
for output do :; done
if [ "$(cat "$source")" = first ]; then
    touch preparing-first
    wait_for fetching-second
    if [ -f fail-preparation ]; then echo "preparation failed" >&2; exit 1; fi
fi
cp "$source" "$output"
"#,
        ),
        node: None,
    }
}

fn plan() -> ExportPlan {
    let tracks = ["first", "second", "third"].map(|id| Track {
        id: id.into(),
        source_url: format!("https://www.youtube.com/watch?v={id}"),
        uploader: String::new(),
        duration: None,
        artwork_url: None,
        source_metadata: Metadata::default(),
        metadata: Metadata {
            title: id.into(),
            ..Metadata::default()
        },
    });
    ExportPlan {
        title: "Fixture".into(),
        source_url: "https://www.youtube.com/playlist?list=fixture".into(),
        mode: CollectionMode::Collection,
        format: AudioFormat::Preserve,
        artwork_mode: ArtworkMode::None,
        shared_artwork_asset: None,
        shared_artwork_path: None,
        shared_artwork_url: None,
        auth: AuthOptions::default(),
        output_kind: OutputKind::Folder,
        tracks: tracks.into(),
    }
}

#[test]
fn acquisition_can_run_one_track_ahead_while_progress_and_output_stay_ordered() {
    let job = tempfile::tempdir().unwrap();
    let dir = job.path();
    let output = dir.join("album");
    let mut events = Vec::new();
    export_collection(
        &tools(dir),
        &plan(),
        &output,
        dir,
        &Cancellation::default(),
        |event| {
            if event.stage == "preparing" && event.completed == 1 {
                fs::write(dir.join("prepared-first"), b"").unwrap();
            }
            events.push(event);
        },
    )
    .unwrap();
    let stages: Vec<_> = events
        .iter()
        .map(|e| (e.stage.as_str(), e.completed))
        .collect();
    assert_eq!(
        stages,
        [
            ("downloading", 0),
            ("preparing", 0),
            ("preparing", 1),
            ("downloading", 1),
            ("preparing", 1),
            ("preparing", 2),
            ("downloading", 2),
            ("preparing", 2),
            ("preparing", 3),
            ("packaging", 3),
        ]
    );

    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(output.join("manifest.json")).unwrap()).unwrap();
    for (index, id) in ["first", "second", "third"].iter().enumerate() {
        let track = &manifest["tracks"][index];
        assert_eq!(track["sourceId"], *id);
        assert_eq!(
            fs::read_to_string(output.join(track["relativePath"].as_str().unwrap())).unwrap(),
            *id
        );
    }
}

#[test]
fn early_download_failure_reports_the_retry_after_the_first_track_finishes() {
    let job = tempfile::tempdir().unwrap();
    let dir = job.path();
    fs::write(dir.join("fail-download"), b"").unwrap();
    let output = dir.join("album");
    let cancel = Cancellation::default();
    let mut messages = Vec::new();
    let error = export_collection(&tools(dir), &plan(), &output, dir, &cancel, |event| {
        messages.push(event.message)
    })
    .unwrap_err();
    assert!(matches!(error, EngineError::Tool(message) if message == "second failed"));
    assert_eq!(
        messages,
        [
            "Downloading first",
            "Tagging first",
            "Prepared first",
            "Downloading second",
            "Retrying second after a connection problem",
        ]
    );
    assert_eq!(
        fs::read_to_string(dir.join("attempts")).unwrap(),
        "first\nsecond\nsecond\n"
    );
    assert!(cancel.check().is_ok());
    assert!(!output.exists());
}

#[test]
fn preparation_failure_stops_and_reaps_the_next_download_without_cancelling_the_job() {
    let job = tempfile::tempdir().unwrap();
    let dir = job.path();
    fs::write(dir.join("fail-preparation"), b"").unwrap();
    let output = dir.join("album");
    let cancel = Cancellation::default();
    let error = export_collection(&tools(dir), &plan(), &output, dir, &cancel, |_| {}).unwrap_err();
    assert!(matches!(error, EngineError::Tool(message) if message == "preparation failed"));
    assert!(cancel.check().is_ok());
    assert_download_stopped(dir);
}

#[test]
fn cancelling_after_the_first_track_stops_the_blocked_download() {
    let job = tempfile::tempdir().unwrap();
    let dir = job.path();
    fs::write(dir.join("block-download"), b"").unwrap();
    let cancel = Cancellation::default();
    let result = export_collection(
        &tools(dir),
        &plan(),
        &dir.join("album"),
        dir,
        &cancel,
        |event| {
            if event.message == "Prepared first" {
                cancel.cancel();
            }
        },
    );
    assert!(matches!(result, Err(EngineError::Cancelled)));
    assert_download_stopped(dir);
}

fn assert_download_stopped(dir: &Path) {
    assert!(!dir.join("album").exists());
    assert!(!dir.join("timed-out").exists());
    let pid = fs::read_to_string(dir.join("second-pid")).unwrap();
    let alive = Command::new("kill")
        .args(["-0", pid.trim()])
        .output()
        .unwrap();
    assert!(
        !alive.status.success(),
        "the second downloader was not reaped"
    );
}
