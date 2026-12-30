// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Works out which **bytes** of an MP4 or MOV file must change to store a
//! planned layout (issue #171, decision D-066). Feature `mp4-write`.
//!
//! **Calculation only.** Nothing is read from or written to disk; saving the
//! changes safely is a separate step that does not exist yet.
//!
//! **Only fixed-size header fields change**, so no box changes size and no
//! file position moves: in each `tkhd` the flag bits `0x1` and `0x2`, the
//! layer, the alternates number, the matrix, the width and the height. Every
//! other byte stays, **including the movie (`mvhd`) matrix**. Sound, subtitle
//! and other tracks only ever have flag bit `0x1` changed: a change to their
//! groups, or switching one on that is not marked in the movie (bit `0x2`),
//! is refused. Flag bits `0x4`, `0x8` and unknown bits are never changed.
//!
//! **A file that marks no track** as in the movie (`0x2`) or preview (`0x4`),
//! such as an `.mp4` or `.m4v` from Apple's `avconvert`, uses only bit `0x1`:
//! `0x2` is then neither needed nor added. This crate's reader still counts a
//! picture as shown only with both `0x1` and `0x2`, so it does not read a
//! layout back from such a file.
//!
//! **Pictures are left alone** when the document's pictures, groups and
//! layouts are those read from the file and no picture is switched on or off:
//! a change to the sound then changes no picture byte. Otherwise the movie
//! matrix must be the "no change" matrix (the document keeps no record of it,
//! so this code cannot tell whether it changed after the file was read), and a
//! picture the written layout does not show keeps its matrix unless the plan
//! allows its loss.
//!
//! **When unsure, refuse.** Anything that would need a size change (edit
//! lists, languages, titles, links, another timescale, new or dropped tracks,
//! another container) and anything that does not match the file is an
//! [`Mp4WriteError`] and nothing at all is returned.
//!
//! **What the caller must give.** The whole `ftyp` box, the whole `moov` box
//! (the file's only one: this code cannot see a second one outside the bytes
//! given), where `moov` starts in the file, the document **as read from this
//! file** by `translate_layout_with_links` (then edited: track identifiers
//! `track-<number>` stay), and a plan made from it for the same container.
//! The plan is checked with `validate_plan` against facts worked out again
//! from these bytes.
//!
//! **Flag `0x8`** means "in poster" in QuickTime and, said from second-hand
//! text of ISO 14496-12 (NOT CONFIRMED), "width and height are only a shape,
//! not pixels". In a file that is not QuickTime, the matrix and size of a
//! picture with this bit are never changed. No player was tested.

use crate::capability::{Container, CAPABILITY_VERSION};
use crate::id::{CompositionId, GroupId, TrackId};
use crate::isobmff::{read_layout, MAX_BOXES, MAX_COMPATIBLE_BRANDS};
use crate::labels::{CompanionKind, TrackLabels};
use crate::model::{VideoPresentation, ViewSource};
use crate::mp4_links::translate_layout_with_links;
use crate::mp4_translate::{plan_headers, Difference, PlannedHeader};
use crate::native::{Mp4TrackHeader, NativeTrackId};
use crate::output_plan::{
    file_off_companion, file_off_video, validate_plan, Disposition, ItemRef, LayoutAction,
    LossCode, OutputPlan,
};
use crate::source_facts::SourceFacts;
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// Largest `moov` box accepted.
pub const MAX_MOVIE_BOX_BYTES: usize = 64 * 1024 * 1024;

/// Which header field a change is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HeaderField {
    /// The three flag bytes of a `tkhd`.
    Flags,
    /// The layer of a `tkhd`.
    Layer,
    /// The alternates number of a `tkhd`.
    AlternateGroup,
    /// The matrix of a `tkhd`.
    Matrix,
    /// The width of a `tkhd`.
    Width,
    /// The height of a `tkhd`.
    Height,
}

impl HeaderField {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Flags => "flags",
            Self::Layer => "layer",
            Self::AlternateGroup => "alternate_group",
            Self::Matrix => "matrix",
            Self::Width => "width",
            Self::Height => "height",
        }
    }
}

