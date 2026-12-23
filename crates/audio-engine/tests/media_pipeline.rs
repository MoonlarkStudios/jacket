//! Offline integration tests using real FFmpeg and generated media.
//! Run with: cargo test -p audio-engine --test media_pipeline -- --include-ignored
use audio_engine::{
    export::{hash_file, prepare_audio, AudioPreparation},
    *,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, io::Read, path::Path, process::Command};

fn tools() -> Toolchain {
    let offline_downloader =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/offline-media-tests-must-not-download");
    if let Some(resources) = std::env::var_os("AUDIO_DL_TEST_RESOURCES") {
        let mut tools = Toolchain::discover_with_resources(Path::new(&resources))
            .expect("Provide a complete bundled test runtime");
        tools.yt_dlp = offline_downloader;
        return tools;
    }
    // Every export fixture seeds completed receipts. A downloader must never
    // run in this offline suite; an accidental cache miss fails explicitly.
    Toolchain {
        yt_dlp: offline_downloader,
        ffmpeg: process::find_tool("ffmpeg").expect("Install FFmpeg to run media tests"),
        ffprobe: process::find_tool("ffprobe").expect("Install ffprobe to run media tests"),
        node: None,
    }
}

fn make_audio(tools: &Toolchain, path: &Path, codec: &str) {
    let output = Command::new(&tools.ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=0.25",
            "-c:a",
            codec,
            "-ac",
            "2",
            "-strict",
            "experimental",
            "-threads",
            "1",
        ])
        .arg(path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn physical_tags(path: &Path) -> Value {
    let python = std::env::var_os("AUDIO_DL_TAG_READER_PYTHON").unwrap_or_else(|| "python3".into());
    let output = Command::new(python)
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/inspect_tags.py"))
        .arg(path)
        .output()
        .expect("Python is required for independent physical-tag tests");
    assert!(
        output.status.success(),
        "Install tests/requirements.txt into a venv and set AUDIO_DL_TAG_READER_PYTHON. {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn audio_payloads(tools: &Toolchain, path: &Path) -> Vec<String> {
    let output = Command::new(&tools.ffprobe)
        .args([
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_packets",
            "-show_data_hash",
            "sha256",
            "-show_entries",
            "packet=data_hash",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .unwrap();
    assert!(output.status.success());
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    result["packets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|packet| packet["data_hash"].as_str().unwrap().to_owned())
        .collect()
}

fn decoded_audio_hash(tools: &Toolchain, path: &Path) -> String {
    let output = Command::new(&tools.ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(path)
        .args([
            "-map",
            "0:a:0",
            "-c:a",
            "pcm_s16le",
            "-f",
            "hash",
            "-hash",
            "sha256",
            "-",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn make_cover(tools: &Toolchain, path: &Path) {
    let output = Command::new(&tools.ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=96x64",
            "-frames:v",
            "1",
            "-threads",
            "1",
        ])
        .arg(path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[ignore = "Requires FFmpeg and Python with Mutagen"]
fn physical_tags_and_cover_blocks_follow_each_container_and_keep_audio_payloads() {
    let tools = tools();
    let dir = tempfile::tempdir().unwrap();
    let source_url = "https://www.youtube.com/watch?v=fixture";
    let metadata = Metadata {
        title: "Björk — 東京".into(),
        ..tags()
    };
    for (cover_ext, mime) in [("jpg", "image/jpeg"), ("png", "image/png")] {
        let cover = dir.path().join(format!("cover.{cover_ext}"));
        make_cover(&tools, &cover);
        for (ext, encoder) in [
            ("mp3", "libmp3lame"),
            ("m4a", "aac"),
            ("flac", "flac"),
            ("opus", "libopus"),
            ("ogg", "vorbis"),
        ] {
            let source = dir.path().join(format!("source.{ext}"));
            let output = dir.path().join(format!("output.{ext}"));
            make_audio(&tools, &source, encoder);
            prepare_audio(
                &tools,
                AudioPreparation {
                    source: &source,
                    output: &output,
                    metadata: &metadata,
                    source_url,
                    cover: Some(&cover),
                    format: AudioFormat::Preserve,
                },
                &Cancellation::default(),
            )
            .unwrap();
            let result = physical_tags(&output);
            let tag = &result["tags"];
            match ext {
                "mp3" => {
                    assert_eq!(result["id3Version"], json!([2, 4, 0]));
                    for (key, value) in [
                        ("TIT2", metadata.title.as_str()),
                        ("TPE1", "Artist & Guest"),
                        ("TALB", "An album"),
                        ("TPE2", "Album artist"),
                        ("TRCK", "7"),
                        ("TPOS", "2"),
                        ("TDRC", "2024"),
                    ] {
                        assert_eq!(tag[key][0], value, "{ext}: {key}");
                    }
                    assert_eq!(tag["COMM"].as_array().unwrap().len(), 1);
                    assert_eq!(tag["COMM"][0]["text"][0], source_url);
                    assert!(tag.get("TXXX:comment").is_none());
                }
                "m4a" => {
                    for (key, value) in [
                        ("©nam", metadata.title.as_str()),
                        ("©ART", "Artist & Guest"),
                        ("©alb", "An album"),
                        ("aART", "Album artist"),
                        ("©day", "2024"),
                        ("©cmt", source_url),
                    ] {
                        assert_eq!(tag[key][0], value, "{ext}: {key}");
                    }
                    assert_eq!(tag["trkn"], json!([[7, 0]]));
                    assert_eq!(tag["disk"], json!([[2, 0]]));
                }
                _ => {
                    for (key, value) in [
                        ("TITLE", metadata.title.as_str()),
                        ("ARTIST", "Artist & Guest"),
                        ("ALBUM", "An album"),
                        ("ALBUMARTIST", "Album artist"),
                        ("TRACKNUMBER", "7"),
                        ("DISCNUMBER", "2"),
                        ("DATE", "2024"),
                        ("COMMENT", source_url),
                    ] {
                        assert_eq!(tag[key][0], value, "{ext}: {key}");
                    }
                    assert!(tag.get("DESCRIPTION").is_none());
                }
            }
            assert_eq!(result["pictures"].as_array().unwrap().len(), 1, "{ext}");
            assert_eq!(result["pictures"][0]["type"], 3, "{ext}: front cover");
            assert_eq!(result["pictures"][0]["mime"], mime, "{ext}: {cover_ext}");
            assert_eq!(
                result["pictures"][0]["bytes"],
                fs::metadata(&cover).unwrap().len(),
                "{ext}: {cover_ext} cover size"
            );
            assert_eq!(
                result["pictures"][0]["sha256"],
                hash_file(&cover).unwrap(),
                "{ext}: {cover_ext} cover bytes changed"
            );
            assert_eq!(
                audio_payloads(&tools, &source),
                audio_payloads(&tools, &output),
                "Tagging changed encoded audio in {ext}"
            );
            assert_eq!(
                decoded_audio_hash(&tools, &source),
                decoded_audio_hash(&tools, &output),
                "Tagging changed decoded samples in {ext}"
            );
        }
    }
}

#[test]
#[ignore = "Requires FFmpeg and Python with Mutagen"]
fn clearing_music_tags_and_artwork_does_not_resurrect_source_metadata() {
    let tools = tools();
    let dir = tempfile::tempdir().unwrap();
    let cover = dir.path().join("cover.jpg");
    make_cover(&tools, &cover);
    let metadata = Metadata {
        title: "Only title".into(),
        ..Metadata::default()
    };
    let source_url = "https://www.youtube.com/watch?v=new-source";
    for (ext, encoder) in [
        ("mp3", "libmp3lame"),
        ("m4a", "aac"),
        ("flac", "flac"),
        ("opus", "libopus"),
        ("ogg", "vorbis"),
    ] {
        let raw = dir.path().join(format!("raw.{ext}"));
        let source = dir.path().join(format!("source.{ext}"));
        let output = dir.path().join(format!("output.{ext}"));
        make_audio(&tools, &raw, encoder);
        prepare_audio(
            &tools,
            AudioPreparation {
                source: &raw,
                output: &source,
                metadata: &tags(),
                source_url: "https://www.youtube.com/watch?v=old-source",
                cover: Some(&cover),
                format: AudioFormat::Preserve,
            },
            &Cancellation::default(),
        )
        .unwrap();
        prepare_audio(
            &tools,
            AudioPreparation {
                source: &source,
                output: &output,
                metadata: &metadata,
                source_url,
                cover: None,
                format: AudioFormat::Preserve,
            },
            &Cancellation::default(),
        )
        .unwrap();
        let result = physical_tags(&output);
        let tag = &result["tags"];
        let absent: &[&str] = match ext {
            "mp3" => &[
                "TPE1",
                "TALB",
                "TPE2",
                "TRCK",
                "TPOS",
                "TDRC",
                "TXXX:comment",
            ],
            "m4a" => &["©ART", "©alb", "aART", "trkn", "disk", "©day"],
            _ => &[
                "ARTIST",
                "ALBUM",
                "ALBUMARTIST",
                "TRACKNUMBER",
                "DISCNUMBER",
                "DATE",
                "DESCRIPTION",
            ],
        };
        for key in absent {
            assert!(tag.get(*key).is_none(), "{ext} retained {key}: {tag}");
        }
        let comment = match ext {
            "mp3" => &tag["COMM"][0]["text"][0],
            "m4a" => &tag["©cmt"][0],
            _ => &tag["COMMENT"][0],
        };
        assert_eq!(comment, source_url);
        assert!(
            result["pictures"].as_array().unwrap().is_empty(),
            "{ext} retained old artwork"
        );
        assert_eq!(
            audio_payloads(&tools, &source),
            audio_payloads(&tools, &output)
        );
    }
}

#[test]
#[cfg(unix)]
#[ignore = "Requires FFmpeg"]
fn cached_export_probes_the_source_and_finished_file_once_each() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    let mut tools = tools();
    let dir = tempfile::tempdir().unwrap();
    let workdir = dir.path();
    let (mut plan, source, _) = audio_file_fixture(&tools, workdir, "m4a", "aac");
    plan.format = AudioFormat::Compatible;
    symlink(&tools.ffprobe, workdir.join("real-ffprobe")).unwrap();
    tools.ffprobe = workdir.join("counting-ffprobe");
    fs::write(
        &tools.ffprobe,
        r#"#!/bin/sh
set -eu
for file do :; done
printf '%s\n' "$file" >> "${0%/*}/probes"
exec "${0%/*}/real-ffprobe" "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&tools.ffprobe, fs::Permissions::from_mode(0o700)).unwrap();

    let output = workdir.join("Library song");
    export_collection(
        &tools,
        &plan,
        &output,
        workdir,
        &Cancellation::default(),
        |_| {},
    )
    .unwrap();
    assert!(output.with_extension("m4a").is_file());
    let probes = fs::read_to_string(workdir.join("probes")).unwrap();
    let paths: Vec<_> = probes.lines().map(Path::new).collect();
    assert_eq!(paths.len(), 2, "Unexpected probes: {probes}");
    assert_eq!(paths[0], source);
    assert_eq!(paths[1].parent(), Some(workdir.join("bundle").as_path()));
}

#[test]
#[ignore = "Requires FFmpeg and Python with Mutagen"]
fn wav_export_warns_and_manifest_separates_requested_and_embedded_fields() {
    let tools = tools();
    let dir = tempfile::tempdir().unwrap();
    let url = "https://www.youtube.com/watch?v=fixture";
    let source_dir = dir
        .path()
        .join("sources")
        .join(hex::encode(Sha256::digest(url.as_bytes())));
    fs::create_dir_all(&source_dir).unwrap();
    let source = source_dir.join("source.wav");
    make_audio(&tools, &source, "pcm_s16le");
    fs::write(
        source_dir.join("receipt.json"),
        serde_json::to_vec(&source).unwrap(),
    )
    .unwrap();
    let metadata = tags();
    let track = Track {
        id: "fixture".into(),
        source_url: url.into(),
        uploader: "Channel".into(),
        duration: Some(0.25),
        artwork_url: None,
        source_metadata: metadata.clone(),
        metadata,
    };
    let plan = ExportPlan {
        title: "WAV review".into(),
        source_url: url.into(),
        mode: CollectionMode::Album,
        format: AudioFormat::Preserve,
        artwork_mode: ArtworkMode::None,
        shared_artwork_url: None,
        shared_artwork_asset: None,
        shared_artwork_path: None,
        output_kind: OutputKind::Zip,
        auth: AuthOptions::default(),
        tracks: vec![track],
    };
    let output = dir.path().join("output.zip");
    let result = export_archive(
        &tools,
        &plan,
        &output,
        dir.path(),
        &Cancellation::default(),
        |_| {},
    )
    .unwrap();
    assert_eq!(result.warnings.len(), 1);
    assert!(result.warnings[0].contains("album artist and disc number"));
    let tags = physical_tags(&dir.path().join("bundle/07 - Björk _ Live.wav"));
    for (key, value) in [
        ("INAM", "Björk / Live"),
        ("IART", "Artist & Guest"),
        ("IPRD", "An album"),
        ("IPRT", "7"),
        ("ICRD", "2024"),
        ("ICMT", url),
    ] {
        assert_eq!(tags["tags"][key][0], value);
    }
    let manifest: Value =
        serde_json::from_slice(&fs::read(dir.path().join("bundle/manifest.json")).unwrap())
            .unwrap();
    assert_eq!(
        manifest["tracks"][0]["metadata"]["albumArtist"],
        "Album artist"
    );
    assert_eq!(manifest["tracks"][0]["metadata"]["discNumber"], 2);
    assert_eq!(manifest["tracks"][0]["embeddedMetadata"]["albumArtist"], "");
    assert_eq!(
        manifest["tracks"][0]["embeddedMetadata"]["discNumber"],
        Value::Null
    );
    assert_eq!(manifest["tracks"][0]["embeddedArtwork"], false);
    assert_eq!(manifest["warnings"], json!(result.warnings));
}

fn probe(tools: &Toolchain, path: &Path) -> Value {
    let output = Command::new(&tools.ffprobe)
        .args([
            "-v",
            "error",
            "-show_format",
            "-show_streams",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .unwrap();
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).unwrap()
}

fn tags() -> Metadata {
    Metadata {
        title: "Björk / Live".into(),
        artist: "Artist & Guest".into(),
        album: "An album".into(),
        album_artist: "Album artist".into(),
        track_number: Some(7),
        disc_number: Some(2),
        release_year: Some(2024),
    }
}

#[test]
#[ignore = "Requires locally installed FFmpeg"]
fn compatible_output_preserves_aac_and_embeds_cover_and_real_tags() {
    let tools = tools();
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.m4a");
    make_audio(&tools, &source, "aac");
    let cover = dir.path().join("cover.jpg");
    let generated = Command::new(&tools.ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=green:s=32x32",
            "-frames:v",
            "1",
            "-threads",
            "1",
        ])
        .arg(&cover)
        .output()
        .unwrap();
    assert!(
        generated.status.success(),
        "{}",
        String::from_utf8_lossy(&generated.stderr)
    );
    for (format, filename, expected) in [
        (AudioFormat::Compatible, "result.m4a", "aac"),
        (AudioFormat::Mp3, "result.mp3", "mp3"),
    ] {
        let output = dir.path().join(filename);
        let output_codec = prepare_audio(
            &tools,
            AudioPreparation {
                source: &source,
                output: &output,
                metadata: &tags(),
                source_url: "https://www.youtube.com/watch?v=fixture",
                cover: Some(&cover),
                format,
            },
            &Cancellation::default(),
        )
        .unwrap();
        assert_eq!(output_codec, expected);
        let result = probe(&tools, &output);
        let metadata = &result["format"]["tags"];
        assert_eq!(metadata["title"], "Björk / Live");
        assert_eq!(metadata["artist"], "Artist & Guest");
        assert_eq!(metadata["album_artist"], "Album artist");
        assert_eq!(metadata["track"], "7");
        assert_eq!(metadata["disc"], "2");
        assert_eq!(metadata["date"], "2024");
        assert!(result["streams"]
            .as_array()
            .unwrap()
            .iter()
            .any(|stream| stream["disposition"]["attached_pic"] == 1));
    }
}

#[test]
#[ignore = "Requires locally installed FFmpeg"]
fn preserve_output_keeps_opus_and_does_not_invent_music_tags() {
    let tools = tools();
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.opus");
    make_audio(&tools, &source, "libopus");
    let output = dir.path().join("output.opus");
    prepare_audio(
        &tools,
        AudioPreparation {
            source: &source,
            output: &output,
            metadata: &Metadata {
                title: "Live set".into(),
                ..Metadata::default()
            },
            source_url: "https://www.youtube.com/watch?v=fixture",
            cover: None,
            format: AudioFormat::Preserve,
        },
        &Cancellation::default(),
    )
    .unwrap();
    let result = probe(&tools, &output);
    assert_eq!(result["streams"][0]["codec_name"], "opus");
    let metadata = result["streams"][0]["tags"].as_object().unwrap();
    assert!(!metadata.keys().any(
        |key| ["ARTIST", "ALBUM", "TRACKNUMBER", "DATE"].contains(&key.to_uppercase().as_str())
    ));
}

#[test]
#[ignore = "Requires locally installed FFmpeg"]
fn archive_reuses_sources_preserves_repeats_and_records_original_metadata() {
    let tools = tools();
    let dir = tempfile::tempdir().unwrap();
    let url = "https://www.youtube.com/watch?v=fixture";
    // Seed the same receipt used after a successful download. No network or
    // browser access occurs; this exercises the engine's actual retry path.
    let source_dir = dir
        .path()
        .join("sources")
        .join(hex::encode(Sha256::digest(url.as_bytes())));
    fs::create_dir_all(&source_dir).unwrap();
    let source = source_dir.join("source.m4a");
    make_audio(&tools, &source, "aac");
    fs::write(
        source_dir.join("receipt.json"),
        serde_json::to_vec(&source).unwrap(),
    )
    .unwrap();
    let artwork_url = "https://i.ytimg.com/vi/fixture/album.jpg";
    let images = dir.path().join("images");
    fs::create_dir(&images).unwrap();
    let key = hex::encode(Sha256::digest(artwork_url.as_bytes()));
    let cover = images.join(format!("{key}.jpg"));
    make_cover(&tools, &cover);
    let track = Track {
        id: "fixture".into(),
        source_url: url.into(),
        uploader: "A channel".into(),
        duration: Some(0.25),
        artwork_url: Some(artwork_url.into()),
        source_metadata: Metadata {
            title: "Original title".into(),
            ..Metadata::default()
        },
        metadata: tags(),
    };
    let plan = ExportPlan {
        title: "../My album".into(),
        source_url: "https://www.youtube.com/playlist?list=fixture".into(),
        mode: CollectionMode::Album,
        format: AudioFormat::Compatible,
        artwork_mode: ArtworkMode::PerTrack,
        shared_artwork_url: None,
        shared_artwork_asset: None,
        shared_artwork_path: None,
        output_kind: OutputKind::Zip,
        auth: AuthOptions::default(),
        tracks: vec![track.clone(), track],
    };
    let output = dir.path().join("result.zip");
    let mut events = Vec::new();
    let result = export_archive(
        &tools,
        &plan,
        &output,
        dir.path(),
        &Cancellation::default(),
        |event| events.push(event),
    )
    .unwrap();
    assert_eq!(result.track_count, 2);
    assert_eq!(events.last().unwrap().stage, "packaging");
    let mut zip = zip::ZipArchive::new(fs::File::open(&output).unwrap()).unwrap();
    assert_eq!(zip.len(), 6);
    let mut contents = String::new();
    zip.by_name(".._My album/manifest.json")
        .unwrap()
        .read_to_string(&mut contents)
        .unwrap();
    let manifest: Value = serde_json::from_str(&contents).unwrap();
    assert_eq!(manifest["schemaVersion"], 1);
    for (index, path) in ["artwork/01.jpg", "artwork/02.jpg"].iter().enumerate() {
        assert_eq!(manifest["tracks"][index]["artworkPath"], *path);
        let mut bytes = Vec::new();
        zip.by_name(&format!(".._My album/{path}"))
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        assert_eq!(bytes, fs::read(&cover).unwrap());
    }
    assert_eq!(
        manifest["tracks"][0]["relativePath"],
        "07 - Björk _ Live.m4a"
    );
    assert_eq!(
        manifest["tracks"][1]["relativePath"],
        "07 - Björk _ Live (2).m4a"
    );
    assert_eq!(
        manifest["tracks"][0]["sourceMetadata"]["title"],
        "Original title"
    );
    assert_eq!(manifest["tracks"][0]["metadata"]["trackNumber"], 7);
    assert_eq!(
        manifest["tracks"][0]["sha256"],
        json!(hash_file(&dir.path().join("bundle/07 - Björk _ Live.m4a")).unwrap())
    );
    contents.clear();
    zip.by_name(".._My album/playlist.m3u")
        .unwrap()
        .read_to_string(&mut contents)
        .unwrap();
    assert!(contents.contains("07 - Björk _ Live (2).m4a"));
}

#[test]
#[ignore = "Requires FFmpeg and Python with Mutagen"]
fn standalone_song_folder_matches_preview_and_keeps_original_music_tags() {
    let tools = tools();
    let dir = tempfile::tempdir().unwrap();
    let url = "https://music.youtube.com/watch?v=fixture&list=OLAK5uy_fixture";
    let source_dir = dir
        .path()
        .join("sources")
        .join(hex::encode(Sha256::digest(url.as_bytes())));
    fs::create_dir_all(&source_dir).unwrap();
    let source = source_dir.join("source.mp3");
    make_audio(&tools, &source, "libmp3lame");
    fs::write(
        source_dir.join("receipt.json"),
        serde_json::to_vec(&source).unwrap(),
    )
    .unwrap();
    let original = tags();
    let mut reviewed = original.clone();
    reviewed.track_number = None;
    reviewed.disc_number = None;
    let plan = ExportPlan {
        title: reviewed.title.clone(),
        source_url: url.into(),
        mode: CollectionMode::Collection,
        format: AudioFormat::Mp3,
        artwork_mode: ArtworkMode::None,
        shared_artwork_url: None,
        shared_artwork_asset: None,
        shared_artwork_path: None,
        output_kind: OutputKind::Folder,
        auth: AuthOptions::default(),
        tracks: vec![Track {
            id: "fixture".into(),
            source_url: url.into(),
            uploader: String::new(),
            duration: Some(0.25),
            artwork_url: None,
            source_metadata: original,
            metadata: reviewed,
        }],
    };
    let preview = preview_export(&plan).unwrap();
    let destination = dir.path().join("Song");
    let result = export_collection(
        &tools,
        &plan,
        &destination,
        dir.path(),
        &Cancellation::default(),
        |_| {},
    )
    .unwrap();
    assert_eq!(result.track_count, 1);
    let filename = "Artist & Guest - Björk _ Live.mp3";
    assert_eq!(preview.tracks[0].relative_path, filename);
    assert!(destination.join(filename).is_file());
    let physical = physical_tags(&destination.join(filename));
    assert_eq!(physical["tags"]["TALB"][0], "An album");
    assert!(physical["tags"].get("TRCK").is_none());
    assert!(physical["tags"].get("TPOS").is_none());
    assert_eq!(physical["tags"]["COMM"][0]["text"][0], url);
    assert_eq!(
        audio_payloads(&tools, &source),
        audio_payloads(&tools, &destination.join(filename))
    );
    let manifest: Value =
        serde_json::from_slice(&fs::read(destination.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["sourceUrl"], url);
    assert_eq!(manifest["tracks"][0]["sourceMetadata"]["trackNumber"], 7);
    assert!(manifest["tracks"][0]["metadata"]["trackNumber"].is_null());
    assert_eq!(manifest["tracks"][0]["relativePath"], filename);
    assert!(fs::read_to_string(destination.join("playlist.m3u"))
        .unwrap()
        .contains(filename));
}

#[test]
#[ignore = "Requires FFmpeg and Python with Mutagen"]
fn single_audio_files_embed_tags_and_cover_without_sidecars_or_source_changes() {
    let tools = tools();
    let dir = tempfile::tempdir().unwrap();
    for (extension, encoder, format) in [
        ("mp3", "libmp3lame", AudioFormat::Mp3),
        ("m4a", "aac", AudioFormat::Compatible),
    ] {
        let workdir = dir.path().join(extension);
        let (mut plan, source, cover) = audio_file_fixture(&tools, &workdir, extension, encoder);
        plan.format = format;
        let source_hash = hash_file(&source).unwrap();
        let receipt = source.parent().unwrap().join("receipt.json");
        let receipt_bytes = fs::read(&receipt).unwrap();
        let destination = workdir.join("output");
        fs::create_dir(&destination).unwrap();
        let output_stem = destination.join("Dr. Song");
        let preview = preview_export(&plan).unwrap();
        assert_eq!(preview.files.len(), 1);
        assert!(preview.tracks[0].artwork_path.is_none());
        assert_eq!(preview.tracks[0].extension_provisional, extension == "m4a");
        let result = export_collection(
            &tools,
            &plan,
            &output_stem,
            &workdir,
            &Cancellation::default(),
            |_| {},
        )
        .unwrap();
        let actual = destination.join(format!("Dr. Song.{extension}"));
        assert_eq!(result.output_kind, OutputKind::File);
        assert_eq!(result.output_path, actual.to_string_lossy());
        assert_eq!(result.track_count, 1);
        assert!(result.playlist_path.is_none());
        assert!(result.warnings.is_empty());
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
        let physical = physical_tags(&actual);
        for (key, expected) in if extension == "mp3" {
            [
                ("TIT2", "Björk / Live"),
                ("TPE1", "Artist & Guest"),
                ("TALB", "An album"),
            ]
        } else {
            [
                ("©nam", "Björk / Live"),
                ("©ART", "Artist & Guest"),
                ("©alb", "An album"),
            ]
        } {
            assert_eq!(physical["tags"][key][0], expected);
        }
        assert_eq!(physical["pictures"].as_array().unwrap().len(), 1);
        assert_eq!(
            physical["pictures"][0]["sha256"],
            hash_file(&cover).unwrap()
        );
        assert_eq!(
            audio_payloads(&tools, &source),
            audio_payloads(&tools, &actual)
        );
        let original_output = fs::read(&actual).unwrap();
        let cancelled = Cancellation::default();
        let result =
            export_collection(&tools, &plan, &output_stem, &workdir, &cancelled, |event| {
                if event.stage == "packaging" {
                    cancelled.cancel();
                }
            });
        assert!(matches!(result, Err(EngineError::Cancelled)));
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
        assert_eq!(fs::read(&actual).unwrap(), original_output);
        assert_eq!(hash_file(&source).unwrap(), source_hash);
        assert_eq!(fs::read(&receipt).unwrap(), receipt_bytes);

        // Missing artwork stays nonfatal, and a retry must not overwrite the
        // complete file or reuse an earlier cover from preparation.
        plan.shared_artwork_path = Some(workdir.join("missing-cover.jpg"));
        let retry = export_collection(
            &tools,
            &plan,
            &output_stem,
            &workdir,
            &Cancellation::default(),
            |_| {},
        )
        .unwrap();
        let numbered = destination.join(format!("Dr. Song (2).{extension}"));
        assert_eq!(retry.output_path, numbered.to_string_lossy());
        assert!(retry
            .warnings
            .iter()
            .any(|warning| warning.contains("Artwork unavailable")));
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 2);
        assert_eq!(fs::read(&actual).unwrap(), original_output);
        assert!(physical_tags(&numbered)["pictures"]
            .as_array()
            .unwrap()
            .is_empty());
        assert_eq!(hash_file(&source).unwrap(), source_hash);
        assert_eq!(fs::read(&receipt).unwrap(), receipt_bytes);
    }
}

#[test]
#[ignore = "Requires locally installed FFmpeg"]
fn organized_audio_creates_directories_at_publication_and_keeps_existing_files() {
    let tools = tools();
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap().join("Music");
    fs::create_dir(&root).unwrap();
    let workdir = fixture.path().join("work");
    let (mut plan, _, _) = audio_file_fixture(&tools, &workdir, "m4a", "aac");
    plan.format = AudioFormat::Compatible;
    let album = root.join("Artist/Album");
    let output = OrganizedOutput::new(root.clone(), album.join("Dr. Song")).unwrap();

    let cancel = Cancellation::default();
    let cancelled = export_organized_file(&tools, &plan, &output, &workdir, &cancel, |event| {
        if event.stage == "packaging" {
            cancel.cancel();
        }
    });
    assert!(matches!(cancelled, Err(EngineError::Cancelled)));
    assert!(fs::read_dir(&root).unwrap().next().is_none());

    let original = export_organized_file(
        &tools,
        &plan,
        &output,
        &workdir,
        &Cancellation::default(),
        |_| {},
    )
    .unwrap();
    let original_path = album.join("Dr. Song.m4a");
    assert_eq!(Path::new(&original.output_path), original_path);
    let original_data = fs::read(&original_path).unwrap();
    let second = export_organized_file(
        &tools,
        &plan,
        &output,
        &workdir,
        &Cancellation::default(),
        |_| {},
    )
    .unwrap();
    assert_eq!(
        Path::new(&second.output_path),
        album.join("Dr. Song (2).m4a")
    );
    assert_eq!(fs::read(&original_path).unwrap(), original_data);
    assert_eq!(fs::read_dir(&album).unwrap().count(), 2);
}

fn partial_album(tools: &Toolchain, root: &Path) -> (ExportPlan, OrganizedOutput) {
    let album = root.join("Album Artist/Compilation");
    let song_work = root.join("song-work");
    let (mut plan, source, _) = audio_file_fixture(tools, &song_work, "m4a", "aac");
    plan.format = AudioFormat::Compatible;
    let song = OrganizedOutput::new(root.to_owned(), album.join("Dr. Song")).unwrap();
    let cancel = Cancellation::default();
    let result = export_organized_file(tools, &plan, &song, &song_work, &cancel, |_| {}).unwrap();
    let saved = album.join("01 - Dr. Song.m4a");
    fs::rename(result.output_path, &saved).unwrap();
    let cover = album.join("cover.jpg");
    fs::write(&cover, b"keep this cover").unwrap();
    let collision = album.join("Second song.mp3");
    fs::write(&collision, b"keep this recording").unwrap();

    let workdir = root.join("album-work");
    let mut missing = plan.tracks[0].clone();
    missing.id = "second-song".into();
    missing.source_url = "https://www.youtube.com/watch?v=second-song".into();
    missing.metadata.title = "Second song".into();
    let source_dir = workdir
        .join("sources")
        .join(hex::encode(Sha256::digest(missing.source_url.as_bytes())));
    fs::create_dir_all(&source_dir).unwrap();
    let receipt_source = source_dir.join("source.m4a");
    fs::copy(source, &receipt_source).unwrap();
    fs::write(
        source_dir.join("receipt.json"),
        serde_json::to_vec(&receipt_source).unwrap(),
    )
    .unwrap();
    plan.tracks[0].source_url = "https://music.youtube.com/watch?v=fixture".into();
    plan.tracks.push(missing);
    plan.output_kind = OutputKind::Folder;
    plan.format = AudioFormat::Mp3;
    let output = OrganizedOutput::album(
        root.to_owned(),
        album.clone(),
        vec!["Dr. Song".into(), "Second song".into()],
    )
    .unwrap();
    let preview = preview_album_output(&plan, &output).unwrap();
    assert_eq!(preview.tracks[0].state, AlbumTrackState::Keep);
    assert_eq!(preview.tracks[0].name, "01 - Dr. Song.m4a");
    assert_eq!(preview.tracks[1].state, AlbumTrackState::AddCopy);
    assert_eq!(preview.tracks[1].name, "Second song (2).mp3");
    assert_eq!(fs::read_dir(&album).unwrap().count(), 3);
    (plan, output)
}

#[test]
#[ignore = "Requires locally installed FFmpeg"]
fn replacement_during_an_earlier_download_cannot_become_the_kept_recording() {
    let tools = tools();
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let (mut plan, output) = partial_album(&tools, &root);
    let album = output.path();
    let workdir = root.join("album-work");
    let saved = album.join("01 - Dr. Song.m4a");
    let cancel = Cancellation::default();
    plan.tracks.swap(0, 1);
    let reversed = OrganizedOutput::album(
        root.clone(),
        album.to_owned(),
        vec!["Second song".into(), "Dr. Song".into()],
    )
    .unwrap();
    let raced = export_organized_album(&tools, &plan, &reversed, &workdir, &cancel, |event| {
        if event.stage == "downloading" {
            fs::write(&saved, b"unrelated recording").unwrap();
        }
    });
    assert!(matches!(raced, Err(EngineError::Invalid(_))));
    assert_eq!(fs::read(&saved).unwrap(), b"unrelated recording");
    assert!(!album.join("playlist.m3u").exists());
    assert!(!album.join("manifest.json").exists());
}

#[test]
#[ignore = "Requires locally installed FFmpeg"]
fn moved_or_replaced_recordings_stop_publication_until_restored() {
    for replace in [false, true] {
        let tools = tools();
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let (plan, output) = partial_album(&tools, &root);
        let album = output.path();
        let workdir = root.join("album-work");
        let saved = album.join("01 - Dr. Song.m4a");
        let original = fs::read(&saved).unwrap();
        let cancel = Cancellation::default();
        let moved = root.join("moved.m4a");
        let replacement = vec![0; original.len()];
        let raced = export_organized_album(&tools, &plan, &output, &workdir, &cancel, |event| {
            if event.stage == "packaging" {
                fs::rename(&saved, &moved).unwrap();
                if replace {
                    fs::write(&saved, &replacement).unwrap();
                }
            }
        });
        assert!(matches!(raced, Err(EngineError::Invalid(_))));
        assert!(!album.join("playlist.m3u").exists());
        assert!(!album.join("manifest.json").exists());
        assert!(workdir.join("album-publication").is_file());
        assert_eq!(fs::read(&moved).unwrap(), original);
        if replace {
            assert_eq!(fs::read(&saved).unwrap(), replacement);
            fs::remove_file(&saved).unwrap();
        }
        fs::rename(moved, &saved).unwrap();
        resume_organized_album(&tools, &plan, &output, &workdir, &cancel, |event| {
            assert_eq!(event.stage, "packaging");
        })
        .unwrap();
        assert_eq!(fs::read(&saved).unwrap(), original);
        assert!(album.join("Second song (2).mp3").is_file());
        assert!(album.join("playlist.m3u").is_file());
        assert!(album.join("manifest.json").is_file());
    }
}

#[test]
#[ignore = "Requires locally installed FFmpeg"]
fn organized_album_fills_the_songs_folder_and_can_be_saved_again_without_downloads() {
    let tools = tools();
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let (plan, output) = partial_album(&tools, &root);
    let album = output.path();
    let workdir = root.join("album-work");
    let saved = album.join("01 - Dr. Song.m4a");
    let original = fs::read(&saved).unwrap();
    let cover = album.join("cover.jpg");
    let collision = album.join("Second song.mp3");
    let cancel = Cancellation::default();

    // Simulate another writer claiming the previewed name during preparation.
    // The save must preserve that file, and a retry should choose the next name.
    let occupied_after_scan = album.join("Second song (2).mp3");
    let raced = export_organized_album(&tools, &plan, &output, &workdir, &cancel, |event| {
        if event.stage == "packaging" {
            fs::write(&occupied_after_scan, b"file added while exporting").unwrap();
        }
    });
    assert!(raced.is_err());
    assert!(!album.join("playlist.m3u").exists());
    fs::write(workdir.join("bundle/manifest.json"), b"{interrupted").unwrap();
    let result = export_organized_album(&tools, &plan, &output, &workdir, &cancel, |_| {}).unwrap();
    assert_eq!(Path::new(&result.output_path), album);
    let summary = result.album_save.unwrap();
    assert_eq!((summary.added, summary.kept), (1, 1));
    let playlist = fs::read_to_string(album.join("playlist.m3u")).unwrap();
    assert!(
        playlist.contains("\n01 - Dr. Song.m4a\n") && playlist.contains("\nSecond song (3).mp3\n")
    );
    assert_eq!(fs::read(&saved).unwrap(), original);
    assert_eq!(fs::read(&collision).unwrap(), b"keep this recording");
    assert_eq!(
        fs::read(&occupied_after_scan).unwrap(),
        b"file added while exporting"
    );
    assert_eq!(fs::read(&cover).unwrap(), b"keep this cover");
    assert!(album.join("Second song (3).mp3").is_file());

    let repeat = preview_album_output(&plan, &output).unwrap();
    assert_eq!(repeat.kept(), 2);
    let retry_work = root.join("no-download-cache");
    let summary = export_organized_album(&tools, &plan, &output, &retry_work, &cancel, |_| {})
        .unwrap()
        .album_save
        .unwrap();
    assert_eq!((summary.added, summary.kept), (0, 2));
    assert!(!retry_work.exists());
    assert_eq!(
        fs::read_to_string(album.join("playlist.m3u")).unwrap(),
        playlist
    );
}

#[test]
#[ignore = "Requires locally installed FFmpeg"]
fn interrupted_album_restores_the_staged_sidecars_after_all_audio_was_published() {
    assert_interrupted_album_restores_sidecars(ResumeCase::Unchanged);
}

#[test]
#[ignore = "Requires locally installed FFmpeg"]
fn explicitly_resuming_an_older_album_job_restores_its_staged_sidecars() {
    assert_interrupted_album_restores_sidecars(ResumeCase::Unmarked);
}

#[test]
#[ignore = "Requires locally installed FFmpeg"]
fn changing_access_restores_the_staged_sidecars_without_rewriting_audio() {
    assert_interrupted_album_restores_sidecars(ResumeCase::ChangedAccess);
}

#[test]
#[ignore = "Requires locally installed FFmpeg"]
fn resumed_publication_rechecks_audio_before_publishing_sidecars() {
    assert_interrupted_album_restores_sidecars(ResumeCase::Moved);
}

enum ResumeCase {
    Unchanged,
    Unmarked,
    ChangedAccess,
    Moved,
}

fn assert_interrupted_album_restores_sidecars(case: ResumeCase) {
    let tools = tools();
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let workdir = root.join("work");
    let (mut plan, _, cover) = audio_file_fixture(&tools, &workdir, "m4a", "aac");
    let artwork_url = "https://i.ytimg.com/vi/fixture/album.jpg";
    plan.mode = CollectionMode::Album;
    plan.format = AudioFormat::Compatible;
    plan.output_kind = OutputKind::Folder;
    plan.artwork_mode = ArtworkMode::PerTrack;
    plan.tracks[0].artwork_url = Some(artwork_url.into());
    let images = workdir.join("images");
    fs::create_dir(&images).unwrap();
    fs::copy(
        &cover,
        images.join(format!(
            "{}.jpg",
            hex::encode(Sha256::digest(artwork_url.as_bytes()))
        )),
    )
    .unwrap();

    let album = root.join("Album");
    let stems = vec!["Dr. Song".into()];
    let output = OrganizedOutput::album(root.clone(), album.clone(), stems.clone()).unwrap();
    fs::create_dir(&album).unwrap();
    let blocker = album.join("artwork");
    fs::write(&blocker, b"existing file").unwrap();
    let cancel = Cancellation::default();
    assert!(export_organized_album(&tools, &plan, &output, &workdir, &cancel, |_| {}).is_err());
    let audio = album.join("Dr. Song.m4a");
    let saved = fs::read(&audio).unwrap();
    assert_eq!(fs::read(&blocker).unwrap(), b"existing file");
    assert!(!album.join("playlist.m3u").exists());
    assert!(!album.join("manifest.json").exists());

    // The interrupted publication cannot be replayed into a different album.
    let other = root.join("Other album");
    fs::create_dir(&other).unwrap();
    fs::copy(&audio, other.join("Dr. Song.m4a")).unwrap();
    let other_output = OrganizedOutput::album(root.clone(), other.clone(), stems).unwrap();
    let result =
        export_organized_album(&tools, &plan, &other_output, &workdir, &cancel, |_| {}).unwrap();
    assert!(result.playlist_path.is_none());
    assert!(!other.join("manifest.json").exists());
    let marker = workdir.join("album-publication");
    let original_marker = fs::read(&marker).unwrap();
    assert!(
        resume_organized_album(&tools, &plan, &other_output, &workdir, &cancel, |_| {}).is_err()
    );
    assert_eq!(fs::read(&marker).unwrap(), original_marker);
    assert!(!other.join("manifest.json").exists());

    fs::remove_file(&blocker).unwrap();
    if matches!(case, ResumeCase::Unmarked) {
        fs::remove_file(workdir.join("album-publication")).unwrap();
        // An ordinary save never guesses that an unbound cache is a legacy job.
        export_organized_album(&tools, &plan, &output, &workdir, &cancel, |_| {}).unwrap();
        assert!(!album.join("manifest.json").exists());
        assert!(!album.join("playlist.m3u").exists());
    }
    let mut edited = plan.clone();
    edited.tracks[0].metadata.artist = "Different artist".into();
    assert!(resume_organized_album(&tools, &edited, &output, &workdir, &cancel, |_| {}).is_err());
    assert!(!album.join("manifest.json").exists());
    let interrupted = Cancellation::default();
    let result = resume_organized_album(&tools, &plan, &output, &workdir, &interrupted, |_| {
        interrupted.cancel();
    });
    assert!(matches!(result, Err(EngineError::Cancelled)));
    assert!(workdir.join("album-publication").is_file());
    assert!(!album.join("manifest.json").exists());
    assert!(!album.join("playlist.m3u").exists());

    match case {
        ResumeCase::ChangedAccess => {
            plan.auth.browser = Some(Browser::Firefox);
            plan.auth.browser_profile = Some("fictional".into());
        }
        ResumeCase::Moved => {
            let moved = root.join("moved.m4a");
            let raced = resume_organized_album(&tools, &plan, &output, &workdir, &cancel, |_| {
                fs::rename(&audio, &moved).unwrap();
            });
            assert!(matches!(raced, Err(EngineError::Invalid(_))));
            assert!(!album.join("artwork/01.jpg").exists());
            assert!(!album.join("manifest.json").exists());
            assert!(!album.join("playlist.m3u").exists());
            assert!(workdir.join("album-publication").is_file());
            fs::rename(moved, &audio).unwrap();
        }
        ResumeCase::Unchanged | ResumeCase::Unmarked => {}
    }
    let result = resume_organized_album(&tools, &plan, &output, &workdir, &cancel, |event| {
        assert_eq!(
            event.stage, "packaging",
            "Staged audio needs no preparation"
        );
    })
    .unwrap();
    let summary = result.album_save.unwrap();
    assert_eq!((summary.added, summary.kept), (0, 1));
    assert_eq!(fs::read(&audio).unwrap(), saved);
    assert!(!workdir.join("album-publication").exists());
    assert_eq!(
        fs::read(album.join("artwork/01.jpg")).unwrap(),
        fs::read(cover).unwrap()
    );
    let playlist = album.join("playlist.m3u");
    assert_eq!(
        Path::new(result.playlist_path.as_deref().unwrap()),
        playlist
    );
    assert!(fs::read_to_string(playlist)
        .unwrap()
        .contains("\nDr. Song.m4a\n"));
    let manifest = fs::read(album.join("manifest.json")).unwrap();
    assert_eq!(
        manifest,
        fs::read(workdir.join("bundle/manifest.json")).unwrap()
    );
    let manifest: Value = serde_json::from_slice(&manifest).unwrap();
    assert_eq!(manifest["tracks"][0]["embeddedArtwork"], true);
    assert_eq!(manifest["tracks"][0]["sha256"], hash_file(&audio).unwrap());
}

#[test]
#[ignore = "Requires FFmpeg and Python with Mutagen"]
fn preserved_wav_file_warns_about_unembedded_artwork_and_tags_without_sidecars() {
    let tools = tools();
    let dir = tempfile::tempdir().unwrap();
    let (mut plan, source, _) = audio_file_fixture(&tools, dir.path(), "wav", "pcm_s16le");
    plan.format = AudioFormat::Preserve;
    let destination = dir.path().join("output");
    fs::create_dir(&destination).unwrap();
    let result = export_collection(
        &tools,
        &plan,
        &destination.join("Dr. Song"),
        dir.path(),
        &Cancellation::default(),
        |_| {},
    )
    .unwrap();
    let actual = destination.join("Dr. Song.wav");
    assert_eq!(result.output_path, actual.to_string_lossy());
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
    assert!(result.playlist_path.is_none());
    assert!(result.warnings.iter().any(|warning| {
        warning.contains("cannot be embedded in wav")
            && warning.contains("does not save a separate image")
            && warning.contains("MP3/M4A")
    }));
    assert!(result.warnings.iter().any(|warning| {
        warning.contains("album artist and disc number")
            && warning.contains("does not include a manifest")
    }));
    assert!(!result
        .warnings
        .iter()
        .any(|warning| warning.contains("These values remain in the manifest")));
    let physical = physical_tags(&actual);
    assert_eq!(physical["tags"]["INAM"][0], "Björk / Live");
    assert_eq!(physical["tags"]["IART"][0], "Artist & Guest");
    assert!(physical["pictures"].as_array().unwrap().is_empty());
    assert_eq!(
        decoded_audio_hash(&tools, &source),
        decoded_audio_hash(&tools, &actual)
    );
}

fn audio_file_fixture(
    tools: &Toolchain,
    workdir: &Path,
    extension: &str,
    encoder: &str,
) -> (ExportPlan, std::path::PathBuf, std::path::PathBuf) {
    let url = "https://www.youtube.com/watch?v=fixture";
    let source_dir = workdir
        .join("sources")
        .join(hex::encode(Sha256::digest(url.as_bytes())));
    fs::create_dir_all(&source_dir).unwrap();
    let source = source_dir.join(format!("source.{extension}"));
    make_audio(tools, &source, encoder);
    fs::write(
        source_dir.join("receipt.json"),
        serde_json::to_vec(&source).unwrap(),
    )
    .unwrap();
    let cover = workdir.join("cover.jpg");
    make_cover(tools, &cover);
    (
        ExportPlan {
            title: "Dr. Song".into(),
            source_url: url.into(),
            mode: CollectionMode::Album,
            format: AudioFormat::Mp3,
            artwork_mode: ArtworkMode::Shared,
            shared_artwork_url: None,
            shared_artwork_asset: Some("opaque-file-cover".into()),
            shared_artwork_path: Some(cover.clone()),
            output_kind: OutputKind::File,
            auth: AuthOptions::default(),
            tracks: vec![Track {
                id: "fixture".into(),
                source_url: url.into(),
                uploader: String::new(),
                duration: Some(0.25),
                artwork_url: None,
                source_metadata: tags(),
                metadata: tags(),
            }],
        },
        source,
        cover,
    )
}

#[test]
#[ignore = "Requires FFmpeg and Python with Mutagen"]
fn folder_and_zip_exports_match_preview_and_embed_the_imported_cover_bytes() {
    let tools = tools();
    let dir = tempfile::tempdir().unwrap();
    let url = "https://www.youtube.com/watch?v=fixture";
    let source_dir = dir
        .path()
        .join("sources")
        .join(hex::encode(Sha256::digest(url.as_bytes())));
    fs::create_dir_all(&source_dir).unwrap();
    let source = source_dir.join("source.mp3");
    make_audio(&tools, &source, "libmp3lame");
    fs::write(
        source_dir.join("receipt.json"),
        serde_json::to_vec(&source).unwrap(),
    )
    .unwrap();
    let cover = dir.path().join("owned-cover.jpg");
    make_cover(&tools, &cover);
    let track = Track {
        id: "fixture".into(),
        source_url: url.into(),
        uploader: String::new(),
        duration: Some(0.25),
        artwork_url: None,
        source_metadata: Metadata::default(),
        metadata: tags(),
    };
    let mut plan = ExportPlan {
        title: "Imported artwork".into(),
        source_url: url.into(),
        mode: CollectionMode::Album,
        format: AudioFormat::Mp3,
        artwork_mode: ArtworkMode::Shared,
        shared_artwork_url: None,
        shared_artwork_asset: Some("opaque-imported-cover".into()),
        shared_artwork_path: Some(cover.clone()),
        output_kind: OutputKind::Folder,
        auth: AuthOptions::default(),
        tracks: vec![track.clone(), track],
    };
    let preview = preview_export(&plan).unwrap();
    let folder = dir.path().join("Album");
    let result = export_collection(
        &tools,
        &plan,
        &folder,
        dir.path(),
        &Cancellation::default(),
        |_| {},
    )
    .unwrap();
    assert_eq!(result.output_kind, OutputKind::Folder);
    assert_eq!(result.output_path, folder.to_string_lossy());
    assert_eq!(
        result.playlist_path.as_deref(),
        Some(folder.join("playlist.m3u").to_str().unwrap())
    );
    assert!(result.warnings.is_empty());
    assert_eq!(
        fs::read(folder.join("cover.jpg")).unwrap(),
        fs::read(&cover).unwrap()
    );
    let manifest: Value =
        serde_json::from_slice(&fs::read(folder.join("manifest.json")).unwrap()).unwrap();
    for (index, preview_track) in preview.tracks.iter().enumerate() {
        assert_eq!(
            manifest["tracks"][index]["relativePath"],
            preview_track.relative_path
        );
        assert_eq!(manifest["tracks"][index]["embeddedArtwork"], true);
        let physical = physical_tags(&folder.join(&preview_track.relative_path));
        assert_eq!(
            physical["pictures"][0]["sha256"],
            hash_file(&cover).unwrap()
        );
    }
    let playlist = fs::read_to_string(folder.join("playlist.m3u")).unwrap();
    for track in &preview.tracks {
        assert!(playlist.contains(&track.relative_path));
    }
    plan.output_kind = OutputKind::Zip;
    let zip_path = dir.path().join("Album.zip");
    let archive_result = export_collection(
        &tools,
        &plan,
        &zip_path,
        dir.path(),
        &Cancellation::default(),
        |_| {},
    )
    .unwrap();
    assert_eq!(archive_result.output_kind, OutputKind::Zip);
    assert!(archive_result.playlist_path.is_none());
    let mut archive = zip::ZipArchive::new(fs::File::open(zip_path).unwrap()).unwrap();
    assert_eq!(archive.len(), preview.files.len());
    for relative in preview.files {
        let mut contents = Vec::new();
        archive
            .by_name(&format!("Imported artwork/{relative}"))
            .unwrap()
            .read_to_end(&mut contents)
            .unwrap();
        if relative.ends_with(".mp3") {
            // Independent preparations can order equivalent ID3 frames
            // differently. Compare the audio packets and physical tags rather
            // than requiring byte-identical tag serialization across runs.
            let current = dir.path().join("bundle").join(&relative);
            assert_eq!(
                hex::encode(Sha256::digest(&contents)),
                hash_file(&current).unwrap()
            );
            assert_eq!(
                physical_tags(&current),
                physical_tags(&folder.join(&relative))
            );
            assert_eq!(
                audio_payloads(&tools, &current),
                audio_payloads(&tools, &folder.join(&relative))
            );
        } else if relative == "manifest.json" {
            let mut zipped: Value = serde_json::from_slice(&contents).unwrap();
            let mut original = manifest.clone();
            for (zip_track, original_track) in zipped["tracks"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .zip(original["tracks"].as_array_mut().unwrap())
            {
                let audio_path = zip_track["relativePath"].as_str().unwrap();
                assert_eq!(
                    zip_track["sha256"],
                    hash_file(&dir.path().join("bundle").join(audio_path)).unwrap()
                );
                zip_track["sha256"] = Value::Null;
                original_track["sha256"] = Value::Null;
            }
            assert_eq!(zipped, original);
        } else {
            assert_eq!(
                hex::encode(Sha256::digest(&contents)),
                hash_file(&folder.join(relative)).unwrap()
            );
        }
    }
    // Cancellation after all audio is prepared must still publish no folder,
    // and the original media receipts remain valid for the next attempt.
    plan.output_kind = OutputKind::Folder;
    let cancelled_destination = dir.path().join("Cancelled");
    let cancel = Cancellation::default();
    let outcome = export_collection(
        &tools,
        &plan,
        &cancelled_destination,
        dir.path(),
        &cancel,
        |event| {
            if event.stage == "packaging" {
                cancel.cancel();
            }
        },
    );
    assert!(matches!(outcome, Err(EngineError::Cancelled)));
    assert!(!cancelled_destination.exists());
    assert!(source.is_file());
    assert!(source_dir.join("receipt.json").is_file());

    // A changed retry must deliver only its current selected files, even when
    // previous prepared audio remains beside the reusable source receipts.
    plan.tracks.truncate(1);
    plan.artwork_mode = ArtworkMode::None;
    let retry_destination = dir.path().join("Retry");
    let retry = export_collection(
        &tools,
        &plan,
        &retry_destination,
        dir.path(),
        &Cancellation::default(),
        |_| {},
    )
    .unwrap();
    assert_eq!(retry.track_count, 1);
    assert!(retry_destination.join("07 - Björk _ Live.mp3").is_file());
    assert!(!retry_destination.join("07 - Björk _ Live (2).mp3").exists());
    assert!(!retry_destination.join("cover.jpg").exists());
    assert_eq!(fs::read_dir(&retry_destination).unwrap().count(), 3);
}
