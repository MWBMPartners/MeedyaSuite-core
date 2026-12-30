// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! A strict JSON scanner for untrusted `.meedyameta` files.
//!
//! One pass over a stream, without recursion, checking everything as it goes
//! (draft specification sections 3, 15 and 16): no byte-order mark, strict
//! UTF-8, no lone surrogates, at most 64 levels of nesting, whole numbers only
//! within ±(2^53 - 1) and at most 16 digits, no member name twice, and the
//! fixed count limits. The `data` string of an asset is checked but not kept.
//!
//! It knows where the counted lists are (`entries`, `assets`, `tags`, ...) and
//! nothing else about a manifest: whether the file is a manifest at all, and
//! whether its parts have the right shape, are for the layer above.
//!
//! An error says which [`Reason`] and at which byte, and never holds any of
//! the file's content.

use std::collections::HashSet;
use std::io::{self, Read};

use crate::reason::Reason;
use crate::tree::{mix_non_ascii, Span, Tree};

/// Largest whole file any reader accepts (specification 15.1): 1 GiB.
const FILE_CEILING: u64 = 1 << 30;
/// Largest "metadata part", everything but asset data (15.2): 64 MiB.
const METADATA_CEILING: u64 = 64 << 20;
/// Deepest nesting of objects and arrays (section 3).
const MAX_DEPTH: usize = 64;
/// Largest whole number, 2^53 - 1.
const MAX_INTEGER: i64 = 9_007_199_254_740_991;
/// Most digits a number may be written with.
const MAX_DIGITS: u32 = 16;

// The fixed count limits of specification 15.2 and 6.4.
const MAX_ENTRIES: usize = 64;
const MAX_ASSETS: usize = 4_096;
const MAX_TAGS: usize = 50_000;
const MAX_VALUES: usize = 1_024;
const MAX_EDITIONS: usize = 256;
const MAX_CHAPTERS: usize = 100_000;
const MAX_CHAPTER_DEPTH: u8 = 16;
const MAX_PICTURES: usize = 100_000;
const MAX_ATTACHMENTS: usize = 4_096;
/// Most values in the whole file: every object, list, string, number, `true`,
/// `false` and `null`, but not member names. The specification's 15.2 has no
/// such limit; without it a 64 MiB file of one-digit numbers holds gigabytes
/// of memory. It is MeedyaMuxer's limit (`src/engine/meedyameta.py`), with the
/// same reason code. Real files stay far below it.
const MAX_TOTAL_VALUES: usize = 4_000_000;

/// The two size limits. Both start at the specification's ceiling, which is
/// what a reader enforces; they can be lowered, never raised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanLimits {
    max_file_bytes: u64,
    max_metadata_bytes: u64,
}

impl Default for ScanLimits {
    fn default() -> Self {
        Self {
            max_file_bytes: FILE_CEILING,
            max_metadata_bytes: METADATA_CEILING,
        }
    }
}

impl ScanLimits {
    /// Lowers the whole-file limit; a larger value gives the ceiling.
    pub fn with_max_file_bytes(mut self, bytes: u64) -> Self {
        self.max_file_bytes = bytes.min(FILE_CEILING);
        self
    }

    /// Lowers the metadata-part limit; a larger value gives the ceiling.
    pub fn with_max_metadata_bytes(mut self, bytes: u64) -> Self {
        self.max_metadata_bytes = bytes.min(METADATA_CEILING);
        self
    }

    /// The whole-file limit in bytes.
    pub fn max_file_bytes(&self) -> u64 {
        self.max_file_bytes
    }

    /// The metadata-part limit in bytes.
    pub fn max_metadata_bytes(&self) -> u64 {
        self.max_metadata_bytes
    }
}

/// Why a scan stopped.
#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    /// The content broke a rule.
    #[error("refused: {reason} (at byte {offset})")]
    Refused {
        /// Which rule.
        reason: Reason,
        /// How many bytes had been read when it was found.
        offset: u64,
    },
    /// The stream could not be read.
    #[error("the file could not be read: {0}")]
    Io(#[from] io::Error),
}

impl ScanError {
    /// The reason code, when the content was at fault.
    pub fn reason(&self) -> Option<Reason> {
        match self {
            ScanError::Refused { reason, .. } => Some(*reason),
            ScanError::Io(_) => None,
        }
    }
}

