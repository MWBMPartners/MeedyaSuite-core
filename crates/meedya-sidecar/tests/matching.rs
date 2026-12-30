// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! The fingerprint, the sidecar's name and choosing an entry.

mod common;

use std::ffi::OsStr;
use std::io::Cursor;

use common::*;
use meedya_sidecar::{
    fingerprint_ht4m, sidecar_name_for, Difference, Fingerprint, Match, MediaIdentity, Reason,
};

fn hex(bytes: [u8; 32]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Byte i is i mod 251. The expected values were calculated apart from this
/// code with:
///
/// ```text
/// python3 -c 'import hashlib
/// for n in (0, 1, 8388608, 8388609):
///     d = bytes(i % 251 for i in range(n))
///     part = d if n <= 8388608 else d[:4194304] + d[-4194304:]
///     print(n, hashlib.sha256(n.to_bytes(8, "big") + part).hexdigest())'
/// ```
#[test]
fn fingerprints_at_the_edges() {
    for (size, expected) in [
        (
            0u64,
            "af5570f5a1810b7af78caf4bc70a660f0df51e42baf91d4de5b2328de0e83dfc",
        ),
        (
            1,
            "e64cf59bfbcf3c5743ccd9eda3a811a7966689717a8499e5b1ef0cb1f33bf4b6",
        ),
        (
            8 << 20,
            "727b87a2800b0af2b74175d85d94604d2bd6c24fd21c656260c4786ebbdaa269",
        ),
        (
            (8 << 20) + 1,
            "201ae049a7cd301e860e53221901dba71ada00be91c6ef3e69269395711d9524",
        ),
    ] {
        let data: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
        let got = fingerprint_ht4m(&mut Cursor::new(data), size).unwrap();
        assert_eq!(hex(got), expected, "{size}");
    }
    let short = fingerprint_ht4m(&mut Cursor::new(vec![0; 3]), 4);
    assert_eq!(short.unwrap_err().kind(), std::io::ErrorKind::UnexpectedEof);
}

#[test]
fn the_sidecar_name() {
    let name = |n: &str| sidecar_name_for(OsStr::new(n)).map(|s| s.into_string().unwrap());
    for (media, expected) in [
        ("Concert.mkv", "Concert.meedyameta"),
        ("Concert.2024.mkv", "Concert.2024.meedyameta"),
        (".hidden", ".hidden.meedyameta"),
        (".hidden.mkv", ".hidden.meedyameta"),
        ("Concert", "Concert.meedyameta"),
        ("Concert (2).mkv", "Concert (2).meedyameta"),
    ] {
        assert_eq!(name(media).as_deref(), Some(expected), "{media}");
    }
    for bad in ["", ".", "..", "a/b.mkv", "a.mkv/"] {
        assert_eq!(name(bad), None, "{bad}");
    }
}

#[cfg(unix)]
#[test]
fn a_name_that_is_not_text_keeps_its_bytes() {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let name = sidecar_name_for(OsStr::from_bytes(b"\xff\xfe.mkv")).unwrap();
    assert_eq!(name.into_vec(), b"\xff\xfe.meedyameta");
}

fn media(name: &str, size: u64, duration: &str, more: &str) -> String {
    format!(
        r#"{{"fileName":"{name}","container":"matroska","sizeBytes":{size},"durationNs":{duration},"fingerprint":{{"algorithm":"sha256-ht4m","value":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}{more}}}"#
    )
}

fn file(name: &str, size: u64, duration: Option<u64>) -> MediaIdentity {
    let print = Fingerprint {
        algorithm: "sha256-ht4m".into(),
        value: "a".repeat(64),
    };
    MediaIdentity::new(name, "matroska", size, duration, print)
}

/// The match of `wanted` in a manifest of one entry.
fn matched(entry_media: &str, wanted: &MediaIdentity) -> (Match, Vec<Reason>) {
    let report = read(&manifest(&[entry(1, entry_media, "")], ""))
        .unwrap()
        .match_entry(wanted);
    (report.result, report.notes)
}

fn is_same(entry_media: &str, wanted: &MediaIdentity) -> bool {
    matches!(matched(entry_media, wanted).0, Match::SameFile(_))
}

#[test]
fn duration_and_sha256_rules() {
    let m = media("A.mkv", 5, "1000000000", "");
    assert!(is_same(&m, &file("A.mkv", 5, Some(1_001_000_000))));
    assert!(is_same(&m, &file("A.mkv", 5, Some(999_000_000))));
    assert!(!is_same(&m, &file("A.mkv", 5, Some(1_001_000_001))));
    assert!(!is_same(&m, &file("A.mkv", 5, None)));
    let unknown = media("A.mkv", 5, "null", "");
    assert!(is_same(&unknown, &file("A.mkv", 5, None)));
    assert!(!is_same(&unknown, &file("A.mkv", 5, Some(0))));

    let sha = "b".repeat(64);
    let with = media("A.mkv", 5, "null", &format!(r#","sha256":"{sha}""#));
    let mut wanted = file("A.mkv", 5, None);
    assert!(is_same(&with, &wanted), "only one side has it");
    wanted.sha256 = Some(sha);
    assert!(is_same(&with, &wanted));
    assert!(is_same(&unknown, &wanted));
    wanted.sha256 = Some("c".repeat(64));
    assert!(!is_same(&with, &wanted));
}

#[test]
fn stale_name_differs_same_content_and_conflict() {
    let m = media("é.mkv", 5, "null", "");
    // Decomposed, as macOS may store it: the same name.
    let (result, notes) = matched(&m, &file("e\u{301}.mkv", 5, None));
    assert!(matches!(result, Match::SameFile(_)) && notes.is_empty());
    let (result, _) = matched(&m, &file("e\u{301}.mkv", 6, None));
    assert!(matches!(result, Match::Stale(_)));
    let (result, notes) = matched(&m, &file("B.mkv", 5, None));
    assert!(matches!(result, Match::SameFile(_)));
    assert_eq!(notes, [Reason::NameDiffers]);
    assert_eq!(matched(&m, &file("B.mkv", 6, None)).0, Match::None);

    let digest = Fingerprint {
        algorithm: "x".into(),
        value: "1".into(),
    };
    let with = media(
        "A.mkv",
        5,
        "null",
        r#","contentDigest":{"algorithm":"x","value":"1"}"#,
    );
    let mut wanted = file("B.mkv", 6, None);
    wanted.content_digest = Some(digest);
    assert!(matches!(matched(&with, &wanted).0, Match::SameContent(_)));
    wanted.content_digest.as_mut().unwrap().algorithm = "y".into();
    assert_eq!(matched(&with, &wanted).0, Match::None);

    let two = manifest(&[entry(1, &m, ""), entry(2, &m, "")], "");
    let report = read(&two).unwrap().match_entry(&file("é.mkv", 5, None));
    assert!(matches!(&report.result, Match::Conflict(ids) if ids.len() == 2));
    assert_eq!(report.notes, [Reason::EntriesConflict]);
}

#[test]
fn a_read_only_manifest_matches_nothing() {
    let text = manifest(&[entry(1, &media("A.mkv", 5, "null", ""), "")], "")
        .replace(r#""1.0""#, r#""2.0""#);
    let report = read(&text).unwrap().match_entry(&file("A.mkv", 5, None));
    assert_eq!(report.result, Match::None);
}

#[test]
fn differences_between_entries_for_files_that_are_there() {
    let tag = |name: &str, value: &str| {
        format!(
            r#","tags":[{{"scope":{{"kind":"file"}},"name":"{name}","values":[{{"text":"{value}"}}]}}]"#
        )
    };
    let text = manifest(
        &[
            entry(1, &media("A.mkv", 5, "null", ""), &tag("TITLE", "one")),
            entry(2, &media("A.mp4", 6, "null", ""), &tag("title", "two")),
        ],
        "",
    );
    let m = read(&text).unwrap();
    let Match::SameFile(used) = m.match_entry(&file("A.mkv", 5, None)).result else {
        panic!("no match")
    };
    assert_eq!(
        m.differences_from(&used, &["A.mkv", "A.mp4"]),
        [Difference::Tag("TITLE".into())]
    );
    assert!(m.differences_from(&used, &["A.mkv"]).is_empty());
}
