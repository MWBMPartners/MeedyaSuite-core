// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! `save_with_typed_change`: input and output errors from the closures are
//! classified and tried again like the save's own (D-016), and a file that
//! cannot be verified is named as resolved.

use std::io;
use std::path::{Path, PathBuf};

use meedya_metadata::{save_with_typed_change, ChangeError, SaveError, SaveFailure, SaveSettings};

fn song(dir: &Path) -> PathBuf {
    let path = dir.join("song.m4a");
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/m4a/plain-tone.m4a");
    std::fs::copy(from, &path).unwrap();
    path
}

fn busy() -> io::Error {
    io::Error::from(io::ErrorKind::ResourceBusy)
}

/// An I/O failure is an `Io` save error, tried again, and remembered.
fn assert_retried(failure: SaveFailure, calls: u32) {
    let settings = SaveSettings::default();
    assert_eq!(calls, 1 + settings.retries.immediate);
    assert!(
        matches!(failure.error(), Some(SaveError::Io { .. })),
        "{failure}"
    );
    assert!(
        matches!(&failure, SaveFailure::RetryLater { .. }),
        "{failure:?}"
    );
}

#[test]
fn an_io_error_from_the_change_is_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = song(dir.path());
    let old = std::fs::read(&path).unwrap();
    let mut calls = 0;
    let failure = save_with_typed_change(
        &path,
        &SaveSettings::default(),
        None,
        &mut |_| {
            calls += 1;
            Err(ChangeError::Io(busy()))
        },
        None,
        &mut |_| panic!("the file can be verified"),
    )
    .unwrap_err();
    assert_retried(failure, calls);
    assert_eq!(std::fs::read(&path).unwrap(), old);
}

#[test]
fn an_io_error_from_the_check_is_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = song(dir.path());
    let mut calls = 0;
    let failure = save_with_typed_change(
        &path,
        &SaveSettings::default(),
        None,
        &mut |_| {
            calls += 1;
            Ok(())
        },
        Some(&|_: &Path| Err(ChangeError::from(busy()))),
        &mut |_| {},
    )
    .unwrap_err();
    assert_retried(failure, calls);
}

#[cfg(unix)]
#[test]
fn an_unverifiable_file_is_named_as_resolved() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real.m4a");
    std::fs::write(&real, b"\0\0\0\x10ftypM4A \0\0\0\0junk").unwrap();
    let link = dir.path().join("link.m4a");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let mut seen = Vec::new();
    save_with_typed_change(
        &link,
        &SaveSettings::default(),
        None,
        &mut |_| panic!("nothing is copied"),
        None,
        &mut |file| seen.push(file.to_path_buf()),
    )
    .unwrap_err();
    assert_eq!(seen, vec![real.canonicalize().unwrap()]);
}

#[test]
fn a_panic_naming_an_unverifiable_file_keeps_the_refusal() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("junk.m4a");
    let old = b"\0\0\0\x10ftypM4A \0\0\0\0junk";
    std::fs::write(&path, old).unwrap();
    let failure = save_with_typed_change(
        &path,
        &SaveSettings::default(),
        None,
        &mut |_| panic!("nothing is copied"),
        None,
        &mut |_| panic!("the caller's report failed"),
    )
    .unwrap_err();
    assert!(
        failure.to_string().contains("cannot be verified"),
        "{failure}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), old);
}

#[test]
fn a_change_error_describes_itself_and_keeps_its_source() {
    use std::error::Error;
    let error = ChangeError::from(busy());
    assert_eq!(
        error.to_string(),
        format!("reading or writing failed: {}", busy())
    );
    let source = error.source().and_then(|s| s.downcast_ref::<io::Error>());
    assert_eq!(source.map(io::Error::kind), Some(busy().kind()));
    let failed = ChangeError::Failed("no".into());
    assert_eq!(failed.to_string(), "no");
    assert!(failed.source().is_none());
}
