// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Regression tests from the third review of PR #123: files that are
// fragmented, damaged or hostile, and files with more than one name.

mod common;

use std::path::Path;

use common::{linked_settings, Journal, TestFile, MM};
use meedya_metadata::{edit_tags_with, SaveError, SaveFailure};
use mp4ameta::{Data, FreeformIdent, Tag};

/// `ffmpeg ... -movflags +frag_every_frame`: every fragment records its
/// position from the start of the file (`tfhd` base data offset, `mfra`).
const ABSOLUTE: &[u8] = include_bytes!("fixtures/fragmented-absolute.m4a");
/// The same with `+default_base_moof+skip_trailer`: positions relative to each
/// fragment and no index, as in the fragmented files `yt-dlp` leaves behind.
const RELATIVE: &[u8] = include_bytes!("fixtures/fragmented-relative.m4a");

fn file_of(bytes: &[u8]) -> TestFile {
    let f = TestFile::new(&[]);
    std::fs::write(&f.path, bytes).unwrap();
    f
}

fn link(f: &TestFile) {
    std::fs::hard_link(&f.path, f.path.with_file_name("other.m4a")).unwrap();
}

fn grow(path: &Path) -> Result<(), SaveError> {
    let journal = Journal::default();
    let settings = linked_settings(path, &journal);
    match edit_tags_with(path, &settings, None, |tag: &mut Tag| {
        tag.set_data(
            FreeformIdent::new_static(MM, "RecordLabel"),
            Data::Utf8("x".repeat(3000)),
        );
    }) {
        Ok(_) => Ok(()),
        Err(SaveFailure::RetryLater { error, .. } | SaveFailure::Final { error, .. }) => Err(error),
        Err(other) => panic!("{other}"),
    }
}

/// Refused before anything was written.
fn assert_refused_untouched(f: &TestFile) {
    let before = f.bytes();
    let error = grow(&f.path).unwrap_err();
    assert!(matches!(error, SaveError::NotConfirmed { .. }), "{error}");
    assert_eq!(f.bytes(), before, "{error}");
}

#[test]
fn a_fragmented_file_with_absolute_positions_is_refused_either_way() {
    assert_refused_untouched(&file_of(ABSOLUTE));
    let linked = file_of(ABSOLUTE);
    link(&linked);
    assert_refused_untouched(&linked);
}

#[test]
fn a_fragmented_file_with_relative_positions_is_saved_either_way() {
    for linked in [false, true] {
        let f = file_of(RELATIVE);
        if linked {
            link(&f);
        }
        grow(&f.path).unwrap();
        assert_eq!(f.values(MM, "AppleMusicRecordLabel").len(), 1);
    }
}

fn position(bytes: &[u8], kind: &[u8]) -> usize {
    bytes.windows(4).position(|w| w == kind).unwrap()
}

#[test]
fn a_file_with_unusable_offsets_is_refused_whatever_its_names() {
    let mut bytes = TestFile::new(&[]).bytes();
    // The first chunk offset now points outside the media.
    let at = position(&bytes, b"stco") + 12;
    bytes[at..at + 4].copy_from_slice(&1u32.to_be_bytes());
    for linked in [false, true] {
        let f = file_of(&bytes);
        if linked {
            link(&f);
        }
        assert_refused_untouched(&f);
    }
}

#[test]
fn a_save_of_a_file_with_two_names_moves_old_names() {
    let f = TestFile::new(&[(MM, "Composer", "A")]);
    link(&f);
    let journal = Journal::default();
    let settings = linked_settings(&f.path, &journal);
    let report = edit_tags_with(&f.path, &settings, None, |_| {}).unwrap();
    assert_eq!(report.removed.len(), 1);
    assert_eq!(f.values(MM, "AppleMusicComposerName"), ["A"]);
    assert!(f.values(MM, "Composer").is_empty());
}

