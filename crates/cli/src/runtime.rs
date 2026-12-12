use base64::Engine;
#[cfg(test)]
use patchhub_core::catalog::Platform;
use patchhub_core::projection::DomainError;
use patchhub_core::{clock, install, installer, projection, sources, steam};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::Arc;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Mutex, OnceLock},
    time::SystemTime,
};

#[cfg(test)]
use patchhub_protocol::*;
use patchhub_protocol::{HostInputs, RequestParams};

#[cfg(test)]
fn test_host(roots: Vec<PathBuf>, state_dir: Option<PathBuf>) -> HostInputs {
    HostInputs {
        roots,
        state_dir,
        platform: host_platform(),
    }
}
/// Formal methods are owned by the protocol crate.
pub const METHODS: &[&str] = &patchhub_protocol::METHODS;
pub const SOURCE_METHODS: &[&str] = &patchhub_protocol::SOURCE_METHODS;

/// Per-task cursor that renders `operation::Progress` into the flat v4
/// `install_progress` event (p1-host-contract §2.2). The cursor owns the
/// per-task `sequence`, which starts at 0 and increments strictly per event.
pub struct ProgressCursor {
    pub protocol_version: u32,
    pub request_id: String,
    pub instance_id: Option<String>,
    pub selection_id: Option<String>,
    pub sequence: u64,
}

impl ProgressCursor {
    pub fn new(
        protocol_version: u32,
        request_id: String,
        instance_id: Option<String>,
        selection_id: Option<String>,
    ) -> Self {
        Self {
            protocol_version,
            request_id,
            instance_id,
            selection_id,
            sequence: 0,
        }
    }

    /// Renders one event and advances the monotonic sequence. Internal apply
    /// substates fold into the host-visible `applying` stage + diagnostic
    /// `substage` (p1-host-contract §2.1).
    pub fn event(&mut self, progress: &patchhub_core::operation::Progress) -> Value {
        let (stage, substage) = match progress.stage.as_str() {
            // Archive telemetry can precede an explicit extraction stage.
            // The public protocol never exposes the internal empty default.
            "" => ("connecting", None),
            "backing_up" | "writing" | "committing" => ("applying", Some(progress.stage.as_str())),
            other => (other, None),
        };
        let event = json!({
            "event": "install_progress",
            "protocol_version": self.protocol_version,
            "request_id": self.request_id,
            "sequence": self.sequence,
            "instance_id": self.instance_id,
            "selection_id": self.selection_id,
            "stage": stage,
            "substage": substage,
            "bytes_done": progress.bytes_done,
            "total_bytes": progress.total_bytes,
            "files_done": progress.files_done,
            "total_files": progress.total_files,
            "current_file": &progress.current_file,
            "archive_bytes": progress.archive_bytes,
        });
        self.sequence += 1;
        event
    }
}

/// `get_capabilities` v5 payload (p1-host-contract §3.1, p1-contract §9.2):
/// installer and source sub-objects merged with the full 24-method whitelist.
fn capabilities() -> Value {
    let blocker = installer::host_identity_blocker();
    let link = json!({"available": blocker.is_none(), "blockers": blocker.into_iter().map(|code| json!({"code": code})).collect::<Vec<_>>()});
    json!({
        "protocol_version": patchhub_protocol::PROTOCOL_VERSION,
        "installer": {
            "schema_version": 1,
            "selection_version": 1,
            "content_version": 1,
            "adapter_version": 1,
            "policy_schema_version": 1,
            "report_schema_version": 1,
            "formats": { "zip": "supported", "exe": "supported" },
            "strategies": ["publisher_zip", "publisher_exe"],
            "links": {"zip": link, "exe": link},
        },
        "sources": {
            "index_schema_version": 1,
            "detail_schema_version": 1,
            "match_schema_version": 1,
            "schedule_schema_version": 1,
            "adapter_version": 1,
            "parser_version": sources::PARSER_VERSION,
            "encoding_version": sources::SOURCES_ENCODING_VERSION,
            "script_api_version": sources::script::SCRIPT_API_VERSION,
            "methods": SOURCE_METHODS,
        },
        "methods": METHODS,
        "contracts": patchhub_protocol::ContractVersions::default(),
    })
}

/// Preserve exact machine codes. Only established diagnostic prefixes are split;
/// free-form OS/database text remains detail and can never become a wire code.
fn err(error: impl std::fmt::Display) -> DomainError {
    DomainError::from_operation(error)
}
fn value(data: impl Serialize) -> Result<Value, DomainError> {
    serde_json::to_value(data).map_err(err)
}

