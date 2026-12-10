//! In-memory merged rules, subscriptions and source read model.

use super::{
    index, invalid, matching, model::*, r#match::candidate_is_credible, store::SourceStore,
    validate, Clock, Result, SystemClock, GAME_MATCH_SCHEMA_VERSION, SOURCE_INDEX_SCHEMA_VERSION,
};
use std::collections::{BTreeMap, HashSet};

fn stored_rule<'a>(
    builtins: &'a [SourceRule],
    settings: &'a SettingsFile,
    source_id: &str,
) -> Option<&'a SourceRule> {
    settings
        .added
        .iter()
        .find(|r| r.id == source_id)
        .or_else(|| builtins.iter().find(|r| r.id == source_id))
}

pub struct SourceRegistry {
    store: SourceStore,
    builtins: Vec<SourceRule>,
    builtin_names: BTreeMap<String, String>,
    rules: Vec<SourceRule>,
    overrides: Overrides,
    names: BTreeMap<String, String>,
    intervals: BTreeMap<String, u64>,
    script_sources: BTreeMap<String, String>,
    revision: u64,
    status: BTreeMap<String, SourceStatus>,
    indexes: BTreeMap<String, SourceIndex>,
    matches: BTreeMap<u32, GameMatchRecord>,
    clock: Box<dyn Clock>,
    frozen_snapshot: bool,
}

impl SourceRegistry {
    pub fn load(store: SourceStore, builtins: Vec<super::builtin::BuiltinSource>) -> Result<Self> {
        Self::load_with_clock(store, builtins, Box::new(SystemClock))
    }

    pub fn load_with_clock(
        store: SourceStore,
        builtins: Vec<super::builtin::BuiltinSource>,
        clock: Box<dyn Clock>,
    ) -> Result<Self> {
        let mut builtin_names = BTreeMap::new();
        let mut builtin_rules = Vec::with_capacity(builtins.len());
        for entry in builtins {
            builtin_names.insert(entry.rule.id.clone(), entry.default_name);
            builtin_rules.push(entry.rule);
        }
        let mut registry = Self {
            store,
            builtins: builtin_rules,
            builtin_names,
            rules: Vec::new(),
            overrides: Overrides::default(),
            names: BTreeMap::new(),
            intervals: BTreeMap::new(),
            script_sources: BTreeMap::new(),
            revision: 0,
            status: BTreeMap::new(),
            indexes: BTreeMap::new(),
            matches: BTreeMap::new(),
            clock,
            frozen_snapshot: false,
        };
        registry.reload()?;
        Ok(registry)
    }

    pub(crate) fn preload_snapshot_games(&mut self, games: &[GameQuery]) -> Result<()> {
        let appids: HashSet<u32> = games.iter().map(|g| g.appid).collect();
        for appid in appids {
            let Some(record) = self.store.load_match(appid)? else {
                continue;
            };
            if record.schema_version != GAME_MATCH_SCHEMA_VERSION || record.appid != appid {
                return Err(invalid("invalid_source_match"));
            }
            self.matches.insert(appid, record);
        }
        for rule in &self.rules {
            let Some(idx) = self.store.load_index(&rule.id)? else {
                continue;
            };
            if idx.schema_version != SOURCE_INDEX_SCHEMA_VERSION || idx.source_id != rule.id {
                return Err(invalid("invalid_source_index"));
            }
            self.indexes.insert(rule.id.clone(), idx);
        }
        self.frozen_snapshot = true;
        Ok(())
    }

