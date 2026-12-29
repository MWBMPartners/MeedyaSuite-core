// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Links and labels from an MP4/MOV file (issue #161, slice 5). Feature
//! `isobmff`. **Read only**: nothing is written back to a file.
//!
//! On top of [`translate_layout_with_timing`] this adds the sound, subtitle
//! and other tracks as companion tracks, their alternates groups, every
//! track's language, and the links the file **states** through its track
//! references (`fall`, `folw`, `forc`, `clcp`). A reference points from the
//! track that holds it to the track it names (Apple QuickTime File Format
//! and TN3177, read 29 December 2026). Nothing is worked out from track
//! order, numbers, names, titles or matching languages. `sync`, `subt`,
//! `chap`, `cdsc`, `tmcd` and the rest are reported as `UnknownType`: none
//! says which picture a sound belongs to, so **an MP4 sound track normally
//! ends up unlinked, and that is the honest answer.**
//!
//! **Language.** `elng` (extended language) overrides the `mdhd` language
//! when it is valid; `mdhd` values below `0x400` are Macintosh codes and are
//! **not translated** (0 is Macintosh English, but many writers leave it
//! unset, so it is never taken for English); `0x7FFF` is unspecified.
//!
//! **Not compared:** whether a `forc` pair shares a group and a language.
//! **Not read:** titles (`tnam`), characteristics (`tagc`), `txas`, the ISO
//! `subt` reference (its meaning is NOT CONFIRMED: ISO 14496-12 is paid), and
//! the timing of sound and subtitle tracks. So title, original and every
//! role but the two named here are "not stated". No player was tested.

use crate::id::{AssetId, GroupId, TrackId};
use crate::isobmff::{ExtendedLanguage, FourCc, Mp4Layout, OtherTrackFacts, TrackReference};
use crate::labels::{CompanionKind, CompanionTrack, Stated, TrackLabels};
use crate::links::{Link, LinkKind, LinkTarget};
use crate::model::AlternateGroup;
use crate::mp4_timing::{translate_layout_with_timing, TimedTranslation};
use crate::mp4_translate::TranslateError;
use crate::native::{NativeTrackId, Provenance, RawField};
use crate::validate::MAX_LINKS;
use meedya_lang::{from_legacy_three_letter, LanguageTag, Role};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Most notes kept; more are cut and counted in one [`LinkNote::NotesCut`].
pub const MAX_LINK_NOTES: usize = 1024;

/// Which language field a note is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LanguageField {
    /// The `mdhd` language.
    Mdhd,
    /// The `elng` extended language.
    Elng,
}

/// Why a track reference made no link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NotLinked {
    /// The number names no track of the file.
    MissingTrack,
    /// The number is used by more than one track of the file.
    AmbiguousTrack,
    /// The track names itself.
    ItselfReferenced,
    /// A reference type that does not say which picture or track it serves.
    UnknownType,
    /// The two tracks are not of the kinds this type needs.
    WrongTrackKinds,
    /// `folw` or `forc` naming two or more tracks: none is used.
    SeveralTargets,
    /// The link would be on a loop.
    Cycle,
}

impl NotLinked {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::MissingTrack => "missing_track",
            Self::AmbiguousTrack => "ambiguous_track",
            Self::ItselfReferenced => "itself_referenced",
            Self::UnknownType => "unknown_type",
            Self::WrongTrackKinds => "wrong_track_kinds",
            Self::SeveralTargets => "several_targets",
            Self::Cycle => "cycle",
        }
    }
}

/// Something found while reading links and labels. Reported, never corrected.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LinkNote {
    /// Tracks that are not video and have a missing or bad `tkhd`: counted, left out.
    UnreadableTracks {
        /// How many.
        count: usize,
    },
    /// A non-video track with the number 0, or a number used more than once
    /// in the file, left out of the document. Once per copy.
    TrackLeftOut {
        /// The number.
        track_id: u32,
    },
    /// An alternates number used by two or more kinds of track: no companion group.
    MixedAlternateNumber {
        /// The number.
        number: i16,
    },
    /// An `elng` that could not be read.
    ExtendedLanguageUnreadable {
        /// The track.
        track_id: u32,
        /// How many bytes of text there were: for an unreadable box, the
        /// size of its text; for an over-long one, the length of that text.
        bytes: usize,
    },
    /// A language field the reader (LANG-002) gives nothing for.
    LanguageNotRecognised {
        /// The track.
        track_id: u32,
        /// Which field.
        field: LanguageField,
        /// The text.
        value: String,
    },
    /// A Macintosh language code in `mdhd`: not translated.
    MacLanguageCode {
        /// The track.
        track_id: u32,
        /// The code.
        code: u16,
    },
    /// An `mdhd` language with the top bit set or a letter outside 1 to 26.
    BadPackedLanguage {
        /// The track.
        track_id: u32,
        /// The code.
        code: u16,
    },
    /// Both fields are recognised and name different primary languages.
    LanguageFieldsDisagree {
        /// The track.
        track_id: u32,
    },
    /// A track reference that made no link.
    ReferenceNotLinked {
        /// The track that holds the reference.
        track_id: u32,
        /// The reference type.
        kind: FourCc,
        /// The track number it names.
        to: u32,
        /// Why.
        reason: NotLinked,
    },
    /// More links than [`crate::MAX_LINKS`]: none is kept, and loops are not looked for.
    TooManyLinks {
        /// How many were found.
        found: usize,
    },
    /// More than [`MAX_LINK_NOTES`] notes: the rest are cut.
    NotesCut {
        /// How many were left out.
        left_out: usize,
    },
}

impl LinkNote {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnreadableTracks { .. } => "unreadable_tracks",
            Self::TrackLeftOut { .. } => "track_left_out",
            Self::MixedAlternateNumber { .. } => "mixed_alternate_number",
            Self::ExtendedLanguageUnreadable { .. } => "extended_language_unreadable",
            Self::LanguageNotRecognised { .. } => "language_not_recognised",
            Self::MacLanguageCode { .. } => "mac_language_code",
            Self::BadPackedLanguage { .. } => "bad_packed_language",
            Self::LanguageFieldsDisagree { .. } => "language_fields_disagree",
            Self::ReferenceNotLinked { .. } => "reference_not_linked",
            Self::TooManyLinks { .. } => "too_many_links",
            Self::NotesCut { .. } => "notes_cut",
        }
    }
}

