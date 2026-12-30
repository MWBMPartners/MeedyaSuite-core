// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! What a container itself says about a track, kept exactly as stored.

use serde::{Deserialize, Serialize};

/// How a container names one of its tracks.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "scheme", rename_all = "snake_case")]
#[non_exhaustive]
pub enum NativeTrackId {
    /// MP4/MOV `track_ID` (not 0).
    Mp4 {
        /// The `track_ID`.
        track_id: u32,
    },
    /// Matroska/WebM `TrackUID` (not 0), written in JSON as decimal text so
    /// the full 64-bit range is exact in every reader. Reading refuses "0"
    /// and any leading zero.
    Matroska {
        /// The `TrackUID`.
        #[serde(with = "u64_text")]
        track_uid: u64,
    },
    /// MPEG transport stream program and packet identifier.
    MpegTs {
        /// Program number.
        program_number: u16,
        /// Packet identifier, at most `0x1FFF`.
        pid: u16,
    },
    /// An HLS or DASH rendition name, 1 to 1,024 bytes.
    Rendition {
        /// The name.
        id: String,
    },
}

impl NativeTrackId {
    /// Longest rendition name, in bytes.
    pub const MAX_RENDITION_BYTES: usize = 1024;

    /// True when the value follows the rules for its scheme.
    pub fn is_valid(&self) -> bool {
        match self {
            Self::Mp4 { track_id } => *track_id != 0,
            Self::Matroska { track_uid } => *track_uid != 0,
            Self::MpegTs { pid, .. } => *pid <= 0x1FFF,
            Self::Rendition { id } => (1..=Self::MAX_RENDITION_BYTES).contains(&id.len()),
        }
    }
}

mod u64_text {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &u64, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(v)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        let text = String::deserialize(d)?;
        // One spelling per value, 1 or more: no leading zero (so no "0"
        // and no "007"), no sign, no spaces.
        if text.is_empty() || text.starts_with('0') || !text.bytes().all(|b| b.is_ascii_digit()) {
            return Err(serde::de::Error::custom(
                "expected a number of 1 or more as decimal text without a leading zero",
            ));
        }
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// An MP4/MOV track header (`tkhd`) exactly as stored. Never "tidied": a
/// negative `layer` or an odd matrix is kept as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Mp4TrackHeader {
    /// The 24 flag bits. `0x1` = enabled, `0x2` = in movie.
    pub flags: u32,
    /// Front-to-back number; in MP4 a lower number is in front. Ties allowed.
    pub layer: i16,
    /// Alternates number; 0 means no group.
    pub alternate_group: i16,
    /// The nine matrix numbers (16.16 fixed point except the last column, 2.30).
    pub matrix: [i32; 9],
    /// Stored width (16.16 fixed point).
    pub width: u32,
    /// Stored height (16.16 fixed point).
    pub height: u32,
}

impl Mp4TrackHeader {
    /// The identity matrix as stored.
    pub const IDENTITY_MATRIX: [i32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];

    /// Builds a header from raw stored values.
    pub fn new(
        flags: u32,
        layer: i16,
        alternate_group: i16,
        matrix: [i32; 9],
        width: u32,
        height: u32,
    ) -> Self {
        Self {
            flags,
            layer,
            alternate_group,
            matrix,
            width,
            height,
        }
    }

    /// Flag `0x1`.
    pub fn is_enabled(&self) -> bool {
        self.flags & 0x1 != 0
    }

    /// Flag `0x2`.
    pub fn is_in_movie(&self) -> bool {
        self.flags & 0x2 != 0
    }
}

/// A value from some other container, kept as text with its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RawField {
    /// Field name (for example `StereoMode`).
    pub name: String,
    /// Field value as text.
    pub value: String,
}

impl RawField {
    /// Builds a raw field.
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
        }
    }
}

/// Where a group or composition came from, and so whether to act on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Provenance {
    /// Stated by the file's own container fields.
    Native,
    /// Worked out from container fields by a documented translation.
    Translated,
    /// Stored by MeedyaSuite's own record.
    Meedya,
    /// A record of what was found; not an instruction.
    Archival,
    /// Origin not known; not an instruction.
    Unknown,
}

impl Provenance {
    /// False for `Archival` and `Unknown`: records, not instructions.
    pub fn is_actionable(&self) -> bool {
        matches!(self, Self::Native | Self::Translated | Self::Meedya)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_uid_is_text_and_exact() {
        let id = NativeTrackId::Matroska {
            track_uid: u64::MAX,
        };
        let j = serde_json::to_string(&id).unwrap();
        assert_eq!(
            j,
            r#"{"scheme":"matroska","track_uid":"18446744073709551615"}"#
        );
        assert_eq!(serde_json::from_str::<NativeTrackId>(&j).unwrap(), id);
        assert!(serde_json::from_str::<NativeTrackId>(
            r#"{"scheme":"matroska","track_uid":18446744073709551615}"#
        )
        .is_err());
        assert!(serde_json::from_str::<NativeTrackId>(
            r#"{"scheme":"matroska","track_uid":"18446744073709551616"}"#
        )
        .is_err());
        assert!(
            serde_json::from_str::<NativeTrackId>(r#"{"scheme":"matroska","track_uid":"+1"}"#)
                .is_err()
        );
    }

    #[test]
    fn validity() {
        assert!(!NativeTrackId::Mp4 { track_id: 0 }.is_valid());
        assert!(NativeTrackId::Mp4 { track_id: 1 }.is_valid());
        assert!(!NativeTrackId::Matroska { track_uid: 0 }.is_valid());
        assert!(NativeTrackId::MpegTs {
            program_number: 1,
            pid: 0x1FFF
        }
        .is_valid());
        assert!(!NativeTrackId::MpegTs {
            program_number: 1,
            pid: 0x2000
        }
        .is_valid());
        assert!(!NativeTrackId::Rendition { id: String::new() }.is_valid());
        assert!(NativeTrackId::Rendition {
            id: "x".repeat(1024)
        }
        .is_valid());
        assert!(!NativeTrackId::Rendition {
            id: "x".repeat(1025)
        }
        .is_valid());
    }

    #[test]
    fn header_extremes_survive_and_only_two_flags_are_read() {
        let h = Mp4TrackHeader::new(
            0x0000_0007,
            -32768,
            32767,
            [i32::MIN, i32::MAX, -1, 0, 1, 2, 3, 4, i32::MIN],
            u32::MAX,
            0,
        );
        let back: Mp4TrackHeader =
            serde_json::from_str(&serde_json::to_string(&h).unwrap()).unwrap();
        assert_eq!(back, h);
        assert!(h.is_enabled() && h.is_in_movie());
        let h8 = Mp4TrackHeader::new(0x8, 0, 0, Mp4TrackHeader::IDENTITY_MATRIX, 0, 0);
        assert!(!h8.is_enabled() && !h8.is_in_movie());
    }

    #[test]
    fn provenance_actionable() {
        assert!(Provenance::Native.is_actionable());
        assert!(Provenance::Translated.is_actionable());
        assert!(Provenance::Meedya.is_actionable());
        assert!(!Provenance::Archival.is_actionable());
        assert!(!Provenance::Unknown.is_actionable());
    }
}
