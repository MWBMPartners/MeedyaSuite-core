// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Exact timing in the layout model (issue #161, slice 4, issue #166).
//!
//! Calculation only, from index values already read: no decoding, no packet
//! or frame times, no sound, no writing, **no change of speed** and no joining
//! of the clocks of two files. Nothing here works out or "corrects" sync from
//! a frame rate, a name or a likeness in length.
//!
//! ## Three clocks
//!
//! - **Source time**: seconds in one track's own media.
//! - **Composition time**: seconds on the clock shared by everything shown
//!   together; for one MP4/MOV file it is the movie clock.
//! - **Output time**: the clock of a file yet to be made; not modelled here.
//!
//! All times are [`Rational`] seconds, positive or negative. All ranges are
//! **half open**: `[start, end)` holds its start, not its end.
//!
//! ## What a segment means
//!
//! A [`TimeSegment`] says: from composition time `start` to `end`, the track
//! plays its media from `source_start`, **at normal speed**. The source end is
//! never stored (it is `source_start + end - start`), so the two cannot
//! disagree. Gaps are not stored: a gap is any time no segment covers. There
//! is **no speed field**: speed is always exactly 1. A later slice that adds a
//! speed changes what a segment means, so it must raise the schema version;
//! an older reader that ignored it would play at the wrong speed.
//!
//! ## Exact or refused
//!
//! An argument beyond ±[`MAX_TIME_SECONDS`] is refused
//! ([`TimeError::OutOfRange`]). Sums are worked out over the product of the
//! bottom numbers in `i128`; whether a time lies inside a segment is decided
//! on that unreduced value, and only then is the answer reduced. If its
//! reduced bottom number is above 2^32 it is refused
//! ([`TimeError::NotExact`]); nothing is ever rounded. A hand-built, unchecked
//! map may give a meaningless answer, but never a panic.

use crate::model::View;
use crate::native::Provenance;
use crate::rational::{gcd, Rational, MAX_DENOMINATOR};
use crate::validate::MAX_TIME_SECONDS;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Why a time could not be worked out. Each has a stable [`TimeError::code`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TimeError {
    /// An argument is beyond ±100,000,000 seconds, or a hand-built map holds
    /// numbers too large to add.
    #[error("a time is beyond the allowed range")]
    OutOfRange,
    /// The exact answer needs a bottom number above 2^32; it is never rounded.
    #[error("the exact answer cannot be held (its bottom number is above 2^32)")]
    NotExact,
}

impl TimeError {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::OutOfRange => "out_of_range",
            Self::NotExact => "not_exact",
        }
    }
}

/// A half-open range of composition time, `[start, end)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct TimeRange {
    /// First second held.
    pub start: Rational,
    /// First second **not** held; `None` means the end is not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<Rational>,
}

impl TimeRange {
    /// A range; `None` for an end that is not known.
    pub fn new(start: Rational, end: Option<Rational>) -> Self {
        Self { start, end }
    }

    /// True when `start <= t < end`; an open end holds everything from start on.
    pub fn contains(&self, t: Rational) -> bool {
        self.start <= t && before_end(t, self.end)
    }
}

/// From composition time `start` to `end`, the track plays its media from
/// `source_start`, at normal speed. See the module notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct TimeSegment {
    /// First composition second held.
    pub start: Rational,
    /// First composition second **not** held; `None` means not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<Rational>,
    /// The media second played at `start`.
    pub source_start: Rational,
}

impl TimeSegment {
    /// A segment; `None` for an end that is not known.
    pub fn new(start: Rational, end: Option<Rational>, source_start: Rational) -> Self {
        Self {
            start,
            end,
            source_start,
        }
    }
}

/// When each part of one track's media plays on the composition clock: the
/// segments, in order, not overlapping (touching is fine).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct TimeMap {
    /// Where this map came from.
    pub provenance: Provenance,
    /// The segments, in order.
    pub segments: Vec<TimeSegment>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

impl TimeMap {
    /// A new map.
    pub fn new(provenance: Provenance, segments: Vec<TimeSegment>) -> Self {
        Self {
            provenance,
            segments,
            extra: BTreeMap::new(),
        }
    }

    /// Fields this version does not know.
    pub fn unknown_fields(&self) -> &BTreeMap<String, Value> {
        &self.extra
    }

    /// The media second played at composition time `t`: `None` for a gap,
    /// before the first segment or after the last.
    ///
    /// # Errors
    ///
    /// [`TimeError::OutOfRange`] for `t` beyond ±[`MAX_TIME_SECONDS`];
    /// [`TimeError::NotExact`] when the exact answer needs a bottom number
    /// above 2^32.
    pub fn source_at(&self, t: Rational) -> Result<Option<Rational>, TimeError> {
        check_argument(t)?;
        for seg in &self.segments {
            if seg.start <= t && before_end(t, seg.end) {
                let (n, d) = exact_sum(t, seg.source_start, seg.start)?;
                return reduce(n, d).map(Some);
            }
        }
        Ok(None)
    }

