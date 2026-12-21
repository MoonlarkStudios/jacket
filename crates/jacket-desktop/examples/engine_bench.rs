//! Offline timings for the review and export pipeline. Run with `mise run bench:engine`.

use audio_engine::{
    export_collection, preview_export, process, AudioFormat, AuthOptions, Cancellation,
    CollectionMode, Inspection, Metadata, Toolchain, Track,
};
use jacket_core::Review;
use jacket_desktop::{recovery, Desktop, DownloadDestination};
use sha2::{Digest, Sha256};
use std::{
    fs,
    hint::black_box,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn measure(label: &str, count: usize, mut sample: impl FnMut() -> Result<Duration>) -> Result<()> {
    sample()?; // Warm up once before measuring.
    let mut times = Vec::with_capacity(count);
    for _ in 0..count {
        times.push(sample()?);
    }
    times.sort_unstable();
    println!("{label}: median {:.3?} ({count} samples)", times[count / 2]);
    Ok(())
}

fn review(count: usize, mode: CollectionMode) -> Review {
    let tracks = (1..=count)
        .map(|index| {
            let id = format!("A{index:010}");
            let metadata = Metadata {
                title: format!("Synthetic track {index}"),
                artist: "Example artist".into(),
                album: "Example album".into(),
                album_artist: "Various artists".into(),
                track_number: Some(index as u32),
                disc_number: Some(1),
                release_year: Some(2025),
            };
            Track {
                source_url: format!("https://www.youtube.com/watch?v={id}"),
                artwork_url: (mode == CollectionMode::Collection)
                    .then(|| format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")),
                id,
                uploader: "Example uploader".into(),
                duration: Some(180.0),
                source_metadata: metadata.clone(),
                metadata,
            }
        })
        .collect();
    Review::new(
        Inspection {
            title: "Example".into(),
            source_url: "https://www.youtube.com/playlist?list=PLsynthetic".into(),
            suggested_mode: mode,
            artwork_url: None,
            album_release_year: None,
            tracks,
            warnings: Vec::new(),
        },
        AudioFormat::Compatible,
    )
}

fn planning(count: usize) -> Result<()> {
    let review = review(count, CollectionMode::Collection);
    measure(&format!("Plan {count} tracks"), 9, || {
        let start = Instant::now();
        let plan = black_box(review.plan(AuthOptions::default())?);
        let elapsed = start.elapsed();
        assert_eq!(plan.tracks.len(), count);
        Ok(elapsed)
    })?;

    let plan = review.plan(AuthOptions::default())?;
    measure(
        &format!("Preview {count} tracks with per-track art"),
        9,
        || {
            let start = Instant::now();
            let preview = black_box(preview_export(&plan)?);
            let elapsed = start.elapsed();
            assert_eq!(preview.files.len(), count * 2 + 2);
            Ok(elapsed)
        },
    )
}

fn desktop_queue(root: &Path) -> Result<()> {
    let desktop = Desktop::with_directories(
        root.join("data"),
        root.join("cache"),
        root.join("resources"),
        root.join("home"),
    )?;
    let history = desktop.data_directory().join("downloads");
    let mut song = review(1, CollectionMode::Collection);
    let stale = song.draft();
    let plan = song.plan(AuthOptions::default())?;
    for index in 0..1_000 {
        let id = format!("saved-{index:04}");
        let dir = history.join(&id);
        let output = root.join(&id);
        let mut recipe = recovery::Recovery::new(id, plan.clone(), output.to_string_lossy().into());
        recipe.review_identity = Some(song.identity());
        recipe.progress.stage = "complete".into();
        recipe.progress.completed = recipe.progress.total;
        // Seed standalone recipes without 1,000 durable commits during fixture setup.
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("recovery.json"), serde_json::to_vec(&recipe)?)?;
        song.detach();
    }
    let downloads = desktop.downloads()?;
    assert_eq!(downloads.len(), 1_000);
    assert!(downloads.iter().all(|item| item.saved()));

    measure("Queue one song with 1000 loaded downloads", 9, || {
        song.detach();
        let identity = song.identity();
        let destination = DownloadDestination::Picked(root.join("new-song"));
        let plan = plan.clone();
        let start = Instant::now();
        let item = desktop.queue_download(plan, destination, identity.clone())?;
        let elapsed = start.elapsed();
        assert!(item.waiting());
        assert_eq!(item.recipe.review_identity, Some(identity));
        assert!(history
            .join(&item.recipe.job_id)
            .join("recovery.json")
            .is_file());
        desktop.remove_download(&item.recipe.job_id)?;
        Ok(elapsed)
    })?;

    let draft = review(1_000, CollectionMode::Collection).draft();
    assert!(desktop.save_review(draft.clone())?);
    desktop.reconcile_downloads(&downloads)?;
    measure(
        "Reconcile 1000 retired downloads with a 1000-track draft",
        9,
        || {
            let start = Instant::now();
            desktop.reconcile_downloads(&downloads)?;
            Ok(start.elapsed())
        },
    )?;
    assert!(!desktop.save_review(stale)?);
    let restored = desktop.read_review()?.ok_or("Lost the unrelated draft")?;
    assert_eq!(restored.session_id, draft.session_id);
    assert_eq!(restored.revision, draft.revision);
    assert_eq!(
        restored.inspection.tracks.len(),
        draft.inspection.tracks.len()
    );
    Ok(())
}

fn cached_album(records: &Path) -> Result<()> {
    let fixture = tempfile::tempdir()?;
    let tools = Toolchain {
        // A cache miss must fail even if the user has a downloader installed.
        yt_dlp: fixture.path().join("downloader-disabled"),
        ffmpeg: process::find_tool("ffmpeg").ok_or("Install FFmpeg to benchmark exports")?,
        ffprobe: process::find_tool("ffprobe").ok_or("Install ffprobe to benchmark exports")?,
        node: None,
    };
    let tone = fixture.path().join("tone.m4a");
    let status = Command::new(&tools.ffmpeg)
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=180",
        ])
        .args(["-ac", "2", "-c:a", "aac", "-b:a", "160k"])
        .arg(&tone)
        .status()?;
    if !status.success() {
        return Err("FFmpeg could not generate the AAC fixture".into());
    }
    let cover = fixture.path().join("cover.jpg");
    image::RgbImage::new(900, 900).save(&cover)?;
    let mut plan = review(12, CollectionMode::Album).plan(AuthOptions::default())?;
    plan.shared_artwork_asset = Some("synthetic-cover".into());
    plan.shared_artwork_path = Some(cover);

    let sample = |checkpoints: bool| -> Result<Duration> {
        let job = tempfile::tempdir_in(fixture.path())?;
        for track in &plan.tracks {
            let key = hex::encode(Sha256::digest(track.source_url.as_bytes()));
            let slot = job.path().join("sources").join(key);
            fs::create_dir_all(&slot)?;
            let source = slot.join("source.m4a");
            fs::copy(&tone, &source)?;
            fs::write(slot.join("receipt.json"), serde_json::to_vec(&source)?)?;
        }
        let output = job.path().join("album");
        let mut record = recovery::Recovery::new(
            "album".into(),
            plan.clone(),
            output.to_string_lossy().into(),
        );
        let directory = records.join(&record.job_id);
        if checkpoints {
            record.progress.stage = "starting".into();
            record.save(&directory)?;
        }
        let mut saved = Ok(());
        let start = Instant::now();
        let result = export_collection(
            &tools,
            &plan,
            &output,
            job.path(),
            &Cancellation::default(),
            |progress| {
                if checkpoints && saved.is_ok() {
                    saved = record.record_progress(progress, &directory);
                }
            },
        )?;
        let elapsed = start.elapsed();
        saved?;
        if checkpoints {
            let restored = recovery::latest(records).ok_or("Missing progress checkpoint")?;
            assert_eq!(restored.progress.stage, "packaging");
            assert_eq!(restored.progress.completed, plan.tracks.len());
        }
        assert!(result.warnings.is_empty());
        assert_eq!(fs::read_dir(output)?.count(), plan.tracks.len() + 3);
        Ok(elapsed)
    };
    measure("Export 12 cached AAC tracks to a folder", 3, || {
        sample(false)
    })?;
    measure(
        "Export 12 cached AAC tracks with progress checkpoints",
        3,
        || sample(true),
    )
}

fn main() -> Result<()> {
    planning(1_000)?;
    planning(10_000)?;
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    fs::create_dir_all(&target)?;
    let fixture = tempfile::tempdir_in(target.canonicalize()?)?;
    desktop_queue(fixture.path())?;
    cached_album(&fixture.path().join("jobs"))
}