#[cfg(test)]
mod script_error_tests {
    #[test]
    fn script_error_codes_keep_the_complete_lua_detail() {
        for code in [
            "invalid_source_meta",
            "script_source_syntax_error",
            "script_source_runtime_error",
            "script_source_contract_error",
            "script_source_digest_mismatch",
            "unsupported_script_api_version",
        ] {
            let detail = format!(
                "source=custom, entry=resolve_detail: source/custom.lua:7: {}",
                "中文".repeat(1200)
            );
            let domain = super::err(format!("{code}: {detail}"));
            assert_eq!(domain.code, code);
            assert!(domain.detail.unwrap().contains(&detail));
        }
        let init_limit = super::err("script_source_init_limit_exceeded");
        assert_eq!(init_limit.code, "script_source_init_limit_exceeded");
        assert!(init_limit.detail.is_none());
    }
}
#[cfg(test)]
fn host_platform() -> Platform {
    if cfg!(windows) {
        Platform::Windows
    } else {
        Platform::Steamos
    }
}
fn state(host: &HostInputs) -> Result<PathBuf, DomainError> {
    host.state_dir
        .as_ref()
        .map(|p| std::path::absolute(p).map_err(err))
        .unwrap_or_else(|| Err(DomainError::code("state_dir_required")))
}

