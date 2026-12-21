// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! The chapter-analysis block kept inside `.meedyameta` files.
//!
//! MeedyaMuxer scans a video for scene changes, black stretches and silences.
//! To avoid scanning an unchanged file again, a small summary of those numbers
//! is kept in the file's `.meedyameta` entry as one text value:
//!
//! ```json
//! "extensions": { "com.meedyasuite.analysis": { "version": 1, "block": "<base64>" } }
//! ```
//!
//! This crate is the one shared implementation of that block (decisions D-307,
//! D-348, D-386, D-388, D-389 in the MeedyaMuxer repository). Every MeedyaSuite
//! product reads and writes it through this code, so the format is only ever
//! changed in one place.
//!
//! ## What the block is, and is not
//!
//! The summary is packed small (compressed), scrambled with a key built into
//! MeedyaSuite products, and sealed with a keyed check so damage or editing is
//! noticed. That stops casual readers and other programs making sense of it.
//! **It is not encryption.** Anyone who has the key can read or forge a block.
//! The block holds only whole numbers about pictures and sound, so a forged
//! block can only be a wrong suggestion. A block that passes its check is still
//! untrusted input.
//!
//! ## Layout (all numbers big-endian)
//!
//! | Bytes | Meaning |
//! |---|---|
//! | 4 | magic `MSAB` |
//! | 1 | format version (1) |
//! | 1 | key id (255 is the public test key) |
//! | 16 | random nonce |
//! | 4 | length of the scrambled data |
//! | n | scrambled data: raw-deflate-compressed canonical JSON, XORed with a keystream |
//! | 32 | HMAC-SHA256 over everything before it |
//!
//! The whole block is at most [`MAX_BLOCK_BYTES`] bytes; a reader stops
//! unpacking at [`MAX_UNPACKED_BYTES`] bytes. The full write-up is
//! `docs/specs/analysis-block.md`.
//!
//! ## The key
//!
//! The real key is not in the repository. `build.rs` reads it at build time from
//! the file named by `MEEDYA_ANALYSIS_KEY_FILE`. Without that variable the crate
//! builds with a public test key (feature `test-key`, on by default); see
//! [`uses_test_key`].

use std::io::Write;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use flate2::{Decompress, FlushDecompress, Status};
use hmac::{Hmac, Mac};
use serde_json::Value;
use sha2::Sha256;

mod key {
    include!(concat!(env!("OUT_DIR"), "/analysis_key.rs"));
}

type HmacSha256 = Hmac<Sha256>;

/// The four magic bytes at the start of every block.
pub const MAGIC: [u8; 4] = *b"MSAB";
/// The only format version this code writes and reads.
pub const FORMAT_VERSION: u8 = 1;
/// Largest allowed block, in bytes (before base64).
pub const MAX_BLOCK_BYTES: usize = 262_144;
/// A reader stops unpacking at this many bytes (guard against a decompression bomb).
pub const MAX_UNPACKED_BYTES: usize = 4_194_304;
/// Bytes before the scrambled data: magic, version, key id, nonce, length.
pub const HEADER_BYTES: usize = 4 + 1 + 1 + 16 + 4;
/// Length of the keyed check at the end.
pub const TAG_BYTES: usize = 32;
/// Deepest nesting of arrays and objects a payload may have.
pub const MAX_DEPTH: usize = 8;
/// Longest allowed identifier (a text value or an object key).
pub const MAX_IDENT_LEN: usize = 32;
/// Largest whole number a payload may hold (same on every language: 2^53 - 1).
pub const MAX_INT: i64 = 9_007_199_254_740_991;

/// The summary type: a JSON value that passes [`check_payload`].
pub type Summary = Value;

