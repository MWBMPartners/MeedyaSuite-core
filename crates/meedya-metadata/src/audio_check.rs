// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Where a file's audio is, apart from its tags, so that a save can prove it
// did not change it, and clean-up can tell a whole file from half of one.
//
// A format not understood here, or a file whose structure does not add up, is
// an error: a save is then refused, and clean-up keeps what it was judging.
//
// | Format | What must stay the same |
// |---|---|
// | MP4 | the media boxes, every chunk offset's target (`media_check`) |
// | FLAC | stream info, seek table, cue sheet, application blocks, frames |
// | MP3, AAC (ADTS), WavPack, Monkey's Audio, Musepack | everything between the tags at the start and at the end |
// | WAV | the `fmt `, `fact` and `data` chunks |
// | AIFF | the `COMM` and `SSND` chunks |
// | Ogg Vorbis, Opus, Speex | every packet but the comment packet, and each stream's last position |

use std::collections::hash_map::DefaultHasher;
use std::fs::File;
use std::hash::Hasher;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use crate::media_check::{hash_of, MediaMap};
use crate::safe_save::StepError;

/// A file's audio, ready to compare.
#[derive(Debug)]
pub(crate) enum Audio {
    Mp4(MediaMap),
    /// Lengths and hashes of the parts that must not change.
    Parts(Vec<(u64, u64)>),
}

impl Audio {
    pub(crate) fn same(&self, after: &Audio) -> bool {
        match (self, after) {
            (Self::Mp4(a), Self::Mp4(b)) => a.check_unchanged(b).is_ok(),
            (Self::Parts(a), Self::Parts(b)) => a == b,
            _ => false,
        }
    }
}

type Checked<T> = Result<T, String>;

fn io_reason(error: io::Error) -> String {
    match error.kind() {
        io::ErrorKind::UnexpectedEof => "the file ends early".into(),
        _ => error.to_string(),
    }
}

struct Source {
    file: File,
    len: u64,
}

impl Source {
    fn bytes(&mut self, at: u64, count: usize) -> Checked<Vec<u8>> {
        let mut buffer = vec![0; count];
        self.file.seek(SeekFrom::Start(at)).map_err(io_reason)?;
        self.file.read_exact(&mut buffer).map_err(io_reason)?;
        Ok(buffer)
    }

    /// Whether `text` is at `at`.
    fn is_at(&mut self, at: u64, text: &[u8]) -> bool {
        at + text.len() as u64 <= self.len && self.bytes(at, text.len()).is_ok_and(|b| b == text)
    }

    fn part(&mut self, start: u64, len: u64) -> Checked<(u64, u64)> {
        if start.checked_add(len).is_none_or(|end| end > self.len) {
            return Err("the file ends early".into());
        }
        let hash = hash_of(&mut self.file, start, len).map_err(|e| match e {
            StepError::Io(e) => io_reason(e),
            StepError::Other(reason) | StepError::Refused(reason) => reason,
        })?;
        Ok((len, hash))
    }
}

/// Read the audio of a file.
pub(crate) fn read(path: &Path) -> Checked<Audio> {
    let mut file = File::open(path).map_err(io_reason)?;
    let len = file.seek(SeekFrom::End(0)).map_err(io_reason)?;
    let mut source = Source { file, len };

    if source.is_at(4, b"ftyp") {
        let map = MediaMap::read(path).map_err(|e| match e {
            StepError::Io(e) => io_reason(e),
            StepError::Other(reason) | StepError::Refused(reason) => reason,
        })?;
        return match map.is_whole() {
            true => Ok(Audio::Mp4(map)),
            false => Err("the MP4 file is incomplete".into()),
        };
    }

    let start = after_leading_tags(&mut source)?;
    let parts = if source.is_at(start, b"fLaC") {
        flac(&mut source, start)?
    } else if source.is_at(start, b"OggS") {
        ogg(path, start)?
    } else if source.is_at(start, b"RIFF") && source.is_at(start + 8, b"WAVE") {
        chunks(
            &mut source,
            start,
            u32::from_le_bytes,
            &[b"fmt ", b"fact", b"data"],
            b"data",
        )?
    } else if source.is_at(start, b"FORM")
        && (source.is_at(start + 8, b"AIFF") || source.is_at(start + 8, b"AIFC"))
    {
        chunks(
            &mut source,
            start,
            u32::from_be_bytes,
            &[b"COMM", b"SSND"],
            b"SSND",
        )?
    } else {
        stream(&mut source, start)?
    };
    Ok(Audio::Parts(parts))
}

fn syncsafe(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0, |n, b| (n << 7) | u64::from(b & 0x7f))
}

/// Skip ID3v2 tags at the start of a file.
fn after_leading_tags(source: &mut Source) -> Checked<u64> {
    let mut at = 0;
    while source.is_at(at, b"ID3") {
        let header = source.bytes(at, 10)?;
        let footer = if header[5] & 0x10 != 0 { 10 } else { 0 };
        at += 10 + syncsafe(&header[6..10]) + footer;
        if at > source.len {
            return Err("the tag at the start is longer than the file".into());
        }
    }
    Ok(at)
}