fn state_safe(path: &Path) -> Result<(), DomainError> {
    for component in path.ancestors() {
        if component.as_os_str().is_empty() {
            continue;
        }
        match fs::symlink_metadata(component) {
            Ok(meta) => {
                #[cfg(windows)]
                let linked = {
                    use std::os::windows::fs::MetadataExt;
                    meta.file_attributes() & 0x400 != 0
                };
                #[cfg(not(windows))]
                let linked = meta.file_type().is_symlink();
                if linked {
                    return Err(DomainError::code("linked_state_path"));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(err(e)),
        }
    }
    Ok(())
}

fn canonical_future(path: &Path) -> Result<PathBuf, DomainError> {
    let absolute = std::path::absolute(path).map_err(err)?;
    let mut base = absolute.as_path();
    let mut suffix = Vec::new();
    while !base.exists() {
        suffix.push(
            base.file_name()
                .ok_or_else(|| DomainError::code("invalid_state_path"))?
                .to_owned(),
        );
        base = base
            .parent()
            .ok_or_else(|| DomainError::code("invalid_state_path"))?;
    }
    let mut result = fs::canonicalize(base).map_err(err)?;
    for part in suffix.into_iter().rev() {
        result.push(part);
    }
    Ok(result)
}

fn validate_state_boundary(
    state: &Path,
    installs: &[steam::GameInstall],
) -> Result<(), DomainError> {
    state_safe(state)?;
    let state = canonical_future(state)?;
    for game in installs {
        let game = canonical_future(&game.install_path)?;
        if state.starts_with(&game) || game.starts_with(&state) {
            return Err(DomainError::code("state_overlaps_game"));
        }
    }
    Ok(())
}

pub fn execute(params: &RequestParams, request_id: &str) -> Result<Value, DomainError> {
    let cancel = Arc::new(AtomicBool::new(false));
    execute_controlled(params, request_id, &cancel)
}

/// Executes one method with the task control channel available to
/// `install_patch` (p1-zip-orchestration §3.10/§4.1).
pub fn execute_controlled(
    params: &RequestParams,
    request_id: &str,
    cancel: &Arc<AtomicBool>,
) -> Result<Value, DomainError> {
    use installer::{backup::BackupService, cache::CacheService, service::ValidatedHostContext};
    use RequestParams::*;
    let host = params.host();
    let validated_host = || ValidatedHostContext::new(&state(host)?, &host.roots, host.platform);
    if matches!(
        params,
        InstallPatch(_) | Recover(_) | DiscardPlan(_) | CleanupCache(_) | CleanupBackups(_)
    ) {
        if let Some(code) = installer::host_identity_blocker() {
            return Err(DomainError::code(code));
        }
    }
    match params {
        GetCapabilities(_) => return Ok(capabilities()),
        SteamLibraryArtwork(p) => {
            let posters: std::collections::BTreeMap<_, _> = patchhub_core::steam_artwork::library_posters(&host.roots, &p.appids)
                .into_iter().map(|(appid, poster)| (appid.to_string(), json!({"mime": poster.mime, "base64": base64::engine::general_purpose::STANDARD.encode(poster.bytes)}))).collect();
            return Ok(json!({"posters": posters}));
        }
        GetScriptSourcePrompt(_) => {
            return Ok(json!({"prompt": sources::script::AI_SOURCE_PROMPT}))
        }
        ListSources(_) => return cached_list_sources(host),
        SourceUpdateTargets(params) => {
            let handle = open_sources_ro(host)?;
            return value(patchhub_protocol::SourceUpdateTargetsResult {
                source_ids: sources::update_targets::source_update_targets(
                    handle.registry().rules(),
                    &params.active_source_ids,
                ),
            });
        }
        BackupStatus(_) => return value(BackupService::new(&validated_host()?).inspect()?),
        CleanupBackups(_) => return value(BackupService::new(&validated_host()?).cleanup()?),
        CacheStatus(_) => return value(CacheService::new(&validated_host()?).inspect()?),
        CleanupCache(_) => return value(CacheService::new(&validated_host()?).cleanup()?),
        GameCacheStatus(_) => return value(sources::store::inspect_game_cache(&state(host)?)),
        CleanupGameCache(_) => {
            let s = state(host)?;
            invalidate_list_sources_cache(&s);
            return value(sources::store::cleanup_game_cache(&s).map_err(err)?);
        }
        UpdateSource(_) | MatchGames(_) | RematchGame(_) => {
            if let Ok(s) = state(host) {
                invalidate_list_sources_cache(&s);
            }
            let res = execute_streaming_with_browser(params, cancel, None, &mut |_| {});
            if let Ok(s) = state(host) {
                invalidate_list_sources_cache(&s);
            }
            return res;
        }
        _ => (),
    }
    let roots = scan_roots(host);
    let report = steam::scan(&roots);
    if let Some(state) = &host.state_dir {
        validate_state_boundary(state, &report.installs)?;
    }
    match params {
        ListTransactions(_) => {
            let state = state(host)?;
            state_safe(&state)?;
            let paths = installer::InstallerPaths::new(&state);
            value(
                install::list_transactions_at(paths.root())
                    .map_err(err)?
                    .into_iter()
                    .map(install::TransactionRecord::from)
                    .collect::<Vec<_>>(),
            )
        }
        Recover(_) | DiscardPlan(_) => {
            let state = state(host)?;
            state_safe(&state)?;
            let host =
                installer::service::ValidatedHostContext::new(&state, &roots, host.platform)?;
            if let DiscardPlan(p) = params {
                let id = installer::service::PlanId::new(&p.plan_id)?;
                value(installer::service::discard_plan(&host, &id)?)
            } else {
                value(installer::service::recover(&host)?)
            }
        }
        InstallPatch(p) => install_patch(p, request_id, cancel),
        Scan(_) | ProjectInstances(_) | Preview(_) => {
            let platform = host.platform;
            let projection_now = clock::now().map_err(err)?;
            let state = projection::ProjectionState::load_ro(
                host.state_dir.as_deref(),
                &report,
                projection_now,
            )?;
            let blocker = installer::host_identity_blocker();
            let link = projection::LinkCapability {
                available: blocker.is_none(),
                blockers: blocker.map(DomainError::code).into_iter().collect(),
            };
            let capabilities = projection::HostCapabilities {
                zip: link.clone(),
                exe: link,
            };
            let inputs = projection::ProjectionInputs {
                steam: &report,
                sources: state.sources.as_ref(),
                transactions: &state.transactions,
                roots: &roots,
                now: projection_now,
                platform,
                capabilities: &capabilities,
                cancel,
            };
            match params {
                ProjectInstances(p) => {
                    let instances = projection::project_batch(&inputs, &p.instance_ids)?;
                    Ok(
                        json!({"settings_revision": state.sources.as_ref().map(|snapshot| snapshot.settings_revision()), "instances": instances}),
                    )
                }
                Preview(p) => {
                    let id = p.selection_id.as_ref().expect("validated selection target");
                    if host.state_dir.is_none() {
                        return Err(DomainError::code("state_dir_required"));
                    }
                    let target = if id.starts_with("exe-selection-") {
                        projection::PreviewTarget::PublisherExeSelection(id.clone())
                    } else {
                        projection::PreviewTarget::PublisherZipSelection(id.clone())
                    };
                    value(projection::preview(
                        &inputs,
                        projection::PreviewRequest {
                            instance_id: p.instance_id.clone(),
                            target,
                        },
                    )?)
                }
                _ => value(projection::scan(inputs)?),
            }
        }
        _ => execute_source_method(params, &report),
    }
}

fn game_query(install: &steam::GameInstall) -> sources::GameQuery {
    sources::GameQuery {
        appid: install.appid,
        name: install.name.clone(),
        localized_name: install.localized_name.clone(),
        related_dlc: install.related_dlc.clone(),
        instance_id: Some(install.instance_id.clone()),
    }
}

fn install_for<'a>(
    report: &'a steam::ScanReport,
    instance_id: &str,
) -> Result<&'a steam::GameInstall, DomainError> {
    report
        .installs
        .iter()
        .find(|game| game.instance_id == instance_id)
        .ok_or_else(|| DomainError::code("instance_not_found"))
}

/// Builds a [`sources::GameQuery`] from `instance_id` (preferred) or `appid`.
///
/// For an `appid`-only request the trusted scan is consulted for the install
/// name; when the game is not installed the query carries only the AppID and
/// matching falls back to cache entries that carry it (P5 §1).
fn game_from_target(
    instance_id: Option<&str>,
    appid: Option<u32>,
    report: &steam::ScanReport,
) -> Result<sources::GameQuery, DomainError> {
    if let Some(instance_id) = instance_id {
        return Ok(game_query(install_for(report, instance_id)?));
    }
    if let Some(appid) = appid {
        if let Some(install) = report.installs.iter().find(|game| game.appid == appid) {
            return Ok(game_query(install));
        }
        return Ok(sources::GameQuery {
            appid,
            name: String::new(),
            localized_name: None,
            related_dlc: Vec::new(),
            instance_id: None,
        });
    }
    unreachable!("validated game target")
}

