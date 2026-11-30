// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Proof that a tag save left an MP4 file's audio and video reachable.
//
// Tags sit in `moov`; the media sits in one or more `mdat` boxes. When the
// tags change size the media may move, and every track's chunk offsets
// (`stco`, 32-bit, or `co64`, 64-bit) must move with it. So a save is
// accepted only if the media bytes are identical and every chunk offset
// still points at the same byte of the same `mdat`. `mp4ameta` shifts 32-bit
// offsets without checking for overflow; a wrapped offset fails this test.

use std::collections::hash_map::DefaultHasher;
use std::fs::File;
use std::hash::Hasher;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::safe_save::StepError;

/// One top-level `mdat` box.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MediaBox {
    /// Offset of its content in the file.
    start: u64,
    len: u64,
    hash: u64,
}

/// One track's chunk offset table.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Offsets {
    /// `co64` rather than `stco`.
    wide: bool,
    values: Vec<u64>,
}

/// Where the media of an MP4 file is and what points at it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct MediaMap {
    media: Vec<MediaBox>,
    tracks: Vec<Offsets>,
    /// Positions of the `moov` boxes. A tag change moves what follows one.
    movies: Vec<u64>,
    /// Positions of the movie fragments (`moof`).
    fragments: Vec<u64>,
    /// Some fragment index holds positions counted from the start of the file
    /// (`tfhd` base data offset, or `mfra`). Nothing rewrites those.
    absolute_fragment_positions: bool,
}

fn refuse(reason: &str) -> StepError {
    StepError::Refused(reason.into())
}

impl MediaMap {
    pub(crate) fn read(path: &Path) -> Result<Self, StepError> {
        let mut file = File::open(path)?;
        let end = file.seek(SeekFrom::End(0))?;
        let mut map = Self::default();
        map.walk(&mut file, 0, end, None)?;
        Ok(map)
    }

    /// Read the boxes between `at` and `end`, the content of a `parent` box
    /// (`None` for the file itself). Only the real nesting is followed, so the
    /// depth cannot exceed five boxes
    /// (`moov/trak/mdia/minf/stbl`); a box found inside the wrong box, or a
    /// container inside itself, means the file is damaged.
    fn walk(
        &mut self,
        file: &mut File,
        mut at: u64,
        end: u64,
        parent: Option<&[u8; 4]>,
    ) -> Result<(), StepError> {
        let damaged = || refuse("the file structure is damaged");
        while at + 8 <= end {
            file.seek(SeekFrom::Start(at))?;
            let mut head = [0; 8];
            file.read_exact(&mut head)?;
            let mut size = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
            let mut header = 8;
            if size == 1 {
                if end - at < 16 {
                    return Err(damaged());
                }
                let mut long = [0; 8];
                file.read_exact(&mut long)?;
                size = u64::from_be_bytes(long);
                header = 16;
            } else if size == 0 {
                size = end - at;
            }
            if size < header || size > end - at {
                return Err(damaged());
            }
            let (content, len) = (at + header, size - header);
            let kind = [head[4], head[5], head[6], head[7]];
            // The box each container of interest belongs in.
            let home: Option<Option<&[u8; 4]>> = match &kind {
                b"moov" | b"moof" => Some(None),
                b"trak" => Some(Some(b"moov")),
                b"mdia" => Some(Some(b"trak")),
                b"minf" => Some(Some(b"mdia")),
                b"stbl" => Some(Some(b"minf")),
                b"traf" => Some(Some(b"moof")),
                _ => None,
            };
            if let Some(home) = home {
                if home != parent {
                    return Err(damaged());
                }
                match &kind {
                    b"moov" => self.movies.push(at),
                    b"moof" => self.fragments.push(at),
                    _ => {}
                }
                self.walk(file, content, at + size, Some(&kind))?;
                at += size;
                continue;
            }
            match &kind {
                b"mdat" if parent.is_none() => {
                    let hash = hash_of(file, content, len)?;
                    self.media.push(MediaBox {
                        start: content,
                        len,
                        hash,
                    });
                }
                b"mfra" if parent.is_none() => self.absolute_fragment_positions = true,
                b"stco" | b"co64" if parent == Some(b"stbl") => {
                    let wide = &kind == b"co64";
                    let width: u64 = if wide { 8 } else { 4 };
                    if len < 8 {
                        return Err(damaged());
                    }
                    file.seek(SeekFrom::Start(content + 4))?;
                    let mut count = [0; 4];
                    file.read_exact(&mut count)?;
                    let bytes = u64::from(u32::from_be_bytes(count)) * width;
                    if bytes > len - 8 {
                        return Err(damaged());
                    }
                    let mut table = vec![0; bytes as usize];
                    file.read_exact(&mut table)?;
                    let values = table
                        .chunks_exact(width as usize)
                        .map(|c| c.iter().fold(0, |v, b| (v << 8) | u64::from(*b)))
                        .collect();
                    self.tracks.push(Offsets { wide, values });
                }
                b"tfhd" if parent == Some(b"traf") && len >= 4 => {
                    file.seek(SeekFrom::Start(content))?;
                    let mut flags = [0; 4];
                    file.read_exact(&mut flags)?;
                    if flags[3] & 1 != 0 {
                        self.absolute_fragment_positions = true;
                    }
                }
                _ => {}
            }
            at += size;
        }
        Ok(())
    }