/// Reads one JSON value from `reader`, which must hold nothing else but white
/// space. At most one byte more than the file limit is read.
pub fn scan<R: Read>(reader: R, limits: &ScanLimits) -> Result<Tree, ScanError> {
    Scanner {
        source: Source {
            reader,
            buffer: vec![0; 8 * 1024],
            next: 0,
            filled: 0,
            offset: 0,
            data_bytes: 0,
            in_data: false,
            limits: *limits,
        },
        chapters: 0,
        values: 0,
    }
    .document()
}

/// The stream, a byte at a time, with the two size limits applied.
struct Source<R> {
    reader: R,
    buffer: Vec<u8>,
    next: usize,
    filled: usize,
    /// Bytes consumed.
    offset: u64,
    /// Of those, bytes inside asset data strings.
    data_bytes: u64,
    in_data: bool,
    limits: ScanLimits,
}

impl<R: Read> Source<R> {
    fn refuse(&self, reason: Reason) -> ScanError {
        ScanError::Refused {
            reason,
            offset: self.offset,
        }
    }

    fn peek(&mut self) -> Result<Option<u8>, ScanError> {
        if self.next == self.filled {
            // Never ask for more than one byte past the file limit.
            let left = (self.limits.max_file_bytes + 1).saturating_sub(self.offset);
            let want = left.min(self.buffer.len() as u64) as usize;
            if want == 0 {
                return Err(self.refuse(Reason::TooLarge));
            }
            self.filled = loop {
                match self.reader.read(&mut self.buffer[..want]) {
                    Ok(n) => break n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) => return Err(e.into()),
                }
            };
            self.next = 0;
            if self.filled == 0 {
                return Ok(None);
            }
        }
        Ok(Some(self.buffer[self.next]))
    }

    fn take(&mut self) -> Result<Option<u8>, ScanError> {
        let byte = self.peek()?;
        if byte.is_some() {
            self.next += 1;
            self.offset += 1;
            if self.in_data {
                self.data_bytes += 1;
            }
            if self.offset > self.limits.max_file_bytes {
                return Err(self.refuse(Reason::TooLarge));
            }
            if self.offset - self.data_bytes > self.limits.max_metadata_bytes {
                return Err(self.refuse(Reason::MetadataTooLarge));
            }
        }
        Ok(byte)
    }
}

/// What an open object or array is, as far as the limits care.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Top,
    Assets,
    Asset,
    Entries,
    Entry,
    Tags,
    Tag,
    Values,
    Editions,
    Edition,
    /// A list of chapters, and how deep (1 = directly in an edition).
    Chapters(u8),
    Chapter(u8),
    Pictures,
    Attachments,
    Other,
}

/// The place of a new object or array, from where it sits. `name` is `None`
/// for an element of an array.
fn place_of(parent: Place, name: Option<&str>, is_object: bool) -> Place {
    match (parent, name, is_object) {
        (Place::Top, Some("assets"), true) => Place::Assets,
        (Place::Top, Some("entries"), false) => Place::Entries,
        (Place::Assets, Some(_), true) => Place::Asset,
        (Place::Entries, None, true) => Place::Entry,
        (Place::Entry, Some("tags"), false) => Place::Tags,
        (Place::Entry, Some("editions"), false) => Place::Editions,
        (Place::Entry, Some("pictures"), false) => Place::Pictures,
        (Place::Entry, Some("attachments"), false) => Place::Attachments,
        (Place::Tags, None, true) => Place::Tag,
        (Place::Tag, Some("values"), false) => Place::Values,
        (Place::Editions, None, true) => Place::Edition,
        (Place::Edition, Some("chapters"), false) => Place::Chapters(1),
        (Place::Chapters(depth), None, true) => Place::Chapter(depth),
        (Place::Chapter(depth), Some("children"), false) => {
            Place::Chapters(depth.saturating_add(1))
        }
        _ => Place::Other,
    }
}

/// An object or array that has not been closed yet.
struct Frame {
    place: Place,
    open: Open,
}

enum Open {
    List(Vec<Tree>),
    Object {
        members: Vec<(String, Tree)>,
        /// The names so far, so that a repeat is found without comparing
        /// every pair.
        names: HashSet<String>,
        /// The name whose value is being read.
        name: String,
    },
}

struct Scanner<R> {
    source: Source<R>,
    /// Chapters so far in the current entry.
    chapters: usize,
    /// Values so far in the whole file.
    values: usize,
}

impl<R: Read> Scanner<R> {
    fn refuse<T>(&self, reason: Reason) -> Result<T, ScanError> {
        Err(self.source.refuse(reason))
    }

    fn take(&mut self) -> Result<Option<u8>, ScanError> {
        self.source.take()
    }