/// Resolves the AppID from `instance_id` (preferred) or the numeric `appid`.
fn resolve_appid(
    instance_id: Option<&str>,
    appid: Option<u32>,
    report: &steam::ScanReport,
) -> Result<u32, DomainError> {
    if let Some(instance_id) = instance_id {
        return Ok(install_for(report, instance_id)?.appid);
    }
    Ok(appid.expect("validated game target"))
}

fn open_sources(params: &HostInputs) -> Result<sources::Sources, DomainError> {
    let state = state(params)?;
    state_safe(&state)?;
    sources::Sources::open(&state).map_err(err)
}

fn open_sources_ro(params: &HostInputs) -> Result<sources::Sources, DomainError> {
    let state = state(params)?;
    state_safe(&state)?;
    sources::Sources::open_readonly(&state).map_err(err)
}

type SourcesDirStamp = (
    Option<(u64, Option<SystemTime>)>,
    Option<SystemTime>,
    Option<SystemTime>,
);

fn sources_dir_stamp(state_dir: &Path) -> SourcesDirStamp {
    let root = sources::store::StorePaths::new(state_dir)
        .root()
        .to_path_buf();
    let settings = fs::metadata(root.join("settings.json"))
        .ok()
        .map(|m| (m.len(), m.modified().ok()));
    let status = fs::metadata(root.join("status"))
        .ok()
        .and_then(|m| m.modified().ok());
    let indexes = fs::metadata(root.join("indexes"))
        .ok()
        .and_then(|m| m.modified().ok());
    (settings, status, indexes)
}

static LIST_SOURCES_CACHE: OnceLock<Mutex<HashMap<PathBuf, (SourcesDirStamp, Value)>>> =
    OnceLock::new();

fn invalidate_list_sources_cache(state_dir: &Path) {
    if let Some(cache) = LIST_SOURCES_CACHE.get() {
        if let Ok(mut guard) = cache.lock() {
            guard.remove(state_dir);
        }
    }
}

fn cached_list_sources(host: &HostInputs) -> Result<Value, DomainError> {
    let state_dir = state(host)?;
    let stamp = sources_dir_stamp(&state_dir);
    if stamp.0.is_some() {
        if let Some(hit) = LIST_SOURCES_CACHE
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .ok()
            .and_then(|c| {
                c.get(&state_dir)
                    .filter(|(s, _)| *s == stamp)
                    .map(|(_, v)| v.clone())
            })
        {
            return Ok(hit);
        }
    }
    let val = value(open_sources_ro(host)?.registry().list_snapshot())?;
    let fresh_stamp = sources_dir_stamp(&state_dir);
    if fresh_stamp.0.is_some() {
        if let Ok(mut c) = LIST_SOURCES_CACHE
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
        {
            if c.len() >= 16 {
                c.clear();
            }
            c.insert(state_dir, (fresh_stamp, val.clone()));
        }
    }
    Ok(val)
}

fn scan_roots(params: &HostInputs) -> Vec<PathBuf> {
    if params.roots.is_empty() {
        steam::discover_roots()
    } else {
        params.roots.clone()
    }
}

/// Builds a fresh HTTP context for source update/match tasks.
fn source_http_context() -> Result<sources::http::RequestContext, DomainError> {
    sources::http::RequestContext::new().map_err(err)
}

fn match_update_value(result: &sources::GameMatch, revision: u64) -> Value {
    json!({
        "event": "match_update",
        "instance_id": result.instance_id,
        "appid": result.appid,
        "status": result.status,
        "candidates": result.candidates,
        "diagnostics": result.diagnostics,
        "source_revisions": result.source_revisions,
        "settings_revision": revision,
    })
}

fn source_progress_value(
    source_id: &str,
    phase: &str,
    completed: usize,
    total: usize,
    running: bool,
    revision: u64,
) -> Value {
    json!({
        "event": "source_progress",
        "source_id": source_id,
        "phase": phase,
        "completed": completed,
        "total": total,
        "running": running,
        "settings_revision": revision,
    })
}

fn match_progress_value(
    phase: &str,
    completed: usize,
    total: usize,
    running: bool,
    revision: u64,
) -> Value {
    json!({
        "event": "match_progress",
        "phase": phase,
        "completed": completed,
        "total": total,
        "running": running,
        "settings_revision": revision,
    })
}

fn match_games_result(
    revision: u64,
    source_revisions: std::collections::BTreeMap<String, u64>,
    results: Vec<sources::GameMatch>,
) -> Result<Value, DomainError> {
    value(json!({
        "settings_revision": revision,
        "source_revisions": source_revisions,
        "results": results,
    }))
}

