// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! The strict scanner: a hostile case and a near miss for every rule it
//! applies. Every input is built here; nothing is read from disk.

use std::io::{self, Read};
use std::time::{Duration, Instant};

use meedya_sidecar::{scan, Reason, ScanError, ScanLimits, Span, Tree};

fn read(bytes: &[u8]) -> Result<Tree, Reason> {
    read_with(bytes, &ScanLimits::default())
}

fn read_with(bytes: &[u8], limits: &ScanLimits) -> Result<Tree, Reason> {
    scan(bytes, limits).map_err(|e| e.reason().expect("a slice cannot fail to read"))
}

#[track_caller]
fn refused(input: impl AsRef<[u8]>, reason: Reason) {
    assert_eq!(read(input.as_ref()).map(drop), Err(reason));
}

#[track_caller]
fn accepted(input: impl AsRef<[u8]>) -> Tree {
    read(input.as_ref()).expect("should be accepted")
}

fn text(s: &str) -> Tree {
    Tree::Text(s.to_owned())
}

fn object(members: &[(&str, Tree)]) -> Tree {
    Tree::Object(
        members
            .iter()
            .map(|(n, v)| ((*n).to_owned(), v.clone()))
            .collect(),
    )
}

#[test]
fn values_and_member_order_are_kept() {
    let tree = accepted(" {\"z\":[true,false,null,-7,0],\t\"a\":{},\r\n\"m\":[],\"e\":\"\"} \n");
    assert_eq!(
        tree,
        object(&[
            (
                "z",
                Tree::List(vec![
                    Tree::Bool(true),
                    Tree::Bool(false),
                    Tree::Null,
                    Tree::Int(-7),
                    Tree::Int(0),
                ])
            ),
            ("a", Tree::Object(Vec::new())),
            ("m", Tree::List(Vec::new())),
            ("e", text("")),
        ])
    );
    assert_eq!(tree.get("e"), Some(&text("")));
    assert_eq!(tree.get("missing"), None);
    assert_eq!(accepted("3"), Tree::Int(3));
}

