// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// The real M4A test files, run through the saving route (`safe_save`, with the
// tags changed by `mp4ameta`).
// =====================================================================
//
// These files (`testdata/m4a/`, made by `make_m4a_fixtures.py`) were first
// made for an older way of saving M4A tags, which re-saved the whole tag list
// through `lofty` and so had to guard against it rewriting atoms nobody asked
// it to change. That way of saving is gone: every save now goes through
// `safe_save`, which changes the atoms asked for and leaves every other atom
// and every audio byte as it was. These tests keep the old files as the proof
// of that: for each file, a title change either
//
// - saves, and then the new title is there, every other tag is exactly as it
//   was (same names, same values, same order, same data types), the audio
//   bytes are the same, and the file's top-level boxes are the same (padding
//   apart); or
// - is refused, and then the file is byte for byte as it was
//
// and no file is ever left damaged, and no temporary copy is left beside it.

use std::path::{Path, PathBuf};

use meedya_metadata::{read_tags, write_tags, CommonTag};
use mp4ameta::{Data, DataIdent, Fourcc, Tag};

fn testdata() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/m4a")
}

/// Every `.m4a` file in `testdata/m4a`, by name.
fn files() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(testdata())
        .expect("list testdata")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".m4a"))
        .collect();
    names.sort();
    names
}

/// A copy of `name` in `dir` (the original is never written to).
fn copy_of(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::copy(testdata().join(name), &path).expect("copy the test file");
    path
}

/// The top-level boxes of an MP4 file: name and payload.
fn boxes(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at + 8 <= bytes.len() {
        let mut size = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let name = String::from_utf8_lossy(&bytes[at + 4..at + 8]).into_owned();
        let mut header = 8;
        if size == 1 && at + 16 <= bytes.len() {
            size = u64::from_be_bytes(bytes[at + 8..at + 16].try_into().unwrap()) as usize;
            header = 16;
        } else if size == 0 {
            size = bytes.len() - at;
        }
        if size < header || at + size > bytes.len() {
            break;
        }
        out.push((name, bytes[at + header..at + size].to_vec()));
        at += size;
    }
    out
}

/// Every audio byte of the file (the contents of every `mdat` box), joined.
fn audio(bytes: &[u8]) -> Vec<u8> {
    boxes(bytes)
        .into_iter()
        .filter(|(name, _)| name == "mdat")
        .flat_map(|(_, payload)| payload)
        .collect()
}

/// The top-level box names, without padding.
fn layout(bytes: &[u8]) -> Vec<String> {
    boxes(bytes)
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| name != "free" && name != "skip")
        .collect()
}

/// Every atom of the tag except the title, as (name, data), in file order.
fn without_title(tag: &Tag) -> Vec<(String, Data)> {
    let title = DataIdent::Fourcc(Fourcc(*b"\xa9nam"));
    tag.data()
        .filter(|(ident, _)| **ident != title)
        .map(|(ident, data)| (format!("{ident:?}"), data.clone()))
        .collect()
}

/// Nothing is left in `dir` but `name`.
fn assert_only_the_file_is_there(dir: &Path, name: &str) {
    let names: Vec<String> = std::fs::read_dir(dir)
        .expect("list")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, [name.to_string()]);
}

#[test]
fn every_real_file_is_saved_with_only_the_asked_for_change_or_refused_untouched() {
    let names = files();
    assert!(names.len() >= 15, "the test files are missing: {names:?}");
    let mut saved = 0;
    for name in &names {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = copy_of(dir.path(), name);
        let before = std::fs::read(&path).expect("read");
        let tag_before = Tag::read_from_path(&path);
        let result = write_tags(&path, &[(CommonTag::Title, "A new title".into())]);
        let after = std::fs::read(&path).expect("read");
        match result {
            Ok(()) => {
                saved += 1;
                let tag_after = Tag::read_from_path(&path)
                    .unwrap_or_else(|e| panic!("{name}: the saved file cannot be read: {e}"));
                assert_eq!(tag_after.title(), Some("A new title"), "{name}");
                if let Ok(tag_before) = tag_before {
                    assert_eq!(
                        without_title(&tag_after),
                        without_title(&tag_before),
                        "{name}: an atom nobody asked to change changed"
                    );
                }
                assert_eq!(audio(&after), audio(&before), "{name}: the audio changed");
                assert_eq!(
                    layout(&after),
                    layout(&before),
                    "{name}: the layout changed"
                );
            }
            Err(_) => assert_eq!(after, before, "{name}: refused, but the file changed"),
        }
        assert_only_the_file_is_there(dir.path(), name);
    }
    // Refusing every file would also "never damage" one: most must save.
    assert!(
        saved * 2 > names.len(),
        "only {saved} of {} files were saved",
        names.len()
    );
}

