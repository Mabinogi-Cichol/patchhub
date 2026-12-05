use super::{
    cancelled, cancelled_error, entry_relevant, error_diagnostic, lead_relevant,
    publisher::effective_detail_for_entry, upstream_identity,
};
use crate::sources::{
    adapters::{self, script::DetailStepState},
    canonical,
    http::RequestContext,
    identity,
    model::{
        DetailRecord, Diagnostic, IdentityEvidence, MatchBasis, QueryContext, SourceCandidate,
        SourceDetail, SourceIndex, SourceIndexEntry, SourceRule, Variant,
    },
    r#match::candidate_is_credible,
    store::SourceStore,
    Result, SOURCE_DETAIL_SCHEMA_VERSION,
};
use std::{
    collections::BTreeMap,
    sync::{atomic::AtomicBool, Arc},
};

#[allow(clippy::too_many_arguments)]
pub(super) fn match_incomplete_entries(
    store: &SourceStore,
    rule: &SourceRule,
    adapter: &adapters::SourceAdapter<'_>,
    index: &SourceIndex,
    query: &QueryContext,
    force_details: bool,
    ctx: &mut RequestContext,
    cancel: &Arc<AtomicBool>,
    now: u64,
    known: &mut Vec<SourceCandidate>,
    detail_pages: &mut Vec<String>,
    diagnostics: &mut Vec<Diagnostic>,
    detail_failed: &mut bool,
) -> Result<Vec<SourceCandidate>> {
    let mut direct: Vec<&SourceIndexEntry> = index
        .entries
        .iter()
        .filter(|entry| {
            !entry.is_complete() && entry.step_data.is_none() && entry_relevant(entry, query, known)
        })
        .collect();
    direct.sort_by_key(|entry| identity::variant(&entry.title) == Variant::Dlc);

    let mut candidates = resolve_entry_batch(
        store,
        rule,
        adapter,
        index.revision,
        &direct,
        query,
        force_details,
        ctx,
        cancel,
        now,
        known,
        detail_pages,
        diagnostics,
        detail_failed,
    )?;

    if query.related_dlc.is_empty() && candidates.iter().any(candidate_is_credible) {
        return Ok(candidates);
    }

    let mut deferred: Vec<&SourceIndexEntry> = index
        .entries
        .iter()
        .filter(|entry| {
            !entry.is_complete() && entry.step_data.is_some() && entry_relevant(entry, query, known)
        })
        .collect();
    deferred.sort_by_key(|entry| identity::variant(&entry.title) == Variant::Dlc);

    let more = resolve_entry_batch(
        store,
        rule,
        adapter,
        index.revision,
        &deferred,
        query,
        force_details,
        ctx,
        cancel,
        now,
        known,
        detail_pages,
        diagnostics,
        detail_failed,
    )?;
    candidates.extend(more);
    Ok(candidates)
}

#[allow(clippy::too_many_arguments)]
fn resolve_entry_batch(
    store: &SourceStore,
    rule: &SourceRule,
    adapter: &adapters::SourceAdapter<'_>,
    index_revision: u64,
    entries: &[&SourceIndexEntry],
    query: &QueryContext,
    force_details: bool,
    ctx: &mut RequestContext,
    cancel: &Arc<AtomicBool>,
    now: u64,
    known: &mut Vec<SourceCandidate>,
    detail_pages: &mut Vec<String>,
    diagnostics: &mut Vec<Diagnostic>,
    detail_failed: &mut bool,
) -> Result<Vec<SourceCandidate>> {
    let mut candidates = Vec::new();
    for entry in entries {
        if cancelled(cancel) {
            return Err(cancelled_error());
        }
        let mut details = resolve_entry_details(
            store,
            rule,
            adapter,
            index_revision,
            entry,
            force_details,
            ctx,
            cancel,
            now,
            detail_pages,
            diagnostics,
            detail_failed,
        )?;
        details.sort_by_key(|detail| identity::variant(&detail.title) == Variant::Dlc);
        for detail in details {
            let effective = effective_detail_for_entry(entry, &detail);
            let found = candidates_from_detail(
                rule,
                &effective,
                entry.appid,
                query,
                known,
                adapter,
                ctx,
                cancel,
            )?;
            known.extend(found.iter().cloned());
            candidates.extend(found);
        }
    }
    Ok(candidates)
}