/// One run of bytes to replace. `old_bytes` and `new_bytes` have the same
/// length and differ.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ByteChange {
    /// Where the run starts in the file.
    pub file_offset: u64,
    /// What must be there now.
    pub old_bytes: Vec<u8>,
    /// What to write.
    pub new_bytes: Vec<u8>,
    /// Which field.
    pub field: HeaderField,
    /// The track.
    pub track: TrackId,
}

/// Why nothing may be written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Mp4WriteError {
    /// The plan has blockers.
    #[error("the plan is blocked")]
    PlanBlocked,
    /// `validate_plan` found faults, or the plan is from another version of
    /// the capability table.
    #[error("the plan does not add up for this document and file")]
    PlanInvalid,
    /// The plan is for another source or target container than this file.
    #[error("the plan is not for this file's container")]
    WrongContainer,
    /// The bytes given are not one whole `ftyp` box.
    #[error("there is no file type box")]
    NoFileTypeBox,
    /// The `ftyp` box is longer than one with
    /// [`MAX_COMPATIBLE_BRANDS`] brands.
    #[error("the file type box is too large")]
    FileTypeBoxTooLarge,
    /// The bytes given hold no `moov` box.
    #[error("there is no movie box")]
    NoMovieBox,
    /// More than one `moov`, or other bytes beside it.
    #[error("the movie box is repeated or not alone")]
    MovieBoxRepeated,
    /// The `moov` box is over [`MAX_MOVIE_BOX_BYTES`].
    #[error("the movie box is too large")]
    MovieBoxTooLarge,
    /// A `cmov` box: the movie header is compressed.
    #[error("the movie header is compressed")]
    CompressedMovieHeader,
    /// The boxes could not be read.
    #[error("the file's boxes could not be read")]
    UnreadableFile,
    /// The `mvhd` is missing, repeated, of an unknown version or the wrong
    /// length.
    #[error("the movie header is not one this can change")]
    BadMovieHeader,
    /// The movie matrix is not the "no change" matrix and a picture would be
    /// written.
    #[error("the movie matrix moves every picture, so none can be written")]
    MovieMatrixSet,
    /// A `tkhd` is missing, repeated, of an unknown version or the wrong
    /// length.
    #[error("a track header is not one this can change")]
    BadTrackHeader,
    /// A track number is 0 or used twice.
    #[error("a track number is 0 or used twice")]
    BadTrackNumber,
    /// The document's tracks are not the file's (a new or dropped track, or
    /// identifiers that are not the reader's).
    #[error("the document's tracks are not this file's")]
    TracksDiffer,
    /// A header differs from the one the document was read with.
    #[error("the file has changed since the document was read")]
    FileChangedSinceRead,
    /// Writing this would need a box to change size.
    #[error("this needs a new file, not an edit in place: {what}")]
    NeedsRemux {
        /// What would need it.
        what: &'static str,
    },
    /// The plan says something that does not fit the document.
    #[error("the plan and the document disagree")]
    PlanContradictsDocument,
    /// The composition cannot be put into track headers.
    #[error("the layout cannot be stored in track headers")]
    LayoutNotStorable,
    /// Reading the layout back would differ, and no allowed loss says so.
    #[error("the stored layout would differ and nobody accepted that")]
    DifferenceNotAccepted,
    /// Flag `0x8` is set on a picture to be positioned in a file that is not
    /// QuickTime.
    #[error("a picture's size may not be in pixels")]
    SizeMayNotBePixels,
    /// Two views shown together would share an alternates number.
    #[error("two views shown together would share an alternates number")]
    ShownTogetherShareGroup,
    /// No alternates number is left.
    #[error("no alternates number is free")]
    NoFreeGroupNumber,
}