/// Where the tags at the end of a file begin.
fn before_trailing_tags(source: &mut Source, start: u64) -> Checked<u64> {
    let mut end = source.len;
    loop {
        let room = end - start;
        let mut tag = 0;
        if room >= 128 && source.is_at(end - 128, b"TAG") {
            tag = 128;
            if room >= 128 + 227 && source.is_at(end - 128 - 227, b"TAG+") {
                tag += 227;
            }
        } else if room >= 32 && source.is_at(end - 32, b"APETAGEX") {
            let footer = source.bytes(end - 32, 32)?;
            let size = u64::from(u32::from_le_bytes(
                footer[12..16].try_into().unwrap_or_default(),
            ));
            let header = if footer[23] & 0x80 != 0 { 32 } else { 0 };
            tag = size + header;
        } else if room >= 15 && source.is_at(end - 9, b"LYRICS200") {
            let size = source.bytes(end - 15, 6)?;
            let size: u64 = std::str::from_utf8(&size)
                .ok()
                .and_then(|s| s.parse().ok())
                .ok_or("a damaged lyrics tag")?;
            tag = size + 15;
        } else if room >= 20 && source.is_at(end - 10, b"3DI") {
            let footer = source.bytes(end - 10, 10)?;
            tag = syncsafe(&footer[6..10]) + 20;
        }
        if tag == 0 {
            return Ok(end);
        }
        if tag > room {
            return Err("a tag at the end is longer than the file".into());
        }
        end -= tag;
    }
}

/// Formats whose audio is one run between the tags.
fn stream(source: &mut Source, mut start: u64) -> Checked<Vec<(u64, u64)>> {
    // Padding some tools leave after a tag.
    let mut skipped = 0;
    while start < source.len && skipped < 1 << 20 && source.bytes(start, 1)? == [0] {
        start += 1;
        skipped += 1;
    }
    let head = source.bytes(start, 4).map_err(|_| "no audio found")?;
    let known = [&b"wvpk"[..], b"MAC ", b"MPCK"].contains(&head.as_slice())
        || head.starts_with(b"MP+")
        // The frame sync of MPEG audio and of ADTS.
        || (head[0] == 0xff && head[1] & 0xe0 == 0xe0);
    if !known {
        return Err("the audio data of this format cannot be verified".into());
    }
    let end = before_trailing_tags(source, start)?;
    Ok(vec![source.part(start, end - start)?])
}

fn flac(source: &mut Source, start: u64) -> Checked<Vec<(u64, u64)>> {
    let mut at = start + 4;
    let mut parts = Vec::new();
    loop {
        let header = source.bytes(at, 4)?;
        let len = u64::from(u32::from_be_bytes([0, header[1], header[2], header[3]]));
        let kind = header[0] & 0x7f;
        // Stream info, application data, seek table and cue sheet; not
        // padding, comments or pictures, which are tags.
        if [0, 2, 3, 5].contains(&kind) {
            let (len, hash) = source.part(at + 4, len)?;
            parts.push((len, hash ^ u64::from(kind)));
        }
        at += 4 + len;
        if at > source.len {
            return Err("the file ends early".into());
        }
        if header[0] & 0x80 != 0 {
            break;
        }
    }
    let end = before_trailing_tags(source, at)?;
    if end <= at {
        return Err("no audio found".into());
    }
    parts.push(source.part(at, end - at)?);
    Ok(parts)
}

/// RIFF and AIFF: the chunks that hold the audio and its description.
fn chunks(
    source: &mut Source,
    start: u64,
    number: fn([u8; 4]) -> u32,
    wanted: &[&[u8; 4]],
    needed: &[u8; 4],
) -> Checked<Vec<(u64, u64)>> {
    let mut at = start + 12;
    let mut parts = Vec::new();
    let mut found = false;
    while at + 8 <= source.len {
        let header = source.bytes(at, 8)?;
        let len = u64::from(number(header[4..8].try_into().unwrap_or_default()));
        if at + 8 + len > source.len {
            return Err("the file ends early".into());
        }
        if let Some(kind) = wanted.iter().find(|k| header[..4] == k[..]) {
            let (len, hash) = source.part(at + 8, len)?;
            parts.push((len, hash ^ u64::from(u32::from_be_bytes(**kind))));
            found |= *kind == needed;
        }
        // Chunks start on even offsets.
        at += 8 + len + (len & 1);
    }
    match found {
        true => Ok(parts),
        false => Err("no audio found".into()),
    }
}

/// One logical stream of an Ogg file.
struct OggStream {
    serial: u32,
    packets: u64,
    /// The packet being gathered: its length, hash and first bytes.
    len: u64,
    hash: DefaultHasher,
    head: Vec<u8>,
    position: u64,
    kept: Vec<(u64, u64)>,
}

