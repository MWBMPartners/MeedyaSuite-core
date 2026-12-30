// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Timing from an MP4/MOV edit list (issue #161, slice 4, issue #166).
//! Feature `isobmff`.
//!
//! Calculation only, from index values the reader already returns: no
//! decoding, no frame numbers (the first and last picture start come from the
//! reader's `PictureTimes`, slice 7 fixes, decision D-058), no sound, no writing of edit
//! lists, no change of speed, no joining of the clocks of two files.
//!
//! One file's composition clock is its **movie** clock (`mvhd` timescale `M`);
//! a track's source clock is its **media** clock (`mdhd` timescale `S`).
//! An edit's length is in movie ticks and its media time in media ticks. A
//! media time of -1 is an empty edit (it delays the track). Only speed 1 is
//! translated; a dwell (speed 0), any other speed, a negative media time and
//! a zero-length edit (except last in a fragmented file) leave the track
//! **untimed, with the reason**, and the composition itself is kept.
//!
//! Always exact: `start` and `source_start` are each kept over one 32-bit
//! timescale, so translation never needs [`crate::TimeError::NotExact`].
//! The provenance is always `Translated`; the raw entries stay in
//! [`Mp4Layout`].
//!
//! Not compared: the `mvhd` and `tkhd` durations (the reader does not return
//! them). Checked at source (Apple QuickTime File Format, 29 December 2026):
//! an edit's duration is in movie units, its media time in media units; -1 is
//! an empty edit; the last edit should not be empty; with no edit list the
//! whole media is used from the start. **From memory, NOT CONFIRMED** (ISO
//! 14496-12 is paid): rate 0 is a dwell; `mvex` in `moov` marks a fragmented
//! file; there, a last edit of length 0 means "the rest"; a duration of all
//! ones means "not known". No player was tested.

use crate::id::{AssetId, TrackId};
use crate::isobmff::{EditEntry, Mp4Layout, VideoTrackFacts};
use crate::mp4_translate::{translate_layout, Mp4Translation, TranslateError};
use crate::native::Provenance;
use crate::rational::Rational;
use crate::time::{TimeMap, TimeSegment};
use crate::validate::MAX_TIME_SECONDS;

/// Which timescale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TimescaleKind {
    /// The movie's (`mvhd`).
    Movie,
    /// The track's media (`mdhd`).
    Media,
}

/// Why a track's timing could not be worked out.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TimeNotTranslated {
    /// No video track has this number.
    #[error("no video track has the number {track_id}")]
    UnknownTrack {
        /// The number.
        track_id: u32,
    },
    /// Two video tracks have this number.
    #[error("two video tracks have the number {track_id}")]
    DuplicateVideoTrackId {
        /// The number.
        track_id: u32,
    },
    /// The track has no `mdhd`, so no media timescale.
    #[error("the track has no media timescale")]
    NoMediaTimescale,
    /// A timescale of 0.
    #[error("a timescale of 0 ({which:?})")]
    ZeroTimescale {
        /// Which one.
        which: TimescaleKind,
    },
    /// An edit list with no entries (it could mean "all" or "nothing").
    #[error("the edit list has no entries")]
    EmptyEditList,
    /// Every entry is an empty edit: nothing plays.
    #[error("the edit list holds only empty edits")]
    OnlyEmptyEdits,
    /// A media time below -1; only -1 has a meaning.
    #[error("entry {entry}: a negative media time other than -1")]
    NegativeMediaTime {
        /// The entry.
        entry: usize,
    },
    /// Rate 0: one picture held. Not translated.
    #[error("entry {entry}: a dwell (rate 0)")]
    Dwell {
        /// The entry.
        entry: usize,
    },
    /// A speed other than 1. Not translated.
    #[error("entry {entry}: a speed other than 1")]
    RateNotOne {
        /// The entry.
        entry: usize,
    },
    /// A length of 0 that is not the last entry of a fragmented file.
    #[error("entry {entry}: a length of 0")]
    ZeroLengthEdit {
        /// The entry.
        entry: usize,
    },
    /// A time beyond ±100,000,000 seconds (`None`: the media's own length).
    #[error("a time is beyond the allowed range")]
    OutOfRange {
        /// The entry, when it came from one.
        entry: Option<usize>,
    },
}

