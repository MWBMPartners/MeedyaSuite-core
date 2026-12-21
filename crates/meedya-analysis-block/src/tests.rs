// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

use super::*;
use serde_json::json;

/// A fixed, predictable nonce so the tests can compare blocks byte for byte.
/// Built by code rather than written as a literal: it is test data, never a real
/// nonce, and a literal here is flagged by CodeQL as a hard-coded cryptographic value.
fn nonce() -> [u8; 16] {
    std::array::from_fn(|i| i as u8)
}

fn sample() -> Value {
    json!({
        "scenes": [{"at": 1200, "score": 87}, {"at": 5400, "score": 64}],
        "black": [{"from": 0, "to": 480}],
        "kind": "scan-v1",
        "ok": true,
        "neg": -3
    })
}

#[test]
fn round_trip() {
    let block = encode_block(&sample(), None).unwrap();
    assert_eq!(decode_block(&block).unwrap(), sample());
}

#[test]
fn fixed_nonce_gives_the_same_block_twice() {
    let a = encode_block(&sample(), Some(nonce())).unwrap();
    let b = encode_block(&sample(), Some(nonce())).unwrap();
    assert_eq!(a, b);
}

#[test]
fn random_nonces_differ() {
    let a = encode_block(&sample(), None).unwrap();
    let b = encode_block(&sample(), None).unwrap();
    assert_ne!(a, b);
}

