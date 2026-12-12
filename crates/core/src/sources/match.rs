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

    fn record(
        sources: &[(&str, SourceMatchStatus)],
        fb: Option<FallbackMatchStatus>,
    ) -> GameMatchRecord {
        GameMatchRecord {
            schema_version: 1,
            appid: 42,
            name: "Game".into(),
            localized_name: None,
            input_key: "key".into(),
            status: GameMatchStatus::Pending,
            updated_at: 1,
            sources: sources
                .iter()
                .map(|(id, st)| {
                    (
                        (*id).into(),
                        SourceMatchRecord {
                            index_revision: 1,
                            status: *st,
                            candidates: vec![],
                            detail_pages: vec![],
                            checked_at: 1,
                            diagnostics: vec![],
                        },
                    )
                })
                .collect(),
            fallback: fb.map(|st| FallbackMatchRecord {
                sources_fingerprint: None,
                query_key: "q".into(),
                status: st,
                candidates: vec![],
                checked_at: 1,
                diagnostics: vec![],
            }),
        }
    }

    #[test]
    fn input_key_and_status_derivation() {
        let sub = BTreeMap::from([("patchmoe".into(), true)]);
        let base = input_key("Game", Some("游戏"), &[], &sub);
        assert_eq!(base, input_key("Game", Some("游戏"), &[], &sub));
        assert_ne!(base, input_key("Game 2", Some("游戏"), &[], &sub));
        assert_ne!(base, input_key("Game", None, &[], &sub));
        assert_ne!(
            base,
            input_key("Game", Some("游戏"), &["Alias".into()], &sub)
        );
        assert_ne!(
            base,
            input_key(
                "Game",
                Some("游戏"),
                &[],
                &BTreeMap::from([("patchmoe".into(), false)])
            )
        );
        let mut re = BTreeMap::from([("patchmoe".into(), true), ("hgamer".into(), false)]);
        assert_eq!(
            input_key("Game", Some("游戏"), &[], &re),
            input_key("Game", Some("游戏"), &[], &re.clone())
        );
        re.remove("hgamer");
        assert_eq!(base, input_key("Game", Some("游戏"), &[], &re));

        use {FallbackMatchStatus as F, GameMatchStatus as G, SourceMatchStatus as S};
        for (srcs, fb, exp) in [
            (
                &[("patchmoe", S::Matched)][..],
                Some(F::Matched),
                G::PublisherMatch,
            ),
            (
                &[("kagura-cn", S::NoCandidate)],
                Some(F::Matched),
                G::FallbackMatch,
            ),
            (
                &[("kagura-cn", S::NoCandidate)],
                Some(F::NoMatch),
                G::NoMatch,
            ),
            (
                &[("kagura-cn", S::NoCandidate)],
                Some(F::Disabled),
                G::NoMatch,
            ),
            (
                &[("patchmoe", S::NoIndex)],
                Some(F::Matched),
                G::FallbackMatch,
            ),
            (&[("kagura-cn", S::IndexIncomplete)], None, G::Incomplete),
            (
                &[("kagura-cn", S::DetailIncomplete)],
                Some(F::NoMatch),
                G::NoMatch,
            ),
            (&[("kagura-cn", S::NoCandidate)], None, G::Incomplete),
            (
                &[("kagura-cn", S::NoCandidate)],
                Some(F::Failed),
                G::NoMatch,
            ),
            (
                &[("kagura-cn", S::DetailFailed)],
                Some(F::Failed),
                G::NoMatch,
            ),
            (&[], Some(F::Failed), G::NoMatch),
            (&[], Some(F::Incomplete), G::NoMatch),
            (&[], None, G::Pending),
        ] {
            assert_eq!(derive_game_status(&record(srcs, fb)), exp);
        }
    }
}
