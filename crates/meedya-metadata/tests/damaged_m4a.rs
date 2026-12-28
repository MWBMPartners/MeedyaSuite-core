// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Damaged and unusual real M4A files, and what a save may do with them
// (carried over from the tests of the retired M4A route, #125).
//
// For every damaged file the rule is the same: the save either succeeds
// and loses nothing, or it is refused and the file is byte for byte as it was;
// it never panics, and nothing is left beside the file.

use std::path::{Path, PathBuf};

use meedya_metadata::{read_tags, write_tags, CommonTag};

fn testdata(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata/m4a")
        .join(name)
}

/// `(start, end, contents start)` of the one atom `name` between `from` and
/// `to`, plain 32-bit sizes only.
fn only(bytes: &[u8], from: usize, to: usize, name: &[u8; 4]) -> (usize, usize, usize) {
    let mut at = from;
    while at + 8 <= to {
        let size = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        assert!(size >= 8, "an atom with a size under 8");
        if &bytes[at + 4..at + 8] == name {
            return (at, at + size, at + 8);
        }
        at += size;
    }
    panic!("no {} atom", String::from_utf8_lossy(name));
}

fn atom(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = u32::try_from(body.len() + 8)
        .unwrap()
        .to_be_bytes()
        .to_vec();
    out.extend_from_slice(name);
    out.extend_from_slice(body);
    out
}

/// `bytes` with `extra` put at `at`, and each atom that starts at one of
/// `containers` grown by its length.
fn grown(bytes: &[u8], at: usize, containers: &[usize], extra: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    for start in containers {
        let size = u32::from_be_bytes(out[*start..start + 4].try_into().unwrap());
        let size = size + u32::try_from(extra.len()).unwrap();
        out[*start..start + 4].copy_from_slice(&size.to_be_bytes());
    }
    out.splice(at..at, extra.iter().copied());
    out
}

/// Where the atoms on the way to `plain-tone.m4a`'s tags sit.
struct Tone {
    bytes: Vec<u8>,
    moov: (usize, usize, usize),
    udta: (usize, usize, usize),
    meta: (usize, usize, usize),
    ilst: (usize, usize, usize),
}

fn tone() -> Tone {
    let bytes = std::fs::read(testdata("plain-tone.m4a")).unwrap();
    let moov = only(&bytes, 0, bytes.len(), b"moov");
    let udta = only(&bytes, moov.2, moov.1, b"udta");
    let meta = only(&bytes, udta.2, udta.1, b"meta");
    let ilst = only(&bytes, meta.2 + 4, meta.1, b"ilst");
    // The audio comes first, so growing `moov` moves no chunk offset.
    let mdat = only(&bytes, 0, bytes.len(), b"mdat");
    assert!(mdat.1 <= moov.0, "mdat before moov");
    Tone {
        bytes,
        moov,
        udta,
        meta,
        ilst,
    }
}

/// Nothing but `f.m4a` is in `dir`.
fn alone(dir: &Path) {
    let names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["f.m4a"], "something was left beside the file");
}

/// Saves a title into the file `bytes`: refused with the file as it was, or
/// saved. Returns whether it was saved and the file's bytes afterwards.
fn title_into(bytes: &[u8]) -> (bool, Vec<u8>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.m4a");
    std::fs::write(&path, bytes).unwrap();
    let out = write_tags(&path, &[(CommonTag::Title, "A new title".into())]);
    let after = std::fs::read(&path).unwrap();
    alone(dir.path());
    match out {
        Ok(()) => (true, after),
        Err(e) => {
            assert!(!e.to_string().is_empty());
            assert_eq!(after, bytes, "refused, but the file changed");
            (false, after)
        }
    }
}

/// A `meta` atom too short for its four bytes of version and flags, put into
/// the real file's `udta` first, and after its own `meta` with another atom
/// following: refused or saved, never a crash.
#[test]
fn a_meta_too_short_for_its_version_never_crashes_a_save() {
    for body in 0..4 {
        let short = atom(b"meta", &vec![0; body]);
        let t = tone();
        let containers = [t.moov.0, t.udta.0];
        let first = grown(&t.bytes, t.udta.2, &containers, &short);
        let after = [short, atom(b"chpl", b"nero-chapters")].concat();
        let second = grown(&t.bytes, t.udta.1, &containers, &after);
        for (which, bytes) in [("first", first), ("second", second)] {
            let (saved, now) = title_into(&bytes);
            if saved {
                // The odd atom must still be there.
                assert!(
                    now.windows(4).filter(|w| *w == b"meta").count() >= 2,
                    "{which} meta of {body} bytes was dropped by a save"
                );
            }
        }
    }
}