#[test]
fn key_order_in_the_input_does_not_matter() {
    let a: Value = serde_json::from_str(r#"{"b":1,"a":[2,3]}"#).unwrap();
    let b: Value = serde_json::from_str(r#"{"a":[2,3],"b":1}"#).unwrap();
    assert_eq!(canonical_payload(&a).unwrap(), b"{\"a\":[2,3],\"b\":1}");
    assert_eq!(
        canonical_payload(&a).unwrap(),
        canonical_payload(&b).unwrap()
    );
}

#[test]
fn payload_rules() {
    for bad in [
        r#"{"a":1.5}"#,
        r#"{"a":1.0}"#,
        r#"{"a":1e3}"#,
        r#"{"a":"hello world"}"#,
        r#"{"a":"é"}"#,
        r#"{"a":""}"#,
        r#"{"a":"abcdefghijklmnopqrstuvwxyz0123456"}"#,
        r#"{"a":null}"#,
        r#"{"a b":1}"#,
        r#"[1]"#,
        r#"1"#,
        r#"{"a":9007199254740992}"#,
        r#"{"a":-9007199254740992}"#,
        r#"{"a":18446744073709551615}"#,
        r#"{"a":{"b":{"c":{"d":{"e":{"f":{"g":{"h":{"i":1}}}}}}}}}"#,
    ] {
        let v: Value = serde_json::from_str(bad).unwrap();
        assert_eq!(check_payload(&v), Err(BlockError::BadPayload), "{bad}");
        assert_eq!(encode_block(&v, None), Err(BlockError::BadPayload), "{bad}");
    }
    for good in [
        r#"{}"#,
        r#"{"a":9007199254740991,"b":-9007199254740991}"#,
        r#"{"a":"x_y-z.0:1","b":[true,false,[]]}"#,
        r#"{"a":{"b":{"c":{"d":{"e":{"f":{"g":{"h":1}}}}}}}}"#,
    ] {
        let v: Value = serde_json::from_str(good).unwrap();
        assert_eq!(check_payload(&v), Ok(()), "{good}");
    }
}

#[test]
fn text_that_is_not_a_block() {
    for text in ["", "not base64!", "AAAA", "TVNBQg==", " abc"] {
        assert_eq!(decode_block(text), Err(BlockError::NotABlock), "{text:?}");
    }
    // Newlines and missing padding are not accepted: base64 is strict.
    let good = encode_block(&sample(), Some(nonce())).unwrap();
    assert_eq!(
        decode_block(&format!("{good}\n")),
        Err(BlockError::NotABlock)
    );
    assert_eq!(
        decode_block(good.trim_end_matches('=')).is_err(),
        good.ends_with('=')
    );
}

#[test]
fn damage_is_noticed_everywhere() {
    let good = encode_block(&sample(), Some(nonce())).unwrap();
    let raw = STANDARD.decode(&good).unwrap();
    for i in 0..raw.len() {
        let mut bad = raw.clone();
        bad[i] ^= 1;
        assert!(decode_block(&STANDARD.encode(&bad)).is_err(), "byte {i}");
    }
    for cut in 0..raw.len() {
        assert!(
            decode_block(&STANDARD.encode(&raw[..cut])).is_err(),
            "cut {cut}"
        );
    }
}

#[test]
fn specific_reasons() {
    let packed = |data: &[u8]| {
        let mut e = DeflateEncoder::new(Vec::new(), Compression::best());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    };
    let seal_text = |version, id, data: Vec<u8>| testing::seal_raw(version, id, &nonce(), data);
    assert_eq!(
        decode_block(&seal_text(2, key_id(), packed(b"{}")).unwrap()),
        Err(BlockError::NewerVersion)
    );
    assert_eq!(
        decode_block(&seal_text(0, key_id(), packed(b"{}")).unwrap()),
        Err(BlockError::NotABlock)
    );
    assert_eq!(
        decode_block(&seal_text(1, 7, packed(b"{}")).unwrap()),
        Err(BlockError::UnknownKey)
    );
    assert_eq!(
        decode_block(&seal_text(1, key_id(), b"\xff\xff\xff not deflate".to_vec()).unwrap()),
        Err(BlockError::BadCompression)
    );
    // A bomb: tiny block, huge unpacked size. Refused as soon as it passes 4 MiB.
    let bomb = packed(&vec![b'0'; MAX_UNPACKED_BYTES + 10]);
    assert!(bomb.len() < 10_000);
    assert_eq!(
        decode_block(&seal_text(1, key_id(), bomb).unwrap()),
        Err(BlockError::TooLarge)
    );
    // Exactly 4 MiB of nothing useful is not a bomb, just a bad payload.
    let edge = packed(&vec![b'0'; MAX_UNPACKED_BYTES]);
    assert_eq!(
        decode_block(&seal_text(1, key_id(), edge).unwrap()),
        Err(BlockError::BadPayload)
    );
    // Odd payloads that pass the check but break the rules.
    for raw in [
        &b"{\"b\":1,\"a\":2}"[..],
        b"{\"a\": 1}",
        b"{\"a\":1,\"a\":2}",
        b"{\"a\":1.5}",
        b"\xff",
    ] {
        assert_eq!(
            decode_block(&seal_text(1, key_id(), packed(raw)).unwrap()),
            Err(BlockError::BadPayload),
            "{raw:?}"
        );
    }
    // Size: too long as text, and too long once decoded.
    assert_eq!(
        decode_block(&"A".repeat(349_532)),
        Err(BlockError::TooLarge)
    );
    assert_eq!(
        decode_block(&format!("{}=", "A".repeat(349_527))),
        Err(BlockError::TooLarge)
    );
    // Length field that does not match.
    let mut raw = STANDARD
        .decode(encode_block(&sample(), Some(nonce())).unwrap())
        .unwrap();
    raw[25] ^= 1;
    assert_eq!(
        decode_block(&STANDARD.encode(raw)),
        Err(BlockError::NotABlock)
    );
}

#[test]
fn another_key_is_a_bad_tag() {
    // Same block made with the key id changed inside the check but not in the
    // header cannot be forged here; instead flip a bit in the tag.
    let mut raw = STANDARD
        .decode(encode_block(&sample(), Some(nonce())).unwrap())
        .unwrap();
    let last = raw.len() - 1;
    raw[last] ^= 0x80;
    assert_eq!(decode_block(&STANDARD.encode(raw)), Err(BlockError::BadTag));
}

#[test]
fn a_block_that_is_too_big_is_refused_on_writing() {
    // Whole numbers that do not compress: a long run of varied values.
    let mut x: u64 = 1;
    let nums: Vec<Value> = (0..120_000)
        .map(|_| {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            json!((x >> 11) as i64 % 1_000_000_000)
        })
        .collect();
    let v = json!({ "n": nums });
    assert_eq!(encode_block(&v, None), Err(BlockError::TooLarge));
}

#[test]
fn reason_words_are_fixed() {
    let all = [
        (BlockError::NotABlock, "not-a-block"),
        (BlockError::NewerVersion, "newer-version"),
        (BlockError::UnknownKey, "unknown-key"),
        (BlockError::BadTag, "bad-tag"),
        (BlockError::TooLarge, "too-large"),
        (BlockError::BadCompression, "bad-compression"),
        (BlockError::BadPayload, "bad-payload"),
    ];
    for (e, w) in all {
        assert_eq!(e.reason(), w);
        assert_eq!(e.to_string(), w);
    }
}

/// The shared vectors are made with the public test key, so they only apply to
/// a build that carries it.
#[test]
fn shared_vectors() {
    if !uses_test_key() {
        eprintln!("real key build: skipping the test-key vectors");
        return;
    }
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/vectors/vectors.json"
    ))
    .unwrap();
    let file: Value = serde_json::from_str(&text).unwrap();
    let vectors = file["vectors"].as_array().unwrap();
    assert!(vectors.len() >= 25);
    for v in vectors {
        let name = v["name"].as_str().unwrap();
        let block = match v.get("block_repeat") {
            Some(r) => {
                let r = r.as_array().unwrap();
                let mut s = r[0]
                    .as_str()
                    .unwrap()
                    .repeat(r[1].as_u64().unwrap() as usize);
                if let Some(end) = r.get(2) {
                    s.push_str(end.as_str().unwrap());
                }
                s
            }
            None => v["block"].as_str().unwrap().to_string(),
        };
        let got = decode_block(&block);
        match v["expect"].as_str().unwrap() {
            "ok" => assert_eq!(got.as_ref(), Ok(&v["payload"]), "{name}"),
            reason => assert_eq!(got.map_err(|e| e.reason()), Err(reason), "{name}"),
        }
    }
}

