//! Incremental game matching against published [`SourceIndex`] snapshots.

mod detail;
mod fallback;
mod publisher;

use super::http::RequestContext;
use super::identity;
use super::model::{
    Diagnostic, FallbackMatchStatus, GameMatch, GameMatchRecord, GameMatchStatus, GameQuery,
    Overrides, QueryContext, SettingsFile, SourceCandidate, SourceIndex, SourceIndexEntry,
    SourceMatchRecord, SourceMatchStatus, SourceRole, SourceRule, Variant,
};
use super::r#match::{candidate_is_credible, derive_game_status, input_key};
use super::store::SourceStore;
use super::validate;
use super::{
    canonical, index, invalid, Result, GAME_MATCH_SCHEMA_VERSION, PARSER_VERSION, QUERY_VERSION,
};
pub use fallback::fallback_sources_fingerprint;
use fallback::{decide_fallback, fallback_query_key};
pub(crate) use publisher::match_completed_entries;
use publisher::match_publisher_source;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

impl From<&crate::steam::GameInstall> for GameQuery {
    fn from(game: &crate::steam::GameInstall) -> Self {
        Self {
            appid: game.appid,
            name: game.name.clone(),
            localized_name: game.localized_name.clone(),
            related_dlc: game.related_dlc.clone(),
            instance_id: Some(game.instance_id.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchProgress {
    pub phase: String,
    pub completed: usize,
    pub total: usize,
    pub running: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn match_games(
    store: &SourceStore,
    rules: &[SourceRule],
    overrides: &Overrides,
    games: &[GameQuery],
    name_hints: &[String],
    force_details: bool,
    ctx: &mut RequestContext,
    cancel: &Arc<AtomicBool>,
    now: u64,
    mut on_progress: impl FnMut(MatchProgress),
    mut on_update: impl FnMut(&GameMatch),
) -> Result<Vec<GameMatch>> {
    crate::operation::with_cancel(Arc::clone(cancel), || {
        let settings = store.load_settings()?;
        if source_rules_changed(rules, &overrides.added, &settings) {
            return Err(invalid("source_rule_changed"));
        }
        let mut matcher = Matcher {
            store,
            rules,
            overrides,
            name_hints,
            ctx,
            cancel,
            now,
        };
        let games = dedupe_games(games);
        let total = games.len();
        emit(&mut on_progress, "index", 0, total, true);
        let mut results = Vec::with_capacity(total);
        for (i, game) in games.iter().enumerate() {
            if cancelled(cancel) {
                finish_progress(&mut on_progress, results.len(), total);
                return Err(cancelled_error());
            }
            emit(&mut on_progress, "index", i, total, true);
            let previous = store.load_match(game.appid)?;
            let reused = if !force_details {
                match &previous {
                    Some(r) => record_reusable(store, r, game, name_hints, rules, overrides)?,
                    None => false,
                }
            } else {
                false
            };
            if reused {
                results.push(summary_for_game(
                    previous.as_ref().expect("reused record"),
                    game,
                ));
            } else {
                let mut on_phase = |phase: &str| emit(&mut on_progress, phase, i, total, true);
                let opts = MatchOptions {
                    force_details,
                    force_fallback: false,
                    only_source: None,
                };
                let summary =
                    match matcher.run(game, previous.as_ref(), opts, &mut on_phase, &mut on_update)
                    {
                        Ok(r) => r,
                        Err(e) => {
                            finish_progress(&mut on_progress, results.len(), total);
                            return Err(e);
                        }
                    };
                results.push(summary);
            }
            for phase in ["index", "details", "fallback"] {
                emit(&mut on_progress, phase, i + 1, total, true);
            }
        }
        finish_progress(&mut on_progress, total, total);
        Ok(results)
    })
}

#[allow(clippy::too_many_arguments)]
pub fn rematch_game(
    store: &SourceStore,
    rules: &[SourceRule],
    overrides: &Overrides,
    game: &GameQuery,
    name_hints: &[String],
    ctx: &mut RequestContext,
    cancel: &Arc<AtomicBool>,
    now: u64,
    mut on_update: impl FnMut(&GameMatch),
) -> Result<GameMatch> {
    crate::operation::with_cancel(Arc::clone(cancel), || {
        let mut matcher = Matcher {
            store,
            rules,
            overrides,
            name_hints,
            ctx,
            cancel,
            now,
        };
        let previous = store.load_match(game.appid)?;
        let opts = MatchOptions {
            force_details: true,
            force_fallback: true,
            only_source: None,
        };
        matcher.run(game, previous.as_ref(), opts, &mut |_| {}, &mut on_update)
    })
}

#[allow(clippy::too_many_arguments)]
pub fn rematch_source(
    store: &SourceStore,
    rules: &[SourceRule],
    overrides: &Overrides,
    games: &[GameQuery],
    source_id: &str,
    name_hints: &[String],
    ctx: &mut RequestContext,
    cancel: &Arc<AtomicBool>,
    now: u64,
    mut on_update: impl FnMut(&GameMatch),
) -> Result<Vec<GameMatch>> {
    crate::operation::with_cancel(Arc::clone(cancel), || {
        let rule = rules
            .iter()
            .find(|r| r.id == source_id)
            .ok_or_else(|| invalid("unknown_source"))?;
        if rule.role == SourceRole::FallbackIndexer {
            return Err(invalid("unknown_source"));
        }
        let mut matcher = Matcher {
            store,
            rules,
            overrides,
            name_hints,
            ctx,
            cancel,
            now,
        };
        let games = dedupe_games(games);
        let mut results = Vec::with_capacity(games.len());
        let opts = MatchOptions {
            force_details: true,
            force_fallback: false,
            only_source: Some(source_id),
        };
        for game in &games {
            if cancelled(cancel) {
                return Err(cancelled_error());
            }
            let previous = store.load_match(game.appid)?;
            results.push(matcher.run(
                game,
                previous.as_ref(),
                opts,
                &mut |_| {},
                &mut on_update,
            )?);
        }
        Ok(results)
    })
}

pub fn game_match_summary(store: &SourceStore, appid: u32) -> GameMatch {
    match store.load_match(appid) {
        Ok(Some(record)) => {
            let settings = match store.load_settings() {
                Ok(s) => s,
                Err(error) => {
                    let e = crate::projection::DomainError::from(error);
                    return GameMatch {
                        appid,
                        instance_id: None,
                        status: GameMatchStatus::Failed,
                        candidates: Vec::new(),
                        diagnostics: vec![Diagnostic {
                            source_id: None,
                            code: e.code,
                            detail: e.detail,
                        }],
                        source_revisions: BTreeMap::new(),
                    };
                }
            };
            let builtins: Vec<SourceRule> = super::builtin::default_builtins()
                .into_iter()
                .map(|e| e.rule)
                .collect();
            let rules = merged_rules(&builtins, &settings.added);
            let overrides = Overrides {
                enabled: settings.enabled,
                added: settings.added,
                games: settings.games,
            };
            summary_from_record(&current_record(record, &rules, &overrides, |r| {
                store.load_index(&r.id).ok().flatten()
            }))
        }
        _ => GameMatch {
            appid,
            instance_id: None,
            status: GameMatchStatus::Pending,
            candidates: Vec::new(),
            diagnostics: Vec::new(),
            source_revisions: BTreeMap::new(),
        },
    }
}

pub fn match_summary_at(state_dir: &Path, appid: u32) -> Result<Option<GameMatch>> {
    let paths = super::store::StorePaths::new(state_dir);
    match std::fs::symlink_metadata(paths.root()) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    }
    Ok(Some(game_match_summary(
        &SourceStore::open_readonly(state_dir)?,
        appid,
    )))
}

pub fn source_revisions(store: &SourceStore, rules: &[SourceRule]) -> BTreeMap<String, u64> {
    rules
        .iter()
        .filter(|r| r.role != SourceRole::FallbackIndexer)
        .map(|r| {
            let rev = store
                .load_index(&r.id)
                .ok()
                .flatten()
                .filter(|idx| index::compatible(idx, r))
                .map_or(0, |idx| idx.revision);
            (r.id.clone(), rev)
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
struct MatchOptions<'a> {
    force_details: bool,
    force_fallback: bool,
    only_source: Option<&'a str>,
}

struct Matcher<'a> {
    store: &'a SourceStore,
    rules: &'a [SourceRule],
    overrides: &'a Overrides,
    name_hints: &'a [String],
    ctx: &'a mut RequestContext,
    cancel: &'a Arc<AtomicBool>,
    now: u64,
}

impl Matcher<'_> {
    fn run(
        &mut self,
        game: &GameQuery,
        previous: Option<&GameMatchRecord>,
        options: MatchOptions<'_>,
        on_phase: &mut dyn FnMut(&str),
        on_update: &mut impl FnMut(&GameMatch),
    ) -> Result<GameMatch> {
        let record = self.match_record(game, previous, options, on_phase)?;
        let summary = summary_for_game(&record, game);
        on_update(&summary);
        Ok(summary)
    }

    fn match_record(
        &mut self,
        game: &GameQuery,
        previous: Option<&GameMatchRecord>,
        options: MatchOptions<'_>,
        on_phase: &mut dyn FnMut(&str),
    ) -> Result<GameMatchRecord> {
        let Self {
            store,
            rules,
            overrides,
            name_hints,
            cancel,
            now,
            ..
        } = *self;
        let ctx = &mut *self.ctx;
        let publishers = active_rules(rules, overrides, game.appid, SourceRole::Publisher);
        let fallback_rules =
            active_rules(rules, overrides, game.appid, SourceRole::FallbackIndexer);
        let publisher_ids: Vec<String> = publishers.iter().map(|r| r.id.clone()).collect();
        let hints = merged_hints(game, name_hints);
        let query = query_context(game, &hints, options.force_details, publisher_ids);
        let key = game_input_key(
            game,
            &hints,
            &subscriptions_snapshot(rules, overrides, game.appid),
        );
        let settings = store.load_settings()?;
        if source_rules_changed(rules, &overrides.added, &settings) {
            return Err(invalid("source_rule_changed"));
        }
        let mut indexes: BTreeMap<String, Option<SourceIndex>> = BTreeMap::new();
        for rule in &publishers {
            indexes.insert(
                rule.id.clone(),
                store
                    .load_index(&rule.id)?
                    .filter(|idx| index::compatible(idx, rule)),
            );
        }

        let previous = previous.map(|r| {
            current_record(r.clone(), rules, overrides, |rule| {
                indexes.get(&rule.id).and_then(Option::as_ref).cloned()
            })
        });
        let previous = previous.as_ref();

        let mut known: Vec<SourceCandidate> = previous
            .map(|r| {
                r.sources
                    .values()
                    .flat_map(|s| s.candidates.iter().cloned())
                    .collect()
            })
            .unwrap_or_default();
        if !fallback_rules.is_empty() {
            if let Some(fb) = previous
                .and_then(|r| r.fallback.as_ref())
                .filter(|f| f.status == FallbackMatchStatus::Matched)
            {
                known.extend(fb.candidates.iter().cloned());
            }
        }

        let target = options
            .only_source
            .map(|t| {
                publishers
                    .iter()
                    .find(|r| r.id == t)
                    .copied()
                    .ok_or_else(|| invalid("unknown_source"))
            })
            .transpose()?;
        let mut sources = BTreeMap::new();
        if let (Some(target), Some(prev)) = (target, previous.filter(|r| r.input_key == key)) {
            for rule in publishers.iter().filter(|r| r.id != target.id) {
                if let Some(s) = prev.sources.get(&rule.id) {
                    sources.insert(rule.id.clone(), s.clone());
                }
            }
        }

        let force_details =
            |rule: &SourceRule| options.force_details && target.is_none_or(|t| t.id == rule.id);
        on_phase("details");
        let match_source = |rule: &SourceRule,
                            sources: &mut BTreeMap<String, SourceMatchRecord>,
                            known: &mut Vec<SourceCandidate>,
                            ctx: &mut RequestContext| {
            if cancelled(cancel) {
                return Err(cancelled_error());
            }
            let prev_src = sources
                .get(&rule.id)
                .or_else(|| previous.and_then(|r| r.sources.get(&rule.id)));
            let source = match_publisher_source(
                store,
                rule,
                settings.script_sources.get(&rule.id).map(String::as_str),
                indexes.get(&rule.id).and_then(Option::as_ref),
                game,
                &query,
                prev_src,
                force_details(rule),
                ctx,
                cancel,
                now,
                known,
            )?;
            known.extend(source.candidates.iter().cloned());
            sources.insert(rule.id.clone(), source);
            Ok(())
        };
        if let Some(target) = target {
            match_source(target, &mut sources, &mut known, ctx)?;
        }
        if !has_publisher_match(&sources) {
            for rule in &publishers {
                if !sources.contains_key(&rule.id) {
                    match_source(rule, &mut sources, &mut known, ctx)?;
                }
            }
        }

        let discarded_attempt = || -> Result<Option<GameMatchRecord>> {
            if cancelled(cancel) {
                return Err(cancelled_error());
            }
            let Some((latest_rules, latest_overrides)) =
                changed_match_settings(store, &settings, &key, game, name_hints, rules)?
            else {
                return Ok(None);
            };
            Ok(Some(
                previous
                    .map(|r| {
                        current_record(r.clone(), &latest_rules, &latest_overrides, |rule| {
                            store.load_index(&rule.id).ok().flatten()
                        })
                    })
                    .unwrap_or_else(|| pending_record(game, key.clone(), now)),
            ))
        };

        let publisher_matched = has_publisher_match(&sources);
        on_phase("fallback");
        if !publisher_matched && !publishers.is_empty() && !fallback_rules.is_empty() {
            if let Some(record) = discarded_attempt()? {
                return Ok(record);
            }
        }
        let known_before_fallback = known.len();
        let fallback = decide_fallback(
            &query,
            previous,
            &known,
            &fallback_rules,
            &settings.script_sources,
            !publishers.is_empty(),
            publisher_matched,
            options.force_fallback,
            ctx,
            cancel,
            now,
        )?;

        if !publisher_matched {
            if let Some(fb) = fallback
                .as_ref()
                .filter(|f| f.status == FallbackMatchStatus::Matched)
            {
                known.extend(fb.candidates.iter().cloned());
                for rule in &publishers {
                    let idx = indexes.get(&rule.id).and_then(Option::as_ref);
                    if !idx.is_some_and(|idx| {
                        idx.entries.iter().any(|e| {
                            !e.is_complete()
                                && e.step_data.is_none()
                                && upstream_identity(&e.page, query.appid, &known).is_some()
                                && upstream_identity(
                                    &e.page,
                                    query.appid,
                                    &known[..known_before_fallback],
                                )
                                .is_none()
                        })
                    }) {
                        continue;
                    }
                    if let Some(record) = discarded_attempt()? {
                        return Ok(record);
                    }
                    match_source(rule, &mut sources, &mut known, ctx)?;
                }
            }
        }

        if let Some(record) = discarded_attempt()? {
            return Ok(record);
        }
        let source_count = sources.len();
        let record = GameMatchRecord {
            sources,
            fallback,
            ..pending_record(game, key, now)
        };
        let record = current_record(record, rules, overrides, |r| {
            store.load_index(&r.id).ok().flatten()
        });
        if cancelled(cancel) {
            return Err(cancelled_error());
        }
        if record.sources.len() == source_count {
            store.save_match(&record)?;
        }
        Ok(record)
    }
}

fn has_publisher_match(sources: &BTreeMap<String, SourceMatchRecord>) -> bool {
    sources
        .values()
        .any(|s| s.status == SourceMatchStatus::Matched)
}

fn source_rules_changed(
    rules: &[SourceRule],
    captured_added: &[SourceRule],
    settings: &SettingsFile,
) -> bool {
    rules
        .iter()
        .any(|r| r.script.is_some() && super::script::rule_changed(r, settings))
        || settings
            .added
            .iter()
            .any(|a| !rules.iter().any(|r| r.id == a.id))
        || captured_added
            .iter()
            .any(|a| !settings.added.iter().any(|c| c.id == a.id))
}

fn changed_match_settings(
    store: &SourceStore,
    captured: &SettingsFile,
    key: &str,
    game: &GameQuery,
    name_hints: &[String],
    rules: &[SourceRule],
) -> Result<Option<(Vec<SourceRule>, Overrides)>> {
    let settings = store.load_settings()?;
    if settings.revision == captured.revision {
        return Ok(None);
    }
    let parser_changed = source_rules_changed(rules, &captured.added, &settings);
    let mut effective_rules = merged_rules(rules, &settings.added);
    effective_rules.retain(|r| {
        !captured.added.iter().any(|a| a.id == r.id) || settings.added.iter().any(|a| a.id == r.id)
    });
    let overrides = Overrides {
        enabled: settings.enabled,
        added: settings.added,
        games: settings.games,
    };
    let hints = merged_hints(game, name_hints);
    let subs = subscriptions_snapshot(&effective_rules, &overrides, game.appid);
    Ok(
        (parser_changed || game_input_key(game, &hints, &subs) != key)
            .then_some((effective_rules, overrides)),
    )
}

fn pending_record(game: &GameQuery, key: String, now: u64) -> GameMatchRecord {
    GameMatchRecord {
        schema_version: GAME_MATCH_SCHEMA_VERSION,
        appid: game.appid,
        name: game.name.clone(),
        localized_name: game.localized_name.clone(),
        input_key: key,
        status: GameMatchStatus::Pending,
        sources: BTreeMap::new(),
        fallback: None,
        updated_at: now,
    }
}

fn record_reusable(
    store: &SourceStore,
    record: &GameMatchRecord,
    game: &GameQuery,
    name_hints: &[String],
    rules: &[SourceRule],
    overrides: &Overrides,
) -> Result<bool> {
    if current_record(record.clone(), rules, overrides, |r| {
        store.load_index(&r.id).ok().flatten()
    }) != *record
    {
        return Ok(false);
    }
    let publishers = active_rules(rules, overrides, game.appid, SourceRole::Publisher);
    let publisher_ids: Vec<String> = publishers.iter().map(|r| r.id.clone()).collect();
    let hints = merged_hints(game, name_hints);
    if record.input_key
        != game_input_key(
            game,
            &hints,
            &subscriptions_snapshot(rules, overrides, game.appid),
        )
    {
        return Ok(false);
    }
    let active: BTreeSet<&str> = publisher_ids.iter().map(String::as_str).collect();
    let stored: BTreeSet<&str> = record.sources.keys().map(String::as_str).collect();
    if active != stored {
        return Ok(false);
    }
    for rule in &publishers {
        let rev = store
            .load_index(&rule.id)?
            .filter(|i| index::compatible(i, rule))
            .map_or(0, |i| i.revision);
        if record.sources.get(&rule.id).map_or(0, |s| s.index_revision) != rev {
            return Ok(false);
        }
    }
    let fallback_rules = active_rules(rules, overrides, game.appid, SourceRole::FallbackIndexer);
    let publisher_matched = has_publisher_match(&record.sources);
    Ok(match &record.fallback {
        None => false,
        Some(fb) => match fb.status {
            FallbackMatchStatus::Matched | FallbackMatchStatus::NoMatch => {
                let query = query_context(game, &hints, false, publisher_ids);
                !fallback_rules.is_empty()
                    && fb.query_key == fallback_query_key(&query, &fallback_rules)
            }
            FallbackMatchStatus::Disabled => fallback_rules.is_empty() && !publishers.is_empty(),
            FallbackMatchStatus::NotNeeded => publisher_matched,
            FallbackMatchStatus::NotQueried => publishers.is_empty(),
            FallbackMatchStatus::Incomplete | FallbackMatchStatus::Failed => false,
        },
    })
}

fn merged_rules(builtins: &[SourceRule], added: &[SourceRule]) -> Vec<SourceRule> {
    builtins
        .iter()
        .filter(|r| !added.iter().any(|a| a.id == r.id))
        .chain(added)
        .cloned()
        .map(|mut r| {
            super::builtin::bind(&mut r);
            r
        })
        .collect()
}

pub(crate) fn current_record(
    mut record: GameMatchRecord,
    rules: &[SourceRule],
    overrides: &Overrides,
    mut index: impl FnMut(&SourceRule) -> Option<SourceIndex>,
) -> GameMatchRecord {
    let mut stale = false;
    record.sources.retain(|source_id, source| {
        let rule = rules.iter().find(|r| r.id == *source_id);
        if !game_subscribed(overrides, record.appid, source_id)
            || rule.is_some_and(|r| !effective_enabled(r, overrides))
        {
            stale = true;
            return false;
        }
        let Some(rule) = rule.filter(|r| r.script.is_some()) else {
            let keep = source
                .candidates
                .iter()
                .all(|c| c.parser_fingerprint.is_none());
            stale |= !keep;
            return keep;
        };
        let idx = index(rule).filter(|i| index::compatible(i, rule));
        if rule.role == SourceRole::Publisher
            && source.status == SourceMatchStatus::NoIndex
            && source.index_revision == 0
            && source.candidates.is_empty()
        {
            return idx.is_none();
        }
        let parser_current = rule.role == SourceRole::Publisher
            && idx.as_ref().is_some_and(|i| {
                source
                    .candidates
                    .iter()
                    .all(|c| c.parser_fingerprint == i.parser_fingerprint)
            });
        stale |= !parser_current;
        parser_current && idx.is_some_and(|i| i.revision == source.index_revision)
    });
    if let Some(fb) = &record.fallback {
        stale |= fb.sources_fingerprint.as_deref()
            != Some(&fallback_sources_fingerprint(
                rules,
                overrides,
                record.appid,
            ));
    }
    if stale {
        record.fallback = None;
    }
    record.status = derive_game_status(&record);
    record
}

pub(crate) fn summary_from_record(record: &GameMatchRecord) -> GameMatch {
    let status = derive_game_status(record);
    let mut diagnostics: Vec<Diagnostic> = record
        .sources
        .values()
        .flat_map(|s| s.diagnostics.iter().cloned())
        .collect();
    if let Some(fb) = &record.fallback {
        diagnostics.extend(fb.diagnostics.iter().cloned());
    }
    GameMatch {
        appid: record.appid,
        instance_id: None,
        status,
        candidates: projected_candidates(record, status),
        diagnostics,
        source_revisions: record
            .sources
            .iter()
            .map(|(id, s)| (id.clone(), s.index_revision))
            .collect(),
    }
}

fn summary_for_game(record: &GameMatchRecord, game: &GameQuery) -> GameMatch {
    let mut summary = summary_from_record(record);
    summary.instance_id = game.instance_id.clone();
    summary
}

pub(crate) fn projected_candidates(
    record: &GameMatchRecord,
    status: GameMatchStatus,
) -> Vec<SourceCandidate> {
    match (status, record.fallback.as_ref()) {
        (GameMatchStatus::PublisherMatch, _) => record
            .sources
            .values()
            .filter(|s| s.status == SourceMatchStatus::Matched)
            .flat_map(|s| s.candidates.iter())
            .filter(|c| candidate_is_credible(c))
            .cloned()
            .collect(),
        (GameMatchStatus::FallbackMatch, Some(fb)) => fb
            .candidates
            .iter()
            .filter(|c| candidate_is_credible(c))
            .cloned()
            .collect(),
        (GameMatchStatus::NoMatch, _) => Vec::new(),
        _ => dedupe_candidates(
            record
                .sources
                .values()
                .flat_map(|s| s.candidates.iter().cloned())
                .collect(),
        ),
    }
}

fn dedupe_candidates(candidates: Vec<SourceCandidate>) -> Vec<SourceCandidate> {
    let mut seen = HashSet::new();
    candidates
        .into_iter()
        .filter(|c| seen.insert(c.candidate_id.clone()))
        .collect()
}

fn dedupe_games(games: &[GameQuery]) -> Vec<GameQuery> {
    let mut seen = HashSet::new();
    games
        .iter()
        .filter(|g| seen.insert(g.appid))
        .cloned()
        .collect()
}

fn emit(
    on_progress: &mut impl FnMut(MatchProgress),
    phase: &str,
    completed: usize,
    total: usize,
    running: bool,
) {
    on_progress(MatchProgress {
        phase: phase.to_string(),
        completed,
        total,
        running,
    });
}

fn finish_progress(on_progress: &mut impl FnMut(MatchProgress), completed: usize, total: usize) {
    for phase in ["index", "details", "fallback"] {
        emit(on_progress, phase, completed, total, false);
    }
}

fn effective_enabled(rule: &SourceRule, overrides: &Overrides) -> bool {
    overrides
        .enabled
        .get(&rule.id)
        .copied()
        .unwrap_or(rule.enabled)
}

fn game_subscribed(overrides: &Overrides, appid: u32, source_id: &str) -> bool {
    overrides
        .games
        .get(&appid.to_string())
        .and_then(|s| s.get(source_id))
        .copied()
        .unwrap_or(true)
}

fn active_rules<'a>(
    rules: &'a [SourceRule],
    overrides: &Overrides,
    appid: u32,
    role: SourceRole,
) -> Vec<&'a SourceRule> {
    let mut list: Vec<&SourceRule> = rules
        .iter()
        .filter(|r| {
            r.role == role
                && effective_enabled(r, overrides)
                && game_subscribed(overrides, appid, &r.id)
        })
        .collect();
    list.sort_by(|l, r| l.priority.cmp(&r.priority).then_with(|| l.id.cmp(&r.id)));
    list
}

fn subscriptions_snapshot(
    rules: &[SourceRule],
    overrides: &Overrides,
    appid: u32,
) -> BTreeMap<String, bool> {
    rules
        .iter()
        .map(|r| {
            (
                r.id.clone(),
                effective_enabled(r, overrides) && game_subscribed(overrides, appid, &r.id),
            )
        })
        .collect()
}

fn game_input_key(
    game: &GameQuery,
    hints: &[String],
    subscriptions: &BTreeMap<String, bool>,
) -> String {
    let key = input_key(
        &game.name,
        game.localized_name.as_deref(),
        hints,
        subscriptions,
    );
    if game.related_dlc.is_empty() {
        key
    } else {
        canonical::canonical_sha256(&(key, &game.related_dlc))
    }
}

fn merged_hints(game: &GameQuery, name_hints: &[String]) -> Vec<String> {
    let mut hints: Vec<String> = Vec::new();
    if let Some(localized) = &game.localized_name {
        push_hint(&mut hints, localized);
    }
    for hint in name_hints {
        push_hint(&mut hints, hint);
    }
    for name in game.related_dlc.iter().filter_map(|d| d.name.as_ref()) {
        if !hints.contains(name) {
            hints.push(name.clone());
        }
    }
    hints
}

fn push_hint(hints: &mut Vec<String>, value: &str) {
    if hints.len() >= 3 {
        return;
    }
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return;
    }
    let candidate: String = trimmed.chars().take(256).collect();
    if !hints.contains(&candidate) {
        hints.push(candidate);
    }
}

pub(super) fn query_context(
    game: &GameQuery,
    name_hints: &[String],
    force: bool,
    publisher_ids: Vec<String>,
) -> QueryContext {
    QueryContext {
        appid: game.appid,
        name: game.name.clone(),
        localized_name: game.localized_name.clone(),
        related_dlc: game.related_dlc.clone(),
        name_hints: name_hints.to_vec(),
        legacy_match: false,
        force,
        source_context: publisher_ids,
        parser_version: PARSER_VERSION,
        query_version: QUERY_VERSION,
        settings_revision: 0,
        generation: None,
    }
}

fn entry_relevant(
    entry: &SourceIndexEntry,
    query: &QueryContext,
    known: &[SourceCandidate],
) -> bool {
    entry
        .appid
        .is_some_and(|id| id == query.appid || query.related_dlc.iter().any(|d| d.appid == id))
        || upstream_identity(&entry.page, query.appid, known).is_some()
        || std::iter::once(&entry.title)
            .chain(entry.aliases.iter())
            .any(|t| lead_relevant(t, query, known))
}

fn upstream_identity<'a>(
    page: &str,
    appid: u32,
    known: &'a [SourceCandidate],
) -> Option<&'a SourceCandidate> {
    let page = canonical::canonical_page_url(page);
    known.iter().find(|c| {
        candidate_is_credible(c)
            && c.game_appid == Some(appid)
            && c.upstream_page
                .as_ref()
                .is_some_and(|u| canonical::canonical_page_url(u) == page)
    })
}

fn lead_relevant(title: &str, query: &QueryContext, known: &[SourceCandidate]) -> bool {
    if identity::title_relevant(title, query) || known.iter().any(|c| c.patch_title == title) {
        return true;
    }
    if identity::variant(title) != Variant::Dlc {
        return false;
    }
    let stem = validate::discovery_normal(&identity::base_title(title));
    std::iter::once(&query.name)
        .chain(query.name_hints.iter())
        .chain(known.iter().map(|c| &c.game_title))
        .any(|name| {
            stem == validate::discovery_normal(&identity::base_title(
                name.split(['：', ':']).next().unwrap_or(name),
            ))
        })
}

fn error_diagnostic(rule: &SourceRule, error: std::io::Error) -> Diagnostic {
    let e = crate::projection::DomainError::from(error);
    Diagnostic {
        source_id: Some(rule.id.clone()),
        code: e.code,
        detail: e.detail,
    }
}

fn cancelled(cancel: &AtomicBool) -> bool {
    cancel.load(Ordering::Relaxed) || crate::operation::check().is_err()
}

fn cancelled_error() -> std::io::Error {
    invalid("task_cancelled")
}