fn push_detail_page(detail_pages: &mut Vec<String>, page: &str) {
    let canonical = canonical::canonical_page_url(page);
    if !detail_pages.contains(&canonical) {
        detail_pages.push(canonical);
    }
}

/// Loads cached step progress / completed details for `entry`, or steps Lua
/// `resolve_detail(ctx, rule, state)` forward until `current_step >= total_steps`.
#[allow(clippy::too_many_arguments)]
fn resolve_entry_details(
    store: &SourceStore,
    rule: &SourceRule,
    adapter: &adapters::SourceAdapter<'_>,
    index_revision: u64,
    entry: &SourceIndexEntry,
    force_details: bool,
    ctx: &mut RequestContext,
    cancel: &Arc<AtomicBool>,
    now: u64,
    detail_pages: &mut Vec<String>,
    diagnostics: &mut Vec<Diagnostic>,
    detail_failed: &mut bool,
) -> Result<Vec<SourceDetail>> {
    let page = canonical::canonical_page_url(&entry.page);
    push_detail_page(detail_pages, &page);

    let mut state = None;
    if !force_details {
        if let Some(cached) = store.load_detail(&rule.id, &page)? {
            if cached.index_revision == index_revision && cached.current_step >= entry.current_step
            {
                if cached.is_complete() {
                    diagnostics.extend(cached.diagnostics);
                    for detail in &cached.details {
                        push_detail_page(detail_pages, &detail.page);
                    }
                    return Ok(cached.details);
                }
                state = Some(DetailStepState {
                    title: entry.title.clone(),
                    aliases: entry.aliases.clone(),
                    page: page.clone(),
                    appid: entry.appid,
                    current_step: cached.current_step,
                    total_steps: cached.total_steps,
                    step_data: cached.step_data,
                    details: cached.details,
                });
            }
        }
    }

    let mut state = state.unwrap_or_else(|| DetailStepState {
        title: entry.title.clone(),
        aliases: entry.aliases.clone(),
        page: page.clone(),
        appid: entry.appid,
        current_step: entry.current_step,
        total_steps: entry.total_steps,
        step_data: entry.step_data.clone(),
        details: entry.details.clone(),
    });

    while state.current_step < state.total_steps {
        if cancelled(cancel) {
            return Err(cancelled_error());
        }
        let outcome = match adapter.resolve_detail(rule, &state, ctx, cancel) {
            Ok(outcome) => outcome,
            Err(error) => {
                if cancelled(cancel) || error.to_string() == "task_cancelled" {
                    return Err(cancelled_error());
                }
                *detail_failed = true;
                diagnostics.push(error_diagnostic(rule, error));
                return Ok(state.details);
            }
        };
        if cancelled(cancel) {
            return Err(cancelled_error());
        }
        diagnostics.extend(outcome.diagnostics.iter().cloned());
        let advanced = outcome.current_step > state.current_step;
        if advanced {
            state.current_step = outcome.current_step;
        }
        state.total_steps = outcome.total_steps;
        state.step_data = outcome.step_data;
        state.details = outcome.details;
        store.save_detail(&DetailRecord {
            schema_version: SOURCE_DETAIL_SCHEMA_VERSION,
            source_id: rule.id.clone(),
            page: page.clone(),
            index_revision,
            checked_at: now,
            current_step: state.current_step,
            total_steps: state.total_steps,
            step_data: state.step_data.clone(),
            details: state.details.clone(),
            diagnostics: outcome.diagnostics,
        })?;
        if !advanced {
            *detail_failed = true;
            break;
        }
    }

    // Cache resolved sub-article pages (e.g. expanded inside a category step)
    // under their own canonical page key so direct hits reuse them offline.
    let mut sub_pages: BTreeMap<String, Vec<SourceDetail>> = BTreeMap::new();
    for detail in &state.details {
        let sub_page = canonical::canonical_page_url(&detail.page);
        push_detail_page(detail_pages, &sub_page);
        if sub_page != page {
            sub_pages.entry(sub_page).or_default().push(detail.clone());
        }
    }
    for (sub_page, sub_details) in sub_pages {
        store.save_detail(&DetailRecord {
            schema_version: SOURCE_DETAIL_SCHEMA_VERSION,
            source_id: rule.id.clone(),
            page: sub_page,
            index_revision,
            checked_at: now,
            current_step: 1,
            total_steps: 1,
            step_data: None,
            details: sub_details,
            diagnostics: Vec::new(),
        })?;
    }

    Ok(state.details)
}

