use super::{active_fallbacks, cancelled, cancelled_error, dedupe_candidates, error_diagnostic};
use crate::sources::{
    adapters::{self, DiscoverPrevious},
    canonical,
    http::RequestContext,
    identity,
    model::{
        FallbackMatchRecord, FallbackMatchStatus, GameMatchRecord, Overrides, QueryContext,
        SourceCandidate, SourceRule,
    },
    r#match::candidate_is_credible,
    rule_fingerprint, Result, PARSER_VERSION, QUERY_VERSION, SOURCES_ENCODING_VERSION,
};
use std::{
    collections::BTreeMap,
    sync::{atomic::AtomicBool, Arc},
};

/// Decides and, when justified, executes the per-game fallback query.
#[allow(clippy::too_many_arguments)]
pub(super) fn decide_fallback(
    query: &QueryContext,
    previous: Option<&GameMatchRecord>,
    known: &[SourceCandidate],
    fallback_rules: &[&SourceRule],
    script_sources: &BTreeMap<String, String>,
    has_publisher_sources: bool,
    coverage_complete: bool,
    publisher_matched: bool,
    force: bool,
    ctx: &mut RequestContext,
    cancel: &Arc<AtomicBool>,
    now: u64,
) -> Result<Option<FallbackMatchRecord>> {
    let key = fallback_query_key(query, fallback_rules);
    let sources_fingerprint = fallback_set_fingerprint(fallback_rules);
    let record = |status, candidates, diagnostics| {
        Some(FallbackMatchRecord {
            sources_fingerprint: Some(sources_fingerprint.clone()),
            query_key: key.clone(),
            status,
            candidates,
            checked_at: now,
            diagnostics,
        })
    };
    let existing = previous
        .and_then(|record| record.fallback.as_ref())
        .filter(|existing| existing.query_key == key);
    if publisher_matched {
        if let Some(existing) = existing.filter(|existing| is_terminal(existing.status)) {
            return Ok(Some(existing.clone()));
        }
        return Ok(record(
            FallbackMatchStatus::NotNeeded,
            Vec::new(),
            Vec::new(),
        ));
    }
    if !has_publisher_sources {
        return Ok(record(
            FallbackMatchStatus::NotQueried,
            Vec::new(),
            Vec::new(),
        ));
    }
    if fallback_rules.is_empty() {
        return Ok(record(
            FallbackMatchStatus::Disabled,
            Vec::new(),
            Vec::new(),
        ));
    }
    if !force {
        if let Some(existing) = existing.filter(|existing| {
            matches!(
                existing.status,
                FallbackMatchStatus::Matched | FallbackMatchStatus::NoMatch
            )
        }) {
            return Ok(Some(existing.clone()));
        }
    }
    if !coverage_complete {
        if let Some(existing) = existing.filter(|existing| is_terminal(existing.status)) {
            return Ok(Some(existing.clone()));
        }
        return Ok(record(
            FallbackMatchStatus::NotQueried,
            Vec::new(),
            Vec::new(),
        ));
    }
    let mut candidates = Vec::new();
    let mut diagnostics = Vec::new();
    let mut complete = true;
    let mut successful = 0;
    for rule in fallback_rules {
        if cancelled(cancel) {
            return Err(cancelled_error());
        }
        let mut fallback_query = query.clone();
        fallback_query.source_context = vec![rule.id.clone()];
        fallback_query.force = force;
        let mut known_candidates = known.to_vec();
        known_candidates.extend(candidates.iter().cloned());
        if let Some(existing) = existing {
            known_candidates.extend(
                existing
                    .candidates
                    .iter()
                    .filter(|candidate| candidate.source_id == rule.id)
                    .cloned(),
            );
        }
        let discover_previous = DiscoverPrevious {
            known_candidates: dedupe_candidates(known_candidates),
        };
        let outcome =
            adapters::source_adapter(rule, script_sources.get(&rule.id).map(String::as_str))
                .and_then(|adapter| {
                    adapter.discover(rule, &fallback_query, ctx, &discover_previous, cancel)
                });
        if cancelled(cancel) {
            return Err(cancelled_error());
        }
        match outcome {
            Err(error) => {
                complete = false;
                diagnostics.push(error_diagnostic(rule, error));
            }
            Ok(outcome) => {
                complete &= outcome.status == "complete";
                successful += usize::from(outcome.status != "failed");
                candidates.extend(outcome.candidates);
                diagnostics.extend(outcome.diagnostics);
            }
        }
    }
    let candidates = identity::merge_candidates(&candidates);
    let status = if candidates.iter().any(candidate_is_credible) {
        FallbackMatchStatus::Matched
    } else if complete && candidates.is_empty() {
        FallbackMatchStatus::NoMatch
    } else if successful == 0 && candidates.is_empty() {
        FallbackMatchStatus::Failed
    } else {
        FallbackMatchStatus::Incomplete
    };
    Ok(record(status, candidates, diagnostics))
}

fn is_terminal(status: FallbackMatchStatus) -> bool {
    matches!(
        status,
        FallbackMatchStatus::Matched
            | FallbackMatchStatus::NoMatch
            | FallbackMatchStatus::Disabled
            | FallbackMatchStatus::NotNeeded
    )
}

fn fallback_set_fingerprint(rules: &[&SourceRule]) -> String {
    let source_fingerprints: BTreeMap<_, _> = rules
        .iter()
        .map(|rule| {
            let mut effective = (*rule).clone();
            effective.enabled = true;
            (rule.id.clone(), rule_fingerprint(&effective))
        })
        .collect();
    canonical::canonical_sha256(&serde_json::json!({"sources":source_fingerprints,
        "parser_version":PARSER_VERSION,"query_version":QUERY_VERSION,"encoding_version":SOURCES_ENCODING_VERSION}))
}

/// Source-only binding used by read-only projections without frontend name hints.
pub fn fallback_sources_fingerprint(
    rules: &[SourceRule],
    overrides: &Overrides,
    appid: u32,
) -> String {
    fallback_set_fingerprint(&active_fallbacks(rules, overrides, appid))
}

pub(super) fn fallback_query_key(query: &QueryContext, rules: &[&SourceRule]) -> String {
    canonical::canonical_sha256(&serde_json::json!({"appid":query.appid,"name":query.name,
        "name_hints":query.name_hints,"sources_fingerprint":fallback_set_fingerprint(rules)}))
}
