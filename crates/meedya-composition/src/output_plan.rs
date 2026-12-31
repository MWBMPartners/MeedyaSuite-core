// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Output planning (issue #161, slice 7): given a layout document, facts about
//! the file it came from and a wanted output, say what would happen to
//! **every** item: copied as it is, translated, kept as a record, lost, or
//! needing a new encode.
//!
//! **Calculation only.** No file is read or written; nothing is copied,
//! joined, encoded or drawn. The plan **never says a player works**, and
//! never loses anything without saying so: every item of the document and of
//! the facts appears exactly once ([`source_items`], checked by
//! [`validate_plan`]).
//!
//! **A plan with blockers is an answer, not an error.** It is the loss report
//! to show a person. They change the target, the document or an option, or
//! allow the loss codes, and plan again. The default ([`LossPolicy::Refuse`])
//! allows nothing.
//!
//! Decision D-058 (the slice 7 fixes): a turn, a speed, a reference the reader
//! could not turn into the document (`not_read`) and a trim that cannot be
//! checked are always named; `validate_plan` also refuses plans whose claims,
//! layout action, automatic choices, new tracks, times or turns cannot be true.
//!
//! **The layout record** (issue #170; decision D-067). A caller that has a
//! place for one says so in [`OutputOptions::record`]. In
//! [`OutputMode::TracksWithRecord`] and [`OutputMode::Hybrid`] an item the
//! container cannot hold and the record can is then
//! [`Disposition::KeptAsRecord`], **and stays a listed loss**
//! ([`Loss::kept_in_record`]) that needs the same approval as before: only
//! Meedya apps read the record. What the record holds is
//! [`record_document`].
//!
//! See `docs/plans/issue-161-slice7-spec.md` and
//! `docs/plans/issue-161-slice7-fixes.md` for the rules.

use crate::capability::{self, Cell, Container, Feature, Target};
use crate::id::{CompositionId, GroupId, TrackId};
use crate::json::{unstorable, MAX_DOCUMENT_BYTES};
use crate::labels::{CompanionKind, TrackLabels};
use crate::links::{LinkKind, LinkTarget};
use crate::model::{Canvas, VideoPresentation};
use crate::native::Provenance;
use crate::rational::Rational;
use crate::source_facts::{NotExamined, SourceFacts};
use crate::validate::{ModelError, MAX_LINKS, MAX_TRACKS};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The version of the plan's JSON form. A new loss code or warning raises it:
/// a plan is a report to act on now, not a file format to keep.
pub const PLAN_SCHEMA_VERSION: u32 = 2;
/// The most bytes of plan JSON that will be read or written (16 MiB).
pub const MAX_PLAN_BYTES: usize = 16 * 1024 * 1024;
/// The longest text in the facts or the request (bytes).
pub const MAX_PLAN_TEXT_BYTES: usize = 256;
/// The most `unreadable` entries in the facts.
pub const MAX_UNREADABLE: usize = 512;
/// The most `three_d` entries in the facts.
pub const MAX_THREE_D: usize = 256;
/// The most `joined` entries in the facts.
pub const MAX_JOINED: usize = 256;
/// The highest frame rate a flatten request may ask for.
pub const MAX_FRAME_RATE: i64 = 1_000;

// ---------------------------------------------------------------- requests

/// Which of the brief's four output modes is wanted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum OutputMode {
    /// Mode 1: the tracks and their layout as the format itself holds them.
    Native,
    /// Mode 2: the tracks, and a record of the layout beside or in the file.
    TracksWithRecord,
    /// Mode 2 without a layout: the tracks only.
    AlternatesOnly,
    /// Mode 3: one new picture drawn from the shown ones.
    Flatten(FlattenRequest),
    /// Mode 4: the layout, plus a fallback picture for players that cannot
    /// show it.
    Hybrid(HybridFallback),
}

/// What a flattened picture should be. Recorded for whoever encodes; **never
/// carried out here**.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub struct FlattenRequest {
    /// The canvas; `None` means the composition's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<Canvas>,
    /// The frame rate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_rate: Option<Rational>,
    /// A colour description, as text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
}

impl FlattenRequest {
    /// A request that asks for nothing special.
    pub fn new() -> Self {
        Self::default()
    }
}

/// Where a hybrid's fallback picture comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum HybridFallback {
    /// A picture track already in the document, stated (by a `fallback_for`
    /// link to the composition) to stand in for it.
    Existing(TrackId),
    /// A new picture, drawn by whoever encodes.
    Render(FlattenRequest),
}

/// What to do about losses.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LossPolicy {
    /// Allow nothing (the default): a plan with any loss is blocked.
    Refuse,
    /// Allow these loss codes.
    Allow(BTreeSet<LossCode>),
}

impl LossPolicy {
    /// Allow every `Minor` code (and nothing else). Apps may offer this as a
    /// setting.
    pub fn allow_minor() -> Self {
        Self::Allow(
            LossCode::ALL
                .iter()
                .copied()
                .filter(|c| c.severity() == Severity::Minor)
                .collect(),
        )
    }
    /// True when `code` is allowed by this policy.
    pub fn allows(&self, code: LossCode) -> bool {
        match self {
            Self::Refuse => false,
            Self::Allow(s) => s.contains(&code),
        }
    }
}

/// Whether there is a place to keep a layout record beside the output
/// (issue #170; decision D-067). Only the caller knows: planning reads no file.
/// `meedya-sidecar` (`files::record_place`) works it out on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum RecordPlace {
    /// No record is offered (the default).
    #[default]
    NotOffered,
    /// A record can be kept.
    Ready,
    /// A record was wanted and cannot be kept.
    Unavailable(RecordProblem),
}

/// Why a layout record cannot be kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RecordProblem {
    /// Records are switched off.
    Disabled,
    /// The folder cannot be looked into.
    NoFolderAccess,
    /// The file or folder cannot be written to.
    NotWritable,
    /// A newer program wrote the sidecar; it is never written.
    ReadOnlyManifest,
    /// Several entries of the sidecar claim the file.
    EntriesConflict,
    /// The sidecar would be larger than allowed.
    OverLimit,
    /// The sidecar has no entry for the file and none will be supplied.
    NoEntry,
    /// The sidecar is damaged or is not an ordinary file.
    Unreadable,
    /// The entry already holds a newer or unknown record, which is kept.
    NewerRecord,
    /// The layout holds something a sidecar cannot store: a fraction, a whole
    /// number beyond 2^53 - 1, or nesting that is too deep, in a field this
    /// version does not know.
    Unstorable,
}

impl RecordProblem {
    /// Every problem, in order.
    pub const ALL: [RecordProblem; 10] = [
        Self::Disabled,
        Self::NoFolderAccess,
        Self::NotWritable,
        Self::ReadOnlyManifest,
        Self::EntriesConflict,
        Self::OverLimit,
        Self::NoEntry,
        Self::Unreadable,
        Self::NewerRecord,
        Self::Unstorable,
    ];

    /// A stable code: the variant in `snake_case`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::NoFolderAccess => "no_folder_access",
            Self::NotWritable => "not_writable",
            Self::ReadOnlyManifest => "read_only_manifest",
            Self::EntriesConflict => "entries_conflict",
            Self::OverLimit => "over_limit",
            Self::NoEntry => "no_entry",
            Self::Unreadable => "unreadable",
            Self::NewerRecord => "newer_record",
            Self::Unstorable => "unstorable",
        }
    }
}

/// What the person asked for, besides the target.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct OutputOptions {
    /// The mode.
    pub mode: OutputMode,
    /// What to do about losses.
    pub loss_policy: LossPolicy,
    /// Which composition to use; `None` means the default one, or the only
    /// actionable one.
    pub composition: Option<CompositionId>,
    /// Tracks to leave out on purpose (and everything that belongs to them).
    pub leave_out: BTreeSet<TrackId>,
    /// The picture that plays by itself when no layout can be held.
    pub main_video: Option<TrackId>,
    /// Which member to draw for a group in a flatten.
    pub group_choice: BTreeMap<GroupId, TrackId>,
    /// Whether a layout record can be kept (issue #170; decision D-067).
    pub record: RecordPlace,
}

impl OutputOptions {
    /// `Native`, `Refuse`, nothing else asked for.
    pub fn new() -> Self {
        Self {
            mode: OutputMode::Native,
            loss_policy: LossPolicy::Refuse,
            composition: None,
            leave_out: BTreeSet::new(),
            main_video: None,
            group_choice: BTreeMap::new(),
            record: RecordPlace::NotOffered,
        }
    }
}

impl Default for OutputOptions {
    fn default() -> Self {
        Self::new()
    }
}

// ------------------------------------------------------------------ losses