impl TimeNotTranslated {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownTrack { .. } => "unknown_track",
            Self::DuplicateVideoTrackId { .. } => "duplicate_video_track_id",
            Self::NoMediaTimescale => "no_media_timescale",
            Self::ZeroTimescale { .. } => "zero_timescale",
            Self::EmptyEditList => "empty_edit_list",
            Self::OnlyEmptyEdits => "only_empty_edits",
            Self::NegativeMediaTime { .. } => "negative_media_time",
            Self::Dwell { .. } => "dwell",
            Self::RateNotOne { .. } => "rate_not_one",
            Self::ZeroLengthEdit { .. } => "zero_length_edit",
            Self::OutOfRange { .. } => "out_of_range",
        }
    }
}

/// Something odd that did not stop the timing being worked out.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TimingWarning {
    /// An entry reaches past the media's stated length. The map keeps the
    /// length the file states (it is common to be one movie tick too long).
    EditPastMediaEnd {
        /// The entry.
        entry: usize,
    },
    /// The last entry is an empty edit of length above 0.
    TrailingEmptyEdit,
}

impl TimingWarning {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::EditPastMediaEnd { .. } => "edit_past_media_end",
            Self::TrailingEmptyEdit => "trailing_empty_edit",
        }
    }
}

/// One track's time map and what was odd about it.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Mp4Timing {
    /// The map (provenance `Translated`).
    pub time_map: TimeMap,
    /// Warnings, in the order met.
    pub warnings: Vec<TimingWarning>,
}

/// One video track's timing result.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct TrackTiming {
    /// The track.
    pub track: TrackId,
    /// Its timing, or why there is none.
    pub timing: Result<Mp4Timing, TimeNotTranslated>,
}

/// A position translation (slice 3) with the timing of each track.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct TimedTranslation {
    /// The translation; each track's `time_map` is filled where timing
    /// succeeded. It never sets `shown`.
    pub translation: Mp4Translation,
    /// Every video track, in file order.
    pub timings: Vec<TrackTiming>,
}

fn known_duration(t: &VideoTrackFacts, fragmented: bool) -> Option<u64> {
    let d = t.media_duration?;
    let all_ones = match t.mdhd_version {
        Some(0) => u64::from(u32::MAX),
        _ => u64::MAX,
    };
    if d == 0 || d == all_ones || fragmented {
        None
    } else {
        Some(d)
    }
}

fn rat(num: i128, den: u32) -> Option<Rational> {
    Rational::new(i64::try_from(num).ok()?, u64::from(den)).ok()
}

/// Works out the time map of one video track from its edit list.
///
/// # Errors
///
/// A [`TimeNotTranslated`] giving the first fault found.
pub fn track_time_map(layout: &Mp4Layout, track_id: u32) -> Result<Mp4Timing, TimeNotTranslated> {
    let mut found = layout
        .video_tracks
        .iter()
        .filter(|t| t.track_id == track_id);
    let track = found
        .next()
        .ok_or(TimeNotTranslated::UnknownTrack { track_id })?;
    if found.next().is_some() {
        return Err(TimeNotTranslated::DuplicateVideoTrackId { track_id });
    }
    let s = track
        .media_timescale
        .ok_or(TimeNotTranslated::NoMediaTimescale)?;
    if s == 0 {
        return Err(TimeNotTranslated::ZeroTimescale {
            which: TimescaleKind::Media,
        });
    }
    let known = known_duration(track, layout.fragmented);
    let max = i128::from(MAX_TIME_SECONDS);
    let lim_s = max * i128::from(s);
    let zero = Rational::from_integer(0);
    let done = |segments: Vec<TimeSegment>, warnings| Mp4Timing {
        time_map: TimeMap::new(Provenance::Translated, segments),
        warnings,
    };

    let Some(list) = &track.edit_list else {
        let end = match known {
            Some(d) => {
                if i128::from(d) > lim_s {
                    return Err(TimeNotTranslated::OutOfRange { entry: None });
                }
                Some(rat(i128::from(d), s).ok_or(TimeNotTranslated::OutOfRange { entry: None })?)
            }
            None => None,
        };
        return Ok(done(vec![TimeSegment::new(zero, end, zero)], Vec::new()));
    };
    if list.entries.is_empty() {
        return Err(TimeNotTranslated::EmptyEditList);
    }
    let m_scale = layout.movie.timescale;
    if m_scale == 0 {
        return Err(TimeNotTranslated::ZeroTimescale {
            which: TimescaleKind::Movie,
        });
    }
    let lim_m = max * i128::from(m_scale);
    let mut pos: i128 = 0;
    let mut segments = Vec::new();
    let mut warnings = Vec::new();
    let last = list.entries.len() - 1;
    for (i, e) in list.entries.iter().enumerate() {
        let EditEntry {
            segment_duration,
            media_time,
            rate_integer,
            rate_fraction,
        } = *e;
        let d = i128::from(segment_duration);
        let m = i128::from(media_time);
        if m < -1 {
            return Err(TimeNotTranslated::NegativeMediaTime { entry: i });
        }
        if m == -1 {
            pos += d;
            if pos > lim_m {
                return Err(TimeNotTranslated::OutOfRange { entry: Some(i) });
            }
            if i == last && d > 0 {
                warnings.push(TimingWarning::TrailingEmptyEdit);
            }
            continue;
        }
        match (rate_integer, rate_fraction) {
            (0, 0) => return Err(TimeNotTranslated::Dwell { entry: i }),
            (1, 0) => {}
            _ => return Err(TimeNotTranslated::RateNotOne { entry: i }),
        }
        let open = d == 0;
        if open && !(i == last && layout.fragmented) {
            return Err(TimeNotTranslated::ZeroLengthEdit { entry: i });
        }
        if pos + d > lim_m || m > lim_s {
            return Err(TimeNotTranslated::OutOfRange { entry: Some(i) });
        }
        if let Some(dur) = known {
            if m * i128::from(m_scale) + d * i128::from(s) > i128::from(dur) * i128::from(m_scale) {
                warnings.push(TimingWarning::EditPastMediaEnd { entry: i });
            }
        }
        let out_of_range = TimeNotTranslated::OutOfRange { entry: Some(i) };
        let start = rat(pos, m_scale).ok_or(out_of_range.clone())?;
        let end = if open {
            None
        } else {
            Some(rat(pos + d, m_scale).ok_or(out_of_range.clone())?)
        };
        let source_start = rat(m, s).ok_or(out_of_range)?;
        segments.push(TimeSegment::new(start, end, source_start));
        pos += d;
    }
    if segments.is_empty() {
        return Err(TimeNotTranslated::OnlyEmptyEdits);
    }
    Ok(done(segments, warnings))
}