    pub fn store(&self) -> &SourceStore {
        &self.store
    }
    pub fn settings_revision(&self) -> u64 {
        self.revision
    }
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &[]
    }
    pub fn rules(&self) -> &[SourceRule] {
        &self.rules
    }
    pub fn overrides(&self) -> &Overrides {
        &self.overrides
    }
    pub fn now_unix(&self) -> u64 {
        self.clock.now_unix()
    }

    fn reload(&mut self) -> Result<()> {
        let settings = self.store.settings()?;
        self.revision = settings.revision;
        let mut overrides = Overrides {
            enabled: settings.enabled.clone(),
            added: settings.added.clone(),
            games: settings.games.clone(),
        };
        for rule in &mut overrides.added {
            super::builtin::bind(rule);
        }
        validate::validate_overrides(&overrides)?;

        let added_ids: HashSet<&str> = overrides.added.iter().map(|r| r.id.as_str()).collect();
        let mut rules: Vec<SourceRule> = self
            .builtins
            .iter()
            .filter(|r| !added_ids.contains(r.id.as_str()))
            .cloned()
            .collect();
        for rule in &mut rules {
            super::builtin::bind(rule);
        }
        rules.extend(overrides.added.iter().cloned());
        let mut seen = HashSet::new();
        for rule in &mut rules {
            if !seen.insert(rule.id.clone()) {
                return Err(invalid("invalid_source_overrides"));
            }
            if let Some(&enabled) = overrides.enabled.get(&rule.id) {
                rule.enabled = enabled;
            }
        }

        self.rules = rules;
        self.names = settings.names;
        self.intervals = settings.intervals;
        self.script_sources = settings.script_sources;
        for rule in &self.rules {
            if let Some(code) = super::builtin::code(&rule.adapter) {
                self.script_sources
                    .entry(rule.id.clone())
                    .or_insert_with(|| code.to_owned());
            }
        }
        self.overrides = overrides;
        self.status.clear();
        self.indexes.clear();
        self.matches.clear();
        for rule in &self.rules {
            if let Ok(Some(st)) = self.store.load_status(&rule.id) {
                self.status.insert(rule.id.clone(), st);
            }
        }
        Ok(())
    }

    fn index(&self, source_id: &str) -> Option<SourceIndex> {
        let rule = self.rules.iter().find(|r| r.id == source_id)?;
        if let Some(idx) = self.indexes.get(source_id) {
            return index::compatible(idx, rule).then(|| idx.clone());
        }
        if self.frozen_snapshot {
            return None;
        }
        self.store
            .load_index(source_id)
            .ok()
            .flatten()
            .filter(|idx| index::compatible(idx, rule))
    }

    fn match_record(&self, appid: u32) -> Option<GameMatchRecord> {
        if let Some(r) = self.matches.get(&appid) {
            return Some(self.current_record(r.clone()));
        }
        if self.frozen_snapshot {
            return None;
        }
        self.store
            .load_match(appid)
            .ok()
            .flatten()
            .filter(|r| r.schema_version == GAME_MATCH_SCHEMA_VERSION && r.appid == appid)
            .map(|r| self.current_record(r))
    }

    fn current_record(&self, record: GameMatchRecord) -> GameMatchRecord {
        matching::current_record(record, &self.rules, &self.overrides, |r| self.index(&r.id))
    }

    pub fn display_name(&self, source_id: &str) -> String {
        self.names
            .get(source_id)
            .or_else(|| self.builtin_names.get(source_id))
            .cloned()
            .or_else(|| {
                self.rules
                    .iter()
                    .find(|r| r.id == source_id)
                    .and_then(|r| r.page_hosts.first())
                    .cloned()
            })
            .unwrap_or_else(|| source_id.to_string())
    }

    pub fn list_snapshot(&self) -> SourceListSnapshot {
        use super::schedule::{automatic_updates, AutomaticSourceUpdates, AutomaticUpdateTrigger};
        let (sources, now) = (self.list_sources(), self.now_unix());
        SourceListSnapshot {
            settings_revision: self.revision,
            automatic_updates: AutomaticSourceUpdates {
                on_open: automatic_updates(&sources, now, AutomaticUpdateTrigger::OnOpen),
                periodic: automatic_updates(&sources, now, AutomaticUpdateTrigger::Periodic),
            },
            sources,
        }
    }

    pub fn list_sources(&self) -> Vec<SourceSummary> {
        self.rules
            .iter()
            .map(|rule| {
                let idx = self.index(&rule.id);
                let stored_st = self.status.get(&rule.id);
                let st = stored_st.filter(|s| {
                    rule.script.is_none()
                        || idx.is_some()
                        || matches!(
                            s.code.as_str(),
                            "source_browser_verification_required"
                                | "source_age_verification_required"
                        )
                });
                let code = st.map(|s| s.code.clone()).unwrap_or_else(|| {
                    if idx.is_some() {
                        "cached"
                    } else {
                        "not_refreshed"
                    }
                    .into()
                });
                let entry_count = idx
                    .as_ref()
                    .map(|i| i.entries.len() as u64)
                    .or_else(|| st.map(|s| s.entry_count))
                    .unwrap_or(0);
                let cached_at = idx
                    .as_ref()
                    .map(|i| i.updated_at)
                    .or_else(|| st.and_then(|s| s.cached_at));
                let checked_at = st
                    .map(|s| s.checked_at)
                    .or_else(|| idx.as_ref().map(|i| i.checked_at));
                let origin = self.source_origin(&rule.id).unwrap_or("added");
                let interval_hours = self.intervals.get(&rule.id).copied().unwrap_or(
                    if rule.role == SourceRole::Publisher && origin == "builtin" {
                        7 * 24
                    } else {
                        0
                    },
                );
                let next_due_at = super::schedule::next_due_at(
                    interval_hours,
                    stored_st.map_or(0, |s| s.checked_at),
                );
                SourceSummary {
                    rule: rule.clone(),
                    name: self.display_name(&rule.id),
                    origin: origin.into(),
                    status: code,
                    entry_count,
                    cached_at,
                    checked_at,
                    revision: idx.as_ref().map_or(0, |i| i.revision),
                    complete: idx.as_ref().is_some_and(|i| i.complete),
                    interval_hours,
                    next_due_at,
                }
            })
            .collect()
    }

    pub fn list_game_sources(&self, game: &GameQuery) -> Vec<GameSourceSummary> {
        let mut matched: HashSet<String> = HashSet::new();
        if let Some(record) = self.match_record(game.appid) {
            for (id, src) in &record.sources {
                if src.status == SourceMatchStatus::Matched {
                    matched.insert(id.clone());
                }
            }
            if let Some(fb) = record
                .fallback
                .as_ref()
                .filter(|f| f.status == FallbackMatchStatus::Matched)
            {
                for c in fb.candidates.iter().filter(|c| candidate_is_credible(c)) {
                    matched.insert(c.source_id.clone());
                }
            }
        }
        self.list_sources()
            .into_iter()
            .map(|source| {
                let subscribed = self.game_subscribed(game.appid, &source.rule.id);
                let matched = matched.contains(&source.rule.id);
                GameSourceSummary {
                    source,
                    subscribed,
                    matched,
                }
            })
            .collect()
    }

    pub fn matches(&self, game: &GameQuery, include_disabled: bool) -> Vec<SourceMatch> {
        if game.appid == 0 {
            return Vec::new();
        }
        match self.match_record(game.appid) {
            Some(record) => self.matches_from_record(game, &record, include_disabled),
            None => self.index_matches(game, include_disabled),
        }
    }

    fn matches_from_record(
        &self,
        game: &GameQuery,
        record: &GameMatchRecord,
        include_disabled: bool,
    ) -> Vec<SourceMatch> {
        record
            .sources
            .iter()
            .filter_map(|(id, src)| {
                let rule = self.rules.iter().find(|r| r.id == *id)?;
                if !include_disabled
                    && (!rule.enabled || !self.game_subscribed(game.appid, &rule.id))
                {
                    return None;
                }
                let cand = src
                    .candidates
                    .iter()
                    .find(|c| candidate_is_credible(c))
                    .or_else(|| src.candidates.first())?;
                source_match_from_candidate(rule, cand, game.appid)
            })
            .collect()
    }

    fn index_matches(&self, game: &GameQuery, include_disabled: bool) -> Vec<SourceMatch> {
        self.rules
            .iter()
            .filter(|r| {
                r.role == SourceRole::Publisher
                    && (include_disabled || (r.enabled && self.game_subscribed(game.appid, &r.id)))
            })
            .flat_map(|rule| {
                self.index(&rule.id).into_iter().flat_map(move |idx| {
                    matching::match_completed_entries(rule, &idx, game)
                        .into_iter()
                        .filter_map(move |c| source_match_from_candidate(rule, &c, game.appid))
                })
            })
            .collect()
    }

    pub fn index_candidates(&self, game: &GameQuery) -> Vec<SourceCandidate> {
        let mut result = Vec::new();
        for rule in self.rules.iter().filter(|r| {
            r.role == SourceRole::Publisher && r.enabled && self.game_subscribed(game.appid, &r.id)
        }) {
            if let Some(idx) = self.index(&rule.id) {
                for mut c in matching::match_completed_entries(rule, &idx, game) {
                    index::bind_candidate(rule, &mut c);
                    result.push(c);
                }
            }
        }
        result
    }

    pub fn dynamic_zip_candidates(&self, game: &GameQuery) -> Vec<SourceCandidate> {
        let mut candidates = self.cached_candidates(game);
        let mut seen: HashSet<String> = candidates.iter().map(|c| c.candidate_id.clone()).collect();
        for c in self.index_candidates(game) {
            if seen.insert(c.candidate_id.clone()) {
                candidates.push(c);
            }
        }
        candidates
    }

    pub fn game_subscribed(&self, appid: u32, source_id: &str) -> bool {
        self.overrides
            .games
            .get(&appid.to_string())
            .and_then(|c| c.get(source_id))
            .copied()
            .unwrap_or(true)
    }

    pub fn set_enabled(&mut self, source_id: &str, enabled: bool) -> Result<()> {
        if !self.rules.iter().any(|r| r.id == source_id) {
            return Err(invalid("unknown_source"));
        }
        self.store.update_settings(|s| {
            s.enabled.insert(source_id.into(), enabled);
            Ok(())
        })?;
        self.reload()
    }

    pub fn set_name(&mut self, source_id: &str, name: &str) -> Result<String> {
        if !self.rules.iter().any(|r| r.id == source_id) {
            return Err(invalid("unknown_source"));
        }
        let name = name.trim();
        if name.is_empty() {
            return Err(invalid("invalid_source_name"));
        }
        self.store.set_name(source_id, name)?;
        self.reload()?;
        Ok(name.to_string())
    }

    pub fn import_script_source(
        &mut self,
        source_id: Option<&str>,
        api_version: u32,
        code: &str,
    ) -> Result<ImportedScriptSource> {
        if source_id.is_some_and(|id| !validate::valid_source_id(id)) {
            return Err(invalid("invalid_source_id"));
        }
        let parsed = super::script::parse_script(
            source_id.unwrap_or("import"),
            api_version,
            code.as_bytes(),
        )?;
        let (base_rule, default_name) = validate::build_rule_from_meta(
            source_id.unwrap_or("custom").into(),
            "lua".into(),
            true,
            &parsed.meta,
            parsed.role,
            parsed.descriptor,
        )?;
        let (mut final_rule, mut final_name) = (base_rule.clone(), default_name.clone());
        let revision = self.store.update_settings(|settings| {
            let resolved_id = match source_id {
                None => {
                    let ids: HashSet<String> = self
                        .builtins
                        .iter()
                        .chain(&settings.added)
                        .map(|r| r.id.clone())
                        .collect();
                    validate::generate_source_id(&base_rule.page_hosts[0], &ids)
                }
                Some(id) => {
                    let Some(existing) = settings.added.iter().find(|r| r.id == id).cloned() else {
                        return Err(invalid(if self.builtins.iter().any(|b| b.id == id) {
                            "source_builtin_readonly"
                        } else {
                            "unknown_source"
                        }));
                    };
                    final_rule.enabled = settings
                        .enabled
                        .get(id)
                        .copied()
                        .unwrap_or(existing.enabled);
                    id.to_string()
                }
            };
            final_rule.id = resolved_id.clone();
            settings.added.retain(|e| e.id != resolved_id);
            settings.added.push(final_rule.clone());
            settings
                .script_sources
                .insert(resolved_id.clone(), code.into());
            if source_id.is_none() || !settings.names.contains_key(&resolved_id) {
                settings
                    .names
                    .insert(resolved_id.clone(), default_name.clone());
            }
            final_name = settings
                .names
                .get(&resolved_id)
                .cloned()
                .unwrap_or_else(|| default_name.clone());
            Ok(settings.revision)
        })?;
        self.reload()?;
        Ok(ImportedScriptSource {
            rule: final_rule,
            name: final_name,
            settings_revision: revision,
        })
    }

    pub fn remove_source(&mut self, source_id: &str) -> Result<u64> {
        let builtin = self.builtins.iter().any(|r| r.id == source_id);
        let revision = self.store.update_settings(|s| {
            let Some(pos) = s.added.iter().position(|r| r.id == source_id) else {
                return Err(invalid(if builtin {
                    "source_builtin_readonly"
                } else {
                    "unknown_source"
                }));
            };
            s.added.remove(pos);
            s.clear_source_overrides(source_id);
            Ok(s.revision)
        })?;
        self.reload()?;
        Ok(revision)
    }

    pub fn get_script_source(&self, source_id: &str) -> Result<ScriptSourceDocument> {
        let rule = self
            .rules
            .iter()
            .find(|r| r.id == source_id)
            .ok_or_else(|| invalid("unknown_source"))?;
        super::script::document(
            rule,
            &self.display_name(source_id),
            self.script_sources.get(source_id).map(String::as_str),
        )
    }

    pub fn set_game_source(&mut self, appid: u32, source_id: &str, subscribed: bool) -> Result<()> {
        if appid == 0 {
            return Err(invalid("invalid_appid"));
        }
        if !self.rules.iter().any(|r| r.id == source_id) {
            return Err(invalid("unknown_source"));
        }
        self.store.update_settings(|s| {
            s.games
                .entry(appid.to_string())
                .or_default()
                .insert(source_id.into(), subscribed);
            Ok(())
        })?;
        self.reload()
    }

    pub fn set_update_interval(&mut self, source_id: &str, interval_hours: u64) -> Result<()> {
        self.store.update_settings(|s| {
            let rule = stored_rule(&self.builtins, s, source_id)
                .ok_or_else(|| invalid("unknown_source"))?;
            if rule.role == SourceRole::FallbackIndexer {
                return Err(invalid("source_not_indexable"));
            }
            s.intervals.insert(source_id.into(), interval_hours);
            Ok(())
        })?;
        self.reload()
    }

    pub fn cached_candidates(&self, game: &GameQuery) -> Vec<SourceCandidate> {
        let Some(record) = self.match_record(game.appid) else {
            return Vec::new();
        };
        let candidates = if record.status == GameMatchStatus::PublisherMatch {
            record
                .sources
                .values()
                .filter(|s| s.status == SourceMatchStatus::Matched)
                .flat_map(|s| s.candidates.iter().cloned())
                .collect()
        } else {
            matching::projected_candidates(&record, record.status)
        };
        let mut seen = HashSet::new();
        candidates
            .into_iter()
            .filter(|c| {
                self.rules.iter().any(|r| {
                    r.id == c.source_id && r.enabled && self.game_subscribed(game.appid, &r.id)
                })
            })
            .filter(|c| seen.insert(c.candidate_id.clone()))
            .collect()
    }

    pub fn cached_discovery(&self, game: &GameQuery) -> GameDiscovery {
        let Some(record) = self.match_record(game.appid) else {
            return GameDiscovery::pending();
        };
        let s = matching::summary_from_record(&record);
        GameDiscovery {
            status: match_status_name(s.status).into(),
            candidates: s.candidates,
            diagnostics: s.diagnostics,
            source_revisions: Some(s.source_revisions),
        }
    }

    pub fn source_origin(&self, source_id: &str) -> Option<&'static str> {
        if self.overrides.added.iter().any(|r| r.id == source_id) {
            Some("added")
        } else if self.builtins.iter().any(|r| r.id == source_id) {
            Some("builtin")
        } else {
            None
        }
    }

    pub fn validate_query(game: &GameQuery, name_hints: &[String]) -> Result<()> {
        if game.appid == 0 || game.name.trim().is_empty() || game.name.len() > 1024 {
            return Err(invalid("invalid_discovery_game"));
        }
        if name_hints.len() > 3
            || name_hints
                .iter()
                .any(|h| h.trim().is_empty() || h.len() > 256)
        {
            return Err(invalid("invalid_discovery_query"));
        }
        Ok(())
    }
}