fn ogg(path: &Path, start: u64) -> Checked<Vec<(u64, u64)>> {
    let mut file = BufReader::new(File::open(path).map_err(io_reason)?);
    file.seek(SeekFrom::Start(start)).map_err(io_reason)?;
    let mut streams: Vec<OggStream> = Vec::new();
    loop {
        let mut header = [0; 27];
        let mut got = 0;
        while got < header.len() {
            match file.read(&mut header[got..]).map_err(io_reason)? {
                0 => break,
                n => got += n,
            }
        }
        if got == 0 {
            break;
        }
        if got < header.len() || &header[..4] != b"OggS" {
            return Err("a damaged or incomplete Ogg page".into());
        }
        let position = u64::from_le_bytes(header[6..14].try_into().unwrap_or_default());
        let serial = u32::from_le_bytes(header[14..18].try_into().unwrap_or_default());
        let mut table = vec![0; usize::from(header[26])];
        file.read_exact(&mut table).map_err(io_reason)?;
        let index = match streams.iter().position(|s| s.serial == serial) {
            Some(index) => index,
            None => {
                streams.push(OggStream {
                    serial,
                    packets: 0,
                    len: 0,
                    hash: DefaultHasher::new(),
                    head: Vec::new(),
                    position: 0,
                    kept: Vec::new(),
                });
                streams.len() - 1
            }
        };
        let stream = &mut streams[index];
        // All ones: no packet ends on this page.
        if position != u64::MAX {
            stream.position = position;
        }
        for &segment in &table {
            let mut data = vec![0; usize::from(segment)];
            file.read_exact(&mut data).map_err(io_reason)?;
            let room = 8usize.saturating_sub(stream.head.len());
            stream.head.extend(data.iter().take(room));
            stream.len += u64::from(segment);
            stream.hash.write(&data);
            if segment < 255 {
                if stream.packets == 0 {
                    let known = [&b"\x01vorbis"[..], b"OpusHead", b"Speex   "]
                        .iter()
                        .any(|k| stream.head.starts_with(k));
                    if !known {
                        return Err("the audio data of this Ogg stream cannot be verified".into());
                    }
                }
                // The second packet holds the comments.
                if stream.packets != 1 {
                    stream.kept.push((stream.len, stream.hash.finish()));
                }
                stream.packets += 1;
                stream.len = 0;
                stream.hash = DefaultHasher::new();
                if stream.packets <= 1 {
                    stream.head.clear();
                }
            }
        }
    }
    let mut parts = Vec::new();
    for stream in streams {
        if stream.len != 0 || stream.packets < 3 {
            return Err("an incomplete Ogg stream".into());
        }
        parts.push((u64::from(stream.serial), stream.position));
        parts.extend(stream.kept);
    }
    match parts.is_empty() {
        true => Err("no audio found".into()),
        false => Ok(parts),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILES: [(&str, &[u8]); 9] = [
        ("m4a", include_bytes!("../tests/fixtures/silence.m4a")),
        ("flac", include_bytes!("../tests/fixtures/tone.flac")),
        ("mp3", include_bytes!("../tests/fixtures/tone.mp3")),
        ("aac", include_bytes!("../tests/fixtures/tone.aac")),
        ("wv", include_bytes!("../tests/fixtures/tone.wv")),
        ("wav", include_bytes!("../tests/fixtures/tone.wav")),
        ("aiff", include_bytes!("../tests/fixtures/tone.aiff")),
        ("ogg", include_bytes!("../tests/fixtures/tone.ogg")),
        ("opus", include_bytes!("../tests/fixtures/tone.opus")),
    ];

    fn audio(bytes: &[u8]) -> Checked<Audio> {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), bytes).unwrap();
        read(file.path())
    }

    #[test]
    fn changed_audio_is_seen_in_every_format() {
        for (name, bytes) in FILES {
            let whole = audio(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(whole.same(&audio(bytes).unwrap()), "{name}");
            // A byte well inside the audio.
            let mut changed = bytes.to_vec();
            let at = match name {
                "m4a" => bytes.windows(4).position(|w| w == b"mdat").unwrap() + 6,
                _ => bytes.len() - 40,
            };
            changed[at] ^= 1;
            assert!(
                audio(&changed).map_or(true, |c| !whole.same(&c)),
                "{name}: a changed byte was not seen"
            );
        }
    }

    #[test]
    fn half_a_file_is_never_taken_for_the_whole() {
        for (name, bytes) in FILES {
            let whole = audio(bytes).unwrap();
            for end in [0, 3, bytes.len() / 4, bytes.len() / 2, bytes.len() - 1] {
                assert!(
                    audio(&bytes[..end]).map_or(true, |c| !whole.same(&c)),
                    "{name}: {end} bytes"
                );
            }
        }
    }

    #[test]
    fn what_is_not_understood_is_refused() {
        for bytes in [
            &b"not audio at all, just some text"[..],
            b"\x1a\x45\xdf\xa3 a Matroska file",
            b"",
        ] {
            assert!(audio(bytes).is_err());
        }
    }
}
