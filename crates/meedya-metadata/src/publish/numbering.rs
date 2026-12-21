// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Numbered names (SAFE-FILE-WRITING, clash rules and B7).
//
// A new file that cannot take its intended name is kept beside the existing one
// with a number added: `01 Song.m4a` becomes `01 Song (2).m4a`. Its side files
// follow it: `01 Song.ttml` becomes `01 Song (2).ttml`, `01 Song.en.lrc`
// becomes `01 Song (2).en.lrc`. The number is the next one that is free for the
// media file AND every side file, so the names always match and nothing is
// overwritten.
//
// "Free" means no entry in the folder, whatever its capital letters or Unicode
// form (applied from principles: more numbering, never an overwrite). A number
// found free is still only advice: publishing never overwrites, so a name taken
// in the meantime moves the set on to the next number.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::Path;

use unicode_normalization::UnicodeNormalization;

/// The most numbers tried before giving up. A folder that holds ten thousand
/// numbered copies of one song is not one this library can help.
const MOST_NUMBERS: u32 = 10_000;

/// The name with ` (n)` before its extension: `01 Song.m4a` → `01 Song (2).m4a`.
pub fn numbered(name: &OsStr, number: u32) -> OsString {
    let (stem, extension) = split(name);
    let mut result = stem;
    result.push(format!(" ({number})"));
    result.push(extension);
    result
}

/// A side file's name for a numbered media file. `side_suffix` is what follows
/// the media file's own name part in the side file's name: `.ttml`, `.en.lrc`.
pub fn numbered_side(media: &OsStr, side_suffix: &OsStr, number: u32) -> OsString {
    let (stem, _) = split(media);
    let mut result = stem;
    result.push(format!(" ({number})"));
    result.push(side_suffix);
    result
}

/// What follows the media file's name part in a side file's name, if the side
/// file belongs to the media file: `01 Song.m4a` and `01 Song.en.lrc` give
/// `.en.lrc`. `None`: the side file's name does not start with the media
/// file's name part followed by a dot.
pub fn side_suffix(media: &OsStr, side: &OsStr) -> Option<OsString> {
    let (stem, _) = split(media);
    let side = side.to_str()?;
    let rest = side.strip_prefix(stem.to_str()?)?;
    rest.starts_with('.').then(|| OsString::from(rest))
}

/// The name part and the extension (with its dot, or empty) of a file name.
/// A name that only begins with a dot (`.hidden`) has no extension.
fn split(name: &OsStr) -> (OsString, OsString) {
    let path = Path::new(name);
    let stem = path.file_stem().unwrap_or(name).to_owned();
    let extension = path.extension().map_or_else(OsString::new, |e| {
        let mut with_dot = OsString::from(".");
        with_dot.push(e);
        with_dot
    });
    (stem, extension)
}

/// A name as compared: Unicode form and capital letters ignored.
fn key(name: &OsStr) -> String {
    name.to_string_lossy()
        .nfc()
        .collect::<String>()
        .to_lowercase()
}

