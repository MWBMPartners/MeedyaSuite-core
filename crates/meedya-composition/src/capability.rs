// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! What each container can hold, as data (issue #161, slice 7).
//!
//! One [`Cell`] for each [`Feature`] and each of the four containers this
//! library plans for (MP4, MOV, Matroska, WebM). Every cell says, in
//! separate columns that are **never worked out from each other**:
//!
//! - `holds`: what the **format** can hold ([`Holds`]);
//! - `recognise`, `preserve`, `inspect`, `author`, `execute`: what **this
//!   library** does ([`Level`]). *Recognise*: our reader notices it.
//!   *Preserve*: its raw value is kept. *Inspect*: it becomes a model value.
//!   *Author*: we write it: `Partial` for what `mp4_save` changes in MP4 and
//!   MOV header fields (issue #171), `No` everywhere else.
//!   *Execute*: a player obeys it, which is `NotMeasured` in every cell
//!   because no player has been tested.
//!
//! Each cell also names its [`Evidence`]: a standard, a measurement (none
//! exists yet), or "unverified" where the text is not available (the
//! ISO/IEC 14496-12 text is paid, so every MP4 cell resting on it says so).
//!
//! The table never says a player works. Raise [`CAPABILITY_VERSION`] whenever
//! a cell or a rule that uses the table changes.

use serde::{Deserialize, Serialize};

/// The version of the table and of the rules that read it. Raise it whenever
/// a cell or a rule in the planner changes.
pub const CAPABILITY_VERSION: u32 = 2;

/// A container this library can plan for. `Mp4` and `Mov` are the *ISO
/// family*; `Matroska` and `WebM` the *Matroska family*.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Container {
    /// MP4 (ISO base media file).
    Mp4,
    /// QuickTime MOV.
    Mov,
    /// Matroska (`.mkv`).
    Matroska,
    /// WebM (the Matroska subset).
    #[serde(rename = "webm")]
    WebM,
    /// Anything else: nothing can be planned for it.
    Other(String),
}

impl Container {
    /// True for MP4 and MOV.
    pub fn is_iso(&self) -> bool {
        matches!(self, Self::Mp4 | Self::Mov)
    }
    /// True for Matroska and WebM.
    pub fn is_matroska_family(&self) -> bool {
        matches!(self, Self::Matroska | Self::WebM)
    }
}

/// A wanted output container, and optionally a profile or brand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Target {
    /// The container.
    pub container: Container,
    /// A profile or brand: recorded, never interpreted in version 1 (a
    /// warning says so).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
}

impl Target {
    /// A target with no profile.
    pub fn new(container: Container) -> Self {
        Self {
            container,
            profile: None,
        }
    }
}

/// What the **format** can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Holds {
    /// It has its own place for this.
    Native,
    /// Only part of it fits.
    Subset,
    /// It may have a place, but there is no checked mapping.
    NotMapped,
    /// It has no place for this.
    No,
}

/// What **this library** does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Level {
    /// Fully.
    Yes,
    /// In part.
    Partial,
    /// Not at all.
    No,
    /// No measurement exists.
    NotMeasured,
}

/// Where a cell's entry comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Evidence {
    /// A named standard or specification text that was read.
    Standard(&'static str),
    /// A measurement with a named player and version.
    Measured {
        /// The player.
        player: &'static str,
        /// Its version.
        version: &'static str,
    },
    /// A text that could not be read, or a mapping that is not reviewed.
    Unverified(&'static str),
}

/// One thing a container may or may not hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Feature {
    /// Places, order and right-angle turns of pictures.
    Layout,
    /// One picture filling the canvas.
    PlainPicture,
    /// When a view is shown (`shown`).
    ViewSchedule,
    /// Alternates groups of pictures.
    VideoAlternates,
    /// Alternates groups of sound or subtitle tracks.
    CompanionAlternates,
    /// Where a track's media sits on the shared clock.
    TimeMap,
    /// Whether a player may choose a track by itself.
    AutomaticChoice,
    /// A track's language.
    Language,
    /// A track's title.
    Title,
    /// The "original language" mark.
    OriginalFlag,
    /// Accessibility roles (SDH, audio description, forced, commentary).
    Roles,
    /// A sound track standing in for another.
    SoundFallback,
    /// Which subtitle track a sound track goes with (default, forced).
    SubtitleChoice,
    /// Captions (`clcp`).
    Captions,
    /// Any other link.
    OtherLinks,
    /// Both eyes in one picture.
    Packed3d,
    /// One track per eye or plane.
    Planes3d,
    /// One track made of several parts.
    JoinedParts,
    /// Our own record of the layout, beside or inside the file.
    LayoutRecord,
}

