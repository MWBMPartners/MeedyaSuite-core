// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Writing a manifest out (draft specification sections 15 and 17.6).
//!
//! Before a byte is written, the text without the asset data is read back with
//! this crate's own reader, so nothing it would refuse is produced. Unchanged
//! asset data is copied from the old file exactly as it was.

use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};

use crate::check;
use crate::manifest::{Manifest, ReadState};
use crate::reason::Reason;
use crate::scan::{scan, ScanError, ScanLimits};
use crate::tree::{mix_non_ascii, Span, Tree};

const MIB: u64 = 1 << 20;

/// What a writer adds. These are a person's settings, with the defaults of
/// section 15.1; a setter keeps a value between its lowest and its ceiling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteLimits {
    still: u64,
    animated: u64,
    pdf: u64,
    other: u64,
    file: u64,
}

impl Default for WriteLimits {
    fn default() -> Self {
        Self {
            still: 32 * MIB,
            animated: 128 * MIB,
            pdf: 128 * MIB,
            other: 64 * MIB,
            file: 512 * MIB,
        }
    }
}

impl WriteLimits {
    /// One still picture: 1 MiB to 50,000,000 bytes.
    pub fn with_still(mut self, bytes: u64) -> Self {
        self.still = bytes.clamp(MIB, crate::asset::STILL_CEILING);
        self
    }

    /// One piece of animated art: 1 MiB to 256 MiB.
    pub fn with_animated(mut self, bytes: u64) -> Self {
        self.animated = bytes.clamp(MIB, crate::asset::ANIMATED_CEILING);
        self
    }

    /// One PDF: 1 MiB to 256 MiB.
    pub fn with_pdf(mut self, bytes: u64) -> Self {
        self.pdf = bytes.clamp(MIB, crate::asset::PDF_CEILING);
        self
    }

    /// Any other item: 64 KiB to 128 MiB.
    pub fn with_other(mut self, bytes: u64) -> Self {
        self.other = bytes.clamp(64 * 1024, crate::asset::OTHER_CEILING);
        self
    }

    /// The whole file: 16 MiB to 1 GiB.
    pub fn with_file(mut self, bytes: u64) -> Self {
        self.file = bytes.clamp(16 * MIB, 1024 * MIB);
        self
    }

    /// The same settings, with the whole file held to at most `bytes`, even
    /// below the lowest a person can set.
    #[cfg(feature = "files")]
    pub(crate) fn at_most(mut self, bytes: u64) -> Self {
        self.file = self.file.min(bytes);
        self
    }

    /// The still-picture setting.
    pub fn still(&self) -> u64 {
        self.still
    }

    /// The animated-art setting.
    pub fn animated(&self) -> u64 {
        self.animated
    }

    /// The PDF setting.
    pub fn pdf(&self) -> u64 {
        self.pdf
    }

    /// The setting for other items.
    pub fn other(&self) -> u64 {
        self.other
    }

    /// The whole-file setting.
    pub fn file(&self) -> u64 {
        self.file
    }
}

/// Why nothing usable was written.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    /// The manifest is for display only.
    #[error("the .meedyameta file is read-only: {0}")]
    ReadOnly(Reason),
    /// A reader would refuse the result.
    #[error("the result would be refused when read: {0}")]
    Refused(Reason),
    /// Over the whole-file setting.
    #[error("the file would be {bytes} bytes, more than the setting of {limit}")]
    TooLarge {
        /// Its size.
        bytes: u64,
        /// The setting.
        limit: u64,
    },
    /// The old file is needed for its assets and was not given.
    #[error("the old file is needed to copy its assets")]
    NoSource,
    /// The old file given is not the one that was read.
    #[error("the old file changed since it was read")]
    SourceChanged,
    /// Reading or writing failed. What was written is incomplete.
    #[error("could not write the .meedyameta file: {0}")]
    Io(#[from] io::Error),
}

/// Where in the manifest a value is, as far as writing cares.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Top,
    Assets,
    Asset,
    Other,
}

/// Text held in memory, which fails as soon as it would pass `cap` bytes.
struct Capped {
    out: Vec<u8>,
    cap: u64,
}

