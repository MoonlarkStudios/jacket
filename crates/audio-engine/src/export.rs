use crate::{
    album_output::{
        changed_album_track, open_existing_track, open_matched_track, preview_album_output,
        AlbumPreview, AlbumTrackState,
    },
    models::*,
    process::{run, Cancellation, Toolchain},
    source::{downloader, valid_artwork_url, validate_source_url},
    tagging::{embedded_metadata, finish_tags, metadata_warnings, supports_embedded_artwork},
    EngineError, OrganizedOutput, Result,
};
use reqwest::blocking::Client;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

pub fn sanitize_component(input: &str) -> String {
    let replaced: String = input
        .chars()
        .map(|c| {
            if c.is_whitespace() {
                ' '
            } else if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let compact = replaced.split_whitespace().collect::<Vec<_>>().join(" ");
    // Keep components comfortably below common filesystem byte limits.
    let mut shortened = String::new();
    for c in compact.chars() {
        if shortened.len() + c.len_utf8() > 160 {
            break;
        }
        shortened.push(c);
    }
    let result = shortened.trim().trim_end_matches(['.', ' ']);
    if result.is_empty() || result == "." || result == ".." {
        "Untitled".into()
    } else {
        result.to_owned()
    }
}

fn hash_bytes(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub fn hash_file(path: &Path) -> Result<String> {
    hash_reader(fs::File::open(path)?, None)
}

fn hash_reader(mut file: impl Read, cancel: Option<&Cancellation>) -> Result<String> {
    let mut digest = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        if let Some(cancel) = cancel {
            cancel.check()?;
        }
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    Ok(hex::encode(digest.finalize()))
}

fn codec(tools: &Toolchain, path: &Path, cancel: &Cancellation) -> Result<String> {
    let bytes = run(
        Command::new(&tools.ffprobe)
            .args([
                "-v",
                "error",
                "-select_streams",
                "a:0",
                "-show_entries",
                "stream=codec_name",
                "-of",
                "csv=p=0",
            ])
            .arg(path),
        cancel,
        Duration::from_secs(30),
    )?;
    let codec = String::from_utf8_lossy(&bytes).trim().to_owned();
    if codec.is_empty() {
        Err(EngineError::Invalid(
            "Downloaded file has no audio stream.".into(),
        ))
    } else {
        Ok(codec)
    }
}

fn target(codec: &str, format: AudioFormat) -> Result<(&'static str, bool)> {
    match format {
        AudioFormat::Mp3 => Ok(("mp3", codec == "mp3")),
        AudioFormat::Compatible => match codec {
            "aac" | "alac" => Ok(("m4a", true)),
            _ => Ok(("mp3", codec == "mp3")),
        },
        AudioFormat::Preserve => match codec {
            "aac" | "alac" => Ok(("m4a", true)),
            "mp3" => Ok(("mp3", true)),
            "opus" => Ok(("opus", true)),
            "vorbis" => Ok(("ogg", true)),
            "flac" => Ok(("flac", true)),
            "pcm_s16le" | "pcm_s24le" => Ok(("wav", true)),
            other => Err(EngineError::Invalid(format!(
                "Preserving {other} is not supported yet. Choose the compatibility preset."
            ))),
        },
    }
}

#[derive(Default)]
struct TrackNamer {
    names: std::collections::HashSet<String>,
    has_artwork: bool,
}

impl TrackNamer {
    fn filename(&mut self, plan: &ExportPlan, index: usize, extension: &str) -> String {
        let track = &plan.tracks[index];
        let stem = if plan.output_kind == OutputKind::File {
            sanitize_component(&plan.title)
        } else if plan.mode == CollectionMode::Collection && plan.tracks.len() == 1 {
            let artist = track.metadata.artist.trim();
            sanitize_component(&if artist.is_empty() {
                track.metadata.title.clone()
            } else {
                format!("{artist} - {}", track.metadata.title)
            })
        } else {
            let prefix = if plan.mode == CollectionMode::Album {
                track.metadata.track_number.unwrap_or((index + 1) as u32)
            } else {
                (index + 1) as u32
            };
            format!(
                "{:02} - {}",
                prefix,
                sanitize_component(&track.metadata.title)
            )
        };
        let mut unique_stem = stem.clone();
        let mut duplicate = 2;
        // Reserve stems before the codec is known so preview and export keep
        // identical suffixes even when repeated titles have different codecs.
        while !self.names.insert(unique_stem.to_lowercase()) {
            unique_stem = format!("{stem} ({duplicate})");
            duplicate += 1;
        }
        format!("{unique_stem}.{extension}")
    }

    /// List each sidecar once, but return its path for every track that uses it.
    fn artwork_path(
        &mut self,
        plan: &ExportPlan,
        index: usize,
        add_file: impl FnOnce(String),
    ) -> Option<String> {
        let path = planned_artwork_path(plan, index)?;
        // Per-track paths are unique by occurrence, even for repeated images.
        if !self.has_artwork || matches!(plan.artwork_mode, ArtworkMode::PerTrack) {
            add_file(path.clone());
            self.has_artwork = true;
        }
        Some(path)
    }
}

fn planned_artwork_path(plan: &ExportPlan, index: usize) -> Option<String> {
    if plan.output_kind == OutputKind::File {
        return None;
    }
    match plan.artwork_mode {
        ArtworkMode::None => None,
        ArtworkMode::Shared => (plan.shared_artwork_asset.is_some()
            || plan.shared_artwork_url.is_some())
        .then(|| "cover.jpg".into()),
        ArtworkMode::PerTrack => plan.tracks[index]
            .artwork_url
            .as_ref()
            .map(|_| format!("artwork/{:02}.jpg", index + 1)),
    }
}

fn artwork_requested(plan: &ExportPlan, index: usize) -> bool {
    match plan.artwork_mode {
        ArtworkMode::None => false,
        ArtworkMode::Shared => {
            plan.shared_artwork_asset.is_some() || plan.shared_artwork_url.is_some()
        }
        ArtworkMode::PerTrack => plan.tracks[index].artwork_url.is_some(),
    }
}

fn validate_plan(plan: &ExportPlan) -> Result<()> {
    if plan.tracks.is_empty() {
        return Err(EngineError::Invalid("Select at least one track.".into()));
    }
    if plan.output_kind == OutputKind::File && plan.tracks.len() != 1 {
        return Err(EngineError::Invalid(
            "Audio file output requires exactly one selected track. Choose a folder or ZIP for several tracks."
                .into(),
        ));
    }
    validate_source_url(&plan.source_url)?;
    for track in &plan.tracks {
        validate_source_url(&track.source_url)?;
    }
    Ok(())
}

/// Plan the same portable names used by export without downloading media.
/// The source codec is unavailable during review, so only MP3 extensions are
/// definitive. Metadata is the effective requested metadata, not a claim that
/// every eventual container can embed every field.
pub fn preview_export(plan: &ExportPlan) -> Result<ExportPreview> {
    validate_plan(plan)?;
    let (extension, provisional) = match plan.format {
        AudioFormat::Mp3 => ("mp3", false),
        AudioFormat::Compatible => ("mp3-or-m4a", true),
        AudioFormat::Preserve => ("audio", true),
    };
    let mut namer = TrackNamer::default();
    let mut files = Vec::new();
    let mut tracks = Vec::new();
    for (index, track) in plan.tracks.iter().enumerate() {
        let relative_path = namer.filename(plan, index, extension);
        files.push(relative_path.clone());
        let artwork_path = namer.artwork_path(plan, index, |path| files.push(path));
        tracks.push(ExportPreviewTrack {
            relative_path,
            metadata: track.metadata.clone(),
            artwork_path,
            extension_provisional: provisional,
        });
    }
    if plan.output_kind != OutputKind::File {
        files.extend(["manifest.json".into(), "playlist.m3u".into()]);
    }
    let mut warnings = Vec::new();
    if provisional {
        warnings.push(match plan.format {
            AudioFormat::Compatible => "Audio extensions are provisional: AAC and ALAC become .m4a; other sources become .mp3. Final names are confirmed after download.".into(),
            _ => "Audio extensions and supported embedded tags depend on the source codec. Final names are confirmed after download; WAV omits album artist and disc number.".into(),
        });
    }
    if plan.output_kind == OutputKind::File && artwork_requested(plan, 0) {
        warnings.push(match plan.format {
            AudioFormat::Preserve => "Artwork is embedded when available and supported. WAV cannot embed artwork, and audio file output does not save a separate image. Choose MP3/M4A or a music folder to keep the cover.".into(),
            _ => "Artwork is embedded when available. Audio file output saves no separate image, playlist, or manifest.".into(),
        });
    } else if namer.has_artwork {
        warnings.push("Artwork is included when available. Embedding depends on the output container; WAV keeps the image as a separate file.".into());
    }
    Ok(ExportPreview {
        root_name: sanitize_component(&plan.title),
        output_kind: plan.output_kind,
        tracks,
        files,
        warnings,
    })
}

// yt-dlp's media URLs can expire or fail on one server. Re-extract the original
// URL on a bounded retry, keeping its partial download and completed receipts.
fn transient_download_failure(error: &EngineError) -> bool {
    let detail = match error {
        EngineError::Tool(detail) => detail.to_lowercase(),
        EngineError::Invalid(detail) if detail == "Audio tool timed out; retry this item." => {
            return true;
        }
        _ => return false,
    };
    // These require a different source or access; a fresh extraction cannot
    // resolve them even if earlier warnings mention a network failure.
    if [
        "sign in",
        "sign-in",
        "login required",
        "authentication required",
        "http error 401",
        "confirm your age",
        "age-restricted",
        "private video",
        "video unavailable",
        "video is unavailable",
        "has been removed",
        "has been deleted",
        "members-only",
        "members only",
        "not available in your country",
        "not available in your region",
        "copyright",
        "unsupported url",
        "requested format is not available",
    ]
    .iter()
    .any(|pattern| detail.contains(pattern))
    {
        return false;
    }
    let temporary_status = [403, 408, 429].into_iter().chain(500..600).any(|status| {
        detail.contains(&format!("http error {status}"))
            || detail.contains(&format!("http status {status}"))
            || detail.contains(&format!("status code {status}"))
    });
    temporary_status
        || [
            "timed out",
            "timeout",
            "connection reset",
            "connection refused",
            "connection aborted",
            "remote end closed connection",
            "remote disconnected",
            "temporary failure in name resolution",
            "name or service not known",
            "nodename nor servname provided",
            "network is unreachable",
            "network unreachable",
            "incomplete read",
            "incompleteread",
        ]
        .iter()
        .any(|pattern| detail.contains(pattern))
}

fn wait_for_retry(cancel: &Cancellation, delay: Duration) -> Result<()> {
    let started = Instant::now();
    loop {
        cancel.check()?;
        let remaining = delay.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            return Ok(());
        }
        thread::sleep(remaining.min(Duration::from_millis(50)));
    }
}

const RETRY_DELAYS: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(3)];

fn download_with_recovery<T>(
    cancel: &Cancellation,
    mut attempt: impl FnMut() -> Result<T>,
    mut on_retry: impl FnMut(),
) -> Result<T> {
    let mut retries = 0;
    loop {
        cancel.check()?;
        match attempt() {
            Err(error) if retries < RETRY_DELAYS.len() && transient_download_failure(&error) => {
                on_retry();
                wait_for_retry(cancel, RETRY_DELAYS[retries])?;
                retries += 1;
            }
            outcome => return outcome,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct AcquiredAudio {
    path: PathBuf,
    codec: String,
}

fn next_source<'a>(
    plan: &'a ExportPlan,
    index: usize,
    album: Option<&AlbumPreview>,
) -> Option<&'a Track> {
    let next = plan.tracks.get(index + 1)?;
    if album.is_some_and(|preview| preview.tracks[index + 1].state == AlbumTrackState::Keep) {
        return None;
    }
    // A failed cache probe can trigger a fresh download. Never replace a
    // source while FFmpeg is reading it for another occurrence.
    let current_url = validate_source_url(&plan.tracks[index].source_url).ok()?;
    let next_url = validate_source_url(&next.source_url).ok()?;
    (next_url != current_url).then_some(next)
}

/// Acquire at most the next source while the owner prepares this track.
/// Only the owner reports progress, in playlist order.
struct PendingAcquisition<'scope> {
    cancel: Cancellation,
    retries: mpsc::Receiver<()>,
    worker: Option<thread::ScopedJoinHandle<'scope, Result<AcquiredAudio>>>,
}

impl<'scope> PendingAcquisition<'scope> {
    fn start(
        scope: &'scope thread::Scope<'scope, '_>,
        tools: &'scope Toolchain,
        next: &'scope Track,
        auth: &'scope AuthOptions,
        workdir: &'scope Path,
        cancel: &Cancellation,
    ) -> Option<Self> {
        let child = cancel.child();
        let worker_cancel = child.clone();
        // All retries fit even if the owner is still tagging the previous track.
        let (retry, retries) = mpsc::sync_channel(RETRY_DELAYS.len());
        let worker = thread::Builder::new()
            .spawn_scoped(scope, move || {
                acquire(tools, next, auth, workdir, &worker_cancel, || {
                    let _ = retry.send(());
                })
            })
            .ok()?; // Fall back to synchronous acquisition if spawning fails.
        Some(Self {
            cancel: child,
            retries,
            worker: Some(worker),
        })
    }

    fn finish(mut self, mut on_retry: impl FnMut()) -> Result<AcquiredAudio> {
        for () in &self.retries {
            self.cancel.check()?;
            on_retry();
        }
        let outcome = self.worker.take().expect("pending acquisition").join();
        self.cancel.check()?;
        outcome.map_err(|_| EngineError::Invalid("Audio acquisition worker stopped.".into()))?
    }
}

impl Drop for PendingAcquisition<'_> {
    fn drop(&mut self) {
        // Preparation failed or the owner unwound. Stop only the speculative
        // work so a preparation error is never reported as user cancellation.
        if let Some(worker) = self.worker.take() {
            self.cancel.cancel();
            let _ = worker.join();
        }
    }
}