fn execute_source_method(
    params: &RequestParams,
    report: &steam::ScanReport,
) -> Result<Value, DomainError> {
    use RequestParams::*;
    let host = params.host();
    if let Ok(s) = state(host) {
        invalidate_list_sources_cache(&s);
    }
    match params {
        ListSources(_) => value(open_sources(host)?.registry().list_snapshot()),
        SourceUpdateTargets(params) => {
            let handle = open_sources(host)?;
            value(patchhub_protocol::SourceUpdateTargetsResult {
                source_ids: sources::update_targets::source_update_targets(
                    handle.registry().rules(),
                    &params.active_source_ids,
                ),
            })
        }
        ListGameSources(params) => {
            let game = game_from_target(params.instance_id.as_deref(), params.appid, report)?;
            value(open_sources(host)?.registry().list_game_sources(&game))
        }
        SetSourceName(params) => {
            let source_id = params.source_id.as_str();
            let name = params.name.as_str();
            let mut handle = open_sources(host)?;
            let name = handle
                .registry_mut()
                .set_name(source_id, name)
                .map_err(err)?;
            Ok(json!({
                "settings_revision": handle.settings_revision(),
                "source_id": source_id,
                "name": name,
            }))
        }
        SetSourceEnabled(params) => {
            let source_id = params.source_id.as_str();
            let enabled = params.enabled;
            let mut handle = open_sources(host)?;
            handle
                .registry_mut()
                .set_enabled(source_id, enabled)
                .map_err(err)?;
            Ok(json!({
                "settings_revision": handle.settings_revision(),
                "source_id": source_id,
                "enabled": enabled,
            }))
        }
        SetGameSource(params) => {
            let appid = resolve_appid(params.instance_id.as_deref(), params.appid, report)?;
            let source_id = params.source_id.as_str();
            let subscribed = params.subscribed;
            let mut handle = open_sources(host)?;
            handle
                .registry_mut()
                .set_game_source(appid, source_id, subscribed)
                .map_err(err)?;
            Ok(json!({
                "settings_revision": handle.settings_revision(),
                "source_id": source_id,
                "subscribed": subscribed,
            }))
        }
        GetScriptSource(params) => {
            let source_id = params.source_id.as_str();
            match sources::snapshot::SourceSnapshot::load(&state(host)?, &[], 0).map_err(err)? {
                Some(snapshot) => value(snapshot.get_script_source(source_id).map_err(err)?),
                None => value(sources::builtin::document(source_id).map_err(err)?),
            }
        }
        ImportScriptSource(params) => {
            let mut handle = open_sources(host)?;
            value(
                handle
                    .import_script_source(
                        params.source_id.as_deref(),
                        params.api_version,
                        &params.code,
                    )
                    .map_err(err)?,
            )
        }
        RemoveSource(params) => {
            let source_id = params.source_id.as_str();
            let mut handle = open_sources(host)?;
            handle
                .registry_mut()
                .remove_source(source_id)
                .map_err(err)?;
            Ok(json!({
                "settings_revision": handle.settings_revision(),
                "source_id": source_id,
            }))
        }
        SetSourceUpdateInterval(params) => {
            let source_id = params.source_id.as_str();
            let interval_hours = params.interval_hours;
            let mut handle = open_sources(host)?;
            handle
                .registry_mut()
                .set_update_interval(source_id, interval_hours)
                .map_err(err)?;
            Ok(json!({
                "settings_revision": handle.settings_revision(),
                "source_id": source_id,
                "interval_hours": interval_hours,
            }))
        }
        _ => unreachable!("non-source methods are dispatched above"),
    }
}

/// Streaming dispatch for `serve-task`: the source and match tasks emit their
/// typed events through `emit` and then return the single final result.
pub(crate) fn execute_streaming_with_browser(
    params: &RequestParams,
    cancel: &Arc<AtomicBool>,
    browser: Option<crate::BrowserReplies>,
    emit: &mut dyn FnMut(Value),
) -> Result<Value, DomainError> {
    match params {
        RequestParams::UpdateSource(p) => update_source_impl(p, &[], cancel, browser, emit),
        RequestParams::MatchGames(p) => match_games_impl(p, cancel, browser, emit),
        RequestParams::RematchGame(p) => rematch_game_impl(p, cancel, browser, emit),
        _ => unreachable!("only source tasks use streaming dispatch"),
    }
}

/// Installed games requested by `match_games`; an empty filter means every
/// installed game.
fn selected_games(
    instances: &[String],
    report: &steam::ScanReport,
) -> Result<Vec<sources::GameQuery>, DomainError> {
    if instances.is_empty() {
        return Ok(report
            .installs
            .iter()
            .filter(|game| game.availability == "installed")
            .map(game_query)
            .collect());
    }
    instances
        .iter()
        .map(|instance_id| install_for(report, instance_id).map(game_query))
        .collect()
}

fn validate_match_query(
    games: &[sources::GameQuery],
    name_hints: &[String],
) -> Result<(), DomainError> {
    for game in games {
        sources::registry::SourceRegistry::validate_query(game, name_hints).map_err(err)?;
    }
    Ok(())
}

