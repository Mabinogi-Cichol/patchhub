use super::{detail::match_incomplete_entries, merged_hints, query_context};
use crate::sources::{
    adapters,
    http::RequestContext,
    identity, index,
    model::{
        CacheStatus, Diagnostic, GameQuery, QueryContext, SourceCandidate, SourceDetail,
        SourceIndex, SourceIndexEntry, SourceMatchRecord, SourceMatchStatus, SourceRule,
    },
    r#match::candidate_is_credible,
    store::SourceStore,
    Result,
};
use std::{
    collections::HashMap,
    sync::{atomic::AtomicBool, Arc},
};

#[allow(clippy::too_many_arguments)]
pub(super) fn match_publisher_source(
    store: &SourceStore,
    rule: &SourceRule,
    code: Option<&str>,
    index: Option<&SourceIndex>,
    game: &GameQuery,
    query: &QueryContext,
    previous: Option<&SourceMatchRecord>,
    force_details: bool,
    ctx: &mut RequestContext,
    cancel: &Arc<AtomicBool>,
    now: u64,
    known: &mut Vec<SourceCandidate>,
) -> Result<SourceMatchRecord> {
    let Some(index) = index else {
        // Without a published snapshot the source claims no coverage; any
        // previous candidates stay as evidence but never confirm a match.
        return Ok(SourceMatchRecord {
            index_revision: 0,
            status: SourceMatchStatus::NoIndex,
            candidates: previous
                .map(|source| source.candidates.clone())
                .unwrap_or_default(),
            detail_pages: Vec::new(),
            checked_at: now,
            diagnostics: Vec::new(),
        });
    };

    let mut candidates: Vec<SourceCandidate> = Vec::new();
    let mut detail_pages: Vec<String> = Vec::new();
    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    let mut detail_failed = false;

    // Completed Step-1 entries (e.g. single-shot tables) project purely offline.
    let completed = match_completed_entries(rule, index, game);
    known.extend(completed.iter().cloned());
    candidates.extend(completed);

    // Incomplete entries step forward through Lua `resolve_detail` on demand.
    let has_incomplete = index.entries.iter().any(|entry| !entry.is_complete());
    if has_incomplete && !candidates.iter().any(candidate_is_credible) {
        let adapter = adapters::source_adapter(rule, code)?;
        let found = match_incomplete_entries(
            store,
            rule,
            &adapter,
            index,
            query,
            force_details,
            ctx,
            cancel,
            now,
            known,
            &mut detail_pages,
            &mut diagnostics,
            &mut detail_failed,
        )?;
        candidates.extend(found);
    }

    let mut validated = merge_and_validate(rule, candidates, &mut diagnostics);
    // The current attempt's own outcome decides the status; a retained candidate
    // from an earlier success must not upgrade a failed refresh to `matched`.
    let status = publisher_status(index, &validated, detail_failed);
    if detail_failed {
        // A failed detail refresh must not erase previously confirmed results.
        if let Some(previous) = previous {
            for candidate in &previous.candidates {
                if !validated
                    .iter()
                    .any(|seen| seen.candidate_id == candidate.candidate_id)
                {
                    validated.push(candidate.clone());
                }
            }
        }
    }
    Ok(SourceMatchRecord {
        index_revision: index.revision,
        status,
        candidates: validated,
        detail_pages,
        checked_at: now,
        diagnostics,
    })
}

fn publisher_status(
    index: &SourceIndex,
    candidates: &[SourceCandidate],
    detail_failed: bool,
) -> SourceMatchStatus {
    if candidates.iter().any(candidate_is_credible) {
        return SourceMatchStatus::Matched;
    }
    if detail_failed || !candidates.is_empty() {
        return SourceMatchStatus::DetailIncomplete;
    }
    if !index.complete {
        return SourceMatchStatus::IndexIncomplete;
    }
    SourceMatchStatus::NoCandidate
}

fn merge_and_validate(
    rule: &SourceRule,
    mut candidates: Vec<SourceCandidate>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<SourceCandidate> {
    for candidate in &mut candidates {
        index::bind_candidate(rule, candidate);
    }
    let mut validated = Vec::with_capacity(candidates.len());
    for candidate in identity::merge_candidates(&candidates) {
        match identity::validate_candidate(&candidate, rule) {
            Ok(()) => validated.push(candidate),
            Err(error) => diagnostics.push(Diagnostic {
                source_id: Some(rule.id.clone()),
                code: error.to_string(),
                detail: None,
            }),
        }
    }
    validated
}

// ---- completed-entry offline matching -----------------------------------

fn prefers_zh_cn(candidate: &SourceCandidate) -> bool {
    candidate.languages.iter().any(|language| {
        language.eq_ignore_ascii_case("zh-cn") || language.eq_ignore_ascii_case("zh_cn")
    })
}

pub(super) fn effective_detail_for_entry(
    entry: &SourceIndexEntry,
    detail: &SourceDetail,
) -> SourceDetail {
    if entry.aliases.is_empty()
        || entry
            .aliases
            .iter()
            .all(|alias| detail.aliases.contains(alias))
    {
        return detail.clone();
    }
    let mut merged = detail.clone();
    for alias in &entry.aliases {
        if !merged.aliases.contains(alias) {
            merged.aliases.push(alias.clone());
        }
    }
    merged
}

fn confirmed_ids_for_game(
    entry_appid: Option<u32>,
    detail_ids: &[u32],
    appid: u32,
    related_dlc: &[crate::steam::SteamDlc],
) -> Vec<u32> {
    let mut confirmed = Vec::new();
    for id in entry_appid.into_iter().chain(detail_ids.iter().copied()) {
        let relevant = id == appid || related_dlc.iter().any(|dlc| dlc.appid == id);
        if relevant && !confirmed.contains(&id) {
            confirmed.push(id);
        }
    }
    confirmed
}

/// Deterministic offline match against index entries whose `details` were
/// already completed in Step 1 (`entry.is_complete()`). Shared with the
/// read-model `registry.matches` fallback.
pub(crate) fn match_completed_entries(
    rule: &SourceRule,
    index: &SourceIndex,
    game: &GameQuery,
) -> Vec<SourceCandidate> {
    let hints = merged_hints(game, &[]);
    let query = query_context(game, &hints, false, vec![rule.id.clone()]);
    let observed_at = Some(identity::iso8601_utc(index.checked_at));
    let mut candidates = Vec::new();

    for entry in index.entries.iter().filter(|entry| entry.is_complete()) {
        for detail in &entry.details {
            let effective = effective_detail_for_entry(entry, detail);
            let ids = confirmed_ids_for_game(
                entry.appid,
                &effective.steam_ids,
                game.appid,
                &game.related_dlc,
            );
            candidates.extend(identity::build_candidates_from_detail_with_options(
                rule,
                &effective,
                &ids,
                &query,
                observed_at.clone(),
                CacheStatus::Cached,
            ));
        }
    }

    // Deduplicate single-mirror rows sharing an identical download URL, preferring `zh-CN`.
    let mut deduped: Vec<SourceCandidate> = Vec::with_capacity(candidates.len());
    let mut single_mirror_pos: HashMap<String, usize> = HashMap::new();
    for candidate in candidates {
        if candidate.mirrors.len() == 1 {
            let url = candidate.mirrors[0].url.clone();
            if let Some(&pos) = single_mirror_pos.get(&url) {
                if !prefers_zh_cn(&deduped[pos]) && prefers_zh_cn(&candidate) {
                    deduped[pos] = candidate;
                }
                continue;
            }
            single_mirror_pos.insert(url, deduped.len());
        }
        deduped.push(candidate);
    }
    deduped
}