/// The first number from `start` (at least 2) for which the media file's
/// numbered name and every side file's numbered name are free in `folder`.
///
/// `media_final` is the media file's intended name (not numbered), and
/// `side_suffixes` what follows its name part in each side file's name.
pub fn first_free_number(
    folder: &Path,
    media_final: &OsStr,
    side_suffixes: &[OsString],
    start: u32,
) -> io::Result<u32> {
    let mut taken = HashSet::new();
    for entry in std::fs::read_dir(folder)? {
        taken.insert(key(&entry?.file_name()));
    }
    let mut number = start.max(2);
    while number < start.max(2).saturating_add(MOST_NUMBERS) {
        let free = !taken.contains(&key(&numbered(media_final, number)))
            && side_suffixes
                .iter()
                .all(|s| !taken.contains(&key(&numbered_side(media_final, s, number))));
        if free {
            return Ok(number);
        }
        number += 1;
    }
    Err(io::Error::other("no free number was found"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(s: &str) -> OsString {
        OsString::from(s)
    }

    #[test]
    fn a_number_goes_before_the_extension() {
        assert_eq!(numbered(&os("01 Song.m4a"), 2), os("01 Song (2).m4a"));
        assert_eq!(numbered(&os("01 Song"), 3), os("01 Song (3)"));
        assert_eq!(numbered(&os("a.b.m4a"), 2), os("a.b (2).m4a"));
        assert_eq!(numbered(&os(".hidden"), 2), os(".hidden (2)"));
    }

    #[test]
    fn a_side_file_keeps_its_suffix_after_the_media_name() {
        assert_eq!(
            numbered_side(&os("01 Song.m4a"), &os(".ttml"), 2),
            os("01 Song (2).ttml")
        );
        assert_eq!(
            numbered_side(&os("01 Song.m4a"), &os(".en.lrc"), 4),
            os("01 Song (4).en.lrc")
        );
    }

    #[test]
    fn the_suffix_of_a_side_file_is_found_from_its_media_file() {
        let media = os("01 Song.m4a");
        assert_eq!(
            side_suffix(&media, &os("01 Song.en.lrc")),
            Some(os(".en.lrc"))
        );
        assert_eq!(side_suffix(&media, &os("01 Song.ttml")), Some(os(".ttml")));
        assert_eq!(side_suffix(&media, &os("01 Songs.ttml")), None);
        assert_eq!(side_suffix(&media, &os("02 Other.ttml")), None);
    }

    fn touch(folder: &Path, names: &[&str]) {
        for name in names {
            std::fs::write(folder.join(name), b"x").unwrap();
        }
    }

    /// SFW-B-10: the intended name and the first numbered name are both taken.
    #[test]
    fn a_taken_first_number_moves_on_to_the_next() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), &["01 Song.m4a", "01 Song (2).m4a"]);
        let n = first_free_number(dir.path(), &os("01 Song.m4a"), &[], 2).unwrap();
        assert_eq!(n, 3);
        // Nothing was created or changed.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    /// SFW-B-11: the first number is taken for only one of the side files.
    #[test]
    fn the_number_is_free_for_the_song_and_every_side_file() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), &["01 Song.m4a", "01 Song (2).en.lrc"]);
        let sides = [os(".ttml"), os(".en.lrc")];
        let n = first_free_number(dir.path(), &os("01 Song.m4a"), &sides, 2).unwrap();
        assert_eq!(n, 3);
        // A number free for the song alone is not enough.
        let alone = first_free_number(dir.path(), &os("01 Song.m4a"), &[], 2).unwrap();
        assert_eq!(alone, 2);
    }

    #[test]
    fn a_side_file_taken_at_a_later_number_is_still_skipped() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), &["01 Song (2).m4a", "01 Song (3).ttml"]);
        let n = first_free_number(dir.path(), &os("01 Song.m4a"), &[os(".ttml")], 2).unwrap();
        assert_eq!(n, 4);
    }

    #[test]
    fn capital_letters_and_unicode_form_do_not_make_a_name_free() {
        let dir = tempfile::tempdir().unwrap();
        // "é" as one character; the search asks for it as "e" plus an accent.
        touch(dir.path(), &["01 CAFÉ (2).M4A"]);
        let asked = "01 Cafe\u{301}.m4a";
        let n = first_free_number(dir.path(), &os(asked), &[], 2).unwrap();
        assert_eq!(n, 3);
    }

    #[test]
    fn the_search_starts_where_it_is_told_but_never_below_two() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), &["01 Song (5).m4a"]);
        assert_eq!(
            first_free_number(dir.path(), &os("01 Song.m4a"), &[], 0).unwrap(),
            2
        );
        assert_eq!(
            first_free_number(dir.path(), &os("01 Song.m4a"), &[], 5).unwrap(),
            6
        );
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(first_free_number(&dir.path().join("none"), &os("a.m4a"), &[], 2).is_err());
    }
}
