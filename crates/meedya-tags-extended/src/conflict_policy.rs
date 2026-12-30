// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Tag conflict resolution policy.
//
// As the workspace grows (MIK, Serato, Rekordbox, Traktor, VirtualDJ,
// plus MeedyaMeta and standard tags), the same logical datapoint can
// appear in multiple locations with conflicting values. This module
// defines a declarative, configurable policy for picking the winner so
// downstream apps don't disagree about "the" key / BPM / energy.
//
// Inputs: per-source candidates with their `Source` enum from `model`.
// Output: the chosen value with provenance (which source won, which
// alternatives lost).

use std::collections::HashMap;

use crate::model::Source;

// ============================================================
// Policy
// ============================================================

/// Resolvable field — the set of logical datapoints the policy can pick
/// winners for. Not every `ExtendedTags` field needs a policy (cue points
/// aggregate from all sources rather than choosing a winner).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResolvableField {
    Key,
    Bpm,
    Energy,
    Comment,
    Genre,
}

/// What to do when two candidates share the same precedence rank.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tiebreak {
    /// Prefer the candidate whose source is `Source::Standard`.
    PreferStandard,
    /// Prefer the candidate whose source is `Source::MeedyaMeta`.
    PreferMeedyaMeta,
    /// Return an error from `resolve_*` so callers explicitly handle it.
    RaiseError,
}

/// Declarative policy for tag-conflict resolution.
#[derive(Debug, Clone)]
pub struct ConflictPolicy {
    pub field_precedence: HashMap<ResolvableField, Vec<Source>>,
    pub tiebreak: Tiebreak,
}

impl ConflictPolicy {
    /// The default policy: standards-first per the project design
    /// principle, with user-edits (MeedyaMeta) winning over passive
    /// reads from third-party tools. [`Source::Sidecar`] is last for every
    /// field, below [`Source::Unknown`]: it only fills a gap.
    pub fn default_policy() -> Self {
        let mut field_precedence: HashMap<ResolvableField, Vec<Source>> = HashMap::new();
        let by_field = [
            ResolvableField::Key,
            ResolvableField::Bpm,
            ResolvableField::Energy,
            ResolvableField::Comment,
            ResolvableField::Genre,
        ];
        let order = vec![
            Source::MeedyaMeta,
            Source::Standard,
            Source::Serato,
            Source::Rekordbox,
            Source::Traktor,
            Source::VirtualDj,
            Source::MixedInKey,
            Source::Unknown,
            Source::Sidecar,
        ];
        for field in by_field {
            field_precedence.insert(field, order.clone());
        }
        Self {
            field_precedence,
            tiebreak: Tiebreak::PreferStandard,
        }
    }

    /// As [`default_policy`](Self::default_policy), but with
    /// [`Source::Sidecar`] first for every field. Never applied unless the
    /// caller chooses it.
    pub fn prefer_sidecar() -> Self {
        let mut policy = Self::default_policy();
        for order in policy.field_precedence.values_mut() {
            order.retain(|s| *s != Source::Sidecar);
            order.insert(0, Source::Sidecar);
        }
        policy
    }

    /// Return the precedence list for `field`. If the field isn't in the
    /// policy, returns an empty slice (so resolution falls through to
    /// "no winner" behaviour).
    pub fn precedence_for(&self, field: ResolvableField) -> &[Source] {
        self.field_precedence
            .get(&field)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

// ============================================================
// Resolution
// ============================================================

/// A candidate value paired with the source it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate<T> {
    pub value: T,
    pub source: Source,
}

/// A resolution outcome: the chosen winner + the alternatives that lost.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolution<T> {
    pub value: T,
    pub source: Source,
    pub conflicts: Vec<Candidate<T>>,
}

/// Errors that can come out of resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolutionError {
    /// No candidates provided.
    NoCandidates,
    /// Multiple candidates with the same precedence rank, policy
    /// requests RaiseError tiebreak.
    Tie {
        field: ResolvableField,
        sources: Vec<Source>,
    },
}

impl std::fmt::Display for ResolutionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoCandidates => f.write_str("no candidates to resolve"),
            Self::Tie { field, sources } => write!(
                f,
                "{field:?} has tied candidates from {sources:?} with policy=RaiseError"
            ),
        }
    }
}

impl std::error::Error for ResolutionError {}