fn acquire(
    tools: &Toolchain,
    track: &Track,
    auth: &AuthOptions,
    workdir: &Path,
    cancel: &Cancellation,
    on_retry: impl FnMut(),
) -> Result<AcquiredAudio> {
    let source_url = validate_source_url(&track.source_url)?;
    let dir = workdir
        .join("sources")
        .join(hash_bytes(source_url.as_bytes()));
    fs::create_dir_all(&dir)?;
    let receipt = dir.join("receipt.json");
    if let Ok(bytes) = fs::read(&receipt) {
        if let Ok(path) = serde_json::from_slice::<PathBuf>(&bytes) {
            if path.starts_with(&dir) && path.is_file() {
                match codec(tools, &path, cancel) {
                    Ok(codec) => return Ok(AcquiredAudio { path, codec }),
                    Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
                    Err(_) => (),
                }
            }
        }
    }
    let output = download_with_recovery(
        cancel,
        || {
            // Build a new command each time so yt-dlp refreshes extraction instead
            // of reusing the failed media URL. Its default partial-file resume is
            // retained; no completed source or receipt is removed on failure.
            let mut cmd = downloader(tools, auth)?;
            cmd.args([
                "--no-playlist",
                "--format",
                "bestaudio/best",
                "--extract-audio",
                "--audio-format",
                "best",
                "--fragment-retries",
                "1",
                "--retries",
                "1",
                "--extractor-retries",
                "1",
                "--socket-timeout",
                "20",
                "--print",
                "after_move:filepath",
            ])
            .arg("--ffmpeg-location")
            .arg(tools.ffmpeg.parent().unwrap_or(Path::new(".")))
            .arg("--output")
            .arg(dir.join("source.%(ext)s"))
            .args(["--", &source_url]);
            run(&mut cmd, cancel, Duration::from_secs(1800))
        },
        on_retry,
    )?;
    let path = String::from_utf8_lossy(&output)
        .lines()
        .rev()
        .map(PathBuf::from)
        .find(|path| path.starts_with(&dir) && path.is_file())
        .ok_or_else(|| {
            EngineError::Invalid("Downloader did not report a completed audio file.".into())
        })?;
    let codec = codec(tools, &path, cancel)?;
    fs::write(receipt, serde_json::to_vec(&path)?)?;
    Ok(AcquiredAudio { path, codec })
}

fn artwork_client() -> reqwest::Result<Client> {
    Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 || !valid_artwork_url(attempt.url().as_str()) {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .build()
}

fn artwork(
    tools: &Toolchain,
    source: &str,
    dir: &Path,
    client: &mut Option<Client>,
    cancel: &Cancellation,
) -> Result<PathBuf> {
    if !valid_artwork_url(source) {
        return Err(EngineError::Invalid(
            "Artwork must be an image from a supported source.".into(),
        ));
    }
    cancel.check()?;
    fs::create_dir_all(dir)?;
    let output = artwork_cache_path(dir, source);
    if complete_jpeg(&output) {
        return Ok(output);
    }
    let client = match client {
        Some(client) => client,
        None => client.insert(artwork_client()?),
    };
    let response = client.get(source).send()?.error_for_status()?;
    let mut bytes = Vec::new();
    response
        .take(10 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 10 * 1024 * 1024 {
        return Err(EngineError::Invalid(
            "Artwork exceeds the 10 MiB image limit.".into(),
        ));
    }
    normalize_artwork(tools, &bytes, dir, &output, cancel)?;
    Ok(output)
}

fn artwork_cache_path(directory: &Path, source: &str) -> PathBuf {
    directory.join(format!("{}.jpg", hash_bytes(source.as_bytes())))
}

// A previous process may have stopped while writing an image. Do not reuse a
// truncated cache entry just because its final filename exists.
fn complete_jpeg(path: &Path) -> bool {
    if !fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.len() >= 4) {
        return false;
    }
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut marker = [0; 2];
    file.read_exact(&mut marker).is_ok()
        && marker == [0xff, 0xd8]
        && file.seek(SeekFrom::End(-2)).is_ok()
        && file.read_exact(&mut marker).is_ok()
        && marker == [0xff, 0xd9]
}

fn normalize_artwork(
    tools: &Toolchain,
    bytes: &[u8],
    dir: &Path,
    output: &Path,
    cancel: &Cancellation,
) -> Result<()> {
    let scratch = tempfile::tempdir_in(dir)?;
    let raw = scratch.path().join("image-input");
    fs::write(&raw, bytes)?;
    let staged = tempfile::Builder::new()
        .suffix(".jpg")
        .tempfile_in(scratch.path())?;
    run(
        Command::new(&tools.ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-threads", "1", "-i"])
            .arg(&raw)
            .args([
                "-frames:v",
                "1",
                "-vf",
                "scale=w='min(2000,iw)':h='min(2000,ih)':force_original_aspect_ratio=decrease:force_divisible_by=1",
                "-q:v",
                "2",
                "-threads",
                "1",
                "-filter_threads",
                "1",
            ])
            .arg(staged.path()),
        cancel,
        Duration::from_secs(30),
    )?;
    cancel.check()?;
    if !complete_jpeg(staged.path()) {
        return Err(EngineError::Invalid(
            "The cover image could not be prepared.".into(),
        ));
    }
    staged.as_file().sync_all()?;
    staged.persist(output).map_err(|error| error.error)?;
    Ok(())
}

pub struct AudioPreparation<'a> {
    pub source: &'a Path,
    pub output: &'a Path,
    pub metadata: &'a Metadata,
    pub source_url: &'a str,
    pub cover: Option<&'a Path>,
    pub format: AudioFormat,
}

pub fn prepare_audio(
    tools: &Toolchain,
    preparation: AudioPreparation<'_>,
    cancel: &Cancellation,
) -> Result<String> {
    let source_codec = codec(tools, preparation.source, cancel)?;
    prepare_audio_with_codec(tools, preparation, &source_codec, cancel)
}

fn prepare_audio_with_codec(
    tools: &Toolchain,
    preparation: AudioPreparation<'_>,
    source_codec: &str,
    cancel: &Cancellation,
) -> Result<String> {
    let AudioPreparation {
        source,
        output,
        metadata,
        source_url,
        cover,
        format,
    } = preparation;
    let (ext, copy) = target(source_codec, format)?;
    let embed_cover = cover.is_some() && matches!(ext, "m4a" | "mp3" | "flac");
    let mut cmd = Command::new(&tools.ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(source);
    if embed_cover {
        cmd.arg("-i").arg(cover.unwrap());
    }
    cmd.args(["-map", "0:a:0", "-map_metadata", "-1"]);
    if copy {
        cmd.args(["-c:a", "copy"]);
    } else {
        cmd.args(["-c:a", "libmp3lame", "-q:a", "0"]);
    }
    if embed_cover {
        // Native picture containers accept both JPEG and PNG. Preserve the
        // normalized cover bytes so embedded art matches the archived image
        // without another lossy JPEG encode.
        cmd.args([
            "-map",
            "1:v:0",
            "-c:v",
            "copy",
            "-disposition:v:0",
            "attached_pic",
            "-metadata:s:v:0",
            "title=Cover",
            "-metadata:s:v:0",
            "comment=Cover (front)",
        ]);
    }
    let embedded = embedded_metadata(metadata, ext);
    for (key, value) in [
        ("title", metadata.title.as_str()),
        ("artist", &metadata.artist),
        ("album", &metadata.album),
        ("album_artist", &embedded.album_artist),
    ] {
        if !value.is_empty() {
            cmd.arg("-metadata").arg(format!("{key}={value}"));
        }
    }
    for (key, value) in [
        ("track", metadata.track_number),
        ("disc", embedded.disc_number),
        ("date", metadata.release_year),
    ] {
        if let Some(value) = value {
            cmd.arg("-metadata").arg(format!("{key}={value}"));
        }
    }
    if ext == "m4a" {
        cmd.args(["-f", "ipod"]);
    }
    if ext == "mp3" {
        cmd.args(["-id3v2_version", "4"]);
    }
    if ext == "wav" {
        cmd.arg("-metadata").arg(format!("comment={source_url}"));
    }
    cmd.arg(output);
    run(&mut cmd, cancel, Duration::from_secs(600))?;
    if ext == "ogg" {
        crate::tagging::preserve_vorbis_end(source, output, cancel)?;
    }
    finish_tags(output, ext, source_url, cover, cancel)?;
    codec(tools, output, cancel)
}

pub fn available_archive_path(output: &Path) -> PathBuf {
    let stem = output.file_stem().unwrap_or_default().to_string_lossy();
    let extension = output.extension().unwrap_or_default().to_string_lossy();
    let mut candidate = output.to_owned();
    let mut number = 2;
    while candidate.symlink_metadata().is_ok() {
        candidate = output.with_file_name(format!("{stem} ({number}).{extension}"));
        number += 1;
    }
    candidate
}

pub fn available_folder_path(output: &Path) -> PathBuf {
    let name = output.file_name().unwrap_or_default().to_string_lossy();
    let mut candidate = output.to_owned();
    let mut number = 2;
    while candidate.symlink_metadata().is_ok() {
        candidate = output.with_file_name(format!("{name} ({number})"));
        number += 1;
    }
    candidate
}

fn validate_bundle_entry(relative: &str) -> Result<()> {
    if relative.is_empty()
        || relative.contains(['\\', ':'])
        || relative
            .split('/')
            .any(|part| part.is_empty() || matches!(part, "." | ".."))
    {
        return Err(EngineError::Invalid("Unsafe collection entry".into()));
    }
    Ok(())
}

// Plain POSIX rename can replace an empty directory created after our name
// check. Use the platform's atomic no-replace operation, including for dangling
// links, and retry only collisions. Never publish via a partially copied final
// directory, even on a filesystem that does not support this operation.
fn publish_directory(source: &Path, destination: &Path) -> std::io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
    {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        let source = CString::new(source.as_os_str().as_bytes())?;
        let destination = CString::new(destination.as_os_str().as_bytes())?;
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let result = unsafe {
            libc::renameat2(
                libc::AT_FDCWD,
                source.as_ptr(),
                libc::AT_FDCWD,
                destination.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        #[cfg(target_os = "macos")]
        let result =
            unsafe { libc::renamex_np(source.as_ptr(), destination.as_ptr(), libc::RENAME_EXCL) };
        if result == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }
    #[cfg(windows)]
    {
        // Windows directory renames fail when the destination already exists.
        fs::rename(source, destination)
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        windows
    )))]
    {
        let _ = (source, destination);
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Atomic folder publication is not supported on this platform.",
        ))
    }
}