/// The files made to show what the old way of saving damaged must save, not
/// just survive: iTunes-style flags, two atoms of one name, odd data types,
/// two kinds of cover art.
#[test]
fn the_files_the_old_route_could_not_save_are_saved_whole() {
    for name in [
        "flags-and-freeform.m4a",
        "itunes-style.m4a",
        "two-isrc-atoms.m4a",
        "two-cover-types.m4a",
        "two-track-numbers.m4a",
        "compilation-typed-unsigned.m4a",
        "encoder-with-locale.m4a",
        "one-value-each.m4a",
        "two-artists.m4a",
        "language-en.m4a",
        "plain-tone.m4a",
        "mutagen-cleared.m4a",
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = copy_of(dir.path(), name);
        write_tags(&path, &[(CommonTag::Title, "A new title".into())])
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

/// Files with chapters keep them, and keep their audio, through a save.
#[test]
fn files_with_chapters_keep_their_chapters_and_audio() {
    for name in ["chapters.m4a", "chapters-faststart.m4a"] {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = copy_of(dir.path(), name);
        let before = std::fs::read(&path).expect("read");
        let chapters = |bytes: &[u8]| -> Option<Vec<u8>> {
            // The `chpl` box inside `moov > udta`, if the file has one.
            let at = bytes.windows(4).position(|w| w == b"chpl")?;
            Some(bytes[at..(at + 64).min(bytes.len())].to_vec())
        };
        let had = chapters(&before);
        write_tags(&path, &[(CommonTag::Album, "An album".into())])
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let after = std::fs::read(&path).expect("read");
        assert_eq!(audio(&after), audio(&before), "{name}");
        assert_eq!(chapters(&after).is_some(), had.is_some(), "{name}");
        if let (Some(a), Some(b)) = (chapters(&after), had) {
            assert_eq!(a, b, "{name}: the chapter list changed");
        }
    }
}

/// A fragmented file (its audio is in later pieces, not in one `mdat` the
/// tags sit beside) is either saved whole or refused untouched.
#[test]
fn a_fragmented_file_is_saved_whole_or_refused_untouched() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = copy_of(dir.path(), "fragmented.m4a");
    let before = std::fs::read(&path).expect("read");
    match write_tags(&path, &[(CommonTag::Title, "A new title".into())]) {
        Ok(()) => {
            let after = std::fs::read(&path).expect("read");
            assert_eq!(audio(&after), audio(&before));
            let pieces = |b: &[u8]| {
                boxes(b)
                    .into_iter()
                    .filter(|(n, _)| n == "moof" || n == "mdat")
                    .count()
            };
            assert_eq!(pieces(&after), pieces(&before));
        }
        Err(_) => assert_eq!(std::fs::read(&path).expect("read"), before),
    }
    assert_only_the_file_is_there(dir.path(), "fragmented.m4a");
}

/// Both ISRC atoms of a file that holds two stay, in order, through a save
/// that is not about the ISRC.
#[test]
fn two_atoms_of_one_name_both_stay() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = copy_of(dir.path(), "two-isrc-atoms.m4a");
    let isrcs = |p: &Path| {
        Tag::read_from_path(p)
            .expect("read")
            .data()
            .filter(|(ident, _)| format!("{ident:?}").to_lowercase().contains("isrc"))
            .map(|(_, data)| data.clone())
            .collect::<Vec<_>>()
    };
    let before = isrcs(&path);
    assert_eq!(before.len(), 2, "the test file should hold two ISRC atoms");
    write_tags(&path, &[(CommonTag::Title, "A new title".into())]).expect("save");
    assert_eq!(isrcs(&path), before);
}