/// Resolve a set of candidates for `field` per `policy`.
///
/// Algorithm:
/// 1. Rank each candidate by its source's position in the precedence list
///    (lower index = higher precedence). Sources not in the list go last,
///    and an unlisted [`Source::Sidecar`] goes after all of those.
/// 2. Pick the lowest-rank candidate (highest precedence). All others
///    become `conflicts` in the `Resolution`, including a different value
///    from the winner's own source. Only an exact repeat of the winner
///    (same source and same value) is left out.
/// 3. If multiple candidates share the top rank, apply `tiebreak`.
pub fn resolve<T: Clone + PartialEq>(
    field: ResolvableField,
    candidates: Vec<Candidate<T>>,
    policy: &ConflictPolicy,
) -> Result<Resolution<T>, ResolutionError> {
    if candidates.is_empty() {
        return Err(ResolutionError::NoCandidates);
    }

    let precedence = policy.precedence_for(field);
    let rank_of = |s: Source| -> usize {
        precedence
            .iter()
            .position(|p| *p == s)
            .unwrap_or(if s == Source::Sidecar {
                usize::MAX
            } else {
                usize::MAX - 1
            })
    };

    // Find best rank.
    let mut min_rank = usize::MAX;
    for c in &candidates {
        let r = rank_of(c.source);
        if r < min_rank {
            min_rank = r;
        }
    }

    // Collect top-ranked, by position so equal candidates stay distinct.
    let top: Vec<usize> = (0..candidates.len())
        .filter(|&i| rank_of(candidates[i].source) == min_rank)
        .collect();

    let preferred = |wanted: Source| {
        top.iter()
            .copied()
            .find(|&i| candidates[i].source == wanted)
            .unwrap_or(top[0])
    };
    let winner_at = if top.len() > 1 {
        match policy.tiebreak {
            Tiebreak::PreferStandard => preferred(Source::Standard),
            Tiebreak::PreferMeedyaMeta => preferred(Source::MeedyaMeta),
            Tiebreak::RaiseError => {
                let sources = top.iter().map(|&i| candidates[i].source).collect();
                return Err(ResolutionError::Tie { field, sources });
            }
        }
    } else {
        top[0]
    };

    let winner = candidates[winner_at].clone();
    let conflicts: Vec<Candidate<T>> = candidates
        .into_iter()
        .enumerate()
        .filter(|(i, c)| *i != winner_at && *c != winner)
        .map(|(_, c)| c)
        .collect();

    Ok(Resolution {
        value: winner.value,
        source: winner.source,
        conflicts,
    })
}

