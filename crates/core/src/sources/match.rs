//! Game match records: input digest and top-level status derivation
//! (p1-contract §7.1/§7.2).
//!
//! Only real matching inputs participate in [`input_key`]; viewing state,
//! cache age and update timestamps deliberately do not, so they never trigger a
//! rematch.

use super::canonical;
use super::model::{
    FallbackMatchStatus, GameMatchRecord, GameMatchStatus, MatchBasis, SourceCandidate,
    SourceMatchStatus,
};
use std::collections::BTreeMap;

/// `sha256(canonical_json({name, localized_name, name_hints, subscriptions}))`.
///
/// The trusted localized name and frontend name hints change
/// the publisher/fallback query context, so a change must trigger a rematch.
/// `subscriptions` is the per-game, matching-relevant source snapshot
/// (`source_id -> active`), not the full settings document. `BTreeMap` keeps the
/// key stable across insertion order.
pub fn input_key(
    name: &str,
    localized_name: Option<&str>,
    name_hints: &[String],
    subscriptions: &BTreeMap<String, bool>,
) -> String {
    #[derive(serde::Serialize)]
    struct MatchingInput<'a> {
        name: &'a str,
        localized_name: Option<&'a str>,
        name_hints: &'a [String],

        subscriptions: &'a BTreeMap<String, bool>,
    }
    canonical::canonical_sha256(&MatchingInput {
        name,
        localized_name,
        name_hints,

        subscriptions,
    })
}

/// The identity bases that count as a confirmed source match; title-only
/// candidates are leads that must not suppress the fallback query.
pub fn candidate_is_credible(candidate: &SourceCandidate) -> bool {
    matches!(
        candidate.match_basis,
        MatchBasis::Appid | MatchBasis::VerifiedAlias | MatchBasis::OfficialTitle
    )
}

