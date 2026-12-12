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
use publisher::match_publisher_source;
pub(crate) use publisher::{match_completed_entries, CompiledSourceIndex};
use std::collections::{BTreeMap, HashSet};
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
    on_progress: impl FnMut(MatchProgress),
    on_update: impl FnMut(&GameMatch),
) -> Result<Vec<GameMatch>> {
    Matcher {
        store,
        rules,
        overrides,
        name_hints,
        ctx,
        cancel,
        now,
    }
    .batch(
        games,
        MatchMode::Batch(force_details),
        on_progress,
        on_update,
    )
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
    on_update: impl FnMut(&GameMatch),
) -> Result<GameMatch> {
    let mut results = Matcher {
        store,
        rules,
        overrides,
        name_hints,
        ctx,
        cancel,
        now,
    }
    .batch(
        std::slice::from_ref(game),
        MatchMode::Game,
        |_| {},
        on_update,
    )?;
    Ok(results.pop().unwrap())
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
    on_update: impl FnMut(&GameMatch),
) -> Result<Vec<GameMatch>> {
    if !rules
        .iter()
        .any(|r| r.id == source_id && r.role == SourceRole::Publisher)
    {
        return Err(invalid("unknown_source"));
    }
    Matcher {
        store,
        rules,
        overrides,
        name_hints,
        ctx,
        cancel,
        now,
    }
    .batch(games, MatchMode::Source(source_id), |_| {}, on_update)
}

pub fn game_match_summary(store: &SourceStore, appid: u32) -> GameMatch {
    let mut empty = GameMatch {
        appid,
        instance_id: None,
        status: GameMatchStatus::Pending,
        candidates: Vec::new(),
        diagnostics: Vec::new(),
        source_revisions: BTreeMap::new(),
    };
    let Ok(Some(record)) = store.load_match(appid) else {
        return empty;
    };
    let settings = match store.load_settings() {
        Ok(s) => s,
        Err(e) => {
            let e = crate::projection::DomainError::from(e);
            empty.status = GameMatchStatus::Failed;
            empty.diagnostics.push(Diagnostic {
                source_id: None,
                code: e.code,
                detail: e.detail,
            });
            return empty;
        }
    };
    let builtins: Vec<_> = super::builtin::default_builtins()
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
        store.load_index(&r.id).ok().flatten().map(Arc::new)
    }))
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
enum MatchMode<'a> {
    Batch(bool),
    Game,
    Source(&'a str),
}
impl MatchMode<'_> {
    fn force_details(self) -> bool {
        !matches!(self, Self::Batch(false))
    }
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

enum Prepared {
    Reused(GameMatch),
    Match(Option<GameMatchRecord>, Completed),
}
type Completed = BTreeMap<String, Vec<SourceCandidate>>;
type Stamp = Option<(std::time::SystemTime, u64)>;

