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

struct DetailRun<'a> {
    store: &'a SourceStore,
    rule: &'a SourceRule,
    adapter: &'a adapters::SourceAdapter<'a>,
    index_revision: u64,
    query: &'a QueryContext,
    force_details: bool,
    ctx: &'a mut RequestContext,
    cancel: &'a Arc<AtomicBool>,
    now: u64,
    known: &'a mut Vec<SourceCandidate>,
    detail_pages: &'a mut Vec<String>,
    diagnostics: &'a mut Vec<Diagnostic>,
    detail_failed: &'a mut bool,
}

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
    let mut run = DetailRun {
        store,
        rule,
        adapter,
        index_revision: index.revision,
        query,
        force_details,
        ctx,
        cancel,
        now,
        known,
        detail_pages,
        diagnostics,
        detail_failed,
    };
    let collect = |has_step_data: bool, known: &[SourceCandidate]| {
        let mut entries: Vec<&SourceIndexEntry> = index
            .entries
            .iter()
            .filter(|e| {
                !e.is_complete()
                    && (e.step_data.is_some() == has_step_data)
                    && entry_relevant(e, query, known)
            })
            .collect();
        entries.sort_by_key(|e| identity::variant(&e.title) == Variant::Dlc);
        entries
    };
    let direct = collect(false, run.known);
    let mut candidates = run.resolve_batch(&direct)?;
    if query.related_dlc.is_empty() && candidates.iter().any(candidate_is_credible) {
        return Ok(candidates);
    }
    let deferred = collect(true, run.known);
    candidates.extend(run.resolve_batch(&deferred)?);
    Ok(candidates)
}

impl DetailRun<'_> {
    fn resolve_batch(&mut self, entries: &[&SourceIndexEntry]) -> Result<Vec<SourceCandidate>> {
        let mut candidates = Vec::new();
        for entry in entries {
            if cancelled(self.cancel) {
                return Err(cancelled_error());
            }
            let mut details = self.resolve_entry_details(entry)?;
            details.sort_by_key(|d| identity::variant(&d.title) == Variant::Dlc);
            for detail in details {
                let effective = effective_detail_for_entry(entry, &detail);
                let found = candidates_from_detail(
                    self.rule,
                    &effective,
                    entry.appid,
                    self.query,
                    self.known,
                    self.adapter,
                    self.ctx,
                    self.cancel,
                )?;
                self.known.extend(found.iter().cloned());
                candidates.extend(found);
            }
        }
        Ok(candidates)
    }

    fn resolve_entry_details(&mut self, entry: &SourceIndexEntry) -> Result<Vec<SourceDetail>> {
        let page = canonical::canonical_page_url(&entry.page);
        push_detail_page(self.detail_pages, &page);

        let mut state = None;
        if !self.force_details {
            if let Some(cached) = self.store.load_detail(&self.rule.id, &page)? {
                if cached.index_revision == self.index_revision
                    && cached.current_step >= entry.current_step
                {
                    if cached.is_complete() {
                        self.diagnostics.extend(cached.diagnostics);
                        for d in &cached.details {
                            push_detail_page(self.detail_pages, &d.page);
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
            if cancelled(self.cancel) {
                return Err(cancelled_error());
            }
            let outcome =
                match self
                    .adapter
                    .resolve_detail(self.rule, &state, self.ctx, self.cancel)
                {
                    Ok(o) => o,
                    Err(e) => {
                        if cancelled(self.cancel) || e.to_string() == "task_cancelled" {
                            return Err(cancelled_error());
                        }
                        *self.detail_failed = true;
                        self.diagnostics.push(error_diagnostic(self.rule, e));
                        return Ok(state.details);
                    }
                };
            if cancelled(self.cancel) {
                return Err(cancelled_error());
            }
            self.diagnostics.extend(outcome.diagnostics.iter().cloned());
            let advanced = outcome.current_step > state.current_step;
            if advanced {
                state.current_step = outcome.current_step;
            }
            state.total_steps = outcome.total_steps;
            state.step_data = outcome.step_data;
            state.details = outcome.details;
            self.store.save_detail(&DetailRecord {
                schema_version: SOURCE_DETAIL_SCHEMA_VERSION,
                source_id: self.rule.id.clone(),
                page: page.clone(),
                index_revision: self.index_revision,
                checked_at: self.now,
                current_step: state.current_step,
                total_steps: state.total_steps,
                step_data: state.step_data.clone(),
                details: state.details.clone(),
                diagnostics: outcome.diagnostics,
            })?;
            if !advanced {
                *self.detail_failed = true;
                break;
            }
        }

        let mut sub_pages: BTreeMap<String, Vec<SourceDetail>> = BTreeMap::new();
        for detail in &state.details {
            let sub_page = canonical::canonical_page_url(&detail.page);
            push_detail_page(self.detail_pages, &sub_page);
            if sub_page != page {
                sub_pages.entry(sub_page).or_default().push(detail.clone());
            }
        }
        for (sub_page, sub_details) in sub_pages {
            self.store.save_detail(&DetailRecord {
                schema_version: SOURCE_DETAIL_SCHEMA_VERSION,
                source_id: self.rule.id.clone(),
                page: sub_page,
                index_revision: self.index_revision,
                checked_at: self.now,
                current_step: 1,
                total_steps: 1,
                step_data: None,
                details: sub_details,
                diagnostics: Vec::new(),
            })?;
        }
        Ok(state.details)
    }
}

fn push_detail_page(detail_pages: &mut Vec<String>, page: &str) {
    let canonical = canonical::canonical_page_url(page);
    if !detail_pages.contains(&canonical) {
        detail_pages.push(canonical);
    }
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
    if let Some(id) = entry_appid.filter(|id| !check_ids.contains(id)) {
        check_ids.push(id);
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
        .filter(|c| c.variant == identity::variant(&detail.title));
    let known_assoc = known.iter().any(|c| {
        c.source_page == detail.page
            && c.patch_title == detail.title
            && c.game_appid.is_none_or(|id| id == query.appid)
    });
    let base_link = detail.body_links.iter().any(|url| {
        let u = canonical::canonical_page_url(url);
        known
            .iter()
            .any(|c| c.variant == Variant::Base && c.source_page == u)
    });
    if upstream.is_some()
        || known_assoc
        || (lead_relevant(&detail.title, query, known) && (title_relevant || base_link))
    {
        related_query.name_hints.push(detail.title.clone());
    }

    let mut found =
        identity::build_candidates_from_detail(rule, detail, &confirmed_id, &related_query);
    if let Some(upstream) = upstream {
        for c in &mut found {
            if c.game_appid.is_none() {
                c.game_appid = Some(query.appid);
                c.match_basis = MatchBasis::VerifiedAlias;
                c.identity_evidence.push(IdentityEvidence {
                    kind: "verified_upstream".into(),
                    appid: Some(query.appid),
                    page: Some(upstream.source_page.clone()),
                });
                c.provenance.extend(upstream.provenance.iter().cloned());
                if let Ok(val) = serde_json::to_value(&*c) {
                    c.fingerprint = canonical::fingerprint(&val);
                }
            }
        }
    }
    Ok(found)
}