/// The timed translation plus the links, labels and notes.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct LinkedTranslation {
    /// The result of [`translate_layout_with_timing`] with companion tracks,
    /// groups, links and labels added to `timed.translation.presentation`.
    pub timed: TimedTranslation,
    /// What was found, in order, at most [`MAX_LINK_NOTES`] and one `NotesCut`.
    pub notes: Vec<LinkNote>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum K {
    Video,
    Audio,
    Subtitle,
    Other,
}

fn kind_of(handler: Option<FourCc>) -> CompanionKind {
    match handler.map(|h| h.0) {
        Some(h) if h == *b"soun" => CompanionKind::Audio,
        Some(h) if h == *b"sbtl" || h == *b"subt" || h == *b"clcp" => CompanionKind::Subtitle,
        _ => CompanionKind::Other,
    }
}

fn hdlr_text(h: FourCc) -> String {
    if h.0.iter().all(|b| (0x20..0x7F).contains(b)) {
        h.0.iter().map(|b| char::from(*b)).collect()
    } else {
        format!("0x{:08X}", u32::from_be_bytes(h.0))
    }
}

/// What one `mdhd` language code says.
struct Unpacked {
    text: String,
    /// The recognised tag, for three letters the reader knows.
    tag: Option<LanguageTag>,
    /// The note, when this field is the one used.
    note: Option<LinkNote>,
    /// The value to store when this field is used.
    value: String,
}

fn unpack_mdhd(track_id: u32, code: u16) -> Unpacked {
    let hex = format!("0x{code:04X}");
    if code == 0x7FFF {
        return Unpacked {
            text: hex,
            tag: None,
            note: None,
            value: "und".to_string(),
        };
    }
    if code < 0x400 {
        return Unpacked {
            text: hex,
            tag: None,
            note: Some(LinkNote::MacLanguageCode { track_id, code }),
            value: "und".to_string(),
        };
    }
    let letters = [(code >> 10) & 31, (code >> 5) & 31, code & 31];
    if code & 0x8000 != 0 || letters.iter().any(|l| !(1..=26).contains(l)) {
        return Unpacked {
            text: hex,
            tag: None,
            note: Some(LinkNote::BadPackedLanguage { track_id, code }),
            value: "und".to_string(),
        };
    }
    let text: String = letters
        .iter()
        .map(|l| char::from(u8::try_from(*l).unwrap_or(0) + 0x60))
        .collect();
    match from_legacy_three_letter(&text) {
        Some(tag) => Unpacked {
            value: tag.tag.clone(),
            tag: Some(tag),
            note: None,
            text,
        },
        None => Unpacked {
            note: Some(LinkNote::LanguageNotRecognised {
                track_id,
                field: LanguageField::Mdhd,
                value: text.clone(),
            }),
            text,
            tag: None,
            value: "und".to_string(),
        },
    }
}

fn provenance_for(value: &str, text: &str) -> Provenance {
    if value == text {
        Provenance::Native
    } else {
        Provenance::Translated
    }
}

fn language_for(
    track_id: u32,
    mdhd: Option<u16>,
    elng: Option<&ExtendedLanguage>,
    notes: &mut Vec<LinkNote>,
) -> Option<Stated<String>> {
    let mut evidence: Vec<RawField> = Vec::new();
    let mut elng_ok: Option<(LanguageTag, &str)> = None;
    let mut elng_text: Option<&str> = None;
    match elng {
        Some(ExtendedLanguage::Text(t)) => {
            evidence.push(RawField::new("elng", t.as_str()));
            elng_text = Some(t);
            match from_legacy_three_letter(t) {
                // Canonical text can be longer than the stored text; one
                // over the language limit is unusable (the file is kept).
                Some(tag) if tag.tag.len() > crate::validate::MAX_LANGUAGE_BYTES => {
                    notes.push(LinkNote::ExtendedLanguageUnreadable {
                        track_id,
                        bytes: t.len(),
                    });
                }
                Some(tag) => elng_ok = Some((tag, t)),
                None => notes.push(LinkNote::LanguageNotRecognised {
                    track_id,
                    field: LanguageField::Elng,
                    value: t.clone(),
                }),
            }
        }
        Some(ExtendedLanguage::Unreadable { bytes }) => {
            notes.push(LinkNote::ExtendedLanguageUnreadable {
                track_id,
                bytes: *bytes,
            });
        }
        None => {}
    }
    let packed = mdhd.map(|c| unpack_mdhd(track_id, c));
    if let Some(p) = &packed {
        evidence.push(RawField::new("mdhd", p.text.as_str()));
    }
    if let Some((tag, text)) = elng_ok {
        if let Some(Unpacked { tag: Some(m), .. }) = &packed {
            if m.tag != "und" {
                if let (Some(a), Some(b)) = (&tag.language, &m.language) {
                    if tag.is_ordinary() && m.is_ordinary() && a != b {
                        notes.push(LinkNote::LanguageFieldsDisagree { track_id });
                    }
                }
            }
        }
        let value = tag.tag;
        let provenance = provenance_for(&value, text);
        return Some(Stated {
            value,
            provenance,
            evidence,
        });
    }
    if let Some(p) = packed {
        if let Some(n) = p.note {
            notes.push(n);
        }
        let provenance = provenance_for(&p.value, &p.text);
        return Some(Stated {
            value: p.value,
            provenance,
            evidence,
        });
    }
    // Only an `elng` that could be read but not recognised: kept as `und`.
    elng_text.map(|_| Stated {
        value: "und".to_string(),
        provenance: Provenance::Translated,
        evidence,
    })
}

struct Cand {
    link: Link,
    holder: u32,
    kind: FourCc,
    to: u32,
}

/// Groups a track's references by type (boxes of one type joined), in stored
/// order, each type's different non-zero numbers in order.
fn joined(refs: &[TrackReference]) -> Vec<(FourCc, Vec<u32>)> {
    let mut out: Vec<(FourCc, Vec<u32>)> = Vec::new();
    for r in refs {
        let pos = match out.iter().position(|(k, _)| *k == r.kind) {
            Some(p) => p,
            None => {
                out.push((r.kind, Vec::new()));
                out.len() - 1
            }
        };
        for n in &r.track_ids {
            if *n != 0 && !out[pos].1.contains(n) {
                out[pos].1.push(*n);
            }
        }
    }
    out
}