impl Feature {
    /// Every feature, in declaration order.
    pub const ALL: [Feature; 19] = [
        Feature::Layout,
        Feature::PlainPicture,
        Feature::ViewSchedule,
        Feature::VideoAlternates,
        Feature::CompanionAlternates,
        Feature::TimeMap,
        Feature::AutomaticChoice,
        Feature::Language,
        Feature::Title,
        Feature::OriginalFlag,
        Feature::Roles,
        Feature::SoundFallback,
        Feature::SubtitleChoice,
        Feature::Captions,
        Feature::OtherLinks,
        Feature::Packed3d,
        Feature::Planes3d,
        Feature::JoinedParts,
        Feature::LayoutRecord,
    ];
}

/// One entry of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Cell {
    /// What is held.
    pub feature: Feature,
    /// By which container.
    pub container: Container,
    /// What the format can hold.
    pub holds: Holds,
    /// Our reader notices it.
    pub recognise: Level,
    /// Its raw value is kept.
    pub preserve: Level,
    /// It becomes a model value.
    pub inspect: Level,
    /// We write it: `Partial` for the MP4 and MOV header fields `mp4_save`
    /// changes (issue #171), else `No`.
    pub author: Level,
    /// A player obeys it: `NotMeasured` in every cell.
    pub execute: Level,
    /// Where this entry comes from.
    pub evidence: Evidence,
    /// The tracker issue this is waiting for, if any.
    pub waiting_for: Option<&'static str>,
}

// --- evidence ---------------------------------------------------------------

const I: Evidence = Evidence::Unverified("ISO/IEC 14496-12 not read");
const Q: Evidence = Evidence::Standard("Apple QuickTime File Format");
const W: Evidence = Evidence::Standard("WebM container guidelines");
const DRAFT_RECORD: Evidence = Evidence::Unverified("draft .meedyameta extension");
const QT_REFS: Evidence = Evidence::Unverified("QuickTime reference types; not in the MP4RA list");

const fn r(text: &'static str) -> Evidence {
    Evidence::Standard(text)
}

// --- levels: recognise, preserve, inspect -----------------------------------

type L3 = (Level, Level, Level);
const YYP: L3 = (Level::Yes, Level::Yes, Level::Partial);
const YYY: L3 = (Level::Yes, Level::Yes, Level::Yes);
const PPP: L3 = (Level::Partial, Level::Partial, Level::Partial);
const PPN: L3 = (Level::Partial, Level::Partial, Level::No);
const NNN: L3 = (Level::No, Level::No, Level::No);

/// One cell. The container is a plain variant, so this stays a `const fn`.
const fn cell(
    feature: Feature,
    container: Container,
    holds: Holds,
    levels: L3,
    evidence: Evidence,
    waiting_for: Option<&'static str>,
) -> Cell {
    Cell {
        feature,
        container,
        holds,
        recognise: levels.0,
        preserve: levels.1,
        inspect: levels.2,
        author: Level::No,
        execute: Level::NotMeasured,
        evidence,
        waiting_for,
    }
}