pub(crate) fn update_source_impl(
    params: &patchhub_protocol::UpdateSourceParams,
    name_hints: &[String],
    cancel: &Arc<AtomicBool>,
    browser: Option<crate::BrowserReplies>,
    emit: &mut dyn FnMut(Value),
) -> Result<Value, DomainError> {
    use sources::update::SourceRefreshEvent;

    let state = state(&params.host)?;
    state_safe(&state)?;
    let source_id = params.source_id.as_str();
    let handle = sources::Sources::open(&state).map_err(err)?;
    let revision = handle.settings_revision();
    let mut ctx = source_http_context()?;

    if let Some(replies) = browser {
        let rule = handle
            .registry()
            .rules()
            .iter()
            .find(|rule| rule.id == source_id)
            .ok_or_else(|| DomainError::code("unknown_source"))?;
        ctx.set_browser_transport(Box::new(crate::TaskBrowser {
            replies: std::sync::Mutex::new(replies),
            hosts: rule.page_hosts.clone(),
        }));
    }

    let facts = sources::update::update_source_with_matches(
        &handle,
        source_id,
        params.force,
        name_hints,
        &mut ctx,
        cancel,
        || {
            Ok(steam::scan(&scan_roots(&params.host))
                .installs
                .iter()
                .filter(|game| game.availability == "installed")
                .map(game_query)
                .collect())
        },
        |event| {
            emit(match event {
                SourceRefreshEvent::Progress {
                    phase,
                    completed,
                    total,
                    running,
                } => source_progress_value(source_id, phase, completed, total, running, revision),
                SourceRefreshEvent::Published(outcome) => json!({
                    "event": "source_update",
                    "source_id": source_id,
                    "status": outcome.status,
                    "settings_revision": revision,
                }),
                SourceRefreshEvent::Match(result) => match_update_value(result, revision),
            });
        },
    )?;
    if let Some(error) = facts.rematch_error {
        return Err(error);
    }

    Ok(json!({
        "source_id": source_id,
        "settings_revision": facts.settings_revision,
        "status": facts.published.status,
        "revision": facts.published.revision,
        "complete": facts.published.complete,
        "affected_appids": facts.affected_appids,
    }))
}

fn match_state(host: &HostInputs) -> Result<(PathBuf, steam::ScanReport), DomainError> {
    let state = state(host)?;
    state_safe(&state)?;
    let report = steam::scan(&scan_roots(host));
    validate_state_boundary(&state, &report.installs)?;
    Ok((state, report))
}

fn match_http_context(
    rules: &[sources::SourceRule],
    browser: Option<crate::BrowserReplies>,
) -> Result<sources::http::RequestContext, DomainError> {
    let mut ctx = source_http_context()?;
    if let Some(replies) = browser {
        let hosts = rules
            .iter()
            .flat_map(|rule| rule.page_hosts.iter().cloned())
            .collect();
        ctx.set_browser_transport(Box::new(crate::TaskBrowser {
            replies: std::sync::Mutex::new(replies),
            hosts,
        }));
    }
    Ok(ctx)
}

fn match_games_impl(
    params: &patchhub_protocol::MatchGamesParams,
    cancel: &Arc<AtomicBool>,
    browser: Option<crate::BrowserReplies>,
    emit: &mut dyn FnMut(Value),
) -> Result<Value, DomainError> {
    let (state, report) = match_state(&params.host)?;
    let games = selected_games(&params.instances, &report)?;
    let handle = sources::Sources::open(&state).map_err(err)?;
    let rules = handle.registry().rules();
    let overrides = handle.registry().overrides();
    let revision = handle.settings_revision();
    let now = handle.registry().now_unix();
    let store = handle.store();
    validate_match_query(&games, &params.name_hints)?;
    let mut ctx = match_http_context(rules, browser)?;
    let total = games.len();
    emit(match_progress_value("inventory", 0, total, true, revision));
    let sink = std::cell::RefCell::new(emit);
    let results = sources::matching::match_games(
        store,
        rules,
        overrides,
        &games,
        &params.name_hints,
        params.force_details,
        &mut ctx,
        cancel,
        now,
        |progress| {
            let mut emit = sink.borrow_mut();
            emit(match_progress_value(
                &progress.phase,
                progress.completed,
                progress.total,
                progress.running,
                revision,
            ));
        },
        |result| {
            let mut emit = sink.borrow_mut();
            emit(match_update_value(result, revision));
        },
    )
    .map_err(err)?;
    match_games_result(
        revision,
        sources::matching::source_revisions(store, rules),
        results,
    )
}