/// Reads the links and labels of one MP4/MOV file. Starts from
/// [`translate_layout_with_timing`] and checks the document again.
///
/// # Errors
///
/// A [`TranslateError`] as [`translate_layout_with_timing`]; or
/// `InvalidResult` (not expected) if the finished document does not validate.
pub fn translate_layout_with_links(
    asset: AssetId,
    layout: &Mp4Layout,
) -> Result<LinkedTranslation, TranslateError> {
    let mut timed = translate_layout_with_timing(asset.clone(), layout)?;
    let mut notes: Vec<LinkNote> = Vec::new();
    let mk_id =
        |n: u32| TrackId::new(format!("track-{n}")).map_err(|_| TranslateError::InvalidTrackId);

    // How often each track number is used in the file.
    let mut uses: HashMap<u32, usize> = HashMap::new();
    for t in &layout.video_tracks {
        *uses.entry(t.track_id).or_default() += 1;
    }
    for o in &layout.other_tracks {
        *uses.entry(o.track_id).or_default() += 1;
    }

    // 1. Companion tracks.
    if layout.unreadable_other_tracks > 0 {
        notes.push(LinkNote::UnreadableTracks {
            count: layout.unreadable_other_tracks,
        });
    }
    let mut kept: Vec<&OtherTrackFacts> = Vec::new();
    let mut companions: Vec<CompanionTrack> = Vec::new();
    for o in &layout.other_tracks {
        if o.track_id == 0 || uses.get(&o.track_id).copied().unwrap_or(0) > 1 {
            notes.push(LinkNote::TrackLeftOut {
                track_id: o.track_id,
            });
            continue;
        }
        let mut ct = CompanionTrack::new(mk_id(o.track_id)?, asset.clone(), kind_of(o.handler));
        ct.native_id = Some(NativeTrackId::Mp4 {
            track_id: o.track_id,
        });
        ct.mp4_header = Some(o.header.clone());
        if let Some(h) = o.handler {
            ct.raw.push(RawField::new("hdlr", hdlr_text(h)));
            if h.0 == *b"clcp" {
                let mut labels = TrackLabels::new();
                let mut roles = Stated::new(vec![Role::Sdh], Provenance::Translated);
                roles.evidence.push(RawField::new("hdlr", "clcp"));
                labels.roles = Some(roles);
                ct.labels = Some(labels);
            }
        }
        kept.push(o);
        companions.push(ct);
    }

    // 2. Companion groups.
    struct Member {
        kind: K,
        track_id: u32,
        id: TrackId,
        enabled: bool,
    }
    let mut by_number: BTreeMap<i16, Vec<Member>> = BTreeMap::new();
    for t in &layout.video_tracks {
        if t.header.alternate_group != 0 {
            by_number
                .entry(t.header.alternate_group)
                .or_default()
                .push(Member {
                    kind: K::Video,
                    track_id: t.track_id,
                    id: mk_id(t.track_id)?,
                    enabled: t.header.is_enabled(),
                });
        }
    }
    for (o, c) in kept.iter().zip(&companions) {
        if o.header.alternate_group != 0 {
            by_number
                .entry(o.header.alternate_group)
                .or_default()
                .push(Member {
                    kind: match c.kind {
                        CompanionKind::Audio => K::Audio,
                        CompanionKind::Subtitle => K::Subtitle,
                        CompanionKind::Other => K::Other,
                    },
                    track_id: o.track_id,
                    id: c.id.clone(),
                    enabled: o.header.is_enabled(),
                });
        }
    }
    let mut groups: Vec<AlternateGroup> = Vec::new();
    for (number, mut members) in by_number {
        let kinds: HashSet<K> = members.iter().map(|m| m.kind).collect();
        if kinds.len() >= 2 {
            notes.push(LinkNote::MixedAlternateNumber { number });
            continue;
        }
        let word = match members[0].kind {
            K::Audio => "audio",
            K::Subtitle => "subtitle",
            _ => continue,
        };
        if members.len() < 2 {
            continue;
        }
        members.sort_by_key(|m| m.track_id);
        let gid = GroupId::new(format!("alt-{number}-{word}"))
            .map_err(|_| TranslateError::InvalidTrackId)?;
        let mut g = AlternateGroup::new(
            gid,
            Provenance::Native,
            members.iter().map(|m| m.id.clone()).collect(),
        );
        let enabled: Vec<&Member> = members.iter().filter(|m| m.enabled).collect();
        if enabled.len() == 1 {
            g.default = Some(enabled[0].id.clone());
        }
        groups.push(g);
    }

    // 3. Languages: video tracks first, then the others, in file order.
    {
        let doc = &mut timed.translation.presentation;
        for t in &layout.video_tracks {
            let lang = language_for(
                t.track_id,
                t.language,
                t.extended_language.as_ref(),
                &mut notes,
            );
            if let Some(l) = lang {
                let id = mk_id(t.track_id)?;
                if let Some(vt) = doc.tracks.iter_mut().find(|v| v.id == id) {
                    let mut labels = TrackLabels::new();
                    labels.language = Some(l);
                    vt.labels = Some(labels);
                }
            }
        }
    }
    for (o, c) in kept.iter().zip(companions.iter_mut()) {
        let lang = language_for(
            o.track_id,
            o.language,
            o.extended_language.as_ref(),
            &mut notes,
        );
        if let Some(l) = lang {
            c.labels.get_or_insert_with(TrackLabels::new).language = Some(l);
        }
    }

    // 4. References.
    struct Info {
        kind: K,
        handler: Option<FourCc>,
    }
    let mut info: HashMap<u32, Info> = HashMap::new();
    for t in &layout.video_tracks {
        info.insert(
            t.track_id,
            Info {
                kind: K::Video,
                handler: None,
            },
        );
    }
    for o in &layout.other_tracks {
        info.entry(o.track_id).or_insert(Info {
            kind: match kind_of(o.handler) {
                CompanionKind::Audio => K::Audio,
                CompanionKind::Subtitle => K::Subtitle,
                CompanionKind::Other => K::Other,
            },
            handler: o.handler,
        });
    }
    let holders: Vec<(u32, &[TrackReference])> = layout
        .video_tracks
        .iter()
        .map(|t| (t.track_id, t.references.as_slice()))
        .chain(kept.iter().map(|o| (o.track_id, o.references.as_slice())))
        .collect();
    let mut cands: Vec<Cand> = Vec::new();
    let mut cut = 0usize; // notes not stored once past the cap
    for (a, refs) in holders {
        let a_info = info.get(&a);
        for (kind, targets) in joined(refs) {
            for &b in &targets {
                let reason = (|| {
                    let b_info = info.get(&b);
                    if b_info.is_none() {
                        return Some(NotLinked::MissingTrack);
                    }
                    if uses.get(&b).copied().unwrap_or(0) > 1 {
                        return Some(NotLinked::AmbiguousTrack);
                    }
                    if b == a {
                        return Some(NotLinked::ItselfReferenced);
                    }
                    let (Some(ak), Some(bi)) = (a_info, b_info) else {
                        return Some(NotLinked::MissingTrack);
                    };
                    let kinds_ok = match &kind.0 {
                        b"fall" => ak.kind == K::Audio && bi.kind == K::Audio,
                        b"folw" => ak.kind == K::Audio && bi.kind == K::Subtitle,
                        b"forc" => ak.kind == K::Subtitle && bi.kind == K::Subtitle,
                        b"clcp" => {
                            matches!(ak.kind, K::Video | K::Audio)
                                && bi.handler.map(|h| h.0) == Some(*b"clcp")
                        }
                        _ => return Some(NotLinked::UnknownType),
                    };
                    if !kinds_ok {
                        return Some(NotLinked::WrongTrackKinds);
                    }
                    if matches!(&kind.0, b"folw" | b"forc") && targets.len() >= 2 {
                        return Some(NotLinked::SeveralTargets);
                    }
                    None
                })();
                if let Some(reason) = reason {
                    if notes.len() > MAX_LINK_NOTES {
                        cut += 1;
                    } else {
                        notes.push(LinkNote::ReferenceNotLinked {
                            track_id: a,
                            kind,
                            to: b,
                            reason,
                        });
                    }
                    continue;
                }
                let (ida, idb) = (mk_id(a)?, mk_id(b)?);
                let (from, to, lk) = match &kind.0 {
                    b"fall" => (idb, ida, LinkKind::FallbackFor),
                    b"folw" => (ida, idb, LinkKind::DefaultSubtitles),
                    b"forc" => (ida, idb, LinkKind::ForcedSubtitles),
                    _ => (idb, ida, LinkKind::SubtitlesFor),
                };
                let mut link = Link::new(from, LinkTarget::Track(to), lk, Provenance::Translated);
                link.evidence.push(RawField::new(
                    format!("tref.{}", hdlr_text(kind)),
                    format!("{a}>{b}"),
                ));
                cands.push(Cand {
                    link,
                    holder: a,
                    kind,
                    to: b,
                });
            }
        }
    }

    // 5. Too many, or loops.
    if cands.len() > MAX_LINKS {
        notes.push(LinkNote::TooManyLinks { found: cands.len() });
        cands.clear();
    } else {
        let mut cyclic = vec![false; cands.len()];
        for lk in [LinkKind::FallbackFor, LinkKind::ForcedSubtitles] {
            let mut edges: HashMap<&str, Vec<&str>> = HashMap::new();
            for c in cands.iter().filter(|c| c.link.kind == lk) {
                if let LinkTarget::Track(t) = &c.link.to {
                    edges
                        .entry(c.link.from.as_str())
                        .or_default()
                        .push(t.as_str());
                }
            }
            for (i, c) in cands.iter().enumerate() {
                if c.link.kind != lk {
                    continue;
                }
                let LinkTarget::Track(t) = &c.link.to else {
                    continue;
                };
                let mut seen: HashSet<&str> = HashSet::new();
                let mut stack = vec![t.as_str()];
                while let Some(n) = stack.pop() {
                    if n == c.link.from.as_str() {
                        cyclic[i] = true;
                        break;
                    }
                    if seen.insert(n) {
                        if let Some(next) = edges.get(n) {
                            stack.extend(next.iter().copied());
                        }
                    }
                }
            }
        }
        let mut keep = Vec::with_capacity(cands.len());
        for (c, cyc) in cands.into_iter().zip(cyclic) {
            if cyc {
                notes.push(LinkNote::ReferenceNotLinked {
                    track_id: c.holder,
                    kind: c.kind,
                    to: c.to,
                    reason: NotLinked::Cycle,
                });
            } else {
                keep.push(c);
            }
        }
        cands = keep;
    }

    // `forc`: the forced-only track gets the role `forced`.
    for c in &cands {
        if c.link.kind != LinkKind::ForcedSubtitles {
            continue;
        }
        let LinkTarget::Track(t) = &c.link.to else {
            continue;
        };
        if let Some(ct) = companions.iter_mut().find(|x| x.id == *t) {
            let labels = ct.labels.get_or_insert_with(TrackLabels::new);
            let roles = labels
                .roles
                .get_or_insert_with(|| Stated::new(Vec::new(), Provenance::Translated));
            if !roles.value.contains(&Role::Forced) {
                roles.value.push(Role::Forced);
            }
            for e in &c.link.evidence {
                if roles.evidence.len() < crate::validate::MAX_EVIDENCE_FIELDS {
                    roles.evidence.push(e.clone());
                }
            }
        }
    }

    let doc = &mut timed.translation.presentation;
    doc.companion_tracks = companions;
    doc.companion_groups = groups;
    doc.links = cands.into_iter().map(|c| c.link).collect();
    let v = doc.validate();
    if !v.errors.is_empty() {
        return Err(TranslateError::InvalidResult(v.errors));
    }
    if notes.len() > MAX_LINK_NOTES || cut > 0 {
        let left_out = notes.len().saturating_sub(MAX_LINK_NOTES) + cut;
        notes.truncate(MAX_LINK_NOTES);
        notes.push(LinkNote::NotesCut { left_out });
    }
    Ok(LinkedTranslation { timed, notes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::isobmff::{MovieHeader, VideoTrackFacts};
    use crate::native::Mp4TrackHeader;
    use crate::rational::Rational;

    const IDENT: [i32; 9] = Mp4TrackHeader::IDENTITY_MATRIX;

    fn pack(s: &str) -> u16 {
        let b = s.as_bytes();
        (u16::from(b[0] - 0x60) << 10) | (u16::from(b[1] - 0x60) << 5) | u16::from(b[2] - 0x60)
    }
    fn refs(list: &[(&[u8; 4], &[u32])]) -> Vec<TrackReference> {
        list.iter()
            .map(|(k, ids)| TrackReference {
                kind: FourCc(**k),
                track_ids: ids.to_vec(),
            })
            .collect()
    }
    fn vid(id: u32, alt: i16, lang: Option<u16>) -> VideoTrackFacts {
        VideoTrackFacts {
            track_id: id,
            tkhd_version: 0,
            header: Mp4TrackHeader::new(3, 0, alt, IDENT, 1920 << 16, 1080 << 16),
            width: Rational::from_integer(1920),
            height: Rational::from_integer(1080),
            media_timescale: None,
            mdhd_version: None,
            media_duration: None,
            language: lang,
            extended_language: None,
            edit_list: None,
            references: Vec::new(),
            picture_times: None,
        }
    }
    fn oth(id: u32, handler: Option<&[u8; 4]>, flags: u32, alt: i16) -> OtherTrackFacts {
        OtherTrackFacts {
            track_id: id,
            handler: handler.map(|h| FourCc(*h)),
            header: Mp4TrackHeader::new(flags, 0, alt, IDENT, 0, 0),
            language: None,
            extended_language: None,
            references: Vec::new(),
        }
    }
    fn lay(video: Vec<VideoTrackFacts>, others: Vec<OtherTrackFacts>) -> Mp4Layout {
        Mp4Layout {
            brand: None,
            movie: MovieHeader {
                version: 0,
                timescale: 1000,
                matrix: IDENT,
            },
            track_count: video.len() + others.len(),
            video_tracks: video,
            other_tracks: others,
            unreadable_other_tracks: 0,
            duplicate_track_ids: Vec::new(),
            fragmented: false,
        }
    }
    fn run(l: &Mp4Layout) -> LinkedTranslation {
        translate_layout_with_links(AssetId::new("f").unwrap(), l).unwrap()
    }
    fn text(s: &str) -> Option<ExtendedLanguage> {
        Some(ExtendedLanguage::Text(s.to_string()))
    }

    type LangCase = Option<(String, Provenance, Vec<(String, String)>)>;
    type RefCase = (
        &'static [u8; 4],
        &'static [u8; 4],
        &'static [u8; 4],
        Option<LinkKind>,
    );

    /// Example A: (`mdhd`, `elng`) to value, provenance, evidence, notes.
    fn lang(mdhd: Option<u16>, elng: Option<ExtendedLanguage>) -> (LangCase, Vec<LinkNote>) {
        let mut notes = Vec::new();
        let s = language_for(1, mdhd, elng.as_ref(), &mut notes);
        let s = s.map(|s| {
            (
                s.value,
                s.provenance,
                s.evidence.into_iter().map(|e| (e.name, e.value)).collect(),
            )
        });
        (s, notes)
    }
    fn ev(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }
    const T: Provenance = Provenance::Translated;
    const N: Provenance = Provenance::Native;

    #[test]
    fn example_a_languages() {
        // 1
        assert_eq!(
            lang(Some(pack("eng")), None),
            (Some(("en".into(), T, ev(&[("mdhd", "eng")]))), vec![])
        );
        assert_eq!(
            lang(Some(pack("fra")), None),
            (Some(("fr".into(), T, ev(&[("mdhd", "fra")]))), vec![])
        );
        // 2
        assert_eq!(
            lang(Some(pack("eng")), text("en-GB")),
            (
                Some(("en-GB".into(), N, ev(&[("elng", "en-GB"), ("mdhd", "eng")]))),
                vec![]
            )
        );
        // 3
        let (s, n) = lang(Some(pack("fra")), text("en-GB"));
        assert_eq!(s.unwrap().0, "en-GB");
        assert_eq!(n, vec![LinkNote::LanguageFieldsDisagree { track_id: 1 }]);
        // 4
        let (s, n) = lang(Some(pack("eng")), text("en_US"));
        assert_eq!(
            s,
            Some(("en".into(), T, ev(&[("elng", "en_US"), ("mdhd", "eng")])))
        );
        assert_eq!(
            n,
            vec![LinkNote::LanguageNotRecognised {
                track_id: 1,
                field: LanguageField::Elng,
                value: "en_US".into()
            }]
        );
        // 5
        let (s, n) = lang(Some(pack("und")), text("sgn-GB"));
        assert_eq!(s.unwrap().0, "bfi");
        assert_eq!(n, vec![]);
        // 6
        assert_eq!(
            lang(Some(0), None),
            (
                Some(("und".into(), T, ev(&[("mdhd", "0x0000")]))),
                vec![LinkNote::MacLanguageCode {
                    track_id: 1,
                    code: 0
                }]
            )
        );
        let (s, n) = lang(Some(0x7FFF), None);
        assert_eq!(s.unwrap().0, "und");
        assert_eq!(n, vec![]);
        // 7
        assert_eq!(
            lang(Some(pack("xyz")), None),
            (
                Some(("und".into(), T, ev(&[("mdhd", "xyz")]))),
                vec![LinkNote::LanguageNotRecognised {
                    track_id: 1,
                    field: LanguageField::Mdhd,
                    value: "xyz".into()
                }]
            )
        );
        assert_eq!(
            lang(Some(pack("und")), None),
            (Some(("und".into(), N, ev(&[("mdhd", "und")]))), vec![])
        );
        // 8
        for code in [0x0400u16, 0x95C7] {
            let (s, n) = lang(Some(code), None);
            let s = s.unwrap();
            assert_eq!((s.0.as_str(), s.1), ("und", T));
            assert_eq!(n, vec![LinkNote::BadPackedLanguage { track_id: 1, code }]);
        }
        // 9
        let (s, n) = lang(Some(pack("jpn")), text("jp-JP"));
        assert_eq!(s.unwrap().0, "jp-JP");
        assert_eq!(n, vec![LinkNote::LanguageFieldsDisagree { track_id: 1 }]);
        // 10
        assert_eq!(
            lang(None, text("fr-CA")),
            (Some(("fr-CA".into(), N, ev(&[("elng", "fr-CA")]))), vec![])
        );
        assert_eq!(lang(None, None), (None, vec![]));
    }

    #[test]
    fn language_near_misses() {
        // An unreadable `elng` is noted and `mdhd` is used.
        let (s, n) = lang(
            Some(pack("deu")),
            Some(ExtendedLanguage::Unreadable { bytes: 3 }),
        );
        assert_eq!(s.unwrap().0, "de");
        assert_eq!(
            n,
            vec![LinkNote::ExtendedLanguageUnreadable {
                track_id: 1,
                bytes: 3
            }]
        );
        // Unreadable and no `mdhd`: no language.
        assert_eq!(
            lang(None, Some(ExtendedLanguage::Unreadable { bytes: 0 })).0,
            None
        );
        // An unrecognised `elng` and no `mdhd`: kept as `und` with the text.
        assert_eq!(
            lang(None, text("English")).0,
            Some(("und".into(), T, ev(&[("elng", "English")])))
        );
        // Same primary language: no disagreement; `mdhd` `und`: none.
        assert_eq!(lang(Some(pack("eng")), text("en-US")).1, vec![]);
        assert_eq!(lang(Some(pack("und")), text("fr")).1, vec![]);
        // `mdhd` notes only when `mdhd` is used.
        assert_eq!(lang(Some(0), text("en")).1, vec![]);
        assert_eq!(lang(Some(0x95C7), text("en")).1, vec![]);
        // Top bit alone is bad; letters 1 and 26 are fine; 27 is bad.
        assert_eq!(lang(Some(pack("aza")), None).1, vec![]);
        assert_eq!(
            lang(Some(0x8000 | pack("eng")), None).1,
            vec![LinkNote::BadPackedLanguage {
                track_id: 1,
                code: 0x8000 | pack("eng")
            }]
        );
        let code27 = (27 << 10) | (1 << 5) | 1;
        assert_eq!(
            lang(Some(code27), None).1,
            vec![LinkNote::BadPackedLanguage {
                track_id: 1,
                code: code27
            }]
        );
        // 0x03FF is the last Macintosh code; 0x0400 the first bad packed one.
        assert_eq!(
            lang(Some(0x03FF), None).1,
            vec![LinkNote::MacLanguageCode {
                track_id: 1,
                code: 0x03FF
            }]
        );
    }

    #[test]
    fn companion_tracks_kinds_and_left_out() {
        let mut a = oth(2, Some(b"soun"), 3, 0);
        a.language = Some(pack("eng"));
        let l = lay(
            vec![vid(1, 0, None), vid(7, 0, None)],
            vec![
                a,
                oth(3, Some(b"sbtl"), 3, 0),
                oth(4, Some(b"subt"), 3, 0),
                oth(5, Some(b"text"), 3, 0),
                oth(6, None, 3, 0),
                oth(0, Some(b"soun"), 3, 0),
                oth(7, Some(b"soun"), 3, 0), // shares a number with a video track
                oth(8, Some(b"soun"), 3, 0),
                oth(8, Some(b"soun"), 3, 0), // repeated: both copies left out
                oth(9, Some(&[0, 1, 2, 3]), 3, 0),
            ],
        );
        let t = run(&l);
        let doc = &t.timed.translation.presentation;
        let kinds: Vec<_> = doc
            .companion_tracks
            .iter()
            .map(|c| (c.id.to_string(), c.kind))
            .collect();
        use CompanionKind::*;
        assert_eq!(
            kinds,
            vec![
                ("track-2".to_string(), Audio),
                ("track-3".to_string(), Subtitle),
                ("track-4".to_string(), Subtitle),
                ("track-5".to_string(), Other),
                ("track-6".to_string(), Other),
                ("track-9".to_string(), Other),
            ]
        );
        assert_eq!(
            t.notes,
            vec![
                LinkNote::TrackLeftOut { track_id: 0 },
                LinkNote::TrackLeftOut { track_id: 7 },
                LinkNote::TrackLeftOut { track_id: 8 },
                LinkNote::TrackLeftOut { track_id: 8 },
            ]
        );
        assert!(doc.companion_tracks[4].raw.is_empty());
        assert_eq!(
            doc.companion_tracks[5].raw,
            vec![RawField::new("hdlr", "0x00010203")]
        );
        assert_eq!(
            doc.companion_tracks[3].raw,
            vec![RawField::new("hdlr", "text")]
        );
        // The video track that shares number 7 stays.
        assert_eq!(doc.tracks.len(), 2);
        // References to repeated numbers are ambiguous.
        let mut l2 = l.clone();
        l2.video_tracks[0].references = refs(&[(b"clcp", &[7]), (b"sync", &[8])]);
        let n = run(&l2).notes;
        assert!(n.contains(&LinkNote::ReferenceNotLinked {
            track_id: 1,
            kind: FourCc(*b"clcp"),
            to: 7,
            reason: NotLinked::AmbiguousTrack
        }));
        assert!(n.contains(&LinkNote::ReferenceNotLinked {
            track_id: 1,
            kind: FourCc(*b"sync"),
            to: 8,
            reason: NotLinked::AmbiguousTrack
        }));
        // Unreadable tracks are counted first.
        let mut l3 = l.clone();
        l3.unreadable_other_tracks = 3;
        assert_eq!(run(&l3).notes[0], LinkNote::UnreadableTracks { count: 3 });
    }

    #[test]
    fn alternate_groups_and_mixed_numbers() {
        let l = lay(
            vec![vid(1, 1, None), vid(2, 0, None)],
            vec![
                oth(3, Some(b"soun"), 3, 1), // number 1: video + sound
                oth(4, Some(b"soun"), 2, 3),
                oth(5, Some(b"soun"), 3, 3),
                oth(6, Some(b"sbtl"), 3, -3),
                oth(7, Some(b"sbtl"), 3, -3), // two enabled: no default
                oth(8, Some(b"text"), 3, 4),
                oth(9, Some(b"text"), 3, 4), // other only: nothing
                oth(10, Some(b"soun"), 3, 5),
                oth(11, Some(b"text"), 3, 5), // sound + other: mixed
                oth(12, Some(b"soun"), 3, 6), // alone: nothing
                oth(13, Some(b"soun"), 0, 7),
                oth(14, Some(b"soun"), 0, 7), // none enabled: no default
            ],
        );
        let t = run(&l);
        let doc = &t.timed.translation.presentation;
        let g: Vec<_> = doc
            .companion_groups
            .iter()
            .map(|g| {
                (
                    g.id.to_string(),
                    g.members.len(),
                    g.default.as_ref().map(|d| d.to_string()),
                )
            })
            .collect();
        assert_eq!(
            g,
            vec![
                ("alt--3-subtitle".to_string(), 2, None),
                ("alt-3-audio".to_string(), 2, Some("track-5".to_string())),
                ("alt-7-audio".to_string(), 2, None),
            ]
        );
        assert_eq!(
            t.notes,
            vec![
                LinkNote::MixedAlternateNumber { number: 1 },
                LinkNote::MixedAlternateNumber { number: 5 },
            ]
        );
        // `labels.default` is never set: MP4 has no such flag.
        assert!(doc.companion_tracks.iter().all(|c| c
            .labels
            .as_ref()
            .and_then(|l| l.default.as_ref())
            .is_none()));
    }

    #[test]
    fn clcp_roles_and_forced_roles() {
        let mut holder1 = oth(2, Some(b"sbtl"), 3, 0);
        holder1.references = refs(&[(b"forc", &[4])]);
        let mut holder2 = oth(3, Some(b"sbtl"), 3, 0);
        holder2.references = refs(&[(b"forc", &[4])]);
        let l = lay(
            vec![vid(1, 0, None)],
            vec![holder1, holder2, oth(4, Some(b"clcp"), 3, 0)],
        );
        let t = run(&l);
        let doc = &t.timed.translation.presentation;
        let roles = doc.companion_tracks[2]
            .labels
            .as_ref()
            .unwrap()
            .roles
            .clone()
            .unwrap();
        assert_eq!(roles.value, vec![Role::Sdh, Role::Forced]);
        assert_eq!(
            roles.evidence,
            vec![
                RawField::new("hdlr", "clcp"),
                RawField::new("tref.forc", "2>4"),
                RawField::new("tref.forc", "3>4"),
            ]
        );
        assert_eq!(doc.links.len(), 2);
        assert!(t.notes.is_empty());
        // A reference that is left out adds no `forced` role.
        let mut l2 = l.clone();
        l2.other_tracks[0].references = refs(&[(b"forc", &[4, 3])]);
        let t2 = run(&l2);
        assert!(t2.timed.translation.presentation.companion_tracks[1]
            .labels
            .is_none());
    }

    #[test]
    fn each_reference_type_and_every_wrong_kind() {
        // (type, holder handler, target handler, expected link kind or None)
        let cases: [RefCase; 12] = [
            (b"fall", b"soun", b"soun", Some(LinkKind::FallbackFor)),
            (b"fall", b"sbtl", b"soun", None),
            (b"fall", b"soun", b"sbtl", None),
            (b"folw", b"soun", b"sbtl", Some(LinkKind::DefaultSubtitles)),
            (b"folw", b"soun", b"soun", None),
            (b"folw", b"sbtl", b"sbtl", None),
            (b"forc", b"sbtl", b"sbtl", Some(LinkKind::ForcedSubtitles)),
            (b"forc", b"soun", b"sbtl", None),
            (b"forc", b"sbtl", b"soun", None),
            (b"clcp", b"soun", b"clcp", Some(LinkKind::SubtitlesFor)),
            (b"clcp", b"soun", b"sbtl", None),
            (b"clcp", b"text", b"clcp", None),
        ];
        for (ty, holder, target, expect) in cases {
            let mut h = oth(2, Some(holder), 3, 0);
            h.references = refs(&[(ty, &[3])]);
            let l = lay(vec![vid(1, 0, None)], vec![h, oth(3, Some(target), 3, 0)]);
            let t = run(&l);
            let links = &t.timed.translation.presentation.links;
            match expect {
                Some(k) => {
                    assert_eq!(links.len(), 1, "{ty:?} {holder:?} {target:?}");
                    assert_eq!(links[0].kind, k);
                }
                None => {
                    assert!(links.is_empty(), "{ty:?} {holder:?} {target:?}");
                    assert_eq!(
                        t.notes,
                        vec![LinkNote::ReferenceNotLinked {
                            track_id: 2,
                            kind: FourCc(*ty),
                            to: 3,
                            reason: NotLinked::WrongTrackKinds
                        }]
                    );
                }
            }
        }
        // `clcp` from a video track is fine; from a "text" holder is not.
        let mut v = vid(1, 0, None);
        v.references = refs(&[(b"clcp", &[2])]);
        let t = run(&lay(vec![v], vec![oth(2, Some(b"clcp"), 3, 0)]));
        assert_eq!(t.timed.translation.presentation.links.len(), 1);
        // Two boxes of one type are joined; a number twice counts once.
        let mut h = oth(2, Some(b"soun"), 3, 0);
        h.references = refs(&[(b"folw", &[3]), (b"folw", &[3, 0])]);
        let t = run(&lay(
            vec![vid(1, 0, None)],
            vec![h, oth(3, Some(b"sbtl"), 3, 0)],
        ));
        assert_eq!(t.timed.translation.presentation.links.len(), 1);
        assert!(t.notes.is_empty());
        // A video track cannot be named by `fall`; a missing target is missing.
        let mut h = oth(2, Some(b"soun"), 3, 0);
        h.references = refs(&[(b"fall", &[1, 99])]);
        let t = run(&lay(vec![vid(1, 0, None)], vec![h]));
        let reasons: Vec<_> = t
            .notes
            .iter()
            .map(|n| match n {
                LinkNote::ReferenceNotLinked { reason, .. } => *reason,
                _ => panic!(),
            })
            .collect();
        assert_eq!(
            reasons,
            vec![NotLinked::WrongTrackKinds, NotLinked::MissingTrack]
        );
    }

    #[test]
    fn hostile_many_tracks_each_naming_all_the_others() {
        let ids: Vec<u32> = (1..=256).collect();
        let others: Vec<OtherTrackFacts> = ids
            .iter()
            .map(|&i| {
                let mut o = oth(i, Some(b"soun"), 3, 0);
                let all: Vec<u32> = ids.iter().copied().filter(|&j| j != i).collect();
                o.references = refs(&[(b"fall", &all)]);
                o
            })
            .collect();
        let start = std::time::Instant::now();
        let t = run(&lay(vec![], others));
        assert!(start.elapsed().as_secs() < 20);
        assert_eq!(t.notes, vec![LinkNote::TooManyLinks { found: 256 * 255 }]);
        assert!(t.timed.translation.presentation.links.is_empty());
        assert_eq!(t.timed.translation.presentation.companion_tracks.len(), 256);
    }

    /// 64 sound tracks; track `i` names the next `per` ones, plus `extra`.
    fn ring(per: usize, extra: Option<(usize, u32)>) -> Mp4Layout {
        let others: Vec<OtherTrackFacts> = (0..64u32)
            .map(|i| {
                let mut o = oth(i + 1, Some(b"soun"), 3, 0);
                let mut targets: Vec<u32> = (1..=per as u32).map(|k| (i + k) % 64 + 1).collect();
                if let Some((who, n)) = extra {
                    if who == i as usize {
                        targets.push(n);
                    }
                }
                o.references = refs(&[(b"fall", &targets)]);
                o
            })
            .collect();
        lay(vec![], others)
    }

    #[test]
    fn link_count_limit_at_and_over() {
        // 64 * 16 = 1024 links: allowed; every one is on a loop here.
        let t = run(&ring(16, None));
        assert!(!t
            .notes
            .iter()
            .any(|n| matches!(n, LinkNote::TooManyLinks { .. })));
        assert_eq!(t.notes.len(), 1024);
        assert!(t.notes.iter().all(|n| matches!(
            n,
            LinkNote::ReferenceNotLinked {
                reason: NotLinked::Cycle,
                ..
            }
        )));
        // One more: none is kept, loops are not looked for.
        let t = run(&ring(16, Some((0, 20))));
        assert_eq!(t.notes, vec![LinkNote::TooManyLinks { found: 1025 }]);
    }

    #[test]
    fn notes_over_the_limit_are_cut() {
        let mut l = ring(16, None);
        // One more note, of another kind, comes first.
        l.other_tracks[0].references.push(TrackReference {
            kind: FourCc(*b"sync"),
            track_ids: vec![2],
        });
        let t = run(&l);
        assert_eq!(t.notes.len(), MAX_LINK_NOTES + 1);
        assert_eq!(t.notes[MAX_LINK_NOTES], LinkNote::NotesCut { left_out: 1 });
        assert_eq!(t.timed.translation.presentation.links.len(), 0);
    }

    #[test]
    fn a_video_track_with_a_missing_alternate_still_translates_and_labels() {
        let mut v = vid(1, 0, Some(pack("eng")));
        v.extended_language = text("en-GB");
        let t = run(&lay(vec![v], vec![]));
        let l = t.timed.translation.presentation.tracks[0]
            .labels
            .clone()
            .unwrap();
        assert_eq!(l.language.unwrap().value, "en-GB");
        assert_eq!(t.timed.translation.presentation.validate().errors, vec![]);
    }

    #[test]
    fn codes_are_distinct_and_fixed() {
        let notes = [
            LinkNote::UnreadableTracks { count: 1 },
            LinkNote::TrackLeftOut { track_id: 1 },
            LinkNote::MixedAlternateNumber { number: 1 },
            LinkNote::ExtendedLanguageUnreadable {
                track_id: 1,
                bytes: 1,
            },
            LinkNote::LanguageNotRecognised {
                track_id: 1,
                field: LanguageField::Mdhd,
                value: String::new(),
            },
            LinkNote::MacLanguageCode {
                track_id: 1,
                code: 1,
            },
            LinkNote::BadPackedLanguage {
                track_id: 1,
                code: 1,
            },
            LinkNote::LanguageFieldsDisagree { track_id: 1 },
            LinkNote::ReferenceNotLinked {
                track_id: 1,
                kind: FourCc(*b"fall"),
                to: 2,
                reason: NotLinked::Cycle,
            },
            LinkNote::TooManyLinks { found: 1 },
            LinkNote::NotesCut { left_out: 1 },
        ];
        let codes: Vec<_> = notes.iter().map(|n| n.code()).collect();
        assert_eq!(
            codes,
            [
                "unreadable_tracks",
                "track_left_out",
                "mixed_alternate_number",
                "extended_language_unreadable",
                "language_not_recognised",
                "mac_language_code",
                "bad_packed_language",
                "language_fields_disagree",
                "reference_not_linked",
                "too_many_links",
                "notes_cut"
            ]
        );
        let why = [
            NotLinked::MissingTrack,
            NotLinked::AmbiguousTrack,
            NotLinked::ItselfReferenced,
            NotLinked::UnknownType,
            NotLinked::WrongTrackKinds,
            NotLinked::SeveralTargets,
            NotLinked::Cycle,
        ];
        let codes: Vec<_> = why.iter().map(|n| n.code()).collect();
        assert_eq!(
            codes,
            [
                "missing_track",
                "ambiguous_track",
                "itself_referenced",
                "unknown_type",
                "wrong_track_kinds",
                "several_targets",
                "cycle"
            ]
        );
    }

    fn forced_by(n: u32, clcp: bool) -> Mp4Layout {
        let mut others = vec![oth(1000, Some(if clcp { b"clcp" } else { b"sbtl" }), 3, 0)];
        for i in 0..n {
            let mut o = oth(i + 1, Some(b"sbtl"), 3, 0);
            o.references = refs(&[(b"forc", &[1000])]);
            others.push(o);
        }
        lay(vec![vid(1000 + 1, 0, None)], others)
    }

    #[test]
    fn many_forc_references_never_overflow_the_evidence_limit() {
        for (n, clcp) in [(16, false), (17, false), (16, true), (40, true)] {
            let t = run(&forced_by(n, clcp));
            let doc = &t.timed.translation.presentation;
            assert_eq!(doc.links.len(), n as usize);
            assert!(doc.links.iter().all(|l| l.evidence.len() == 1));
            let c = doc
                .companion_tracks
                .iter()
                .find(|c| c.id.as_str() == "track-1000")
                .unwrap();
            let r = c.labels.as_ref().unwrap().roles.as_ref().unwrap();
            assert!(r.value.contains(&Role::Forced));
            assert!(r.evidence.len() <= 16);
        }
    }

    #[test]
    fn an_elng_that_grows_when_made_canonical_is_unusable() {
        let mut long = String::from("ja-Latn-heploc-x");
        while long.len() + 9 <= 256 {
            long.push_str("-aaaaaaaa");
        }
        let pad = 256 - long.len();
        if pad >= 2 {
            long.push_str(&format!("-{}", "b".repeat(pad - 1)));
        }
        assert_eq!(long.len(), 256);
        let canon = from_legacy_three_letter(&long).map(|t| t.tag.len());
        let (s, n) = lang(Some(pack("deu")), text(&long));
        let s = s.unwrap();
        assert!(canon.is_some_and(|c| c > 256), "{canon:?}");
        {
            assert_eq!(s.0, "de");
            assert_eq!(
                n,
                vec![LinkNote::ExtendedLanguageUnreadable {
                    track_id: 1,
                    bytes: 256
                }]
            );
        }
        // The whole file is never refused for it.
        let mut v = vid(1, 0, Some(pack("deu")));
        v.extended_language = text(&long);
        let t = run(&lay(vec![v], vec![]));
        assert_eq!(t.timed.translation.presentation.validate().errors, vec![]);
    }
}