/// Why a block could not be made or used. The reason words are fixed; apps and
/// the helper program print exactly these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BlockError {
    /// Not base64, wrong magic, too short, or the length field does not fit.
    #[error("not-a-block")]
    NotABlock,
    /// The block was written by a newer format version.
    #[error("newer-version")]
    NewerVersion,
    /// The block names a key id this build does not have.
    #[error("unknown-key")]
    UnknownKey,
    /// The keyed check failed: damaged, edited or made with another key.
    #[error("bad-tag")]
    BadTag,
    /// The block is over 256 KiB, or unpacks to over 4 MiB.
    #[error("too-large")]
    TooLarge,
    /// The compressed data is not a complete deflate stream, or has bytes after its end.
    #[error("bad-compression")]
    BadCompression,
    /// The unpacked data is not an allowed payload.
    #[error("bad-payload")]
    BadPayload,
    /// Writing only: the system gave no random bytes for the nonce.
    #[error("no-random")]
    NoRandom,
}

impl BlockError {
    /// The fixed reason word, for example `"bad-tag"`.
    pub fn reason(&self) -> &'static str {
        match self {
            BlockError::NotABlock => "not-a-block",
            BlockError::NewerVersion => "newer-version",
            BlockError::UnknownKey => "unknown-key",
            BlockError::BadTag => "bad-tag",
            BlockError::TooLarge => "too-large",
            BlockError::BadCompression => "bad-compression",
            BlockError::BadPayload => "bad-payload",
            BlockError::NoRandom => "no-random",
        }
    }
}

/// True when this build carries the public test key (anyone can read and forge
/// its blocks). A release build made with the real key returns false.
pub fn uses_test_key() -> bool {
    key::IS_TEST_KEY
}

/// The key id this build writes.
pub fn key_id() -> u8 {
    key::KEY_ID
}

// ---------------------------------------------------------------------------
// Payload rules
// ---------------------------------------------------------------------------

fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_IDENT_LEN
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
}

fn check_value(v: &Value, depth: usize) -> Result<(), BlockError> {
    match v {
        Value::Bool(_) => Ok(()),
        Value::Number(n) => match n.as_i64() {
            Some(i) if (-MAX_INT..=MAX_INT).contains(&i) => Ok(()),
            _ => Err(BlockError::BadPayload), // a float, or too big
        },
        Value::String(s) if is_ident(s) => Ok(()),
        Value::Array(items) if depth < MAX_DEPTH => {
            items.iter().try_for_each(|x| check_value(x, depth + 1))
        }
        Value::Object(map) if depth < MAX_DEPTH => map.iter().try_for_each(|(k, x)| {
            if is_ident(k) {
                check_value(x, depth + 1)
            } else {
                Err(BlockError::BadPayload)
            }
        }),
        _ => Err(BlockError::BadPayload), // null, free text, or nested too deep
    }
}

/// Checks that a summary only holds what the format allows: an object at the
/// top; inside it objects, arrays, true/false, whole numbers (at most 2^53 - 1
/// in size, no decimals, no exponents) and short ASCII identifiers
/// (`A-Z a-z 0-9 _ - . :`, 1 to 32 characters); no null; no free text; nesting
/// at most [`MAX_DEPTH`] deep. Object keys are identifiers too.
pub fn check_payload(v: &Value) -> Result<(), BlockError> {
    if !v.is_object() {
        return Err(BlockError::BadPayload);
    }
    check_value(v, 0)
}

fn write_canonical(v: &Value, out: &mut Vec<u8>) {
    match v {
        Value::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        Value::Number(n) => out.extend_from_slice(n.to_string().as_bytes()),
        // Identifiers need no escaping.
        Value::String(s) => {
            out.push(b'"');
            out.extend_from_slice(s.as_bytes());
            out.push(b'"');
        }
        Value::Array(items) => {
            out.push(b'[');
            for (i, x) in items.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write_canonical(x, out);
            }
            out.push(b']');
        }
        Value::Object(map) => {
            // Sorted here by hand, so the result does not depend on how
            // serde_json was built.
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push(b'{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                out.push(b'"');
                out.extend_from_slice(k.as_bytes());
                out.extend_from_slice(b"\":");
                write_canonical(&map[k], out);
            }
            out.push(b'}');
        }
        Value::Null => out.extend_from_slice(b"null"), // unreachable after check_payload
    }
}