/// Why something is lost. Order here is the order in every list of codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum LossCode {
    /// The target container is not one this library plans for.
    TargetNotSupported,
    /// The target container does not hold this track's codec.
    TrackNotHeld,
    /// A track's codec is not known and the target (WebM) needs it.
    CodecNotKnown,
    /// The track was left out on request.
    TrackLeftOut,
    /// A left-out track is named by this item, which cannot be carried alone.
    NamesMissingTrack,
    /// A member of a group was left out on request.
    GroupMemberLeftOut,
    /// The composition was left out on request.
    CompositionLeftOut,
    /// The original picture is replaced by the drawn one.
    OriginalReplaced,
    /// The layout is flattened into one picture.
    LayoutFlattened,
    /// A track the reader had read is no longer in the document.
    TrackRemoved,
    /// A track the reader could not put in the document.
    TrackUnreadable,
    /// A stored field of a track has no checked mapping.
    TrackFieldLost,
    /// The position does not fit the target's header.
    PlacementNotStorable,
    /// The fit (contain or cover) cannot be stored.
    FitChanged,
    /// The time map cannot be stored.
    TimeMapLost,
    /// The "chosen by itself" mark cannot be kept as stated.
    DefaultFlagLost,
    /// Roles with no place in the target.
    RolesLost,
    /// A language with no place in the target.
    LanguageLost,
    /// A language cut to its first part.
    LanguageShortened,
    /// A default or forced subtitle choice with no place in the target.
    SubtitleChoiceLost,
    /// The hybrid's "stands in for the composition" link has no place.
    FallbackLinkLost,
    /// A 3D mark with no place in the target.
    StereoMarkLost,
    /// One track per eye has no place in the target.
    StereoPairLost,
    /// A joined track has no place in the target.
    JoinedPartsLost,
    /// A picture not drawn into a flatten.
    VideoNotInFlatten,
    /// HDR with fixed values lost in a flatten.
    HdrLost,
    /// HDR with changing values lost in a flatten.
    DynamicHdrLost,
    /// Both eyes in one stream lost in a flatten.
    StereoLost,
    /// The composition has no place in the target.
    CompositionLost,
    /// The target holds one layout; this is another.
    ExtraCompositionLost,
    /// An alternates group has no place in the target.
    AlternatesLost,
    /// A schedule (`shown`) has no place in the target.
    ScheduleLost,
    /// A link has no place in the target.
    LinkLost,
    /// A field this version does not know has no place in the target.
    UnknownFieldLost,
    /// A sound or subtitle group has no place in the target.
    CompanionGroupLost,
    /// An item that is only a record has no place in the target.
    RecordLost,
    /// A position stored to the nearest value.
    PlacementRounded,
    /// The canvas read back differs from the one asked for.
    CanvasChanged,
    /// A time stored to the nearest tick.
    TimeNotExact,
    /// Whether a trim would hide a picture could not be checked (the file's
    /// first or last picture time is not known). **The one Minor code whose
    /// meaning is "could not be checked", not "nothing changes"**: it blocks
    /// under `Refuse`, and `allow_minor()` lets it pass.
    TrimNotChecked,
    /// The "original language" mark has no place in the target.
    OriginalFlagLost,
    /// A title with no place in the target.
    TitleLost,
}

impl LossCode {
    /// Every code, in order.
    pub const ALL: [LossCode; 42] = [
        LossCode::TargetNotSupported,
        LossCode::TrackNotHeld,
        LossCode::CodecNotKnown,
        LossCode::TrackLeftOut,
        LossCode::NamesMissingTrack,
        LossCode::GroupMemberLeftOut,
        LossCode::CompositionLeftOut,
        LossCode::OriginalReplaced,
        LossCode::LayoutFlattened,
        LossCode::TrackRemoved,
        LossCode::TrackUnreadable,
        LossCode::TrackFieldLost,
        LossCode::PlacementNotStorable,
        LossCode::FitChanged,
        LossCode::TimeMapLost,
        LossCode::DefaultFlagLost,
        LossCode::RolesLost,
        LossCode::LanguageLost,
        LossCode::LanguageShortened,
        LossCode::SubtitleChoiceLost,
        LossCode::FallbackLinkLost,
        LossCode::StereoMarkLost,
        LossCode::StereoPairLost,
        LossCode::JoinedPartsLost,
        LossCode::VideoNotInFlatten,
        LossCode::HdrLost,
        LossCode::DynamicHdrLost,
        LossCode::StereoLost,
        LossCode::CompositionLost,
        LossCode::ExtraCompositionLost,
        LossCode::AlternatesLost,
        LossCode::ScheduleLost,
        LossCode::LinkLost,
        LossCode::UnknownFieldLost,
        LossCode::CompanionGroupLost,
        LossCode::RecordLost,
        LossCode::PlacementRounded,
        LossCode::CanvasChanged,
        LossCode::TimeNotExact,
        LossCode::TrimNotChecked,
        LossCode::OriginalFlagLost,
        LossCode::TitleLost,
    ];

    /// A stable code: the variant in `snake_case`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::TargetNotSupported => "target_not_supported",
            Self::TrackNotHeld => "track_not_held",
            Self::CodecNotKnown => "codec_not_known",
            Self::TrackLeftOut => "track_left_out",
            Self::NamesMissingTrack => "names_missing_track",
            Self::GroupMemberLeftOut => "group_member_left_out",
            Self::CompositionLeftOut => "composition_left_out",
            Self::OriginalReplaced => "original_replaced",
            Self::LayoutFlattened => "layout_flattened",
            Self::TrackRemoved => "track_removed",
            Self::TrackUnreadable => "track_unreadable",
            Self::TrackFieldLost => "track_field_lost",
            Self::PlacementNotStorable => "placement_not_storable",
            Self::FitChanged => "fit_changed",
            Self::TimeMapLost => "time_map_lost",
            Self::DefaultFlagLost => "default_flag_lost",
            Self::RolesLost => "roles_lost",
            Self::LanguageLost => "language_lost",
            Self::LanguageShortened => "language_shortened",
            Self::SubtitleChoiceLost => "subtitle_choice_lost",
            Self::FallbackLinkLost => "fallback_link_lost",
            Self::StereoMarkLost => "stereo_mark_lost",
            Self::StereoPairLost => "stereo_pair_lost",
            Self::JoinedPartsLost => "joined_parts_lost",
            Self::VideoNotInFlatten => "video_not_in_flatten",
            Self::HdrLost => "hdr_lost",
            Self::DynamicHdrLost => "dynamic_hdr_lost",
            Self::StereoLost => "stereo_lost",
            Self::CompositionLost => "composition_lost",
            Self::ExtraCompositionLost => "extra_composition_lost",
            Self::AlternatesLost => "alternates_lost",
            Self::ScheduleLost => "schedule_lost",
            Self::LinkLost => "link_lost",
            Self::UnknownFieldLost => "unknown_field_lost",
            Self::CompanionGroupLost => "companion_group_lost",
            Self::RecordLost => "record_lost",
            Self::PlacementRounded => "placement_rounded",
            Self::CanvasChanged => "canvas_changed",
            Self::TimeNotExact => "time_not_exact",
            Self::TrimNotChecked => "trim_not_checked",
            Self::OriginalFlagLost => "original_flag_lost",
            Self::TitleLost => "title_lost",
        }
    }

    /// `Minor` means no picture, sound, automatic choice or accessibility
    /// mark changes; everything else is `Major`. **`TrimNotChecked` is the
    /// exception in meaning:** it is Minor because a trim that hides nothing
    /// is the usual case, but it says "could not be checked", not "nothing
    /// changes".
    pub fn severity(&self) -> Severity {
        match self {
            Self::CompanionGroupLost
            | Self::RecordLost
            | Self::PlacementRounded
            | Self::CanvasChanged
            | Self::TimeNotExact
            | Self::TrimNotChecked
            | Self::OriginalFlagLost
            | Self::TitleLost => Severity::Minor,
            _ => Severity::Major,
        }
    }

    /// The tracker issue this loss is waiting for, if any.
    pub fn waiting_for(&self) -> Option<&'static str> {
        match self {
            Self::FallbackLinkLost
            | Self::CompositionLost
            | Self::ExtraCompositionLost
            | Self::AlternatesLost
            | Self::ScheduleLost
            | Self::LinkLost
            | Self::UnknownFieldLost
            | Self::CompanionGroupLost
            | Self::RecordLost => Some("#170"),
            Self::StereoPairLost => Some("#185"),
            Self::TitleLost => Some("#180"),
            _ => None,
        }
    }

    /// False for the three codes no policy can allow: the plan cannot be made
    /// to work by accepting them.
    pub fn can_be_allowed(&self) -> bool {
        !matches!(
            self,
            Self::TargetNotSupported | Self::TrackNotHeld | Self::CodecNotKnown
        )
    }

    /// True for the six codes that only ever come from the person's own
    /// request (`allowed_by: Request`), so they never block.
    pub fn is_request_only(&self) -> bool {
        matches!(
            self,
            Self::TrackLeftOut
                | Self::NamesMissingTrack
                | Self::GroupMemberLeftOut
                | Self::CompositionLeftOut
                | Self::OriginalReplaced
                | Self::LayoutFlattened
        )
    }
}

/// How serious a loss is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Severity {
    /// A picture, sound, automatic choice or accessibility mark changes.
    Major,
    /// None of those change.
    Minor,
}

/// Who allowed a loss.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum AllowedBy {
    /// The person asked for it (leave a track out, flatten).
    Request,
    /// The loss policy allows the code.
    Policy,
}

/// One thing lost, or partly lost.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Loss {
    /// What is lost.
    pub item: ItemRef,
    /// Why.
    pub code: LossCode,
    /// How serious.
    pub severity: Severity,
    /// Who allowed it, if anyone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_by: Option<AllowedBy>,
    /// What exactly (track numbers, field names, role words), as text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub detail: Vec<String>,
    /// The tracker issue this is waiting for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_for: Option<String>,
    /// The layout record keeps it: it is not in the output file, and only
    /// Meedya apps will use it. **It is still a loss** and needs the same
    /// approval.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept_in_record: bool,
}

// ------------------------------------------------------------------- items

/// Which label of a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum LabelField {
    /// The language.
    Language,
    /// The "original language" mark.
    Original,
    /// The "chosen by itself" mark.
    Default,
    /// The roles.
    Roles,
    /// The title.
    Title,
}

impl LabelField {
    /// Every field, in plan order.
    pub const ALL: [LabelField; 5] = [
        LabelField::Language,
        LabelField::Original,
        LabelField::Default,
        LabelField::Roles,
        LabelField::Title,
    ];
}