fn stamp(path: &Path) -> Result<Stamp> {
    match std::fs::symlink_metadata(path) {
        Ok(m) => Ok(Some((m.modified()?, m.len()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

struct MatchBatchContext {
    settings: SettingsFile,
    settings_stamp: Stamp,
    indexes: BTreeMap<String, CompiledSourceIndex>,
    stamps: BTreeMap<String, Stamp>,
}

impl MatchBatchContext {
    fn load(m: &Matcher<'_>, games: &[&GameQuery]) -> Result<Self> {
        let settings_stamp = stamp(&m.store.paths().settings())?;
        let settings = m.store.load_settings()?;
        if source_rules_changed(m.rules, &m.overrides.added, &settings) {
            return Err(invalid("source_rule_changed"));
        }
        let mut indexes = BTreeMap::new();
        let mut stamps = BTreeMap::new();
        for rule in m.rules.iter().filter(|r| {
            r.role == SourceRole::Publisher
                && effective_enabled(r, m.overrides)
                && games
                    .iter()
                    .any(|g| game_subscribed(m.overrides, g.appid, &r.id))
        }) {
            if cancelled(m.cancel) {
                break;
            }
            stamps.insert(rule.id.clone(), stamp(&m.store.paths().index(&rule.id))?);
            if let Some(idx) = m
                .store
                .load_index(&rule.id)?
                .filter(|idx| index::compatible(idx, rule))
            {
                indexes.insert(rule.id.clone(), CompiledSourceIndex::new(idx, rule));
            }
        }
        Ok(Self {
            settings,
            settings_stamp,
            indexes,
            stamps,
        })
    }

    fn index(&self, rule: &SourceRule) -> Option<Arc<SourceIndex>> {
        self.indexes.get(&rule.id).map(|i| Arc::clone(&i.raw))
    }

    fn offline(
        &self,
        games: &[&GameQuery],
        matcher: &Matcher<'_>,
        force: bool,
    ) -> Result<Vec<Result<Prepared>>> {
        let Matcher {
            store,
            rules,
            overrides,
            cancel,
            name_hints,
            ..
        } = *matcher;
        let empty = games.len() > 1 && !cancelled(cancel) && store.matches_empty()?;
        let width = std::thread::available_parallelism().map_or(1, usize::from);
        let prepare = |game: &&GameQuery| {
            if cancelled(cancel) {
                return Err(cancelled_error());
            }
            let previous = if empty {
                None
            } else {
                store.load_match(game.appid)?
            };
            if let Some(r) = previous
                .as_ref()
                .filter(|r| !force && record_reusable(self, r, game, name_hints, rules, overrides))
            {
                return Ok(Prepared::Reused(summary_for_game(r, game)));
            }
            let mut completed = BTreeMap::new();
            for rule in rules {
                if cancelled(cancel) {
                    return Err(cancelled_error());
                }
                if let Some(idx) = self
                    .indexes
                    .get(&rule.id)
                    .filter(|_| game_subscribed(overrides, game.appid, &rule.id))
                {
                    let hits = match_completed_entries(rule, idx, game);
                    if !hits.is_empty() {
                        completed.insert(rule.id.clone(), hits);
                    }
                }
            }
            Ok(Prepared::Match(previous, completed))
        };
        if games.len() <= 1 || width == 1 {
            return Ok(games.iter().map(prepare).collect());
        }
        Ok(std::thread::scope(|scope| {
            let jobs: Vec<_> = games
                .chunks(games.len().div_ceil(width))
                .map(|chunk| scope.spawn(move || chunk.iter().map(prepare).collect::<Vec<_>>()))
                .collect();
            jobs.into_iter()
                .flat_map(|job| job.join().unwrap())
                .collect()
        }))
    }
}

impl Matcher<'_> {
    fn batch(
        &mut self,
        games: &[GameQuery],
        mode: MatchMode<'_>,
        mut progress: impl FnMut(MatchProgress),
        mut update: impl FnMut(&GameMatch),
    ) -> Result<Vec<GameMatch>> {
        crate::operation::with_cancel(Arc::clone(self.cancel), || {
            let games = dedupe_games(games);
            let batch = MatchBatchContext::load(self, &games)?;
            let total = games.len();
            let mut results = Vec::with_capacity(total);
            emit(&mut progress, "index", 0, total, true);
            // Workers never publish records or run scripts. Keep callbacks and writes in input order.
            let completed = batch.offline(&games, self, mode.force_details())?;
            for (i, (game, prepared)) in games.into_iter().zip(completed).enumerate() {
                if cancelled(self.cancel) {
                    finish_progress(&mut progress, i, total);
                    return Err(cancelled_error());
                }
                emit(&mut progress, "index", i, total, true);
                let record = match prepared? {
                    Prepared::Reused(summary) => summary,
                    Prepared::Match(previous, prepared) => {
                        let mut phase = |p: &str| emit(&mut progress, p, i, total, true);
                        let r = self
                            .match_record(&batch, prepared, game, previous, mode, &mut phase)
                            .inspect_err(|_| finish_progress(&mut progress, i, total))?;
                        let summary = summary_for_game(&r, game);
                        update(&summary);
                        summary
                    }
                };
                results.push(record);
                for p in ["index", "details", "fallback"] {
                    emit(&mut progress, p, i + 1, total, true);
                }
            }
            finish_progress(&mut progress, total, total);
            Ok(results)
        })
    }

    fn match_record(
        &mut self,
        batch: &MatchBatchContext,
        mut prepared: Completed,
        game: &GameQuery,
        previous: Option<GameMatchRecord>,
        mode: MatchMode<'_>,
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
        let query = query_context(game, &hints, mode.force_details(), publisher_ids);
        let key = game_input_key(
            game,
            &hints,
            &subscriptions_snapshot(rules, overrides, game.appid),
        );
        let settings = &batch.settings;
        let indexes = &batch.indexes;
        let previous =
            previous.map(|r| current_record(r, rules, overrides, |rule| batch.index(rule)));
        let previous = previous.as_ref();

        let mut known = Vec::new();
        if let Some(prev) = previous {
            known.extend(
                prev.sources
                    .values()
                    .flat_map(|s| s.candidates.iter().cloned()),
            );
            if let Some(fb) = prev.fallback.as_ref().filter(|fb| {
                !fallback_rules.is_empty() && fb.status == FallbackMatchStatus::Matched
            }) {
                known.extend(fb.candidates.iter().cloned());
            }
        }

        let target = match mode {
            MatchMode::Source(id) => Some(
                publishers
                    .iter()
                    .copied()
                    .find(|r| r.id == id)
                    .ok_or_else(|| invalid("unknown_source"))?,
            ),
            _ => None,
        };
        let mut sources = BTreeMap::new();
        if let (Some(target), Some(prev)) = (target, previous.filter(|r| r.input_key == key)) {
            for rule in publishers.iter().filter(|r| r.id != target.id) {
                if let Some(s) = prev.sources.get(&rule.id) {
                    sources.insert(rule.id.clone(), s.clone());
                }
            }
        }

        let force_details =
            |rule: &SourceRule| mode.force_details() && target.is_none_or(|t| t.id == rule.id);
        on_phase("details");
        let mut match_source = |rule: &SourceRule,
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
                indexes.get(&rule.id),
                if sources.contains_key(&rule.id) {
                    match_completed_entries(rule, &indexes[&rule.id], game)
                } else {
                    prepared.remove(&rule.id).unwrap_or_default()
                },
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
                changed_match_settings(store, batch, &key, game, name_hints, rules)?
            else {
                return Ok(None);
            };
            Ok(Some(
                previous
                    .map(|r| {
                        current_record(r.clone(), &latest_rules, &latest_overrides, |rule| {
                            store.load_index(&rule.id).ok().flatten().map(Arc::new)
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
            matches!(mode, MatchMode::Game),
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
                    let idx = indexes.get(&rule.id);
                    if !idx.is_some_and(|idx| {
                        idx.upstream(&known, query.appid).any(|e| {
                            e.step_data.is_none()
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
            if stamp(&store.paths().index(&r.id)).ok().as_ref() == batch.stamps.get(&r.id) {
                batch.index(r)
            } else {
                store.load_index(&r.id).ok().flatten().map(Arc::new)
            }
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

pub(super) fn has_publisher_match(sources: &BTreeMap<String, SourceMatchRecord>) -> bool {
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
    batch: &MatchBatchContext,
    key: &str,
    game: &GameQuery,
    name_hints: &[String],
    rules: &[SourceRule],
) -> Result<Option<(Vec<SourceRule>, Overrides)>> {
    if stamp(&store.paths().settings())? == batch.settings_stamp {
        return Ok(None);
    }
    let captured = &batch.settings;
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

pub(super) fn pending_record(game: &GameQuery, key: String, now: u64) -> GameMatchRecord {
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
    batch: &MatchBatchContext,
    record: &GameMatchRecord,
    game: &GameQuery,
    name_hints: &[String],
    rules: &[SourceRule],
    overrides: &Overrides,
) -> bool {
    if current_record(record.clone(), rules, overrides, |r| batch.index(r)) != *record {
        return false;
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
        return false;
    }
    if publishers.len() != record.sources.len()
        || publishers.iter().any(|rule| {
            let rev = batch.index(rule).map_or(0, |idx| idx.revision);
            record
                .sources
                .get(&rule.id)
                .is_none_or(|s| s.index_revision != rev)
        })
    {
        return false;
    }
    let fallback_rules = active_rules(rules, overrides, game.appid, SourceRole::FallbackIndexer);
    let publisher_matched = has_publisher_match(&record.sources);
    match &record.fallback {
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
    }
}

pub(super) fn merged_rules(builtins: &[SourceRule], added: &[SourceRule]) -> Vec<SourceRule> {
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
    mut index: impl FnMut(&SourceRule) -> Option<Arc<SourceIndex>>,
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

fn dedupe_games(games: &[GameQuery]) -> Vec<&GameQuery> {
    let mut seen = HashSet::new();
    games.iter().filter(|g| seen.insert(g.appid)).collect()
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

pub(super) fn game_subscribed(overrides: &Overrides, appid: u32, source_id: &str) -> bool {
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
    let mut hints = Vec::new();
    for value in game.localized_name.iter().chain(name_hints) {
        let hint: String = value.trim().chars().take(256).collect();
        if !hint.is_empty() && !hints.contains(&hint) {
            hints.push(hint);
        }
        if hints.len() == 3 {
            break;
        }
    }
    for name in game.related_dlc.iter().filter_map(|d| d.name.as_ref()) {
        if !hints.contains(name) {
            hints.push(name.clone());
        }
    }
    hints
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