/// Four cells for one feature: MP4, MOV, Matroska, WebM.
#[allow(clippy::too_many_arguments)]
const fn row(
    feature: Feature,
    holds: [Holds; 4],
    evidence: [Evidence; 4],
    iso: L3,
    mkv: L3,
    waiting: [Option<&'static str>; 4],
) -> [Cell; 4] {
    [
        cell(
            feature,
            Container::Mp4,
            holds[0],
            iso,
            evidence[0],
            waiting[0],
        ),
        cell(
            feature,
            Container::Mov,
            holds[1],
            iso,
            evidence[1],
            waiting[1],
        ),
        cell(
            feature,
            Container::Matroska,
            holds[2],
            mkv,
            evidence[2],
            waiting[2],
        ),
        cell(
            feature,
            Container::WebM,
            holds[3],
            mkv,
            evidence[3],
            waiting[3],
        ),
    ]
}

use Holds::{Native as N, No as X, NotMapped as M, Subset as S};

const T170: Option<&str> = Some("#170");
const T180: Option<&str> = Some("#180");
const T185: Option<&str> = Some("#185");
const NONE: Option<&str> = None;

static TABLE: [[Cell; 4]; 19] = [
    row(
        Feature::Layout,
        [N, N, X, X],
        [I, Q, r("RFC 9559 section 18.8"), W],
        YYP,
        NNN,
        [NONE, NONE, T170, T170],
    ),
    row(
        Feature::PlainPicture,
        [N, N, N, N],
        [I, Q, r("RFC 9559 section 5.1.4.1.28.12"), W],
        YYP,
        YYP,
        [NONE, NONE, NONE, NONE],
    ),
    row(
        Feature::ViewSchedule,
        [M, M, X, X],
        [I, Q, r("RFC 9559 section 18.8"), W],
        NNN,
        NNN,
        [T170, T170, T170, T170],
    ),
    row(
        Feature::VideoAlternates,
        [N, N, X, X],
        [I, Q, r("RFC 9559 section 18"), W],
        YYY,
        NNN,
        [NONE, NONE, T170, T170],
    ),
    row(
        Feature::CompanionAlternates,
        [N, N, X, X],
        [I, Q, r("RFC 9559 section 18"), W],
        YYY,
        NNN,
        [NONE, NONE, T170, T170],
    ),
    row(
        Feature::TimeMap,
        [S, S, S, S],
        [I, Q, r("RFC 9559 section 11.2"), W],
        YYP,
        NNN,
        [NONE, NONE, NONE, NONE],
    ),
    row(
        Feature::AutomaticChoice,
        [N, N, N, N],
        [I, Q, r("RFC 9559 section 18.1"), W],
        YYY,
        YYY,
        [NONE, NONE, NONE, NONE],
    ),
    row(
        Feature::Language,
        [N, N, N, S],
        [I, Q, r("RFC 9559 section 12"), W],
        YYP,
        YYY,
        [NONE, NONE, NONE, NONE],
    ),
    row(
        Feature::Title,
        [M, M, N, N],
        [I, Q, r("RFC 9559 section 5.1.4.1.18"), W],
        NNN,
        YYY,
        [T180, T180, NONE, NONE],
    ),
    row(
        Feature::OriginalFlag,
        [X, X, N, X],
        [I, Q, r("RFC 9559 section 18.6"), W],
        NNN,
        YYY,
        [NONE, NONE, NONE, NONE],
    ),
    row(
        Feature::Roles,
        [S, S, S, S],
        [I, Q, r("RFC 9559 sections 18.2 to 18.7"), W],
        PPP,
        YYP,
        [T180, T180, NONE, NONE],
    ),
    row(
        Feature::SoundFallback,
        [S, S, X, X],
        [QT_REFS, Q, r("RFC 9559 section 18"), W],
        YYY,
        NNN,
        [NONE, NONE, T170, T170],
    ),
    row(
        Feature::SubtitleChoice,
        [S, S, X, X],
        [QT_REFS, Q, r("RFC 9559 section 18"), W],
        YYY,
        NNN,
        [NONE, NONE, T170, T170],
    ),
    row(
        Feature::Captions,
        [S, S, X, X],
        [QT_REFS, Q, r("RFC 9559 section 18"), W],
        YYY,
        NNN,
        [NONE, NONE, T170, T170],
    ),
    row(
        Feature::OtherLinks,
        [X, X, X, X],
        [I, Q, r("RFC 9559 section 18"), W],
        PPN,
        NNN,
        [T170, T170, T170, T170],
    ),
    row(
        Feature::Packed3d,
        [M, M, N, S],
        [I, Q, r("RFC 9559 section 5.1.4.1.28.3"), W],
        NNN,
        YYY,
        [NONE, NONE, NONE, NONE],
    ),
    row(
        Feature::Planes3d,
        [X, X, N, X],
        [I, Q, r("RFC 9559 section 18.8"), W],
        NNN,
        YYY,
        [T185, T185, NONE, T185],
    ),
    row(
        Feature::JoinedParts,
        [X, X, N, X],
        [I, Q, r("RFC 9559 section 18.8"), W],
        NNN,
        YYY,
        [NONE, NONE, NONE, NONE],
    ),
    row(
        Feature::LayoutRecord,
        [S, S, S, S],
        [DRAFT_RECORD, DRAFT_RECORD, DRAFT_RECORD, DRAFT_RECORD],
        NNN,
        NNN,
        [T170, T170, T170, T170],
    ),
];

/// The features whose MP4 and MOV header fields `mp4_save` writes, in part
/// (issue #171): position, size and layer; flags `0x1` and `0x2`; the picture
/// alternates number. Nothing of sound or subtitle groups.
const AUTHORED_ISO: [Feature; 4] = [
    Feature::Layout,
    Feature::PlainPicture,
    Feature::VideoAlternates,
    Feature::AutomaticChoice,
];

/// Every cell: 19 features times four containers, feature by feature.
pub fn capabilities() -> &'static [Cell] {
    static FLAT: std::sync::OnceLock<Vec<Cell>> = std::sync::OnceLock::new();
    FLAT.get_or_init(|| {
        let mut cells: Vec<Cell> = TABLE.iter().flat_map(|r| r.iter().cloned()).collect();
        for c in &mut cells {
            if c.container.is_iso() && AUTHORED_ISO.contains(&c.feature) {
                c.author = Level::Partial;
            }
        }
        cells
    })
}