/// One thing the plan must account for.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ItemRef {
    /// Fields this version does not know, at a named place (`document`,
    /// `asset f`, `track v1`, `labels of v1`, `time map of v1`, `group g`,
    /// `composition pip`, `view 1 of pip`, `link 0`).
    UnknownFields(String),
    /// A video or companion track (its stream).
    Track(TrackId),
    /// A track's time map.
    TimeMap(TrackId),
    /// One label of a track.
    Label {
        /// The track.
        track: TrackId,
        /// Which label.
        field: LabelField,
    },
    /// A track the reader had read that the document no longer has.
    RemovedTrack(TrackId),
    /// The nth entry of the facts' `unreadable`.
    Unreadable(usize),
    /// The nth entry of the facts' `not_read`: something the reader could not
    /// turn into the document.
    NotRead(usize),
    /// A group of alternate pictures.
    AlternateGroup(GroupId),
    /// A group of alternate sound or subtitle tracks.
    CompanionGroup(GroupId),
    /// A composition.
    Composition(CompositionId),
    /// A view's schedule (`shown`).
    Schedule {
        /// The composition.
        composition: CompositionId,
        /// The view's index.
        view: usize,
    },
    /// The nth link of the document.
    Link(usize),
    /// The nth entry of the facts' `three_d`.
    ThreeD(usize),
    /// The nth entry of the facts' `joined`.
    Joined(usize),
    /// The nth new track of the plan (appears only in losses).
    NewTrack(usize),
}

/// What happens to one item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Disposition {
    /// Same container family and the file already says exactly this: its
    /// bytes may stay.
    CopyNative,
    /// Carried, written in the target's own fields. For a track, its samples
    /// are copied as they are, except the tracks named in the plan's
    /// `samples_not_bit_for_bit` warning (a text cue is wrapped differently
    /// by each container).
    CopyTranslated,
    /// Kept only as our own record.
    KeptAsRecord,
    /// Not carried, for this reason.
    Dropped(LossCode),
    /// Needs a new encode (only in `Flatten`).
    NeedsReencode,
    /// Cannot be carried, and no policy can allow it.
    NotSupported,
}

/// One item and what happens to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PlannedItem {
    /// The item.
    pub item: ItemRef,
    /// What happens to it.
    pub disposition: Disposition,
}

/// What a writer does about the layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum LayoutAction {
    /// No layout: a writer in the ISO family gives every carried picture the
    /// identity matrix and layer 0, so an old layout does not live on.
    None,
    /// Leave the stored position, group and on/off values alone.
    KeepFileValues,
    /// Write this composition (ISO: slice 9 calls `plan_headers`; Matroska
    /// family: set `DisplayWidth` and `DisplayHeight` to the canvas). **In the
    /// ISO family a picture the composition does not show keeps its stored
    /// header and is only switched off.**
    Write(CompositionId),
}

/// A picture someone else will have to encode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct NewTrack {
    /// The composition it shows.
    pub composition: CompositionId,
    /// The tracks drawn into it, in view order.
    pub shows: Vec<TrackId>,
    /// What was asked for.
    pub request: FlattenRequest,
    /// Whether a player may choose it by itself.
    pub automatic: bool,
    /// True for a hybrid's fallback, which stands in for the layout.
    pub stands_in: bool,
}

/// Why a plan cannot proceed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Blocker {
    /// These loss codes are not allowed.
    LossesNotAllowed {
        /// The codes, in code order.
        codes: Vec<LossCode>,
    },
    /// Several pictures would play together, on top of each other, or none
    /// would play by itself, and the document does not say how they relate.
    RelationNotStated {
        /// The pictures.
        tracks: Vec<TrackId>,
    },
    /// A group has no member chosen for a flatten.
    MemberNotChosen {
        /// The group.
        group: GroupId,
    },
    /// Something needs a record and none is offered (or the container cannot
    /// have one).
    RecordMissing,
    /// Something needs a record and the place for it cannot be used.
    RecordUnavailable {
        /// Why.
        problem: RecordProblem,
    },
}

/// Something worth knowing that does not stop the plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PlanWarning {
    /// No player has been tested on what this plan carries.
    PlayersNotMeasured,
    /// The format text for these features could not be read.
    FormatTextNotChecked {
        /// The features.
        features: Vec<Feature>,
    },
    /// The profile or brand is recorded, never interpreted.
    ProfileNotChecked,
    /// The codec of these tracks is unknown or not on a checked list.
    CodecNotChecked {
        /// The tracks.
        tracks: Vec<TrackId>,
    },
    /// The set-up data of these streams may need its own mapping.
    StreamExtrasNotChecked {
        /// The tracks.
        tracks: Vec<TrackId>,
    },
    /// The samples of these tracks are re-wrapped by the target, not copied
    /// bit for bit (a text cue is wrapped differently by each container).
    SamplesNotBitForBit {
        /// The tracks.
        tracks: Vec<TrackId>,
    },
    /// HDR or 3D facts of these pictures are not known.
    PictureFactsUnknown {
        /// The tracks.
        tracks: Vec<TrackId>,
    },
    /// The media timescale of these tracks is not known.
    TimeStepNotChecked {
        /// The tracks.
        tracks: Vec<TrackId>,
    },
    /// Track numbers and UIDs are new; anything outside that names them must
    /// be remapped.
    NativeIdsChange,
    /// One track of a kind was kept automatic; the others were not.
    AutomaticChoiceMade {
        /// Sound or subtitles.
        kind: CompanionKind,
        /// The track kept automatic, if any.
        kept: Option<TrackId>,
        /// The tracks marked not automatic.
        others: Vec<TrackId>,
    },
    /// These tracks were switched on by the plan because nothing else of
    /// their kind would play by itself (pictures first).
    MadeAutomatic {
        /// The tracks.
        tracks: Vec<TrackId>,
    },
    /// This library cannot encode; someone else must.
    EncodeNeeded,
    /// The canvas asked for has another shape from the composition's.
    CanvasShapeDiffers,
    /// Nothing makes a player choose the fallback.
    FallbackNotAutomatic,
    /// Something the reader did not examine.
    NotExamined {
        /// What.
        what: NotExamined,
    },
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct OutputPlan {
    /// [`PLAN_SCHEMA_VERSION`].
    pub schema_version: u32,
    /// [`CAPABILITY_VERSION`] when the plan was made.
    pub capability_version: u32,
    /// The container the document came from.
    pub source: Container,
    /// The wanted output.
    pub target: Target,
    /// The mode.
    pub mode: OutputMode,
    /// The loss codes the policy allowed, in code order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_losses: Vec<LossCode>,
    /// Every item and what happens to it, in [`source_items`] order.
    pub items: Vec<PlannedItem>,
    /// What a writer does about the layout.
    pub layout: LayoutAction,
    /// Carried tracks the writer must mark "not chosen by itself": ISO flag
    /// `0x1` off; Matroska family `FlagDefault` 0, **never `FlagEnabled` 0**
    /// ("not usable").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_automatic: Vec<TrackId>,
    /// The timescale to write; every kept edit list stays exact in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub movie_timescale: Option<u32>,
    /// Pictures someone else must encode.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub new_tracks: Vec<NewTrack>,
    /// Everything lost, in item order, `NewTrack` last.
    pub losses: Vec<Loss>,
    /// Things worth knowing.
    pub warnings: Vec<PlanWarning>,
    /// Why it cannot proceed, if it cannot.
    pub blockers: Vec<Blocker>,
}

impl OutputPlan {
    /// True when there are no blockers.
    pub fn can_proceed(&self) -> bool {
        self.blockers.is_empty()
    }

    /// True when someone must encode a new picture.
    pub fn needs_encode(&self) -> bool {
        !self.new_tracks.is_empty()
    }

    /// The plan as JSON. Fields are in declaration order; `layout`, `items`,
    /// `losses`, `warnings` and `blockers` are always written, other empty
    /// lists and `None` are left out.
    ///
    /// # Errors
    ///
    /// [`PlanDocumentError::TooLarge`] over [`MAX_PLAN_BYTES`].
    pub fn to_json(&self) -> Result<String, PlanDocumentError> {
        let text = serde_json::to_string(self)?;
        if text.len() > MAX_PLAN_BYTES {
            return Err(PlanDocumentError::TooLarge {
                found: text.len(),
                max: MAX_PLAN_BYTES,
            });
        }
        Ok(text)
    }

    /// Reads a plan: size first, then the version alone, then the rest.
    ///
    /// # Errors
    ///
    /// A [`PlanDocumentError`].
    pub fn from_json(bytes: &[u8]) -> Result<Self, PlanDocumentError> {
        if bytes.len() > MAX_PLAN_BYTES {
            return Err(PlanDocumentError::TooLarge {
                found: bytes.len(),
                max: MAX_PLAN_BYTES,
            });
        }
        #[derive(Deserialize)]
        struct VersionOnly {
            schema_version: u64,
        }
        let v: VersionOnly = serde_json::from_slice(bytes)?;
        if v.schema_version != u64::from(PLAN_SCHEMA_VERSION) {
            return Err(PlanDocumentError::UnsupportedVersion {
                found: v.schema_version,
                supported: PLAN_SCHEMA_VERSION,
            });
        }
        Ok(serde_json::from_slice(bytes)?)
    }
}

/// Why a plan's JSON could not be written or read.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PlanDocumentError {
    /// Over [`MAX_PLAN_BYTES`].
    #[error("the plan is {found} bytes; at most {max} are allowed")]
    TooLarge {
        /// Its size.
        found: usize,
        /// The limit.
        max: usize,
    },
    /// Not readable.
    #[error("not a readable plan: {0}")]
    Json(#[from] serde_json::Error),
    /// A version this code does not read.
    #[error("plan version {found} is not supported (this version handles {supported})")]
    UnsupportedVersion {
        /// The version found.
        found: u64,
        /// The version handled.
        supported: u32,
    },
}

impl PlanDocumentError {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::TooLarge { .. } => "too_large",
            Self::Json(_) => "json",
            Self::UnsupportedVersion { .. } => "unsupported_version",
        }
    }
}

// ------------------------------------------------------------------ errors

