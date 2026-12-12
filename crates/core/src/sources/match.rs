//! Matching input digest and status derivation.
use super::canonical;
use super::model::{
    FallbackMatchStatus, GameMatchRecord, GameMatchStatus, MatchBasis, SourceCandidate,
    SourceMatchStatus,
};
use std::collections::BTreeMap;

pub fn input_key(
    name: &str,
    localized_name: Option<&str>,
    name_hints: &[String],
    subscriptions: &BTreeMap<String, bool>,
) -> String {
    canonical::canonical_sha256(&serde_json::json!({
        "name":name, "localized_name":localized_name,
        "name_hints":name_hints, "subscriptions":subscriptions
    }))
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
    if super::matching::has_publisher_match(&record.sources) {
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

    fn status(
        source: Option<SourceMatchStatus>,
        fallback: Option<FallbackMatchStatus>,
    ) -> GameMatchStatus {
        let game = super::super::model::GameQuery {
            appid: 42,
            name: "Game".into(),
            localized_name: None,
            related_dlc: vec![],
            instance_id: None,
        };
        let mut record = super::super::matching::pending_record(&game, "key".into(), 1);
        if let Some(status) = source {
            record.sources.insert(
                "publisher".into(),
                SourceMatchRecord {
                    index_revision: 1,
                    status,
                    candidates: vec![],
                    detail_pages: vec![],
                    checked_at: 1,
                    diagnostics: vec![],
                },
            );
        }
        record.fallback = fallback.map(|status| FallbackMatchRecord {
            sources_fingerprint: None,
            query_key: "q".into(),
            status,
            candidates: vec![],
            checked_at: 1,
            diagnostics: vec![],
        });
        derive_game_status(&record)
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
            (Some(S::Matched), Some(F::Matched), G::PublisherMatch),
            (Some(S::NoCandidate), Some(F::Matched), G::FallbackMatch),
            (Some(S::NoCandidate), Some(F::NoMatch), G::NoMatch),
            (Some(S::NoCandidate), Some(F::Disabled), G::NoMatch),
            (Some(S::NoIndex), Some(F::Matched), G::FallbackMatch),
            (Some(S::IndexIncomplete), None, G::Incomplete),
            (Some(S::DetailIncomplete), Some(F::NoMatch), G::NoMatch),
            (Some(S::NoCandidate), None, G::Incomplete),
            (Some(S::NoCandidate), Some(F::Failed), G::NoMatch),
            (Some(S::DetailFailed), Some(F::Failed), G::NoMatch),
            (None, Some(F::Failed), G::NoMatch),
            (None, Some(F::Incomplete), G::NoMatch),
            (None, None, G::Pending),
        ] {
            assert_eq!(status(srcs, fb), exp);
        }
    }
}