fn rematch_game_impl(
    params: &patchhub_protocol::RematchGameParams,
    cancel: &Arc<AtomicBool>,
    browser: Option<crate::BrowserReplies>,
    emit: &mut dyn FnMut(Value),
) -> Result<Value, DomainError> {
    let (state, report) = match_state(&params.host)?;
    let game = game_from_target(params.instance_id.as_deref(), params.appid, &report)?;
    let handle = sources::Sources::open(&state).map_err(err)?;
    let rules = handle.registry().rules();
    let overrides = handle.registry().overrides();
    let revision = handle.settings_revision();
    let now = handle.registry().now_unix();
    let store = handle.store();
    validate_match_query(std::slice::from_ref(&game), &params.name_hints)?;
    let mut ctx = match_http_context(rules, browser)?;
    emit(match_progress_value("inventory", 0, 1, true, revision));
    let result = sources::matching::rematch_game(
        store,
        rules,
        overrides,
        &game,
        &params.name_hints,
        &mut ctx,
        cancel,
        now,
        |result| emit(match_update_value(result, revision)),
    )
    .map_err(err)?;
    emit(match_progress_value("inventory", 1, 1, false, revision));
    match_games_result(
        revision,
        sources::matching::source_revisions(store, rules),
        vec![result],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recover_and_plan_reject_game_state_before_writing() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("steamapps/common/Test");
        fs::create_dir_all(&game).unwrap();
        fs::write(temp.path().join("steamapps/appmanifest_42.acf"),
            "\"AppState\" { \"appid\" \"42\" \"name\" \"Test\" \"installdir\" \"Test\" \"StateFlags\" \"4\" }").unwrap();
        for method in [RequestParams::Recover, RequestParams::ListTransactions] {
            let result = execute(
                &method(HostParams {
                    host: test_host(vec![temp.path().into()], Some(game.clone())),
                }),
                "test",
            );
            assert_eq!(result.unwrap_err().code, "state_overlaps_game");
            assert_eq!(fs::read_dir(&game).unwrap().count(), 0);
        }
    }

    #[test]
    fn capabilities_accepts_more_than_32_roots() {
        let params = HostParams {
            host: test_host(
                (0..33).map(|n| PathBuf::from(n.to_string())).collect(),
                None,
            ),
        };
        assert!(execute(&RequestParams::GetCapabilities(params), "test").is_ok());
    }
}

/// Single-task install entry point (p1-host-contract §1.1 A; p1-zip-orchestration
/// §4.1). Validates selection/manual-input exclusivity and dispatches the source route.
struct HostLease<'a> {
    cancel: &'a AtomicBool,
}
impl installer::service::TaskLease for HostLease<'_> {
    fn cancelled(&self) -> bool {
        self.cancel.load(std::sync::atomic::Ordering::Acquire)
    }
    fn cancellation_cause(&self) -> Option<installer::outcome::CancellationCause> {
        self.cancelled()
            .then_some(installer::outcome::CancellationCause::UserCancelled)
    }
}
fn install_patch(
    params: &patchhub_protocol::InstallPatchParams,
    request_id: &str,
    cancel: &Arc<AtomicBool>,
) -> Result<Value, DomainError> {
    use installer::service::*;
    let request = RequestId::new(request_id)?;
    let instance = InstanceId::new(&params.instance_id)?;
    let target = if let Some(input) = &params.local_archive {
        InstallTarget::LocalArchive {
            input: input.clone(),
        }
    } else if let Some(input) = &params.manual_download {
        InstallTarget::ManualDownload {
            input: input.clone(),
        }
    } else {
        let selection = params
            .selection_id
            .as_deref()
            .expect("validated selection target");
        {
            if selection.starts_with("zip-selection-") {
                InstallTarget::PublisherZipSelection {
                    selection_id: ZipSelectionId::new(selection)?,
                }
            } else {
                InstallTarget::PublisherExeSelection {
                    selection_id: ExeSelectionId::new(selection)?,
                }
            }
        }
    };
    let state = state(&params.host)?;
    let host = ValidatedHostContext::new(&state, &params.host.roots, params.host.platform)?;
    let transport = installer::https_transport().map_err(err)?;
    let lease = HostLease { cancel };
    let result = installer::service::install(
        InstallRequest {
            request_id: request,
            instance_id: instance,
            operation: params.operation,
            target,
            cleanup_policy: params.cleanup_policy,
        },
        InstallerDeps {
            host: &host,
            transport: transport.as_ref(),
            control: &lease,
            emit: &mut |_| {},
        },
    )?;
    value(result)
}

#[cfg(test)]
mod sources_tests {
    use super::*;

    fn fixture_root(temp: &Path) -> PathBuf {
        let root = temp.join("Steam");
        fs::create_dir_all(root.join("steamapps/common/Test/game")).unwrap();
        fs::write(
            root.join("steamapps/appmanifest_42.acf"),
            "\"AppState\" { \"appid\" \"42\" \"name\" \"Synthetic\" \"installdir\" \"Test\" \"buildid\" \"100\" \"StateFlags\" \"4\" }",
        ).unwrap();
        root
    }