fn match_status_name(status: GameMatchStatus) -> &'static str {
    match status {
        GameMatchStatus::Pending => "pending",
        GameMatchStatus::PublisherMatch => "publisher_match",
        GameMatchStatus::FallbackMatch => "fallback_match",
        GameMatchStatus::NoMatch => "no_match",
        GameMatchStatus::Incomplete => "incomplete",
        GameMatchStatus::Failed => "failed",
    }
}

fn source_match_from_candidate(
    rule: &SourceRule,
    c: &SourceCandidate,
    appid: u32,
) -> Option<SourceMatch> {
    let url = c
        .mirrors
        .iter()
        .find(|m| matches!(m.format.as_str(), "zip" | "exe"))
        .map(|m| m.url.clone())?;
    Some(SourceMatch {
        title: c.patch_title.clone(),
        aliases: c.aliases.clone(),
        url,
        source_page: c.source_page.clone(),
        language: c.languages.first().cloned().unwrap_or_default(),
        date: c.published_at.clone(),
        appid: c.game_appid,
        source_id: rule.id.clone(),
        release_id: if rule.id == "patchmoe" {
            format!("patchmoe-{appid}")
        } else {
            format!("source-{}-{appid}", rule.id)
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::{builtin::BuiltinSource, store::SourceStore, FakeClock};
    use std::path::Path;

    fn builtins() -> Vec<BuiltinSource> {
        crate::sources::builtin::default_builtins()
    }
    fn registry_at(dir: &Path) -> SourceRegistry {
        SourceRegistry::load_with_clock(
            SourceStore::open(dir).unwrap(),
            builtins(),
            Box::new(FakeClock::new(1_700_000_000)),
        )
        .unwrap()
    }
    const CUSTOM_LUA: &str = r#"return { meta = { name = "Custom", pages = {"https://example.com/"}, page_hosts = {"example.com"}, download_hosts = {"download.example.com"} }, collect_index = function() return {entries = {}, complete = true} end }"#;

    fn game(appid: u32) -> GameQuery {
        GameQuery {
            appid,
            name: "Game".into(),
            localized_name: None,
            related_dlc: vec![],
            instance_id: None,
        }
    }
    fn entry(title: &str, url: &str, appid: Option<u32>) -> SourceIndexEntry {
        SourceIndexEntry {
            title: title.into(),
            aliases: vec![],
            page: "https://www.patch.moe/".into(),
            appid,
            current_step: 1,
            total_steps: 1,
            step_data: None,
            details: vec![SourceDetail {
                title: title.into(),
                page: "https://www.patch.moe/".into(),
                steam_ids: appid.into_iter().collect(),
                mirrors: vec![Mirror {
                    url: url.into(),
                    label: None,
                    format: "zip".into(),
                }],
                languages: vec!["zh-CN".into()],
                reported_format: Some("zip".into()),
                ..Default::default()
            }],
        }
    }
    fn index(entries: Vec<SourceIndexEntry>) -> SourceIndex {
        SourceIndex {
            parser_fingerprint: super::super::index::parser_fingerprint(
                &super::super::test_fixtures::default_rule("patchmoe"),
            ),
            schema_version: SOURCE_INDEX_SCHEMA_VERSION,
            source_id: "patchmoe".into(),
            revision: 3,
            complete: true,
            checked_at: 1_000,
            updated_at: 1_000,
            etag: None,
            modified: None,
            entries,
            pending: vec![],
        }
    }
    fn candidate(source_id: &str, appid: u32) -> SourceCandidate {
        let rule = super::super::test_fixtures::default_rule(source_id);
        let detail = entry("Game", "https://download.patch.moe/g.zip", Some(appid))
            .details
            .remove(0);
        let q = matching::query_context(&game(appid), &[], false, vec![]);
        super::super::identity::build_candidates_from_detail_with_options(
            &rule,
            &detail,
            &[appid],
            &q,
            Some(super::super::identity::iso8601_utc(1_000)),
            CacheStatus::Cached,
        )
        .into_iter()
        .next()
        .unwrap()
    }
    fn save_match(
        reg: &SourceRegistry,
        appid: u32,
        sources: &[(&str, SourceMatchStatus, Vec<SourceCandidate>)],
        fallback: Option<FallbackMatchStatus>,
        status: GameMatchStatus,
    ) {
        let record = GameMatchRecord {
            schema_version: GAME_MATCH_SCHEMA_VERSION,
            appid,
            name: "Game".into(),
            localized_name: None,
            input_key: "key".into(),
            status,
            updated_at: 1_000,
            sources: sources
                .iter()
                .map(|(id, st, c)| {
                    (
                        (*id).into(),
                        SourceMatchRecord {
                            index_revision: 3,
                            status: *st,
                            candidates: c.clone(),
                            detail_pages: vec![],
                            checked_at: 1_000,
                            diagnostics: vec![],
                        },
                    )
                })
                .collect(),
            fallback: fallback.map(|st| FallbackMatchRecord {
                sources_fingerprint: Some(super::super::matching::fallback_sources_fingerprint(
                    reg.rules(),
                    reg.overrides(),
                    appid,
                )),
                query_key: "query".into(),
                status: st,
                candidates: if st == FallbackMatchStatus::Matched {
                    vec![candidate("hgamer", appid)]
                } else {
                    vec![]
                },
                checked_at: 1_000,
                diagnostics: vec![],
            }),
        };
        super::super::test_fixtures::save_match(reg, record).unwrap();
    }

    #[test]
    fn display_names_settings_and_snapshot_isolation() {
        let temp = tempfile::tempdir().unwrap();
        let mut reg = registry_at(temp.path());
        assert_eq!(
            (reg.list_sources()[0].name.as_str(), reg.settings_revision()),
            ("Shiravune", 1)
        );
        let imported = reg.import_script_source(None, 1, CUSTOM_LUA).unwrap();
        assert_eq!(
            (imported.rule.id.as_str(), imported.name.as_str()),
            ("example-com", "Custom")
        );
        reg.set_enabled("patchmoe", false).unwrap();
        reg.set_game_source(42, "patchmoe", false).unwrap();
        reg.set_update_interval("patchmoe", 24).unwrap();
        assert_eq!(
            reg.set_update_interval("hgamer", 24)
                .unwrap_err()
                .to_string(),
            "source_not_indexable"
        );
        let rules = reg.rules().to_vec();
        let names = [
            ("patchmoe", "我的发行商".repeat(80)),
            ("example-com", "自定义来源".into()),
            ("hgamer", "补查来源".into()),
        ];
        for (id, n) in &names {
            assert_eq!(reg.set_name(id, &format!("  {n}  ")).unwrap(), *n);
        }
        assert_eq!(reg.rules(), rules);
        let rev = reg.settings_revision();
        drop(reg);

        let mut updated = builtins();
        updated[0].rule.pages = vec!["https://www.patch.moe/updated".into()];
        let reg = SourceRegistry::load(SourceStore::open(temp.path()).unwrap(), updated).unwrap();
        assert_eq!(
            (reg.settings_revision(), reg.rules()[0].pages.as_slice()),
            (rev, &["https://www.patch.moe/updated".to_string()][..])
        );
        for (id, n) in &names {
            assert_eq!(
                &reg.list_game_sources(&game(42))
                    .into_iter()
                    .find(|s| &s.source.rule.id == id)
                    .unwrap()
                    .source
                    .name,
                n
            );
        }
        assert!(!reg.game_subscribed(42, "patchmoe"));
        let pm = reg
            .list_sources()
            .into_iter()
            .find(|s| s.rule.id == "patchmoe")
            .unwrap();
        assert!(!pm.rule.enabled && pm.interval_hours == 24);

        // Invalid names don't write settings; old settings without `names` still load
        let t2 = tempfile::tempdir().unwrap();
        let mut r2 = registry_at(t2.path());
        let before = std::fs::read(r2.store().paths().settings()).unwrap();
        assert_eq!(
            r2.set_name("missing", "N").unwrap_err().to_string(),
            "unknown_source"
        );
        assert_eq!(
            r2.set_name("patchmoe", " \t\n ").unwrap_err().to_string(),
            "invalid_source_name"
        );
        assert_eq!(
            std::fs::read(r2.store().paths().settings()).unwrap(),
            before
        );
        let mut old: serde_json::Value = serde_json::from_slice(&before).unwrap();
        old.as_object_mut().unwrap().remove("names");
        std::fs::write(
            r2.store().paths().settings(),
            serde_json::to_vec(&old).unwrap(),
        )
        .unwrap();
        drop(r2);
        assert_eq!(registry_at(t2.path()).list_sources()[0].name, "Shiravune");

        // Snapshot isolation across concurrent instances
        let t3 = tempfile::tempdir().unwrap();
        let (r_before, mut r_writer) = (registry_at(t3.path()), registry_at(t3.path()));
        r_writer.set_name("patchmoe", "新名称").unwrap();
        r_writer.set_update_interval("patchmoe", 24).unwrap();
        let (p_snap, c_snap) = (r_before.list_snapshot(), r_writer.list_snapshot());
        assert!(c_snap.settings_revision > p_snap.settings_revision);
        let pf = p_snap
            .sources
            .iter()
            .find(|s| s.rule.id == "patchmoe")
            .unwrap();
        let cf = c_snap
            .sources
            .iter()
            .find(|s| s.rule.id == "patchmoe")
            .unwrap();
        assert_eq!(
            (
                pf.name.as_str(),
                pf.interval_hours,
                cf.name.as_str(),
                cf.interval_hours
            ),
            ("Shiravune", 168, "新名称", 24)
        );
    }

    #[test]
    fn schedules_index_status_and_retry_due() {
        let temp = tempfile::tempdir().unwrap();
        let mut reg = registry_at(temp.path());
        for s in reg.list_sources() {
            assert_eq!(
                (s.interval_hours, s.next_due_at),
                (
                    if s.rule.role == SourceRole::Publisher {
                        168
                    } else {
                        0
                    },
                    None
                )
            );
        }
        reg.set_update_interval("patchmoe", 6).unwrap();
        reg.set_update_interval("kagura-cn", 24).unwrap();
        reg.import_script_source(None, 1, CUSTOM_LUA).unwrap();
        for id in ["patchmoe", "kagura-en"] {
            reg.store()
                .save_status(
                    id,
                    &SourceStatus {
                        checked_at: 1_000,
                        cached_at: None,
                        entry_count: 0,
                        code: "source_refresh_failed".into(),
                    },
                )
                .unwrap();
        }
        drop(reg);
        let reg = registry_at(temp.path());
        let list = reg.list_sources();
        let by_id = |id: &str| list.iter().find(|s| s.rule.id == id).unwrap();
        assert_eq!(
            (
                by_id("patchmoe").status.as_str(),
                by_id("patchmoe").checked_at,
                by_id("patchmoe").next_due_at
            ),
            ("not_refreshed", None, Some(1_000 + 6 * 3_600))
        );
        assert_eq!(by_id("kagura-en").next_due_at, Some(1_000 + 168 * 3_600));
        assert_eq!(
            (
                by_id("kagura-cn").interval_hours,
                by_id("hgamer").interval_hours,
                by_id("example-com").interval_hours
            ),
            (24, 0, 0)
        );

        reg.store()
            .save_status(
                "patchmoe",
                &SourceStatus {
                    checked_at: 1_000,
                    cached_at: Some(1_000),
                    entry_count: 1,
                    code: "cached".into(),
                },
            )
            .unwrap();
        reg.store()
            .save_index(&index(vec![entry(
                "Game",
                "https://download.patch.moe/g.zip",
                Some(42),
            )]))
            .unwrap();
        let list2 = registry_at(temp.path()).list_sources();
        let pm = list2.iter().find(|s| s.rule.id == "patchmoe").unwrap();
        let kc = list2.iter().find(|s| s.rule.id == "kagura-cn").unwrap();
        assert_eq!(
            (
                pm.revision,
                pm.complete,
                pm.entry_count,
                pm.cached_at,
                pm.status.as_str()
            ),
            (3, true, 1, Some(1_000), "cached")
        );
        assert_eq!(
            (kc.revision, kc.complete, kc.status.as_str()),
            (0, false, "not_refreshed")
        );
    }

    #[test]
    fn matches_index_candidates_persisted_discovery_and_corrupt_schema() {
        let temp = tempfile::tempdir().unwrap();
        let mut reg = registry_at(temp.path());
        reg.store()
            .save_index(&index(vec![
                entry("Game", "https://download.patch.moe/g.zip", Some(42)),
                SourceIndexEntry {
                    title: "Cat".into(),
                    aliases: vec![],
                    page: "https://www.patch.moe/cat/".into(),
                    appid: None,
                    current_step: 1,
                    total_steps: 2,
                    step_data: Some(serde_json::json!({"kind": "category"})),
                    details: vec![],
                },
            ]))
            .unwrap();
        let ms = reg.matches(&game(42), false);
        assert_eq!(
            (
                ms.len(),
                ms[0].source_id.as_str(),
                ms[0].release_id.as_str(),
                ms[0].url.as_str(),
                ms[0].language.as_str()
            ),
            (
                1,
                "patchmoe",
                "patchmoe-42",
                "https://download.patch.moe/g.zip",
                "zh-CN"
            )
        );
        let ic = reg.index_candidates(&game(42));
        assert_eq!(
            (ic.len(), ic[0].mirrors[0].url.as_str(), ic[0].game_appid),
            (1, "https://download.patch.moe/g.zip", Some(42))
        );
        let other = GameQuery {
            name: "Other".into(),
            ..game(43)
        };
        assert!(reg.matches(&other, false).is_empty() && reg.index_candidates(&other).is_empty());

        save_match(
            &reg,
            42,
            &[(
                "kagura-cn",
                SourceMatchStatus::Matched,
                vec![candidate("kagura-cn", 42)],
            )],
            Some(FallbackMatchStatus::Matched),
            GameMatchStatus::PublisherMatch,
        );
        let gs = reg.list_game_sources(&game(42));
        let matched = |id: &str| gs.iter().find(|s| s.source.rule.id == id).unwrap().matched;
        assert!(matched("kagura-cn") && matched("hgamer") && !matched("patchmoe"));
        let disc = reg.cached_discovery(&game(42));
        assert_eq!(
            (
                disc.status.as_str(),
                disc.candidates.len(),
                reg.cached_candidates(&game(42))[0].source_id.as_str()
            ),
            ("publisher_match", 1, "kagura-cn")
        );
        save_match(
            &reg,
            43,
            &[],
            Some(FallbackMatchStatus::Matched),
            GameMatchStatus::FallbackMatch,
        );
        assert_eq!(reg.cached_discovery(&game(43)).status, "fallback_match");

        reg.store()
            .save_match(&GameMatchRecord {
                schema_version: 99,
                appid: 42,
                name: "Game".into(),
                localized_name: None,
                input_key: String::new(),
                status: GameMatchStatus::Pending,
                sources: BTreeMap::new(),
                fallback: None,
                updated_at: 0,
            })
            .unwrap();
        assert_eq!(
            reg.preload_snapshot_games(&[game(42)])
                .unwrap_err()
                .to_string(),
            "invalid_source_match"
        );
    }
}