/// Both kinds of cover art stay through a save that is not about the cover.
/// (Counted as raw `covr` data items: the library's own cover list shows only
/// the kinds it knows.)
#[test]
fn both_cover_art_types_stay() {
    let covers = |p: &Path| -> Vec<Data> {
        let cover = DataIdent::Fourcc(Fourcc(*b"covr"));
        Tag::read_from_path(p)
            .expect("read")
            .data()
            .filter(|(ident, _)| **ident == cover)
            .map(|(_, data)| data.clone())
            .collect()
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let path = copy_of(dir.path(), "two-cover-types.m4a");
    let before = covers(&path);
    assert_eq!(before.len(), 2, "the test file should hold two covers");
    write_tags(&path, &[(CommonTag::Title, "A new title".into())]).expect("save");
    assert_eq!(covers(&path), before);
}

/// Several values in one atom: replacing the artist replaces the whole atom
/// (that is what writing the artist asks for), and nothing else changes.
#[test]
fn replacing_an_atom_that_holds_two_values_replaces_it_whole() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = copy_of(dir.path(), "two-artists.m4a");
    let before = std::fs::read(&path).expect("read");
    let tag_before = Tag::read_from_path(&path).expect("read");
    write_tags(&path, &[(CommonTag::Artist, "Carol".into())]).expect("save");
    let tag_after = Tag::read_from_path(&path).expect("read");
    assert_eq!(tag_after.artists().collect::<Vec<_>>(), ["Carol"]);
    assert_eq!(tag_after.album(), tag_before.album());
    assert_eq!(audio(&std::fs::read(&path).expect("read")), audio(&before));
}

/// The reading side sees what the saving side wrote, on a real file.
#[test]
fn what_is_written_to_a_real_file_is_read_back() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = copy_of(dir.path(), "plain-tone.m4a");
    write_tags(
        &path,
        &[
            (CommonTag::Title, "T".into()),
            (CommonTag::Lyricist, "L".into()),
            (CommonTag::Iswc, "T0345246800".into()),
            (CommonTag::Language, "eng\0fra".into()),
        ],
    )
    .expect("save");
    let read = read_tags(&path).expect("read");
    assert_eq!(read[&CommonTag::Title], ["T"]);
    assert_eq!(read[&CommonTag::Lyricist], ["L"]);
    assert_eq!(read[&CommonTag::Iswc], ["T0345246800"]);
    assert_eq!(read[&CommonTag::Language], ["en", "fr"]);
}

/// A private recording stays private through a save, in a folder whose access
/// list would pass "everyone may read" on to every new file (macOS and
/// Linux). Where the list cannot be set up here the test says so and passes.
#[cfg(unix)]
#[test]
fn a_private_file_is_never_exposed_by_a_save() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    let dir = tempfile::tempdir().expect("tempdir");
    let path = copy_of(dir.path(), "plain-tone.m4a");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("mode");
    let before = std::fs::read(&path).expect("read");
    // A rule on the FOLDER that is passed on to every file made in it.
    let set = if cfg!(target_os = "macos") {
        Command::new("chmod")
            .args(["+a", "everyone allow read,file_inherit"])
            .arg(dir.path())
            .status()
    } else {
        Command::new("setfacl")
            .args(["-d", "-m", "o::r"])
            .arg(dir.path())
            .status()
    };
    if !set.map(|s| s.success()).unwrap_or(false) {
        eprintln!("skipped: could not put an inherited access rule on the folder");
        return;
    }
    let result = write_tags(&path, &[(CommonTag::Title, "A new title".into())]);
    let mode = std::fs::metadata(&path)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "the saved file is no longer private");
    // On macOS the save is refused (it could not keep the copy private); on
    // Linux the copy never carries the folder's list and it is saved.
    match result {
        Ok(()) => {
            let listing = Command::new(if cfg!(target_os = "macos") {
                "ls"
            } else {
                "getfacl"
            })
            .args(if cfg!(target_os = "macos") {
                ["-le"]
            } else {
                ["-p"]
            })
            .arg(&path)
            .output()
            .expect("list the rules");
            let text = String::from_utf8_lossy(&listing.stdout).to_lowercase();
            assert!(
                !text.contains("everyone") && !text.contains("other::r"),
                "the saved file can be read by everyone: {text}"
            );
        }
        Err(_) => assert_eq!(std::fs::read(&path).expect("read"), before),
    }
    // Take the rule off so the folder can be removed.
    if cfg!(target_os = "macos") {
        let _ = Command::new("chmod").args(["-N"]).arg(dir.path()).status();
    }
}