/// Why no plan could be made. (A blocked plan is **not** an error.)
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum OutputPlanError {
    /// The document's schema version is not one this code handles.
    #[error("the document's schema version {found} is not supported")]
    UnsupportedSchema {
        /// The version found.
        found: u32,
    },
    /// The document (or `as_read`) is invalid.
    #[error("the document is invalid ({} fault(s))", .0.len())]
    InvalidDocument(Vec<ModelError>),
    /// More than one source file; two files share no proven clock (#178).
    #[error("the document names {found} assets; one source file only")]
    SeveralAssets {
        /// How many.
        found: usize,
    },
    /// The facts are not usable.
    #[error("the facts are not usable: {what}")]
    InvalidFacts {
        /// What is wrong.
        what: &'static str,
    },
    /// A track named in a request is not in the document.
    #[error("no track {track}")]
    UnknownTrack {
        /// The track.
        track: TrackId,
    },
    /// The composition named in the request does not exist.
    #[error("no such composition")]
    UnknownComposition,
    /// The composition named is a record, not an instruction.
    #[error("the composition is a record, not an instruction")]
    NotActionable,
    /// Several compositions could be used and none was chosen.
    #[error("{found} compositions could be used; choose one")]
    CompositionNotChosen {
        /// How many.
        found: usize,
    },
    /// A flatten or hybrid needs a composition and there is none.
    #[error("there is no composition to draw")]
    NoComposition,
    /// A request value is not usable.
    #[error("the request is not usable: {what}")]
    InvalidRequest {
        /// What is wrong.
        what: &'static str,
    },
    /// A hybrid names a fallback with no stated link.
    #[error("track {track} is not stated to stand in for the composition")]
    FallbackNotStated {
        /// The track.
        track: TrackId,
    },
    /// The policy allows a code that no policy can allow.
    #[error("the loss {code:?} cannot be allowed")]
    CannotBeAllowed {
        /// The code.
        code: LossCode,
    },
    /// The plan failed its own accounting check (not expected).
    #[error("the plan failed its own accounting check ({} fault(s))", .0.len())]
    InvalidResult(Vec<PlanFault>),
}

impl OutputPlanError {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnsupportedSchema { .. } => "unsupported_schema",
            Self::InvalidDocument(_) => "invalid_document",
            Self::SeveralAssets { .. } => "several_assets",
            Self::InvalidFacts { .. } => "invalid_facts",
            Self::UnknownTrack { .. } => "unknown_track",
            Self::UnknownComposition => "unknown_composition",
            Self::NotActionable => "not_actionable",
            Self::CompositionNotChosen { .. } => "composition_not_chosen",
            Self::NoComposition => "no_composition",
            Self::InvalidRequest { .. } => "invalid_request",
            Self::FallbackNotStated { .. } => "fallback_not_stated",
            Self::CannotBeAllowed { .. } => "cannot_be_allowed",
            Self::InvalidResult(_) => "invalid_result",
        }
    }
}

/// A fault found by [`validate_plan`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PlanFault {
    /// The plan's schema version is not [`PLAN_SCHEMA_VERSION`].
    WrongVersion {
        /// The version found.
        found: u32,
    },
    /// An item of the document or facts is not in the plan.
    MissingItem(ItemRef),
    /// An item appears more than once.
    RepeatedItem(ItemRef),
    /// An item is in the plan and not in the document or facts.
    UnexpectedItem(ItemRef),
    /// The items are all there but not in order.
    WrongOrder,
    /// `Dropped(code)` or `NotSupported` with no loss to match.
    DroppedWithoutLoss(ItemRef),
    /// A loss names an item the plan does not have.
    LossWithoutItem(ItemRef),
    /// A loss's severity is not its code's.
    WrongSeverity {
        /// The item.
        item: ItemRef,
        /// The code.
        code: LossCode,
    },
    /// `allowed_by` is not backed by the policy or the code's row.
    NotAllowed {
        /// The item.
        item: ItemRef,
        /// The code.
        code: LossCode,
    },
    /// The blockers do not match the losses nobody allowed.
    BlockerMismatch,
    /// `KeptAsRecord` where no cell can hold a record.
    RecordNotPossible(ItemRef),
    /// `KeptAsRecord` without a loss marked as kept in the record.
    KeptWithoutLoss(ItemRef),
    /// A loss marked as kept in the record that the record would not hold.
    KeptClaimNotPossible(ItemRef),
    /// A track named by the plan is not in the document.
    UnknownTrackNamed(TrackId),
    /// `CopyNative` or `CopyTranslated` claims more than is there: off a kept
    /// route, or naming something not carried.
    ClaimNotPossible(ItemRef),
    /// The layout action cannot be true of the file or the composition.
    LayoutMismatch,
    /// Every carried picture (or sound) is marked not automatic.
    NothingAutomatic {
        /// True for pictures, false for sound.
        picture: bool,
    },
    /// The plan names a dropped track as not automatic, shown or made
    /// automatic.
    DroppedTrackNamed(TrackId),
    /// A new track shows a composition the plan drops or lacks.
    NewTrackWithoutLayout(usize),
    /// A time the target cannot hold is not reported.
    TimeNotHeld(ItemRef),
    /// A turned picture is carried without the loss of its turn.
    TurnNotNamed(TrackId),
}

impl PlanFault {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::WrongVersion { .. } => "wrong_version",
            Self::MissingItem(_) => "missing_item",
            Self::RepeatedItem(_) => "repeated_item",
            Self::UnexpectedItem(_) => "unexpected_item",
            Self::WrongOrder => "wrong_order",
            Self::DroppedWithoutLoss(_) => "dropped_without_loss",
            Self::LossWithoutItem(_) => "loss_without_item",
            Self::WrongSeverity { .. } => "wrong_severity",
            Self::NotAllowed { .. } => "not_allowed",
            Self::BlockerMismatch => "blocker_mismatch",
            Self::RecordNotPossible(_) => "record_not_possible",
            Self::KeptWithoutLoss(_) => "kept_without_loss",
            Self::KeptClaimNotPossible(_) => "kept_claim_not_possible",
            Self::UnknownTrackNamed(_) => "unknown_track_named",
            Self::ClaimNotPossible(_) => "claim_not_possible",
            Self::LayoutMismatch => "layout_mismatch",
            Self::NothingAutomatic { .. } => "nothing_automatic",
            Self::DroppedTrackNamed(_) => "dropped_track_named",
            Self::NewTrackWithoutLayout(_) => "new_track_without_layout",
            Self::TimeNotHeld(_) => "time_not_held",
            Self::TurnNotNamed(_) => "turn_not_named",
        }
    }
}

// ----------------------------------------------------------------- planning

/// Plans the output of `doc` to `target`.
///
/// Calculation only. The plan accounts for every item of `doc` and `facts`
/// exactly once. A plan with blockers is a result, not an error.
///
/// # Errors
///
/// An [`OutputPlanError`] for a document, facts or request that cannot be
/// planned.
pub fn plan_output(
    doc: &VideoPresentation,
    facts: &SourceFacts,
    target: &Target,
    options: &OutputOptions,
) -> Result<OutputPlan, OutputPlanError> {
    crate::output_rules::plan(doc, facts, target, options, capability::capabilities())
}

/// Checks that a plan accounts for the document and facts: every item exactly
/// once and in order, every drop matched by a loss, severities, permissions,
/// blockers, records and named tracks. Reports **all** faults found.
pub fn validate_plan(
    doc: &VideoPresentation,
    facts: &SourceFacts,
    plan: &OutputPlan,
) -> Vec<PlanFault> {
    validate_with(capability::capabilities(), doc, facts, plan)
}

