//! Offline timings for the review and export pipeline. Run with `mise run bench:engine`.

use audio_engine::{
    export_collection, preview_export, process, AudioFormat, AuthOptions, Cancellation,
    CollectionMode, Inspection, Metadata, Toolchain, Track,
};
use jacket_core::Review;
use sha2::{Digest, Sha256};
use std::{
    fs,
    hint::black_box,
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

fn cached_album() -> Result<()> {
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

    measure("Export 12 cached AAC tracks to a folder", 3, || {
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
        let start = Instant::now();
        let result = export_collection(
            &tools,
            &plan,
            &output,
            job.path(),
            &Cancellation::default(),
            |_| {},
        )?;
        let elapsed = start.elapsed();
        assert!(result.warnings.is_empty());
        assert_eq!(fs::read_dir(output)?.count(), plan.tracks.len() + 3);
        Ok(elapsed)
    })
}

fn main() -> Result<()> {
    planning(1_000)?;
    planning(10_000)?;
    cached_album()
}