impl Write for Capped {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if (self.out.len() + bytes.len()) as u64 > self.cap {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        self.out.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

type Data<'a, W> = dyn FnMut(&Tree, &mut W) -> Result<(), WriteError> + 'a;

fn string<W: Write>(out: &mut W, s: &str) -> io::Result<()> {
    out.write_all(b"\"")?;
    let mut plain = 0;
    for (i, b) in s.bytes().enumerate() {
        let escape = match b {
            b'"' => "\\\"",
            b'\\' => "\\\\",
            b'\n' => "\\n",
            b'\r' => "\\r",
            b'\t' => "\\t",
            0x08 => "\\b",
            0x0C => "\\f",
            0..=0x1F => "",
            _ => continue,
        };
        out.write_all(&s.as_bytes()[plain..i])?;
        if escape.is_empty() {
            write!(out, "\\u{b:04x}")?;
        } else {
            out.write_all(escape.as_bytes())?;
        }
        plain = i + 1;
    }
    out.write_all(&s.as_bytes()[plain..])?;
    out.write_all(b"\"")
}

fn line<W: Write>(out: &mut W, indent: Option<usize>) -> io::Result<()> {
    if let Some(depth) = indent {
        out.write_all(b"\n")?;
        for _ in 0..depth {
            out.write_all(b"  ")?;
        }
    }
    Ok(())
}

/// Writes one value. `indent` is the depth, or `None` for no white space.
/// `data` writes what goes between the quotes of an asset's data.
fn value<W: Write>(
    out: &mut W,
    tree: &Tree,
    place: Place,
    indent: Option<usize>,
    data: &mut Data<'_, W>,
) -> Result<(), WriteError> {
    let deeper = indent.map(|d| d + 1);
    match tree {
        Tree::Null => out.write_all(b"null")?,
        Tree::Bool(b) => write!(out, "{b}")?,
        Tree::Int(n) => write!(out, "{n}")?,
        Tree::Text(s) => string(out, s)?,
        Tree::Data(_) => {
            out.write_all(b"\"")?;
            data(tree, out)?;
            out.write_all(b"\"")?;
        }
        Tree::List(items) => {
            out.write_all(b"[")?;
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.write_all(b",")?;
                }
                line(out, deeper)?;
                value(out, item, Place::Other, deeper, data)?;
            }
            if !items.is_empty() {
                line(out, indent)?;
            }
            out.write_all(b"]")?;
        }
        Tree::Object(members) => {
            out.write_all(b"{")?;
            for (i, (name, item)) in members.iter().enumerate() {
                if i > 0 {
                    out.write_all(b",")?;
                }
                line(out, deeper)?;
                string(out, name)?;
                out.write_all(if indent.is_some() { b": " } else { b":" })?;
                let below = match place {
                    Place::Top if name == "assets" => Place::Assets,
                    Place::Assets => Place::Asset,
                    _ => Place::Other,
                };
                // Data added in memory is text, and is data all the same.
                if place == Place::Asset && name == "data" && matches!(item, Tree::Text(_)) {
                    out.write_all(b"\"")?;
                    data(item, out)?;
                    out.write_all(b"\"")?;
                } else {
                    value(out, item, below, deeper, data)?;
                }
            }
            if !members.is_empty() {
                line(out, indent)?;
            }
            out.write_all(b"}")?;
        }
    }
    Ok(())
}

/// Copies one data string from the old file, checking that it is one.
fn copy<S: Read + Seek, W: Write>(old: &mut S, span: Span, out: &mut W) -> Result<(), WriteError> {
    let changed = |e: io::Error| match e.kind() {
        io::ErrorKind::UnexpectedEof => WriteError::SourceChanged,
        _ => WriteError::Io(e),
    };
    let mut quote = [0];
    old.seek(SeekFrom::Start(
        span.start.checked_sub(1).ok_or(WriteError::SourceChanged)?,
    ))?;
    old.read_exact(&mut quote).map_err(changed)?;
    if quote != *b"\"" {
        return Err(WriteError::SourceChanged);
    }
    let mut buffer = vec![0; 64 * 1024];
    let mut left = span.len;
    let mut escaped = false;
    let (mut at, mut non_ascii) = (0, 0);
    while left > 0 {
        let want = left.min(buffer.len() as u64) as usize;
        old.read_exact(&mut buffer[..want]).map_err(changed)?;
        for &b in &buffer[..want] {
            if b < 0x20 || (b == b'"' && !escaped) {
                return Err(WriteError::SourceChanged);
            }
            if b >= 0x80 {
                non_ascii = mix_non_ascii(non_ascii, at, b);
            }
            at += 1;
            escaped = !escaped && b == b'\\';
        }
        out.write_all(&buffer[..want])?;
        left -= want as u64;
    }
    old.read_exact(&mut quote).map_err(changed)?;
    // Non-ASCII that was there when read is copied as it was (that item is
    // unavailable, the rest is not); any other is a change.
    if quote != *b"\"" || escaped || non_ascii != span.non_ascii {
        return Err(WriteError::SourceChanged);
    }
    Ok(())
}