pub fn write_folder(
    files: &[(String, PathBuf)],
    output: &Path,
    cancel: &Cancellation,
) -> Result<PathBuf> {
    cancel.check()?;
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temporary = tempfile::Builder::new()
        .prefix(".jacket-export-")
        .tempdir_in(parent)?;
    for (relative, path) in files {
        cancel.check()?;
        validate_bundle_entry(relative)?;
        let target = temporary.path().join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut input = fs::File::open(path)?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
        let mut buffer = [0; 65536];
        loop {
            cancel.check()?;
            let count = input.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            file.write_all(&buffer[..count])?;
        }
        file.sync_all()?;
    }
    loop {
        cancel.check()?;
        let destination = available_folder_path(output);
        match publish_directory(temporary.path(), &destination) {
            Ok(()) => return Ok(destination),
            Err(error)
                if error.kind() == std::io::ErrorKind::AlreadyExists
                    || destination.symlink_metadata().is_ok() =>
            {
                continue;
            }
            Err(error) => return Err(error.into()),
        }
    }
}

pub fn write_archive(
    root_name: &str,
    files: &[(String, PathBuf)],
    output: &Path,
    cancel: &Cancellation,
) -> Result<PathBuf> {
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    {
        let mut writer = ZipWriter::new(temporary.as_file_mut());
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .unix_permissions(0o644);
        for (relative, path) in files {
            cancel.check()?;
            // Every name is generated internally; preserve that invariant if
            // other engine callers start providing file lists later.
            validate_bundle_entry(relative)?;
            writer.start_file(
                format!("{}/{relative}", sanitize_component(root_name)),
                options,
            )?;
            let mut input = fs::File::open(path)?;
            let mut buffer = [0; 65536];
            loop {
                cancel.check()?;
                let count = input.read(&mut buffer)?;
                if count == 0 {
                    break;
                }
                writer.write_all(&buffer[..count])?;
            }
        }
        writer.finish()?;
    }
    temporary.as_file_mut().sync_all()?;
    cancel.check()?;
    // Select a free filename and publish without replacing a file that may
    // have appeared during the download. Retry collisions atomically.
    loop {
        cancel.check()?;
        let destination = available_archive_path(output);
        match temporary.persist_noclobber(&destination) {
            Ok(_) => return Ok(destination),
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                temporary = error.file;
            }
            Err(error) => return Err(error.error.into()),
        }
    }
}

/// Publish one fully prepared audio file. `output_stem` deliberately has no
/// codec extension yet: a dotted name such as "Dr. Song" must stay intact.
pub fn write_audio_file(
    source: &Path,
    output_stem: &Path,
    cancel: &Cancellation,
) -> Result<PathBuf> {
    cancel.check()?;
    let extension = source.extension().ok_or_else(|| {
        EngineError::Invalid("The prepared audio file has no format extension.".into())
    })?;
    let mut filename = output_stem
        .file_name()
        .ok_or_else(|| EngineError::Invalid("Choose a filename for the audio file.".into()))?
        .to_os_string();
    filename.push(".");
    filename.push(extension);
    let output = output_stem.with_file_name(filename);
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temporary = stage_output_file(source, parent, cancel)?;
    loop {
        cancel.check()?;
        let destination = available_archive_path(&output);
        match temporary.persist_noclobber(&destination) {
            Ok(_) => return Ok(destination),
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                temporary = error.file;
            }
            Err(error) => return Err(error.error.into()),
        }
    }
}

fn stage_output_file(
    source: &Path,
    parent: &Path,
    cancel: &Cancellation,
) -> Result<tempfile::NamedTempFile> {
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    let mut input = fs::File::open(source)?;
    let mut buffer = [0; 65536];
    loop {
        cancel.check()?;
        let count = input.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        temporary.write_all(&buffer[..count])?;
    }
    temporary.as_file_mut().sync_all()?;
    cancel.check()?;
    Ok(temporary)
}

pub fn export_archive(
    tools: &Toolchain,
    plan: &ExportPlan,
    output: &Path,
    workdir: &Path,
    cancel: &Cancellation,
    emit: impl FnMut(ProgressEvent),
) -> Result<ExportResult> {
    let mut plan = plan.clone();
    plan.output_kind = OutputKind::Zip;
    export_collection(tools, &plan, output, workdir, cancel, emit)
}

pub fn export_collection(
    tools: &Toolchain,
    plan: &ExportPlan,
    output: &Path,
    workdir: &Path,
    cancel: &Cancellation,
    emit: impl FnMut(ProgressEvent),
) -> Result<ExportResult> {
    export(tools, plan, output, None, workdir, cancel, emit)
}

pub fn export_organized_file(
    tools: &Toolchain,
    plan: &ExportPlan,
    output: &OrganizedOutput,
    workdir: &Path,
    cancel: &Cancellation,
    emit: impl FnMut(ProgressEvent),
) -> Result<ExportResult> {
    if plan.output_kind != OutputKind::File {
        return Err(EngineError::Invalid(
            "Music folder rules apply to individual audio files.".into(),
        ));
    }
    output.check()?;
    export(
        tools,
        plan,
        output.path(),
        Some(output),
        workdir,
        cancel,
        emit,
    )
}

pub fn export_organized_album(
    tools: &Toolchain,
    plan: &ExportPlan,
    output: &OrganizedOutput,
    workdir: &Path,
    cancel: &Cancellation,
    emit: impl FnMut(ProgressEvent),
) -> Result<ExportResult> {
    save_organized_album(tools, plan, output, workdir, cancel, emit, false)
}

/// Resume a saved album job whose work directory belongs to this plan and destination.
pub fn resume_organized_album(
    tools: &Toolchain,
    plan: &ExportPlan,
    output: &OrganizedOutput,
    workdir: &Path,
    cancel: &Cancellation,
    emit: impl FnMut(ProgressEvent),
) -> Result<ExportResult> {
    save_organized_album(tools, plan, output, workdir, cancel, emit, true)
}

// Access is used to acquire audio. Changing it on retry does not change the
// prepared recordings, their artwork, or the folder they belong to.
fn album_identity(plan: &ExportPlan, output: &OrganizedOutput) -> Result<String> {
    Ok(hash_bytes(&serde_json::to_vec(&(
        "album-publication-v2",
        &plan.title,
        &plan.source_url,
        plan.mode,
        plan.format,
        plan.output_kind,
        plan.artwork_mode,
        &plan.shared_artwork_url,
        &plan.shared_artwork_asset,
        &plan.tracks,
        output.root().as_os_str().as_encoded_bytes(),
        output.path().as_os_str().as_encoded_bytes(),
        output.album_stems(),
    ))?))
}

enum AlbumMarker {
    Missing,
    Current,
    Legacy,
    Mismatch,
}

fn album_marker(
    path: &Path,
    identity: &str,
    plan: &ExportPlan,
    output: &OrganizedOutput,
) -> Result<AlbumMarker> {
    let saved = match fs::read_to_string(path) {
        Ok(saved) => saved,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(AlbumMarker::Missing);
        }
        Err(error) => return Err(error.into()),
    };
    if saved == identity {
        return Ok(AlbumMarker::Current);
    }
    let previous = hash_bytes(&serde_json::to_vec(&(
        "album-publication-v1",
        plan,
        output.root().as_os_str().as_encoded_bytes(),
        output.path().as_os_str().as_encoded_bytes(),
        output.album_stems(),
    ))?);
    Ok(if saved == previous {
        AlbumMarker::Legacy
    } else {
        AlbumMarker::Mismatch
    })
}

fn mismatched_publication() -> EngineError {
    EngineError::Invalid(
        "Jacket couldn’t verify this unfinished album save. Choose another folder for a complete copy.".into(),
    )
}

/// Upgrade a pending v1 publication before replacing the saved access profile.
/// Both the old and new recipes can resume the upgraded marker if interrupted.
pub fn upgrade_album_publication(
    plan: &ExportPlan,
    output: &OrganizedOutput,
    workdir: &Path,
) -> Result<()> {
    let publication = workdir.join("album-publication");
    let identity = album_identity(plan, output)?;
    match album_marker(&publication, &identity, plan, output)? {
        AlbumMarker::Missing | AlbumMarker::Current => Ok(()),
        AlbumMarker::Legacy => write_album_marker(workdir, &publication, &identity),
        AlbumMarker::Mismatch => Err(mismatched_publication()),
    }
}