pub(crate) fn validate_with(
    table: &[Cell],
    doc: &VideoPresentation,
    facts: &SourceFacts,
    plan: &OutputPlan,
) -> Vec<PlanFault> {
    let mut faults = Vec::new();
    if plan.schema_version != PLAN_SCHEMA_VERSION {
        faults.push(PlanFault::WrongVersion {
            found: plan.schema_version,
        });
    }
    // Items: every one exactly once, then in order.
    let expected = source_items(doc, facts);
    let mut counts: std::collections::HashMap<&ItemRef, usize> = std::collections::HashMap::new();
    for p in &plan.items {
        *counts.entry(&p.item).or_default() += 1;
    }
    let want: std::collections::HashSet<&ItemRef> = expected.iter().collect();
    let mut set_ok = true;
    for e in &expected {
        if !counts.contains_key(e) {
            faults.push(PlanFault::MissingItem(e.clone()));
            set_ok = false;
        }
    }
    let mut reported: std::collections::HashSet<&ItemRef> = std::collections::HashSet::new();
    for p in &plan.items {
        let n = counts.get(&p.item).copied().unwrap_or(0);
        if !want.contains(&p.item) {
            if reported.insert(&p.item) {
                faults.push(PlanFault::UnexpectedItem(p.item.clone()));
            }
            set_ok = false;
        } else if n > 1 && reported.insert(&p.item) {
            faults.push(PlanFault::RepeatedItem(p.item.clone()));
            set_ok = false;
        }
    }
    if set_ok && plan.items.iter().map(|p| &p.item).ne(expected.iter()) {
        faults.push(PlanFault::WrongOrder);
    }
    // Drops need losses.
    for p in &plan.items {
        let has = |code: Option<LossCode>| {
            plan.losses
                .iter()
                .any(|l| l.item == p.item && code.is_none_or(|c| l.code == c))
        };
        match p.disposition {
            Disposition::Dropped(c) if !has(Some(c)) => {
                faults.push(PlanFault::DroppedWithoutLoss(p.item.clone()));
            }
            Disposition::NotSupported if !has(None) => {
                faults.push(PlanFault::DroppedWithoutLoss(p.item.clone()));
            }
            Disposition::KeptAsRecord => {
                let holds =
                    capability::lookup(table, Feature::LayoutRecord, &plan.target.container)
                        .is_some_and(|c| {
                            matches!(
                                c.holds,
                                capability::Holds::Native | capability::Holds::Subset
                            )
                        });
                if !holds {
                    faults.push(PlanFault::RecordNotPossible(p.item.clone()));
                }
                if !plan
                    .losses
                    .iter()
                    .any(|l| l.item == p.item && l.kept_in_record)
                {
                    faults.push(PlanFault::KeptWithoutLoss(p.item.clone()));
                }
            }
            _ => {}
        }
    }
    // Losses.
    for l in &plan.losses {
        let known = match &l.item {
            ItemRef::NewTrack(i) => *i < plan.new_tracks.len(),
            other => plan.items.iter().any(|p| &p.item == other),
        };
        if !known {
            faults.push(PlanFault::LossWithoutItem(l.item.clone()));
        }
        if l.severity != l.code.severity() {
            faults.push(PlanFault::WrongSeverity {
                item: l.item.clone(),
                code: l.code,
            });
        }
        let bad = match l.allowed_by {
            Some(AllowedBy::Policy) => {
                !plan.allowed_losses.contains(&l.code)
                    || !l.code.can_be_allowed()
                    || l.code.is_request_only()
            }
            Some(AllowedBy::Request) => !l.code.is_request_only(),
            None => l.code.is_request_only(),
        };
        if bad {
            faults.push(PlanFault::NotAllowed {
                item: l.item.clone(),
                code: l.code,
            });
        }
    }
    // Claims that the record keeps something.
    if plan.losses.iter().any(|l| l.kept_in_record) {
        let holds = capability::lookup(table, Feature::LayoutRecord, &plan.target.container)
            .is_some_and(|c| {
                matches!(
                    c.holds,
                    capability::Holds::Native | capability::Holds::Subset
                )
            });
        let mode = matches!(
            plan.mode,
            OutputMode::TracksWithRecord | OutputMode::Hybrid(_)
        );
        let kept = record_document(doc, &plan.items);
        let fits = record_unfit(doc, &kept, &plan.new_tracks).is_none();
        for l in plan.losses.iter().filter(|l| l.kept_in_record) {
            let there = match &l.item {
                ItemRef::NewTrack(i) => plan.new_tracks.get(*i).is_some_and(|n| {
                    n.stands_in && kept.compositions.iter().any(|c| c.id == n.composition)
                }),
                item => {
                    record_holds(doc, &kept, item)
                        && plan.items.iter().any(|p| {
                            &p.item == item
                                && matches!(
                                    p.disposition,
                                    Disposition::KeptAsRecord
                                        | Disposition::CopyNative
                                        | Disposition::CopyTranslated
                                )
                        })
                }
            };
            if !(holds && mode && there && fits && kept_code_fits(doc, plan, l)) {
                faults.push(PlanFault::KeptClaimNotPossible(l.item.clone()));
            }
        }
    }
    // Blockers.
    let mut unallowed: Vec<LossCode> = plan
        .losses
        .iter()
        .filter(|l| l.allowed_by.is_none())
        .map(|l| l.code)
        .collect();
    unallowed.sort();
    unallowed.dedup();
    let listed: Vec<&Vec<LossCode>> = plan
        .blockers
        .iter()
        .filter_map(|b| match b {
            Blocker::LossesNotAllowed { codes } => Some(codes),
            _ => None,
        })
        .collect();
    let ok = if unallowed.is_empty() {
        listed.is_empty()
    } else {
        listed.len() == 1 && *listed[0] == unallowed
    };
    if !ok {
        faults.push(PlanFault::BlockerMismatch);
    }
    // Named tracks.
    let known_track = |t: &TrackId| {
        doc.tracks.iter().any(|x| &x.id == t) || doc.companion_tracks.iter().any(|x| &x.id == t)
    };
    for t in &plan.not_automatic {
        if !known_track(t) {
            faults.push(PlanFault::UnknownTrackNamed(t.clone()));
        }
    }
    for n in &plan.new_tracks {
        for t in &n.shows {
            if !known_track(t) {
                faults.push(PlanFault::UnknownTrackNamed(t.clone()));
            }
        }
    }
    new_faults(table, doc, facts, plan, &mut faults);
    faults
}

/// The faults that need the document and facts to judge a claim: copies that
/// name something not there, a layout that cannot be true, nothing playing
/// by itself, times the target cannot hold, a turn not named.
fn new_faults(
    _table: &[Cell],
    doc: &VideoPresentation,
    facts: &SourceFacts,
    plan: &OutputPlan,
    faults: &mut Vec<PlanFault>,
) {
    use crate::model::ViewSource;
    let tgt = &plan.target.container;
    if matches!(tgt, Container::Other(_)) {
        return;
    }
    let src = &plan.source;
    let kept = kept_route(src, tgt);
    let disp = |i: &ItemRef| {
        plan.items
            .iter()
            .find(|p| &p.item == i)
            .map(|p| p.disposition)
    };
    let is_copy = |d: Option<Disposition>| {
        matches!(
            d,
            Some(Disposition::CopyNative | Disposition::CopyTranslated)
        )
    };
    let in_doc = |t: &TrackId| {
        doc.tracks.iter().any(|x| &x.id == t) || doc.companion_tracks.iter().any(|x| &x.id == t)
    };
    // "Carried": in the document and not dropped (NotSupported counts as
    // there, as in the planner's rule 2).
    let track_carried = |t: &TrackId| {
        in_doc(t)
            && !matches!(
                disp(&ItemRef::Track(t.clone())),
                Some(Disposition::Dropped(_)) | None
            )
    };
    let left_out = |t: &TrackId| {
        matches!(
            disp(&ItemRef::Track(t.clone())),
            Some(Disposition::Dropped(LossCode::TrackLeftOut))
        )
    };
    let comp_carried = |c: &CompositionId| is_copy(disp(&ItemRef::Composition(c.clone())));
    let group_carried = |g: &GroupId| {
        is_copy(disp(&ItemRef::AlternateGroup(g.clone())))
            || is_copy(disp(&ItemRef::CompanionGroup(g.clone())))
    };
    let entries = source_entries(doc, facts);

    // ---- claims
    for p in &plan.items {
        if p.disposition == Disposition::CopyNative && !kept {
            faults.push(PlanFault::ClaimNotPossible(p.item.clone()));
        }
    }
    for (item, owner) in &entries {
        if let (ItemRef::UnknownFields(_), Owner::Item(o)) = (item, owner) {
            if is_copy(disp(item)) && !is_copy(disp(o)) {
                faults.push(PlanFault::ClaimNotPossible(item.clone()));
            }
        }
    }
    for (i, l) in doc.links.iter().enumerate() {
        let item = ItemRef::Link(i);
        if !is_copy(disp(&item)) {
            continue;
        }
        let end_ok = |t: &TrackId| in_doc(t) && !left_out(t) && track_carried(t);
        let to_ok = match &l.to {
            crate::links::LinkTarget::Track(t) => end_ok(t),
            crate::links::LinkTarget::AlternateGroup(g) => group_carried(g),
            crate::links::LinkTarget::Composition(c) => comp_carried(c),
            crate::links::LinkTarget::View {
                composition,
                source,
            } => {
                comp_carried(composition)
                    && match source {
                        ViewSource::Track(_) => true,
                        ViewSource::AlternateGroup(g) => group_carried(g),
                    }
            }
        };
        if !end_ok(&l.from) || !to_ok {
            faults.push(PlanFault::ClaimNotPossible(item));
        }
    }
    for (i, t) in facts.three_d.iter().enumerate() {
        let item = ItemRef::ThreeD(i);
        if !is_copy(disp(&item)) {
            continue;
        }
        let mut named = vec![&t.track];
        if let crate::source_facts::ThreeDKind::Planes { tracks, .. } = &t.kind {
            named.extend(tracks.iter());
        }
        if named.iter().any(|x| !track_carried(x)) {
            faults.push(PlanFault::ClaimNotPossible(item));
        }
    }
    for (i, j) in facts.joined.iter().enumerate() {
        let item = ItemRef::Joined(i);
        if !is_copy(disp(&item)) {
            continue;
        }
        if !track_carried(&j.track) || j.parts.iter().any(|x| !track_carried(x)) {
            faults.push(PlanFault::ClaimNotPossible(item));
        }
    }
    for c in &doc.compositions {
        for (i, v) in c.views.iter().enumerate() {
            if v.shown.is_none() {
                continue;
            }
            let item = ItemRef::Schedule {
                composition: c.id.clone(),
                view: i,
            };
            if is_copy(disp(&item)) && !comp_carried(&c.id) {
                faults.push(PlanFault::ClaimNotPossible(item));
            }
        }
    }

    // ---- the layout action
    let read = facts.as_read.as_deref();
    let file_off_of = |t: &TrackId| -> Option<bool> {
        let r = read?;
        r.tracks
            .iter()
            .find(|x| &x.id == t)
            .map(file_off_video)
            .or_else(|| {
                r.companion_tracks
                    .iter()
                    .find(|x| &x.id == t)
                    .map(file_off_companion)
            })
    };
    match &plan.layout {
        LayoutAction::KeepFileValues => {
            let mut bad = !kept || read.is_none();
            if !bad {
                for t in doc
                    .tracks
                    .iter()
                    .map(|t| &t.id)
                    .chain(doc.companion_tracks.iter().map(|t| &t.id))
                    .filter(|t| track_carried(t))
                {
                    if file_off_of(t) != Some(plan.not_automatic.contains(t)) {
                        bad = true;
                    }
                }
            }
            if bad {
                faults.push(PlanFault::LayoutMismatch);
            }
        }
        LayoutAction::Write(c) => {
            if !comp_carried(c) {
                faults.push(PlanFault::LayoutMismatch);
            }
        }
        LayoutAction::None => {}
    }

    // ---- something plays by itself
    let flatten = matches!(plan.mode, OutputMode::Flatten(_));
    let left = |t: &TrackId| left_out(t);
    let relation_blocked = plan
        .blockers
        .iter()
        .any(|b| matches!(b, Blocker::RelationNotStated { .. }));
    let pictures: Vec<&TrackId> = doc
        .tracks
        .iter()
        .map(|t| &t.id)
        .filter(|t| track_carried(t))
        .collect();
    if !pictures.is_empty()
        && !flatten
        && pictures.iter().all(|t| plan.not_automatic.contains(t))
        && !untouched(doc, read, kept, flatten, &left, Kind::Picture)
        && !plan.new_tracks.iter().any(|n| n.automatic)
        && !relation_blocked
    {
        faults.push(PlanFault::NothingAutomatic { picture: true });
    }
    let sounds: Vec<&TrackId> = doc
        .companion_tracks
        .iter()
        .filter(|t| t.kind == CompanionKind::Audio)
        .map(|t| &t.id)
        .filter(|t| track_carried(t))
        .collect();
    if !sounds.is_empty()
        && sounds.iter().all(|t| plan.not_automatic.contains(t))
        && !untouched(
            doc,
            read,
            kept,
            flatten,
            &left,
            Kind::Companion(CompanionKind::Audio),
        )
    {
        faults.push(PlanFault::NothingAutomatic { picture: false });
    }

    // ---- named tracks that are dropped
    let dropped = |t: &TrackId| {
        matches!(
            disp(&ItemRef::Track(t.clone())),
            Some(Disposition::Dropped(_))
        )
    };
    for t in &plan.not_automatic {
        if dropped(t) {
            faults.push(PlanFault::DroppedTrackNamed(t.clone()));
        }
    }
    for (i, n) in plan.new_tracks.iter().enumerate() {
        for t in &n.shows {
            if dropped(t) {
                faults.push(PlanFault::DroppedTrackNamed(t.clone()));
            }
        }
        let c = ItemRef::Composition(n.composition.clone());
        let bad = matches!(
            disp(&c),
            None | Some(Disposition::Dropped(
                LossCode::NamesMissingTrack | LossCode::CompositionLeftOut
            ))
        );
        if bad {
            faults.push(PlanFault::NewTrackWithoutLayout(i));
        }
    }
    for w in &plan.warnings {
        if let PlanWarning::MadeAutomatic { tracks } = w {
            for t in tracks {
                if dropped(t) || plan.not_automatic.contains(t) {
                    faults.push(PlanFault::DroppedTrackNamed(t.clone()));
                }
            }
        }
    }

    // ---- times the target cannot hold
    for t in &doc.tracks {
        let Some(map) = &t.time_map else { continue };
        let item = ItemRef::TimeMap(t.id.clone());
        if disp(&item) != Some(Disposition::CopyTranslated) {
            continue;
        }
        let has = |code: LossCode| plan.losses.iter().any(|l| l.item == item && l.code == code);
        let f = facts.tracks.iter().find(|x| x.track == t.id);
        if tgt.is_iso() {
            if map_is_whole(map, f.and_then(|f| f.media_end.as_ref())) {
                continue;
            }
            let held = plan.movie_timescale.is_some_and(|ts| {
                map.segments.iter().all(|s| {
                    let whole = |r: &Rational| {
                        i128::from(r.numerator()) * i128::from(ts) % i128::from(r.denominator())
                            == 0
                    };
                    whole(&s.start) && s.end.as_ref().is_none_or(whole)
                })
            });
            if !held && !has(LossCode::TimeNotExact) {
                faults.push(PlanFault::TimeNotHeld(item.clone()));
            }
        } else if tgt.is_matroska_family() {
            let Some(sg) = map.segments.first() else {
                continue;
            };
            let first = f.and_then(|f| f.first_picture.as_ref());
            let zero = Rational::from_integer(0);
            let bad = match first {
                Some(fp) => *fp < sg.source_start,
                None => sg.source_start > zero && !has(LossCode::TrimNotChecked),
            };
            if bad {
                faults.push(PlanFault::TimeNotHeld(item.clone()));
            }
        }
    }
    if tgt.is_iso() && kept {
        if let (Some(ts), Some(source_ts)) = (plan.movie_timescale, facts.movie_timescale) {
            if source_ts != 0 && ts % source_ts != 0 {
                if let Some(p) = plan
                    .items
                    .iter()
                    .find(|p| matches!(p.item, ItemRef::TimeMap(_)))
                {
                    faults.push(PlanFault::TimeNotHeld(p.item.clone()));
                }
            }
        }
    }

    // ---- a turn is never lost without a name
    if src.is_iso() {
        for t in &doc.tracks {
            let item = ItemRef::Track(t.id.clone());
            if !is_copy(disp(&item)) || !turned(doc, read, &t.id) {
                continue;
            }
            let shows = |c: &crate::model::Composition| {
                c.views.iter().any(|v| match &v.source {
                    ViewSource::Track(x) => x == &t.id,
                    ViewSource::AlternateGroup(g) => doc
                        .alternate_groups
                        .iter()
                        .find(|x| &x.id == g)
                        .is_some_and(|g| g.members.contains(&t.id)),
                })
            };
            let ok = match &plan.layout {
                LayoutAction::KeepFileValues => true,
                LayoutAction::Write(c) => {
                    tgt.is_iso()
                        || doc
                            .compositions
                            .iter()
                            .find(|x| &x.id == c)
                            .is_some_and(shows)
                }
                LayoutAction::None => doc.compositions.iter().any(|c| {
                    shows(c)
                        && match disp(&ItemRef::Composition(c.id.clone())) {
                            Some(Disposition::Dropped(code)) => !code.is_request_only(),
                            Some(Disposition::KeptAsRecord) => true,
                            _ => false,
                        }
                }),
            };
            let named = plan.losses.iter().any(|l| {
                l.item == item
                    && l.code == LossCode::TrackFieldLost
                    && l.detail.iter().any(|d| d == "matrix")
            });
            if !ok && !named {
                faults.push(PlanFault::TurnNotNamed(t.id.clone()));
            }
        }
    }
}