/// 1 to 7 bytes after the last atom of the tag list: too few to be an atom,
/// and a save that rewrites the list would drop them without a word.
#[test]
fn bytes_left_over_in_a_tag_list_are_never_dropped_without_a_word() {
    for extra in 1..8usize {
        let t = tone();
        let containers = [t.moov.0, t.udta.0, t.meta.0, t.ilst.0];
        let junk = vec![0x5a; extra];
        let bytes = grown(&t.bytes, t.ilst.1, &containers, &junk);
        let (saved, now) = title_into(&bytes);
        if saved {
            assert!(
                now.windows(extra).any(|w| w == &junk[..]),
                "{extra} left-over byte(s) were dropped by a save that said it worked"
            );
        }
    }
}

/// Atoms of the kind a tag list is made of, nested without limit: a save is
/// refused or works, and does not run out of stack.
#[test]
fn containers_nested_without_limit_never_crash_a_save() {
    let t = tone();
    let mut nested = atom(b"free", b"x");
    for _ in 0..5000 {
        nested = atom(b"udta", &nested);
    }
    let containers = [t.moov.0];
    let bytes = grown(&t.bytes, t.moov.1, &containers, &nested);
    let _ = title_into(&bytes);
}

/// A `meta` with its handler and no tag list: `mutagen-cleared.m4a`. A save
/// adds the title and the handler is still there afterwards.
#[test]
fn a_handler_with_no_tag_list_survives_a_save() {
    let before = std::fs::read(testdata("mutagen-cleared.m4a")).unwrap();
    let hdlr = |b: &[u8]| b.windows(4).filter(|w| *w == b"hdlr").count();
    let (saved, after) = title_into(&before);
    assert!(saved, "a file with a handler and no tag list must save");
    assert!(
        hdlr(&after) >= hdlr(&before),
        "the handler was lost ({} before, {} after)",
        hdlr(&before),
        hdlr(&after)
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.m4a");
    std::fs::write(&path, &after).unwrap();
    assert_eq!(
        read_tags(&path).unwrap()[&CommonTag::Title],
        ["A new title"]
    );
}

/// A save through a symbolic link changes the file it points to and leaves the
/// link a link.
#[cfg(unix)]
#[test]
fn a_save_through_a_symbolic_link_changes_the_target_and_keeps_the_link() {
    let dir = tempfile::tempdir().unwrap();
    let real_dir = dir.path().join("real");
    std::fs::create_dir(&real_dir).unwrap();
    let real = real_dir.join("song.m4a");
    std::fs::copy(testdata("plain-tone.m4a"), &real).unwrap();
    let link = dir.path().join("link.m4a");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    write_tags(&link, &[(CommonTag::Title, "Through the link".into())]).unwrap();
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink(),
        "the link was replaced by a file"
    );
    assert_eq!(std::fs::read_link(&link).unwrap(), real);
    assert_eq!(
        read_tags(&real).unwrap()[&CommonTag::Title],
        ["Through the link"]
    );
    // Nothing is left in the folder of the target.
    let names: Vec<_> = std::fs::read_dir(&real_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["song.m4a"]);
}

/// A number outside what the file can hold, or a flag that is no flag, writes
/// nothing, and what is valid in the same call is still written.
#[test]
fn a_value_the_file_cannot_hold_is_not_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.m4a");
    std::fs::copy(testdata("plain-tone.m4a"), &path).unwrap();
    let before = read_tags(&path).unwrap();
    write_tags(
        &path,
        &[
            (CommonTag::TrackNumber, "70000".into()),
            (CommonTag::DiscNumber, "-1".into()),
            (CommonTag::TotalTracks, "many".into()),
            (CommonTag::Compilation, "maybe".into()),
            (CommonTag::Title, "Still written".into()),
        ],
    )
    .unwrap();
    let after = read_tags(&path).unwrap();
    assert_eq!(after[&CommonTag::Title], ["Still written"]);
    assert!(!mp4ameta::Tag::read_from_path(&path).unwrap().compilation());
    for tag in [
        CommonTag::TrackNumber,
        CommonTag::DiscNumber,
        CommonTag::TotalTracks,
    ] {
        assert_eq!(after.get(&tag), before.get(&tag), "{tag:?} was changed");
    }
}

/// The values that are fine are written, and read back.
#[test]
fn numbers_a_year_and_a_compilation_flag_are_written_when_valid() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.m4a");
    std::fs::copy(testdata("plain-tone.m4a"), &path).unwrap();
    write_tags(
        &path,
        &[
            (CommonTag::TrackNumber, "7".into()),
            (CommonTag::DiscNumber, "2".into()),
            (CommonTag::Year, "2024".into()),
            (CommonTag::Compilation, "true".into()),
        ],
    )
    .unwrap();
    let read = read_tags(&path).unwrap();
    assert_eq!(read[&CommonTag::TrackNumber], ["7"]);
    assert_eq!(read[&CommonTag::DiscNumber], ["2"]);
    assert!(read[&CommonTag::Year][0].starts_with("2024"));
    // The flag is not among the tags `read_tags` lists: read the atom itself.
    assert!(mp4ameta::Tag::read_from_path(&path).unwrap().compilation());
}