/// Slice 3's position translation plus the timing of every video track.
/// A timing failure does **not** remove the composition: the position is
/// still true and the reason is in `timings`.
///
/// # Errors
///
/// A [`TranslateError`], as [`translate_layout`]; or `InvalidResult` (not
/// expected) if the document with its time maps does not validate.
pub fn translate_layout_with_timing(
    asset: AssetId,
    layout: &Mp4Layout,
) -> Result<TimedTranslation, TranslateError> {
    let mut translation = translate_layout(asset, layout)?;
    let mut timings = Vec::with_capacity(layout.video_tracks.len());
    for t in &layout.video_tracks {
        let id = TrackId::new(format!("track-{}", t.track_id))
            .map_err(|_| TranslateError::InvalidTrackId)?;
        let timing = track_time_map(layout, t.track_id);
        if let Ok(ok) = &timing {
            if let Some(vt) = translation
                .presentation
                .tracks
                .iter_mut()
                .find(|v| v.id == id)
            {
                vt.time_map = Some(ok.time_map.clone());
            }
        }
        timings.push(TrackTiming { track: id, timing });
    }
    let v = translation.presentation.validate();
    if !v.errors.is_empty() {
        return Err(TranslateError::InvalidResult(v.errors));
    }
    Ok(TimedTranslation {
        translation,
        timings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::isobmff::{EditList, MovieHeader};
    use crate::native::Mp4TrackHeader;

    const IDENT: [i32; 9] = Mp4TrackHeader::IDENTITY_MATRIX;
    const ONE: (i16, i16) = (1, 0);

    fn q(s: &str) -> Rational {
        s.parse().unwrap()
    }
    fn seg(a: &str, b: Option<&str>, s: &str) -> TimeSegment {
        TimeSegment::new(q(a), b.map(q), q(s))
    }
    fn edits(v: u8, e: &[(u64, i64, (i16, i16))]) -> EditList {
        EditList {
            version: v,
            entries: e
                .iter()
                .map(|(d, m, (i, f))| EditEntry {
                    segment_duration: *d,
                    media_time: *m,
                    rate_integer: *i,
                    rate_fraction: *f,
                })
                .collect(),
        }
    }
    struct Spec {
        movie: u32,
        media: Option<u32>,
        mdhd_version: Option<u8>,
        duration: Option<u64>,
        list: Option<EditList>,
        fragmented: bool,
    }
    fn spec(m: u32, s: u32, d: u64, list: Option<EditList>) -> Spec {
        Spec {
            movie: m,
            media: Some(s),
            mdhd_version: Some(0),
            duration: Some(d),
            list,
            fragmented: false,
        }
    }
    fn facts(id: u32, sp: &Spec, m: [i32; 9], w: u32, h: u32) -> VideoTrackFacts {
        VideoTrackFacts {
            track_id: id,
            tkhd_version: 0,
            header: Mp4TrackHeader::new(7, 0, 0, m, w, h),
            width: Rational::new(i64::from(w), 65_536).unwrap(),
            height: Rational::new(i64::from(h), 65_536).unwrap(),
            media_timescale: sp.media,
            mdhd_version: sp.mdhd_version,
            media_duration: sp.duration,
            language: None,
            extended_language: None,
            edit_list: sp.list.clone(),
            references: Vec::new(),
            picture_times: None,
        }
    }
    fn layout(movie: u32, fragmented: bool, tracks: Vec<VideoTrackFacts>) -> Mp4Layout {
        Mp4Layout {
            brand: None,
            movie: MovieHeader {
                version: 0,
                timescale: movie,
                matrix: IDENT,
            },
            track_count: tracks.len(),
            video_tracks: tracks,
            other_tracks: Vec::new(),
            unreadable_other_tracks: 0,
            duplicate_track_ids: Vec::new(),
            fragmented,
        }
    }
    fn run(sp: Spec) -> Result<Mp4Timing, TimeNotTranslated> {
        let l = layout(
            sp.movie,
            sp.fragmented,
            vec![facts(1, &sp, IDENT, 1920 << 16, 1080 << 16)],
        );
        track_time_map(&l, 1)
    }
    fn segs(sp: Spec) -> Vec<TimeSegment> {
        run(sp).unwrap().time_map.segments
    }
    fn v1(mut sp: Spec) -> Spec {
        sp.mdhd_version = Some(1);
        if let Some(l) = &mut sp.list {
            l.version = 1;
        }
        sp
    }

    #[test]
    fn rows_1_and_2_no_edit_list() {
        assert_eq!(
            segs(spec(1000, 24000, 240_240, None)),
            vec![seg("0", Some("1001/100"), "0")]
        );
        assert_eq!(segs(spec(1000, 24000, 0, None)), vec![seg("0", None, "0")]);
        // M is not used here
        assert_eq!(
            segs(spec(0, 24000, 240_240, None)),
            vec![seg("0", Some("1001/100"), "0")]
        );
        // the provenance is always Translated
        assert_eq!(
            run(spec(1000, 24000, 0, None)).unwrap().time_map.provenance,
            Provenance::Translated
        );
    }

    #[test]
    fn row_3_late_start() {
        let sp = spec(
            600,
            90000,
            900_000,
            Some(edits(0, &[(300, -1, ONE), (6000, 0, ONE)])),
        );
        let t = run(sp).unwrap();
        assert_eq!(t.time_map.segments, vec![seg("1/2", Some("21/2"), "0")]);
        assert!(t.warnings.is_empty());
    }

    #[test]
    fn row_4_pre_roll() {
        let sp = spec(1000, 90000, 906_906, Some(edits(0, &[(10010, 6006, ONE)])));
        let t = run(sp).unwrap();
        assert_eq!(
            t.time_map.segments,
            vec![seg("0", Some("1001/100"), "1001/15000")]
        );
        assert!(t.warnings.is_empty());
        assert_eq!(t.time_map.start_offset().unwrap(), Some(q("-1001/15000")));
    }

    #[test]
    fn row_5_gap_in_the_middle() {
        let sp = spec(
            1000,
            25000,
            125_000,
            Some(edits(
                0,
                &[(2000, 0, ONE), (1000, -1, ONE), (3000, 50000, ONE)],
            )),
        );
        let t = run(sp).unwrap();
        assert_eq!(
            t.time_map.segments,
            vec![seg("0", Some("2"), "0"), seg("3", Some("6"), "2")]
        );
        assert!(t.warnings.is_empty());
    }

    #[test]
    fn row_6_apples_repeat_example() {
        let sp = spec(
            600,
            100,
            1000,
            Some(edits(0, &[(1200, 0, ONE), (6000, 0, ONE)])),
        );
        let t = run(sp).unwrap();
        assert_eq!(
            t.time_map.segments,
            vec![seg("0", Some("2"), "0"), seg("2", Some("12"), "0")]
        );
        assert!(t.warnings.is_empty());
    }

    #[test]
    fn rows_7_to_10_refused_speeds_and_negative_time() {
        let e = |entries: &[(u64, i64, (i16, i16))]| {
            run(spec(600, 90000, 900_000, Some(edits(0, entries)))).unwrap_err()
        };
        // 7: double speed first (S = 100, D = 1000 as stated)
        let seven = spec(
            600,
            100,
            1000,
            Some(edits(0, &[(600, 0, (2, 0)), (6000, 0, ONE)])),
        );
        assert_eq!(run(seven), Err(TimeNotTranslated::RateNotOne { entry: 0 }));
        // 8: half speed
        assert_eq!(
            e(&[(6000, 0, (0, -32768))]),
            TimeNotTranslated::RateNotOne { entry: 0 }
        );
        // 9: dwell
        assert_eq!(
            e(&[(300, -1, ONE), (600, 0, (0, 0)), (6000, 0, ONE)]),
            TimeNotTranslated::Dwell { entry: 1 }
        );
        // 10: negative media time other than -1
        assert_eq!(
            e(&[(6000, -2, ONE)]),
            TimeNotTranslated::NegativeMediaTime { entry: 0 }
        );
        // near misses: -1 is fine, rate 1 with a stray fraction is not
        assert!(e_ok(&[(6000, -1, ONE), (6000, 0, ONE)]));
        assert_eq!(
            e(&[(6000, 0, (1, 1))]),
            TimeNotTranslated::RateNotOne { entry: 0 }
        );
        assert_eq!(
            e(&[(6000, 0, (-1, 0))]),
            TimeNotTranslated::RateNotOne { entry: 0 }
        );
    }
    fn e_ok(entries: &[(u64, i64, (i16, i16))]) -> bool {
        run(spec(600, 90000, 900_000, Some(edits(0, entries)))).is_ok()
    }

    #[test]
    fn row_11_64_bit_values() {
        let sp = v1(Spec {
            movie: 90000,
            ..spec(
                90000,
                90000,
                13_500_000_000,
                Some(edits(1, &[(4_500_000_000, 8_589_934_592, ONE)])),
            )
        });
        let t = run(sp).unwrap();
        assert_eq!(
            t.time_map.segments,
            vec![seg("0", Some("50000"), "536870912/5625")]
        );
    }

    #[test]
    fn row_12_all_ones_in_media_time_is_a_real_number() {
        let sp = v1(spec(
            1000,
            90000,
            900_000,
            Some(edits(1, &[(1000, 4_294_967_295, ONE)])),
        ));
        let t = run(sp).unwrap();
        assert_eq!(
            t.time_map.segments,
            vec![seg("0", Some("1"), "286331153/6000")]
        );
        assert_eq!(
            t.warnings,
            vec![TimingWarning::EditPastMediaEnd { entry: 0 }]
        );
    }

    #[test]
    fn rows_13_and_14_limits() {
        let sp = v1(spec(
            1000,
            90000,
            900_000,
            Some(edits(1, &[(u64::MAX, 0, ONE)])),
        ));
        assert_eq!(
            run(sp),
            Err(TimeNotTranslated::OutOfRange { entry: Some(0) })
        );
        let at = v1(spec(
            1,
            1,
            100_000_000,
            Some(edits(1, &[(100_000_000, 0, ONE)])),
        ));
        let t = run(at).unwrap();
        assert_eq!(t.time_map.segments, vec![seg("0", Some("100000000"), "0")]);
        assert!(t.warnings.is_empty());
        let over = v1(spec(
            1,
            1,
            100_000_000,
            Some(edits(1, &[(100_000_001, 0, ONE)])),
        ));
        assert_eq!(
            run(over),
            Err(TimeNotTranslated::OutOfRange { entry: Some(0) })
        );
        // the media time limit, and the media's own length with no edit list
        let m_at = v1(spec(1, 1, 0, Some(edits(1, &[(1, 100_000_000, ONE)]))));
        assert!(run(m_at).is_ok());
        let m_over = v1(spec(1, 1, 0, Some(edits(1, &[(1, 100_000_001, ONE)]))));
        assert_eq!(
            run(m_over),
            Err(TimeNotTranslated::OutOfRange { entry: Some(0) })
        );
        assert!(run(v1(spec(1, 1, 100_000_000, None))).is_ok());
        assert_eq!(
            run(v1(spec(1, 1, 100_000_001, None))),
            Err(TimeNotTranslated::OutOfRange { entry: None })
        );
        // an empty edit past the limit
        assert_eq!(
            run(v1(spec(
                1,
                1,
                5,
                Some(edits(1, &[(100_000_001, -1, ONE), (1, 0, ONE)]))
            ))),
            Err(TimeNotTranslated::OutOfRange { entry: Some(0) })
        );
    }

    #[test]
    fn row_15_trailing_empty_edit() {
        let sp = spec(
            600,
            90000,
            900_000,
            Some(edits(0, &[(6000, 0, ONE), (600, -1, ONE)])),
        );
        let t = run(sp).unwrap();
        assert_eq!(t.time_map.segments, vec![seg("0", Some("10"), "0")]);
        assert_eq!(t.warnings, vec![TimingWarning::TrailingEmptyEdit]);
        // a last empty edit of length 0 does not warn
        let z = spec(
            600,
            90000,
            900_000,
            Some(edits(0, &[(6000, 0, ONE), (0, -1, ONE)])),
        );
        assert!(run(z).unwrap().warnings.is_empty());
    }

    #[test]
    fn row_16_zero_length_edit() {
        let mk = |fragmented| Spec {
            fragmented,
            ..spec(1000, 12800, 0, Some(edits(0, &[(0, 1024, ONE)])))
        };
        assert_eq!(segs(mk(true)), vec![seg("0", None, "2/25")]);
        assert_eq!(
            run(mk(false)),
            Err(TimeNotTranslated::ZeroLengthEdit { entry: 0 })
        );
        // fragmented, but not the last entry
        let sp = Spec {
            fragmented: true,
            ..spec(1000, 12800, 0, Some(edits(0, &[(0, 0, ONE), (10, 0, ONE)])))
        };
        assert_eq!(run(sp), Err(TimeNotTranslated::ZeroLengthEdit { entry: 0 }));
    }

    #[test]
    fn row_17_exactly_the_media_length_and_one_tick_over() {
        let a = run(spec(
            1000,
            90000,
            900_900,
            Some(edits(0, &[(10010, 0, ONE)])),
        ))
        .unwrap();
        assert_eq!(a.time_map.segments, vec![seg("0", Some("1001/100"), "0")]);
        assert!(a.warnings.is_empty());
        let b = run(spec(
            1000,
            90000,
            900_900,
            Some(edits(0, &[(10011, 0, ONE)])),
        ))
        .unwrap();
        assert_eq!(b.time_map.segments, vec![seg("0", Some("10011/1000"), "0")]);
        assert_eq!(
            b.warnings,
            vec![TimingWarning::EditPastMediaEnd { entry: 0 }]
        );
    }

    #[test]
    fn row_18_only_an_empty_edit_and_no_entries() {
        let a = run(spec(
            600,
            90000,
            900_000,
            Some(edits(0, &[(6000, -1, ONE)])),
        ));
        assert_eq!(a, Err(TimeNotTranslated::OnlyEmptyEdits));
        let b = run(spec(600, 90000, 900_000, Some(edits(0, &[]))));
        assert_eq!(b, Err(TimeNotTranslated::EmptyEditList));
        // two empty edits only
        let c = run(spec(
            600,
            90000,
            900_000,
            Some(edits(0, &[(1, -1, ONE), (0, -1, ONE)])),
        ));
        assert_eq!(c, Err(TimeNotTranslated::OnlyEmptyEdits));
    }

    #[test]
    fn row_19_huge_timescales_stay_exact() {
        let sp = spec(
            4_294_967_291,
            4_294_967_279,
            0,
            Some(edits(0, &[(1, -1, ONE), (10, 1, ONE)])),
        );
        let t = run(sp).unwrap();
        assert_eq!(
            t.time_map.segments,
            vec![seg("1/4294967291", Some("11/4294967291"), "1/4294967279")]
        );
        assert_eq!(t.time_map.start_offset(), Err(crate::TimeError::NotExact));
        // and the largest timescale there is
        let big = spec(u32::MAX, u32::MAX, 0, Some(edits(0, &[(5, 7, ONE)])));
        assert!(run(big).is_ok());
    }

    #[test]
    fn timescales_tracks_and_the_missing_pieces() {
        // M == 0: only matters with an edit list
        assert!(run(spec(0, 600, 600, None)).is_ok());
        assert_eq!(
            run(spec(0, 600, 600, Some(edits(0, &[(1, 0, ONE)])))),
            Err(TimeNotTranslated::ZeroTimescale {
                which: TimescaleKind::Movie
            })
        );
        assert_eq!(
            run(spec(600, 0, 600, None)),
            Err(TimeNotTranslated::ZeroTimescale {
                which: TimescaleKind::Media
            })
        );
        let mut none = spec(600, 600, 600, None);
        none.media = None;
        assert_eq!(run(none), Err(TimeNotTranslated::NoMediaTimescale));
        // unknown and duplicate track
        let sp = spec(600, 600, 600, None);
        let t1 = facts(1, &sp, IDENT, 1 << 16, 1 << 16);
        let l = layout(600, false, vec![t1.clone(), t1]);
        assert_eq!(
            track_time_map(&l, 1),
            Err(TimeNotTranslated::DuplicateVideoTrackId { track_id: 1 })
        );
        assert_eq!(
            track_time_map(&l, 2),
            Err(TimeNotTranslated::UnknownTrack { track_id: 2 })
        );
    }

    #[test]
    fn a_length_that_is_not_known() {
        // 0, all ones (version 0), a missing duration and a fragmented file
        let list = || Some(edits(0, &[(60000, 0, ONE)]));
        for d in [Some(0u64), Some(u64::from(u32::MAX)), None] {
            let mut sp = spec(600, 600, 1, list());
            sp.duration = d;
            // no warning, because there is nothing to compare with
            assert!(run(sp).unwrap().warnings.is_empty(), "{d:?}");
        }
        let mut sp = spec(600, 600, 1, list());
        sp.fragmented = true;
        assert!(run(sp).unwrap().warnings.is_empty());
        // the same number is a real length in version 1 ...
        let mut sp = spec(600, 600, u64::from(u32::MAX), list());
        sp.mdhd_version = Some(1);
        sp.duration = Some(u64::from(u32::MAX));
        assert!(run(sp).unwrap().warnings.is_empty()); // far longer than the edit
        let mut sp = spec(
            600,
            600,
            u64::from(u32::MAX),
            Some(edits(0, &[(60_000_000_000, 0, ONE)])),
        );
        sp.mdhd_version = Some(1);
        assert_eq!(run(sp).unwrap().warnings.len(), 1);
        // ... and all ones in version 1 is not known
        let mut sp = spec(600, 600, u64::MAX, None);
        sp.mdhd_version = Some(1);
        assert_eq!(segs(sp), vec![seg("0", None, "0")]);
        // no edit list, version 0 all ones: open
        assert_eq!(
            segs(spec(600, 600, u64::from(u32::MAX), None)),
            vec![seg("0", None, "0")]
        );
        // no edit list, fragmented: open
        let mut sp = spec(600, 600, 600, None);
        sp.fragmented = true;
        assert_eq!(segs(sp), vec![seg("0", None, "0")]);
    }

    #[test]
    fn fault_order_and_empty_edits() {
        // both a bad rate and media time -2: the media time is judged first
        let sp = spec(600, 600, 600, Some(edits(0, &[(10, -2, (2, 0))])));
        assert_eq!(
            run(sp),
            Err(TimeNotTranslated::NegativeMediaTime { entry: 0 })
        );
        // an empty edit with rate 0 is accepted; its rate is not looked at
        let sp = spec(
            600,
            600,
            600,
            Some(edits(0, &[(10, -1, (0, 0)), (10, 0, ONE)])),
        );
        assert_eq!(segs(sp), vec![seg("1/60", Some("1/30"), "0")]);
        // an empty edit of length 0 adds nothing
        let sp = spec(600, 600, 600, Some(edits(0, &[(0, -1, ONE), (10, 0, ONE)])));
        assert_eq!(segs(sp), vec![seg("0", Some("1/60"), "0")]);
        // the first fault wins
        let sp = spec(
            600,
            600,
            600,
            Some(edits(0, &[(10, 0, (0, 0)), (10, -2, ONE)])),
        );
        assert_eq!(run(sp), Err(TimeNotTranslated::Dwell { entry: 0 }));
        // a zero-length entry beats the range check but not the rate check
        let sp = spec(600, 600, 600, Some(edits(0, &[(0, 0, (3, 0))])));
        assert_eq!(run(sp), Err(TimeNotTranslated::RateNotOne { entry: 0 }));
    }

    #[test]
    fn extremes_give_a_typed_result_never_a_panic() {
        for (m, s) in [
            (1u32, 1u32),
            (u32::MAX, u32::MAX),
            (1, u32::MAX),
            (u32::MAX, 1),
        ] {
            for d in [0u64, 1, u64::MAX, i64::MAX as u64, 1 << 40] {
                for t in [-1i64, 0, 1, i64::MAX, i64::MIN, 1 << 40] {
                    for v in [0u8, 1] {
                        let mut sp = spec(m, s, d, Some(edits(v, &[(d, t, ONE), (d, -1, ONE)])));
                        sp.mdhd_version = Some(v);
                        let _ = run(sp);
                        let mut sp = spec(m, s, d, None);
                        sp.mdhd_version = Some(v);
                        let _ = run(sp);
                    }
                }
            }
        }
        // 4,096 entries of the largest length
        let many: Vec<(u64, i64, (i16, i16))> = (0..4096)
            .map(|i| (u64::MAX, if i % 2 == 0 { -1 } else { i64::MAX }, ONE))
            .collect();
        assert!(run(v1(spec(1000, 1000, 1, Some(edits(1, &many))))).is_err());
        let ones: Vec<(u64, i64, (i16, i16))> = (0..4096).map(|_| (1, 0, ONE)).collect();
        let t = run(spec(1000, 1000, 1, Some(edits(0, &ones)))).unwrap();
        assert_eq!(t.time_map.segments.len(), 4096);
    }

    #[test]
    fn codes_are_distinct_and_fixed() {
        let errs = [
            TimeNotTranslated::UnknownTrack { track_id: 1 },
            TimeNotTranslated::DuplicateVideoTrackId { track_id: 1 },
            TimeNotTranslated::NoMediaTimescale,
            TimeNotTranslated::ZeroTimescale {
                which: TimescaleKind::Movie,
            },
            TimeNotTranslated::EmptyEditList,
            TimeNotTranslated::OnlyEmptyEdits,
            TimeNotTranslated::NegativeMediaTime { entry: 0 },
            TimeNotTranslated::Dwell { entry: 0 },
            TimeNotTranslated::RateNotOne { entry: 0 },
            TimeNotTranslated::ZeroLengthEdit { entry: 0 },
            TimeNotTranslated::OutOfRange { entry: None },
        ];
        let codes: Vec<&str> = errs.iter().map(|e| e.code()).collect();
        assert_eq!(
            codes,
            [
                "unknown_track",
                "duplicate_video_track_id",
                "no_media_timescale",
                "zero_timescale",
                "empty_edit_list",
                "only_empty_edits",
                "negative_media_time",
                "dwell",
                "rate_not_one",
                "zero_length_edit",
                "out_of_range"
            ]
        );
        assert_eq!(
            TimingWarning::EditPastMediaEnd { entry: 0 }.code(),
            "edit_past_media_end"
        );
        assert_eq!(
            TimingWarning::TrailingEmptyEdit.code(),
            "trailing_empty_edit"
        );
        for e in &errs {
            assert!(!e.to_string().is_empty());
        }
    }

    // Slice 3's example A (an inset), one good track and one at half speed.
    #[test]
    fn timing_keeps_the_composition_and_reports_the_failure() {
        let good = spec(1000, 90000, 900_000, Some(edits(0, &[(10_000, 0, ONE)])));
        let half = spec(
            1000,
            90000,
            900_000,
            Some(edits(0, &[(10_000, 0, (0, -32768))])),
        );
        let inset = [
            0x8000,
            0,
            0,
            0,
            0x8000,
            0,
            0x03C0_0000,
            0x021C_0000,
            0x4000_0000,
        ];
        let l = layout(
            1000,
            false,
            vec![
                facts(1, &good, IDENT, 1920 << 16, 1080 << 16),
                facts(2, &half, inset, 1920 << 16, 1080 << 16),
            ],
        );
        let aid = || AssetId::new("file").unwrap();
        let plain = translate_layout(aid(), &l).unwrap();
        assert!(plain
            .presentation
            .tracks
            .iter()
            .all(|t| t.time_map.is_none()));
        let t = translate_layout_with_timing(aid(), &l).unwrap();
        // the same position as without timing
        assert_eq!(
            t.translation.presentation.compositions,
            plain.presentation.compositions
        );
        assert_eq!(t.translation.no_composition, None);
        let maps: Vec<bool> = t
            .translation
            .presentation
            .tracks
            .iter()
            .map(|v| v.time_map.is_some())
            .collect();
        assert_eq!(maps, vec![true, false]);
        assert_eq!(t.timings.len(), 2);
        assert_eq!(t.timings[0].track.as_str(), "track-1");
        assert!(t.timings[0].timing.is_ok());
        assert_eq!(
            t.timings[1].timing,
            Err(TimeNotTranslated::RateNotOne { entry: 0 })
        );
        let v = t.translation.presentation.validate();
        assert!(v.is_ok());
        assert_eq!(
            v.warnings.iter().map(|w| w.code()).collect::<Vec<_>>(),
            vec!["timing_incomplete"]
        );
        // never sets `shown`
        assert!(t.translation.presentation.compositions[0]
            .views
            .iter()
            .all(|v| v.shown.is_none()));
    }

    #[test]
    fn a_duplicate_video_track_is_refused_as_in_slice_3() {
        let sp = spec(600, 600, 600, None);
        let t1 = facts(1, &sp, IDENT, 1 << 16, 1 << 16);
        let l = layout(600, false, vec![t1.clone(), t1]);
        assert_eq!(
            translate_layout_with_timing(AssetId::new("file").unwrap(), &l).map(|_| ()),
            Err(TranslateError::DuplicateVideoTrackId { track_id: 1 })
        );
    }
}
