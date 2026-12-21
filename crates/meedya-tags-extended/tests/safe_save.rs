// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// `TagFile::save` goes through the one safe route (#121, #128).

use std::path::PathBuf;

use lofty::prelude::*;
use meedya_tags_extended::TagFile;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../meedya-metadata/tests/fixtures")
        .join(name)
}

fn copy_of(name: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::copy(fixture(name), &path).unwrap();
    (dir, path)
}

#[test]
fn a_saved_file_has_the_new_tag_and_leaves_nothing_behind() {
    let (dir, path) = copy_of("tone.flac");
    let mut file = TagFile::open(&path).unwrap();
    file.primary_tag_mut().set_title("A new title".into());
    file.save().unwrap();
    let again = TagFile::open(&path).unwrap();
    assert_eq!(
        again.primary_tag().unwrap().title().as_deref(),
        Some("A new title")
    );
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

/// #128: a FLAC with no padding and no seek table is not damaged by a save. It
/// is either saved whole or refused with the file as it was.
#[test]
fn a_flac_with_no_padding_is_saved_whole_or_refused_never_damaged() {
    let (dir, path) = copy_of("tone-nopad.flac");
    let before = std::fs::read(&path).unwrap();
    let mut file = TagFile::open(&path).unwrap();
    file.primary_tag_mut().set_title("A new title".into());
    match file.save() {
        Ok(()) => {
            let again = TagFile::open(&path).unwrap();
            assert_eq!(
                again.primary_tag().unwrap().title().as_deref(),
                Some("A new title")
            );
        }
        Err(why) => {
            eprintln!("refused: {why}");
            assert!(!why.is_empty());
            assert_eq!(std::fs::read(&path).unwrap(), before, "the file changed");
        }
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn a_panic_in_the_tag_library_refuses_the_save_and_leaves_the_file() {
    use meedya_metadata::{save_with_change, SaveSettings};
    let (_dir, path) = copy_of("tone.flac");
    let before = std::fs::read(&path).unwrap();
    let result = save_with_change(
        &path,
        &SaveSettings::default(),
        None,
        &mut |_| panic!("the tag library fell over"),
        None,
    );
    assert!(result.is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}
