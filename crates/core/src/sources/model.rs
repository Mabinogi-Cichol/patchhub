//! Serde + JSON-schema types for shared source discovery.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn d_role() -> SourceRole {
    SourceRole::Publisher
}
fn d_priority() -> u16 {
    100
}
fn default_step() -> u32 {
    1
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS,
)]
#[serde(rename_all = "snake_case")]
pub enum SourceRole {
    Publisher,
    FallbackIndexer,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptMeta {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub pages: Vec<String>,
    #[serde(default)]
    pub page_hosts: Option<Vec<String>>,
    #[serde(default)]
    pub download_hosts: Vec<String>,
    #[serde(default)]
    pub priority: Option<i64>,
    #[serde(default)]
    pub official_title_match: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct ScriptDescriptor {
    pub api_version: u32,
    pub sha256: String,
}

/// Validated canonical rule; host-maintained identity without display name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct SourceRule {
    pub id: String,
    pub adapter: String,
    #[serde(default = "d_role")]
    pub role: SourceRole,
    #[serde(default)]
    pub official_title_match: bool,
    #[serde(default = "d_priority")]
    pub priority: u16,
    pub enabled: bool,
    pub pages: Vec<String>,
    pub page_hosts: Vec<String>,
    #[serde(default)]
    pub download_hosts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub script: Option<ScriptDescriptor>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct ScriptSourceDocument {
    pub source_id: String,
    pub name: String,
    pub rule: SourceRule,
    pub api_version: u32,
    pub code: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct ImportedScriptSource {
    pub rule: SourceRule,
    pub name: String,
    #[ts(type = "number")]
    pub settings_revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BuiltinSourceEntry {
    pub id: String,
    pub adapter: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RulesConfig {
    pub schema_version: u32,
    pub sources: Vec<BuiltinSourceEntry>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Overrides {
    #[serde(default)]
    pub enabled: BTreeMap<String, bool>,
    #[serde(default)]
    pub added: Vec<SourceRule>,
    #[serde(default)]
    pub games: BTreeMap<String, BTreeMap<String, bool>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SettingsFile {
    pub schema_version: u32,
    pub revision: u64,
    pub enabled: BTreeMap<String, bool>,
    pub added: Vec<SourceRule>,
    pub games: BTreeMap<String, BTreeMap<String, bool>>,
    #[serde(default)]
    pub intervals: BTreeMap<String, u64>,
    #[serde(default)]
    pub names: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub script_sources: BTreeMap<String, String>,
}

impl SettingsFile {
    pub(crate) fn clear_source_overrides(&mut self, source_id: &str) {
        self.script_sources.remove(source_id);
        self.enabled.remove(source_id);
        self.names.remove(source_id);
        self.intervals.remove(source_id);
    }

    pub(crate) fn retire_table_sources(&mut self) {
        let mut retired = Vec::new();
        self.added.retain(|r| {
            if matches!(r.adapter.as_str(), "table_html" | "table") {
                retired.push(r.id.clone());
                false
            } else {
                true
            }
        });
        for id in retired {
            self.clear_source_overrides(&id);
        }
    }
}

/// Output-only summary; injected with a flattened [`SourceRule`].
#[derive(Debug, Clone, Serialize, schemars::JsonSchema, ts_rs::TS, serde::Deserialize)]
pub struct SourceSummary {
    #[serde(flatten)]
    pub rule: SourceRule,
    pub name: String,
    /// `"builtin"` (compiled default) or `"added"` (user rule, including one that
    /// shadows a builtin id).
    pub origin: String,
    pub status: String,
    pub entry_count: u64,
    pub cached_at: Option<u64>,
    pub checked_at: Option<u64>,
    /// Current published index revision (0 when no index snapshot exists).
    #[ts(type = "number")]
    pub revision: u64,
    /// Whether the current published index snapshot covers the whole source.
    pub complete: bool,
    /// Configured automatic update interval in hours (`0` = off).
    #[ts(type = "number")]
    pub interval_hours: u64,
    /// Next scheduled attempt derived from `checked_at + interval_hours * 3600`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub next_due_at: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct SourceListSnapshot {
    pub settings_revision: u64,
    pub sources: Vec<SourceSummary>,
    pub automatic_updates: super::schedule::AutomaticSourceUpdates,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema, ts_rs::TS, serde::Deserialize)]
pub struct GameSourceSummary {
    #[serde(flatten)]
    pub source: SourceSummary,
    pub subscribed: bool,
    pub matched: bool,
}

/// Aggregated discovery state for one game (matches TS `GameDiscovery`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct GameDiscovery {
    pub status: String,
    pub candidates: Vec<SourceCandidate>,
    pub diagnostics: Vec<Diagnostic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub source_revisions: Option<BTreeMap<String, u64>>,
}
impl GameDiscovery {
    pub(crate) fn pending() -> Self {
        Self {
            status: "pending".into(),
            candidates: Vec::new(),
            diagnostics: Vec::new(),
            source_revisions: None,
        }
    }
}

/// Output of `matches()`: the matched source entry plus its rule/ release ids
/// (field names mirror the Python `{**selected, source_id, release_id}` dict).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct SourceMatch {
    pub title: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub url: String,
    pub source_page: String,
    pub language: String,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub appid: Option<u32>,
    pub source_id: String,
    pub release_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceEntry {
    pub title: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub url: String,
    pub source_page: String,
    pub language: String,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub appid: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceCache {
    pub entries: Vec<SourceEntry>,
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub modified: Option<String>,
    #[serde(default)]
    pub cached_at: Option<u64>,
    #[serde(default)]
    pub checked_at: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct SourceStatus {
    pub checked_at: u64,
    #[serde(default)]
    pub cached_at: Option<u64>,
    #[serde(default)]
    pub entry_count: u64,
    pub code: String,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS,
)]
#[serde(rename_all = "snake_case")]
pub enum Variant {
    Base,
    Dlc,
    Demo,
    Unknown,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS,
)]
#[serde(rename_all = "snake_case")]
pub enum MatchBasis {
    Appid,
    VerifiedAlias,
    OfficialTitle,
    Title,
    None,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS,
)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    DiscoverOnly,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS,
)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactFormat {
    Zip,
    Exe,
    Web,
    Unknown,
    Mixed,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS,
)]
#[serde(rename_all = "snake_case")]
pub enum CacheStatus {
    Fresh,
    Cached,
    Stale,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct Mirror {
    pub url: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub format: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct IdentityEvidence {
    pub kind: String,
    #[serde(default)]
    pub appid: Option<u32>,
    #[serde(default)]
    pub page: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    pub source_id: String,
    pub page: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct SourceCandidate {
    /// Host-bound script identity, also binds install selections.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub parser_fingerprint: Option<String>,
    /// `candidate-[0-9a-f]{24}`.
    pub candidate_id: String,
    pub source_id: String,
    /// `canonical_url(source_page)`.
    pub source_record_id: String,
    /// Always present, may be `null`.
    pub game_appid: Option<u32>,
    /// Always present, may be `null`.
    pub parent_appid: Option<u32>,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub game_title: String,
    pub patch_title: String,
    pub variant: Variant,
    /// Always present, may be `null`.
    pub requires_dlc: Option<Vec<u32>>,
    /// Always present, may be `null`.
    pub excludes_dlc: Option<Vec<u32>>,
    #[serde(default)]
    pub platforms: Vec<String>,
    /// `"adult_content"`.
    pub patch_kind: String,
    #[serde(default)]
    pub languages: Vec<String>,
    pub version_raw: Option<String>,
    #[serde(default)]
    pub version_evidence: Vec<String>,
    pub version_identity: String,
    pub published_at: Option<String>,
    pub patch_updated_at: Option<String>,
    pub source_page: String,
    pub upstream_page: Option<String>,
    #[serde(default)]
    pub mirrors: Vec<Mirror>,
    pub format_reported: ArtifactFormat,
    pub format_observed: ArtifactFormat,
    pub capability: Capability,
    #[serde(default)]
    pub identity_evidence: Vec<IdentityEvidence>,
    #[serde(default)]
    pub provenance: Vec<Provenance>,
    pub match_basis: MatchBasis,
    /// ISO8601 string.
    pub observed_at: String,
    pub cache_status: CacheStatus,
    #[serde(default)]
    pub warnings: Vec<String>,
    pub fingerprint: String,
    /// Only present after sources.py merges index records.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub related_index_pages: Vec<Provenance>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
#[ts(rename = "DiscoveryDiagnostic")]
pub struct Diagnostic {
    #[serde(default)]
    pub source_id: Option<String>,
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiscoverySuccess {
    pub status: String,
    pub candidates: Vec<SourceCandidate>,
    #[serde(default)]
    pub diagnostics: Vec<Diagnostic>,
    pub checked_at: u64,
    #[serde(default)]
    pub cached_at: Option<u64>,
    pub query_key: String,
    pub parser_version: u32,
    pub query_version: u32,
    #[serde(default)]
    pub encoding_version: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiscoveryAttempt {
    pub status: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<SourceCandidate>,
    #[serde(default)]
    pub diagnostics: Vec<Diagnostic>,
    pub checked_at: u64,
    #[serde(default)]
    pub cached_at: Option<u64>,
    pub query_key: String,
    pub parser_version: u32,
    pub query_version: u32,
    #[serde(default)]
    pub encoding_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<DiscoveryIndex>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queries: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query_cache: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiscoveryRecord {
    pub schema_version: u32,
    pub source_id: String,
    pub appid: u32,
    #[serde(default)]
    pub success: Option<DiscoverySuccess>,
    #[serde(default)]
    pub attempt: Option<DiscoveryAttempt>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndexRecord {
    pub title: String,
    pub page: String,
    pub kind: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiscoveryIndex {
    pub parser_version: u32,
    #[serde(default)]
    pub encoding_version: u32,
    #[serde(default)]
    pub records: Vec<IndexRecord>,
    #[serde(default)]
    pub pending: Vec<String>,
    #[serde(default)]
    pub checked_at: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiscoveryIndexRecord {
    pub schema_version: u32,
    pub checked_at: u64,
    pub index: DiscoveryIndex,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GameQuery {
    pub appid: u32,
    pub name: String,
    #[serde(default)]
    pub localized_name: Option<String>,
    #[serde(default)]
    pub instance_id: Option<String>,
    #[serde(skip)]
    pub related_dlc: Vec<crate::steam::SteamDlc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QueryContext {
    pub appid: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub localized_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub related_dlc: Vec<crate::steam::SteamDlc>,
    #[serde(default)]
    pub name_hints: Vec<String>,
    pub legacy_match: bool,
    pub force: bool,
    #[serde(default)]
    pub source_context: Vec<String>,
    pub parser_version: u32,
    pub query_version: u32,
    pub settings_revision: u64,
    #[serde(default)]
    pub generation: Option<u64>,
}

/// Status of a persisted game match, derived by [`super::r#match::derive_game_status`].
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS,
)]
#[serde(rename_all = "snake_case")]
pub enum GameMatchStatus {
    Pending,
    PublisherMatch,
    FallbackMatch,
    NoMatch,
    Incomplete,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceMatchStatus {
    NoIndex,
    IndexIncomplete,
    Matched,
    NoCandidate,
    DetailIncomplete,
    DetailFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FallbackMatchStatus {
    NotQueried,
    Matched,
    NoMatch,
    Incomplete,
    Failed,
    Disabled,
    NotNeeded,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceDetail {
    pub title: String,
    pub page: String,
    #[serde(default)]
    pub steam_ids: Vec<u32>,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub mirrors: Vec<Mirror>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub single_download_group: bool,
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body_links: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream_page: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceIndexEntry {
    pub title: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub page: String,
    #[serde(default)]
    pub appid: Option<u32>,
    #[serde(default = "default_step")]
    pub current_step: u32,
    #[serde(default = "default_step")]
    pub total_steps: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_data: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<SourceDetail>,
}
impl SourceIndexEntry {
    pub fn is_complete(&self) -> bool {
        self.total_steps >= 1 && self.current_step >= self.total_steps
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceIndex {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parser_fingerprint: Option<String>,
    pub schema_version: u32,
    pub source_id: String,
    pub revision: u64,
    pub complete: bool,
    pub checked_at: u64,
    pub updated_at: u64,
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub modified: Option<String>,
    #[serde(default)]
    pub entries: Vec<SourceIndexEntry>,
    #[serde(default)]
    pub pending: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetailRecord {
    pub schema_version: u32,
    pub source_id: String,
    pub page: String,
    pub index_revision: u64,
    pub checked_at: u64,
    pub current_step: u32,
    pub total_steps: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_data: Option<serde_json::Value>,
    #[serde(default)]
    pub details: Vec<SourceDetail>,
    #[serde(default)]
    pub diagnostics: Vec<Diagnostic>,
}
impl DetailRecord {
    pub fn is_complete(&self) -> bool {
        self.total_steps >= 1 && self.current_step >= self.total_steps
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceMatchRecord {
    pub index_revision: u64,
    pub status: SourceMatchStatus,
    #[serde(default)]
    pub candidates: Vec<SourceCandidate>,
    #[serde(default)]
    pub detail_pages: Vec<String>,
    pub checked_at: u64,
    #[serde(default)]
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FallbackMatchRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sources_fingerprint: Option<String>,
    pub query_key: String,
    pub status: FallbackMatchStatus,
    #[serde(default)]
    pub candidates: Vec<SourceCandidate>,
    pub checked_at: u64,
    #[serde(default)]
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameMatchRecord {
    pub schema_version: u32,
    pub appid: u32,
    pub name: String,
    #[serde(default)]
    pub localized_name: Option<String>,
    pub input_key: String,
    pub status: GameMatchStatus,
    #[serde(default)]
    pub sources: BTreeMap<String, SourceMatchRecord>,
    #[serde(default)]
    pub fallback: Option<FallbackMatchRecord>,
    pub updated_at: u64,
}

/// Wire-ready game match result (protocol v5 `GameMatch`, p1-contract §9).
///
/// P3 produces this shape; the protocol envelope only references it from P4 on,
/// so adding the derives here does not change the generated v4 contracts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct GameMatch {
    pub appid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub instance_id: Option<String>,
    pub status: GameMatchStatus,
    pub candidates: Vec<SourceCandidate>,
    pub diagnostics: Vec<Diagnostic>,
    pub source_revisions: BTreeMap<String, u64>,
}
