// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License.
//
// Common/standard metadata tag key definitions.
// These are industry-standard tag names recognised by popular players
// and tag editors (MusicBrainz Picard, Mp3tag, foobar2000, beets).

use serde::{Deserialize, Serialize};

use crate::names;

/// Standard namespace aliases used across MeedyaSuite.
pub const STANDARD_NAMESPACES: &[(&str, &str)] =
    &[("itunes", "com.apple.iTunes"), ("meedya", "MeedyaMeta")];

/// Well-known metadata tag identifiers.
///
/// These are the canonical tag names recognised by industry-standard
/// tools. Each variant includes the common freeform atom name and
/// equivalent names in other tagging systems.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum CommonTag {
    // --- Core identifiers ---
    /// International Standard Recording Code
    Isrc,
    /// Universal Product Code (barcode)
    Upc,
    /// MusicBrainz Recording ID
    MusicBrainzRecordingId,
    /// MusicBrainz Release ID
    MusicBrainzReleaseId,
    /// AcoustID fingerprint identifier
    AcoustId,
    /// Chromaprint fingerprint used for the AcoustID lookup
    AcoustIdFingerprint,

    // --- Basic metadata ---
    Title,
    Artist,
    AlbumArtist,
    Album,
    Genre,
    Year,
    TrackNumber,
    DiscNumber,
    TotalTracks,
    TotalDiscs,
    Composer,
    Comment,

    // --- Extended metadata ---
    Label,
    Copyright,
    ReleaseDate,
    Compilation,
    Lyrics,
    Description,
    Encoder,

    // --- ReplayGain ---
    ReplayGainTrackGain,
    ReplayGainTrackPeak,
    ReplayGainAlbumGain,
    ReplayGainAlbumPeak,
    ReplayGainReferenceLoudness,

    // --- Catalog / IDs (promoted to first-class) ---
    /// Label's release catalog code (e.g. `SCR-001`). Widely supported by
    /// Mp3tag, MusicBrainz Picard, foobar2000, beets.
    CatalogNumber,
    /// EAN/UPC barcode — separate from `Upc` so callers expecting the
    /// industry-canonical `BARCODE` tag name find it.
    Barcode,
    /// Original release date (for re-releases / remasters) — when the
    /// original was released vs. `ReleaseDate` which refers to this
    /// pressing's date.
    OriginalDate,
}