    /// Every composition time at which media second `s` plays, rising. Empty
    /// means it is never shown; several mean the media is used again.
    ///
    /// # Errors
    ///
    /// As [`TimeMap::source_at`]; one `NotExact` answer fails the whole call.
    pub fn composition_at(&self, s: Rational) -> Result<Vec<Rational>, TimeError> {
        check_argument(s)?;
        let mut out = Vec::new();
        for seg in &self.segments {
            if seg.source_start > s {
                continue;
            }
            let (n, d) = exact_sum(seg.start, s, seg.source_start)?;
            let inside = match seg.end {
                None => true,
                Some(end) => below(n, d, end)?,
            };
            if inside {
                out.push(reduce(n, d)?);
            }
        }
        out.sort();
        Ok(out)
    }

    /// From the first segment's start to the last segment's end; `None` if
    /// there are no segments.
    pub fn extent(&self) -> Option<TimeRange> {
        let first = self.segments.first()?;
        let last = self.segments.last()?;
        Some(TimeRange::new(first.start, last.end))
    }

    /// The first segment's start minus its `source_start`. Negative means
    /// media before the start is skipped (pre-roll), not that anything plays
    /// before 0. `None` if there are no segments.
    ///
    /// # Errors
    ///
    /// [`TimeError::NotExact`] or [`TimeError::OutOfRange`], as above.
    pub fn start_offset(&self) -> Result<Option<Rational>, TimeError> {
        let Some(first) = self.segments.first() else {
            return Ok(None);
        };
        let (n, d) = exact_sum(first.start, Rational::from_integer(0), first.source_start)?;
        reduce(n, d).map(Some)
    }

    /// The times some segment covers, touching segments joined.
    pub fn covered(&self) -> Vec<TimeRange> {
        let mut out: Vec<TimeRange> = Vec::new();
        for seg in &self.segments {
            if seg.end.is_some_and(|e| e <= seg.start) {
                continue;
            }
            if let Some(last) = out.last_mut() {
                let joins = last.end.is_none_or(|e| seg.start <= e);
                if joins {
                    last.end = match (last.end, seg.end) {
                        (Some(a), Some(b)) => Some(a.max(b)),
                        _ => None,
                    };
                    continue;
                }
            }
            out.push(TimeRange::new(seg.start, seg.end));
        }
        out
    }

    /// The parts of `within` no segment covers. Empty if `within` is empty or
    /// backwards.
    pub fn gaps(&self, within: TimeRange) -> Vec<TimeRange> {
        let mut out = Vec::new();
        if within.end.is_some_and(|e| e <= within.start) {
            return out;
        }
        let mut cursor = within.start;
        for r in self.covered() {
            if r.end.is_some_and(|e| e <= cursor) {
                continue;
            }
            if r.start > cursor {
                let gap_end = within.end.map_or(r.start, |w| w.min(r.start));
                if gap_end > cursor {
                    out.push(TimeRange::new(cursor, Some(gap_end)));
                }
            }
            match r.end {
                None => return out,
                Some(e) => cursor = cursor.max(e),
            }
            if within.end.is_some_and(|w| cursor >= w) {
                return out;
            }
        }
        out.push(TimeRange::new(cursor, within.end));
        out
    }
}

impl View {
    /// True when this view's own schedule (`shown`) says it is shown at `t`;
    /// true when there is no schedule. It looks at `shown` only, not at any
    /// track's `time_map`.
    pub fn is_shown_at(&self, t: Rational) -> bool {
        match &self.shown {
            None => true,
            Some(ranges) => ranges.iter().any(|r| r.contains(t)),
        }
    }
}

/// The smallest range holding every input: its start is the earliest start;
/// it is open if **any** input is open. `None` for an empty list.
pub fn union_extent(extents: &[TimeRange]) -> Option<TimeRange> {
    let start = extents.iter().map(|r| r.start).min()?;
    let end = if extents.iter().any(|r| r.end.is_none()) {
        None
    } else {
        extents.iter().filter_map(|r| r.end).max()
    };
    Some(TimeRange::new(start, end))
}

/// What every input holds: it starts at the latest start and ends at the
/// earliest **known** end (open only if all are). `None` for an empty list or
/// when nothing is shared (touching only is nothing). While an input is open,
/// the real common end may be earlier. The result may contain gaps; use
/// [`TimeMap::gaps`].
pub fn common_extent(extents: &[TimeRange]) -> Option<TimeRange> {
    let start = extents.iter().map(|r| r.start).max()?;
    let end = extents.iter().filter_map(|r| r.end).min();
    if end.is_some_and(|e| e <= start) {
        return None;
    }
    Some(TimeRange::new(start, end))
}

