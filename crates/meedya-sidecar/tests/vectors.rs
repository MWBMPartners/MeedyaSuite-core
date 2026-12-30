// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! The shared example files (draft specification section 22), in
//! `tests/vectors/meedyameta/` at the top of the repository; `ORIGIN.md` there
//! says where they came from (decision D-068). Every case in `index.json` must
//! give exactly its outcome and reason. A case this file does not know fails.

mod common;

use std::collections::BTreeSet;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::path::PathBuf;

use common::{b64, key};
use meedya_sidecar::{
    fingerprint_ht4m, scan, FileFault, Fingerprint, Manifest, Match, MediaIdentity, ReadLimits,
    ReadState, ScanLimits, Tree,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/meedyameta")
}

fn bytes(name: &str) -> Vec<u8> {
    std::fs::read(folder().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn index() -> Value {
    serde_json::from_slice(&bytes("index.json")).unwrap()
}

fn str_of<'a>(v: &'a Value, name: &str) -> &'a str {
    v[name].as_str().unwrap_or_else(|| panic!("no {name}"))
}

fn open<R: Read + Seek>(r: R) -> Result<Manifest, FileFault> {
    Manifest::read(r, &ReadLimits::default())
}

fn reason_of<R: Read + Seek>(r: R) -> Option<&'static str> {
    open(r).err().and_then(|e| e.reason()).map(|r| r.code())
}

/// The reasons of every referenced item that is unavailable.
fn item_faults(m: &Manifest, file: &[u8]) -> Vec<&'static str> {
    m.referenced_assets()
        .iter()
        .filter_map(|key| {
            m.read_asset(key, &mut Cursor::new(file))
                .err()
                .and_then(|e| e.reason())
                .map(|r| r.code())
        })
        .collect()
}

#[test]
fn the_files_are_the_ones_copied() {
    let sums = String::from_utf8(bytes("SHA256SUMS")).unwrap();
    let mut listed = BTreeSet::new();
    for line in sums.lines() {
        let (sum, name) = line.split_once("  ").unwrap();
        let found: String = Sha256::digest(bytes(name))
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(found, sum, "{name}");
        listed.insert(name.to_owned());
    }
    let mut present = BTreeSet::new();
    for sub in ["", "valid", "hostile", "assets"] {
        for item in std::fs::read_dir(folder().join(sub)).unwrap() {
            let item = item.unwrap();
            if item.file_type().unwrap().is_file() {
                let name = item.file_name().into_string().unwrap();
                present.insert(if sub.is_empty() {
                    name
                } else {
                    format!("{sub}/{name}")
                });
            }
        }
    }
    present.remove("ORIGIN.md");
    present.remove("SHA256SUMS");
    assert_eq!(present, listed);
}