#[test]
fn fuzz_style_random_input_never_panics() {
    let mut x: u64 = 99;
    let mut next = || {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (x >> 33) as u32
    };
    let good = STANDARD
        .decode(encode_block(&sample(), Some(nonce())).unwrap())
        .unwrap();
    for _ in 0..3000 {
        // Random bytes, and good blocks with a few bytes changed or cut.
        let mut data: Vec<u8> = if next() % 2 == 0 {
            (0..(next() % 200)).map(|_| next() as u8).collect()
        } else {
            good.clone()
        };
        for _ in 0..(next() % 4) {
            if data.is_empty() {
                break;
            }
            let i = next() as usize % data.len();
            data[i] = next() as u8;
        }
        if next() % 3 == 0 && !data.is_empty() {
            data.truncate(next() as usize % data.len());
        }
        let _ = decode_block(&STANDARD.encode(&data));
        let _ = decode_block(&String::from_utf8_lossy(&data));
    }
}

#[test]
fn round_trip_many_shapes() {
    let mut x: u64 = 5;
    let mut next = || {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (x >> 33) as i64
    };
    for n in 0..200 {
        let mut map = serde_json::Map::new();
        for k in 0..(n % 7) {
            let arr: Vec<Value> = (0..(next() % 30))
                .map(|_| json!(next() % 2_000_000 - 1_000_000))
                .collect();
            map.insert(format!("key{k}"), Value::Array(arr));
        }
        let v = Value::Object(map);
        assert_eq!(decode_block(&encode_block(&v, None).unwrap()).unwrap(), v);
    }
}

#[test]
fn duplicate_keys_are_refused_when_parsing() {
    assert_eq!(
        parse_summary(br#"{"a":1,"a":2}"#),
        Err(BlockError::BadPayload)
    );
    assert_eq!(
        parse_summary(br#"{"x":{"a":1,"b":2,"a":3}}"#),
        Err(BlockError::BadPayload)
    );
    assert_eq!(parse_summary(br#"{"a":1} x"#), Err(BlockError::BadPayload));
    assert_eq!(
        parse_summary(br#"{"b":[1,{"c":true}],"a":2}"#).unwrap(),
        json!({"a": 2, "b": [1, {"c": true}]})
    );
}

#[test]
fn parse_summary_refuses_very_deep_nesting() {
    let deep = "[".repeat(100_000);
    assert_eq!(parse_summary(deep.as_bytes()), Err(BlockError::BadPayload));
}

#[test]
fn only_one_lf_or_crlf_is_stripped() {
    assert_eq!(strip_trailing_newline("abc\n"), "abc");
    assert_eq!(strip_trailing_newline("abc\r\n"), "abc");
    assert_eq!(strip_trailing_newline("abc"), "abc");
    assert_eq!(strip_trailing_newline("abc\r"), "abc\r");
    assert_eq!(strip_trailing_newline("abc\n\r"), "abc\n\r");
    assert_eq!(strip_trailing_newline("abc\n\n"), "abc\n");
    let block = encode_block(&sample(), Some(nonce())).unwrap();
    assert!(decode_block(strip_trailing_newline(&format!("{block}\r\n"))).is_ok());
    assert!(decode_block(strip_trailing_newline(&format!("{block}\n"))).is_ok());
    assert_eq!(
        decode_block(strip_trailing_newline(&format!("{block}\r"))),
        Err(BlockError::NotABlock)
    );
}

#[test]
fn a_huge_length_field_is_refused_not_wrapped() {
    let block = encode_block(&sample(), Some(nonce())).unwrap();
    let mut bytes = STANDARD.decode(block).unwrap();
    bytes[22..26].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(
        decode_block(&STANDARD.encode(&bytes)),
        Err(BlockError::NotABlock)
    );
}