fn save_organized_album(
    tools: &Toolchain,
    plan: &ExportPlan,
    output: &OrganizedOutput,
    workdir: &Path,
    cancel: &Cancellation,
    mut emit: impl FnMut(ProgressEvent),
    resume: bool,
) -> Result<ExportResult> {
    cancel.check()?;
    validate_plan(plan)?;
    let preview = preview_album_output(plan, output)?;
    let kept = preview.kept();
    let added = plan.tracks.len() - kept;
    let mut result = ExportResult {
        output_path: output.path().to_string_lossy().into_owned(),
        output_kind: OutputKind::Folder,
        playlist_path: None,
        track_count: plan.tracks.len(),
        album_save: Some(AlbumSaveSummary { added, kept }),
        warnings: Vec::new(),
    };
    let publication = workdir.join("album-publication");
    let identity = album_identity(plan, output)?;
    let marker = album_marker(&publication, &identity, plan, output)?;
    let replay = match marker {
        AlbumMarker::Current | AlbumMarker::Legacy => true,
        AlbumMarker::Missing => {
            resume
                && (workdir.join("bundle/manifest.json").try_exists()?
                    || workdir.join("bundle/playlist.m3u").try_exists()?)
        }
        // A fresh, fully matched album needs no publication. A retry must
        // never report success or discard staging for an unrelated marker.
        AlbumMarker::Mismatch if !resume && added == 0 => return Ok(result),
        AlbumMarker::Mismatch => return Err(mismatched_publication()),
    };
    if replay {
        if let Some((prepared, pending)) =
            resume_album_publication(plan, output, workdir, &preview, cancel)?
        {
            if !matches!(marker, AlbumMarker::Current) {
                mark_album_publication(workdir, &publication, &identity)?;
            }
            result.album_save = Some(AlbumSaveSummary {
                added: pending,
                kept: plan.tracks.len() - pending,
            });
            emit(ProgressEvent {
                stage: "packaging".into(),
                message: "Finishing your album save".into(),
                completed: plan.tracks.len() - pending,
                total: plan.tracks.len(),
            });
            publish_album_files(output, prepared, cancel, &mut result)?;
            clear_album_publication(&publication, &mut result);
            return Ok(result);
        }
        if added == 0 {
            return Err(EngineError::Invalid(
                "The saved album files changed. Choose another folder under Save to for a complete copy.".into(),
            ));
        }
    }
    if added == 0 {
        return Ok(result);
    }

    match fs::remove_file(&publication) {
        Ok(()) => (),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
        Err(error) => return Err(error.into()),
    }
    require_resolved_cover(plan)?;
    let prepared = thread::scope(|scope| {
        prepare_bundle(
            scope,
            tools,
            plan,
            workdir,
            cancel,
            emit,
            Some((output, &preview)),
        )
    })?;
    cancel.check()?;
    mark_album_publication(workdir, &publication, &identity)?;
    publish_album_files(output, prepared, cancel, &mut result)?;
    clear_album_publication(&publication, &mut result);
    Ok(result)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AlbumManifest {
    schema_version: u32,
    title: String,
    source_url: String,
    mode: CollectionMode,
    tracks: Vec<ManifestTrack>,
    warnings: Vec<String>,
}

/// A retry can publish the staged files as long as the exact recordings named
/// in its manifest are on disk or still in the cache. If a name was claimed or
/// a previously kept track was removed, replan against the current folder.
fn resume_album_publication(
    plan: &ExportPlan,
    output: &OrganizedOutput,
    workdir: &Path,
    preview: &AlbumPreview,
    cancel: &Cancellation,
) -> Result<Option<(PreparedBundle, usize)>> {
    let bundle = workdir.join("bundle");
    let manifest_path = bundle.join("manifest.json");
    let Ok(manifest_bytes) = fs::read(&manifest_path) else {
        return Ok(None);
    };
    let Ok(manifest) = serde_json::from_slice::<AlbumManifest>(&manifest_bytes) else {
        return Ok(None);
    };
    if manifest.schema_version != 1
        || manifest.title != plan.title
        || manifest.source_url != plan.source_url
        || manifest.mode != plan.mode
        || manifest.tracks.len() != plan.tracks.len()
    {
        return Ok(None);
    }
    let mut files = Vec::new();
    let mut kept = Vec::new();
    let mut artwork = Vec::new();
    let mut names = std::collections::HashSet::new();
    let mut expected_playlist = String::from("#EXTM3U\n");
    for (index, track) in manifest.tracks.iter().enumerate() {
        cancel.check()?;
        validate_bundle_entry(&track.relative_path)?;
        let planned = &plan.tracks[index];
        if track.relative_path.contains('/')
            || album_sidecar(&track.relative_path)
            || !names.insert(&track.relative_path)
            || track.source_id != planned.id
            || track.source_url != planned.source_url
            || track.metadata != planned.metadata
            || track.source_metadata != planned.source_metadata
        {
            return Ok(None);
        }
        add_to_playlist(&mut expected_playlist, planned, &track.relative_path);
        let current = output.path().join(&track.relative_path);
        let source = match open_existing_track(&current) {
            Ok(file) => {
                kept.push(KeptTrack {
                    filename: track.relative_path.clone(),
                    sha256: track.sha256.clone(),
                });
                file
            }
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound
                    && track.embedded_metadata.is_some() =>
            {
                let planned = &preview.tracks[index];
                if planned.state == AlbumTrackState::Keep
                    || current.file_stem() != Path::new(&planned.name).file_stem()
                {
                    return Ok(None);
                }
                let path = bundle.join(&track.relative_path);
                let Ok(file) = open_existing_track(&path) else {
                    return Ok(None);
                };
                files.push((track.relative_path.clone(), path));
                file
            }
            Err(_) => return Ok(None),
        };
        if hash_reader(source, Some(cancel))? != track.sha256 {
            return Ok(None);
        }
        let Some(relative) = &track.artwork_path else {
            continue;
        };
        if planned_artwork_path(plan, index).as_ref() != Some(relative) {
            return Ok(None);
        }
        if !names.insert(relative) {
            continue;
        }
        let source = match plan.artwork_mode {
            ArtworkMode::Shared if plan.shared_artwork_asset.is_some() => {
                let Some(path) = &plan.shared_artwork_path else {
                    return Ok(None);
                };
                path.clone()
            }
            mode => {
                let url = match mode {
                    ArtworkMode::Shared => plan.shared_artwork_url.as_ref(),
                    ArtworkMode::PerTrack => plan.tracks[index].artwork_url.as_ref(),
                    ArtworkMode::None => None,
                };
                let Some(url) = url else {
                    return Ok(None);
                };
                artwork_cache_path(&workdir.join("images"), url)
            }
        };
        if !source.is_file() && output.path().join(relative).symlink_metadata().is_err() {
            return Ok(None);
        }
        artwork.push((relative.clone(), source));
    }
    let playlist_path = bundle.join("playlist.m3u");
    if !fs::read(&playlist_path).is_ok_and(|playlist| playlist == expected_playlist.as_bytes()) {
        return Ok(None);
    }
    let pending = files.len();
    files.extend(artwork);
    files.extend([
        ("manifest.json".into(), manifest_path),
        ("playlist.m3u".into(), playlist_path),
    ]);
    Ok(Some((
        PreparedBundle {
            files,
            kept,
            warnings: manifest.warnings,
        },
        pending,
    )))
}

fn mark_album_publication(workdir: &Path, publication: &Path, identity: &str) -> Result<()> {
    let bundle = workdir.join("bundle");
    for name in ["manifest.json", "playlist.m3u"] {
        fs::OpenOptions::new()
            .write(true)
            .open(bundle.join(name))?
            .sync_all()?;
    }
    #[cfg(unix)]
    fs::File::open(&bundle)?.sync_all()?;
    write_album_marker(workdir, publication, identity)
}

fn write_album_marker(workdir: &Path, publication: &Path, identity: &str) -> Result<()> {
    let mut marker = tempfile::NamedTempFile::new_in(workdir)?;
    marker.write_all(identity.as_bytes())?;
    marker.as_file().sync_all()?;
    marker.persist(publication).map_err(|error| error.error)?;
    #[cfg(unix)]
    fs::File::open(workdir)?.sync_all()?;
    Ok(())
}

fn clear_album_publication(publication: &Path, result: &mut ExportResult) {
    if fs::remove_file(publication).is_err() {
        result.warnings.push(
            "Your album was saved, but Jacket could not clear its temporary publication record."
                .into(),
        );
    }
}

struct KeptTrack {
    filename: String,
    sha256: String,
}

fn verify_kept_tracks(
    output: &OrganizedOutput,
    kept: &[KeptTrack],
    cancel: &Cancellation,
) -> Result<()> {
    output.check()?;
    for track in kept {
        cancel.check()?;
        let file = open_existing_track(&output.path().join(&track.filename))
            .map_err(|_| changed_album_track())?;
        if hash_reader(file, Some(cancel))? != track.sha256 {
            return Err(changed_album_track());
        }
    }
    Ok(())
}

fn publish_album_files(
    output: &OrganizedOutput,
    mut prepared: PreparedBundle,
    cancel: &Cancellation,
    result: &mut ExportResult,
) -> Result<()> {
    result.warnings = prepared.warnings;
    // Publish new audio first, then check that previously matched recordings
    // still have the exact bytes the manifest and playlist refer to.
    prepared.files.sort_by_key(|(name, _)| album_sidecar(name));
    #[cfg(unix)]
    let mut directories = std::collections::BTreeSet::new();
    for (relative, source) in prepared.files {
        cancel.check()?;
        validate_bundle_entry(&relative)?;
        let destination = output.path().join(&relative);
        let parent = destination
            .parent()
            .expect("organized album entry has a parent");
        let entry = OrganizedOutput::new(output.root().to_owned(), destination.clone())?;
        let sidecar = album_sidecar(&relative);
        if sidecar && !prepared.kept.is_empty() {
            verify_kept_tracks(output, &prepared.kept, cancel)?;
            prepared.kept.clear();
        }
        if sidecar && destination.symlink_metadata().is_ok() {
            if relative == "playlist.m3u" {
                result
                    .warnings
                    .push("Kept the existing playlist unchanged.".into());
            }
            #[cfg(unix)]
            if parent
                .symlink_metadata()
                .is_ok_and(|metadata| metadata.is_dir())
            {
                directories.insert(parent.to_owned());
            }
            continue;
        }
        entry.prepare_parent()?;
        let staged = stage_output_file(&source, parent, cancel)?;
        match staged.persist_noclobber(&destination) {
            Ok(_) => {
                if relative == "playlist.m3u" {
                    result.playlist_path = Some(destination.to_string_lossy().into_owned());
                }
            }
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists && sidecar => {
                if relative == "playlist.m3u" {
                    result
                        .warnings
                        .push("Kept the existing playlist unchanged.".into());
                }
            }
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(EngineError::Invalid(
                    "The album folder changed during export. Save again to check which tracks are still missing."
                        .into(),
                ));
            }
            Err(error) => return Err(error.error.into()),
        }
        #[cfg(unix)]
        directories.insert(parent.to_owned());
    }
    // Persist destination entries before removing the record needed to replay them.
    #[cfg(unix)]
    {
        directories.extend(
            output
                .path()
                .ancestors()
                .take_while(|directory| directory.starts_with(output.root()))
                .map(Path::to_path_buf),
        );
        for directory in directories.iter().rev() {
            fs::File::open(directory)?.sync_all()?;
        }
    }
    Ok(())
}

fn album_sidecar(name: &str) -> bool {
    matches!(name, "cover.jpg" | "manifest.json" | "playlist.m3u") || name.starts_with("artwork/")
}

fn require_resolved_cover(plan: &ExportPlan) -> Result<()> {
    if matches!(plan.artwork_mode, ArtworkMode::Shared)
        && plan.shared_artwork_asset.is_some()
        && plan.shared_artwork_path.is_none()
    {
        return Err(EngineError::Invalid(
            "The imported cover must be resolved by Jacket before export.".into(),
        ));
    }
    Ok(())
}