/// A second `moov` at the end holding `depth` boxes of one kind, one inside
/// the next.
fn nested(kind: &[u8; 4], depth: u32) -> Vec<u8> {
    let mut bytes = TestFile::new(&[]).bytes();
    bytes.extend((8 * depth + 8).to_be_bytes());
    bytes.extend(b"moov");
    for left in (1..=depth).rev() {
        bytes.extend((8 * left).to_be_bytes());
        bytes.extend(kind);
    }
    bytes
}

#[test]
fn deeply_nested_boxes_are_an_error_not_a_crash() {
    for kind in [b"trak", b"moov", b"moof", b"traf", b"stbl", b"mdia"] {
        let f = file_of(&nested(kind, 200_000));
        let before = f.bytes();
        assert!(grow(&f.path).is_err(), "{}", String::from_utf8_lossy(kind));
        assert_eq!(f.bytes(), before);
    }
}

/// A small deterministic random generator (xorshift).
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Damaged sizes and bytes anywhere in a file: a save may succeed or fail,
/// but it never crashes, and a failure leaves the file as it was, under every
/// name.
#[test]
fn damaged_files_never_crash_a_save_or_lose_the_original() {
    let seeds = [
        TestFile::new(&[]).bytes(),
        ABSOLUTE.to_vec(),
        RELATIVE.to_vec(),
    ];
    let sizes: [u32; 10] = [0, 1, 2, 7, 8, 9, 16, 0x7fff_ffff, 0xffff_fff0, u32::MAX];
    let f = TestFile::new(&[]);
    let mut random = Random(0x2026_1130);
    let (mut saved, mut refused) = (0, 0);
    for round in 0..3000 {
        let mut bytes = seeds[round % seeds.len()].clone();
        for _ in 0..=random.below(3) {
            let at = random.below(bytes.len().saturating_sub(8).max(1));
            match random.below(4) {
                // A hostile size in front of a box name, or anywhere.
                0 | 1 => {
                    let boxes: Vec<usize> = [
                        b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stco", b"mdat", b"udta",
                        b"moof", b"traf", b"tfhd", b"ilst", b"mfra", b"free",
                    ]
                    .iter()
                    .filter_map(|k| bytes.windows(4).position(|w| w == *k))
                    .collect();
                    let at = match boxes.len() {
                        0 => at,
                        n => boxes[random.below(n)].saturating_sub(4),
                    };
                    let size = sizes[random.below(sizes.len())];
                    if let Some(field) = bytes.get_mut(at..at + 4) {
                        field.copy_from_slice(&size.to_be_bytes());
                    }
                }
                2 => {
                    let bit = 1 << random.below(8);
                    if let Some(byte) = bytes.get_mut(at) {
                        *byte ^= bit;
                    }
                }
                _ => bytes.truncate((at + 8).min(bytes.len())),
            }
        }
        // Every other round the file has a second name.
        let other = f.path.with_file_name("other.m4a");
        let _ = std::fs::remove_file(&f.path);
        let _ = std::fs::remove_file(&other);
        std::fs::write(&f.path, &bytes).unwrap();
        let names = 1 + round % 2;
        if names == 2 {
            link(&f);
        }
        let result = std::panic::catch_unwind(|| grow(&f.path));
        match result {
            Ok(Ok(())) => saved += 1,
            Ok(Err(error)) => {
                assert_eq!(f.bytes(), bytes, "round {round}: {error}");
                if names == 2 {
                    assert_eq!(std::fs::read(&other).unwrap(), bytes, "round {round}");
                }
                refused += 1;
            }
            Err(_) => panic!("round {round}: the save panicked"),
        }
        let folder = f.path.parent().unwrap();
        assert_eq!(
            std::fs::read_dir(folder).unwrap().count(),
            names,
            "round {round}"
        );
    }
    assert!(
        saved > 100 && refused > 100,
        "{saved} saved, {refused} refused"
    );
}
