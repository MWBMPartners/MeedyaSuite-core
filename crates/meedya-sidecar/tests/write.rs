// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Changing a manifest and writing it out.

mod common;

use std::io::Cursor;

use common::*;
use meedya_sidecar::{
    asset_key, scan, EditError, ExtensionKey, Fingerprint, Generator, Manifest, Match,
    MediaIdentity, NewAsset, NewEntry, Reason, SameFile, ScanLimits, Stamp, Timestamp, Tree,
    WriteError, WriteLimits,
};

fn identity(name: &str, size: u64) -> MediaIdentity {
    let print = Fingerprint {
        algorithm: "sha256-ht4m".into(),
        value: "a".repeat(64),
    };
    MediaIdentity::new(name, "matroska", size, Some(0), print)
}

fn media(name: &str, size: u64) -> String {
    MEDIA
        .replace("Clip.mkv", name)
        .replace(r#""sizeBytes":1"#, &format!(r#""sizeBytes":{size}"#))
}

fn stamp() -> Stamp {
    Stamp {
        generator: Generator {
            app: "writer".into(),
            version: Some("2".into()),
            build: Some(7),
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

/// The tree of a text, with every asset string's text in place of its span.
fn parsed(text: &[u8]) -> Tree {
    fn fill(t: Tree, text: &[u8]) -> Tree {
        match t {
            Tree::Data(s) => Tree::Text(
                String::from_utf8(text[s.start as usize..(s.start + s.len) as usize].to_vec())
                    .unwrap(),
            ),
            Tree::List(l) => Tree::List(l.into_iter().map(|v| fill(v, text)).collect()),
            Tree::Object(m) => {
                Tree::Object(m.into_iter().map(|(n, v)| (n, fill(v, text))).collect())
            }
            other => other,
        }
    }
    fill(scan(text, &ScanLimits::default()).unwrap(), text)
}

fn write(m: &Manifest, old: &str) -> Vec<u8> {
    let mut out = Vec::new();
    m.write_to(&mut out, Some(source(old))).unwrap();
    out
}

fn matched(m: &Manifest, file: &MediaIdentity) -> SameFile {
    match m.match_entry(file).result {
        Match::SameFile(s) => s,
        other => panic!("{other:?}"),
    }
}

/// Member `name` of entry `i`.
fn entry_of(t: &Tree, i: usize) -> &Tree {
    let Some(Tree::List(entries)) = t.get("entries") else {
        panic!("no entries")
    };
    &entries[i]
}

fn names(t: &Tree) -> Vec<&str> {
    let Tree::Object(m) = t else {
        panic!("not an object")
    };
    m.iter().map(|(n, _)| n.as_str()).collect()
}

const OTHER: &[u8] = b"kept only for an unknown section";
const GONE: &[u8] = b"named by one removed picture only";

/// Three entries; the second has unknown members at every level of the table.
fn three() -> String {
    let second = format!(
        concat!(
            r#","x":1,"tags":[{{"scope":{{"kind":"file","s":1}},"name":"TITLE","u":"tag","values":[{{"text":"old"}}]}}]"#,
            r#","editions":[{{"uid":"5","u":"edition","chapters":[{{"uid":null,"start":0,"end":null,"u":"chapter","children":[{{"uid":"9","start":1,"end":2,"u":"child"}}]}}]}}]"#,
            r#","pictures":[{{"role":"cover-front","asset":"{png}","u":"picture"}},{{"role":"logo","asset":"{gone}"}},{{"role":"fanart","asset":"{other}"}}]"#,
            r#","attachments":[{{"role":"other","asset":"{png}","u":"attachment"}}]"#,
            r#","extensions":{{"org.example.app":{{"version":3,"k":[1,2]}}}},"z":2"#
        ),
        png = key(PNG),
        gone = key(GONE),
        other = key(OTHER),
    );
    let entries = [
        entry(1, &media("A.mkv", 1), r#","mine":"first""#),
        entry(2, &media("B.mkv", 2), &second),
        entry(3, &media("C.mkv", 3), r#","mine":"third""#),
    ];
    let assets = [
        asset("image/png", PNG),
        asset("application/octet-stream", GONE),
        asset("application/octet-stream", OTHER),
    ];
    manifest(
        &entries,
        &format!(
            r#","unknownSection":{{"holds":"{}"}},"integrity":{{}},"assets":{{{}}}"#,
            key(OTHER),
            assets.join(",")
        ),
    )
}

fn replacement() -> NewEntry {
    let mut new = new_entry(identity("B.mkv", 2));
    new.tags = vec![tree(
        r#"{"scope":{"kind":"file"},"name":"TITLE","values":[{"text":"new"}]}"#,
    )];
    new.editions = vec![tree(
        r#"{"uid":"5","chapters":[{"uid":null,"start":0,"end":null,"children":[{"uid":"9","start":1,"end":3}]}]}"#,
    )];
    new.pictures = vec![tree(&format!(
        r#"{{"role":"cover-front","asset":"{}"}}"#,
        key(PNG)
    ))];
    new.attachments = vec![tree(&format!(
        r#"{{"role":"other","asset":"{}"}}"#,
        key(PNG)
    ))];
    new
}

#[test]
fn changing_one_entry_of_three_keeps_everything_else() {
    let old = three();
    let mut m = read(&old).unwrap();
    let found = matched(&m, &identity("B.mkv", 2));
    m.replace_entry(&found, replacement()).unwrap();
    let out = write(&m, &old);
    let (was, now) = (parsed(old.as_bytes()), parsed(&out));

    assert_eq!(entry_of(&now, 0), entry_of(&was, 0));
    assert_eq!(entry_of(&now, 2), entry_of(&was, 2));
    assert_eq!(now.get("unknownSection"), was.get("unknownSection"));
    assert_eq!(now.get("integrity"), None);

    let second = entry_of(&now, 1);
    assert_eq!(names(second), names(entry_of(&was, 1)), "member order");
    assert_eq!(second.get("x"), Some(&Tree::Int(1)));
    assert_eq!(
        second.get("extensions"),
        entry_of(&was, 1).get("extensions")
    );
    let text = String::from_utf8(out.clone()).unwrap();
    for unknown in [
        "tag",
        "edition",
        "chapter",
        "child",
        "picture",
        "attachment",
    ] {
        assert!(text.contains(&format!(r#""u": "{unknown}""#)), "{unknown}");
    }
    assert!(text.contains(r#""s": 1"#) && text.contains(r#""new""#));
    assert!(!text.contains(r#""old""#));

    // The logo's asset went; the one the unknown section names stayed.
    assert_eq!(m.asset_keys().collect::<Vec<_>>(), [key(PNG), key(OTHER)]);
    let Some(Tree::Object(assets)) = now.get("assets") else {
        panic!("no assets")
    };
    let Some(Tree::Object(before)) = was.get("assets") else {
        panic!("no assets")
    };
    assert_eq!(assets[1], before[2]);
    assert_eq!(assets[0].1.get("data"), before[0].1.get("data"));

    // Read, written again: the same bytes.
    let again = read(&text).unwrap();
    assert_eq!(write(&again, &text), out);
    let got = again.read_asset(&key(PNG), &mut Cursor::new(out.clone()));
    assert_eq!(got.unwrap().bytes, PNG);
}

#[test]
fn an_asset_another_entry_names_is_not_removed() {
    let pictures = format!(r#","pictures":[{{"role":"logo","asset":"{}"}}]"#, key(PNG));
    let old = manifest(
        &[
            entry(1, &media("A.mkv", 1), &pictures),
            entry(2, &media("B.mkv", 2), &pictures),
        ],
        &format!(r#","assets":{{{}}}"#, asset("image/png", PNG)),
    );
    let mut m = read(&old).unwrap();
    let a = matched(&m, &identity("A.mkv", 1));
    m.replace_entry(&a, new_entry(identity("A.mkv", 1)))
        .unwrap();
    assert_eq!(m.asset_keys().count(), 1);
    let b = matched(&m, &identity("B.mkv", 2));
    m.replace_entry(&b, new_entry(identity("B.mkv", 2)))
        .unwrap();
    assert_eq!(m.asset_keys().count(), 0);
    write(&m, &old);
}

#[test]
fn a_new_manifest_round_trips() {
    let mut m = Manifest::new(stamp().generator, stamp().written);
    let mut empty = Vec::new();
    assert!(matches!(
        m.write_to(&mut empty, None::<Cursor<Vec<u8>>>),
        Err(WriteError::Refused(Reason::SchemaViolation))
    ));
    assert!(empty.is_empty());

    let mut new = new_entry(identity("A.mkv", 1));
    new.pictures = vec![tree(&format!(
        r#"{{"role":"cover-front","asset":"{}"}}"#,
        asset_key(PNG)
    ))];
    new.assets = vec![NewAsset {
        media_type: "image/png".into(),
        bytes: PNG.to_vec(),
    }];
    new.tags = vec![tree(
        "{\"scope\":{\"kind\":\"file\"},\"name\":\"T\",\"values\":[{\"text\":\"a\\n\\u0000\\\"\\\\\\u202e é\"}]}",
    )];
    let id = m.add_entry(new.clone()).unwrap();
    assert_eq!(id.as_str().len(), 32);
    let mut out = Vec::new();
    m.write_to(&mut out, None::<Cursor<Vec<u8>>>).unwrap();
    let text = String::from_utf8(out.clone()).unwrap();
    assert!(text.ends_with("}\n") && !text.contains('\r'));
    let top = parsed(&out);
    assert_eq!(
        names(&top),
        [
            "format",
            "schemaVersion",
            "generator",
            "written",
            "entries",
            "assets"
        ]
    );
    let again = read(&text).unwrap();
    assert_eq!(write(&again, &text), out);
    let got = again.read_asset(&asset_key(PNG), &mut source(&text));
    assert_eq!(got.unwrap().size, Some((16, 12)));
    let tag = entry_of(&top, 0).get("tags").unwrap();
    assert_eq!(tag, &Tree::List(new.tags.clone()));

    assert_eq!(m.add_entry(new), Err(EditError::AlreadyDescribed));
}

#[test]
fn a_change_the_reader_would_refuse_is_not_made() {
    let mut m = Manifest::new(stamp().generator, stamp().written);
    let base = || new_entry(identity("A.mkv", 1));
    let refused = |m: &mut Manifest, entry: NewEntry| m.add_entry(entry).unwrap_err();

    let mut bad = base();
    bad.media.file_name = "../A.mkv".into();
    assert_eq!(refused(&mut m, bad), EditError::Invalid(Reason::PathInName));
    let mut bad = base();
    bad.media.duration_ns = Some(1 << 53);
    assert_eq!(
        refused(&mut m, bad),
        EditError::Invalid(Reason::IntegerTooLarge)
    );
    let mut bad = base();
    bad.tags = vec![tree(r#"{"name":"T"}"#)];
    assert_eq!(
        refused(&mut m, bad),
        EditError::Invalid(Reason::SchemaViolation)
    );
    let mut bad = base();
    bad.pictures = vec![tree(&format!(
        r#"{{"role":"logo","asset":"{}"}}"#,
        key(PNG)
    ))];
    assert_eq!(refused(&mut m, bad), EditError::MissingAsset(key(PNG)));
    let mut bad = base();
    bad.assets = vec![NewAsset {
        media_type: "image/jpeg".into(),
        bytes: PNG.to_vec(),
    }];
    assert_eq!(
        refused(&mut m, bad),
        EditError::ItemRefused(Reason::TypeMismatch)
    );
    let mut bad = base();
    bad.assets = vec![NewAsset {
        media_type: "application/octet-stream".into(),
        bytes: vec![0; (1 << 20) + 1],
    }];
    m.set_write_limits(WriteLimits::default().with_other(1 << 20));
    assert!(matches!(
        refused(&mut m, bad),
        EditError::OverSetting { .. }
    ));
    assert_eq!(m.entries().count(), 0);

    // More than the metadata limit is found when writing.
    let tags = format!(
        r#"{{"scope":{{"kind":"file"}},"name":"T","values":[{{"text":"{}"}}]}}"#,
        "a".repeat(60_000)
    );
    let mut big = base();
    big.tags = vec![tree(&tags); 1200];
    m.add_entry(big).unwrap();
    let mut out = Vec::new();
    assert!(matches!(
        m.write_to(&mut out, None::<Cursor<Vec<u8>>>),
        Err(WriteError::Refused(Reason::MetadataTooLarge))
    ));
    assert!(out.is_empty());
}

#[test]
fn a_65th_entry_is_not_added() {
    let entries: Vec<String> = (1..=64)
        .map(|i| entry(i, &media("A.mkv", u64::from(i)), ""))
        .collect();
    let mut m = read(&manifest(&entries, "")).unwrap();
    assert_eq!(
        m.add_entry(new_entry(identity("Z.mkv", 900))),
        Err(EditError::TooManyEntries)
    );
}

#[test]
fn every_edit_of_a_read_only_manifest_refuses() {
    let old = three();
    let found = matched(&read(&old).unwrap(), &identity("B.mkv", 2));
    let key = ExtensionKey::new("com.meedyasuite.dl").unwrap();
    for (text, reason) in [
        (old.replace(r#""1.0""#, r#""2.0""#), Reason::NewerMajor),
        (
            old.replacen('{', r#"{"mustUnderstand":["x.y"],"#, 1),
            Reason::MustUnderstand,
        ),
    ] {
        let mut m = read(&text).unwrap();
        let no = EditError::ReadOnly(reason);
        assert_eq!(
            m.add_entry(new_entry(identity("Z.mkv", 9))),
            Err(no.clone())
        );
        assert_eq!(m.replace_entry(&found, replacement()), Err(no.clone()));
        assert_eq!(
            m.set_entry_extension(&found, &key, tree("{}"), &stamp()),
            Err(no.clone())
        );
        assert_eq!(
            m.rebase_entry(&found, identity("B.mkv", 5), &stamp()),
            Err(no)
        );
        assert!(matches!(
            m.write_to(Vec::new(), Some(source(&text))),
            Err(WriteError::ReadOnly(_))
        ));
    }
}

#[test]
fn extensions_and_rebasing() {
    let media_more = media("A.mkv", 1).replace(
        r#""durationNs":0"#,
        &format!(
            r#""durationNs":0,"sha256":"{}","segmentUid":"{}","future":true"#,
            "a".repeat(64),
            "b".repeat(32)
        ),
    );
    let old = manifest(
        &[entry(
            1,
            &media_more,
            r#","extensions":{"com.meedyasuite.analysis":{"version":2,"block":"QQ=="}}"#,
        )],
        "",
    );
    let mut m = read(&old).unwrap();
    let found = matched(&m, &identity("A.mkv", 1));
    let ours = ExtensionKey::new("com.meedyasuite.presentation").unwrap();
    m.set_entry_extension(&found, &ours, tree(r#"{"version":1}"#), &stamp())
        .unwrap();
    let analysis = ExtensionKey::new("com.meedyasuite.analysis").unwrap();
    assert_eq!(
        m.set_entry_extension(&found, &analysis, tree(r#"{"version":1}"#), &stamp()),
        Err(EditError::NewerExtension("com.meedyasuite.analysis".into()))
    );
    assert_eq!(ExtensionKey::new("plain"), Err(EditError::BadExtensionKey));

    let now = identity("A.mkv", 10);
    m.rebase_entry(&found, now.clone(), &stamp()).unwrap();
    // The old proof no longer holds.
    assert_eq!(
        m.rebase_entry(&found, now.clone(), &stamp()),
        Err(EditError::NoSuchEntry)
    );
    let entry = m.entries().next().unwrap().tree().clone();
    let media = entry.get("media").unwrap();
    assert_eq!(media.get("sizeBytes"), Some(&Tree::Int(10)));
    assert_eq!(media.get("sha256"), None);
    assert!(media.get("segmentUid").is_some() && media.get("future").is_some());
    let Some(Tree::Object(extensions)) = entry.get("extensions") else {
        panic!("no extensions")
    };
    assert_eq!(extensions.len(), 2);
    assert!(matches!(m.match_entry(&now).result, Match::SameFile(_)));
}

#[test]
fn an_old_file_that_is_not_the_one_read_is_refused() {
    let old = three();
    let m = read(&old).unwrap();
    let longer = format!("{old} ");
    let shifted = format!(" {}", &old[..old.len() - 1]);
    for wrong in [longer, shifted] {
        assert!(matches!(
            m.write_to(Vec::new(), Some(source(&wrong))),
            Err(WriteError::SourceChanged)
        ));
    }
    assert!(matches!(
        m.write_to(Vec::new(), None::<Cursor<Vec<u8>>>),
        Err(WriteError::NoSource)
    ));
}
