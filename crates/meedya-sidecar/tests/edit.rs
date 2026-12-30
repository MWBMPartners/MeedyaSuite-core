// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! What an edit must not lose, and what it must refuse to write.

mod common;

use std::io::Cursor;
use std::time::{Duration, Instant};

use common::*;
use meedya_sidecar::{
    asset_key, scan, Difference, EditError, ExtensionKey, Fingerprint, Generator, Manifest, Match,
    MediaIdentity, NewAsset, NewEntry, Reason, SameFile, ScanLimits, Stamp, Timestamp, Tree,
    WriteError, HT4M,
};

const GIF: &[u8] = b"GIF89a\x10\0\x0c\0\0\0\0";

fn identity(name: &str, size: u64) -> MediaIdentity {
    let print = Fingerprint {
        algorithm: HT4M.into(),
        value: "a".repeat(64),
    };
    MediaIdentity::new(name, "matroska", size, Some(0), print)
}

fn stamp() -> Stamp {
    Stamp {
        generator: Generator {
            app: "writer".into(),
            version: None,
            build: None,
        },
        written: Timestamp::parse("2030-01-02T03:04:05Z").unwrap(),
    }
}

fn new_entry(media: MediaIdentity) -> NewEntry {
    NewEntry::new(media, stamp(), Vec::new(), Vec::new())
}

fn tree(json: &str) -> Tree {
    scan(json.as_bytes(), &ScanLimits::default()).unwrap()
}

fn matched(m: &Manifest, file: &MediaIdentity) -> SameFile {
    match m.match_entry(file).result {
        Match::SameFile(s) => s,
        other => panic!("{other:?}"),
    }
}

/// A manifest of one entry for `Clip.mkv`, and the proof for it.
fn one(more_entry: &str, more_top: &str) -> (Manifest, SameFile) {
    let m = read(&manifest(&[entry(1, MEDIA, more_entry)], more_top)).unwrap();
    let at = matched(&m, &identity("Clip.mkv", 1));
    (m, at)
}

