// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! The structural check of a usable manifest: the shape the draft schema
//! describes, plus the few rules a schema cannot say (UID value, path forms in
//! names). Unknown members, roles and kinds are always accepted.
//!
//! Counts that the scanner already applies are not repeated here, except for
//! the small ones it does not know. Asset bytes are not looked at.

use crate::reason::Reason;
use crate::tree::Tree;

type Check = Result<(), Reason>;
type Members = [(String, Tree)];

const BAD: Reason = Reason::SchemaViolation;
const MAX_SAFE: i64 = 9_007_199_254_740_991;

fn object(v: &Tree) -> Result<&Members, Reason> {
    match v {
        Tree::Object(m) => Ok(m),
        _ => Err(BAD),
    }
}

fn get<'a>(m: &'a Members, name: &str) -> Option<&'a Tree> {
    m.iter().find(|(n, _)| n == name).map(|(_, v)| v)
}

fn required<'a>(m: &'a Members, name: &str) -> Result<&'a Tree, Reason> {
    get(m, name).ok_or(BAD)
}

/// Runs `check` on the member `name` when it is there.
fn optional(m: &Members, name: &str, check: impl FnOnce(&Tree) -> Check) -> Check {
    get(m, name).map_or(Ok(()), check)
}

fn list(v: &Tree, max: usize, mut each: impl FnMut(&Tree) -> Check) -> Check {
    match v {
        Tree::List(items) if items.len() <= max => items.iter().try_for_each(&mut each),
        _ => Err(BAD),
    }
}

/// A string of `min` to `max` characters.
pub(crate) fn text(v: &Tree, min: usize, max: usize) -> Result<&str, Reason> {
    match v {
        Tree::Text(s) => {
            // The byte length bounds the character count, so most strings need
            // no counting.
            let ok = s.len() >= min && (s.len() <= max || s.chars().count() <= max);
            if ok && (min <= 1 || s.chars().count() >= min) {
                Ok(s)
            } else {
                Err(BAD)
            }
        }
        _ => Err(BAD),
    }
}

fn string(max: usize) -> impl Fn(&Tree) -> Check {
    move |v| text(v, 0, max).map(|_| ())
}

fn name_like(max: usize) -> impl Fn(&Tree) -> Check {
    move |v| text(v, 1, max).map(|_| ())
}

fn integer(min: i64, max: i64) -> impl Fn(&Tree) -> Check {
    move |v| match v {
        Tree::Int(n) if (min..=max).contains(n) => Ok(()),
        _ => Err(BAD),
    }
}

fn count(v: &Tree) -> Check {
    integer(0, MAX_SAFE)(v)
}

fn boolean(v: &Tree) -> Check {
    match v {
        Tree::Bool(_) => Ok(()),
        _ => Err(BAD),
    }
}

fn or_null(check: impl Fn(&Tree) -> Check) -> impl Fn(&Tree) -> Check {
    move |v| match v {
        Tree::Null => Ok(()),
        other => check(other),
    }
}

pub(crate) fn is_lower_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `sha256:` and 64 lower-case hex digits.
pub(crate) fn is_digest(s: &str) -> bool {
    s.strip_prefix("sha256:")
        .is_some_and(|h| is_lower_hex(h, 64))
}

fn digest(v: &Tree) -> Check {
    if is_digest(text(v, 71, 71)?) {
        Ok(())
    } else {
        Err(BAD)
    }
}

fn hex(len: usize) -> impl Fn(&Tree) -> Check {
    move |v| {
        if is_lower_hex(text(v, len, len)?, len) {
            Ok(())
        } else {
            Err(BAD)
        }
    }
}

/// A decimal string, 1 to 2^64 - 1, no leading zero. The value is checked,
/// not only the digit count.
fn uid(v: &Tree) -> Check {
    let s = text(v, 1, 20)?;
    let digits = s.bytes().all(|b| b.is_ascii_digit()) && !s.starts_with('0');
    if digits && s.parse::<u64>().is_ok() {
        Ok(())
    } else {
        Err(BAD)
    }
}