    #[test]
    fn capabilities_unknown_method_and_read_only_state() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        let caps = execute(
            &RequestParams::GetCapabilities(HostParams {
                host: test_host(vec![], Some(state.clone())),
            }),
            "t",
        )
        .unwrap();
        let methods: Vec<&str> = caps["methods"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m.as_str().unwrap())
            .collect();
        assert_eq!(methods.len(), 29);
        assert!(methods.contains(&"match_games") && methods.contains(&"project_instances"));
        assert_eq!(caps["sources"]["methods"].as_array().unwrap().len(), 14);
        assert_eq!(caps["installer"]["schema_version"], 1);
        assert!(!state.exists(), "capabilities must not create state");
        assert_eq!(
            crate::respond(br#"{"protocol_version":5,"request_id":"u","method":"bogus","params":{"host":{"roots":[],"state_dir":null,"platform":"windows"}}}"#)["error"]["code"],
            "unsupported_method"
        );
    }

    #[test]
    fn source_settings_crud_and_validation() {
        let temp = tempfile::tempdir().unwrap();
        let root = fixture_root(temp.path());
        let state = temp.path().join("state");
        let host = || test_host(vec![root.clone()], Some(state.clone()));

        let listed = execute(
            &RequestParams::ListSources(HostParams { host: host() }),
            "t",
        )
        .unwrap();
        let arr = listed["sources"].as_array().unwrap();
        assert!(!arr.is_empty());
        let first_id = arr[0]["id"].as_str().unwrap().to_string();

        let renamed = execute(
            &RequestParams::SetSourceName(SetSourceNameParams {
                host: host(),
                source_id: first_id.clone(),
                name: "Custom Label".into(),
            }),
            "t",
        )
        .unwrap();
        assert_eq!(renamed["name"], "Custom Label");

        let toggled = execute(
            &RequestParams::SetSourceEnabled(SetSourceEnabledParams {
                host: host(),
                source_id: first_id.clone(),
                enabled: false,
            }),
            "t",
        )
        .unwrap();
        assert!(
            toggled["settings_revision"].as_u64().unwrap()
                > listed["settings_revision"].as_u64().unwrap()
        );

        let interval = execute(
            &RequestParams::SetSourceUpdateInterval(SetSourceUpdateIntervalParams {
                host: host(),
                source_id: first_id,
                interval_hours: 24,
            }),
            "t",
        )
        .unwrap();
        assert_eq!(interval["interval_hours"], 24);

        // Unknown source rejected without network
        for bad in ["no-such-source", "hgamer"] {
            let err = execute(
                &RequestParams::SetSourceUpdateInterval(SetSourceUpdateIntervalParams {
                    host: host(),
                    source_id: bad.into(),
                    interval_hours: 24,
                }),
                "t",
            )
            .unwrap_err();
            assert!(!err.code.is_empty());
        }
    }

    #[test]
    fn scan_project_instances_and_rematch_validation() {
        let temp = tempfile::tempdir().unwrap();
        let root = fixture_root(temp.path());
        let state = temp.path().join("state");
        let host = || test_host(vec![root.clone()], Some(state.clone()));

        // Scan without state stays read-only and returns installed game
        let scan = execute(&RequestParams::Scan(HostParams { host: host() }), "t").unwrap();
        let games = scan["installs"].as_array().unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0]["game"]["appid"], 42);
        let instance_id = games[0]["game"]["instance_id"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(!state.exists());

        // Project instances returns requested row
        let proj = execute(
            &RequestParams::ProjectInstances(ProjectInstancesParams {
                host: host(),
                instance_ids: vec![instance_id],
            }),
            "t",
        )
        .unwrap();
        assert_eq!(proj["instances"].as_array().unwrap().len(), 1);

        // Rematch without instance_id or appid fails at protocol validation
        let resp = crate::respond(
            br#"{"protocol_version":5,"request_id":"rm","method":"rematch_game","params":{"host":{"roots":[],"state_dir":null,"platform":"windows"}}}"#,
        );
        assert_eq!(resp["ok"], false);
    }

    #[test]
    fn match_games_streams_empty_library_and_game_source_binding() {
        let temp = tempfile::tempdir().unwrap();
        let empty = temp.path().join("empty");
        fs::create_dir_all(&empty).unwrap();
        let state = temp.path().join("state");
        let mut events = Vec::new();
        let res = match_games_impl(
            &MatchGamesParams {
                host: test_host(vec![empty], Some(state.clone())),
                instances: Vec::new(),
                name_hints: Vec::new(),
                force_details: false,
            },
            &Arc::new(AtomicBool::new(false)),
            None,
            &mut |ev| events.push(ev),
        )
        .unwrap();
        assert_eq!(res["results"].as_array().unwrap().len(), 0);

        let root = fixture_root(temp.path());
        let sub = execute(
            &RequestParams::SetGameSource(SetGameSourceParams {
                host: test_host(vec![root], Some(state)),
                appid: Some(42),
                instance_id: None,
                source_id: "kagura-cn".into(),
                subscribed: false,
            }),
            "req-s",
        )
        .unwrap();
        assert!(sub["settings_revision"].is_u64());
    }
}