impl CommonTag {
    /// The standard freeform atom name for MP4/M4A containers
    /// (used in `com.apple.iTunes` namespace).
    pub fn itunes_atom_name(&self) -> &'static str {
        match self {
            Self::Isrc => "ISRC",
            Self::Upc => "UPC",
            Self::MusicBrainzRecordingId => "MusicBrainz Track Id",
            Self::MusicBrainzReleaseId => "MusicBrainz Album Id",
            Self::AcoustId => names::ACOUSTID_ID,
            Self::AcoustIdFingerprint => names::ACOUSTID_FINGERPRINT,
            Self::Title => "TITLE",
            Self::Artist => "ARTIST",
            Self::AlbumArtist => "ALBUMARTIST",
            Self::Album => "ALBUM",
            Self::Genre => "GENRE",
            Self::Year => "DATE",
            Self::TrackNumber => "TRACKNUMBER",
            Self::DiscNumber => "DISCNUMBER",
            Self::TotalTracks => "TOTALTRACKS",
            Self::TotalDiscs => "TOTALDISCS",
            Self::Composer => "COMPOSER",
            Self::Comment => "COMMENT",
            Self::Label => "LABEL",
            Self::Copyright => "COPYRIGHT",
            Self::ReleaseDate => "ReleaseDate",
            Self::Compilation => "COMPILATION",
            Self::Lyrics => "LYRICS",
            Self::Description => "DESCRIPTION",
            Self::Encoder => "ENCODER",
            // Lower case in MP4: what foobar2000, Picard and rsgain use.
            Self::ReplayGainTrackGain => names::REPLAYGAIN_TRACK_GAIN,
            Self::ReplayGainTrackPeak => names::REPLAYGAIN_TRACK_PEAK,
            Self::ReplayGainAlbumGain => names::REPLAYGAIN_ALBUM_GAIN,
            Self::ReplayGainAlbumPeak => names::REPLAYGAIN_ALBUM_PEAK,
            Self::ReplayGainReferenceLoudness => names::REPLAYGAIN_REFERENCE_LOUDNESS,
            Self::CatalogNumber => "CATALOGNUMBER",
            Self::Barcode => "BARCODE",
            Self::OriginalDate => "ORIGINALDATE",
        }
    }

    /// The Vorbis Comment field name (used in FLAC, OGG, Opus).
    pub fn vorbis_comment_name(&self) -> &'static str {
        match self {
            Self::Isrc => "ISRC",
            Self::Upc => "UPC",
            Self::MusicBrainzRecordingId => "MUSICBRAINZ_TRACKID",
            Self::MusicBrainzReleaseId => "MUSICBRAINZ_ALBUMID",
            Self::AcoustId => "ACOUSTID_ID",
            Self::AcoustIdFingerprint => "ACOUSTID_FINGERPRINT",
            Self::Title => "TITLE",
            Self::Artist => "ARTIST",
            Self::AlbumArtist => "ALBUMARTIST",
            Self::Album => "ALBUM",
            Self::Genre => "GENRE",
            Self::Year => "DATE",
            Self::TrackNumber => "TRACKNUMBER",
            Self::DiscNumber => "DISCNUMBER",
            Self::TotalTracks => "TOTALTRACKS",
            Self::TotalDiscs => "TOTALDISCS",
            Self::Composer => "COMPOSER",
            Self::Comment => "COMMENT",
            Self::Label => "LABEL",
            Self::Copyright => "COPYRIGHT",
            Self::ReleaseDate => "DATE",
            Self::Compilation => "COMPILATION",
            Self::Lyrics => "LYRICS",
            Self::Description => "DESCRIPTION",
            Self::Encoder => "ENCODER",
            Self::ReplayGainTrackGain => "REPLAYGAIN_TRACK_GAIN",
            Self::ReplayGainTrackPeak => "REPLAYGAIN_TRACK_PEAK",
            Self::ReplayGainAlbumGain => "REPLAYGAIN_ALBUM_GAIN",
            Self::ReplayGainAlbumPeak => "REPLAYGAIN_ALBUM_PEAK",
            Self::ReplayGainReferenceLoudness => "REPLAYGAIN_REFERENCE_LOUDNESS",
            Self::CatalogNumber => "CATALOGNUMBER",
            Self::Barcode => "BARCODE",
            Self::OriginalDate => "ORIGINALDATE",
        }
    }

    /// The ID3v2 frame ID (used in MP3). Returns the 4-character frame ID
    /// or TXXX descriptor for freeform fields.
    pub fn id3v2_frame(&self) -> &'static str {
        match self {
            Self::Isrc => "TSRC",
            Self::Upc => "TXXX:UPC",
            Self::MusicBrainzRecordingId => "TXXX:MusicBrainz Track Id",
            Self::MusicBrainzReleaseId => "TXXX:MusicBrainz Album Id",
            Self::AcoustId => "TXXX:Acoustid Id",
            Self::AcoustIdFingerprint => "TXXX:Acoustid Fingerprint",
            Self::Title => "TIT2",
            Self::Artist => "TPE1",
            Self::AlbumArtist => "TPE2",
            Self::Album => "TALB",
            Self::Genre => "TCON",
            Self::Year => "TDRC",
            Self::TrackNumber => "TRCK",
            Self::DiscNumber => "TPOS",
            Self::TotalTracks => "TRCK", // encoded as "N/M" in TRCK
            Self::TotalDiscs => "TPOS",  // encoded as "N/M" in TPOS
            Self::Composer => "TCOM",
            Self::Comment => "COMM",
            Self::Label => "TPUB",
            Self::Copyright => "TCOP",
            Self::ReleaseDate => "TDRC",
            Self::Compilation => "TCMP",
            Self::Lyrics => "USLT",
            Self::Description => "COMM",
            Self::Encoder => "TSSE",
            Self::ReplayGainTrackGain => "TXXX:REPLAYGAIN_TRACK_GAIN",
            Self::ReplayGainTrackPeak => "TXXX:REPLAYGAIN_TRACK_PEAK",
            Self::ReplayGainAlbumGain => "TXXX:REPLAYGAIN_ALBUM_GAIN",
            Self::ReplayGainAlbumPeak => "TXXX:REPLAYGAIN_ALBUM_PEAK",
            Self::ReplayGainReferenceLoudness => "TXXX:REPLAYGAIN_REFERENCE_LOUDNESS",
            Self::CatalogNumber => "TXXX:CATALOGNUMBER",
            Self::Barcode => "TXXX:BARCODE",
            Self::OriginalDate => "TDOR",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isrc_across_formats() {
        assert_eq!(CommonTag::Isrc.itunes_atom_name(), "ISRC");
        assert_eq!(CommonTag::Isrc.vorbis_comment_name(), "ISRC");
        assert_eq!(CommonTag::Isrc.id3v2_frame(), "TSRC");
    }

    #[test]
    fn catalog_number_across_formats() {
        assert_eq!(CommonTag::CatalogNumber.itunes_atom_name(), "CATALOGNUMBER");
        assert_eq!(
            CommonTag::CatalogNumber.vorbis_comment_name(),
            "CATALOGNUMBER"
        );
        assert_eq!(CommonTag::CatalogNumber.id3v2_frame(), "TXXX:CATALOGNUMBER");
    }

    #[test]
    fn barcode_across_formats() {
        assert_eq!(CommonTag::Barcode.itunes_atom_name(), "BARCODE");
        assert_eq!(CommonTag::Barcode.vorbis_comment_name(), "BARCODE");
        assert_eq!(CommonTag::Barcode.id3v2_frame(), "TXXX:BARCODE");
    }

    #[test]
    fn original_date_across_formats() {
        assert_eq!(CommonTag::OriginalDate.itunes_atom_name(), "ORIGINALDATE");
        assert_eq!(
            CommonTag::OriginalDate.vorbis_comment_name(),
            "ORIGINALDATE"
        );
        // TDOR is the dedicated ID3v2.4 frame for "original release time".
        assert_eq!(CommonTag::OriginalDate.id3v2_frame(), "TDOR");
    }

    #[test]
    fn promoted_ids_distinct_from_musicbrainz_ids() {
        // CatalogNumber is the label's catalog code (e.g., SCR-001),
        // NOT the MusicBrainz release ID. They should map to different
        // atoms in every format.
        assert_ne!(
            CommonTag::CatalogNumber.itunes_atom_name(),
            CommonTag::MusicBrainzReleaseId.itunes_atom_name()
        );
        assert_ne!(
            CommonTag::CatalogNumber.vorbis_comment_name(),
            CommonTag::MusicBrainzReleaseId.vorbis_comment_name()
        );
        assert_ne!(
            CommonTag::CatalogNumber.id3v2_frame(),
            CommonTag::MusicBrainzReleaseId.id3v2_frame()
        );
    }

    #[test]
    fn replaygain_is_lower_case_in_mp4_only() {
        for tag in [
            CommonTag::ReplayGainTrackGain,
            CommonTag::ReplayGainTrackPeak,
            CommonTag::ReplayGainAlbumGain,
            CommonTag::ReplayGainAlbumPeak,
            CommonTag::ReplayGainReferenceLoudness,
        ] {
            let mp4 = tag.itunes_atom_name();
            assert_eq!(mp4, mp4.to_ascii_lowercase());
            assert_eq!(tag.vorbis_comment_name(), mp4.to_ascii_uppercase());
        }
    }

    #[test]
    fn replaygain_names() {
        assert_eq!(
            CommonTag::ReplayGainTrackGain.vorbis_comment_name(),
            "REPLAYGAIN_TRACK_GAIN"
        );
        assert_eq!(
            CommonTag::ReplayGainTrackGain.id3v2_frame(),
            "TXXX:REPLAYGAIN_TRACK_GAIN"
        );
    }
}