fn export(
    tools: &Toolchain,
    plan: &ExportPlan,
    output: &Path,
    organized: Option<&OrganizedOutput>,
    workdir: &Path,
    cancel: &Cancellation,
    emit: impl FnMut(ProgressEvent),
) -> Result<ExportResult> {
    validate_plan(plan)?;
    require_resolved_cover(plan)?;
    let prepared =
        thread::scope(|scope| prepare_bundle(scope, tools, plan, workdir, cancel, emit, None))?;
    if let Some(organized) = organized {
        cancel.check()?;
        organized.prepare_parent()?;
    }
    let output = match plan.output_kind {
        OutputKind::Zip => write_archive(&plan.title, &prepared.files, output, cancel)?,
        OutputKind::Folder => write_folder(&prepared.files, output, cancel)?,
        OutputKind::File => write_audio_file(&prepared.files[0].1, output, cancel)?,
    };
    Ok(ExportResult {
        playlist_path: (plan.output_kind == OutputKind::Folder)
            .then(|| output.join("playlist.m3u").to_string_lossy().into_owned()),
        output_path: output.to_string_lossy().into_owned(),
        output_kind: plan.output_kind,
        track_count: plan.tracks.len(),
        album_save: None,
        warnings: prepared.warnings,
    })
}

struct PreparedBundle {
    files: Vec<(String, PathBuf)>,
    kept: Vec<KeptTrack>,
    warnings: Vec<String>,
}

fn prepare_bundle<'scope>(
    scope: &'scope thread::Scope<'scope, '_>,
    tools: &'scope Toolchain,
    plan: &'scope ExportPlan,
    workdir: &'scope Path,
    cancel: &Cancellation,
    mut emit: impl FnMut(ProgressEvent),
    album: Option<(&OrganizedOutput, &AlbumPreview)>,
) -> Result<PreparedBundle> {
    let total = plan.tracks.len();
    let bundle = workdir.join("bundle");
    fs::create_dir_all(&bundle)?;
    let images = workdir.join("images");
    let mut client = None;
    let mut files = Vec::new();
    let mut kept = Vec::new();
    let mut namer = TrackNamer::default();
    let mut tracks = Vec::new();
    let mut warnings = Vec::new();
    let mut playlist = String::from("#EXTM3U\n");
    let album_preview = album.map(|(_, preview)| preview);
    let mut pending: Option<PendingAcquisition<'_>> = None;
    for (index, track) in plan.tracks.iter().enumerate() {
        cancel.check()?;
        let album_track = album_preview.map(|preview| &preview.tracks[index]);
        if let (Some((output, _)), Some(planned)) = (album, album_track) {
            if planned.state == AlbumTrackState::Keep {
                let filename = &planned.name;
                add_to_playlist(&mut playlist, track, filename);
                let current = output.path().join(filename);
                output.check()?;
                let saved = open_matched_track(&current, &track.source_url)?;
                let sha256 = hash_reader(saved, Some(cancel))?;
                kept.push(KeptTrack {
                    filename: filename.clone(),
                    sha256: sha256.clone(),
                });
                tracks.push(ManifestTrack {
                    source_id: track.id.clone(),
                    source_url: track.source_url.clone(),
                    source_metadata: track.source_metadata.clone(),
                    metadata: track.metadata.clone(),
                    embedded_metadata: None,
                    embedded_artwork: None,
                    relative_path: filename.clone(),
                    artwork_path: None,
                    source_codec: String::new(),
                    output_codec: String::new(),
                    sha256,
                });
                continue;
            }
        }
        emit(ProgressEvent {
            stage: "downloading".into(),
            message: format!("Downloading {}", track.metadata.title),
            completed: index,
            total,
        });
        let on_retry = || {
            emit(ProgressEvent {
                stage: "downloading".into(),
                message: format!(
                    "Retrying {} after a connection problem",
                    track.metadata.title
                ),
                completed: index,
                total,
            });
        };
        let acquired = match pending.take() {
            Some(next) => next.finish(on_retry),
            None => acquire(tools, track, &plan.auth, workdir, cancel, on_retry),
        }?;
        let AcquiredAudio {
            path,
            codec: source_codec,
        } = acquired;
        let (ext, _) = target(&source_codec, plan.format)?;
        pending = next_source(plan, index, album_preview).and_then(|next| {
            PendingAcquisition::start(scope, tools, next, &plan.auth, workdir, cancel)
        });
        let filename = if let Some(planned) = album_track {
            let (stem, _) = planned
                .name
                .rsplit_once('.')
                .expect("album track has an extension");
            format!("{stem}.{ext}")
        } else {
            namer.filename(plan, index, ext)
        };
        let chosen_artwork = match plan.artwork_mode {
            ArtworkMode::None => None,
            ArtworkMode::Shared => plan.shared_artwork_url.as_deref(),
            ArtworkMode::PerTrack => track.artwork_url.as_deref(),
        };
        let cover = if matches!(plan.artwork_mode, ArtworkMode::Shared)
            && plan.shared_artwork_asset.is_some()
        {
            match plan
                .shared_artwork_path
                .as_ref()
                .filter(|path| path.is_file())
            {
                Some(path) => Some(path.clone()),
                None => {
                    warnings.push(format!("Artwork unavailable for {}.", track.metadata.title));
                    None
                }
            }
        } else if let Some(url) = chosen_artwork {
            match artwork(tools, url, &images, &mut client, cancel) {
                Ok(path) => Some(path),
                Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
                Err(_) => {
                    warnings.push(format!("Artwork unavailable for {}.", track.metadata.title));
                    None
                }
            }
        } else {
            None
        };
        emit(ProgressEvent {
            stage: "preparing".into(),
            message: format!("Tagging {}", track.metadata.title),
            completed: index,
            total,
        });
        let prepared = bundle.join(&filename);
        let output_codec = prepare_audio_with_codec(
            tools,
            AudioPreparation {
                source: &path,
                output: &prepared,
                metadata: &track.metadata,
                source_url: &track.source_url,
                cover: cover.as_deref(),
                format: plan.format,
            },
            &source_codec,
            cancel,
        )?;
        let artwork_path = if let Some(cover) = &cover {
            if !supports_embedded_artwork(ext) {
                warnings.push(if plan.output_kind == OutputKind::File {
                    format!("Artwork for {} cannot be embedded in {ext}, and audio file output does not save a separate image. Choose MP3/M4A or a music folder to keep the cover.", track.metadata.title)
                } else {
                    format!("Artwork for {} is included as a separate image; embedding in {ext} is not implemented.", track.metadata.title)
                });
            }
            namer.artwork_path(plan, index, |relative| {
                files.push((relative, cover.clone()))
            })
        } else {
            None
        };
        if plan.output_kind == OutputKind::File && ext == "wav" {
            let mut omitted = Vec::new();
            if !track.metadata.album_artist.is_empty() {
                omitted.push("album artist");
            }
            if track.metadata.disc_number.is_some() {
                omitted.push("disc number");
            }
            if !omitted.is_empty() {
                warnings.push(format!("WAV cannot embed {} for “{}” with the current RIFF tagging profile. Audio file output does not include a manifest. Choose MP3/M4A to retain these tags in the audio, or a music folder to retain them in a manifest.", omitted.join(" and "), track.metadata.title));
            }
        } else {
            warnings.extend(metadata_warnings(&track.metadata, ext));
        }
        if plan.output_kind != OutputKind::File {
            add_to_playlist(&mut playlist, track, &filename);
            tracks.push(ManifestTrack {
                source_id: track.id.clone(),
                source_url: track.source_url.clone(),
                source_metadata: track.source_metadata.clone(),
                metadata: track.metadata.clone(),
                embedded_metadata: Some(embedded_metadata(&track.metadata, ext)),
                embedded_artwork: Some(cover.is_some() && supports_embedded_artwork(ext)),
                relative_path: filename.clone(),
                artwork_path,
                source_codec,
                output_codec,
                sha256: hash_file(&prepared)?,
            });
        }
        files.push((filename, prepared));
        emit(ProgressEvent {
            stage: "preparing".into(),
            message: format!("Prepared {}", track.metadata.title),
            completed: index + 1,
            total,
        });
    }
    if plan.output_kind != OutputKind::File {
        let manifest_path = bundle.join("manifest.json");
        fs::write(
            &manifest_path,
            serde_json::to_vec_pretty(&serde_json::json!({
                "schemaVersion": 1, "title": plan.title, "sourceUrl": plan.source_url, "mode": plan.mode, "tracks": tracks, "warnings": warnings
            }))?,
        )?;
        let playlist_path = bundle.join("playlist.m3u");
        fs::write(&playlist_path, playlist)?;
        files.extend([
            ("manifest.json".into(), manifest_path),
            ("playlist.m3u".into(), playlist_path),
        ]);
    }
    emit(ProgressEvent {
        stage: "packaging".into(),
        message: match plan.output_kind {
            OutputKind::Zip => "Building your audio archive".into(),
            OutputKind::Folder => "Saving your audio folder".into(),
            OutputKind::File => "Saving your audio file".into(),
        },
        completed: total,
        total,
    });
    Ok(PreparedBundle {
        files,
        kept,
        warnings,
    })
}

