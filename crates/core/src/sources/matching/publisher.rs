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
        return Ok(SourceMatchRecord {
            index_revision: 0,
            status: SourceMatchStatus::NoIndex,
            candidates: previous.map(|s| s.candidates.clone()).unwrap_or_default(),
            detail_pages: Vec::new(),
            checked_at: now,
            diagnostics: Vec::new(),
        });
    };

    let (mut candidates, mut detail_pages, mut diagnostics, mut detail_failed) =
        (Vec::new(), Vec::new(), Vec::new(), false);
    let completed = match_completed_entries(rule, index, game);
    known.extend(completed.iter().cloned());
    candidates.extend(completed);

    if index.entries.iter().any(|e| !e.is_complete())
        && !candidates.iter().any(candidate_is_credible)
    {
        let adapter = adapters::source_adapter(rule, code)?;
        candidates.extend(match_incomplete_entries(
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
        )?);
    }

    let mut validated = merge_and_validate(rule, candidates, &mut diagnostics);
    let status = if validated.iter().any(candidate_is_credible) {
        SourceMatchStatus::Matched
    } else if detail_failed || !validated.is_empty() {
        SourceMatchStatus::DetailIncomplete
    } else if !index.complete {
        SourceMatchStatus::IndexIncomplete
    } else {
        SourceMatchStatus::NoCandidate
    };
    if detail_failed {
        if let Some(prev) = previous {
            for c in &prev.candidates {
                if !validated
                    .iter()
                    .any(|seen| seen.candidate_id == c.candidate_id)
                {
                    validated.push(c.clone());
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

fn merge_and_validate(
    rule: &SourceRule,
    mut candidates: Vec<SourceCandidate>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<SourceCandidate> {
    for c in &mut candidates {
        index::bind_candidate(rule, c);
    }
    let mut validated = Vec::with_capacity(candidates.len());
    for c in identity::merge_candidates(&candidates) {
        match identity::validate_candidate(&c, rule) {
            Ok(()) => validated.push(c),
            Err(e) => diagnostics.push(Diagnostic {
                source_id: Some(rule.id.clone()),
                code: e.to_string(),
                detail: None,
            }),
        }
    }
    validated
}

fn prefers_zh_cn(c: &SourceCandidate) -> bool {
    c.languages
        .iter()
        .any(|l| l.eq_ignore_ascii_case("zh-cn") || l.eq_ignore_ascii_case("zh_cn"))
}

pub(super) fn effective_detail_for_entry(
    entry: &SourceIndexEntry,
    detail: &SourceDetail,
) -> SourceDetail {
    if entry.aliases.is_empty() || entry.aliases.iter().all(|a| detail.aliases.contains(a)) {
        return detail.clone();
    }
    let mut merged = detail.clone();
    for a in &entry.aliases {
        if !merged.aliases.contains(a) {
            merged.aliases.push(a.clone());
        }
    }
    merged
}

pub(crate) fn match_completed_entries(
    rule: &SourceRule,
    index: &SourceIndex,
    game: &GameQuery,
) -> Vec<SourceCandidate> {
    let hints = merged_hints(game, &[]);
    let query = query_context(game, &hints, false, vec![rule.id.clone()]);
    let observed_at = Some(identity::iso8601_utc(index.checked_at));
    let mut candidates = Vec::new();

    for entry in index.entries.iter().filter(|e| e.is_complete()) {
        for detail in &entry.details {
            let effective = effective_detail_for_entry(entry, detail);
            let mut ids = Vec::new();
            for id in entry
                .appid
                .into_iter()
                .chain(effective.steam_ids.iter().copied())
            {
                if (id == game.appid || game.related_dlc.iter().any(|d| d.appid == id))
                    && !ids.contains(&id)
                {
                    ids.push(id);
                }
            }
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

    let mut deduped: Vec<SourceCandidate> = Vec::with_capacity(candidates.len());
    let mut single_mirror_pos: HashMap<String, usize> = HashMap::new();
    for c in candidates {
        if c.mirrors.len() == 1 {
            let url = c.mirrors[0].url.clone();
            if let Some(&pos) = single_mirror_pos.get(&url) {
                if !prefers_zh_cn(&deduped[pos]) && prefers_zh_cn(&c) {
                    deduped[pos] = c;
                }
                continue;
            }
            single_mirror_pos.insert(url, deduped.len());
        }
        deduped.push(c);
    }
    deduped
}