/// The cell for one feature and container. `None` for `Other`.
pub fn capability(feature: Feature, container: &Container) -> Option<&'static Cell> {
    lookup(capabilities(), feature, container)
}

/// Finds a cell in any list of cells (the planner passes its table in, so a
/// test can try a table that holds a layout record).
pub(crate) fn lookup<'a>(
    cells: &'a [Cell],
    feature: Feature,
    container: &Container,
) -> Option<&'a Cell> {
    cells
        .iter()
        .find(|c| c.feature == feature && c.container == *container)
}

// --- codecs -----------------------------------------------------------------

/// A codec, one word each.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Codec {
    /// H.264.
    Avc,
    /// H.265.
    Hevc,
    /// H.266.
    Vvc,
    /// AV1.
    Av1,
    /// VP8.
    Vp8,
    /// VP9.
    Vp9,
    /// MPEG-2 video.
    Mpeg2,
    /// Apple ProRes.
    ProRes,
    /// FFV1.
    Ffv1,
    /// AAC.
    Aac,
    /// Dolby Digital.
    Ac3,
    /// Dolby Digital Plus.
    Eac3,
    /// Apple Lossless.
    Alac,
    /// FLAC.
    Flac,
    /// Opus.
    Opus,
    /// Vorbis.
    Vorbis,
    /// Uncompressed sound.
    Pcm,
    /// DTS.
    Dts,
    /// Dolby TrueHD.
    TrueHd,
    /// MP4 timed text (`tx3g`).
    TimedText,
    /// WebVTT.
    WebVtt,
    /// TTML.
    Ttml,
    /// SubRip text.
    Srt,
    /// Advanced SubStation.
    Ass,
    /// Blu-ray picture subtitles.
    Pgs,
    /// DVD picture subtitles.
    VobSub,
    /// Any other, by its stored text.
    Other(String),
}