fn add_to_playlist(playlist: &mut String, track: &Track, filename: &str) {
    let prefix = if filename.starts_with('#') { "./" } else { "" };
    playlist.push_str(&format!(
        "#EXTINF:{},{}\n{prefix}{filename}\n",
        track.duration.unwrap_or(-1.0).round(),
        track.metadata.title.replace(['\n', '\r'], " "),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_plan() -> ExportPlan {
        let track = Track {
            id: "fixture".into(),
            source_url: "https://www.youtube.com/watch?v=fixture".into(),
            uploader: String::new(),
            duration: None,
            artwork_url: None,
            source_metadata: Metadata {
                title: "Original".into(),
                ..Metadata::default()
            },
            metadata: Metadata {
                title: "Björk / Live".into(),
                album: "Reviewed album".into(),
                track_number: Some(7),
                ..Metadata::default()
            },
        };
        ExportPlan {
            title: "../Album".into(),
            source_url: track.source_url.clone(),
            mode: CollectionMode::Album,
            format: AudioFormat::Mp3,
            artwork_mode: ArtworkMode::Shared,
            shared_artwork_url: None,
            shared_artwork_asset: Some("opaque-cover".into()),
            shared_artwork_path: None,
            output_kind: OutputKind::Folder,
            auth: AuthOptions::default(),
            tracks: vec![track.clone(), track],
        }
    }

    #[test]
    fn publication_binds_output_choices_and_track_order_independently_of_access() {
        let root = tempfile::tempdir().unwrap();
        let output = OrganizedOutput::album(
            root.path().to_owned(),
            root.path().join("Album"),
            vec!["A".into(), "B".into()],
        )
        .unwrap();
        let mut plan = fixture_plan();
        plan.tracks[1].metadata.title = "Second".into();
        let identity = album_identity(&plan, &output).unwrap();
        plan.auth.browser = Some(Browser::Firefox);
        plan.auth.browser_profile = Some("fictional".into());
        assert_eq!(album_identity(&plan, &output).unwrap(), identity);

        let changed = |edit: fn(&mut ExportPlan)| {
            let mut other = plan.clone();
            edit(&mut other);
            assert_ne!(album_identity(&other, &output).unwrap(), identity);
        };
        changed(|plan| plan.tracks.swap(0, 1));
        changed(|plan| plan.format = AudioFormat::Compatible);
        changed(|plan| plan.artwork_mode = ArtworkMode::None);
        changed(|plan| plan.shared_artwork_asset = Some("new-cover".into()));
    }

    #[test]
    fn preview_preserves_occurrences_effective_tags_and_canonical_names() {
        let plan = fixture_plan();
        let preview = preview_export(&plan).unwrap();
        assert_eq!(preview.root_name, ".._Album");
        assert_eq!(preview.output_kind, OutputKind::Folder);
        assert_eq!(preview.tracks.len(), 2);
        assert_eq!(preview.tracks[0].relative_path, "07 - Björk _ Live.mp3");
        assert_eq!(preview.tracks[1].relative_path, "07 - Björk _ Live (2).mp3");
        assert_eq!(preview.tracks[0].metadata.album, "Reviewed album");
        assert!(!preview.tracks[0].extension_provisional);
        assert_eq!(preview.tracks[0].artwork_path.as_deref(), Some("cover.jpg"));
        assert_eq!(preview.tracks[1].artwork_path.as_deref(), Some("cover.jpg"));
        assert_eq!(
            preview.files,
            [
                "07 - Björk _ Live.mp3",
                "cover.jpg",
                "07 - Björk _ Live (2).mp3",
                "manifest.json",
                "playlist.m3u",
            ]
        );
        assert_eq!(plan.tracks[0].source_metadata.title, "Original");
    }

    #[test]
    fn per_track_preview_keeps_occurrence_numbers_across_missing_and_repeated_artwork() {
        let mut plan = fixture_plan();
        plan.mode = CollectionMode::Collection;
        plan.artwork_mode = ArtworkMode::PerTrack;
        plan.shared_artwork_asset = None;
        plan.tracks[0].artwork_url = Some("https://i.ytimg.com/vi/fixture/cover.jpg".into());
        plan.tracks.push(plan.tracks[0].clone());

        let preview = preview_export(&plan).unwrap();
        assert_eq!(
            preview.files,
            [
                "01 - Björk _ Live.mp3",
                "artwork/01.jpg",
                "02 - Björk _ Live.mp3",
                "03 - Björk _ Live.mp3",
                "artwork/03.jpg",
                "manifest.json",
                "playlist.m3u",
            ]
        );
        assert_eq!(
            preview.tracks[0].artwork_path.as_deref(),
            Some("artwork/01.jpg")
        );
        assert!(preview.tracks[1].artwork_path.is_none());
        assert_eq!(
            preview.tracks[2].artwork_path.as_deref(),
            Some("artwork/03.jpg")
        );
    }

    #[test]
    fn audio_file_preview_has_one_custom_named_file_and_no_sidecars() {
        let mut plan = fixture_plan();
        plan.tracks.truncate(1);
        plan.output_kind = OutputKind::File;
        plan.title = "Dr. Song / 東京".into();
        let preview = preview_export(&plan).unwrap();
        assert_eq!(preview.output_kind, OutputKind::File);
        assert_eq!(preview.root_name, "Dr. Song _ 東京");
        assert_eq!(preview.files, vec!["Dr. Song _ 東京.mp3"]);
        assert_eq!(preview.tracks[0].relative_path, preview.files[0]);
        assert!(preview.tracks[0].artwork_path.is_none());
        assert!(!preview.tracks[0].extension_provisional);
        assert_eq!(preview.tracks[0].metadata.track_number, Some(7));
        assert!(preview
            .warnings
            .iter()
            .any(|warning| warning.contains("embedded when available")));
        for (format, extension) in [
            (AudioFormat::Compatible, "mp3-or-m4a"),
            (AudioFormat::Preserve, "audio"),
        ] {
            plan.format = format;
            let preview = preview_export(&plan).unwrap();
            assert_eq!(preview.files, vec![format!("Dr. Song _ 東京.{extension}")]);
            assert!(preview.tracks[0].extension_provisional);
            assert!(preview.tracks[0].artwork_path.is_none());
        }
        let preserved = preview_export(&plan).unwrap();
        assert!(preserved.warnings.iter().any(|warning| {
            warning.contains("WAV cannot embed artwork")
                && warning.contains("does not save a separate image")
        }));
    }

    #[test]
    fn audio_file_output_rejects_empty_or_multiple_tracks_before_preparation() {
        let mut plan = fixture_plan();
        plan.output_kind = OutputKind::File;
        let tools = Toolchain {
            yt_dlp: "must-not-run".into(),
            ffmpeg: "must-not-run".into(),
            ffprobe: "must-not-run".into(),
            node: None,
        };
        let dir = tempfile::tempdir().unwrap();
        for count in [2, 0] {
            plan.tracks.truncate(count);
            assert!(preview_export(&plan).is_err());
            let error = export_collection(
                &tools,
                &plan,
                &dir.path().join("Song"),
                dir.path(),
                &Cancellation::default(),
                |_| {},
            )
            .unwrap_err();
            assert!(matches!(error, EngineError::Invalid(_)));
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        }
    }

    #[test]
    fn audio_file_publication_preserves_dotted_stems_existing_files_and_sources() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("prepared.m4a");
        fs::write(&source, b"tagged audio").unwrap();
        let destination = dir.path().join("Dr. Song");
        let existing = dir.path().join("Dr. Song.m4a");
        fs::write(&existing, b"keep original").unwrap();
        let saved = write_audio_file(&source, &destination, &Cancellation::default()).unwrap();
        assert_eq!(saved, dir.path().join("Dr. Song (2).m4a"));
        assert_eq!(fs::read(&saved).unwrap(), b"tagged audio");
        assert_eq!(fs::read(&existing).unwrap(), b"keep original");
        assert_eq!(fs::read(&source).unwrap(), b"tagged audio");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
        let cancelled = Cancellation::default();
        cancelled.cancel();
        assert!(matches!(
            write_audio_file(&source, &destination, &cancelled),
            Err(EngineError::Cancelled),
        ));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
    }

    #[test]
    fn simultaneous_audio_files_publish_distinct_complete_outputs() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("prepared.mp3");
        fs::write(&source, b"complete tagged audio").unwrap();
        let destination = dir.path().join("Song");
        let barrier = std::sync::Barrier::new(4);
        let saved = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        write_audio_file(&source, &destination, &Cancellation::default()).unwrap()
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert_eq!(
            saved.iter().collect::<std::collections::HashSet<_>>().len(),
            4
        );
        for path in saved {
            assert_eq!(fs::read(path).unwrap(), b"complete tagged audio");
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 5);
    }

    #[test]
    fn failed_audio_copy_cleans_temporary_output() {
        let dir = tempfile::tempdir().unwrap();
        assert!(write_audio_file(
            &dir.path().join("missing.mp3"),
            &dir.path().join("Song"),
            &Cancellation::default(),
        )
        .is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn audio_file_publication_never_replaces_a_dangling_link() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("prepared.opus");
        fs::write(&source, b"complete audio").unwrap();
        let existing = dir.path().join("Song.opus");
        symlink("missing-target", &existing).unwrap();
        let saved =
            write_audio_file(&source, &dir.path().join("Song"), &Cancellation::default()).unwrap();
        assert_eq!(saved, dir.path().join("Song (2).opus"));
        assert!(existing
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink());
    }

    #[test]
    fn standalone_song_names_use_artist_and_title_without_inventing_track_numbers() {
        let mut plan = fixture_plan();
        plan.mode = CollectionMode::Collection;
        plan.tracks.truncate(1);
        plan.tracks[0].metadata.artist = "Juniper / Guest".into();
        let preview = preview_export(&plan).unwrap();
        assert_eq!(
            preview.tracks[0].relative_path,
            "Juniper _ Guest - Björk _ Live.mp3"
        );
        assert_eq!(preview.tracks[0].metadata.track_number, Some(7));
        assert_eq!(plan.tracks[0].source_metadata.title, "Original");
        assert_eq!(
            TrackNamer::default().filename(&plan, 0, "mp3"),
            preview.tracks[0].relative_path
        );
        plan.tracks[0].metadata.artist = "  ".into();
        plan.tracks[0].metadata.track_number = None;
        let preview = preview_export(&plan).unwrap();
        assert_eq!(preview.tracks[0].relative_path, "Björk _ Live.mp3");
        assert_eq!(preview.tracks[0].metadata.track_number, None);
        plan.tracks[0].metadata.artist = "東京".repeat(80);
        assert!(preview_export(&plan).unwrap().tracks[0].relative_path.len() < 255);
    }

    #[test]
    fn single_album_selections_and_multitrack_collections_keep_their_ordering() {
        let mut plan = fixture_plan();
        plan.tracks.truncate(1);
        assert_eq!(
            preview_export(&plan).unwrap().tracks[0].relative_path,
            "07 - Björk _ Live.mp3"
        );
        plan.mode = CollectionMode::Collection;
        plan.tracks.push(plan.tracks[0].clone());
        let preview = preview_export(&plan).unwrap();
        assert_eq!(preview.tracks[0].relative_path, "01 - Björk _ Live.mp3");
        assert_eq!(preview.tracks[1].relative_path, "02 - Björk _ Live.mp3");
    }

    #[test]
    fn preview_marks_unknown_codec_dependent_names_and_rejects_bad_sources() {
        let mut plan = fixture_plan();
        for format in [AudioFormat::Compatible, AudioFormat::Preserve] {
            plan.format = format;
            let preview = preview_export(&plan).unwrap();
            assert!(preview
                .tracks
                .iter()
                .all(|track| track.extension_provisional));
            assert!(preview.warnings[0].contains("after download"));
        }
        plan.tracks[1].source_url = "file:///private/source".into();
        assert!(preview_export(&plan).is_err());
    }

    #[test]
    fn codec_discovery_does_not_change_planned_duplicate_suffixes_or_source_order() {
        let mut plan = fixture_plan();
        plan.format = AudioFormat::Preserve;
        plan.tracks[0].metadata.disc_number = Some(1);
        plan.tracks[1].metadata.disc_number = Some(2);
        let preview = preview_export(&plan).unwrap();
        let mut namer = TrackNamer::default();
        for (index, extension) in ["m4a", "opus"].into_iter().enumerate() {
            let filename = namer.filename(&plan, index, extension);
            assert_eq!(
                filename.strip_suffix(extension).unwrap(),
                preview.tracks[index]
                    .relative_path
                    .strip_suffix("audio")
                    .unwrap()
            );
            assert_eq!(
                preview.tracks[index].metadata.disc_number,
                Some((index + 1) as u32)
            );
        }
    }

    #[test]
    fn folder_delivery_matches_zip_entries_and_preserves_dotted_folder_names() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        fs::write(&source, b"same bytes").unwrap();
        let files = vec![
            ("01 - Song.mp3".into(), source.clone()),
            ("artwork/01.jpg".into(), source),
        ];
        let output = dir.path().join("Album.deluxe");
        fs::create_dir(&output).unwrap();
        fs::write(output.join("keep"), b"original").unwrap();
        let saved = write_folder(&files, &output, &Cancellation::default()).unwrap();
        assert_eq!(saved, dir.path().join("Album.deluxe (2)"));
        assert_eq!(fs::read(output.join("keep")).unwrap(), b"original");
        let zip = dir.path().join("output.zip");
        write_archive("Album", &files, &zip, &Cancellation::default()).unwrap();
        let mut archive = zip::ZipArchive::new(fs::File::open(zip).unwrap()).unwrap();
        for (relative, _) in &files {
            let mut expected = Vec::new();
            archive
                .by_name(&format!("Album/{relative}"))
                .unwrap()
                .read_to_end(&mut expected)
                .unwrap();
            assert_eq!(fs::read(saved.join(relative)).unwrap(), expected);
        }
        assert!(!fs::read_dir(dir.path()).unwrap().any(|entry| entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".jacket-export-")));
    }

    #[test]
    fn folder_delivery_cancellation_and_unsafe_paths_never_publish() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        fs::write(&source, b"audio").unwrap();
        let output = dir.path().join("Album");
        let cancel = Cancellation::default();
        cancel.cancel();
        assert!(matches!(
            write_folder(&[("song.mp3".into(), source.clone())], &output, &cancel),
            Err(EngineError::Cancelled)
        ));
        for relative in ["../escape", "/absolute", "artwork/../escape", "C:/escape"] {
            assert!(write_folder(
                &[(relative.into(), source.clone())],
                &output,
                &Cancellation::default()
            )
            .is_err());
        }
        assert!(!output.exists());
        assert_eq!(fs::read(&source).unwrap(), b"audio");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn folder_publication_does_not_replace_a_directory_created_after_name_selection() {
        let dir = tempfile::tempdir().unwrap();
        let staging = dir.path().join("staging");
        let output = dir.path().join("Album");
        fs::create_dir(&staging).unwrap();
        fs::write(staging.join("song"), b"audio").unwrap();
        assert_eq!(available_folder_path(&output), output);
        // Simulate another process winning after the availability check. Even
        // an empty directory must remain untouched by the publication syscall.
        fs::create_dir(&output).unwrap();
        assert!(publish_directory(&staging, &output).is_err());
        assert!(output.is_dir());
        assert_eq!(fs::read_dir(output).unwrap().count(), 0);
        assert_eq!(fs::read(staging.join("song")).unwrap(), b"audio");
    }

    #[test]
    fn simultaneous_folder_exports_choose_distinct_complete_destinations() {
        use std::sync::{Arc, Barrier};
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        fs::write(&source, b"audio").unwrap();
        let barrier = Arc::new(Barrier::new(4));
        let workers: Vec<_> = (0..4)
            .map(|_| {
                let barrier = barrier.clone();
                let source = source.clone();
                let output = dir.path().join("Album");
                thread::spawn(move || {
                    barrier.wait();
                    write_folder(
                        &[("song.mp3".into(), source)],
                        &output,
                        &Cancellation::default(),
                    )
                    .unwrap()
                })
            })
            .collect();
        let destinations: std::collections::HashSet<_> = workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect();
        assert_eq!(destinations.len(), 4);
        for output in destinations {
            assert_eq!(fs::read(output.join("song.mp3")).unwrap(), b"audio");
        }
    }

    #[test]
    #[cfg(unix)]
    fn folder_names_skip_dangling_links() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("Album");
        std::os::unix::fs::symlink(dir.path().join("missing"), &output).unwrap();
        let saved = write_folder(&[], &output, &Cancellation::default()).unwrap();
        assert_eq!(saved, dir.path().join("Album (2)"));
        assert!(output.symlink_metadata().unwrap().file_type().is_symlink());
    }

    #[test]
    fn artwork_normalization_keeps_small_sources_and_caps_large_dimensions() {
        let (Some(ffmpeg), Some(ffprobe)) = (
            crate::process::find_tool("ffmpeg"),
            crate::process::find_tool("ffprobe"),
        ) else {
            return;
        };
        let tools = Toolchain {
            yt_dlp: "unused".into(),
            ffmpeg,
            ffprobe,
            node: None,
        };
        let dir = tempfile::tempdir().expect("image conversion fixture");
        for ((width, height), (expected_width, expected_height)) in [
            ((544, 544), (544, 544)),
            ((641, 401), (641, 401)),
            ((3200, 1600), (2000, 1000)),
            ((1600, 3200), (1000, 2000)),
        ] {
            let source = dir.path().join("source.png");
            run(
                Command::new(&tools.ffmpeg)
                    .args([
                        "-hide_banner",
                        "-loglevel",
                        "error",
                        "-y",
                        "-f",
                        "lavfi",
                        "-i",
                        &format!("testsrc=size={width}x{height}"),
                        "-frames:v",
                        "1",
                        "-threads",
                        "1",
                    ])
                    .arg(&source),
                &Cancellation::default(),
                Duration::from_secs(10),
            )
            .expect("generated cover");
            let output = dir.path().join("normalized.jpg");
            normalize_artwork(
                &tools,
                &fs::read(source).unwrap(),
                dir.path(),
                &output,
                &Cancellation::default(),
            )
            .expect("normalized JPEG");
            let dimensions = run(
                Command::new(&tools.ffprobe)
                    .args([
                        "-v",
                        "error",
                        "-select_streams",
                        "v:0",
                        "-show_entries",
                        "stream=width,height",
                        "-of",
                        "csv=p=0",
                    ])
                    .arg(output),
                &Cancellation::default(),
                Duration::from_secs(10),
            )
            .expect("read normalized dimensions");
            assert_eq!(
                String::from_utf8_lossy(&dimensions).trim(),
                format!("{expected_width},{expected_height}")
            );
        }
    }

    #[test]
    fn cached_artwork_needs_no_http_client_and_respects_cancellation() {
        let dir = tempfile::tempdir().expect("image cache");
        let tools = Toolchain {
            yt_dlp: dir.path().join("unused-downloader"),
            ffmpeg: dir.path().join("unused-converter"),
            ffprobe: dir.path().join("unused-probe"),
            node: None,
        };
        let source = "https://i.ytimg.com/vi/fixture/cover.jpg";
        let path = artwork_cache_path(dir.path(), source);
        fs::write(&path, b"\xff\xd8image\xff\xd9").expect("cached image");

        let mut client = None;
        let cached = artwork(
            &tools,
            source,
            dir.path(),
            &mut client,
            &Cancellation::default(),
        )
        .expect("cached artwork");
        assert_eq!(cached, path);
        assert!(client.is_none());

        let cancel = Cancellation::default();
        cancel.cancel();
        assert!(matches!(
            artwork(&tools, source, dir.path(), &mut client, &cancel),
            Err(EngineError::Cancelled)
        ));
        assert!(client.is_none());
    }

    #[test]
    fn artwork_cache_requires_both_jpeg_markers() {
        let file = tempfile::NamedTempFile::new().expect("cache fixture");
        for bytes in [b"".as_slice(), b"\xff\xd8partial", b"not jpeg\xff\xd9"] {
            fs::write(file.path(), bytes).expect("incomplete image");
            assert!(!complete_jpeg(file.path()));
        }
        fs::write(file.path(), b"\xff\xd8image\xff\xd9").expect("complete image markers");
        assert!(complete_jpeg(file.path()));
    }

    #[test]
    #[cfg(unix)]
    fn failed_and_cancelled_cover_conversion_never_publish_partial_cache() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("conversion fixture");
        let images = dir.path().join("images");
        fs::create_dir(&images).expect("cache directory");
        let output = images.join("cover.jpg");
        let ffmpeg = dir.path().join("ffmpeg");
        let tools = Toolchain {
            yt_dlp: dir.path().join("unused-downloader"),
            ffmpeg: ffmpeg.clone(),
            ffprobe: dir.path().join("unused-probe"),
            node: None,
        };
        fs::write(
            &ffmpeg,
            "#!/bin/sh\nfor output do :; done\nprintf '\\377\\330partial' > \"$output\"\nexit 1\n",
        )
        .expect("failing converter");
        fs::set_permissions(&ffmpeg, fs::Permissions::from_mode(0o755))
            .expect("executable fixture");
        assert!(normalize_artwork(
            &tools,
            b"source",
            &images,
            &output,
            &Cancellation::default()
        )
        .is_err());
        assert!(!output.exists());
        assert_eq!(fs::read_dir(&images).expect("cache").count(), 0);

        let ready = dir.path().join("ready");
        fs::write(&ffmpeg, format!("#!/bin/sh\nfor output do :; done\nprintf '\\377\\330partial' > \"$output\"\ntouch '{}'\nsleep 30\n", ready.display())).expect("cancellable converter");
        let cancel = Cancellation::default();
        let worker_cancel = cancel.clone();
        let worker_images = images.clone();
        let worker_output = output.clone();
        let worker_tools = tools.clone();
        let worker = thread::spawn(move || {
            normalize_artwork(
                &worker_tools,
                b"source",
                &worker_images,
                &worker_output,
                &worker_cancel,
            )
        });
        let started = Instant::now();
        while !ready.exists() && started.elapsed() < Duration::from_secs(2) {
            thread::sleep(Duration::from_millis(5));
        }
        cancel.cancel();
        assert!(matches!(
            worker.join().expect("conversion worker"),
            Err(EngineError::Cancelled)
        ));
        assert!(
            ready.exists(),
            "the converter must have started writing before cancellation"
        );
        assert!(!output.exists());
        assert_eq!(fs::read_dir(&images).expect("cache").count(), 0);

        // A fresh retry replaces a cache fragment left by an older version.
        fs::write(&output, b"old partial image").expect("old incomplete cache");
        fs::write(&ffmpeg, "#!/bin/sh\nfor output do :; done\nprintf '\\377\\330complete\\377\\331' > \"$output\"\n").expect("successful converter");
        normalize_artwork(
            &tools,
            b"source",
            &images,
            &output,
            &Cancellation::default(),
        )
        .expect("fresh conversion");
        assert_eq!(
            fs::read(&output).expect("completed cache"),
            b"\xff\xd8complete\xff\xd9"
        );
        assert_eq!(fs::read_dir(&images).expect("cache").count(), 1);
    }

    #[test]
    fn sha256_keeps_the_existing_lowercase_receipt_format() {
        for (input, expected) in [
            (
                b"".as_slice(),
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                b"abc".as_slice(),
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
        ] {
            assert_eq!(hash_bytes(input), expected);
            let file = tempfile::NamedTempFile::new().unwrap();
            fs::write(file.path(), input).unwrap();
            assert_eq!(hash_file(file.path()).unwrap(), expected);
        }
    }

    #[test]
    fn recovery_distinguishes_network_failures_from_access_and_source_failures() {
        for detail in [
            "ERROR: unable to download video data: HTTP Error 403: Forbidden",
            "HTTP Error 503: Service Unavailable",
            "HTTP Error 507: Insufficient Storage",
            "The read operation timed out",
            "Connection reset by peer",
            "Temporary failure in name resolution",
            "IncompleteRead(200 bytes read, 500 more expected)",
        ] {
            assert!(
                transient_download_failure(&EngineError::Tool(detail.into())),
                "{detail}"
            );
        }
        for detail in [
            "HTTP Error 403: Sign in to confirm you're not a bot",
            "HTTP Error 503. This is a private video. Sign in if you have access.",
            "Video unavailable",
            "This video has been removed by the uploader",
            "This video is age-restricted",
            "Join this channel for members-only content",
            "This video is not available in your country",
            "HTTP Error 404: Not Found",
            "HTTP Error 401: Unauthorized",
            "Requested format is not available",
            "ffmpeg exited with code 1",
        ] {
            assert!(
                !transient_download_failure(&EngineError::Tool(detail.into())),
                "{detail}"
            );
        }
        assert!(transient_download_failure(&EngineError::Invalid(
            "Audio tool timed out; retry this item.".into()
        )));
        assert!(!transient_download_failure(&EngineError::Cancelled));
        assert!(!transient_download_failure(&EngineError::Io(
            std::io::Error::new(std::io::ErrorKind::NotFound, "Missing yt-dlp")
        )));
    }

    #[test]
    fn cancellation_interrupts_retry_delay_before_another_attempt() {
        let cancel = Cancellation::default();
        let worker_cancel = cancel.clone();
        let started = Instant::now();
        let mut attempts = 0;
        let mut worker = None;
        let outcome: Result<()> = download_with_recovery(
            &cancel,
            || {
                attempts += 1;
                Err(EngineError::Tool("HTTP Error 503".into()))
            },
            || {
                let worker_cancel = worker_cancel.clone();
                worker = Some(thread::spawn(move || {
                    thread::sleep(Duration::from_millis(75));
                    worker_cancel.cancel();
                }));
            },
        );
        worker.unwrap().join().unwrap();
        assert!(matches!(outcome, Err(EngineError::Cancelled)));
        assert_eq!(attempts, 1);
        assert!(started.elapsed() < Duration::from_millis(500));
    }

    #[cfg(unix)]
    fn recovery_fixture(script: &str) -> (tempfile::TempDir, Toolchain) {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let downloader = dir.path().join("yt-dlp");
        let probe = dir.path().join("ffprobe");
        fs::write(&downloader, format!("#!/bin/sh\nset -eu\n{script}")).unwrap();
        fs::write(&probe, "#!/bin/sh\nprintf 'aac\\n'\n").unwrap();
        for path in [&downloader, &probe] {
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let tools = Toolchain {
            yt_dlp: downloader,
            ffmpeg: dir.path().join("ffmpeg"),
            ffprobe: probe,
            node: None,
        };
        (dir, tools)
    }

    #[cfg(unix)]
    fn fixture_track(id: &str) -> Track {
        Track {
            id: id.into(),
            source_url: format!("https://www.youtube.com/watch?v={id}"),
            uploader: String::new(),
            duration: None,
            artwork_url: None,
            source_metadata: Metadata::default(),
            metadata: Metadata::default(),
        }
    }

    #[test]
    fn lookahead_skips_kept_tracks_and_repeated_source_cache_keys() {
        use crate::album_output::AlbumTrackPreview;

        let mut plan = fixture_plan();
        plan.tracks[1].source_url = " https://WWW.YOUTUBE.COM:443/watch?v=fixture ".into();
        assert!(next_source(&plan, 0, None).is_none());
        plan.tracks[1].source_url = "https://www.youtube.com/watch?v=second".into();
        assert!(next_source(&plan, 0, None).is_some());
        assert!(next_source(&plan, 1, None).is_none());
        let mut album = AlbumPreview {
            tracks: vec![
                AlbumTrackPreview {
                    name: String::new(),
                    state: AlbumTrackState::Add,
                    extension_provisional: false,
                };
                2
            ],
        };
        assert!(next_source(&plan, 0, Some(&album)).is_some());
        album.tracks[1].state = AlbumTrackState::Keep;
        assert!(next_source(&plan, 0, Some(&album)).is_none());
    }

    #[test]
    #[cfg(unix)]
    fn fresh_extraction_recovers_403_and_preserves_completed_and_partial_downloads() {
        let (dir, tools) = recovery_fixture(
            r#"
output=''
source_url=''
previous=''
retry_limits=0
socket_timeout=''
for argument do
    if [ "$previous" = '--output' ]; then output="$argument"; fi
    case "$previous" in
        --retries|--fragment-retries|--extractor-retries)
            [ "$argument" = '1' ]
            retry_limits=$((retry_limits + 1))
            ;;
        --socket-timeout) socket_timeout="$argument" ;;
    esac
    previous="$argument"
    source_url="$argument"
done
[ "$retry_limits" = 3 ]
[ "$socket_timeout" = 20 ]
case "$source_url" in
    https://www.youtube.com/watch?v=first|https://www.youtube.com/watch?v=second) ;;
    *) exit 2 ;;
esac
folder=${output%/*}
counter="$folder/attempts"
count=0
if [ -f "$counter" ]; then read -r count < "$counter"; fi
count=$((count + 1))
printf '%s\n' "$count" > "$counter"
if [ "$source_url" = 'https://www.youtube.com/watch?v=second' ] && [ "$count" = 1 ]; then
    printf 'keep partial data' > "$folder/source.aac.part"
    printf 'ERROR: HTTP Error 403: Forbidden\n' >&2
    exit 1
fi
if [ "$source_url" = 'https://www.youtube.com/watch?v=second' ]; then
    [ "$(cat "$folder/source.aac.part")" = 'keep partial data' ]
fi
printf 'audio fixture' > "$folder/source.aac"
printf '%s\n' "$folder/source.aac"
"#,
        );
        let cancel = Cancellation::default();
        let auth = AuthOptions::default();
        let mut retry_messages = 0;
        let first = acquire(
            &tools,
            &fixture_track("first"),
            &auth,
            dir.path(),
            &cancel,
            || panic!("Cached first track must not retry"),
        )
        .unwrap();
        let second = acquire(
            &tools,
            &fixture_track("second"),
            &auth,
            dir.path(),
            &cancel,
            || retry_messages += 1,
        )
        .unwrap();
        assert_eq!(retry_messages, 1);
        assert_eq!(
            fs::read_to_string(first.path.parent().unwrap().join("attempts"))
                .unwrap()
                .trim(),
            "1"
        );
        assert_eq!(
            fs::read_to_string(second.path.parent().unwrap().join("attempts"))
                .unwrap()
                .trim(),
            "2"
        );
        assert_eq!(fs::read(&first.path).unwrap(), b"audio fixture");
        assert_eq!(first.codec, "aac");
        for (id, expected, expected_attempts) in [("first", first, "1"), ("second", second, "2")] {
            let cached = acquire(
                &tools,
                &fixture_track(id),
                &auth,
                dir.path(),
                &cancel,
                || panic!("Completed download must be reused"),
            )
            .unwrap();
            assert_eq!(cached, expected);
            assert_eq!(
                fs::read_to_string(cached.path.parent().unwrap().join("attempts"))
                    .unwrap()
                    .trim(),
                expected_attempts
            );
        }
        assert_eq!(retry_messages, 1);
    }

    #[test]
    #[cfg(unix)]
    fn persistent_transient_failure_stops_after_three_extractions() {
        let (dir, tools) = recovery_fixture(
            r#"
counter=''
previous=''
for argument do
    if [ "$previous" = '--output' ]; then counter="${argument%/*}/attempts"; fi
    previous="$argument"
done
count=0
if [ -f "$counter" ]; then read -r count < "$counter"; fi
count=$((count + 1))
printf '%s\n' "$count" > "$counter"
printf 'ERROR: HTTP Error 502: Bad Gateway\n' >&2
exit 1
"#,
        );
        let track = fixture_track("failure");
        let mut retries = 0;
        let outcome = acquire(
            &tools,
            &track,
            &AuthOptions::default(),
            dir.path(),
            &Cancellation::default(),
            || retries += 1,
        );
        assert!(matches!(outcome, Err(EngineError::Tool(detail)) if detail.contains("502")));
        assert_eq!(retries, 2);
        let source = dir
            .path()
            .join("sources")
            .join(hash_bytes(track.source_url.as_bytes()));
        assert_eq!(
            fs::read_to_string(source.join("attempts")).unwrap().trim(),
            "3"
        );
        assert!(!source.join("receipt.json").exists());
    }

    #[test]
    #[cfg(unix)]
    fn access_failure_does_not_retry_or_write_a_completed_receipt() {
        let (dir, tools) = recovery_fixture(
            "printf 'ERROR: HTTP Error 403: Sign in to confirm your age\\n' >&2\nexit 1\n",
        );
        let outcome = acquire(
            &tools,
            &fixture_track("restricted"),
            &AuthOptions::default(),
            dir.path(),
            &Cancellation::default(),
            || panic!("Access errors cannot recover automatically"),
        );
        assert!(matches!(outcome, Err(EngineError::Tool(detail)) if detail.contains("Sign in")));
        let source = dir.path().join("sources").join(hash_bytes(
            fixture_track("restricted").source_url.as_bytes(),
        ));
        assert!(!source.join("receipt.json").exists());
    }

    #[test]
    fn components_cannot_escape_folders_and_preserve_unicode() {
        assert_eq!(sanitize_component(" ../Björk: Live\n "), ".._Björk_ Live");
        assert_eq!(sanitize_component(".."), "Untitled");
        assert!(sanitize_component(&"é".repeat(200)).len() <= 160);
    }

    #[test]
    fn archive_contains_portable_paths_and_rejects_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("song.mp3");
        fs::write(&file, b"fixture").unwrap();
        let zip = dir.path().join("result.zip");
        write_archive(
            "My mix",
            &[("01 - Song.mp3".into(), file.clone())],
            &zip,
            &Cancellation::default(),
        )
        .unwrap();
        let mut archive = zip::ZipArchive::new(fs::File::open(zip).unwrap()).unwrap();
        assert_eq!(
            archive.by_index(0).unwrap().name().unwrap(),
            "My mix/01 - Song.mp3"
        );
        assert!(write_archive(
            "My mix",
            &[("../escape".into(), file)],
            &dir.path().join("unsafe.zip"),
            &Cancellation::default()
        )
        .is_err());
        assert!(!dir.path().join("unsafe.zip").exists());
    }

    #[test]
    fn repeated_exports_keep_existing_archives_and_report_the_saved_filename() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("Album.zip");
        fs::write(&output, b"original").unwrap();
        fs::write(dir.path().join("Album (2).zip"), b"second").unwrap();
        let saved = write_archive("Album", &[], &output, &Cancellation::default()).unwrap();
        assert_eq!(saved, dir.path().join("Album (3).zip"));
        assert_eq!(fs::read(&output).unwrap(), b"original");
        assert_eq!(
            fs::read(dir.path().join("Album (2).zip")).unwrap(),
            b"second"
        );
        assert!(zip::ZipArchive::new(fs::File::open(saved).unwrap()).is_ok());
    }

    #[test]
    #[cfg(unix)]
    fn archive_names_skip_dangling_links() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("Album.zip");
        std::os::unix::fs::symlink(dir.path().join("missing"), &output).unwrap();
        assert_eq!(
            available_archive_path(&output),
            dir.path().join("Album (2).zip")
        );
    }

    #[test]
    fn cancellation_does_not_replace_an_existing_archive() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("existing.zip");
        fs::write(&output, b"original").unwrap();
        let cancel = Cancellation::default();
        cancel.cancel();
        assert!(write_archive("mix", &[], &output, &cancel).is_err());
        assert_eq!(fs::read(output).unwrap(), b"original");
    }
}