/// Where both the track's map and the view's schedule say so (all of the
/// map's covered time when `shown` is `None`), touching ranges joined. Both
/// lists are walked once, in order.
pub fn visible_ranges(map: &TimeMap, shown: Option<&[TimeRange]>) -> Vec<TimeRange> {
    let covered = map.covered();
    let Some(shown) = shown else {
        return covered;
    };
    let mut out: Vec<TimeRange> = Vec::new();
    let (mut i, mut j) = (0, 0);
    while let (Some(a), Some(b)) = (covered.get(i), shown.get(j)) {
        let lo = a.start.max(b.start);
        let hi = match (a.end, b.end) {
            (Some(x), Some(y)) => Some(x.min(y)),
            (Some(x), None) | (None, Some(x)) => Some(x),
            (None, None) => None,
        };
        if hi.is_none_or(|h| lo < h) {
            match out.last_mut() {
                Some(last) if last.end == Some(lo) => last.end = hi,
                _ => out.push(TimeRange::new(lo, hi)),
            }
        }
        match (a.end, b.end) {
            (None, None) => break,
            (None, Some(_)) => j += 1,
            (Some(_), None) => i += 1,
            (Some(x), Some(y)) => {
                if x <= y {
                    i += 1;
                }
                if y <= x {
                    j += 1;
                }
            }
        }
    }
    out
}

fn before_end(t: Rational, end: Option<Rational>) -> bool {
    end.is_none_or(|e| t < e)
}

fn check_argument(t: Rational) -> Result<(), TimeError> {
    if t.abs_at_most(MAX_TIME_SECONDS) {
        Ok(())
    } else {
        Err(TimeError::OutOfRange)
    }
}

/// `x + y - z` over the product of the three bottom numbers. With every
/// number within the limit this needs at most 125 bits; a hand-built map may
/// overflow, which is reported, never a panic.
fn exact_sum(x: Rational, y: Rational, z: Rational) -> Result<(i128, i128), TimeError> {
    let n = |r: Rational| i128::from(r.numerator());
    let d = |r: Rational| i128::from(r.denominator());
    let sum = || -> Option<(i128, i128)> {
        let den = d(x).checked_mul(d(y))?.checked_mul(d(z))?;
        let a = n(x).checked_mul(d(y))?.checked_mul(d(z))?;
        let b = n(y).checked_mul(d(x))?.checked_mul(d(z))?;
        let c = n(z).checked_mul(d(x))?.checked_mul(d(y))?;
        Some((a.checked_add(b)?.checked_sub(c)?, den))
    };
    sum().ok_or(TimeError::OutOfRange)
}

/// Reduces `num/den` (`den` above 0) to a [`Rational`].
fn reduce(num: i128, den: i128) -> Result<Rational, TimeError> {
    let g = gcd(num.unsigned_abs(), den.unsigned_abs()).max(1);
    let g = i128::try_from(g).map_err(|_| TimeError::OutOfRange)?;
    let top = num / g;
    let bottom = u64::try_from(den / g).map_err(|_| TimeError::NotExact)?;
    if bottom > MAX_DENOMINATOR {
        return Err(TimeError::NotExact);
    }
    let top = i64::try_from(top).map_err(|_| TimeError::OutOfRange)?;
    Rational::new(top, bottom).map_err(|_| TimeError::NotExact)
}

/// True when `n/d < end`, with `d` up to 2^96: whole parts first, then the
/// remainders cross-multiplied in `u128` (both products are below 2^128).
fn below(n: i128, d: i128, end: Rational) -> Result<bool, TimeError> {
    let (en, ed) = (i128::from(end.numerator()), i128::from(end.denominator()));
    let (q1, q2) = (n.div_euclid(d), en.div_euclid(ed));
    if q1 != q2 {
        return Ok(q1 < q2);
    }
    let r1 = u128::try_from(n.rem_euclid(d)).map_err(|_| TimeError::OutOfRange)?;
    let r2 = u128::try_from(en.rem_euclid(ed)).map_err(|_| TimeError::OutOfRange)?;
    let ud = u128::try_from(d).map_err(|_| TimeError::OutOfRange)?;
    let ued = u128::try_from(ed).map_err(|_| TimeError::OutOfRange)?;
    let left = r1.checked_mul(ued).ok_or(TimeError::OutOfRange)?;
    let right = r2.checked_mul(ud).ok_or(TimeError::OutOfRange)?;
    Ok(left < right)
}