impl Codec {
    /// The codec for a Matroska `CodecID`, matching the start of the text, so
    /// `A_AAC/MPEG4/LC` is `Aac`. An unknown ID is `Other`.
    pub fn from_matroska_id(id: &str) -> Codec {
        type IdRow = (&'static str, fn() -> Codec);
        const TABLE: &[IdRow] = &[
            ("V_MPEG4/ISO/AVC", || Codec::Avc),
            ("V_MPEGH/ISO/HEVC", || Codec::Hevc),
            ("V_MPEGI/ISO/VVC", || Codec::Vvc),
            ("V_VVC", || Codec::Vvc),
            ("V_AV1", || Codec::Av1),
            ("V_VP8", || Codec::Vp8),
            ("V_VP9", || Codec::Vp9),
            ("V_MPEG2", || Codec::Mpeg2),
            ("V_PRORES", || Codec::ProRes),
            ("V_FFV1", || Codec::Ffv1),
            ("A_AAC", || Codec::Aac),
            ("A_AC3", || Codec::Ac3),
            ("A_EAC3", || Codec::Eac3),
            ("A_ALAC", || Codec::Alac),
            ("A_FLAC", || Codec::Flac),
            ("A_OPUS", || Codec::Opus),
            ("A_VORBIS", || Codec::Vorbis),
            ("A_PCM", || Codec::Pcm),
            ("A_DTS", || Codec::Dts),
            ("A_TRUEHD", || Codec::TrueHd),
            ("S_TEXT/UTF8", || Codec::Srt),
            ("S_TEXT/ASS", || Codec::Ass),
            ("S_TEXT/SSA", || Codec::Ass),
            ("S_TEXT/WEBVTT", || Codec::WebVtt),
            ("S_HDMV/PGS", || Codec::Pgs),
            ("S_VOBSUB", || Codec::VobSub),
        ];
        TABLE
            .iter()
            .find(|(p, _)| id.starts_with(p))
            .map(|(_, f)| f())
            .unwrap_or_else(|| Codec::Other(id.to_string()))
    }
}

/// Whether a container holds a codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CodecSupport {
    /// The container's list names it.
    Held(Evidence),
    /// The container's list excludes it (or the container is silent and is a
    /// strict subset, as WebM is).
    NotHeld(Evidence),
    /// Not on the list this library checked: unknown, not "no".
    NotChecked(Evidence),
}

const NOT_CHECKED: Evidence = Evidence::Unverified("not in the lists this library checked");

/// Whether `container` holds `codec`, with the evidence.
pub fn codec_support(codec: &Codec, container: &Container) -> CodecSupport {
    use Codec::*;
    let (held, not_held, ev): (&[Codec], &[Codec], Evidence) = match container {
        Container::Mp4 => (
            &[
                Avc, Hevc, Vvc, Av1, Vp8, Vp9, Ffv1, Aac, Ac3, Eac3, Alac, Flac, Opus, Pcm, Dts,
                TrueHd, TimedText, WebVtt, Ttml,
            ],
            &[Srt, Ass, Pgs, VobSub],
            Evidence::Standard("MP4 Registration Authority sample entries"),
        ),
        Container::Mov => (
            &[Avc, ProRes, Aac, Ac3, Opus, Pcm],
            &[Srt, Ass, Pgs, VobSub],
            Evidence::Standard("Apple QuickTime File Format codec lists"),
        ),
        Container::Matroska => (
            &[
                Avc, Hevc, Vvc, Av1, Vp8, Vp9, Mpeg2, ProRes, Ffv1, Aac, Ac3, Eac3, Alac, Flac,
                Opus, Vorbis, Pcm, Dts, TrueHd, WebVtt, Srt, Ass, Pgs, VobSub,
            ],
            &[TimedText, Ttml],
            Evidence::Standard("Matroska codec list"),
        ),
        Container::WebM => {
            // Only Av1 is unchecked; the rest, `Other` too, is not held.
            return match codec {
                Vp8 | Vp9 | Vorbis | Opus | WebVtt => CodecSupport::Held(W),
                Av1 => CodecSupport::NotChecked(NOT_CHECKED),
                _ => CodecSupport::NotHeld(W),
            };
        }
        Container::Other(_) => return CodecSupport::NotChecked(NOT_CHECKED),
    };
    if held.contains(codec) {
        CodecSupport::Held(ev)
    } else if not_held.contains(codec) {
        CodecSupport::NotHeld(ev)
    } else {
        CodecSupport::NotChecked(NOT_CHECKED)
    }
}