    fn peek(&mut self) -> Result<Option<u8>, ScanError> {
        self.source.peek()
    }

    fn skip_space(&mut self) -> Result<(), ScanError> {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.peek()? {
            self.take()?;
        }
        Ok(())
    }

    fn expect(&mut self, text: &[u8], otherwise: Reason) -> Result<(), ScanError> {
        for &wanted in text {
            if self.take()? != Some(wanted) {
                return self.refuse(otherwise);
            }
        }
        Ok(())
    }

    /// The fault for a byte that cannot stand here: `bad-utf8` when it does
    /// not even start a UTF-8 character, otherwise `bad-json`.
    fn unexpected<T>(&mut self, byte: Option<u8>) -> Result<T, ScanError> {
        if let Some(first @ 0x80..) = byte {
            self.take()?;
            self.utf8_rest(first, &mut |_| {})?;
        }
        self.refuse(Reason::BadJson)
    }

    /// Reads and checks the rest of the UTF-8 character starting with
    /// `first` (RFC 3629).
    fn utf8_rest(&mut self, first: u8, keep: &mut dyn FnMut(u8)) -> Result<(), ScanError> {
        let (more, low, high) = match first {
            0x00..=0x7F => (0, 0, 0),
            0xC2..=0xDF => (1, 0x80, 0xBF),
            0xE0 => (2, 0xA0, 0xBF),
            0xE1..=0xEC | 0xEE..=0xEF => (2, 0x80, 0xBF),
            0xED => (2, 0x80, 0x9F),
            0xF0 => (3, 0x90, 0xBF),
            0xF1..=0xF3 => (3, 0x80, 0xBF),
            0xF4 => (3, 0x80, 0x8F),
            _ => return self.refuse(Reason::BadUtf8),
        };
        keep(first);
        for i in 0..more {
            // Only the second byte of a character has a narrower range.
            let (low, high) = if i == 0 { (low, high) } else { (0x80, 0xBF) };
            match self.take()? {
                Some(b) if (low..=high).contains(&b) => keep(b),
                _ => return self.refuse(Reason::BadUtf8),
            }
        }
        Ok(())
    }

