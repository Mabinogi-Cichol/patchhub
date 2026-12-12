use super::{active_rules, cancelled, cancelled_error, dedupe_candidates, error_diagnostic};
use crate::sources::{
    adapters::{self, DiscoverPrevious},
    canonical,
    http::RequestContext,
    identity,
    model::{
        FallbackMatchRecord, FallbackMatchStatus, GameMatchRecord, Overrides, QueryContext,
        SourceCandidate, SourceRole, SourceRule,
    },
    r#match::candidate_is_credible,
    rule_fingerprint, Result, PARSER_VERSION, QUERY_VERSION, SOURCES_ENCODING_VERSION,
};
use std::{
    collections::BTreeMap,
    sync::{atomic::AtomicBool, Arc},
};

#[allow(clippy::too_many_arguments)]
pub(super) fn decide_fallback(
    query: &QueryContext,
    previous: Option<&GameMatchRecord>,
    known: &[SourceCandidate],
    fallback_rules: &[&SourceRule],
    script_sources: &BTreeMap<String, String>,
    has_publisher_sources: bool,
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
        .and_then(|r| r.fallback.as_ref())
        .filter(|e| e.query_key == key);
    if publisher_matched {
        if let Some(e) = existing.filter(|e| {
            matches!(
                e.status,
                FallbackMatchStatus::Matched
                    | FallbackMatchStatus::NoMatch
                    | FallbackMatchStatus::Disabled
                    | FallbackMatchStatus::NotNeeded
            )
        }) {
            return Ok(Some(e.clone()));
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
        if let Some(e) = existing.filter(|e| {
            matches!(
                e.status,
                FallbackMatchStatus::Matched | FallbackMatchStatus::NoMatch
            )
        }) {
            return Ok(Some(e.clone()));
        }
    }
    let (mut candidates, mut diagnostics, mut complete, mut successful) =
        (Vec::new(), Vec::new(), true, 0);
    for rule in fallback_rules {
        if cancelled(cancel) {
            return Err(cancelled_error());
        }
        let mut fb_query = query.clone();
        fb_query.source_context = vec![rule.id.clone()];
        fb_query.force = force;
        let mut known_c = known.to_vec();
        known_c.extend(candidates.iter().cloned());
        if let Some(e) = existing {
            known_c.extend(
                e.candidates
                    .iter()
                    .filter(|c| c.source_id == rule.id)
                    .cloned(),
            );
        }
        let prev = DiscoverPrevious {
            known_candidates: dedupe_candidates(known_c),
        };
        let outcome =
            adapters::source_adapter(rule, script_sources.get(&rule.id).map(String::as_str))
                .and_then(|a| a.discover(rule, &fb_query, ctx, &prev, cancel));
        if cancelled(cancel) {
            return Err(cancelled_error());
        }
        match outcome {
            Err(e) => {
                complete = false;
                diagnostics.push(error_diagnostic(rule, e));
            }
            Ok(o) => {
                complete &= o.status == "complete";
                successful += usize::from(o.status != "failed");
                candidates.extend(o.candidates);
                diagnostics.extend(o.diagnostics);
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

fn fallback_set_fingerprint(rules: &[&SourceRule]) -> String {
    let fps: BTreeMap<_, _> = rules
        .iter()
        .map(|r| {
            let mut eff = (*r).clone();
            eff.enabled = true;
            (r.id.clone(), rule_fingerprint(&eff))
        })
        .collect();
    canonical::canonical_sha256(&serde_json::json!({
        "sources": fps, "parser_version": PARSER_VERSION,
        "query_version": QUERY_VERSION, "encoding_version": SOURCES_ENCODING_VERSION
    }))
}

pub fn fallback_sources_fingerprint(
    rules: &[SourceRule],
    overrides: &Overrides,
    appid: u32,
) -> String {
    fallback_set_fingerprint(&active_rules(
        rules,
        overrides,
        appid,
        SourceRole::FallbackIndexer,
    ))
}

pub(super) fn fallback_query_key(query: &QueryContext, rules: &[&SourceRule]) -> String {
    canonical::canonical_sha256(&serde_json::json!({
        "appid": query.appid, "name": query.name,
        "name_hints": query.name_hints, "sources_fingerprint": fallback_set_fingerprint(rules)
    }))
}
