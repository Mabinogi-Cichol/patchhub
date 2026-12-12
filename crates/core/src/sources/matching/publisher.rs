use super::{detail::DetailRun, merged_hints, query_context};
use crate::sources::{
    adapters, canonical,
    http::RequestContext,
    identity, index,
    model::{
        CacheStatus, Diagnostic, GameQuery, QueryContext, SourceCandidate, SourceDetail,
        SourceIndex, SourceIndexEntry, SourceMatchRecord, SourceMatchStatus, SourceRule,
    },
    r#match::candidate_is_credible,
    store::SourceStore,
    validate, Result,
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
    index: Option<&CompiledSourceIndex>,
    mut candidates: Vec<SourceCandidate>,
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

    let (mut detail_pages, mut diagnostics, mut detail_failed) = (Vec::new(), Vec::new(), false);
    known.extend(candidates.iter().cloned());
    if !index.by_page.is_empty() && !candidates.iter().any(candidate_is_credible) {
        let adapter = adapters::source_adapter(rule, code)?;
        let mut run = DetailRun {
            store,
            rule,
            adapter: &adapter,
            index_revision: index.raw.revision,
            query,
            force_details,
            ctx,
            cancel,
            now,
            known,
            detail_pages: &mut detail_pages,
            diagnostics: &mut diagnostics,
            detail_failed: &mut detail_failed,
        };
        candidates.extend(run.resolve(index)?);
    }

    let mut validated = merge_and_validate(rule, candidates, &mut diagnostics);
    let status = if validated.iter().any(candidate_is_credible) {
        SourceMatchStatus::Matched
    } else if detail_failed || !validated.is_empty() {
        SourceMatchStatus::DetailIncomplete
    } else if !index.raw.complete {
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
        index_revision: index.raw.revision,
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
    for c in identity::merge_owned(candidates) {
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

pub(super) fn merge_aliases(detail: &mut SourceDetail, aliases: &[String]) {
    for alias in aliases {
        if !detail.aliases.contains(alias) {
            detail.aliases.push(alias.clone());
        }
    }
}

#[derive(Default)]
struct Postings {
    by_appid: HashMap<u32, Vec<usize>>,
    by_title: HashMap<String, Vec<usize>>,
}

// Fold only the lookup key. Exact scoring still uses the original normalized names.
fn title_key(name: &str) -> String {
    let normalized = validate::discovery_normal(name);
    if normalized.is_ascii() {
        normalized
    } else {
        identity::convert(&normalized, identity::Dictionary::Ts).into_owned()
    }
}

impl Postings {
    fn lookup(&self, query: &QueryContext, split: bool) -> Vec<usize> {
        let mut hits = Vec::new();
        for id in std::iter::once(query.appid).chain(query.related_dlc.iter().map(|d| d.appid)) {
            if let Some(list) = self.by_appid.get(&id) {
                hits.extend_from_slice(list);
            }
        }
        for name in std::iter::once(&query.name)
            .chain(&query.localized_name)
            .chain(&query.name_hints)
            .chain(query.related_dlc.iter().filter_map(|d| d.name.as_ref()))
        {
            let key = title_key(name);
            if let Some(list) = self.by_title.get(&key) {
                hits.extend_from_slice(list);
            }
            if split && key.contains('+') {
                if let Some(list) = self.by_title.get(&key.replace('+', "plus")) {
                    hits.extend_from_slice(list);
                }
            }
        }
        hits
    }
}

pub(crate) struct CompiledSourceIndex {
    pub raw: Arc<SourceIndex>,
    complete: Postings,
    details: Vec<(usize, usize, identity::CandidateNames)>,
    leads: Postings,
    by_page: HashMap<String, Vec<usize>>,
}

impl CompiledSourceIndex {
    pub fn new(mut index: SourceIndex, rule: &SourceRule) -> Self {
        let mut complete = Postings::default();
        let mut leads = Postings::default();
        let mut by_page = HashMap::<_, Vec<_>>::new();
        let mut details = Vec::new();
        for (i, entry) in index.entries.iter_mut().enumerate() {
            if !entry.is_complete() {
                by_page
                    .entry(canonical::canonical_page_url(&entry.page))
                    .or_default()
                    .push(i);
                if let Some(id) = entry.appid {
                    leads.by_appid.entry(id).or_default().push(i);
                }
                for t in std::iter::once(&entry.title).chain(&entry.aliases) {
                    for key in [t.clone(), identity::game_title(t), identity::base_title(t)] {
                        leads.by_title.entry(title_key(&key)).or_default().push(i);
                    }
                }
                continue;
            }
            for (j, d) in entry.details.iter_mut().enumerate() {
                merge_aliases(d, &entry.aliases);
                if let Some(id) = entry.appid {
                    d.steam_ids.push(id);
                }
                let names =
                    identity::CandidateNames::new(&d.title, &d.aliases, rule.official_title_match);
                for &id in &d.steam_ids {
                    complete.by_appid.entry(id).or_default().push(details.len());
                }
                for key in names.trusted.union(&names.relevant) {
                    complete
                        .by_title
                        .entry(identity::convert(key, identity::Dictionary::Ts).into_owned())
                        .or_default()
                        .push(details.len());
                }
                details.push((i, j, names));
            }
        }
        Self {
            raw: Arc::new(index),
            complete,
            details,
            leads,
            by_page,
        }
    }

    pub(super) fn upstream<'a>(
        &'a self,
        known: &'a [SourceCandidate],
        appid: u32,
    ) -> impl Iterator<Item = &'a SourceIndexEntry> {
        known
            .iter()
            .filter(move |c| candidate_is_credible(c) && c.game_appid == Some(appid))
            .filter_map(|c| c.upstream_page.as_deref())
            .filter_map(|url| self.by_page.get(&canonical::canonical_page_url(url)))
            .flatten()
            .map(|&i| &self.raw.entries[i])
    }

    pub(super) fn leads(
        &self,
        query: &QueryContext,
        known: &[SourceCandidate],
        deferred: bool,
    ) -> Vec<&SourceIndexEntry> {
        let mut hits = self.leads.lookup(query, false);
        for name in std::iter::once(&query.name)
            .chain(&query.name_hints)
            .chain(known.iter().map(|c| &c.game_title))
        {
            let key = title_key(&identity::base_title(
                name.split(['：', ':']).next().unwrap(),
            ));
            if let Some(list) = self.leads.by_title.get(&key) {
                hits.extend_from_slice(list);
            }
        }
        for c in known {
            if let Some(list) = self.leads.by_title.get(&title_key(&c.patch_title)) {
                hits.extend_from_slice(list);
            }
            if let Some(list) = c
                .upstream_page
                .as_ref()
                .and_then(|p| self.by_page.get(&canonical::canonical_page_url(p)))
            {
                hits.extend_from_slice(list);
            }
        }
        hits.sort_unstable();
        hits.dedup();
        hits.into_iter()
            .map(|i| &self.raw.entries[i])
            .filter(|e| e.step_data.is_some() == deferred && super::entry_relevant(e, query, known))
            .collect()
    }
}

pub(crate) fn match_completed_entries(
    rule: &SourceRule,
    index: &CompiledSourceIndex,
    game: &GameQuery,
) -> Vec<SourceCandidate> {
    let query = query_context(game, &merged_hints(game, &[]), false, Vec::new());
    let mut hits = index.complete.lookup(&query, rule.official_title_match);
    if hits.is_empty() {
        return Vec::new();
    }
    // Restore source order before mirror preference and stable deduplication.
    hits.sort_unstable();
    hits.dedup();
    let observed_at = identity::iso8601_utc(index.raw.checked_at);
    let mut candidates = Vec::new();
    for pos in hits {
        let (i, j, names) = &index.details[pos];
        let entry = &index.raw.entries[*i];
        let detail = &entry.details[*j];
        candidates.extend(identity::detail_candidates(
            rule,
            detail,
            &detail.steam_ids,
            &query,
            Some(&observed_at),
            CacheStatus::Cached,
            Some(names),
        ));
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