/// The canonical JSON bytes of a summary: keys sorted, no spaces, whole numbers
/// only. This is what gets compressed. Fails with `bad-payload` if the summary
/// breaks the rules in [`check_payload`].
pub fn canonical_payload(v: &Value) -> Result<Vec<u8>, BlockError> {
    check_payload(v)?;
    let mut out = Vec::new();
    write_canonical(v, &mut out);
    Ok(out)
}

// ---------------------------------------------------------------------------
// Keys, scrambling and the keyed check
// ---------------------------------------------------------------------------

fn mac(key: &[u8]) -> HmacSha256 {
    // HMAC accepts a key of any length, so this cannot fail.
    HmacSha256::new_from_slice(key).expect("HMAC takes any key length")
}

/// Two separate working keys, one to scramble and one to seal, both derived
/// from the build key and the key id.
fn subkeys(id: u8) -> ([u8; 32], [u8; 32]) {
    let derive = |label: &[u8]| {
        let mut m = mac(&key::KEY);
        m.update(label);
        m.update(&[id]);
        let mut out = [0u8; 32];
        out.copy_from_slice(&m.finalize().into_bytes());
        out
    };
    (derive(b"MSAB enc"), derive(b"MSAB mac"))
}

/// XORs the data with a keystream: block i is HMAC-SHA256(enc key, nonce || i)
/// with i a 32-bit big-endian counter. The same call scrambles and unscrambles.
fn apply_keystream(enc_key: &[u8; 32], nonce: &[u8; 16], data: &mut [u8]) {
    for (counter, chunk) in data.chunks_mut(32).enumerate() {
        let mut m = mac(enc_key);
        m.update(nonce);
        m.update(&(counter as u32).to_be_bytes());
        let pad = m.finalize().into_bytes();
        for (b, p) in chunk.iter_mut().zip(pad.iter()) {
            *b ^= p;
        }
    }
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------

/// Makes a block from a summary and returns it as strict base64 text, ready to
/// go into `entries[i].extensions["com.meedyasuite.analysis"]["block"]`.
///
/// `nonce` is for tests and test vectors only; pass `None` to use 16 fresh
/// random bytes. Fails with `bad-payload` if the summary is not allowed and
/// `too-large` if the finished block would pass [`MAX_BLOCK_BYTES`].
pub fn encode_block(summary: &Summary, nonce: Option<[u8; 16]>) -> Result<String, BlockError> {
    let raw = canonical_payload(summary)?;
    if raw.len() > MAX_UNPACKED_BYTES {
        return Err(BlockError::TooLarge);
    }
    let nonce = match nonce {
        Some(n) => n,
        None => {
            let mut n = [0u8; 16];
            getrandom::fill(&mut n).map_err(|_| BlockError::NoRandom)?;
            n
        }
    };
    let mut enc = DeflateEncoder::new(Vec::new(), Compression::best());
    enc.write_all(&raw)
        .map_err(|_| BlockError::BadCompression)?;
    let packed = enc.finish().map_err(|_| BlockError::BadCompression)?;
    Ok(STANDARD.encode(seal(FORMAT_VERSION, key::KEY_ID, &nonce, packed)?))
}

/// Scrambles `packed` and wraps it in header and keyed check. The version and
/// key id are parameters so tests can build blocks a real writer never would.
fn seal(version: u8, id: u8, nonce: &[u8; 16], mut packed: Vec<u8>) -> Result<Vec<u8>, BlockError> {
    let total = HEADER_BYTES
        .checked_add(packed.len())
        .and_then(|n| n.checked_add(TAG_BYTES))
        .ok_or(BlockError::TooLarge)?;
    if total > MAX_BLOCK_BYTES {
        return Err(BlockError::TooLarge);
    }
    let (enc_key, mac_key) = subkeys(id);
    apply_keystream(&enc_key, nonce, &mut packed);
    let mut block = Vec::with_capacity(total);
    block.extend_from_slice(&MAGIC);
    block.push(version);
    block.push(id);
    block.extend_from_slice(nonce);
    block.extend_from_slice(&(packed.len() as u32).to_be_bytes());
    block.extend_from_slice(&packed);
    let mut m = mac(&mac_key);
    m.update(&block);
    block.extend_from_slice(&m.finalize().into_bytes());
    Ok(block)
}

// ---------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------

/// Unpacks a raw deflate stream, giving up once the output would pass
/// [`MAX_UNPACKED_BYTES`]. The stream must also finish properly: a stream cut
/// short, or followed by extra bytes, is `bad-compression`.
fn inflate_capped(packed: &[u8]) -> Result<Vec<u8>, BlockError> {
    let mut d = Decompress::new(false);
    let mut out: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let in_before = d.total_in();
        let out_before = d.total_out();
        let status = d
            .decompress(
                &packed[in_before as usize..],
                &mut chunk,
                FlushDecompress::None,
            )
            .map_err(|_| BlockError::BadCompression)?;
        let produced = (d.total_out() - out_before) as usize;
        out.extend_from_slice(&chunk[..produced]);
        if out.len() > MAX_UNPACKED_BYTES {
            return Err(BlockError::TooLarge);
        }
        if status == Status::StreamEnd {
            // Bytes after the end of the stream make a second reading of the
            // same block possible, so they are refused (D-414).
            if (d.total_in() as usize) != packed.len() {
                return Err(BlockError::BadCompression);
            }
            return Ok(out);
        }
        if d.total_in() == in_before && produced == 0 {
            // No progress: the input ran out before the stream ended.
            return Err(BlockError::BadCompression);
        }
    }
}