/// `YYYY-MM-DDTHH:MM:SSZ`.
pub(crate) fn is_timestamp(s: &str) -> bool {
    s.len() == 20
        && s.bytes().zip(*b"0000-00-00T00:00:00Z").all(|(c, p)| {
            if p == b'0' {
                c.is_ascii_digit()
            } else {
                c == p
            }
        })
}

fn timestamp(v: &Tree) -> Check {
    if is_timestamp(text(v, 20, 20)?) {
        Ok(())
    } else {
        Err(BAD)
    }
}

/// A bare file name: 1 to 255 characters and no path form.
pub(crate) fn bare_name(v: &Tree) -> Check {
    let s = text(v, 0, usize::MAX)?;
    let bytes = s.as_bytes();
    let drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if drive
        || s == "."
        || s == ".."
        || s.starts_with('~')
        || s.chars()
            .any(|c| matches!(c, '/' | '\\' | '\0'..='\u{1f}' | '\u{7f}'))
    {
        return Err(Reason::PathInName);
    }
    text(v, 1, 255).map(|_| ())
}

fn language(v: &Tree) -> Check {
    let s = text(v, 1, 64)?;
    let ok = s
        .split('-')
        .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric()));
    if ok {
        Ok(())
    } else {
        Err(BAD)
    }
}

fn generator(v: &Tree) -> Check {
    let m = object(v)?;
    name_like(128)(required(m, "app")?)?;
    optional(m, "version", string(64))?;
    optional(m, "build", count)
}

/// `^[a-z0-9-]+(\.[A-Za-z0-9-]+)+$`, at most 256 characters.
pub(crate) fn is_extension_key(s: &str) -> bool {
    let word = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let mut parts = s.split('.');
    let first = parts.next().unwrap_or_default();
    s.len() <= 256
        && s.contains('.')
        && word(first)
        && !first.bytes().any(|b| b.is_ascii_uppercase())
        && parts.all(word)
}

fn extensions(v: &Tree) -> Check {
    let m = object(v)?;
    if m.len() > 256 {
        return Err(BAD);
    }
    m.iter().try_for_each(|(key, value)| {
        if !is_extension_key(key) {
            return Err(BAD);
        }
        optional(object(value)?, "version", count)
    })
}

fn local_names(v: &Tree) -> Check {
    list(v, 1024, |n| {
        let m = object(n)?;
        string(4096)(required(m, "name")?)?;
        optional(m, "language", language)
    })
}

fn fingerprint(v: &Tree) -> Check {
    let m = object(v)?;
    let algorithm = text(required(m, "algorithm")?, 1, 64)?;
    let value = required(m, "value")?;
    // Only our own algorithm has a form we know (sections 6.2 and 14.2).
    if algorithm == crate::identity::HT4M {
        hex(64)(value)
    } else {
        name_like(256)(value)
    }
}

pub(crate) fn media(v: &Tree) -> Check {
    let m = object(v)?;
    bare_name(required(m, "fileName")?)?;
    let container = text(required(m, "container")?, 1, 32)?;
    if container.starts_with('-')
        || !container
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))
    {
        return Err(BAD);
    }
    count(required(m, "sizeBytes")?)?;
    or_null(count)(required(m, "durationNs")?)?;
    fingerprint(required(m, "fingerprint")?)?;
    optional(m, "sha256", hex(64))?;
    optional(m, "segmentUid", hex(32))?;
    optional(m, "contentDigest", fingerprint)?;
    optional(m, "streams", |s| {
        list(s, 1024, |stream| {
            let m = object(stream)?;
            count(required(m, "index")?)?;
            string(32)(required(m, "type")?)?;
            optional(m, "codec", string(64))?;
            optional(m, "trackUid", uid)?;
            optional(m, "packetCount", count)
        })
    })
}