impl Manifest {
    /// The limits used when adding items and writing.
    pub fn write_limits(&self) -> WriteLimits {
        self.write_limits
    }

    /// Sets them.
    pub fn set_write_limits(&mut self, limits: WriteLimits) {
        self.write_limits = limits;
    }

    /// The text without the asset data, and how long that data is.
    /// Stops with an I/O error of kind `OutOfMemory` once past `cap` bytes.
    fn skeleton(&self, indent: Option<usize>, cap: u64) -> Result<(Vec<u8>, u64), WriteError> {
        let mut out = Capped {
            out: Vec::new(),
            cap,
        };
        let mut data = 0u64;
        let root = Tree::Object(self.root.clone());
        value(&mut out, &root, Place::Top, indent, &mut |tree, _| {
            data += match tree {
                Tree::Data(span) => span.len,
                Tree::Text(s) => s.len() as u64,
                _ => 0,
            };
            Ok(())
        })?;
        out.write_all(b"\n")?;
        Ok((out.out, data))
    }

    /// Writes the manifest. `old` is the file it was read from, needed when it
    /// has assets. On an error what was written must be thrown away; this
    /// function never names or replaces a file.
    pub fn write_to<W: Write, S: Read + Seek>(
        &self,
        out: W,
        mut old: Option<S>,
    ) -> Result<(), WriteError> {
        if let ReadState::ReadOnly(reason) = self.state {
            return Err(WriteError::ReadOnly(reason));
        }
        // Indented, unless the white space would break the metadata limit.
        let limits = ScanLimits::default();
        let mut indent = Some(0);
        let (skeleton, data) = match self.skeleton(indent, limits.max_metadata_bytes()) {
            Err(WriteError::Io(e)) if e.kind() == io::ErrorKind::OutOfMemory => {
                indent = None;
                self.skeleton(indent, u64::MAX)?
            }
            other => other?,
        };
        let read_back = scan(skeleton.as_slice(), &limits).map_err(|e| match e {
            ScanError::Refused { reason, .. } => WriteError::Refused(reason),
            ScanError::Io(e) => WriteError::Io(e),
        })?;
        match &read_back {
            Tree::Object(root) => check::manifest(root).map_err(WriteError::Refused)?,
            _ => return Err(WriteError::Refused(Reason::NotMeedyameta)),
        }
        let bytes = skeleton.len() as u64 + data;
        let limit = self.write_limits.file();
        if bytes > limit {
            return Err(WriteError::TooLarge { bytes, limit });
        }
        if let Some(old) = old.as_mut() {
            if self.source_len != 0 && old.seek(SeekFrom::End(0))? != self.source_len {
                return Err(WriteError::SourceChanged);
            }
        }

        let mut out = BufWriter::new(out);
        let root = Tree::Object(self.root.clone());
        value(&mut out, &root, Place::Top, indent, &mut |tree, out| {
            match tree {
                Tree::Data(span) => copy(old.as_mut().ok_or(WriteError::NoSource)?, *span, out)?,
                // Base64 made here; nothing in it needs escaping.
                Tree::Text(s) => out.write_all(s.as_bytes())?,
                _ => {}
            }
            Ok(())
        })?;
        out.write_all(b"\n")?;
        out.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_past_its_cap_is_given_up_early() {
        let generator = crate::Generator {
            app: "a".into(),
            version: None,
            build: None,
        };
        let written = crate::Timestamp::parse("2030-01-02T03:04:05Z").unwrap();
        let m = Manifest::new(generator, written);
        let whole = m.skeleton(Some(0), u64::MAX).unwrap().0.len() as u64;
        assert!(m.skeleton(Some(0), whole).is_ok());
        assert!(matches!(
            m.skeleton(Some(0), whole - 1),
            Err(WriteError::Io(e)) if e.kind() == io::ErrorKind::OutOfMemory
        ));
    }
}
