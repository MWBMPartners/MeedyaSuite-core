// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Which sound, subtitle or sign-language track belongs to which picture,
//! and which track stands in for another (issue #161, slice 5).
//!
//! A link is **stated**, never worked out from track order, track numbers,
//! names, titles, matching languages or matching lengths. No link means "not
//! stated": an app offers the track for the whole presentation and never
//! picks a picture for it.
//!
//! Read a link as "`from` is the `kind` `to`": track `a1` `SoundFor` view
//! `(pip, v1)` means `a1` is the sound for that view.
//!
//! **Fallback.** `FallbackFor` means "`from` holds the same content as `to`,
//! for a player that cannot use `to`: play one or the other, never both". To
//! a track: the same sound, subtitles or picture in another format. To a
//! composition: one flattened picture standing in for the whole layout.
//! Nothing claims that a player will choose it.
//!
//! **Sign language** has no role in this slice: the picture says it with its
//! language tag (sign languages have their own, for example `bfi`) and a
//! [`LinkKind::SignLanguageFor`] link.

use crate::id::{CompositionId, GroupId, TrackId};
use crate::model::{VideoPresentation, ViewSource};
use crate::native::{Provenance, RawField};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

type Extra = BTreeMap<String, Value>;

/// What a link points at.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum LinkTarget {
    /// One track.
    Track(TrackId),
    /// An alternates group of video tracks.
    AlternateGroup(GroupId),
    /// One view of a composition. A view has no identifier: it is named by
    /// its composition and its source, which is unique there, so reordering
    /// views cannot move a link.
    View {
        /// The composition.
        composition: CompositionId,
        /// What the view shows.
        source: ViewSource,
    },
    /// A whole composition.
    Composition(CompositionId),
}

/// What a link says. Read as "`from` is the `kind` `to`".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum LinkKind {
    /// Sound for a picture.
    SoundFor,
    /// Subtitles for a picture or a sound track.
    SubtitlesFor,
    /// A commentary on a picture or a sound track.
    CommentaryOn,
    /// An audio description of a picture.
    AudioDescriptionOf,
    /// A signer, for a picture or a sound track.
    SignLanguageFor,
    /// The default subtitle track of a sound track.
    DefaultSubtitles,
    /// The forced-only subtitle track of a full subtitle track.
    ForcedSubtitles,
    /// The same content for a player that cannot use `to`: one or the other,
    /// never both.
    FallbackFor,
}

impl LinkKind {
    /// Every kind, in declaration order.
    pub const ALL: [LinkKind; 8] = [
        LinkKind::SoundFor,
        LinkKind::SubtitlesFor,
        LinkKind::CommentaryOn,
        LinkKind::AudioDescriptionOf,
        LinkKind::SignLanguageFor,
        LinkKind::DefaultSubtitles,
        LinkKind::ForcedSubtitles,
        LinkKind::FallbackFor,
    ];
}

/// One stated link.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Link {
    /// The track that is the `kind` of `to`.
    pub from: TrackId,
    /// What it is a `kind` of.
    pub to: LinkTarget,
    /// What the link says.
    pub kind: LinkKind,
    /// Where it came from.
    pub provenance: Provenance,
    /// The file's own words for it. Not written when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<RawField>,
    #[serde(flatten)]
    extra: Extra,
}

impl Link {
    /// A new link with no evidence.
    pub fn new(from: TrackId, to: LinkTarget, kind: LinkKind, provenance: Provenance) -> Self {
        Self {
            from,
            to,
            kind,
            provenance,
            evidence: Vec::new(),
            extra: Extra::new(),
        }
    }
    /// Fields this version does not know.
    pub fn unknown_fields(&self) -> &BTreeMap<String, Value> {
        &self.extra
    }
}

/// How a link applies to a view.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LinkScope {
    /// The link names that view.
    View,
    /// The link names the track the view shows.
    Track,
    /// The link names the group the view shows, or a group holding the track
    /// the view shows.
    Group,
    /// The view shows a group and the link names one member of it; it applies
    /// only while that member is chosen.
    GroupMember {
        /// The member.
        track: TrackId,
    },
    /// The link names the whole composition.
    Composition,
}

/// An actionable link that applies to a view.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ViewLink {
    /// Index into [`VideoPresentation::links`].
    pub link: usize,
    /// How it applies.
    pub scope: LinkScope,
}

impl VideoPresentation {
    /// The actionable links that apply to the view of `composition` whose
    /// source is `source`, in document order, which is **not** an order of
    /// preference. No such view: empty.
    pub fn links_for_view(
        &self,
        composition: &CompositionId,
        source: &ViewSource,
    ) -> Vec<ViewLink> {
        let Some(comp) = self.compositions.iter().find(|c| c.id == *composition) else {
            return Vec::new();
        };
        if !comp.views.iter().any(|v| v.source == *source) {
            return Vec::new();
        }
        let group_of = |track: &TrackId| {
            self.alternate_groups
                .iter()
                .find(|g| g.members.contains(track))
                .map(|g| &g.id)
        };
        let mut out = Vec::new();
        for (i, l) in self.links.iter().enumerate() {
            if !l.provenance.is_actionable() {
                continue;
            }
            let scope = match (&l.to, source) {
                (
                    LinkTarget::View {
                        composition: c,
                        source: s,
                    },
                    _,
                ) if c == composition && s == source => Some(LinkScope::View),
                (LinkTarget::Track(t), ViewSource::Track(s)) if t == s => Some(LinkScope::Track),
                (LinkTarget::AlternateGroup(g), ViewSource::AlternateGroup(s)) if g == s => {
                    Some(LinkScope::Group)
                }
                (LinkTarget::AlternateGroup(g), ViewSource::Track(s)) if group_of(s) == Some(g) => {
                    Some(LinkScope::Group)
                }
                (LinkTarget::Track(t), ViewSource::AlternateGroup(s)) if group_of(t) == Some(s) => {
                    Some(LinkScope::GroupMember { track: t.clone() })
                }
                (LinkTarget::Composition(c), _) if c == composition => Some(LinkScope::Composition),
                _ => None,
            };
            if let Some(scope) = scope {
                out.push(ViewLink { link: i, scope });
            }
        }
        out
    }

    /// The audio and subtitle companion tracks with no actionable
    /// `sound_for`, `subtitles_for`, `commentary_on` or `audio_description_of`
    /// link from them: tracks not tied to any picture.
    pub fn unlinked_tracks(&self) -> Vec<&TrackId> {
        use crate::labels::CompanionKind;
        let linked: std::collections::HashSet<&str> = self
            .links
            .iter()
            .filter(|l| l.provenance.is_actionable())
            .filter(|l| {
                matches!(
                    l.kind,
                    LinkKind::SoundFor
                        | LinkKind::SubtitlesFor
                        | LinkKind::CommentaryOn
                        | LinkKind::AudioDescriptionOf
                )
            })
            .map(|l| l.from.as_str())
            .collect();
        self.companion_tracks
            .iter()
            .filter(|t| matches!(t.kind, CompanionKind::Audio | CompanionKind::Subtitle))
            .filter(|t| !linked.contains(t.id.as_str()))
            .map(|t| &t.id)
            .collect()
    }
}