fn pool(assets: &[String]) -> String {
    format!(r#","assets":{{{}}}"#, assets.join(","))
}

fn first(m: &Manifest) -> Tree {
    m.entries().next().unwrap().tree().clone()
}

fn list(entry: &Tree, name: &str) -> Vec<Tree> {
    match entry.get(name) {
        Some(Tree::List(l)) => l.clone(),
        _ => Vec::new(),
    }
}

fn keeping(more: impl FnOnce(&mut NewEntry)) -> NewEntry {
    let mut new = new_entry(identity("Clip.mkv", 1));
    more(&mut new);
    new
}

#[test]
fn a_scope_member_of_a_record_that_is_not_a_tag_is_untouched() {
    let picture = format!(
        r#"{{"role":"cover-front","asset":"{}","scope":"print"}}"#,
        key(PNG)
    );
    let (mut m, at) = one(
        &format!(r#","pictures":[{picture}]"#),
        &pool(&[asset("image/png", PNG)]),
    );
    // The app hands the record back as it was.
    m.replace_entry(&at, keeping(|e| e.pictures = vec![tree(&picture)]))
        .unwrap();
    let got = list(&first(&m), "pictures");
    assert_eq!(got[0].get("scope"), Some(&Tree::Text("print".into())));
}

#[test]
fn records_of_an_unknown_role_or_kind_are_kept_with_their_bytes() {
    let k = key(PNG);
    let (mut m, at) = one(
        &format!(
            concat!(
                r#","tags":[{{"scope":{{"kind":"stream-group"}},"name":"T","values":[{{"text":"x"}}]}}]"#,
                r#","pictures":[{{"role":"hologram","asset":"{k}"}},{{"role":"logo","asset":"{k}"}}]"#,
                r#","attachments":[{{"role":"subtitle-pack","asset":"{k}"}}]"#
            ),
            k = k
        ),
        &pool(&[asset("image/png", PNG)]),
    );
    m.replace_entry(&at, keeping(|_| ())).unwrap();
    let got = first(&m);
    assert_eq!(list(&got, "tags").len(), 1);
    // The known logo was deleted; the unknown ones stay.
    assert_eq!(list(&got, "pictures").len(), 1);
    assert_eq!(list(&got, "attachments").len(), 1);
    assert_eq!(m.asset_keys().count(), 1);
}

#[test]
fn a_chapter_that_moves_keeps_its_unknown_members() {
    let old = concat!(
        r#","editions":[{"uid":"1","chapters":[{"uid":"10","start":0,"end":null,"children":["#,
        r#"{"uid":"11","start":1,"end":null,"u":"promoted"}]}]},"#,
        r#"{"uid":"2","chapters":[{"uid":"20","start":0,"end":null,"u":"moved"}]}]"#
    );
    let (mut m, at) = one(old, "");
    let new = concat!(
        r#"{"uid":"1","chapters":[{"uid":"10","start":0,"end":null},"#,
        r#"{"uid":"11","start":1,"end":null},"#,
        r#"{"uid":null,"start":2,"end":null,"children":[{"uid":"20","start":3,"end":null}]}]}"#
    );
    m.replace_entry(&at, keeping(|e| e.editions = vec![tree(new)]))
        .unwrap();
    let text = format!("{:?}", first(&m));
    assert!(text.contains("promoted") && text.contains("moved"));
}

#[test]
fn a_chapter_reference_matches_whatever_its_member_order() {
    let k = key(PNG);
    let (mut m, at) = one(
        &format!(
            r#","pictures":[{{"role":"chapter","asset":"{k}","chapter":{{"edition":0,"path":[0],"start":5}},"u":"kept"}}]"#
        ),
        &pool(&[asset("image/png", PNG)]),
    );
    let new = format!(
        r#"{{"role":"chapter","asset":"{k}","chapter":{{"start":5,"path":[0],"edition":0}}}}"#
    );
    m.replace_entry(&at, keeping(|e| e.pictures = vec![tree(&new)]))
        .unwrap();
    let got = list(&first(&m), "pictures");
    assert_eq!(got[0].get("u"), Some(&Tree::Text("kept".into())));
}

#[test]
fn identical_records_are_paired_first_when_keys_repeat() {
    let tag = |text: &str, more: &str| {
        format!(r#"{{"scope":{{"kind":"file"}},"name":"T","values":[{{"text":"{text}"}}]{more}}}"#)
    };
    let (mut m, at) = one(
        &format!(
            r#","tags":[{},{}]"#,
            tag("first", r#","u":"of-first""#),
            tag("second", r#","u":"of-second""#)
        ),
        "",
    );
    let new = tree(&tag("second", ""));
    m.replace_entry(&at, keeping(|e| e.tags = vec![new]))
        .unwrap();
    let got = list(&first(&m), "tags");
    assert_eq!(got[0].get("u"), Some(&Tree::Text("of-second".into())));
}

#[test]
fn an_entry_added_since_the_match_is_a_conflict() {
    let (_, at) = one("", "");
    let two = [entry(1, MEDIA, ""), entry(2, MEDIA, "")];
    let mut m = read(&manifest(&two, "")).unwrap();
    let key = ExtensionKey::new("org.example.app").unwrap();
    assert_eq!(
        m.set_entry_extension(&at, &key, tree("{}"), &stamp()),
        Err(EditError::Conflict)
    );
    assert_eq!(
        m.rebase_entry(&at, identity("Clip.mkv", 7), &stamp()),
        Err(EditError::Conflict)
    );
    assert_eq!(
        m.replace_entry(&at, keeping(|_| ())),
        Err(EditError::Conflict)
    );
}

#[test]
fn a_renamed_file_has_its_new_name_written() {
    let mut m = read(&manifest(&[entry(1, MEDIA, "")], "")).unwrap();
    let at = matched(&m, &identity("Renamed.mkv", 1));
    let key = ExtensionKey::new("org.example.app").unwrap();
    for _ in 0..2 {
        m.set_entry_extension(&at, &key, tree("{}"), &stamp())
            .unwrap();
    }
    assert_eq!(m.entries().next().unwrap().file_name(), Some("Renamed.mkv"));
}

#[test]
fn what_was_not_measured_again_stays_for_the_same_file_only() {
    let media = MEDIA.replace(
        r#""durationNs":0"#,
        &format!(
            r#""durationNs":0,"sha256":"{}","segmentUid":"{}","contentDigest":{{"algorithm":"x","value":"1"}},"streams":[]"#,
            "a".repeat(64),
            "b".repeat(32)
        ),
    );
    let mut m = read(&manifest(&[entry(1, &media, "")], "")).unwrap();
    let at = matched(&m, &identity("Clip.mkv", 1));
    m.replace_entry(&at, keeping(|_| ())).unwrap();
    let got = first(&m);
    for name in ["sha256", "segmentUid", "contentDigest", "streams"] {
        assert!(got.get("media").unwrap().get(name).is_some(), "{name}");
    }
    let at = matched(&m, &identity("Clip.mkv", 1));
    m.replace_entry(&at, new_entry(identity("Clip.mkv", 2)))
        .unwrap();
    let got = first(&m);
    for name in ["sha256", "segmentUid", "contentDigest", "streams"] {
        assert!(got.get("media").unwrap().get(name).is_none(), "{name}");
    }
}

#[test]
fn a_supplied_asset_nothing_names_is_refused() {
    let (mut m, at) = one("", "");
    let new = keeping(|e| {
        e.assets = vec![NewAsset {
            media_type: "image/png".into(),
            bytes: PNG.to_vec(),
        }];
    });
    assert_eq!(
        m.replace_entry(&at, new),
        Err(EditError::UnnamedAsset(asset_key(PNG)))
    );
}

#[test]
fn bytes_held_as_opaque_are_not_passed_off_as_a_picture() {
    let holds = format!(r#","x":"{}""#, key(PNG));
    let (mut m, at) = one(&holds, &pool(&[asset("application/octet-stream", PNG)]));
    let new = keeping(|e| {
        e.pictures = vec![tree(&format!(
            r#"{{"role":"logo","asset":"{}"}}"#,
            key(PNG)
        ))];
        e.assets = vec![NewAsset {
            media_type: "image/png".into(),
            bytes: PNG.to_vec(),
        }];
    });
    assert_eq!(
        m.replace_entry(&at, new),
        Err(EditError::AssetTypeConflict(asset_key(PNG)))
    );
}

#[test]
fn an_external_asset_is_kept_when_its_record_goes() {
    let external = format!(
        r#""{}":{{"type":"image/png","bytes":1,"external":{{}}}}"#,
        key(PNG)
    );
    let (mut m, at) = one(
        &format!(r#","pictures":[{{"role":"logo","asset":"{}"}}]"#, key(PNG)),
        &pool(&[external]),
    );
    m.replace_entry(&at, keeping(|_| ())).unwrap();
    assert_eq!(m.asset_keys().count(), 1);
}

#[test]
fn gif_is_a_picture_only_as_copied_from_a_file() {
    let picture = |origin: &str| {
        tree(&format!(
            r#"{{"role":"logo","asset":"{}","origin":"{origin}"}}"#,
            key(GIF)
        ))
    };
    let add = |origin: &str| {
        let mut m = Manifest::new(stamp().generator, stamp().written);
        m.add_entry(keeping(|e| {
            e.pictures = vec![picture(origin)];
            e.assets = vec![NewAsset {
                media_type: "image/gif".into(),
                bytes: GIF.to_vec(),
            }];
        }))
        .map(|_| ())
    };
    assert_eq!(add("carried"), Ok(()));
    assert_eq!(add("kept"), Ok(()));
    assert_eq!(
        add("chosen"),
        Err(EditError::ItemRefused(Reason::TypeNotAllowed))
    );

    for (origin, expected) in [
        ("carried", None),
        ("downloaded", Some(Reason::TypeNotAllowed)),
    ] {
        let text = manifest(
            &[entry(
                1,
                MEDIA,
                &format!(
                    r#","pictures":[{{"role":"logo","asset":"{}","origin":"{origin}"}}]"#,
                    key(GIF)
                ),
            )],
            &pool(&[asset("image/gif", GIF)]),
        );
        let m = read(&text).unwrap();
        let got = m.read_asset(&key(GIF), &mut source(&text));
        assert_eq!(got.err().and_then(|e| e.reason()), expected, "{origin}");
    }
}

#[test]
fn only_canonical_languages_are_newly_written() {
    let tag = |language: &str| {
        format!(
            r#"{{"scope":{{"kind":"file"}},"name":"T","values":[{{"text":"x","language":"{language}"}}]}}"#
        )
    };
    let chapters = |language: &str| {
        format!(
            r#"{{"uid":null,"chapters":[{{"uid":null,"start":0,"end":null,"names":[{{"name":"n","language":"{language}"}}]}}]}}"#
        )
    };
    for bad in ["English", "en-gb", "123"] {
        let (mut m, at) = one("", "");
        let refused = Err(EditError::NotCanonicalLanguage(bad.into()));
        let new = keeping(|e| e.tags = vec![tree(&tag(bad))]);
        assert_eq!(m.replace_entry(&at, new), refused);
        let new = keeping(|e| e.editions = vec![tree(&chapters(bad))]);
        assert_eq!(m.replace_entry(&at, new), refused);
    }
    // One the entry already holds is existing data and stays.
    let (mut m, at) = one(&format!(r#","tags":[{}]"#, tag("English")), "");
    let new = keeping(|e| e.tags = vec![tree(&tag("English")), tree(&tag("en-GB"))]);
    m.replace_entry(&at, new).unwrap();
}

#[test]
fn our_own_fingerprint_must_be_64_hex_digits() {
    for bad in ["aa".to_owned(), "A".repeat(64), "g".repeat(64)] {
        let media = MEDIA.replace(&"a".repeat(64), &bad);
        let fault = read(&manifest(&[entry(1, &media, "")], "")).err();
        assert_eq!(
            fault.and_then(|e| e.reason()),
            Some(Reason::SchemaViolation),
            "{bad}"
        );
        let other = media.replace(HT4M, "other");
        assert!(read(&manifest(&[entry(1, &other, "")], "")).is_ok());
    }
}

#[test]
fn non_ascii_bytes_in_old_asset_data_are_not_copied() {
    let text = manifest(&[entry(1, MEDIA, "")], &pool(&[asset("image/png", PNG)]));
    let m = read(&text).unwrap();
    let data = b64(PNG);
    let changed = text.replace(&data, &format!("é{}", &data[2..]));
    assert_eq!(changed.len(), text.len());
    assert!(matches!(
        m.write_to(Vec::new(), Some(Cursor::new(changed.into_bytes()))),
        Err(WriteError::SourceChanged)
    ));
}

#[test]
fn many_differing_tags_are_compared_quickly() {
    let tags = |value: &str| {
        let all: Vec<String> = (0..50_000)
            .map(|i| {
                format!(
                    r#"{{"scope":{{"kind":"file"}},"name":"T{i}","values":[{{"text":"{value}"}}]}}"#
                )
            })
            .collect();
        format!(r#","tags":[{}]"#, all.join(","))
    };
    let text = manifest(
        &[
            entry(1, MEDIA, &tags("a")),
            entry(
                2,
                &MEDIA
                    .replace("Clip.mkv", "B.mkv")
                    .replace(r#""sizeBytes":1"#, r#""sizeBytes":2"#),
                &tags("b"),
            ),
        ],
        "",
    );
    let m = read(&text).unwrap();
    let at = matched(&m, &identity("Clip.mkv", 1));
    let started = Instant::now();
    let found: Vec<Difference> = m.differences_from(&at, &["B.mkv"]);
    assert_eq!(found.len(), 50_000);
    assert!(started.elapsed() < Duration::from_secs(4));
}