#[test]
fn escapes_are_decoded_and_text_is_not_normalised() {
    assert_eq!(
        accepted(r#""\"\\\/\b\f\n\r\t\u0041\u00e9\uD83D\uDE00\u0000""#),
        text("\"\\/\u{8}\u{c}\n\r\tAé😀\0")
    );
    // A decomposed "é" stays decomposed.
    assert_eq!(accepted("\"e\u{301}\""), text("e\u{301}"));
}

#[test]
fn not_json() {
    for bad in [
        "",
        "   ",
        "{",
        "}",
        "[1,]",
        "{\"a\":1,}",
        "[1 2]",
        "{\"a\" 1}",
        "{a:1}",
        "{1:2}",
        "[1]]",
        "{} {}",
        "tru",
        "truex",
        "nul",
        "nan",
        "Inf",
        "+1",
        ".5",
        "1.",
        "1e",
        "1e+",
        "-",
        "007",
        "-01",
        "00",
        "'a'",
        "\"a",
        "\"\\x\"",
        "\"\\u12g4\"",
        "\"\\u12\"",
        "\"a\u{1}b\"",
        "\"a\nb\"",
        "[}",
        "{]",
        "é",
        "{} é",
    ] {
        assert_eq!(
            read(bad.as_bytes()).map(drop),
            Err(Reason::BadJson),
            "{bad:?}"
        );
    }
    // Near misses: DEL and a non-breaking space are allowed inside a string.
    accepted("\"a\u{7f}\u{a0}\"");
}

#[test]
fn byte_order_mark() {
    refused(b"\xEF\xBB\xBF{}", Reason::Bom);
    refused(b"\xEF\xBB", Reason::BadUtf8);
    // U+FF00 also starts with 0xEF but is not the mark.
    refused(b"\xEF\xBC\x80", Reason::BadJson);
    // Inside a string the same three bytes are just a character.
    assert_eq!(accepted(b"\"\xEF\xBB\xBF\""), text("\u{feff}"));
    // UTF-16 marks are not UTF-8.
    refused(b"\xFF\xFE{\0}\0", Reason::BadUtf8);
}

#[test]
fn utf8_is_strict() {
    for bad in [
        &b"\x80"[..],            // continuation on its own
        b"\xC0\xAF",             // overlong
        b"\xE0\x80\xAF",         // overlong
        b"\xED\xA0\x80",         // an encoded surrogate
        b"\xF4\x90\x80\x80",     // above U+10FFFF
        b"\xF8\x88\x80\x80\x80", // five bytes
        b"\xC3",                 // cut short
        b"\xFF",
    ] {
        let mut quoted = b"\"".to_vec();
        quoted.extend_from_slice(bad);
        quoted.push(b'"');
        refused(&quoted, Reason::BadUtf8);
        refused(bad, Reason::BadUtf8);
    }
    // The first and last character of each length.
    accepted("\"\u{80}\u{7ff}\u{800}\u{d7ff}\u{e000}\u{ffff}\u{10000}\u{10ffff}\"");
}

#[test]
fn lone_surrogates() {
    for bad in [
        r#""\uD800""#,
        r#""\uDFFF""#,
        r#""\uD800a""#,
        r#""\uD800\n""#,
        r#""\uD800\u0041""#,
        r#""\uD800\uD800""#,
        r#""\uDC00\uD800""#,
    ] {
        refused(bad, Reason::BadUtf8);
    }
    assert_eq!(accepted(r#""\uDBFF\uDFFF""#), text("\u{10ffff}"));
    assert_eq!(accepted(r#""\uD7FF\uE000""#), text("\u{d7ff}\u{e000}"));
}

#[test]
fn numbers() {
    assert_eq!(
        accepted("9007199254740991"),
        Tree::Int(9_007_199_254_740_991)
    );
    assert_eq!(
        accepted("-9007199254740991"),
        Tree::Int(-9_007_199_254_740_991)
    );
    assert_eq!(accepted("-0"), Tree::Int(0));
    refused("9007199254740992", Reason::IntegerTooLarge);
    refused("-9007199254740992", Reason::IntegerTooLarge);
    // 16 digits are allowed to be written, 17 are not.
    accepted("1000000000000000");
    refused("10000000000000000", Reason::IntegerTooLarge);
    refused("9".repeat(10_000), Reason::IntegerTooLarge);
    for fraction in [
        "1.0",
        "1e3",
        "1E-3",
        "-0.0",
        "1.5e+2",
        "[10000000000000000.5]",
    ] {
        refused(fraction, Reason::FractionNumber);
    }
    for infinite in ["NaN", "Infinity", "-Infinity", "[1,NaN]"] {
        refused(infinite, Reason::NonFiniteNumber);
    }
    refused("-NaN", Reason::BadJson);
    // The words are fine as text.
    accepted("[\"NaN\",\"1.0\"]");
}

#[test]
fn duplicate_names() {
    refused(r#"{"a":1,"a":2}"#, Reason::DuplicateKey);
    // The same name, once plain and once escaped.
    refused(r#"{"ab":1,"a\u0062":2}"#, Reason::DuplicateKey);
    refused(r#"[{"x":{"a":1,"b":2,"a":3}}]"#, Reason::DuplicateKey);
    // Near misses: other case, another object, another Unicode form.
    accepted(r#"{"a":1,"A":2}"#);
    accepted(r#"{"a":{"a":1},"b":[{"a":1},{"a":2}]}"#);
    accepted("{\"é\":1,\"e\u{301}\":2}");
}

#[test]
fn nesting() {
    let nested = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
    accepted(nested(64));
    refused(nested(65), Reason::TooDeep);
    let objects = |n: usize| format!("{}1{}", "{\"a\":".repeat(n), "}".repeat(n));
    accepted(objects(64));
    refused(objects(65), Reason::TooDeep);
    // No recursion: a very deep file is refused, not a crash.
    refused("[".repeat(1_000_000), Reason::TooDeep);
}

#[test]
fn many_members_are_not_slow() {
    let members: Vec<String> = (0..100_000).map(|i| format!("\"m{i}\":{i}")).collect();
    let file = format!("{{{}}}", members.join(","));
    let started = Instant::now();
    let Tree::Object(read) = accepted(&file) else {
        panic!("not an object");
    };
    assert_eq!(read.len(), 100_000);
    // Comparing every pair would be 5,000 million comparisons.
    assert!(started.elapsed() < Duration::from_secs(20));
    let repeated = format!("{{{},\"m0\":0}}", members.join(","));
    refused(repeated, Reason::DuplicateKey);
}

/// `[x,x,...]` with `n` items.
fn list(n: usize, item: &str) -> String {
    format!("[{}]", vec![item; n].join(","))
}

/// An object of `n` differently named members.
fn members(n: usize) -> String {
    let all: Vec<String> = (0..n).map(|i| format!("\"k{i}\":{{}}")).collect();
    format!("{{{}}}", all.join(","))
}

#[test]
fn count_limits() {
    let entry = |name: &str, value: String| format!("{{\"entries\":[{{\"{name}\":{value}}}]}}");
    let cases: [(usize, &dyn Fn(usize) -> String); 7] = [
        (64, &|n| format!("{{\"entries\":{}}}", list(n, "{}"))),
        (4_096, &|n| format!("{{\"assets\":{}}}", members(n))),
        (50_000, &|n| entry("tags", list(n, "{}"))),
        (1_024, &|n| {
            entry("tags", format!("[{{\"values\":{}}}]", list(n, "{}")))
        }),
        (256, &|n| entry("editions", list(n, "{}"))),
        (100_000, &|n| entry("pictures", list(n, "{}"))),
        (4_096, &|n| entry("attachments", list(n, "{}"))),
    ];
    for (limit, file) in cases {
        accepted(file(limit));
        refused(file(limit + 1), Reason::TooMany);
    }
    // The same long lists are unlimited where the specification sets no limit.
    accepted(format!("{{\"other\":{}}}", list(1_025, "{}")));
    accepted(format!(
        "{{\"extensions\":{{\"entries\":{}}}}}",
        list(65, "{}")
    ));
}

#[test]
fn chapters_are_counted_across_a_whole_entry() {
    // Two editions share one entry's allowance, nested chapters included.
    let entry = |second: usize| {
        let nested = format!("[{{\"children\":{}}}]", list(49_999, "{}"));
        format!(
            "{{\"editions\":[{{\"chapters\":{nested}}},{{\"chapters\":{}}}]}}",
            list(second, "{}")
        )
    };
    accepted(format!("{{\"entries\":[{}]}}", entry(50_000)));
    refused(
        format!("{{\"entries\":[{}]}}", entry(50_001)),
        Reason::TooMany,
    );
    // Each entry has its own allowance.
    accepted(format!(
        "{{\"entries\":[{},{}]}}",
        entry(50_000),
        entry(50_000)
    ));
}

#[test]
fn chapter_depth() {
    let file = |depth: usize, innermost: &str| {
        let mut chapter = innermost.to_owned();
        for _ in 1..depth {
            chapter = format!("{{\"children\":[{chapter}]}}");
        }
        format!("{{\"entries\":[{{\"editions\":[{{\"chapters\":[{chapter}]}}]}}]}}")
    };
    accepted(file(16, "{}"));
    accepted(file(16, "{\"children\":[]}"));
    refused(file(17, "{}"), Reason::TooDeep);
}

#[test]
fn asset_data_is_located_not_kept() {
    let file = br#"{"assets":{"k":{"bytes":3,"data":"YWJj"}},"data":"kept"}"#;
    let tree = accepted(file);
    let asset = tree.get("assets").and_then(|a| a.get("k")).expect("asset");
    let Some(Tree::Data(span)) = asset.get("data") else {
        panic!("data was kept");
    };
    assert_eq!(
        *span,
        Span {
            start: 34,
            len: 4,
            non_ascii: 0
        }
    );
    let range = span.start as usize..(span.start + span.len) as usize;
    assert_eq!(&file[range], b"YWJj");
    // Only an asset's `data` is treated so.
    assert_eq!(tree.get("data"), Some(&text("kept")));
    // It is still checked as JSON and as UTF-8.
    let with = |data: &str| format!("{{\"assets\":{{\"k\":{{\"data\":\"{data}\"}}}}}}");
    refused(with("a\nb"), Reason::BadJson);
    refused(with(r"\uD800"), Reason::BadUtf8);
    accepted(with(r"a\nb"));
}

#[test]
fn file_size_limit() {
    let file = b"{\"a\":1}";
    let at = |n: u64| ScanLimits::default().with_max_file_bytes(n);
    assert!(read_with(file, &at(7)).is_ok());
    assert_eq!(read_with(file, &at(6)), Err(Reason::TooLarge));
    assert_eq!(read_with(file, &at(0)), Err(Reason::TooLarge));

    // An endless stream stops one byte past the limit.
    let mut endless = Counted {
        inner: io::repeat(b' '),
        taken: 0,
    };
    let result = scan(&mut endless, &at(100_000));
    assert_eq!(result.map_err(|e| e.reason()), Err(Some(Reason::TooLarge)));
    assert_eq!(endless.taken, 100_001);
}

#[test]
fn metadata_limit_leaves_asset_data_out() {
    let file = br#"{"assets":{"k":{"data":"YWJjZGVm"}}}"#;
    let without_data = file.len() as u64 - 8;
    let at = |n: u64| ScanLimits::default().with_max_metadata_bytes(n);
    assert!(read_with(file, &at(without_data)).is_ok());
    assert_eq!(
        read_with(file, &at(without_data - 1)),
        Err(Reason::MetadataTooLarge)
    );
}

#[test]
fn limits_can_only_be_lowered() {
    let limits = ScanLimits::default()
        .with_max_file_bytes(u64::MAX)
        .with_max_metadata_bytes(u64::MAX);
    assert_eq!(limits, ScanLimits::default());
    assert_eq!(limits.max_file_bytes(), 1_073_741_824);
    assert_eq!(limits.max_metadata_bytes(), 67_108_864);
}

/// Gives at most `step` bytes a read, and is interrupted between reads.
struct Dribble<'a> {
    bytes: &'a [u8],
    step: usize,
    interrupt: bool,
}

impl Read for Dribble<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.interrupt = !self.interrupt;
        if self.interrupt {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let n = self.step.min(out.len()).min(self.bytes.len());
        out[..n].copy_from_slice(&self.bytes[..n]);
        self.bytes = &self.bytes[n..];
        Ok(n)
    }
}

struct Counted<R> {
    inner: R,
    taken: u64,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(out)?;
        self.taken += n as u64;
        Ok(n)
    }
}

/// The same result, fault and byte offset however the bytes arrive.
#[track_caller]
fn same_however_it_arrives(bytes: &[u8]) {
    let limits = ScanLimits::default();
    let whole = format!("{:?}", scan(bytes, &limits));
    for step in [1, 2, 3, 4096] {
        let dribbled = scan(
            Dribble {
                bytes,
                step,
                interrupt: false,
            },
            &limits,
        );
        assert_eq!(format!("{dribbled:?}"), whole, "step {step}: {bytes:?}");
    }
}

const SMALL: &str = "{\"format\":\"meedyameta\",\"é😀\\u00e9\\uD83D\\uDE00\":[1,-2,true,null],\
                     \"assets\":{\"k\":{\"data\":\"YWJj\"}}}";

#[test]
fn cut_off_at_every_byte() {
    let bytes = SMALL.as_bytes();
    accepted(bytes);
    for end in 0..bytes.len() {
        let cut = &bytes[..end];
        // Cut inside a character, it is no longer UTF-8 either.
        let expected = if std::str::from_utf8(cut).is_ok() {
            Reason::BadJson
        } else {
            Reason::BadUtf8
        };
        let got = read(cut).map(drop);
        // A cut inside a surrogate pair's two escapes leaves half a pair.
        let in_pair = cut.ends_with(b"\\uD83D") || cut.ends_with(b"\\uD83D\\");
        let expected = if in_pair { Reason::BadUtf8 } else { expected };
        assert_eq!(got, Err(expected), "cut at {end}");
        same_however_it_arrives(cut);
    }
}

#[test]
fn errors_name_a_place_and_no_content() {
    let error =
        scan(&b"{\"secret\":1,\"secret\":2}"[..], &ScanLimits::default()).expect_err("refused");
    assert!(matches!(error, ScanError::Refused { offset: 20, .. }));
    let shown = format!("{error} {error:?}");
    assert!(!shown.contains("secret"), "{shown}");
}

#[test]
fn a_failing_stream_is_not_a_fault_in_the_file() {
    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::ErrorKind::PermissionDenied.into())
        }
    }
    let error = scan(Broken, &ScanLimits::default()).expect_err("an error");
    assert!(matches!(&error, ScanError::Io(e) if e.kind() == io::ErrorKind::PermissionDenied));
    assert_eq!(error.reason(), None);
}

#[test]
fn random_bytes_never_panic() {
    // xorshift64 with a fixed seed, so a failure can be repeated.
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut random = move |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below as u64) as usize
    };
    let pieces: &[&[u8]] = &[
        b"{",
        b"}",
        b"[",
        b"]",
        b",",
        b":",
        b"\"",
        b"\\",
        b"u",
        b"D800",
        b"DC00",
        b"0",
        b"1",
        b"-",
        b".",
        b"e",
        b" ",
        b"true",
        b"NaN",
        b"\"data\"",
        b"\"assets\"",
        b"\"entries\"",
        b"\xEF",
        b"\xC3",
        b"\xA9",
        b"\xFF",
        b"\x00",
    ];
    for round in 0..3_000 {
        let bytes: Vec<u8> = match round % 3 {
            // Any bytes at all.
            0 => (0..random(64)).map(|_| random(256) as u8).collect(),
            // Pieces of JSON in any order.
            1 => (0..random(40))
                .flat_map(|_| pieces[random(pieces.len())].to_vec())
                .collect(),
            // A good file with a few bytes changed.
            _ => {
                let mut bytes = SMALL.as_bytes().to_vec();
                for _ in 0..=random(3) {
                    let at = random(bytes.len());
                    bytes[at] = random(256) as u8;
                }
                bytes
            }
        };
        same_however_it_arrives(&bytes);
    }
}

/// A list holding `values` values in all, the list itself included.
fn values(count: usize) -> String {
    let mut text = String::from("[");
    text.push_str(&"1,".repeat(count - 2));
    text.push_str("1]");
    text
}

#[test]
fn the_total_number_of_values_is_capped() {
    let limits = ScanLimits::default();
    let at_cap = scan(values(4_000_000).as_bytes(), &limits).unwrap();
    let Tree::List(items) = at_cap else {
        panic!("not a list")
    };
    assert_eq!(items.len(), 3_999_999);
    // No room is kept beyond what the list holds.
    assert_eq!(items.capacity(), items.len());

    let over = scan(values(4_000_001).as_bytes(), &limits).unwrap_err();
    assert_eq!(over.reason(), Some(Reason::MetadataTooLarge));
}

#[test]
fn a_closed_object_keeps_no_spare_room() {
    let text = r#"{"a":1,"b":2,"c":3,"d":4,"e":5}"#;
    let Tree::Object(members) = scan(text.as_bytes(), &ScanLimits::default()).unwrap() else {
        panic!("not an object")
    };
    assert_eq!(members.capacity(), 5);
}