impl Mp4WriteError {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::PlanBlocked => "plan_blocked",
            Self::PlanInvalid => "plan_invalid",
            Self::WrongContainer => "wrong_container",
            Self::NoFileTypeBox => "no_file_type_box",
            Self::FileTypeBoxTooLarge => "file_type_box_too_large",
            Self::NoMovieBox => "no_movie_box",
            Self::MovieBoxRepeated => "movie_box_repeated",
            Self::MovieBoxTooLarge => "movie_box_too_large",
            Self::CompressedMovieHeader => "compressed_movie_header",
            Self::UnreadableFile => "unreadable_file",
            Self::BadMovieHeader => "bad_movie_header",
            Self::MovieMatrixSet => "movie_matrix_set",
            Self::BadTrackHeader => "bad_track_header",
            Self::BadTrackNumber => "bad_track_number",
            Self::TracksDiffer => "tracks_differ",
            Self::FileChangedSinceRead => "file_changed_since_read",
            Self::NeedsRemux { .. } => "needs_remux",
            Self::PlanContradictsDocument => "plan_contradicts_document",
            Self::LayoutNotStorable => "layout_not_storable",
            Self::DifferenceNotAccepted => "difference_not_accepted",
            Self::SizeMayNotBePixels => "size_may_not_be_pixels",
            Self::ShownTogetherShareGroup => "shown_together_share_group",
            Self::NoFreeGroupNumber => "no_free_group_number",
        }
    }
}

// ------------------------------------------------------------ box positions

/// One box inside a slice.
struct Found {
    kind: [u8; 4],
    start: usize,
    header: usize,
    len: usize,
}

/// The boxes of `data[from..to]`, or `None` when a size does not fit.
fn boxes(data: &[u8], from: usize, to: usize) -> Option<Vec<Found>> {
    let mut out = Vec::new();
    let mut at = from;
    while at < to {
        let rest = data.get(at..to)?;
        let size32 = u32::from_be_bytes(rest.get(0..4)?.try_into().ok()?);
        let kind: [u8; 4] = rest.get(4..8)?.try_into().ok()?;
        let (len, header) = match size32 {
            0 => (rest.len(), 8),
            1 => {
                let n = u64::from_be_bytes(rest.get(8..16)?.try_into().ok()?);
                (usize::try_from(n).ok()?, 16)
            }
            n => (usize::try_from(n).ok()?, 8),
        };
        if len < header || len > rest.len() || out.len() >= MAX_BOXES {
            return None;
        }
        out.push(Found {
            kind,
            start: at,
            header,
            len,
        });
        at += len;
    }
    Some(out)
}

/// Where the fields of one `tkhd` are, from the start of the `moov` bytes.
#[derive(Clone, Copy)]
struct TrackAt {
    number: u32,
    flags: usize,
    layer: usize,
    group: usize,
    matrix: usize,
    width: usize,
    height: usize,
}

struct Positions {
    tracks: Vec<TrackAt>,
}

/// The version byte of a full box whose length must be `v0` or `v1` for the
/// normal 8-byte header.
fn version_of(moov: &[u8], b: &Found, v0: usize, v1: usize) -> Option<u8> {
    let extra = b.header - 8;
    let version = *moov.get(b.start + b.header)?;
    let want = match version {
        0 => v0,
        1 => v1,
        _ => return None,
    };
    (b.len == want + extra).then_some(version)
}

fn positions(moov: &[u8]) -> Result<Positions, Mp4WriteError> {
    use Mp4WriteError as E;
    let top = boxes(moov, 0, moov.len()).ok_or(E::UnreadableFile)?;
    let movie = match top.as_slice() {
        [m] if m.kind == *b"moov" => m,
        [] => return Err(E::NoMovieBox),
        _ if top.iter().any(|b| b.kind == *b"moov") => return Err(E::MovieBoxRepeated),
        _ => return Err(E::NoMovieBox),
    };
    let children = boxes(moov, movie.start + movie.header, movie.start + movie.len)
        .ok_or(E::UnreadableFile)?;
    if children.iter().any(|b| b.kind == *b"cmov") {
        return Err(E::CompressedMovieHeader);
    }
    let mut mvhds = children.iter().filter(|b| b.kind == *b"mvhd");
    let (Some(mvhd), None) = (mvhds.next(), mvhds.next()) else {
        return Err(E::BadMovieHeader);
    };
    version_of(moov, mvhd, 108, 120).ok_or(E::BadMovieHeader)?;

    let mut tracks: Vec<TrackAt> = Vec::new();
    let mut numbers = HashSet::new();
    for trak in children.iter().filter(|b| b.kind == *b"trak") {
        let inside = boxes(moov, trak.start + trak.header, trak.start + trak.len)
            .ok_or(E::UnreadableFile)?;
        let mut tkhds = inside.iter().filter(|b| b.kind == *b"tkhd");
        let (Some(tkhd), None) = (tkhds.next(), tkhds.next()) else {
            return Err(E::BadTrackHeader);
        };
        let version = version_of(moov, tkhd, 92, 104).ok_or(E::BadTrackHeader)?;
        let base = tkhd.start + (tkhd.header - 8);
        let (id_at, layer, matrix, width) = if version == 0 {
            (20, 40, 48, 84)
        } else {
            (28, 52, 60, 96)
        };
        let number = u32::from_be_bytes(
            moov.get(base + id_at..base + id_at + 4)
                .and_then(|s| s.try_into().ok())
                .ok_or(E::BadTrackHeader)?,
        );
        if number == 0 || !numbers.insert(number) {
            return Err(E::BadTrackNumber);
        }
        tracks.push(TrackAt {
            number,
            flags: base + 9,
            layer: base + layer,
            group: base + layer + 2,
            matrix: base + matrix,
            width: base + width,
            height: base + width + 4,
        });
    }
    Ok(Positions { tracks })
}