// ------------------------------------------------------ what a record holds

/// The part of `doc` a layout record of the planned output holds. Tracks the
/// plan does not carry as themselves leave, with everything that depends on
/// them. **Part of a layout is never left to pass for the whole:** a
/// composition goes when any of its views does or when the plan did not carry
/// it whole, and so does a group the planner drops. The planner promises a
/// record only for what is left here, and the writer of the record
/// (`meedya-sidecar`) stores exactly this.
pub fn record_document(doc: &VideoPresentation, items: &[PlannedItem]) -> VideoPresentation {
    let mut doc = doc.clone();
    let mut gone = BTreeSet::new();
    let mut dropped_groups = BTreeSet::new();
    let mut dropped_companions = BTreeSet::new();
    let mut not_whole = BTreeSet::new();
    for p in items {
        if let (
            ItemRef::Track(t),
            Disposition::Dropped(_) | Disposition::NotSupported | Disposition::NeedsReencode,
        ) = (&p.item, p.disposition)
        {
            gone.insert(t);
        }
        let Disposition::Dropped(code) = p.disposition else {
            continue;
        };
        let group_goes = matches!(
            code,
            LossCode::NamesMissingTrack | LossCode::LayoutFlattened
        );
        match &p.item {
            ItemRef::AlternateGroup(g) if group_goes => {
                dropped_groups.insert(g);
            }
            ItemRef::CompanionGroup(g) if group_goes => {
                dropped_companions.insert(g);
            }
            ItemRef::Composition(c)
                if matches!(
                    code,
                    LossCode::NamesMissingTrack | LossCode::CompositionLeftOut
                ) =>
            {
                not_whole.insert(c);
            }
            _ => {}
        }
    }
    doc.tracks.retain(|t| !gone.contains(&t.id));
    doc.companion_tracks.retain(|t| !gone.contains(&t.id));
    let mut lost_groups = BTreeSet::new();
    for (groups, dropped) in [
        (&mut doc.alternate_groups, &dropped_groups),
        (&mut doc.companion_groups, &dropped_companions),
    ] {
        groups.retain_mut(|g| {
            let had = g.members.len();
            g.members.retain(|m| !gone.contains(m));
            if g.default.as_ref().is_some_and(|d| gone.contains(d)) {
                g.default = None;
            }
            // As the planner: one member left of more is no choice.
            let goes = dropped.contains(&g.id)
                || g.members.is_empty()
                || (g.members.len() < had && g.members.len() <= 1);
            if goes {
                lost_groups.insert(g.id.clone());
            }
            !goes
        });
    }
    doc.compositions.retain(|c| {
        !not_whole.contains(&c.id)
            && c.views.iter().all(|v| match &v.source {
                crate::model::ViewSource::Track(t) => !gone.contains(t),
                crate::model::ViewSource::AlternateGroup(g) => !lost_groups.contains(g),
            })
    });
    let compositions = &doc.compositions;
    if (doc.default_composition.as_ref()).is_some_and(|d| !compositions.iter().any(|c| c.id == *d))
    {
        doc.default_composition = None;
    }
    doc.links.retain(|l| {
        use crate::links::LinkTarget;
        !gone.contains(&l.from)
            && match &l.to {
                LinkTarget::Track(t) => !gone.contains(t),
                LinkTarget::AlternateGroup(g) => !lost_groups.contains(g),
                LinkTarget::Composition(c) => compositions.iter().any(|x| x.id == *c),
                LinkTarget::View {
                    composition,
                    source,
                } => compositions
                    .iter()
                    .any(|x| x.id == *composition && x.views.iter().any(|v| v.source == *source)),
            }
    });
    doc
}

/// Whether `item` of `doc` is still in `kept` ([`record_document`]). Things
/// the reader saw but never put in the document (`not_read`, `unreadable`, a
/// removed track) are not: a record cannot keep them.
pub(crate) fn record_holds(
    doc: &VideoPresentation,
    kept: &VideoPresentation,
    item: &ItemRef,
) -> bool {
    let composition = |c: &CompositionId| kept.compositions.iter().find(|x| &x.id == c);
    // Links are named by their place in the source document.
    let link = |i: usize| doc.links.get(i).is_some_and(|l| kept.links.contains(l));
    match item {
        ItemRef::TimeMap(t) => kept
            .tracks
            .iter()
            .any(|x| &x.id == t && x.time_map.is_some()),
        ItemRef::AlternateGroup(g) => kept.alternate_groups.iter().any(|x| &x.id == g),
        ItemRef::CompanionGroup(g) => kept.companion_groups.iter().any(|x| &x.id == g),
        ItemRef::Composition(c) => composition(c).is_some(),
        ItemRef::Schedule {
            composition: c,
            view,
        } => composition(c)
            .and_then(|c| c.views.get(*view))
            .is_some_and(|v| v.shown.is_some()),
        ItemRef::Link(i) => link(*i),
        ItemRef::Label { track, field } => (kept.tracks.iter())
            .filter(|x| &x.id == track)
            .filter_map(|x| x.labels.as_ref())
            .chain(
                (kept.companion_tracks.iter())
                    .filter(|x| &x.id == track)
                    .filter_map(|x| x.labels.as_ref()),
            )
            .any(|l| stated_labels(l).contains(field)),
        ItemRef::UnknownFields(place) => match place.strip_prefix("link ") {
            Some(i) => i.parse().is_ok_and(link),
            None => unknown_places(kept).iter().any(|(p, _, _)| p == place),
        },
        _ => false,
    }
}