#[allow(clippy::too_many_arguments)]
fn candidates_from_detail(
    rule: &SourceRule,
    detail: &SourceDetail,
    entry_appid: Option<u32>,
    query: &QueryContext,
    known: &[SourceCandidate],
    adapter: &adapters::SourceAdapter<'_>,
    ctx: &mut RequestContext,
    cancel: &Arc<AtomicBool>,
) -> Result<Vec<SourceCandidate>> {
    let mut check_ids = detail.steam_ids.clone();
    if let Some(id) = entry_appid {
        if !check_ids.contains(&id) {
            check_ids.push(id);
        }
    }
    let confirmed_id: Vec<u32> = match adapter.match_appid(rule, &check_ids, query, ctx, cancel)? {
        Some(false) => return Ok(Vec::new()),
        Some(true) => {
            let mut ids = vec![query.appid];
            for dlc in &query.related_dlc {
                if check_ids.contains(&dlc.appid) && !ids.contains(&dlc.appid) {
                    ids.push(dlc.appid);
                }
            }
            ids
        }
        None => Vec::new(),
    };

    let mut related_query = query.clone();
    let title_relevant = identity::title_relevant(&detail.title, query);
    let upstream = upstream_identity(&detail.page, query.appid, known)
        .filter(|candidate| candidate.variant == identity::variant(&detail.title));
    let known_association = known.iter().any(|candidate| {
        candidate.source_page == detail.page
            && candidate.patch_title == detail.title
            && candidate
                .game_appid
                .is_none_or(|appid| appid == query.appid)
    });
    let base_link = detail.body_links.iter().any(|url| {
        let url = canonical::canonical_page_url(url);
        known
            .iter()
            .any(|candidate| candidate.variant == Variant::Base && candidate.source_page == url)
    });
    // A short DLC title is only promoted to a query hint when it either is a
    // title lead itself or explicitly links to a confirmed base page.
    if upstream.is_some()
        || known_association
        || (lead_relevant(&detail.title, query, known) && (title_relevant || base_link))
    {
        related_query.name_hints.push(detail.title.clone());
    }

    let mut found = identity::build_candidates_from_detail(
        rule,
        detail,
        confirmed_id.as_slice(),
        &related_query,
    );
    for candidate in &mut found {
        if candidate.game_appid.is_none() {
            if let Some(upstream) = upstream {
                candidate.game_appid = Some(query.appid);
                candidate.match_basis = MatchBasis::VerifiedAlias;
                candidate.identity_evidence.push(IdentityEvidence {
                    kind: "verified_upstream".to_string(),
                    appid: Some(query.appid),
                    page: Some(upstream.source_page.clone()),
                });
                candidate
                    .provenance
                    .extend(upstream.provenance.iter().cloned());
                if let Ok(value) = serde_json::to_value(&*candidate) {
                    candidate.fingerprint = canonical::fingerprint(&value);
                }
            }
        }
    }
    Ok(found)
}
