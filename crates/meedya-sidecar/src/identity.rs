// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Which media file is which: the identity of draft specification section 6.2,
//! the `sha256-ht4m` fingerprint (14.2) and the name of the sidecar (4).

use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::manifest::{member, text_of};
use crate::tree::Tree;

/// The name of the algorithm [`fingerprint_ht4m`] uses.
pub const HT4M: &str = "sha256-ht4m";

/// Files up to this size are hashed whole.
const WHOLE: u64 = 8 << 20;

/// A digest and the name of how it was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fingerprint {
    /// Compared only between equal names.
    pub algorithm: String,
    /// For `sha256-ht4m`, 64 lower-case hex digits.
    pub value: String,
}

impl Fingerprint {
    /// Whether the value has the form its algorithm gives. Only our own form
    /// is known; one that does not have it never matches anything.
    pub(crate) fn is_well_formed(&self) -> bool {
        self.algorithm != HT4M || crate::check::is_lower_hex(&self.value, 64)
    }

    /// A `sha256-ht4m` fingerprint from the bytes [`fingerprint_ht4m`] gives.
    pub fn ht4m(digest: [u8; 32]) -> Self {
        Self {
            algorithm: HT4M.to_owned(),
            value: crate::asset::hex(&digest),
        }
    }
}

/// What identifies one media file. The modification date is never used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaIdentity {
    /// The name with its ending, no folder.
    pub file_name: String,
    /// `matroska`, `webm`, `mp4`, `mov`, or another short lower-case name.
    pub container: String,
    /// The exact size.
    pub size_bytes: u64,
    /// Whole nanoseconds, or `None` when no probe can say.
    pub duration_ns: Option<u64>,
    /// The fingerprint.
    pub fingerprint: Fingerprint,
    /// SHA-256 of the whole file, lower-case hex, when it has just been read.
    pub sha256: Option<String>,
    /// Matroska SegmentUID, 32 lower-case hex digits.
    pub segment_uid: Option<String>,
    /// A digest of the packets. Core never computes one; it only compares.
    pub content_digest: Option<Fingerprint>,
    /// The `streams` list, descriptive only.
    pub streams: Option<Tree>,
}

impl MediaIdentity {
    /// An identity with only the required parts.
    pub fn new(
        file_name: impl Into<String>,
        container: impl Into<String>,
        size_bytes: u64,
        duration_ns: Option<u64>,
        fingerprint: Fingerprint,
    ) -> Self {
        Self {
            file_name: file_name.into(),
            container: container.into(),
            size_bytes,
            duration_ns,
            fingerprint,
            sha256: None,
            segment_uid: None,
            content_digest: None,
            streams: None,
        }
    }

    /// Reads a `media` object. `None` when a required part is missing.
    pub(crate) fn from_tree(tree: &Tree) -> Option<Self> {
        let Tree::Object(m) = tree else {
            return None;
        };
        let text = |name| text_of(member(m, name)).map(str::to_owned);
        let fingerprint = |name| {
            let f = member(m, name)?;
            Some(Fingerprint {
                algorithm: text_of(f.get("algorithm"))?.to_owned(),
                value: text_of(f.get("value"))?.to_owned(),
            })
        };
        Some(Self {
            file_name: text("fileName")?,
            container: text("container")?,
            size_bytes: number(member(m, "sizeBytes"))?,
            duration_ns: match member(m, "durationNs")? {
                Tree::Null => None,
                other => Some(number(Some(other))?),
            },
            fingerprint: fingerprint("fingerprint")?,
            sha256: text("sha256"),
            segment_uid: text("segmentUid"),
            content_digest: fingerprint("contentDigest"),
            streams: member(m, "streams").cloned(),
        })
    }

    /// The `media` object, members in the order of section 6.2.
    pub(crate) fn to_tree(&self) -> Tree {
        let text = |s: &str| Tree::Text(s.to_owned());
        // A number past the format's integers is refused when written.
        let int = |n: u64| Tree::Int(i64::try_from(n).unwrap_or(i64::MAX));
        let fingerprint = |f: &Fingerprint| {
            Tree::Object(vec![
                ("algorithm".into(), text(&f.algorithm)),
                ("value".into(), text(&f.value)),
            ])
        };
        let mut m = vec![
            ("fileName".into(), text(&self.file_name)),
            ("container".into(), text(&self.container)),
            ("sizeBytes".into(), int(self.size_bytes)),
            (
                "durationNs".into(),
                self.duration_ns.map_or(Tree::Null, int),
            ),
            ("fingerprint".into(), fingerprint(&self.fingerprint)),
        ];
        if let Some(s) = &self.sha256 {
            m.push(("sha256".into(), text(s)));
        }
        if let Some(s) = &self.segment_uid {
            m.push(("segmentUid".into(), text(s)));
        }
        if let Some(f) = &self.content_digest {
            m.push(("contentDigest".into(), fingerprint(f)));
        }
        if let Some(s) = &self.streams {
            m.push(("streams".into(), s.clone()));
        }
        Tree::Object(m)
    }
}

fn number(value: Option<&Tree>) -> Option<u64> {
    match value {
        Some(Tree::Int(n)) => u64::try_from(*n).ok(),
        _ => None,
    }
}

/// The `sha256-ht4m` fingerprint of a media file of `size` bytes: SHA-256 over
/// the size as 8 big-endian bytes, then the whole file when it is 8 MiB or
/// smaller, else its first and last 4 MiB. Reads at most 8 MiB.
///
/// A file shorter than `size` is an [`io::ErrorKind::UnexpectedEof`] error.
pub fn fingerprint_ht4m<R: Read + Seek>(r: &mut R, size: u64) -> io::Result<[u8; 32]> {
    let mut hash = Sha256::new();
    hash.update(size.to_be_bytes());
    let parts = if size <= WHOLE {
        vec![(0, size)]
    } else {
        vec![(0, WHOLE / 2), (size - WHOLE / 2, WHOLE / 2)]
    };
    let mut buffer = vec![0; 64 * 1024];
    for (start, mut left) in parts {
        r.seek(SeekFrom::Start(start))?;
        while left > 0 {
            let want = left.min(buffer.len() as u64) as usize;
            r.read_exact(&mut buffer[..want])?;
            hash.update(&buffer[..want]);
            left -= want as u64;
        }
    }
    Ok(hash.finalize().into())
}

/// The sidecar name of a media file: its name without the ending, plus
/// `.meedyameta`. The ending is from the last dot, when that dot is not the
/// first character. `None` when `media_file_name` is not a bare file name.
pub fn sidecar_name_for(media_file_name: &OsStr) -> Option<OsString> {
    let path = Path::new(media_file_name);
    if path.file_name() != Some(media_file_name) {
        return None;
    }
    let mut name = path.file_stem()?.to_os_string();
    name.push(".meedyameta");
    Some(name)
}