/// Bytes allowed for the fallback picture's track and link.
const FALLBACK_BYTES: usize = 1024;

/// Why the record of this output could not be written, as far as the documents
/// themselves tell. `doc` is the source, which the record also keeps.
pub(crate) fn record_unfit(
    doc: &VideoPresentation,
    kept: &VideoPresentation,
    new_tracks: &[NewTrack],
) -> Option<RecordProblem> {
    if unstorable(doc).is_some() || unstorable(kept).is_some() {
        return Some(RecordProblem::Unstorable);
    }
    // A fallback picture adds a track to the record, and a link when the
    // layout it stands in for is kept.
    let drawn = new_tracks.iter().find(|n| n.stands_in)?;
    let links = usize::from(kept.compositions.iter().any(|c| c.id == drawn.composition));
    let bytes = serde_json::to_string(kept).map_or(0, |t| t.len());
    (kept.tracks.len() + 1 > MAX_TRACKS
        || kept.links.len() + links > MAX_LINKS
        || bytes + FALLBACK_BYTES > MAX_DOCUMENT_BYTES)
        .then_some(RecordProblem::OverLimit)
}

/// Whether a loss marked as kept carries a code its item can have, so that a
/// saved plan cannot swap in a milder one.
fn kept_code_fits(doc: &VideoPresentation, plan: &OutputPlan, loss: &Loss) -> bool {
    use LossCode as C;
    let code = loss.code;
    let by_provenance = |p: Provenance, held: C| {
        if p.is_actionable() {
            code == held
        } else {
            code == C::RecordLost
        }
    };
    match &loss.item {
        // `RecordLost` only for a value that is not an instruction.
        ItemRef::TimeMap(t) => {
            code == C::RecordLost
                && (doc.tracks.iter())
                    .find(|x| &x.id == t)
                    .and_then(|x| x.time_map.as_ref())
                    .is_some_and(|m| !m.provenance.is_actionable())
        }
        ItemRef::Label { track, field } => {
            code == C::RecordLost
                && (doc.tracks.iter())
                    .filter(|x| &x.id == track)
                    .filter_map(|x| x.labels.as_ref())
                    .chain(
                        (doc.companion_tracks.iter())
                            .filter(|x| &x.id == track)
                            .filter_map(|x| x.labels.as_ref()),
                    )
                    .find_map(|l| label_provenance(l, *field))
                    .is_some_and(|p| !p.is_actionable())
        }
        ItemRef::AlternateGroup(g) => (doc.alternate_groups.iter())
            .find(|x| &x.id == g)
            .is_some_and(|x| by_provenance(x.provenance, C::AlternatesLost)),
        ItemRef::CompanionGroup(g) => (doc.companion_groups.iter())
            .find(|x| &x.id == g)
            .is_some_and(|x| by_provenance(x.provenance, C::CompanionGroupLost)),
        ItemRef::Composition(c) => {
            (doc.compositions.iter())
                .find(|x| &x.id == c)
                .is_some_and(|x| match code {
                    C::CompositionLost => true,
                    C::ExtraCompositionLost => {
                        x.provenance.is_actionable() && doc.compositions.len() > 1
                    }
                    C::RecordLost => !x.provenance.is_actionable(),
                    _ => false,
                })
        }
        // A schedule goes the way of its composition.
        ItemRef::Schedule { composition, .. } => {
            let item = ItemRef::Composition(composition.clone());
            let of = (plan.losses.iter())
                .find(|l| l.item == item && l.kept_in_record)
                .map(|l| l.code);
            code == of.unwrap_or(C::ScheduleLost)
        }
        ItemRef::Link(i) => doc.links.get(*i).is_some_and(|l| {
            let held = match (&l.kind, &l.to) {
                (LinkKind::DefaultSubtitles | LinkKind::ForcedSubtitles, _) => {
                    C::SubtitleChoiceLost
                }
                (LinkKind::FallbackFor, LinkTarget::Composition(_) | LinkTarget::View { .. }) => {
                    C::FallbackLinkLost
                }
                _ => C::LinkLost,
            };
            code.waiting_for() == Some("#170") && by_provenance(l.provenance, held)
        }),
        ItemRef::UnknownFields(_) => code == C::UnknownFieldLost,
        ItemRef::NewTrack(_) => code == C::FallbackLinkLost,
        _ => false,
    }
}

// ----------------------------------------------------- shared small checks

/// The file's own "not chosen by itself" mark for a picture track: header
/// flag `0x1` off, a stored `FlagEnabled` of 0, or a stated `default` of
/// false.
pub(crate) fn file_off_video(t: &crate::model::VideoTrack) -> bool {
    t.mp4_header.as_ref().is_some_and(|h| !h.is_enabled())
        || t.raw
            .iter()
            .any(|r| r.name == "FlagEnabled" && r.value == "0")
        || stated_default_false(t.labels.as_ref())
}

/// [`file_off_video`] for a companion track.
pub(crate) fn file_off_companion(t: &crate::labels::CompanionTrack) -> bool {
    t.mp4_header.as_ref().is_some_and(|h| !h.is_enabled())
        || t.raw
            .iter()
            .any(|r| r.name == "FlagEnabled" && r.value == "0")
        || stated_default_false(t.labels.as_ref())
}

fn stated_default_false(l: Option<&TrackLabels>) -> bool {
    l.and_then(|l| l.default.as_ref())
        .filter(|d| d.provenance.is_actionable())
        .is_some_and(|d| !d.value)
}

/// Both ISO; or the same container; or WebM to Matroska.
pub(crate) fn kept_route(src: &Container, tgt: &Container) -> bool {
    (src.is_iso() && tgt.is_iso())
        || src == tgt
        || (*src == Container::WebM && *tgt == Container::Matroska)
}

/// A track is *turned* when its stored matrix is not upright and unmirrored,
/// or a view that shows it (directly or through its group), in the document
/// or in `as_read`, is turned or mirrored.
pub(crate) fn turned(
    doc: &VideoPresentation,
    read: Option<&VideoPresentation>,
    track: &TrackId,
) -> bool {
    let stored = doc
        .tracks
        .iter()
        .find(|t| &t.id == track)
        .and_then(|t| t.mp4_header.as_ref())
        .is_some_and(|h| {
            let m = &h.matrix;
            !(m[1] == 0 && m[3] == 0 && m[0] > 0 && m[4] > 0)
        });
    if stored {
        return true;
    }
    let by_view = |d: &VideoPresentation| {
        d.compositions.iter().any(|c| {
            c.views.iter().any(|v| {
                (!v.rotation.is_none() || v.mirrored)
                    && match &v.source {
                        crate::model::ViewSource::Track(t) => t == track,
                        crate::model::ViewSource::AlternateGroup(g) => d
                            .alternate_groups
                            .iter()
                            .find(|x| &x.id == g)
                            .is_some_and(|g| g.members.contains(track)),
                    }
            })
        })
    };
    by_view(doc) || read.is_some_and(by_view)
}

/// A map the ISO family holds with no edit list: one segment from 0 of the
/// media from 0, open or ending at the media's own end.
pub(crate) fn map_is_whole(map: &crate::time::TimeMap, media_end: Option<&Rational>) -> bool {
    map.segments.len() == 1 && {
        let s = &map.segments[0];
        s.start == Rational::from_integer(0)
            && s.source_start == Rational::from_integer(0)
            && match (&s.end, media_end) {
                (None, _) => true,
                (Some(e), Some(m)) => e == m,
                _ => false,
            }
    }
}

/// Which kind of track an "untouched" question is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Picture,
    Companion(CompanionKind),
}

/// A kind is *untouched* when the route is kept, `as_read` is given, both
/// documents have the same tracks of that kind with the same
/// [`file_off_video`] / [`file_off_companion`], none is left out, and the
/// mode is not `Flatten`.
pub(crate) fn untouched(
    doc: &VideoPresentation,
    read: Option<&VideoPresentation>,
    kept: bool,
    flatten: bool,
    left: &dyn Fn(&TrackId) -> bool,
    kind: Kind,
) -> bool {
    let Some(r) = read else { return false };
    if !kept || flatten {
        return false;
    }
    match kind {
        Kind::Picture => {
            doc.tracks.iter().all(file_off_video)
                && doc.tracks.len() == r.tracks.len()
                && doc.tracks.iter().zip(&r.tracks).all(|(a, b)| {
                    a.id == b.id && file_off_video(a) == file_off_video(b) && !left(&a.id)
                })
        }
        Kind::Companion(k) => {
            let a: Vec<_> = doc
                .companion_tracks
                .iter()
                .filter(|t| t.kind == k)
                .collect();
            let b: Vec<_> = r.companion_tracks.iter().filter(|t| t.kind == k).collect();
            a.iter().all(|x| file_off_companion(x))
                && a.len() == b.len()
                && a.iter().zip(&b).all(|(x, y)| {
                    x.id == y.id && file_off_companion(x) == file_off_companion(y) && !left(&x.id)
                })
        }
    }
}

// ------------------------------------------------------------- source items

/// Who an `UnknownFields` item belongs to (for deciding its fate).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Owner {
    /// The document or an asset: no owning item.
    None,
    /// This item.
    Item(ItemRef),
}