#[test]
fn every_stored_case() {
    let index = index();
    let cases = index["cases"].as_array().unwrap();
    let mut failures = Vec::new();
    for case in cases {
        let name = str_of(case, "file");
        let file = bytes(name);
        let outcome = str_of(case, "outcome");
        let reason = case["reason"].as_str();
        let read = open(Cursor::new(&file));
        let got = match (outcome, read) {
            ("refuse-file", Err(e)) => e.reason().map(|r| r.code()) == reason,
            ("read-only", Ok(m)) => {
                matches!(m.state(), ReadState::ReadOnly(r) if Some(r.code()) == reason)
            }
            ("valid", Ok(m)) => {
                m.state() == ReadState::Usable
                    && item_faults(&m, &file) == reason.into_iter().collect::<Vec<_>>()
                    && m.asset_keys().all(|k| {
                        reason.is_some() || m.read_asset(k, &mut Cursor::new(&file)).is_ok()
                    })
            }
            ("refuse-item", Ok(m)) => {
                m.state() == ReadState::Usable
                    && item_faults(&m, &file) == reason.into_iter().collect::<Vec<_>>()
            }
            // No cleaner exists here, so the item is unavailable, as the
            // case's note says a reader without one must have it.
            ("clean-item", Ok(m)) => {
                reason == Some("svg-cleaned") && item_faults(&m, &file) == ["svg-not-supported"]
            }
            _ => false,
        };
        let detail = match open(Cursor::new(&file)) {
            Ok(m) => format!("read, {:?}, items {:?}", m.state(), item_faults(&m, &file)),
            Err(e) => format!("{e}"),
        };
        println!(
            "{} {name}: {outcome} {reason:?} -> {detail}",
            if got { "PASS" } else { "FAIL" }
        );
        if !got {
            failures.push(format!("{name}: {detail}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    assert_eq!(cases.len(), 45);
}

/// A tree without the places of asset data, which move when written.
fn without_places(t: Tree) -> Tree {
    match t {
        Tree::Data(_) => Tree::Null,
        Tree::List(l) => Tree::List(l.into_iter().map(without_places).collect()),
        Tree::Object(m) => {
            Tree::Object(m.into_iter().map(|(n, v)| (n, without_places(v))).collect())
        }
        other => other,
    }
}

/// Every usable example keeps every member, in order, across a rewrite
/// (section 22 asks it of `v04-future-minor`).
#[test]
fn usable_examples_survive_a_rewrite() {
    let index = index();
    let mut seen = 0;
    for case in index["cases"].as_array().unwrap() {
        let name = str_of(case, "file");
        if !name.starts_with("valid/") || str_of(case, "outcome") != "valid" {
            continue;
        }
        let file = bytes(name);
        let m = open(Cursor::new(&file)).unwrap();
        let mut out = Vec::new();
        m.write_to(&mut out, Some(Cursor::new(&file))).unwrap();
        let tree = |b: &[u8]| without_places(scan(b, &ScanLimits::default()).unwrap());
        assert_eq!(tree(&out), tree(&file), "{name}");
        let again = open(Cursor::new(&out)).unwrap();
        assert_eq!(again.schema_version(), m.schema_version());
        for k in m.asset_keys() {
            let a = m.read_asset(k, &mut Cursor::new(&file)).map(|a| a.bytes);
            let b = again.read_asset(k, &mut Cursor::new(&out)).map(|a| a.bytes);
            assert_eq!(a.ok(), b.ok(), "{name} {k}");
        }
        seen += 1;
    }
    assert!(seen >= 8, "{seen}");
}

/// A file made as it is read, so that hundreds of MiB need no memory:
/// `head`, then `fill` copies of `A`, then `tail`.
struct Made {
    head: Vec<u8>,
    fill: u64,
    tail: Vec<u8>,
    at: u64,
}

impl Made {
    fn len(&self) -> u64 {
        (self.head.len() + self.tail.len()) as u64 + self.fill
    }
}

impl Read for Made {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let (head, tail_at) = (self.head.len() as u64, self.head.len() as u64 + self.fill);
        let n = if self.at < head {
            (&self.head[self.at as usize..]).read(buf)?
        } else if self.at < tail_at {
            let n = buf.len().min((tail_at - self.at) as usize);
            buf[..n].fill(b'A');
            n
        } else if self.at < self.len() {
            (&self.tail[(self.at - tail_at) as usize..]).read(buf)?
        } else {
            0
        };
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for Made {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.at = match to {
            SeekFrom::Start(n) => n,
            SeekFrom::End(n) => self.len().saturating_add_signed(n),
            SeekFrom::Current(n) => self.at.saturating_add_signed(n),
        };
        Ok(self.at)
    }
}

fn v01() -> String {
    String::from_utf8(bytes("valid/v01-minimal.meedyameta")).unwrap()
}

/// v01 with members added to its entry.
fn v01_entry(members: &str) -> String {
    let text = v01();
    let at = text.find("\"entryId\"").unwrap();
    format!("{}{members},{}", &text[..at], &text[at..])
}

/// A cover of `size` decoded bytes beginning with `start`, and what its one
/// item is refused with. The key is not the digest: a reader must refuse the
/// size first.
fn over_ceiling(mime: &str, role: &str, start: &[u8; 12], size: u64) -> Vec<&'static str> {
    let name = format!("sha256:{}", "0".repeat(64));
    let text = v01_entry(&format!(
        r#""pictures":[{{"role":"{role}","asset":"{name}"}}]"#
    ));
    let text = text.trim_end().strip_suffix('}').unwrap();
    let head = format!(
        r#"{text},"assets":{{"{name}":{{"type":"{mime}","bytes":{size},"encoding":"base64","data":"{}"#,
        b64(start)
    );
    let padding = (3 - size % 3) % 3;
    let tail = format!(
        "{}{}",
        "A".repeat(4 - padding as usize),
        "=".repeat(padding as usize)
    );
    let mut made = Made {
        head: head.into_bytes(),
        fill: size.div_ceil(3) * 4 - 16 - 4,
        tail: format!("{tail}\"}}}}}}").into_bytes(),
        at: 0,
    };
    let m = open(&mut made).expect("the file is good");
    let found = m.read_asset(&name, &mut made);
    vec![found.unwrap_err().reason().expect("a reason").code()]
}

/// Chapters nested `depth` deep.
fn nested(depth: usize) -> String {
    let mut chapter = r#"{"uid":null,"start":0,"end":null}"#.to_owned();
    for _ in 1..depth {
        chapter = format!(r#"{{"uid":null,"start":0,"end":null,"children":[{chapter}]}}"#);
    }
    v01_entry(&format!(
        r#""editions":[{{"uid":null,"chapters":[{chapter}]}}]"#
    ))
}

/// The reason for a name that is not an ordinary file, as the disk part of
/// this crate gives it.
#[cfg(all(unix, feature = "files"))]
fn not_regular(path: &std::path::Path) -> Option<&'static str> {
    meedya_sidecar::files::load(path, &ReadLimits::default())
        .err()
        .and_then(|e| e.reason())
        .map(|r| r.code())
}

/// Without the feature `files`, the route it uses is asked instead.
#[cfg(all(unix, not(feature = "files")))]
fn not_regular(path: &std::path::Path) -> Option<&'static str> {
    use meedya_metadata::companion::{read_companion, CompanionError};
    match read_companion(path, 1 << 30) {
        Err(CompanionError::NotRegularFile { .. }) => Some("not-regular-file"),
        _ => None,
    }
}

#[test]
fn every_generated_case() {
    let index = index();
    for case in index["generated"].as_array().unwrap() {
        let id = str_of(case, "id");
        let got: Option<&str> = match id {
            "g01-file-over-ceiling" => reason_of(Made {
                head: Vec::new(),
                fill: (1 << 30) + 1,
                tail: Vec::new(),
                at: 0,
            }),
            "g02-metadata-over-limit" => {
                let tag = format!(
                    r#"{{"scope":{{"kind":"file"}},"name":"T","values":[{{"text":"{}"}}]}}"#,
                    "a".repeat(60_000)
                );
                let tags = vec![tag; (70 << 20) / 60_000 + 1].join(",");
                reason_of(Cursor::new(v01_entry(&format!(r#""tags":[{tags}]"#))))
            }
            "g03-still-over-ceiling" => Some(
                over_ceiling(
                    "image/jpeg",
                    "cover-front",
                    b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01",
                    50_000_001,
                )[0],
            ),
            "g04-animated-over-ceiling" => Some(
                over_ceiling(
                    "video/mp4",
                    "cover-animated",
                    b"\0\0\0\x0cftypisom",
                    268_435_457,
                )[0],
            ),
            "g05-too-many-entries" => {
                let text = v01();
                let start = text.find("\"entries\"").unwrap();
                let start = start + text[start..].find('[').unwrap() + 1;
                let end = text.rfind(']').unwrap();
                let one = &text[start..end];
                let many: Vec<String> = (1..=65)
                    .map(|i| {
                        let at = one.find("\"entryId\"").unwrap();
                        let value = one[at..].find(": \"").unwrap() + at + 3;
                        format!("{}{i:032x}{}", &one[..value], &one[value + 32..])
                    })
                    .collect();
                reason_of(Cursor::new(format!(
                    "{}{}{}",
                    &text[..start],
                    many.join(","),
                    &text[end..]
                )))
            }
            "g06-too-many-chapters" => {
                let chapters = vec![r#"{"uid":null,"start":0,"end":null}"#; 100_001].join(",");
                reason_of(Cursor::new(v01_entry(&format!(
                    r#""editions":[{{"uid":null,"chapters":[{chapters}]}}]"#
                ))))
            }
            "g07-chapter-nesting-17" => {
                assert_eq!(reason_of(Cursor::new(nested(16))), None);
                reason_of(Cursor::new(nested(17)))
            }
            #[cfg(unix)]
            "g08-fifo" => {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("Clip.meedyameta");
                let made = std::process::Command::new("mkfifo").arg(&path).status();
                assert!(made.unwrap().success());
                not_regular(&path)
            }
            #[cfg(unix)]
            "g09-symbolic-link" => {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("Clip.meedyameta");
                std::os::unix::fs::symlink(folder().join("valid/v01-minimal.meedyameta"), &path)
                    .unwrap();
                not_regular(&path)
            }
            #[cfg(not(unix))]
            "g08-fifo" | "g09-symbolic-link" => {
                println!("NOT RUN {id}: made with Unix tools");
                continue;
            }
            "g10-deep-nesting-100k" => reason_of(Cursor::new(format!(
                "{}{}",
                "[".repeat(100_000),
                "]".repeat(100_000)
            ))),
            "g11-total-uid-over-2-64" => {
                let text = String::from_utf8(bytes("valid/v10-limits-edge.meedyameta")).unwrap();
                assert!(text.contains("18446744073709551615"));
                reason_of(Cursor::new(
                    text.replace("18446744073709551615", "18446744073709551616"),
                ))
            }
            other => panic!("a generated case this test does not know: {other}"),
        };
        println!("{id}: {got:?}");
        assert_eq!(got, case["reason"].as_str(), "{id}");
    }
}

fn identity(media: &Value) -> MediaIdentity {
    let mut identity = MediaIdentity::new(
        str_of(media, "fileName"),
        str_of(media, "container"),
        media["sizeBytes"].as_u64().unwrap(),
        media["durationNs"].as_u64(),
        Fingerprint {
            algorithm: str_of(&media["fingerprint"], "algorithm").into(),
            value: str_of(&media["fingerprint"], "value").into(),
        },
    );
    identity.sha256 = media["sha256"].as_str().map(str::to_owned);
    identity
}

#[test]
fn every_matching_case() {
    let index = index();
    for case in index["matching"].as_array().unwrap() {
        let id = str_of(case, "id");
        let name = str_of(case, "manifest");
        let file = if name.starts_with("generated:") {
            assert_eq!(id, "m08-two-entries-match");
            let mut v: Value =
                serde_json::from_slice(&bytes("valid/v03-two-entries.meedyameta")).unwrap();
            let mut copy = v["entries"][0].clone();
            copy["entryId"] = Value::from("f".repeat(32));
            v["entries"].as_array_mut().unwrap().push(copy);
            serde_json::to_vec(&v).unwrap()
        } else {
            bytes(name)
        };
        let m = open(Cursor::new(file)).unwrap();
        let report = m.match_entry(&identity(&case["media"]));
        let mut notes: BTreeSet<&str> = report.notes.iter().map(|r| r.code()).collect();
        let (result, entry) = match &report.result {
            Match::SameFile(used) => {
                let present: Vec<&str> = case["folder"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|n| n.as_str().unwrap())
                    .collect();
                if !m.differences_from(used, &present).is_empty() {
                    notes.insert("entries-differ");
                }
                ("use", Some(used.id().as_str()))
            }
            Match::Stale(e) => ("stale", Some(e.as_str())),
            Match::SameContent(e) => ("same-content", Some(e.as_str())),
            Match::Conflict(_) => ("conflict", None),
            Match::None => ("none", None),
        };
        let expected: BTreeSet<&str> = case["notes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_str().unwrap())
            .collect();
        println!("{id}: {result} {notes:?}");
        assert_eq!(result, str_of(case, "result"), "{id}");
        assert_eq!(entry, case["entryId"].as_str(), "{id}");
        assert_eq!(notes, expected, "{id}");
    }
}

#[test]
fn every_fingerprint() {
    let index = index();
    for case in index["fingerprints"].as_array().unwrap() {
        assert_eq!(str_of(case, "bytes"), "byte i is i mod 251");
        assert_eq!(str_of(case, "algorithm"), "sha256-ht4m");
        let size = case["size"].as_u64().unwrap();
        let data: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
        let found = fingerprint_ht4m(&mut Cursor::new(data), size).unwrap();
        assert_eq!(
            Fingerprint::ht4m(found).value,
            str_of(case, "value"),
            "{size}"
        );
    }
    // Used by the items' keys as well.
    assert!(key(b"").starts_with("sha256:e3b0"));
}
