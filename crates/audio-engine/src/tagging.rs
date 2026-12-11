//! Container-specific metadata policy. FFmpeg prepares audio and native covers;
//! Lofty writes canonical comment fields and Ogg picture blocks afterwards.
use crate::{Cancellation, EngineError, Metadata, Result};
use lofty::{
    config::WriteOptions,
    file::TaggedFileExt,
    picture::{Picture, PictureType},
    tag::{ItemKey, TagExt},
};
use ogg_pager::{Page, PageError, PageHeader, CONTAINS_LAST_PAGE_OF_BITSTREAM};
use std::{
    fs::File,
    io::{BufReader, Seek, SeekFrom, Write},
    path::Path,
};

/// FFmpeg 9.1 can round the final Vorbis packet up to a full block on stream
/// copy. The Ogg end granule tells the decoder how many samples to keep.
pub(crate) fn preserve_vorbis_end(
    source: &Path,
    output: &Path,
    cancel: &Cancellation,
) -> Result<()> {
    let Some((mut original, _)) = single_stream_end(source, cancel)? else {
        // Vorbis can also arrive in a different container, e.g. WebM.
        return Ok(());
    };
    let (mut end, previous) = single_stream_end(output, cancel)?
        .ok_or_else(|| EngineError::Invalid("Missing Ogg end page in prepared audio.".into()))?;
    let granule = original.header().abgp;
    if granule < previous || end.header().abgp <= granule {
        return Ok(());
    }
    // Remuxing can move page boundaries. Only trim when the final audio
    // bytes match and the original page checksum is valid.
    let checksum = original.header().checksum();
    original.gen_crc();
    if original.content().is_empty()
        || end.content().is_empty()
        || checksum != original.header().checksum()
        || !(end.content().ends_with(original.content())
            || original.content().ends_with(end.content()))
    {
        return Ok(());
    }
    end.header_mut().abgp = granule;
    end.gen_crc();
    cancel.check()?;
    let mut file = File::options().write(true).open(output)?;
    file.seek(SeekFrom::Start(end.header().start))?;
    file.write_all(&end.as_bytes())?;
    Ok(())
}

/// Read the last page and preceding sample position of a single Ogg stream.
/// Chained and multiplexed streams have independent sample positions.
fn single_stream_end(path: &Path, cancel: &Cancellation) -> Result<Option<(Page, u64)>> {
    let mut reader = BufReader::new(File::open(path)?);
    let size = reader.get_ref().metadata()?.len();
    let mut serial = None;
    let mut previous = 0;
    loop {
        cancel.check()?;
        let header = match PageHeader::read(&mut reader) {
            Ok(header) => header,
            Err(PageError::Io(error)) if error.kind() != std::io::ErrorKind::UnexpectedEof => {
                return Err(error.into());
            }
            Err(_) => return Ok(None),
        };
        if *serial.get_or_insert(header.stream_serial) != header.stream_serial {
            return Ok(None);
        }
        if header.header_type_flag() & CONTAINS_LAST_PAGE_OF_BITSTREAM != 0 {
            reader.seek(SeekFrom::Start(header.start))?;
            let page = Page::read(&mut reader).map_err(metadata_error)?;
            return Ok((page.end == size && header.abgp >= previous).then_some((page, previous)));
        }
        if header.abgp != u64::MAX {
            previous = header.abgp;
        }
        reader.seek_relative(header.content_size() as i64)?;
    }
}

fn metadata_error(error: impl std::error::Error) -> EngineError {
    let mut detail = error.to_string();
    let mut source = error.source();
    for _ in 0..3 {
        let Some(cause) = source else {
            break;
        };
        detail.push_str(&format!(": {cause}"));
        source = cause.source();
    }
    EngineError::Metadata(detail)
}

pub fn supports_embedded_artwork(ext: &str) -> bool {
    matches!(ext, "mp3" | "m4a" | "flac" | "opus" | "ogg")
}

pub fn embedded_metadata(metadata: &Metadata, ext: &str) -> Metadata {
    let mut embedded = metadata.clone();
    if ext == "wav" {
        embedded.album_artist.clear();
        embedded.disc_number = None;
    }
    embedded
}