/// Every unknown-fields place of a document: place text, owner, fields.
pub(crate) fn unknown_places(
    doc: &VideoPresentation,
) -> Vec<(String, Owner, &BTreeMap<String, Value>)> {
    let mut out = Vec::new();
    out.push(("document".to_string(), Owner::None, doc.unknown_fields()));
    for a in &doc.assets {
        out.push((format!("asset {}", a.id), Owner::None, a.unknown_fields()));
    }
    for t in &doc.tracks {
        out.push((
            format!("track {}", t.id),
            Owner::Item(ItemRef::Track(t.id.clone())),
            t.unknown_fields(),
        ));
        if let Some(m) = &t.time_map {
            out.push((
                format!("time map of {}", t.id),
                Owner::Item(ItemRef::TimeMap(t.id.clone())),
                m.unknown_fields(),
            ));
        }
        if let Some(l) = &t.labels {
            out.push((
                format!("labels of {}", t.id),
                Owner::Item(ItemRef::Track(t.id.clone())),
                l.unknown_fields(),
            ));
        }
    }
    for t in &doc.companion_tracks {
        out.push((
            format!("track {}", t.id),
            Owner::Item(ItemRef::Track(t.id.clone())),
            t.unknown_fields(),
        ));
        if let Some(l) = &t.labels {
            out.push((
                format!("labels of {}", t.id),
                Owner::Item(ItemRef::Track(t.id.clone())),
                l.unknown_fields(),
            ));
        }
    }
    for g in &doc.alternate_groups {
        out.push((
            format!("group {}", g.id),
            Owner::Item(ItemRef::AlternateGroup(g.id.clone())),
            g.unknown_fields(),
        ));
    }
    for g in &doc.companion_groups {
        out.push((
            format!("group {}", g.id),
            Owner::Item(ItemRef::CompanionGroup(g.id.clone())),
            g.unknown_fields(),
        ));
    }
    for c in &doc.compositions {
        out.push((
            format!("composition {}", c.id),
            Owner::Item(ItemRef::Composition(c.id.clone())),
            c.unknown_fields(),
        ));
        for (i, v) in c.views.iter().enumerate() {
            out.push((
                format!("view {i} of {}", c.id),
                Owner::Item(ItemRef::Composition(c.id.clone())),
                v.unknown_fields(),
            ));
        }
    }
    for (i, l) in doc.links.iter().enumerate() {
        out.push((
            format!("link {i}"),
            Owner::Item(ItemRef::Link(i)),
            l.unknown_fields(),
        ));
    }
    out
}

/// True when a label is the format's filler and not a statement.
fn is_filler_default(labels: &TrackLabels) -> bool {
    labels
        .default
        .as_ref()
        .is_some_and(|d| d.evidence.iter().any(|e| e.name == "FlagDefault (default)"))
}

/// Which labels a track states, in plan order.
pub(crate) fn label_provenance(labels: &TrackLabels, field: LabelField) -> Option<Provenance> {
    match field {
        LabelField::Language => labels.language.as_ref().map(|s| s.provenance),
        LabelField::Original => labels.original.as_ref().map(|s| s.provenance),
        LabelField::Default => labels.default.as_ref().map(|s| s.provenance),
        LabelField::Roles => labels.roles.as_ref().map(|s| s.provenance),
        LabelField::Title => labels.title.as_ref().map(|s| s.provenance),
    }
}

pub(crate) fn stated_labels(labels: &TrackLabels) -> Vec<LabelField> {
    let mut v = Vec::new();
    if labels.language.is_some() {
        v.push(LabelField::Language);
    }
    if labels.original.is_some() {
        v.push(LabelField::Original);
    }
    if labels.default.is_some() && !is_filler_default(labels) {
        v.push(LabelField::Default);
    }
    if labels.roles.is_some() {
        v.push(LabelField::Roles);
    }
    if labels.title.is_some() {
        v.push(LabelField::Title);
    }
    v
}

/// Whether a `not_read` entry is an item: always, except when its track is no
/// longer in the document (`RemovedTrack` covers it), or the document now
/// states what the reader could not (a time map, a language): the person has
/// then stated it themselves.
pub(crate) fn not_read_is_item(
    doc: &VideoPresentation,
    facts: &SourceFacts,
    n: &crate::source_facts::NotRead,
) -> bool {
    use crate::source_facts::NotReadKind;
    let Some(t) = &n.track else { return true };
    let in_video = doc.tracks.iter().find(|x| &x.id == t);
    let in_comp = doc.companion_tracks.iter().find(|x| &x.id == t);
    if in_video.is_none() && in_comp.is_none() {
        return false;
    }
    let Some(read) = &facts.as_read else {
        return true;
    };
    match n.what {
        NotReadKind::Timing | NotReadKind::TrailingGap => {
            let now = in_video.is_some_and(|v| v.time_map.is_some());
            let was = read
                .tracks
                .iter()
                .find(|x| &x.id == t)
                .is_some_and(|v| v.time_map.is_some());
            !(now && !was)
        }
        NotReadKind::Language => {
            let lang = |l: Option<&TrackLabels>| l.and_then(|l| l.language.clone());
            let now = lang(
                in_video
                    .and_then(|v| v.labels.as_ref())
                    .or_else(|| in_comp.and_then(|c| c.labels.as_ref())),
            );
            let was = lang(
                read.tracks
                    .iter()
                    .find(|x| &x.id == t)
                    .and_then(|v| v.labels.as_ref())
                    .or_else(|| {
                        read.companion_tracks
                            .iter()
                            .find(|x| &x.id == t)
                            .and_then(|c| c.labels.as_ref())
                    }),
            );
            now == was
        }
        _ => true,
    }
}

/// Every thing a plan must account for, in order, each once: unknown fields
/// of the document and assets; each video track then each companion track
/// (`Track`, `TimeMap`, `Label`s, each followed by its unknown fields);
/// `RemovedTrack` for each track of `as_read` the document no longer has;
/// `Unreadable`; `NotRead`; video groups; companion groups; compositions, each followed
/// by its `Schedule`s; links; `three_d`; `joined`.
///
/// Not items: raw fields and `mp4_header` (evidence), a `default` label that
/// is only the format's filler, and `default_composition`.
pub fn source_items(doc: &VideoPresentation, facts: &SourceFacts) -> Vec<ItemRef> {
    source_entries(doc, facts)
        .into_iter()
        .map(|(i, _)| i)
        .collect()
}

/// [`source_items`] with the owner of each `UnknownFields` entry.
pub(crate) fn source_entries(
    doc: &VideoPresentation,
    facts: &SourceFacts,
) -> Vec<(ItemRef, Owner)> {
    let places = unknown_places(doc);
    let uf = |place: &str, out: &mut Vec<(ItemRef, Owner)>| {
        if let Some((p, o, m)) = places.iter().find(|(p, _, _)| p == place) {
            if !m.is_empty() {
                out.push((ItemRef::UnknownFields(p.clone()), o.clone()));
            }
        }
    };
    let mut out: Vec<(ItemRef, Owner)> = Vec::new();
    uf("document", &mut out);
    for a in &doc.assets {
        uf(&format!("asset {}", a.id), &mut out);
    }
    let one_track = |id: &TrackId,
                     has_time_map: bool,
                     labels: Option<&TrackLabels>,
                     out: &mut Vec<(ItemRef, Owner)>| {
        out.push((ItemRef::Track(id.clone()), Owner::None));
        uf(&format!("track {id}"), out);
        if has_time_map {
            out.push((ItemRef::TimeMap(id.clone()), Owner::None));
            uf(&format!("time map of {id}"), out);
        }
        if let Some(l) = labels {
            for f in stated_labels(l) {
                out.push((
                    ItemRef::Label {
                        track: id.clone(),
                        field: f,
                    },
                    Owner::None,
                ));
            }
            uf(&format!("labels of {id}"), out);
        }
    };
    for t in &doc.tracks {
        one_track(&t.id, t.time_map.is_some(), t.labels.as_ref(), &mut out);
    }
    for t in &doc.companion_tracks {
        one_track(&t.id, false, t.labels.as_ref(), &mut out);
    }
    if let Some(read) = &facts.as_read {
        let in_doc = |id: &TrackId| {
            doc.tracks.iter().any(|t| &t.id == id)
                || doc.companion_tracks.iter().any(|t| &t.id == id)
        };
        for t in &read.tracks {
            if !in_doc(&t.id) {
                out.push((ItemRef::RemovedTrack(t.id.clone()), Owner::None));
            }
        }
        for t in &read.companion_tracks {
            if !in_doc(&t.id) {
                out.push((ItemRef::RemovedTrack(t.id.clone()), Owner::None));
            }
        }
    }
    for i in 0..facts.unreadable.len() {
        out.push((ItemRef::Unreadable(i), Owner::None));
    }
    for (i, n) in facts.not_read.iter().enumerate() {
        if not_read_is_item(doc, facts, n) {
            out.push((ItemRef::NotRead(i), Owner::None));
        }
    }
    for g in &doc.alternate_groups {
        out.push((ItemRef::AlternateGroup(g.id.clone()), Owner::None));
        uf(&format!("group {}", g.id), &mut out);
    }
    for g in &doc.companion_groups {
        out.push((ItemRef::CompanionGroup(g.id.clone()), Owner::None));
        uf(&format!("group {}", g.id), &mut out);
    }
    for c in &doc.compositions {
        out.push((ItemRef::Composition(c.id.clone()), Owner::None));
        uf(&format!("composition {}", c.id), &mut out);
        for (i, v) in c.views.iter().enumerate() {
            if v.shown.is_some() {
                out.push((
                    ItemRef::Schedule {
                        composition: c.id.clone(),
                        view: i,
                    },
                    Owner::None,
                ));
            }
            uf(&format!("view {i} of {}", c.id), &mut out);
        }
    }
    for i in 0..doc.links.len() {
        out.push((ItemRef::Link(i), Owner::None));
        uf(&format!("link {i}"), &mut out);
    }
    for i in 0..facts.three_d.len() {
        out.push((ItemRef::ThreeD(i), Owner::None));
    }
    for i in 0..facts.joined.len() {
        out.push((ItemRef::Joined(i), Owner::None));
    }
    out
}