fn chapter_ref(v: &Tree) -> Check {
    let m = object(v)?;
    let by_uid = optional_ok(m, "uid", uid);
    let by_path = (|| {
        integer(0, 255)(required(m, "edition")?)?;
        let path = required(m, "path")?;
        if matches!(path, Tree::List(p) if p.is_empty()) {
            return Err(BAD);
        }
        list(path, 16, integer(0, 99_999))?;
        count(required(m, "start")?)
    })()
    .is_ok();
    // Exactly one of the two forms.
    if by_uid != by_path {
        Ok(())
    } else {
        Err(BAD)
    }
}

/// Whether the member is there and passes.
fn optional_ok(m: &Members, name: &str, check: impl Fn(&Tree) -> Check) -> bool {
    get(m, name).is_some_and(|v| check(v).is_ok())
}

fn tag(v: &Tree) -> Check {
    let m = object(v)?;
    let scope = object(required(m, "scope")?)?;
    string(32)(required(scope, "kind")?)?;
    optional(scope, "streamIndex", count)?;
    optional(scope, "trackUid", uid)?;
    optional(scope, "editionUid", uid)?;
    optional(scope, "chapter", chapter_ref)?;
    optional(scope, "asset", digest)?;
    name_like(256)(required(m, "name")?)?;
    optional(m, "standard", string(64))?;
    let values = required(m, "values")?;
    if matches!(values, Tree::List(l) if l.is_empty()) {
        return Err(BAD);
    }
    list(values, 1024, |value| {
        let m = object(value)?;
        match (get(m, "text"), get(m, "asset")) {
            (Some(t), None) => {
                string(65_536)(t)?;
                optional(m, "language", language)
            }
            (None, Some(a)) => digest(a),
            _ => Err(BAD),
        }
    })?;
    optional(m, "source", |s| {
        let m = object(s)?;
        string(32)(required(m, "kind")?)?;
        optional(m, "provider", string(128))
    })?;
    optional(m, "inMedia", boolean)
}

fn extra(v: &Tree) -> Check {
    list(v, 10_000, string(1_048_576))
}

fn chapter(v: &Tree) -> Check {
    let m = object(v)?;
    or_null(uid)(required(m, "uid")?)?;
    count(required(m, "start")?)?;
    or_null(count)(required(m, "end")?)?;
    optional(m, "hidden", boolean)?;
    optional(m, "enabled", boolean)?;
    optional(m, "skipType", integer(0, 255))?;
    optional(m, "names", local_names)?;
    optional(m, "segmentUid", or_null(hex(32)))?;
    optional(m, "segmentEditionUid", or_null(uid))?;
    optional(m, "extra", extra)?;
    // The scanner has already bounded how deep this can go (16).
    optional(m, "children", |c| list(c, 100_000, chapter))
}

fn edition(v: &Tree) -> Check {
    let m = object(v)?;
    or_null(uid)(required(m, "uid")?)?;
    optional(m, "default", boolean)?;
    optional(m, "hidden", boolean)?;
    optional(m, "ordered", boolean)?;
    optional(m, "names", local_names)?;
    list(required(m, "chapters")?, 100_000, chapter)?;
    optional(m, "raw", or_null(string(16_777_216)))?;
    optional(m, "extra", extra)?;
    optional(m, "inMedia", boolean)
}

fn picture(v: &Tree) -> Check {
    let m = object(v)?;
    let role = text(required(m, "role")?, 1, 64)?;
    digest(required(m, "asset")?)?;
    optional(m, "variant", string(32))?;
    optional(m, "still", digest)?;
    optional(m, "chapter", chapter_ref)?;
    optional(m, "id3Type", integer(0, 255))?;
    optional(m, "grid", |g| {
        let m = object(g)?;
        integer(1, 1000)(required(m, "columns")?)?;
        integer(1, 1000)(required(m, "rows")?)?;
        count(required(m, "intervalNs")?)?;
        optional(m, "tileWidth", integer(1, 16_384))?;
        optional(m, "tileHeight", integer(1, 16_384))
    })?;
    optional(m, "origin", string(32))?;
    optional(m, "description", string(4096))?;
    optional(m, "inMedia", boolean)?;
    if (role == "chapter" && get(m, "chapter").is_none())
        || (role == "thumbnail-sheet" && get(m, "grid").is_none())
    {
        return Err(BAD);
    }
    Ok(())
}