// ------------------------------------------------------------------ changes

struct Changes<'a> {
    moov: &'a [u8],
    offset: u64,
    list: Vec<ByteChange>,
}

impl Changes<'_> {
    /// Records a change when the bytes differ.
    fn put(
        &mut self,
        at: usize,
        new: &[u8],
        field: HeaderField,
        track: &TrackId,
    ) -> Result<(), Mp4WriteError> {
        let old = self
            .moov
            .get(at..at + new.len())
            .ok_or(Mp4WriteError::UnreadableFile)?;
        if old != new {
            let file_offset = u64::try_from(at)
                .ok()
                .and_then(|a| self.offset.checked_add(a))
                .ok_or(Mp4WriteError::UnreadableFile)?;
            self.list.push(ByteChange {
                file_offset,
                old_bytes: old.to_vec(),
                new_bytes: new.to_vec(),
                field,
                track: track.clone(),
            });
        }
        Ok(())
    }
}

fn matrix_bytes(m: &[i32; 9]) -> Vec<u8> {
    m.iter().flat_map(|n| n.to_be_bytes()).collect()
}

// ------------------------------------------------------------------- checks

/// The labels without the "chosen by itself" mark, which is flag `0x1` and
/// needs no size change.
fn fixed_labels(labels: Option<&TrackLabels>) -> TrackLabels {
    let mut l = labels.cloned().unwrap_or_default();
    l.default = None;
    l
}

/// One track of the document matched to the file.
struct Matched<'a> {
    id: TrackId,
    video: bool,
    /// `None` for a picture.
    kind: Option<CompanionKind>,
    header: &'a Mp4TrackHeader,
    /// Switched off in the file as read (not in the edited document).
    file_off: bool,
    at: TrackAt,
}

/// Matches every document track to one file track by number, and refuses any
/// difference that only a new file could write.
fn match_tracks<'a>(
    doc: &VideoPresentation,
    read: &'a VideoPresentation,
    found: &Positions,
) -> Result<Vec<Matched<'a>>, Mp4WriteError> {
    use Mp4WriteError as E;
    if doc.tracks.len() != read.tracks.len()
        || doc.companion_tracks.len() != read.companion_tracks.len()
        || doc.tracks.len() + doc.companion_tracks.len() != found.tracks.len()
    {
        return Err(E::TracksDiffer);
    }
    let at = |native: &Option<NativeTrackId>| match native {
        Some(NativeTrackId::Mp4 { track_id }) => found
            .tracks
            .iter()
            .find(|t| t.number == *track_id)
            .copied()
            .ok_or(E::TracksDiffer),
        _ => Err(E::TracksDiffer),
    };
    let mut out = Vec::new();
    for t in &doc.tracks {
        let r = read
            .tracks
            .iter()
            .find(|r| r.id == t.id && r.native_id == t.native_id)
            .ok_or(E::TracksDiffer)?;
        let header = r.mp4_header.as_ref().ok_or(E::UnreadableFile)?;
        if t.mp4_header.as_ref() != Some(header) {
            return Err(E::FileChangedSinceRead);
        }
        if t.time_map != r.time_map {
            return Err(E::NeedsRemux { what: "a time map" });
        }
        if fixed_labels(t.labels.as_ref()) != fixed_labels(r.labels.as_ref()) {
            return Err(E::NeedsRemux { what: "a label" });
        }
        out.push(Matched {
            id: t.id.clone(),
            video: true,
            kind: None,
            header,
            file_off: file_off_video(r),
            at: at(&t.native_id)?,
        });
    }
    for t in &doc.companion_tracks {
        let r = read
            .companion_tracks
            .iter()
            .find(|r| r.id == t.id && r.native_id == t.native_id && r.kind == t.kind)
            .ok_or(E::TracksDiffer)?;
        let header = r.mp4_header.as_ref().ok_or(E::UnreadableFile)?;
        if t.mp4_header.as_ref() != Some(header) {
            return Err(E::FileChangedSinceRead);
        }
        if fixed_labels(t.labels.as_ref()) != fixed_labels(r.labels.as_ref()) {
            return Err(E::NeedsRemux { what: "a label" });
        }
        out.push(Matched {
            id: t.id.clone(),
            video: false,
            kind: Some(t.kind),
            header,
            file_off: file_off_companion(r),
            at: at(&t.native_id)?,
        });
    }
    if doc.links != read.links {
        return Err(E::NeedsRemux { what: "a link" });
    }
    Ok(out)
}

