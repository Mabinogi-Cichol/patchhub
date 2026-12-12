use super::{
    cancelled, cancelled_error, error_diagnostic, lead_relevant,
    publisher::{merge_aliases, CompiledSourceIndex},
    upstream_identity,
};
use crate::sources::{
    adapters::{self, script::DetailStepState},
    canonical,
    http::RequestContext,
    identity,
    model::{
        DetailRecord, Diagnostic, IdentityEvidence, MatchBasis, QueryContext, SourceCandidate,
        SourceDetail, SourceIndexEntry, SourceRule, Variant,
    },
    r#match::candidate_is_credible,
    store::SourceStore,
    Result, SOURCE_DETAIL_SCHEMA_VERSION,
};
use std::{
    collections::BTreeMap,
    sync::{atomic::AtomicBool, Arc},
};

pub(super) struct DetailRun<'a> {
    pub(super) store: &'a SourceStore,
    pub(super) rule: &'a SourceRule,
    pub(super) adapter: &'a adapters::SourceAdapter<'a>,
    pub(super) index_revision: u64,
    pub(super) query: &'a QueryContext,
    pub(super) force_details: bool,
    pub(super) ctx: &'a mut RequestContext,
    pub(super) cancel: &'a Arc<AtomicBool>,
    pub(super) now: u64,
    pub(super) known: &'a mut Vec<SourceCandidate>,
    pub(super) detail_pages: &'a mut Vec<String>,
    pub(super) diagnostics: &'a mut Vec<Diagnostic>,
    pub(super) detail_failed: &'a mut bool,
}

impl DetailRun<'_> {
    pub(super) fn resolve(&mut self, index: &CompiledSourceIndex) -> Result<Vec<SourceCandidate>> {
        let mut candidates = Vec::new();
        for deferred in [false, true] {
            let mut entries = index.leads(self.query, self.known, deferred);
            entries.sort_by_key(|e| identity::variant(&e.title) == Variant::Dlc);
            for entry in entries {
                if cancelled(self.cancel) {
                    return Err(cancelled_error());
                }
                let mut details = self.resolve_entry_details(entry)?;
                details.sort_by_key(|d| identity::variant(&d.title) == Variant::Dlc);
                for mut detail in details {
                    merge_aliases(&mut detail, &entry.aliases);
                    let found = self.candidates(&detail, entry.appid)?;
                    self.known.extend(found.iter().cloned());
                    candidates.extend(found);
                }
            }
            if self.query.related_dlc.is_empty() && candidates.iter().any(candidate_is_credible) {
                break;
            }
        }
        Ok(candidates)
    }

    fn resolve_entry_details(&mut self, entry: &SourceIndexEntry) -> Result<Vec<SourceDetail>> {
        let page = canonical::canonical_page_url(&entry.page);
        push_detail_page(self.detail_pages, &page);

        let cached = if self.force_details {
            None
        } else {
            self.store.load_detail(&self.rule.id, &page)?.filter(|d| {
                d.index_revision == self.index_revision && d.current_step >= entry.current_step
            })
        };
        let (current_step, total_steps, step_data, details) = match cached {
            Some(d) if d.is_complete() => {
                self.diagnostics.extend(d.diagnostics);
                for detail in &d.details {
                    push_detail_page(self.detail_pages, &detail.page);
                }
                return Ok(d.details);
            }
            Some(d) => (d.current_step, d.total_steps, d.step_data, d.details),
            None => (
                entry.current_step,
                entry.total_steps,
                entry.step_data.clone(),
                entry.details.clone(),
            ),
        };
        let mut state = DetailStepState {
            title: entry.title.clone(),
            aliases: entry.aliases.clone(),
            page: page.clone(),
            appid: entry.appid,
            current_step,
            total_steps,
            step_data,
            details,
        };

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
            let record = DetailRecord {
                schema_version: SOURCE_DETAIL_SCHEMA_VERSION,
                source_id: self.rule.id.clone(),
                page: page.clone(),
                index_revision: self.index_revision,
                checked_at: self.now,
                current_step: state.current_step,
                total_steps: state.total_steps,
                step_data: outcome.step_data,
                details: outcome.details,
                diagnostics: outcome.diagnostics,
            };
            self.store.save_detail(&record)?;
            state.step_data = record.step_data;
            state.details = record.details;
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

impl DetailRun<'_> {
    fn candidates(
        &mut self,
        detail: &SourceDetail,
        entry_appid: Option<u32>,
    ) -> Result<Vec<SourceCandidate>> {
        let (rule, query, known) = (self.rule, self.query, &*self.known);
        let mut check_ids = detail.steam_ids.clone();
        if let Some(id) = entry_appid.filter(|id| !check_ids.contains(id)) {
            check_ids.push(id);
        }
        let confirmed_id: Vec<u32> =
            match self
                .adapter
                .match_appid(rule, &check_ids, query, self.ctx, self.cancel)?
            {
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
}