    /// Everything that can be answered from the original, asked before a file
    /// is changed **in place**, where there is no copy to check first.
    /// `growth` is the most the tags can grow by.
    pub(crate) fn check_before_writing(&self, growth: u64) -> Result<(), StepError> {
        // Media present, and every offset pointing into it.
        self.check_unchanged(self)?;
        let &[movie] = self.movies.as_slice() else {
            return Err(refuse("the file does not hold exactly one `moov` box"));
        };
        // Only what follows `moov` moves when the tags change size.
        if self.absolute_fragment_positions && self.fragments.iter().any(|f| *f > movie) {
            return Err(refuse(FRAGMENTS));
        }
        for track in &self.tracks {
            let moving = |v: &&u64| **v > movie;
            // The tag writer shifts a table's offsets in one pass, which is
            // only right if they rise or all lie on the same side.
            let moved = track.values.iter().filter(moving).count();
            if moved != 0 && moved != track.values.len() && !track.values.is_sorted() {
                return Err(refuse(
                    "the chunk offsets are in an order that cannot be moved",
                ));
            }
            let overflows = track
                .values
                .iter()
                .filter(moving)
                .any(|v| v.saturating_add(growth) > u64::from(u32::MAX));
            if !track.wide && overflows {
                return Err(refuse(TOO_LARGE));
            }
        }
        Ok(())
    }

    /// Confirm that `after` holds the same media as `self`, still reachable.
    pub(crate) fn check_unchanged(&self, after: &Self) -> Result<(), StepError> {
        let changed = || refuse("the audio or video data changed");
        if self.media.is_empty() || self.media.len() != after.media.len() {
            return Err(changed());
        }
        let same = |(a, b): (&MediaBox, &MediaBox)| a.len == b.len && a.hash == b.hash;
        if !self.media.iter().zip(&after.media).all(same) {
            return Err(changed());
        }

        if self.tracks.len() != after.tracks.len() {
            return Err(refuse("a track's chunk table appeared or disappeared"));
        }
        for (old, new) in self.tracks.iter().zip(&after.tracks) {
            if old.values.len() != new.values.len() {
                return Err(refuse("a track's chunk table changed length"));
            }
            for (&was, &is) in old.values.iter().zip(&new.values) {
                // Which media box it pointed into, and how far in.
                let (index, into) = self
                    .media
                    .iter()
                    .enumerate()
                    .find(|(_, m)| was >= m.start && was - m.start <= m.len)
                    .map(|(i, m)| (i, was - m.start))
                    .ok_or_else(|| {
                        refuse("a chunk offset points outside the media, so it cannot be checked")
                    })?;
                let expected = after.media[index].start + into;
                if !new.wide && expected > u64::from(u32::MAX) {
                    return Err(refuse(TOO_LARGE));
                }
                if is != expected {
                    return Err(refuse(
                        "a chunk offset no longer points at its audio or video",
                    ));
                }
            }
        }

        if self.fragments.len() != after.fragments.len()
            || (self.absolute_fragment_positions && self.fragments != after.fragments)
        {
            return Err(refuse(FRAGMENTS));
        }
        Ok(())
    }
}

const FRAGMENTS: &str = "this fragmented file records positions that cannot be moved";

const TOO_LARGE: &str = "the file is too large for its 32-bit chunk offsets to move";