/// Reads a block (strict base64 text) and returns the summary inside.
///
/// Checks run in this order, and the first failure is the reason returned:
/// text too long (`too-large`), not base64 / wrong magic / too short / length
/// field does not fit (`not-a-block`), version (`newer-version`), key id
/// (`unknown-key`), keyed check (`bad-tag`), unpacking (`bad-compression`, or
/// `too-large` past 4 MiB), payload rules and canonical form (`bad-payload`).
///
/// Nothing is unpacked until the keyed check has passed. A summary that comes
/// back is still untrusted: use it only as a hint.
pub fn decode_block(text: &str) -> Result<Summary, BlockError> {
    // Base64 of the largest allowed block (with padding) is 4 * ceil(n / 3) characters.
    if text.len() > 4 * MAX_BLOCK_BYTES.div_ceil(3) {
        return Err(BlockError::TooLarge);
    }
    let bytes = STANDARD.decode(text).map_err(|_| BlockError::NotABlock)?;
    if bytes.len() > MAX_BLOCK_BYTES {
        return Err(BlockError::TooLarge);
    }
    if bytes.len() < HEADER_BYTES + TAG_BYTES || bytes[..4] != MAGIC {
        return Err(BlockError::NotABlock);
    }
    let version = bytes[4];
    if version == 0 {
        return Err(BlockError::NotABlock);
    }
    if version > FORMAT_VERSION {
        return Err(BlockError::NewerVersion);
    }
    let id = bytes[5];
    if id != key::KEY_ID {
        return Err(BlockError::UnknownKey);
    }
    // The nonce is read out of the block itself (it is never a fixed value).
    let nonce: [u8; 16] = bytes[6..22].try_into().map_err(|_| BlockError::NotABlock)?;
    let len = u32::from_be_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]) as usize;
    // checked_add: on a 32-bit system a length field near u32::MAX would wrap.
    let expected = HEADER_BYTES
        .checked_add(len)
        .and_then(|n| n.checked_add(TAG_BYTES))
        .ok_or(BlockError::NotABlock)?;
    if bytes.len() != expected {
        return Err(BlockError::NotABlock);
    }
    let (enc_key, mac_key) = subkeys(id);
    let (body, tag) = bytes.split_at(HEADER_BYTES + len);
    let mut m = mac(&mac_key);
    m.update(body);
    // verify_slice compares in constant time.
    m.verify_slice(tag).map_err(|_| BlockError::BadTag)?;

    let mut packed = body[HEADER_BYTES..].to_vec();
    apply_keystream(&enc_key, &nonce, &mut packed);
    let raw = inflate_capped(&packed)?;
    let value: Value = serde_json::from_slice(&raw).map_err(|_| BlockError::BadPayload)?;
    // Only the canonical form is accepted: this also rules out duplicate keys,
    // odd spacing and a different key order.
    if canonical_payload(&value)? != raw {
        return Err(BlockError::BadPayload);
    }
    Ok(value)
}