    fn document(mut self) -> Result<Tree, ScanError> {
        if self.peek()? == Some(0xEF) {
            self.take()?;
            let mut mark = Vec::new();
            self.utf8_rest(0xEF, &mut |b| mark.push(b))?;
            let found = mark == [0xEF, 0xBB, 0xBF];
            return self.refuse(if found { Reason::Bom } else { Reason::BadJson });
        }

        let mut stack: Vec<Frame> = Vec::new();
        'value: loop {
            self.skip_space()?;
            // Counted before it is read, so that it is never kept.
            if self.peek()?.is_some() {
                self.values += 1;
                if self.values > MAX_TOTAL_VALUES {
                    return self.refuse(Reason::MetadataTooLarge);
                }
            }
            let mut value = match self.peek()? {
                Some(open @ (b'{' | b'[')) => {
                    self.take()?;
                    if stack.len() == MAX_DEPTH {
                        return self.refuse(Reason::TooDeep);
                    }
                    let is_object = open == b'{';
                    let place = match stack.last() {
                        None if is_object => Place::Top,
                        None => Place::Other,
                        Some(Frame { place, open }) => {
                            let name = match open {
                                Open::Object { name, .. } => Some(name.as_str()),
                                Open::List(_) => None,
                            };
                            place_of(*place, name, is_object)
                        }
                    };
                    if place == Place::Entry {
                        self.chapters = 0;
                    }
                    self.skip_space()?;
                    let close = if is_object { b'}' } else { b']' };
                    if self.peek()? == Some(close) {
                        self.take()?;
                        if is_object {
                            Tree::Object(Vec::new())
                        } else {
                            Tree::List(Vec::new())
                        }
                    } else {
                        let open = if is_object {
                            Open::Object {
                                members: Vec::new(),
                                names: HashSet::new(),
                                name: String::new(),
                            }
                        } else {
                            Open::List(Vec::new())
                        };
                        let mut frame = Frame { place, open };
                        self.next_item(&mut frame)?;
                        stack.push(frame);
                        continue 'value;
                    }
                }
                Some(b'"') => {
                    let is_data = matches!(
                        stack.last(),
                        Some(Frame { place: Place::Asset, open: Open::Object { name, .. } })
                            if name == "data"
                    );
                    self.take()?;
                    if is_data {
                        let start = self.source.offset;
                        self.source.in_data = true;
                        let non_ascii = self.string_body(None)?;
                        // The closing quote was counted as data; it is not.
                        self.source.in_data = false;
                        self.source.data_bytes -= 1;
                        Tree::Data(Span {
                            start,
                            len: self.source.offset - 1 - start,
                            non_ascii,
                        })
                    } else {
                        Tree::Text(self.string()?)
                    }
                }
                Some(b'-' | b'0'..=b'9') => Tree::Int(self.number()?),
                Some(b't') => {
                    self.expect(b"true", Reason::BadJson)?;
                    Tree::Bool(true)
                }
                Some(b'f') => {
                    self.expect(b"false", Reason::BadJson)?;
                    Tree::Bool(false)
                }
                Some(b'n') => {
                    self.expect(b"null", Reason::BadJson)?;
                    Tree::Null
                }
                Some(b'N') => {
                    self.expect(b"NaN", Reason::BadJson)?;
                    return self.refuse(Reason::NonFiniteNumber);
                }
                Some(b'I') => {
                    self.expect(b"Infinity", Reason::BadJson)?;
                    return self.refuse(Reason::NonFiniteNumber);
                }
                other => return self.unexpected(other),
            };

            // Put the value where it belongs, closing whatever it finishes.
            loop {
                let Some(frame) = stack.last_mut() else {
                    self.skip_space()?;
                    return match self.peek()? {
                        None => Ok(value),
                        other => self.unexpected(other),
                    };
                };
                let close = match &mut frame.open {
                    Open::List(items) => {
                        items.push(value);
                        b']'
                    }
                    Open::Object { members, name, .. } => {
                        members.push((std::mem::take(name), value));
                        b'}'
                    }
                };
                self.skip_space()?;
                match self.peek()? {
                    Some(b',') => {
                        self.take()?;
                        self.next_item(frame)?;
                        continue 'value;
                    }
                    Some(b) if b == close => {
                        self.take()?;
                        value = match stack.pop().map(|f| f.open) {
                            // What grew one at a time may hold room for twice
                            // as many.
                            Some(Open::List(mut items)) => {
                                items.shrink_to_fit();
                                Tree::List(items)
                            }
                            Some(Open::Object { mut members, .. }) => {
                                members.shrink_to_fit();
                                Tree::Object(members)
                            }
                            // `last_mut` above found a frame.
                            None => return self.refuse(Reason::BadJson),
                        };
                    }
                    other => return self.unexpected(other),
                }
            }
        }
    }

    /// Called when another element or member is about to be read: applies the
    /// count limits before it is kept, and reads a member's name.
    fn next_item(&mut self, frame: &mut Frame) -> Result<(), ScanError> {
        let (count, limit) = match &frame.open {
            Open::List(items) => (
                items.len(),
                match frame.place {
                    Place::Entries => MAX_ENTRIES,
                    Place::Tags => MAX_TAGS,
                    Place::Values => MAX_VALUES,
                    Place::Editions => MAX_EDITIONS,
                    Place::Pictures => MAX_PICTURES,
                    Place::Attachments => MAX_ATTACHMENTS,
                    _ => usize::MAX,
                },
            ),
            Open::Object { members, .. } => (
                members.len(),
                match frame.place {
                    Place::Assets => MAX_ASSETS,
                    _ => usize::MAX,
                },
            ),
        };
        if count >= limit {
            return self.refuse(Reason::TooMany);
        }
        if let Place::Chapters(depth) = frame.place {
            if depth > MAX_CHAPTER_DEPTH {
                return self.refuse(Reason::TooDeep);
            }
            self.chapters += 1;
            if self.chapters > MAX_CHAPTERS {
                return self.refuse(Reason::TooMany);
            }
        }

        if let Open::Object { names, name, .. } = &mut frame.open {
            self.skip_space()?;
            match self.peek()? {
                Some(b'"') => self.take()?,
                other => return self.unexpected(other),
            };
            *name = self.string()?;
            if !names.insert(name.clone()) {
                return self.refuse(Reason::DuplicateKey);
            }
            self.skip_space()?;
            match self.peek()? {
                Some(b':') => self.take()?,
                other => return self.unexpected(other),
            };
        }
        Ok(())
    }

    /// A string, after its opening quote.
    fn string(&mut self) -> Result<String, ScanError> {
        let mut bytes = Vec::new();
        self.string_body(Some(&mut bytes))?;
        match String::from_utf8(bytes) {
            Ok(text) => Ok(text),
            Err(_) => self.refuse(Reason::BadUtf8),
        }
    }

    /// Checks a string up to and including its closing quote, keeping its
    /// decoded bytes only when `into` is given. Returns the check value of the
    /// non-ASCII bytes written in it ([`Span::non_ascii`]).
    fn string_body(&mut self, mut into: Option<&mut Vec<u8>>) -> Result<u64, ScanError> {
        let start = self.source.offset;
        let mut check = 0;
        let mut keep = |b: u8| {
            if let Some(out) = into.as_deref_mut() {
                out.push(b);
            }
        };
        loop {
            match self.take()? {
                None | Some(0x00..=0x1F) => return self.refuse(Reason::BadJson),
                Some(b'"') => return Ok(check),
                Some(b'\\') => {
                    let c = match self.take()? {
                        Some(c @ (b'"' | b'\\' | b'/')) => char::from(c),
                        Some(b'b') => '\u{8}',
                        Some(b'f') => '\u{c}',
                        Some(b'n') => '\n',
                        Some(b'r') => '\r',
                        Some(b't') => '\t',
                        Some(b'u') => self.unicode_escape()?,
                        _ => return self.refuse(Reason::BadJson),
                    };
                    for b in c.encode_utf8(&mut [0; 4]).bytes() {
                        keep(b);
                    }
                }
                Some(first) => {
                    let mut at = self.source.offset - 1 - start;
                    self.utf8_rest(first, &mut |b| {
                        if b >= 0x80 {
                            check = mix_non_ascii(check, at, b);
                        }
                        at += 1;
                        keep(b);
                    })?;
                }
            }
        }
    }

    /// The character named after `\u`, joining a surrogate pair.
    fn unicode_escape(&mut self) -> Result<char, ScanError> {
        let mut code = self.four_hex()?;
        if (0xD800..=0xDBFF).contains(&code) {
            self.expect(b"\\u", Reason::BadUtf8)?;
            let low = self.four_hex()?;
            if !(0xDC00..=0xDFFF).contains(&low) {
                return self.refuse(Reason::BadUtf8);
            }
            code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
        }
        // What is left that is not a character is a low surrogate on its own.
        match char::from_u32(code) {
            Some(c) => Ok(c),
            None => self.refuse(Reason::BadUtf8),
        }
    }

    fn four_hex(&mut self) -> Result<u32, ScanError> {
        let mut value = 0;
        for _ in 0..4 {
            let digit = self.take()?.and_then(|b| char::from(b).to_digit(16));
            match digit {
                Some(d) => value = value * 16 + d,
                None => return self.refuse(Reason::BadJson),
            }
        }
        Ok(value)
    }

    /// Takes the digits here, returning how many there were. The value is
    /// built only from the first [`MAX_DIGITS`], so it cannot overflow.
    fn digits(&mut self, value: &mut i64) -> Result<u32, ScanError> {
        let mut count: u32 = 0;
        while let Some(b @ b'0'..=b'9') = self.peek()? {
            self.take()?;
            if count < MAX_DIGITS {
                *value = *value * 10 + i64::from(b - b'0');
            }
            count = count.saturating_add(1);
        }
        Ok(count)
    }

    fn number(&mut self) -> Result<i64, ScanError> {
        let negative = self.peek()? == Some(b'-');
        if negative {
            self.take()?;
            if self.peek()? == Some(b'I') {
                self.expect(b"Infinity", Reason::BadJson)?;
                return self.refuse(Reason::NonFiniteNumber);
            }
        }
        let leading_zero = self.peek()? == Some(b'0');
        let mut value = 0;
        let count = self.digits(&mut value)?;
        if count == 0 || (leading_zero && count > 1) {
            return self.refuse(Reason::BadJson);
        }

        // A fraction or exponent must be well formed JSON to be reported as
        // one; otherwise the file is simply not JSON.
        let mut fraction = false;
        let mut ignored = 0;
        if self.peek()? == Some(b'.') {
            self.take()?;
            if self.digits(&mut ignored)? == 0 {
                return self.refuse(Reason::BadJson);
            }
            fraction = true;
            ignored = 0;
        }
        if let Some(b'e' | b'E') = self.peek()? {
            self.take()?;
            if let Some(b'+' | b'-') = self.peek()? {
                self.take()?;
            }
            if self.digits(&mut ignored)? == 0 {
                return self.refuse(Reason::BadJson);
            }
            fraction = true;
        }
        if fraction {
            return self.refuse(Reason::FractionNumber);
        }
        if count > MAX_DIGITS || value > MAX_INTEGER {
            return self.refuse(Reason::IntegerTooLarge);
        }
        Ok(if negative { -value } else { value })
    }
}