fn hash_of(file: &mut File, start: u64, len: u64) -> Result<u64, StepError> {
    file.seek(SeekFrom::Start(start))?;
    let mut hasher = DefaultHasher::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut remaining = len;
    while remaining > 0 {
        let n = remaining.min(buffer.len() as u64) as usize;
        file.read_exact(&mut buffer[..n])?;
        hasher.write(&buffer[..n]);
        remaining -= n as u64;
    }
    Ok(hasher.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
        let mut b = (content.len() as u32 + 8).to_be_bytes().to_vec();
        b.extend(kind);
        b.extend(content);
        b
    }

    fn table(wide: bool, values: &[u64]) -> Vec<u8> {
        let mut c = vec![0; 4];
        c.extend((values.len() as u32).to_be_bytes());
        for v in values {
            if wide {
                c.extend(v.to_be_bytes());
            } else {
                c.extend((*v as u32).to_be_bytes());
            }
        }
        [b"stbl", b"minf", b"mdia", b"trak"].iter().fold(
            boxed(if wide { b"co64" } else { b"stco" }, &c),
            |inner, k| boxed(k, &inner),
        )
    }

    /// A file of `moov` (one table per track), `padding`, then two `mdat`s.
    /// Offsets are given as (media box, bytes into it).
    fn movie(wide: bool, padding: usize, tracks: &[&[(usize, u64)]], skew: u64) -> MediaMap {
        let size: usize = tracks
            .iter()
            .map(|t| table(wide, &vec![0; t.len()]).len())
            .sum::<usize>()
            + 8;
        let first = (size + padding + 8 + 8) as u64;
        let starts = [first, first + 4 + 8];
        let mut moov = Vec::new();
        for t in tracks {
            let values: Vec<u64> = t.iter().map(|(m, i)| starts[*m] + i + skew).collect();
            moov.extend(table(wide, &values));
        }
        let mut bytes = boxed(b"moov", &moov);
        bytes.extend(boxed(b"free", &vec![0; padding]));
        bytes.extend(boxed(b"mdat", b"AAAA"));
        bytes.extend(boxed(b"mdat", b"BBBB"));
        read(&bytes)
    }

    fn read(bytes: &[u8]) -> MediaMap {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), bytes).unwrap();
        MediaMap::read(file.path()).unwrap()
    }

    const TRACKS: &[&[(usize, u64)]] = &[&[(0, 0), (1, 2)], &[(0, 3), (1, 0)]];

    #[test]
    fn offsets_that_followed_the_media_pass() {
        for wide in [false, true] {
            let before = movie(wide, 0, TRACKS, 0);
            before
                .check_unchanged(&movie(wide, 100, TRACKS, 0))
                .unwrap();
        }
    }

    #[test]
    fn offsets_that_did_not_follow_are_refused() {
        let before = movie(false, 0, TRACKS, 0);
        assert!(before
            .check_unchanged(&movie(false, 100, TRACKS, 1))
            .is_err());
        // Left where they were although the media moved.
        let mut stale = movie(false, 100, TRACKS, 0);
        stale.tracks = before.tracks.clone();
        assert!(before.check_unchanged(&stale).is_err());
        // Into the other media box.
        let swapped: &[&[(usize, u64)]] = &[&[(1, 0), (1, 2)], &[(0, 3), (1, 0)]];
        assert!(before
            .check_unchanged(&movie(false, 0, swapped, 0))
            .is_err());
        // A track lost.
        assert!(before
            .check_unchanged(&movie(false, 0, &TRACKS[..1], 0))
            .is_err());
    }

    #[test]
    fn changed_media_is_refused() {
        let a = read(&boxed(b"mdat", b"AAAA"));
        a.check_unchanged(&read(&boxed(b"mdat", b"AAAA"))).unwrap();
        assert!(a.check_unchanged(&read(&boxed(b"mdat", b"AAAB"))).is_err());
        assert!(a.check_unchanged(&read(&boxed(b"free", b""))).is_err());
    }

    #[test]
    fn a_wrapped_32_bit_offset_is_refused() {
        let at = |start: u64, offset: u64, wide| MediaMap {
            media: vec![MediaBox {
                start,
                len: 100,
                hash: 1,
            }],
            tracks: vec![Offsets {
                wide,
                values: vec![offset],
            }],
            ..MediaMap::default()
        };
        let limit = u64::from(u32::MAX);
        let before = at(limit - 10, limit - 5, false);
        // The media moves 20 bytes; the offset wraps round to 14.
        let error = before
            .check_unchanged(&at(limit + 10, 14, false))
            .unwrap_err();
        assert!(matches!(error, StepError::Refused(r) if r == TOO_LARGE));
        at(limit - 10, limit - 5, true)
            .check_unchanged(&at(limit + 10, limit + 15, true))
            .unwrap();
    }

    /// A `moov` at `movie` and one media box at `start` with one offset in it.
    fn near_limit(movie: u64, start: u64, offset: u64, wide: bool) -> MediaMap {
        MediaMap {
            media: vec![MediaBox {
                start,
                len: 100,
                hash: 1,
            }],
            tracks: vec![Offsets {
                wide,
                values: vec![offset],
            }],
            movies: vec![movie],
            ..MediaMap::default()
        }
    }

    #[test]
    fn room_to_grow_matters_only_for_offsets_that_would_move() {
        let limit = u64::from(u32::MAX);
        // Media after `moov`: it moves.
        let after = near_limit(0, limit - 10, limit - 5, false);
        assert!(after.check_before_writing(5).is_ok());
        assert!(after.check_before_writing(6).is_err());
        assert!(near_limit(0, limit - 10, limit - 5, true)
            .check_before_writing(1000)
            .is_ok());
        // Media before `moov`: nothing moves, however close to the limit.
        let before = near_limit(limit, limit - 200, limit - 150, false);
        assert!(before.check_before_writing(1 << 30).is_ok());
    }

    #[test]
    fn in_place_checks_are_answered_from_the_original() {
        let good = near_limit(0, 100, 150, false);
        good.check_before_writing(10).unwrap();
        let mut no_moov = good.clone();
        no_moov.movies.clear();
        let mut two = good.clone();
        two.movies.push(500);
        let mut no_media = good.clone();
        no_media.media.clear();
        let mut outside = good.clone();
        outside.tracks[0].values[0] = 5;
        let mut absolute = good.clone();
        absolute.fragments = vec![90];
        absolute.absolute_fragment_positions = true;
        let mut unsorted = near_limit(120, 100, 150, false);
        unsorted.tracks[0].values = vec![150, 110];
        for (name, map) in [
            ("no moov", no_moov),
            ("two moov", two),
            ("no media", no_media),
            ("outside", outside),
            ("absolute", absolute),
            ("unsorted", unsorted),
        ] {
            assert!(map.check_before_writing(10).is_err(), "{name}");
        }
    }

    #[test]
    fn malformed_sizes_are_errors() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let sized = |size: u32, rest: &[u8]| {
            let mut b = size.to_be_bytes().to_vec();
            b.extend(b"moov");
            b.extend(rest);
            b
        };
        let long = |size: u64| sized(1, &size.to_be_bytes());
        let cases = [
            sized(1, &[]),
            sized(1, &[0; 4]),
            sized(2, &[]),
            sized(7, &[]),
            sized(9, &[]),
            sized(u32::MAX, &[]),
            long(0),
            long(15),
            long(17),
            long(u64::MAX),
            // A table that claims more entries than it holds.
            [b"stbl", b"minf", b"mdia", b"trak", b"moov"].iter().fold(
                boxed(b"stco", &[0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]),
                |inner, k| boxed(k, &inner),
            ),
            // A container inside itself, and in the wrong place.
            boxed(b"moov", &boxed(b"moov", &[])),
            boxed(b"moov", &boxed(b"stbl", &[])),
            boxed(b"traf", &[]),
        ];
        for (n, bytes) in cases.iter().enumerate() {
            std::fs::write(file.path(), bytes).unwrap();
            assert!(MediaMap::read(file.path()).is_err(), "case {n}");
        }
        // Every truncation of a good file is read or refused, never a crash.
        let good = [
            [b"stbl", b"minf", b"mdia", b"trak", b"moov"]
                .iter()
                .fold(boxed(b"co64", &[0; 8]), |inner, k| boxed(k, &inner)),
            long(16),
            boxed(b"mdat", b"AAAA"),
        ]
        .concat();
        for end in 0..=good.len() {
            std::fs::write(file.path(), &good[..end]).unwrap();
            let _ = MediaMap::read(file.path());
        }
    }

    #[test]
    fn an_offset_outside_the_media_cannot_be_confirmed() {
        let mut before = movie(false, 0, TRACKS, 0);
        before.tracks[0].values[0] = 0;
        assert!(before.check_unchanged(&before.clone()).is_err());
    }

    #[test]
    fn moved_fragments_with_absolute_positions_are_refused() {
        let file = |padding: usize, flags: u8| {
            let tfhd = boxed(b"tfhd", &[0, 0, 0, flags]);
            let mut bytes = boxed(b"free", &vec![0; padding]);
            bytes.extend(boxed(b"moof", &boxed(b"traf", &tfhd)));
            bytes.extend(boxed(b"mdat", b"AAAA"));
            read(&bytes)
        };
        file(0, 0).check_unchanged(&file(8, 0)).unwrap();
        file(0, 1).check_unchanged(&file(0, 1)).unwrap();
        assert!(file(0, 1).check_unchanged(&file(8, 1)).is_err());
    }
}