fn carried(plan: &OutputPlan, item: &ItemRef) -> bool {
    plan.items.iter().any(|p| {
        &p.item == item
            && matches!(
                p.disposition,
                Disposition::CopyNative | Disposition::CopyTranslated
            )
    })
}

/// The member sets of all groups, video then companion.
fn member_sets(doc: &VideoPresentation) -> Vec<(GroupId, BTreeSet<TrackId>, ItemRef, bool)> {
    let video = doc.alternate_groups.iter().map(|g| {
        (
            g.id.clone(),
            g.members.iter().cloned().collect(),
            ItemRef::AlternateGroup(g.id.clone()),
            g.provenance.is_actionable(),
        )
    });
    let other = doc.companion_groups.iter().map(|g| {
        (
            g.id.clone(),
            g.members.iter().cloned().collect(),
            ItemRef::CompanionGroup(g.id.clone()),
            g.provenance.is_actionable(),
        )
    });
    video.chain(other).collect()
}

/// The alternates number every track is to have.
fn group_numbers(
    doc: &VideoPresentation,
    read: &VideoPresentation,
    plan: &OutputPlan,
    tracks: &[Matched<'_>],
) -> Result<BTreeMap<TrackId, i16>, Mp4WriteError> {
    let mut numbers: BTreeMap<TrackId, i16> = tracks
        .iter()
        .map(|t| (t.id.clone(), t.header.alternate_group))
        .collect();
    let mut used: HashSet<i16> = numbers.values().copied().collect();
    let was = member_sets(read);
    let now = member_sets(doc);

    // A track the document says left a group.
    for (_, members, _, _) in &was {
        for t in members {
            if !now.iter().any(|g| g.1.contains(t)) {
                if let Some(n) = numbers.get_mut(t) {
                    *n = 0;
                }
            }
        }
    }
    for (_, members, item, actionable) in &now {
        let unchanged = was.iter().any(|g| &g.1 == members);
        if unchanged || !*actionable || !carried(plan, item) {
            continue;
        }
        let number = (1..=i16::MAX)
            .find(|n| !used.contains(n))
            .ok_or(Mp4WriteError::NoFreeGroupNumber)?;
        used.insert(number);
        for t in members {
            if let Some(n) = numbers.get_mut(t) {
                *n = number;
            }
        }
    }
    Ok(numbers)
}

/// The tracks a view may show.
fn view_members<'a>(doc: &'a VideoPresentation, source: &'a ViewSource) -> Vec<&'a TrackId> {
    match source {
        ViewSource::Track(t) => vec![t],
        ViewSource::AlternateGroup(g) => doc
            .alternate_groups
            .iter()
            .find(|x| &x.id == g)
            .map(|x| x.members.iter().collect())
            .unwrap_or_default(),
    }
}

/// An allowed loss on this picture that names its matrix.
fn matrix_loss_allowed(plan: &OutputPlan, track: &TrackId) -> bool {
    let item = ItemRef::Track(track.clone());
    plan.losses.iter().any(|l| {
        l.item == item
            && l.code == LossCode::TrackFieldLost
            && l.allowed_by.is_some()
            && l.detail.iter().any(|d| d == "matrix")
    })
}

/// The headers for the composition, every difference accepted by the plan.
fn headers_for(
    doc: &VideoPresentation,
    plan: &OutputPlan,
    composition: &CompositionId,
    numbers: &BTreeMap<TrackId, i16>,
) -> Result<Vec<PlannedHeader>, Mp4WriteError> {
    let item = ItemRef::Composition(composition.clone());
    if !carried(plan, &item) {
        return Err(Mp4WriteError::PlanContradictsDocument);
    }
    let planned = plan_headers(doc, composition).map_err(|_| Mp4WriteError::LayoutNotStorable)?;
    let accepted = |code: LossCode, track: Option<&TrackId>| {
        plan.losses.iter().any(|l| {
            l.item == item
                && l.code == code
                && l.allowed_by.is_some()
                && track.is_none_or(|t| l.detail.contains(&t.to_string()))
        })
    };
    for d in &planned.differences {
        let ok = match d {
            Difference::Placement { track, .. } => {
                accepted(LossCode::PlacementRounded, Some(track))
            }
            Difference::Fit { track, .. } => accepted(LossCode::FitChanged, Some(track)),
            Difference::Canvas { .. } => accepted(LossCode::CanvasChanged, None),
        };
        if !ok {
            return Err(Mp4WriteError::DifferenceNotAccepted);
        }
    }

    // Views shown together must never share a non-zero number.
    let comp = doc
        .compositions
        .iter()
        .find(|c| &c.id == composition)
        .ok_or(Mp4WriteError::PlanContradictsDocument)?;
    let mut taken: HashSet<i16> = HashSet::new();
    for view in &comp.views {
        let members = view_members(doc, &view.source);
        // A group view needs its alternatives stored as alternatives.
        if let ViewSource::AlternateGroup(g) = &view.source {
            let stored = doc
                .alternate_groups
                .iter()
                .any(|x| &x.id == g && x.provenance.is_actionable())
                && carried(plan, &ItemRef::AlternateGroup(g.clone()));
            let shared: HashSet<Option<i16>> =
                members.iter().map(|t| numbers.get(*t).copied()).collect();
            if !stored || shared.len() != 1 || matches!(shared.iter().next(), Some(None | Some(0)))
            {
                return Err(Mp4WriteError::PlanContradictsDocument);
            }
        }
        let mine: HashSet<i16> = members
            .iter()
            .filter_map(|t| numbers.get(*t).copied())
            .filter(|n| *n != 0)
            .collect();
        if !mine.is_disjoint(&taken) {
            return Err(Mp4WriteError::ShownTogetherShareGroup);
        }
        taken.extend(mine);
    }
    Ok(planned.headers)
}

/// Works out the bytes to change so that the file stores what `plan` says.
///
/// `ftyp` and `moov` are the whole boxes, `moov_offset` is where `moov` starts
/// in the file, `doc` is the document read from this file (and edited), and
/// `plan` was made from it for the same container.
///
/// The result is sorted by position, never overlaps, and is empty when
/// nothing needs to change. See the module documentation.
///
/// # Errors
///
/// An [`Mp4WriteError`]; nothing may then be written.
pub fn plan_mp4_changes(
    ftyp: &[u8],
    moov: &[u8],
    moov_offset: u64,
    doc: &VideoPresentation,
    plan: &OutputPlan,
) -> Result<Vec<ByteChange>, Mp4WriteError> {
    use Mp4WriteError as E;
    if !plan.can_proceed() {
        return Err(E::PlanBlocked);
    }
    if !plan.new_tracks.is_empty() {
        return Err(E::NeedsRemux {
            what: "a new track",
        });
    }
    // A 16-byte box header, the major brand and version, and the brands.
    // Checked before `ftyp` is copied.
    if ftyp.len() > 16 + 8 + 4 * MAX_COMPATIBLE_BRANDS {
        return Err(E::FileTypeBoxTooLarge);
    }
    match boxes(ftyp, 0, ftyp.len()).as_deref() {
        Some([f]) if f.kind == *b"ftyp" => {}
        _ => return Err(E::NoFileTypeBox),
    }
    if moov.is_empty() {
        return Err(E::NoMovieBox);
    }
    if moov.len() > MAX_MOVIE_BOX_BYTES {
        return Err(E::MovieBoxTooLarge);
    }
    let found = positions(moov)?;

    // Read the file again: the document and plan must be about these bytes.
    let layout = read_layout(&[ftyp, moov].concat()).map_err(|_| E::UnreadableFile)?;
    let [asset] = doc.assets.as_slice() else {
        return Err(E::TracksDiffer);
    };
    let linked =
        translate_layout_with_links(asset.id.clone(), &layout).map_err(|_| E::UnreadableFile)?;
    let facts = SourceFacts::from_mp4(&linked, &layout);
    let read = &linked.timed.translation.presentation;
    let container = &facts.container;
    if &plan.source != container || &plan.target.container != container {
        return Err(E::WrongContainer);
    }
    if plan
        .movie_timescale
        .is_some_and(|t| t != layout.movie.timescale)
    {
        return Err(E::NeedsRemux {
            what: "another movie timescale",
        });
    }
    let tracks = match_tracks(doc, read, &found)?;
    if plan.capability_version != CAPABILITY_VERSION || !validate_plan(doc, &facts, plan).is_empty()
    {
        return Err(E::PlanInvalid);
    }
    if tracks
        .iter()
        .any(|t| !carried(plan, &ItemRef::Track(t.id.clone())))
    {
        return Err(E::NeedsRemux {
            what: "a dropped track",
        });
    }

    let off = |t: &Matched<'_>| plan.not_automatic.contains(&t.id);
    let numbers = group_numbers(doc, read, plan, &tracks)?;
    let renumbered =
        |t: &Matched<'_>| numbers.get(&t.id).copied() != Some(t.header.alternate_group);
    let composition = match &plan.layout {
        LayoutAction::KeepFileValues => {
            // Nothing is written, so the plan must not ask for a change.
            if tracks.iter().any(|t| off(t) != t.file_off || renumbered(t))
                || doc.alternate_groups != read.alternate_groups
                || doc.compositions != read.compositions
            {
                return Err(E::PlanContradictsDocument);
            }
            return Ok(Vec::new());
        }
        LayoutAction::Write(c) => {
            if !carried(plan, &ItemRef::Composition(c.clone())) {
                return Err(E::PlanContradictsDocument);
            }
            Some(c)
        }
        LayoutAction::None => {
            // It would undo a layout the plan says it keeps.
            if plan
                .items
                .iter()
                .any(|i| matches!(&i.item, ItemRef::Composition(c) if carried(plan, &ItemRef::Composition(c.clone()))))
            {
                return Err(E::PlanContradictsDocument);
            }
            None
        }
    };
    if tracks.iter().any(|t| !t.video && renumbered(t)) {
        return Err(E::NeedsRemux {
            what: "a change to a sound or subtitle group",
        });
    }

    let pictures_untouched = doc.compositions == read.compositions
        && doc.alternate_groups == read.alternate_groups
        && tracks.iter().all(|t| !t.video || off(t) == t.file_off)
        && match composition {
            // The layout the reader would choose for this file.
            Some(c) => match &read.default_composition {
                Some(d) => d == c,
                None => matches!(read.compositions.as_slice(), [only] if &only.id == c),
            },
            None => read.compositions.is_empty(),
        };
    if !pictures_untouched && layout.movie.matrix != Mp4TrackHeader::IDENTITY_MATRIX {
        return Err(E::MovieMatrixSet);
    }

    let headers = match composition {
        Some(c) if !pictures_untouched => headers_for(doc, plan, c, &numbers)?,
        _ => Vec::new(),
    };
    let layout_as_read = composition.is_some_and(|c| {
        let find = |d: &VideoPresentation| d.compositions.iter().find(|x| &x.id == c).cloned();
        find(doc) == find(read)
    });
    let quicktime = *container == Container::Mov;
    // Whether this file marks tracks as in the movie (or preview) at all. One
    // that marks none plays every track with `0x1`, so none is asked for.
    let marks = tracks.iter().any(|t| t.header.flags & 0x6 != 0);
    let on: u32 = if marks { 0x3 } else { 0x1 };

    // The new flags of every track.
    let mut flags: Vec<u32> = tracks
        .iter()
        .map(|t| {
            let mut flags = t.header.flags;
            if t.video && pictures_untouched {
                return flags;
            }
            let shown = headers.iter().any(|h| h.track == t.id);
            if t.video && composition.is_some() {
                // A picture the composition does not show is only switched off.
                if shown {
                    flags |= on;
                }
                if !shown || off(t) {
                    flags &= !0x1;
                }
            } else if off(t) {
                flags &= !0x1;
            } else {
                flags |= 0x1;
            }
            flags
        })
        .collect();
    // In a file that uses the mark, a track chosen (switched on, or left on
    // while another of its kind is switched off) must be in the movie, or
    // nothing plays.
    let switched_off: Vec<Option<CompanionKind>> = tracks
        .iter()
        .zip(&flags)
        .filter(|(t, f)| t.header.flags & 0x1 != 0 && **f & 0x1 == 0)
        .map(|(t, _)| t.kind)
        .collect();
    for (t, f) in tracks.iter().zip(flags.iter_mut()) {
        let chosen = *f & 0x1 != 0 && (t.header.flags & 0x1 == 0 || switched_off.contains(&t.kind));
        if marks && chosen && *f & 0x2 == 0 {
            if !t.video {
                return Err(E::NeedsRemux {
                    what: "a sound or subtitle track outside the movie",
                });
            }
            *f |= 0x2;
        }
    }

    // Every view must still have something to show.
    if let Some(c) = composition {
        let comp = doc
            .compositions
            .iter()
            .find(|x| &x.id == c)
            .ok_or(E::PlanContradictsDocument)?;
        for view in &comp.views {
            let members = view_members(doc, &view.source);
            if !tracks
                .iter()
                .zip(&flags)
                .any(|(t, f)| members.contains(&&t.id) && f & on == on)
            {
                return Err(E::PlanContradictsDocument);
            }
        }
    }

    let mut changes = Changes {
        moov,
        offset: moov_offset,
        list: Vec::new(),
    };
    for (t, flags) in tracks.iter().zip(&flags) {
        let id = &t.id;
        changes.put(
            t.at.flags,
            &flags.to_be_bytes()[1..],
            HeaderField::Flags,
            id,
        )?;
        if !t.video || pictures_untouched {
            continue;
        }
        let header = headers.iter().find(|h| h.track == t.id);
        // A picture the composition does not show keeps every other byte.
        if composition.is_some() && header.is_none() {
            if renumbered(t) {
                return Err(E::PlanContradictsDocument);
            }
            continue;
        }
        let n = numbers
            .get(&t.id)
            .copied()
            .unwrap_or(t.header.alternate_group);
        changes.put(
            t.at.group,
            &n.to_be_bytes(),
            HeaderField::AlternateGroup,
            id,
        )?;
        let layer = header.map_or(0, |h| h.layer);
        changes.put(t.at.layer, &layer.to_be_bytes(), HeaderField::Layer, id)?;
        let matrix = header.map_or(Mp4TrackHeader::IDENTITY_MATRIX, |h| h.matrix);
        let (width, height) =
            header.map_or((t.header.width, t.header.height), |h| (h.width, h.height));
        // Only a layout that differs from the file's own asks for a new
        // matrix (the file's own can still differ here, by being moved to
        // start at the canvas corner).
        let asked = header.is_some() && !layout_as_read;
        if !asked && matrix != t.header.matrix && !matrix_loss_allowed(plan, id) {
            return Err(E::DifferenceNotAccepted);
        }
        let resized = (width, height) != (t.header.width, t.header.height);
        if !quicktime && t.header.flags & 0x8 != 0 && (matrix != t.header.matrix || resized) {
            return Err(E::SizeMayNotBePixels);
        }
        changes.put(t.at.matrix, &matrix_bytes(&matrix), HeaderField::Matrix, id)?;
        changes.put(t.at.width, &width.to_be_bytes(), HeaderField::Width, id)?;
        changes.put(t.at.height, &height.to_be_bytes(), HeaderField::Height, id)?;
    }
    let mut list = changes.list;
    list.sort_by_key(|c| c.file_offset);
    Ok(list)
}
