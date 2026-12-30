// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Reading a manifest: versions, structure, and every item-level reason.

mod common;

use std::io::{Cursor, Read, Seek, SeekFrom};

use common::*;
use meedya_sidecar::{Manifest, ReadLimits, ReadState, Reason, Tree};

fn one(more_entry: &str, more_top: &str) -> String {
    manifest(&[entry(1, MEDIA, more_entry)], more_top)
}

fn fault(text: &str) -> Option<Reason> {
    read(text).err().and_then(|e| e.reason())
}

/// The reason the single asset of a manifest is refused with.
fn item(asset_members: &str, key: &str) -> Option<Reason> {
    let text = one("", &format!(r#","assets":{{"{key}":{{{asset_members}}}}}"#));
    let m = read(&text).expect("the file itself is good");
    m.read_asset(key, &mut source(&text))
        .err()
        .and_then(|e| e.reason())
}

fn members(mime: &str, bytes: u64, data: &str) -> String {
    format!(r#""type":"{mime}","bytes":{bytes},"encoding":"base64","data":"{data}""#)
}

#[test]
fn a_good_item_is_handed_out_with_its_size() {
    let text = one("", &format!(r#","assets":{{{}}}"#, asset("image/png", PNG)));
    let m = read(&text).unwrap();
    let got = m.read_asset(&key(PNG), &mut source(&text)).unwrap();
    assert_eq!(got.bytes, PNG);
    assert_eq!(got.size, Some((16, 12)));
    assert_eq!(m.asset_keys().collect::<Vec<_>>(), [key(PNG)]);
}

#[test]
fn every_item_level_reason() {
    let n = PNG.len() as u64;
    let k = key(PNG);
    let data = b64(PNG);
    assert_eq!(item(&members("image/png", n, &data), &k), None);
    let zero = format!("sha256:{}", "0".repeat(64));
    assert_eq!(
        item(&members("image/png", n, &data), &zero),
        Some(Reason::DigestMismatch)
    );
    for wrong in [n + 1, n - 1, n + 3] {
        assert_eq!(
            item(&members("image/png", wrong, &data), &k),
            Some(Reason::SizeMismatch),
            "{wrong}"
        );
    }
    // A line break and an escaped slash, written as JSON escapes.
    for bad in [
        format!("{}\\n{}", &data[..8], &data[8..]),
        data.replacen(&data[..1], "\\u0069", 1),
        format!("====={}", &data[5..]),
        "A===".to_owned(),
    ] {
        assert_eq!(
            item(&members("image/png", n, &bad), &k),
            Some(Reason::BadBase64),
            "{bad}"
        );
    }
    assert_eq!(
        item(&members("image/jpeg", n, &data), &k),
        Some(Reason::TypeMismatch)
    );
    assert_eq!(
        item(&members("text/plain", 1, "/w=="), &key(&[0xFF])),
        Some(Reason::TypeMismatch),
        "text that is not UTF-8"
    );
    assert_eq!(
        item(&members("application/x-mach-binary", n, &data), &k),
        Some(Reason::TypeNotAllowed)
    );
    assert_eq!(
        item(&members("image/svg+xml", n, &data), &k),
        Some(Reason::SvgNotSupported)
    );
    assert_eq!(
        item(r#""type":"image/jpeg","bytes":9,"external":{"x":1}"#, &k),
        Some(Reason::ExternalNotSupported)
    );
    let mut huge = PNG.to_vec();
    huge[16..20].copy_from_slice(&100_000u32.to_be_bytes());
    assert_eq!(
        item(&members("image/png", n, &b64(&huge)), &key(&huge)),
        Some(Reason::PictureTooLarge)
    );
}

#[test]
fn a_lowered_limit_refuses_the_item_and_an_app_cannot_raise_one() {
    let text = one("", &format!(r#","assets":{{{}}}"#, asset("image/png", PNG)));
    let lowered = ReadLimits::default().with_max_still_bytes(PNG.len() as u64 - 1);
    let lowered = lowered.with_max_animated_bytes(0);
    let m = Manifest::read(source(&text), &lowered).unwrap();
    let got = m.read_asset(&key(PNG), &mut source(&text));
    assert_eq!(got.unwrap_err().reason(), Some(Reason::ItemTooLarge));
    let raised = ReadLimits::default().with_max_still_bytes(u64::MAX);
    assert_eq!(raised, ReadLimits::default());
}

#[test]
fn a_bad_asset_does_not_spoil_the_others() {
    let zero = format!("sha256:{}", "0".repeat(64));
    let text = one(
        &format!(
            r#","pictures":[{{"role":"cover-front","asset":"{zero}"}},{{"role":"logo","asset":"{}"}}]"#,
            key(PNG)
        ),
        &format!(
            r#","assets":{{"{zero}":{{{}}},{}}}"#,
            members("image/png", 3, "AAAA"),
            asset("image/png", PNG)
        ),
    );
    let m = read(&text).unwrap();
    assert_eq!(m.referenced_assets(), [zero.clone(), key(PNG)]);
    assert!(m.read_asset(&zero, &mut source(&text)).is_err());
    assert!(m.read_asset(&key(PNG), &mut source(&text)).is_ok());
    let none = m.read_asset("sha256:ff", &mut source(&text));
    assert_eq!(none.unwrap_err().reason(), Some(Reason::MissingAsset));
}

#[test]
fn an_unknown_minor_is_usable_and_keeps_every_unknown_member() {
    let text = one(r#","futureEntry":{"a":[1,null]}"#, r#","futureTop":true"#)
        .replace(r#""1.0""#, r#""1.3""#);
    let m = read(&text).unwrap();
    assert_eq!(m.state(), ReadState::Usable);
    assert_eq!(m.schema_version(), "1.3");
    let entry = m.entries().next().unwrap();
    assert!(matches!(
        entry.tree().get("futureEntry"),
        Some(Tree::Object(_))
    ));
}

#[test]
fn an_unknown_major_or_must_understand_is_read_only() {
    let newer = one("", "").replace(r#""1.0""#, r#""2.0""#);
    // Its structure means nothing to us, so it is not judged.
    let newer = newer.replace(r#""entryId""#, r#""renamed""#);
    let m = read(&newer).unwrap();
    assert_eq!(m.state(), ReadState::ReadOnly(Reason::NewerMajor));
    assert_eq!(m.generator().unwrap().app, "t");
    assert_eq!(m.entries().next().unwrap().file_name(), Some("Clip.mkv"));

    let must = one("", r#","mustUnderstand":["com.example.crop"]"#);
    assert_eq!(
        read(&must).unwrap().state(),
        ReadState::ReadOnly(Reason::MustUnderstand)
    );
    let empty = one("", r#","mustUnderstand":[]"#);
    assert_eq!(read(&empty).unwrap().state(), ReadState::Usable);
}

#[test]
fn file_level_faults() {
    assert_eq!(fault("[]"), Some(Reason::NotMeedyameta));
    assert_eq!(fault("{}"), Some(Reason::NotMeedyameta));
    assert_eq!(
        fault(&one("", "").replace(r#""1.0""#, r#""1.01""#)),
        Some(Reason::SchemaViolation)
    );
    assert_eq!(fault(&manifest(&[], "")), Some(Reason::SchemaViolation));
    let bad = |media: &str| fault(&manifest(&[entry(1, media, "")], ""));
    for name in ["a/b", "a\\\\b", "..", "~x", "C:x", "a\\u007f"] {
        let media = MEDIA.replace("Clip.mkv", name);
        assert_eq!(bad(&media), Some(Reason::PathInName), "{name}");
    }
    assert_eq!(
        bad(&MEDIA.replace("Clip.mkv", "")),
        Some(Reason::SchemaViolation)
    );
    assert_eq!(bad(&MEDIA.replace("Clip.mkv", &"é".repeat(255))), None);
    assert_eq!(
        bad(&MEDIA.replace("Clip.mkv", &"é".repeat(256))),
        Some(Reason::SchemaViolation)
    );
}

#[test]
fn text_length_limits_and_uid_values() {
    let tag = |name: usize, value: usize| {
        fault(&one(
            &format!(
                r#","tags":[{{"scope":{{"kind":"file"}},"name":"{}","values":[{{"text":"{}"}}]}}]"#,
                "n".repeat(name),
                "é".repeat(value)
            ),
            "",
        ))
    };
    assert_eq!(tag(256, 65_536), None);
    assert_eq!(tag(257, 1), Some(Reason::SchemaViolation));
    assert_eq!(tag(1, 65_537), Some(Reason::SchemaViolation));
    let uid = |u: &str| {
        fault(&one(
            &format!(r#","editions":[{{"uid":"{u}","chapters":[]}}]"#),
            "",
        ))
    };
    assert_eq!(uid("18446744073709551615"), None);
    assert_eq!(uid("18446744073709551616"), Some(Reason::SchemaViolation));
    assert_eq!(uid("01"), Some(Reason::SchemaViolation));
    assert_eq!(uid("0"), Some(Reason::SchemaViolation));
}

/// Records every run of bytes read.
struct Counting {
    inner: Cursor<Vec<u8>>,
    read: Vec<(u64, usize)>,
}

impl Read for Counting {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let at = self.inner.position();
        let n = self.inner.read(buf)?;
        if n > 0 {
            self.read.push((at, buf.len()));
        }
        Ok(n)
    }
}

impl Seek for Counting {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(to)
    }
}

#[test]
fn a_large_asset_is_not_held_and_not_read_again_for_another() {
    let big = vec![7u8; 3 << 20];
    let text = one(
        "",
        &format!(
            r#","assets":{{{},{}}}"#,
            asset("application/octet-stream", &big),
            asset("image/png", PNG)
        ),
    );
    let mut file = Counting {
        inner: source(&text),
        read: Vec::new(),
    };
    let m = Manifest::read(&mut file, &ReadLimits::default()).unwrap();
    // One pass, in small pieces.
    assert!(file.read.iter().all(|&(_, asked)| asked <= 64 * 1024));
    assert!(file.read.windows(2).all(|w| w[0].0 < w[1].0));
    // The manifest holds far less than the file.
    assert!(format!("{m:?}").len() < 4_000);
    file.read.clear();
    m.read_asset(&key(PNG), &mut file).unwrap();
    let asked: usize = file.read.iter().map(|r| r.1).sum();
    assert!(asked < 1_000, "{asked}");
}