/// Removes exactly one trailing line end from block text: `\n` or `\r\n`.
/// A lone `\r`, or a second line end, is left in place, so the text then fails
/// as base64 and [`decode_block`] answers `not-a-block`.
pub fn strip_trailing_newline(text: &str) -> &str {
    text.strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(text)
}

/// Parses JSON text into a summary, refusing a repeated object key with
/// `bad-payload` (plain `serde_json` would silently keep the last one). Any
/// other parse failure, including nesting past serde_json's own depth limit,
/// is `bad-payload` too. This only parses: call [`check_payload`] (or
/// [`encode_block`]) for the format rules.
pub fn parse_summary(input: &[u8]) -> Result<Summary, BlockError> {
    use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
    use serde::Deserializer;
    use std::fmt;

    struct Strict;
    impl<'de> DeserializeSeed<'de> for Strict {
        type Value = Value;
        fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
            d.deserialize_any(StrictVisitor)
        }
    }
    struct StrictVisitor;
    impl<'de> Visitor<'de> for StrictVisitor {
        type Value = Value;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("a JSON value")
        }
        fn visit_bool<E>(self, b: bool) -> Result<Value, E> {
            Ok(Value::Bool(b))
        }
        fn visit_i64<E>(self, n: i64) -> Result<Value, E> {
            Ok(Value::from(n))
        }
        fn visit_u64<E>(self, n: u64) -> Result<Value, E> {
            Ok(Value::from(n))
        }
        fn visit_f64<E>(self, n: f64) -> Result<Value, E> {
            Ok(Value::from(n))
        }
        fn visit_str<E>(self, s: &str) -> Result<Value, E> {
            Ok(Value::String(s.to_owned()))
        }
        fn visit_unit<E>(self) -> Result<Value, E> {
            Ok(Value::Null)
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
            let mut items = Vec::new();
            while let Some(x) = seq.next_element_seed(Strict)? {
                items.push(x);
            }
            Ok(Value::Array(items))
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
            let mut out = serde_json::Map::new();
            while let Some(k) = map.next_key::<String>()? {
                if out.contains_key(&k) {
                    return Err(serde::de::Error::custom("duplicate key"));
                }
                let v = map.next_value_seed(Strict)?;
                out.insert(k, v);
            }
            Ok(Value::Object(out))
        }
    }

    let mut de = serde_json::Deserializer::from_slice(input);
    let v = Strict
        .deserialize(&mut de)
        .map_err(|_| BlockError::BadPayload)?;
    de.end().map_err(|_| BlockError::BadPayload)?;
    Ok(v)
}

#[doc(hidden)]
pub mod testing {
    //! Helpers for the test vectors. Not part of the public contract.
    use super::*;

    /// Builds a block from already-compressed bytes with any version and key
    /// id, using the build key. For making vectors only.
    pub fn seal_raw(
        version: u8,
        id: u8,
        nonce: &[u8; 16],
        packed: Vec<u8>,
    ) -> Result<String, BlockError> {
        seal(version, id, nonce, packed).map(|b| STANDARD.encode(b))
    }
}

#[cfg(test)]
mod tests;