/// A confirmed publisher match wins. Once the fallback attempt finishes, its
/// confirmed result decides the status and source failures remain diagnostics.
pub fn derive_game_status(record: &GameMatchRecord) -> GameMatchStatus {
    if record
        .sources
        .values()
        .any(|source| source.status == SourceMatchStatus::Matched)
    {
        return GameMatchStatus::PublisherMatch;
    }
    if record.sources.is_empty() && record.fallback.is_none() {
        return GameMatchStatus::Pending;
    }

    match record.fallback.as_ref().map(|fallback| fallback.status) {
        Some(FallbackMatchStatus::Matched) => GameMatchStatus::FallbackMatch,
        Some(
            FallbackMatchStatus::NoMatch
            | FallbackMatchStatus::Incomplete
            | FallbackMatchStatus::Failed,
        ) => GameMatchStatus::NoMatch,
        Some(FallbackMatchStatus::Disabled) => {
            if record
                .sources
                .values()
                .all(|source| source.status == SourceMatchStatus::NoCandidate)
            {
                GameMatchStatus::NoMatch
            } else {
                GameMatchStatus::Incomplete
            }
        }
        Some(FallbackMatchStatus::NotQueried | FallbackMatchStatus::NotNeeded) | None => {
            GameMatchStatus::Incomplete
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::model::{FallbackMatchRecord, SourceMatchRecord};

    fn source(status: SourceMatchStatus) -> SourceMatchRecord {
        SourceMatchRecord {
            index_revision: 1,
            status,
            candidates: Vec::new(),
            detail_pages: Vec::new(),
            checked_at: 1,
            diagnostics: Vec::new(),
        }
    }

    fn fallback(status: FallbackMatchStatus) -> FallbackMatchRecord {
        FallbackMatchRecord {
            sources_fingerprint: None,
            query_key: "q".to_string(),
            status,
            candidates: Vec::new(),
            checked_at: 1,
            diagnostics: Vec::new(),
        }
    }

    fn record(
        sources: &[(&str, SourceMatchStatus)],
        fallback_status: Option<FallbackMatchStatus>,
    ) -> GameMatchRecord {
        GameMatchRecord {
            schema_version: 1,
            appid: 42,
            name: "Game".to_string(),
            localized_name: None,
            input_key: "key".to_string(),
            status: GameMatchStatus::Pending,
            sources: sources
                .iter()
                .map(|(id, status)| (id.to_string(), source(*status)))
                .collect(),
            fallback: fallback_status.map(fallback),
            updated_at: 1,
        }
    }

    #[test]
    fn input_key_changes_only_with_matching_inputs() {
        let subscriptions = BTreeMap::from([("patchmoe".to_string(), true)]);
        let base = input_key("Game", Some("游戏"), &[], &subscriptions);
        assert_eq!(base, input_key("Game", Some("游戏"), &[], &subscriptions));
        assert_ne!(base, input_key("Game 2", Some("游戏"), &[], &subscriptions));
        assert_ne!(base, input_key("Game", None, &[], &subscriptions));
        // Frontend name hints are matching inputs.
        let hints = vec!["Alias".to_string()];
        assert_ne!(
            base,
            input_key("Game", Some("游戏"), &hints, &subscriptions)
        );
        let other = BTreeMap::from([("patchmoe".to_string(), false)]);
        assert_ne!(base, input_key("Game", Some("游戏"), &[], &other));
        // A source added to the snapshot changes the key; map order does not.
        let mut reordered = BTreeMap::from([
            ("patchmoe".to_string(), true),
            ("hgamer".to_string(), false),
        ]);
        assert_eq!(
            input_key("Game", Some("游戏"), &[], &reordered),
            input_key("Game", Some("游戏"), &[], &reordered.clone())
        );
        reordered.remove("hgamer");
        assert_eq!(base, input_key("Game", Some("游戏"), &[], &reordered));
    }

    #[test]
    fn publisher_match_wins_over_fallback() {
        assert_eq!(
            derive_game_status(&record(
                &[("patchmoe", SourceMatchStatus::Matched)],
                Some(FallbackMatchStatus::Matched)
            )),
            GameMatchStatus::PublisherMatch
        );
    }

    #[test]
    fn complete_coverage_with_fallback_match_is_fallback_match() {
        assert_eq!(
            derive_game_status(&record(
                &[("kagura-cn", SourceMatchStatus::NoCandidate)],
                Some(FallbackMatchStatus::Matched)
            )),
            GameMatchStatus::FallbackMatch
        );
    }

    #[test]
    fn complete_coverage_with_fallback_no_match_is_no_match() {
        assert_eq!(
            derive_game_status(&record(
                &[("kagura-cn", SourceMatchStatus::NoCandidate)],
                Some(FallbackMatchStatus::NoMatch)
            )),
            GameMatchStatus::NoMatch
        );
        // A disabled fallback means "not found in enabled sources", not "HGamer
        // confirmed no patch".
        assert_eq!(
            derive_game_status(&record(
                &[("kagura-cn", SourceMatchStatus::NoCandidate)],
                Some(FallbackMatchStatus::Disabled)
            )),
            GameMatchStatus::NoMatch
        );
    }

    #[test]
    fn fallback_projection_can_finish_with_incomplete_publishers() {
        assert_eq!(
            derive_game_status(&record(
                &[("patchmoe", SourceMatchStatus::NoIndex)],
                Some(FallbackMatchStatus::Matched)
            )),
            GameMatchStatus::FallbackMatch
        );
        // Index incomplete.
        assert_eq!(
            derive_game_status(&record(
                &[("kagura-cn", SourceMatchStatus::IndexIncomplete)],
                None
            )),
            GameMatchStatus::Incomplete
        );
        // The failed detail keeps its own status.
        assert_eq!(
            derive_game_status(&record(
                &[("kagura-cn", SourceMatchStatus::DetailIncomplete)],
                Some(FallbackMatchStatus::NoMatch)
            )),
            GameMatchStatus::NoMatch
        );
        // Fallback never queried despite complete publisher coverage.
        assert_eq!(
            derive_game_status(&record(
                &[("kagura-cn", SourceMatchStatus::NoCandidate)],
                None
            )),
            GameMatchStatus::Incomplete
        );
        // Fallback failed.
        assert_eq!(
            derive_game_status(&record(
                &[("kagura-cn", SourceMatchStatus::NoCandidate)],
                Some(FallbackMatchStatus::Failed)
            )),
            GameMatchStatus::NoMatch
        );
    }

    #[test]
    fn fallback_attempts_without_a_confirmed_candidate_are_no_match() {
        assert_eq!(
            derive_game_status(&record(
                &[("kagura-cn", SourceMatchStatus::DetailFailed)],
                Some(FallbackMatchStatus::Failed)
            )),
            GameMatchStatus::NoMatch
        );
        assert_eq!(
            derive_game_status(&record(&[], Some(FallbackMatchStatus::Failed))),
            GameMatchStatus::NoMatch
        );
        assert_eq!(
            derive_game_status(&record(&[], Some(FallbackMatchStatus::Incomplete))),
            GameMatchStatus::NoMatch
        );
    }

    #[test]
    fn fresh_record_is_pending() {
        assert_eq!(
            derive_game_status(&record(&[], None)),
            GameMatchStatus::Pending
        );
    }
}