pub fn metadata_warnings(metadata: &Metadata, ext: &str) -> Vec<String> {
    if ext != "wav" {
        return Vec::new();
    }
    let mut fields = Vec::new();
    if !metadata.album_artist.is_empty() {
        fields.push("album artist");
    }
    if metadata.disc_number.is_some() {
        fields.push("disc number");
    }
    if fields.is_empty() {
        return Vec::new();
    }
    vec![format!("WAV cannot embed {} for “{}” with the current RIFF tagging profile. These values remain in the manifest. Use M4A / MP3 to retain them in the audio file.", fields.join(" and "), metadata.title)]
}

pub fn finish_tags(
    path: &Path,
    ext: &str,
    source_url: &str,
    cover: Option<&Path>,
    cancel: &Cancellation,
) -> Result<()> {
    cancel.check()?;
    if ext == "wav" {
        return Ok(());
    }
    let mut file = lofty::read_from_path(path).map_err(metadata_error)?;
    let tag = file
        .primary_tag_mut()
        .ok_or_else(|| EngineError::Invalid(format!("No writable primary tag in {ext} output")))?;
    if !tag.insert_text(ItemKey::Comment, source_url.to_owned()) {
        return Err(EngineError::Invalid(format!(
            "Source comments are unsupported in {ext}"
        )));
    }
    if matches!(ext, "opus" | "ogg") {
        // Do not put image bytes on a command line: large covers can exceed
        // OS argument limits. Lofty writes METADATA_BLOCK_PICTURE in the file.
        if let Some(cover) = cover {
            let mut picture =
                Picture::from_reader(&mut File::open(cover)?).map_err(metadata_error)?;
            picture.set_pic_type(PictureType::CoverFront);
            picture.set_description(Some("Cover".into()));
            tag.remove_picture_type(PictureType::CoverFront);
            tag.push_picture(picture);
        }
    }
    cancel.check()?;
    tag.save_to_path(path, WriteOptions::default().use_id3v23(false))
        .map_err(metadata_error)?;
    cancel.check()
}

#[cfg(test)]
mod tests {
    use super::{preserve_vorbis_end, Cancellation, EngineError};
    use ogg_pager::{paginate, CONTAINS_FIRST_PAGE_OF_BITSTREAM, CONTAINS_LAST_PAGE_OF_BITSTREAM};
    use std::fs;

    fn page(serial: u32, granule: u64, bytes: &[u8]) -> Vec<u8> {
        let flags = if granule == 0 {
            CONTAINS_FIRST_PAGE_OF_BITSTREAM
        } else {
            CONTAINS_LAST_PAGE_OF_BITSTREAM
        };
        let mut page = paginate([bytes], serial, granule, flags).unwrap().remove(0);
        page.header_mut().sequence_number = u32::from(granule != 0);
        page.gen_crc();
        page.as_bytes()
    }

    #[test]
    fn restores_vorbis_trim_without_replacing_remuxed_pages_or_serial_numbers() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        let output = dir.path().join("tagged.ogg");
        let input = [page(1, 0, b"old"), page(1, 11025, b"audio")].concat();
        let remux = |granule| [page(2, 0, b"new tags"), page(2, granule, b"audio")].concat();
        fs::write(&source, &input).unwrap();
        fs::write(&output, remux(11264)).unwrap();
        preserve_vorbis_end(&source, &output, &Cancellation::default()).unwrap();
        assert_eq!(fs::read(output).unwrap(), remux(11025));
        assert_eq!(fs::read(source).unwrap(), input);
    }

    #[test]
    fn leaves_unrelated_or_unverified_streams_alone() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        let output = dir.path().join("tagged.ogg");
        let remux = [page(2, 0, b"tags"), page(2, 11264, b"audio")].concat();
        fs::write(&output, &remux).unwrap();
        let mut damaged = page(1, 11025, b"audio");
        damaged[6] ^= 1; // Change the granule without updating the checksum.
        for input in [
            b"another container".to_vec(),
            [page(1, 0, b"tags"), page(2, 11025, b"audio")].concat(),
            [page(1, 11025, b"audio"), page(2, 11025, b"audio")].concat(),
            [page(1, 0, b"tags"), page(1, 11025, b"different")].concat(),
            [page(1, 0, b"tags"), damaged].concat(),
        ] {
            fs::write(&source, input).unwrap();
            preserve_vorbis_end(&source, &output, &Cancellation::default()).unwrap();
            assert_eq!(fs::read(&output).unwrap(), remux);
        }
        let cancel = Cancellation::default();
        cancel.cancel();
        assert!(matches!(
            preserve_vorbis_end(&source, &output, &cancel),
            Err(EngineError::Cancelled)
        ));
    }
}
