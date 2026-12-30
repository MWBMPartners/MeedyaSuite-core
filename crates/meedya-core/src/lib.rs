//! # meedya-core
//!
//! Unified re-export crate for the MeedyaSuite shared library.
//!
//! This crate provides a single dependency for MeedyaSuite applications
//! to access all shared functionality:
//!
//! ```toml
//! [dependencies]
//! meedya-core = { git = "https://github.com/MWBMPartners/MeedyaSuite-core", features = ["full"] }
//! ```
//!
//! ## Feature Flags
//!
//! - `metadata` — Tag schemas, lofty tag I/O, tag registry (default)
//! - `codecs` — Audio/video/subtitle codec definitions, FFprobe/MediaInfo
//!   detection, tool-path resolver (default)
//! - `fingerprint` — AcoustID client, ReplayGain analyzer (default)
//! - `audio-analysis` — tempo and musical key detection (opt-in: brings in
//!   the audio decoder and frequency analysis, which a consumer that only
//!   wants tags should not have to compile)
//! - `composition` — PROVISIONAL model of several video tracks in one file
//!   (alternates, picture-in-picture, grids) with exact timing (a time map per
//!   track, a schedule per view; no speed change) and stated links and labels
//!   (which sound or subtitle track goes with which picture; language, roles,
//!   fallback; never inferred); opt-in while its
//!   specification is unreviewed (issue #161)
//! - `composition-isobmff` — read-only MP4/MOV layout reader
//!   (`composition::isobmff`; brand, `mvhd`, `tkhd`, `elst`, `tref`) and the
//!   exact MP4/MOV position translation both ways
//!   (`composition::mp4_translate`) and timing from the edit list
//!   (`composition::mp4_timing`), and the sound and subtitle tracks, languages
//!   and track-reference links of a file (`composition::mp4_links`); opt-in,
//!   part of `full` (issue #161, slices 2 to 5)
//! - `composition-matroska` — read-only Matroska/WebM track facts
//!   (`composition::matroska`: identity, kind, flags, language, name, picture
//!   size, 3D) and their translation to the layout model
//!   (`composition::mkv_translate`); never a layout, group or link; opt-in,
//!   part of `full` (issue #161, slice 6)
//! - `composition-output` — the capability table and output planning
//!   (`composition::capability`, `composition::source_facts`,
//!   `composition::output_plan`): what would happen to every item of a layout
//!   document when written to MP4, MOV, Matroska or WebM (copied, translated,
//!   kept as a record, lost, or needing an encode). Calculation only; no file
//!   is read or written; never says a player works; opt-in, part of `full`
//!   (issue #161, slice 7)
//! - `composition-mp4-save` — stores a planned layout in an MP4/MOV file
//!   (`composition::mp4_save`): only fixed-size header fields change, through
//!   the shared safe save; turns `metadata` on for the save settings; opt-in,
//!   part of `full` (issue #171)
//! - `sidecar` — PROVISIONAL `.meedyameta` companion file (issue #140). So far
//!   the strict JSON scanner, reading, matching, editing and writing a manifest in memory;
//!   opt-in while the format is an unreviewed draft, part of `full`
//! - `sidecar-files` — `sidecar` plus loading, saving and checking that file on
//!   disk (`sidecar::files`), part of `full`
//! - `lyrics` — LRCLIB client, LRC I/O, sidecar + tag-embed writes (default,
//!   pulls in `metadata`)
//! - `providers` — Provider traits, credentials, rate limiter, match scoring,
//!   cover art utilities (default)
//! - `tags-extended` — DJ metadata foundation: `ExtendedTags`, `MusicalKey`,
//!   `CuePoint`, `BeatGrid`, multi-format tag I/O via lofty (default)
//! - `library-import` — Ingest playback bounds + metadata from external
//!   library databases (iTunes XML, CUE sheets) (default)
//! - `check-ffmpeg` — check media files by running the app's FFmpeg (pulls in
//!   `metadata`; not a default)
//! - `db` — MeedyaDB client scaffolding
//! - `keyring` — OS keyring credential storage (pulls in `providers`)
//! - `full` — Everything

#[cfg(feature = "metadata")]
pub use meedya_metadata as metadata;

#[cfg(feature = "codecs")]
pub use meedya_codecs as codecs;

#[cfg(feature = "fingerprint")]
pub use meedya_fingerprint as fingerprint;

#[cfg(feature = "audio-analysis")]
pub use meedya_audio_analysis as audio_analysis;

#[cfg(feature = "composition")]
pub use meedya_composition as composition;

#[cfg(feature = "sidecar")]
pub use meedya_sidecar as sidecar;

#[cfg(feature = "lyrics")]
pub use meedya_lyrics as lyrics;

#[cfg(feature = "providers")]
pub use meedya_providers as providers;

#[cfg(feature = "db")]
pub use meedya_db as db;

#[cfg(feature = "tags-extended")]
pub use meedya_tags_extended as tags_extended;

#[cfg(feature = "library-import")]
pub use meedya_library_import as library_import;

pub mod prelude {
    //! Convenient imports for common types.

    #[cfg(feature = "metadata")]
    pub use meedya_metadata::{CommonTag, IdentifierType, MetadataError, TagRegistry};

    #[cfg(feature = "codecs")]
    pub use meedya_codecs::{
        AudioCodec, ChannelConfig, CodecRegistry, ContainerFormat, SpatialType,
    };

    #[cfg(feature = "providers")]
    pub use meedya_providers::{
        CredentialStore, MetadataProvider, ProviderCapabilities, ProviderRateLimiter,
        ProviderResult, SearchQuery,
    };

    #[cfg(feature = "lyrics")]
    pub use meedya_lyrics::{Lyrics, LyricsProvider, SyncedLine, TrackQuery};

    #[cfg(feature = "audio-analysis")]
    pub use meedya_audio_analysis::{
        AnalysisError, AudioAnalyser, AudioAnalysis, KeyEstimate, TempoEstimate,
    };

    #[cfg(feature = "tags-extended")]
    pub use meedya_tags_extended::{
        BeatGrid, CuePoint, ExtendedTags, KeyMode, LoopPoint, MusicalKey, Note, Source, TagFile,
    };

    #[cfg(feature = "library-import")]
    pub use meedya_library_import::{EntryLocator, ImportReport, LibraryEntry, SourceInfo};
}