fn attachment(v: &Tree) -> Check {
    let m = object(v)?;
    name_like(64)(required(m, "role")?)?;
    digest(required(m, "asset")?)?;
    optional(m, "name", bare_name)?;
    optional(m, "kind", string(32))?;
    optional(m, "origin", string(32))?;
    optional(m, "description", string(4096))?;
    optional(m, "inMedia", boolean)
}

fn loss(v: &Tree) -> Check {
    let m = object(v)?;
    name_like(64)(required(m, "kind")?)?;
    optional(m, "detail", string(4096))?;
    optional(m, "asset", digest)?;
    optional(m, "chapter", chapter_ref)
}

fn omitted(v: &Tree) -> Check {
    let m = object(v)?;
    name_like(64)(required(m, "role")?)?;
    name_like(64)(required(m, "reason")?)?;
    optional(m, "type", string(127))?;
    optional(m, "bytes", count)?;
    optional(m, "detail", string(4096))
}

fn entry(v: &Tree) -> Check {
    let m = object(v)?;
    hex(32)(required(m, "entryId")?)?;
    media(required(m, "media")?)?;
    generator(required(m, "generator")?)?;
    timestamp(required(m, "written")?)?;
    optional(m, "tags", |v| list(v, 50_000, tag))?;
    optional(m, "editions", |v| list(v, 256, edition))?;
    optional(m, "pictures", |v| list(v, 100_000, picture))?;
    optional(m, "attachments", |v| list(v, 4096, attachment))?;
    optional(m, "losses", |v| list(v, 100_000, loss))?;
    optional(m, "omitted", |v| list(v, 100_000, omitted))?;
    optional(m, "extensions", extensions)
}

fn mime(v: &Tree) -> Check {
    let s = text(v, 3, 127)?;
    let part = |p: &str| {
        p.bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            && p.bytes()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'+' | b'-'))
    };
    match s.split_once('/') {
        Some((a, b)) if part(a) && part(b) => Ok(()),
        _ => Err(BAD),
    }
}

/// An asset's members. What the bytes are is judged per item, later.
fn asset(v: &Tree) -> Check {
    let m = object(v)?;
    mime(required(m, "type")?)?;
    integer(1, MAX_SAFE)(required(m, "bytes")?)?;
    optional(m, "width", integer(1, 1_000_000))?;
    optional(m, "height", integer(1, 1_000_000))?;
    optional(m, "frames", integer(1, 1_000_000))?;
    optional(m, "durationNs", count)?;
    match (get(m, "data"), get(m, "external")) {
        (Some(Tree::Data(_) | Tree::Text(_)), None) => match get(m, "encoding") {
            Some(Tree::Text(e)) if e == "base64" => Ok(()),
            _ => Err(BAD),
        },
        (None, Some(Tree::Object(_))) => Ok(()),
        _ => Err(BAD),
    }
}

/// Checks a whole manifest of a known version. `format`, `schemaVersion` and
/// `mustUnderstand` have been checked already.
pub(crate) fn manifest(root: &Members) -> Check {
    generator(required(root, "generator")?)?;
    timestamp(required(root, "written")?)?;
    let entries = required(root, "entries")?;
    if matches!(entries, Tree::List(l) if l.is_empty()) {
        return Err(BAD);
    }
    list(entries, 64, entry)?;
    optional(root, "assets", |v| {
        object(v)?.iter().try_for_each(|(key, value)| {
            if !is_digest(key) {
                return Err(BAD);
            }
            asset(value)
        })
    })?;
    optional(root, "extensions", extensions)?;
    optional(root, "integrity", |v| {
        optional(object(v)?, "documentDigest", digest)
    })
}