// ============================================================
// Tests
// ============================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn c<T>(source: Source, value: T) -> Candidate<T> {
        Candidate { source, value }
    }

    #[test]
    fn no_candidates_errors() {
        let policy = ConflictPolicy::default_policy();
        let result: Result<Resolution<String>, _> = resolve(ResolvableField::Key, vec![], &policy);
        assert_eq!(result, Err(ResolutionError::NoCandidates));
    }

    #[test]
    fn single_candidate_wins_trivially() {
        let policy = ConflictPolicy::default_policy();
        let result = resolve(
            ResolvableField::Key,
            vec![c(Source::Serato, "Am".to_owned())],
            &policy,
        )
        .unwrap();
        assert_eq!(result.value, "Am");
        assert_eq!(result.source, Source::Serato);
        assert!(result.conflicts.is_empty());
    }

    #[test]
    fn meedyameta_wins_over_standard() {
        let policy = ConflictPolicy::default_policy();
        let result = resolve(
            ResolvableField::Key,
            vec![
                c(Source::Standard, "Am".to_owned()),
                c(Source::MeedyaMeta, "Bm".to_owned()),
            ],
            &policy,
        )
        .unwrap();
        assert_eq!(result.value, "Bm");
        assert_eq!(result.source, Source::MeedyaMeta);
        assert_eq!(result.conflicts.len(), 1);
        assert_eq!(result.conflicts[0].source, Source::Standard);
    }

    #[test]
    fn standard_wins_over_serato() {
        let policy = ConflictPolicy::default_policy();
        let result = resolve(
            ResolvableField::Bpm,
            vec![c(Source::Serato, 127.5_f64), c(Source::Standard, 128.0)],
            &policy,
        )
        .unwrap();
        assert_eq!(result.source, Source::Standard);
        assert_eq!(result.value, 128.0);
    }

    #[test]
    fn serato_wins_over_traktor() {
        let policy = ConflictPolicy::default_policy();
        let result = resolve(
            ResolvableField::Bpm,
            vec![c(Source::Traktor, 125.0_f64), c(Source::Serato, 128.0)],
            &policy,
        )
        .unwrap();
        assert_eq!(result.source, Source::Serato);
    }

    #[test]
    fn source_outside_policy_loses_to_in_policy() {
        let policy = ConflictPolicy::default_policy();
        let result = resolve(
            ResolvableField::Key,
            vec![
                c(Source::Unknown, "Am".to_owned()), // ranked below every DJ tool
                c(Source::Serato, "C#m".to_owned()),
            ],
            &policy,
        )
        .unwrap();
        assert_eq!(result.source, Source::Serato);
    }

    #[test]
    fn all_unranked_picks_first() {
        let policy = ConflictPolicy::default_policy();
        let result = resolve(
            ResolvableField::Key,
            vec![
                c(Source::Unknown, "Am".to_owned()),
                c(Source::Unknown, "Bm".to_owned()),
            ],
            &policy,
        )
        .unwrap();
        // Same rank, no MeedyaMeta or Standard to break tie → fall
        // through to first.
        assert_eq!(result.value, "Am");
    }

    #[test]
    fn tiebreak_prefer_standard() {
        let mut policy = ConflictPolicy::default_policy();
        // Construct a tie by putting Standard and Serato at the same rank.
        policy.field_precedence.insert(
            ResolvableField::Bpm,
            vec![Source::Standard, Source::Standard, Source::Serato],
        );
        // Above is artificial — easier: precedence with same rank explicitly.
        // For this test, two candidates both at position 0 of precedence
        // can happen if one of them is `Standard` (rank 0) and another is
        // `Serato` (rank 2 in this artificial precedence).
        // Use a more direct case: both candidates at rank 0:
        policy
            .field_precedence
            .insert(ResolvableField::Bpm, vec![Source::Standard, Source::Serato]);
        // Standard is rank 0, Serato is rank 1 — no tie. Make a real tie
        // by giving the same source twice (rank 0 for both):
        policy.field_precedence.insert(
            ResolvableField::Bpm,
            vec![Source::Standard, Source::Standard],
        );
        // Two Standard candidates is the only natural tie (rank 0 == rank 0).
        // policy says PreferStandard → pick first Standard.
        let result = resolve(
            ResolvableField::Bpm,
            vec![c(Source::Standard, 128.0_f64), c(Source::Standard, 130.0)],
            &policy,
        )
        .unwrap();
        assert_eq!(result.source, Source::Standard);
    }

    #[test]
    fn tiebreak_raise_error() {
        let mut policy = ConflictPolicy::default_policy();
        policy.tiebreak = Tiebreak::RaiseError;
        // Force tie by giving same source rank.
        policy
            .field_precedence
            .insert(ResolvableField::Bpm, vec![Source::Serato, Source::Serato]);
        let result = resolve(
            ResolvableField::Bpm,
            vec![c(Source::Serato, 128.0_f64), c(Source::Serato, 130.0)],
            &policy,
        );
        assert!(matches!(result, Err(ResolutionError::Tie { .. })));
    }

    #[test]
    fn unknown_field_falls_through_to_first() {
        // Custom policy with no entry for Genre — resolve treats all
        // sources as unranked (usize::MAX) so the tiebreak applies. With
        // no Standard / MeedyaMeta among the candidates the tiebreak
        // falls through to the first top-ranked entry.
        let mut policy = ConflictPolicy::default_policy();
        policy.field_precedence.remove(&ResolvableField::Genre);
        let result = resolve(
            ResolvableField::Genre,
            vec![
                c(Source::Serato, "House".to_owned()),
                c(Source::Traktor, "Tech".to_owned()),
            ],
            &policy,
        )
        .unwrap();
        assert_eq!(result.value, "House");
    }

    #[test]
    fn unknown_field_with_standard_candidate_prefers_standard() {
        // When the policy has no entry for a field but PreferStandard
        // tiebreak is in effect, a Standard candidate still wins over
        // unranked others. This is the desired safety net.
        let mut policy = ConflictPolicy::default_policy();
        policy.field_precedence.remove(&ResolvableField::Genre);
        let result = resolve(
            ResolvableField::Genre,
            vec![
                c(Source::Serato, "House".to_owned()),
                c(Source::Standard, "Tech".to_owned()),
            ],
            &policy,
        )
        .unwrap();
        assert_eq!(result.value, "Tech");
        assert_eq!(result.source, Source::Standard);
    }

    #[test]
    fn conflicts_records_all_losers() {
        let policy = ConflictPolicy::default_policy();
        let result = resolve(
            ResolvableField::Key,
            vec![
                c(Source::Serato, "Am".to_owned()),
                c(Source::Rekordbox, "C#m".to_owned()),
                c(Source::Traktor, "Bm".to_owned()),
                c(Source::Standard, "Em".to_owned()),
            ],
            &policy,
        )
        .unwrap();
        assert_eq!(result.value, "Em");
        assert_eq!(result.source, Source::Standard);
        assert_eq!(result.conflicts.len(), 3);
    }

    #[test]
    fn default_policy_covers_all_resolvable_fields() {
        let policy = ConflictPolicy::default_policy();
        for field in [
            ResolvableField::Key,
            ResolvableField::Bpm,
            ResolvableField::Energy,
            ResolvableField::Comment,
            ResolvableField::Genre,
        ] {
            assert!(
                !policy.precedence_for(field).is_empty(),
                "default policy missing precedence for {field:?}"
            );
        }
    }

    #[test]
    fn sidecar_loses_to_every_other_source_by_default() {
        let policy = ConflictPolicy::default_policy();
        for other in [
            Source::MeedyaMeta,
            Source::Standard,
            Source::Serato,
            Source::Rekordbox,
            Source::Traktor,
            Source::VirtualDj,
            Source::MixedInKey,
            Source::Unknown,
        ] {
            // Sidecar first, so that order of arrival cannot decide it.
            let result = resolve(
                ResolvableField::Key,
                vec![c(Source::Sidecar, "Am"), c(other, "Bm")],
                &policy,
            )
            .unwrap();
            assert_eq!(result.source, other, "{other:?}");
            assert_eq!(result.conflicts, vec![c(Source::Sidecar, "Am")]);
        }
    }

    #[test]
    fn sidecar_fills_a_gap() {
        let policy = ConflictPolicy::default_policy();
        let result = resolve(
            ResolvableField::Genre,
            vec![c(Source::Sidecar, "House")],
            &policy,
        )
        .unwrap();
        assert_eq!(result.value, "House");
        assert_eq!(result.source, Source::Sidecar);
        assert!(result.conflicts.is_empty());
    }

    #[test]
    fn unlisted_sidecar_loses_to_other_unlisted_sources() {
        let mut policy = ConflictPolicy::default_policy();
        policy.field_precedence.remove(&ResolvableField::Genre);
        let result = resolve(
            ResolvableField::Genre,
            vec![c(Source::Sidecar, "House"), c(Source::Serato, "Tech")],
            &policy,
        )
        .unwrap();
        assert_eq!(result.source, Source::Serato);
    }

    #[test]
    fn prefer_sidecar_is_opt_in() {
        let policy = ConflictPolicy::prefer_sidecar();
        let result = resolve(
            ResolvableField::Bpm,
            vec![c(Source::MeedyaMeta, 128.0), c(Source::Sidecar, 130.0)],
            &policy,
        )
        .unwrap();
        assert_eq!(result.source, Source::Sidecar);
    }

    #[test]
    fn different_values_from_one_source_are_both_reported() {
        let policy = ConflictPolicy::default_policy();
        let result = resolve(
            ResolvableField::Key,
            vec![c(Source::Serato, "Am"), c(Source::Serato, "Bm")],
            &policy,
        )
        .unwrap();
        assert_eq!(result.value, "Am");
        assert_eq!(result.conflicts, vec![c(Source::Serato, "Bm")]);
    }

    #[test]
    fn an_exact_repeat_of_the_winner_is_not_a_conflict() {
        let policy = ConflictPolicy::default_policy();
        let result = resolve(
            ResolvableField::Key,
            vec![c(Source::Serato, "Am"), c(Source::Serato, "Am")],
            &policy,
        )
        .unwrap();
        assert!(result.conflicts.is_empty());
    }
}
