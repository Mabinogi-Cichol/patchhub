use base64::Engine;
#[cfg(test)]
use patchhub_core::catalog;
#[cfg(test)]
use patchhub_core::catalog::Platform;
use patchhub_core::projection::DomainError;
use patchhub_core::{clock, install, installer, projection, sources, steam};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::Arc;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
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
    let mut methods: Vec<&str> = Vec::with_capacity(METHODS.len());
    methods.extend(METHODS.iter().copied());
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
            "links": {
                "zip": { "available": installer::host_identity_blocker().is_none(),
                    "blockers": installer::host_identity_blocker().map(|code|json!([{"code":code}])).unwrap_or_else(||json!([])) },
                "exe": {"available": installer::host_identity_blocker().is_none(),
                    "blockers": installer::host_identity_blocker().map(|code|json!([{"code":code}])).unwrap_or_else(||json!([]))},
            },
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
        "methods": methods,
        "contracts": patchhub_protocol::ContractVersions::default(),
    })
}

/// The bundled worker next to the running host executable. Only the trusted
/// host fixes the executable location; RPC cannot set it.
fn bundled_worker() -> Option<PathBuf> {
    let host = std::env::current_exe().ok()?;
    Some(host.parent()?.join(if cfg!(windows) {
        "patchhub-worker.exe"
    } else {
        "patchhub-worker"
    }))
}

fn worker_runtime() -> Result<patchhub_core::installer::WorkerRuntime, DomainError> {
    let worker = bundled_worker().ok_or_else(|| DomainError::code("bundled_worker_missing"))?;
    installer::WorkerRuntime::new(worker).map_err(|e| failed("worker_start_failed", e.to_string()))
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
fn fixture_source_rule(id: &str) -> sources::SourceRule {
    sources::builtin::default_builtins()
        .into_iter()
        .find(|entry| entry.rule.id == id)
        .unwrap()
        .rule
}
#[cfg(test)]
fn fixture_source_index(id: &str) -> sources::SourceIndex {
    sources::SourceIndex {
        schema_version: sources::SOURCE_INDEX_SCHEMA_VERSION,
        source_id: id.into(),
        parser_fingerprint: sources::index::parser_fingerprint(&fixture_source_rule(id)),
        revision: 1,
        complete: true,
        checked_at: 100,
        updated_at: 100,
        etag: None,
        modified: None,
        entries: vec![],
        pending: vec![],
    }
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

pub fn failed(code: impl Into<String>, detail: impl Into<String>) -> DomainError {
    let detail = detail.into();
    if detail.is_empty() {
        DomainError::code(code)
    } else {
        DomainError::new(code, detail)
    }
}

/// Executes one method with the task control channel available to
/// `install_patch` (p1-zip-orchestration §3.10/§4.1).
pub fn execute_controlled(
    params: &RequestParams,
    request_id: &str,
    cancel: &Arc<AtomicBool>,
) -> Result<Value, DomainError> {
    use RequestParams::*;
    let host = params.host();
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
        BackupStatus(_) | CleanupBackups(_) => {
            return backups(host, matches!(params, CleanupBackups(_)))
        }
        CacheStatus(_) | CleanupCache(_) => return cache(host, matches!(params, CleanupCache(_))),
        GameCacheStatus(_) | CleanupGameCache(_) => {
            return game_cache(host, matches!(params, CleanupGameCache(_)))
        }
        UpdateSource(_) | MatchGames(_) | RematchGame(_) => {
            return execute_streaming_with_browser(params, cancel, None, &mut |_| {})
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
            let capabilities = projection::HostCapabilities {
                zip: projection::LinkCapability {
                    available: installer::host_identity_blocker().is_none(),
                    blockers: installer::host_identity_blocker()
                        .map(projection::DomainError::code)
                        .into_iter()
                        .collect(),
                },
                exe: projection::LinkCapability {
                    available: installer::host_identity_blocker().is_none(),
                    blockers: installer::host_identity_blocker()
                        .map(projection::DomainError::code)
                        .into_iter()
                        .collect(),
                },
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

fn match_status(status: &sources::GameMatchStatus) -> String {
    serde_json::to_value(status)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "pending".to_string())
}

fn backups(params: &HostInputs, delete: bool) -> Result<Value, DomainError> {
    let state = state(params)?;
    let host =
        installer::service::ValidatedHostContext::new(&state, &params.roots, params.platform)?;
    let service = installer::backup::BackupService::new(&host);
    if delete {
        value(service.cleanup()?)
    } else {
        value(service.inspect()?)
    }
}

/// Thin adapter to the validated core cache service.
fn cache(params: &HostInputs, delete: bool) -> Result<Value, DomainError> {
    let state = state(params)?;
    let host =
        installer::service::ValidatedHostContext::new(&state, &params.roots, params.platform)?;
    let service = installer::cache::CacheService::new(&host);
    if delete {
        value(service.cleanup()?)
    } else {
        value(service.inspect()?)
    }
}

fn game_cache(params: &HostInputs, delete: bool) -> Result<Value, DomainError> {
    let state = state(params)?;
    if delete {
        value(sources::store::cleanup_game_cache(&state).map_err(err)?)
    } else {
        value(sources::store::inspect_game_cache(&state))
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
        "status": match_status(&result.status),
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

fn match_games_impl(
    params: &patchhub_protocol::MatchGamesParams,
    cancel: &Arc<AtomicBool>,
    browser: Option<crate::BrowserReplies>,
    emit: &mut dyn FnMut(Value),
) -> Result<Value, DomainError> {
    let state = state(&params.host)?;
    state_safe(&state)?;
    let report = steam::scan(&scan_roots(&params.host));
    validate_state_boundary(&state, &report.installs)?;
    let games = selected_games(&params.instances, &report)?;
    let handle = sources::Sources::open(&state).map_err(err)?;
    let rules = handle.registry().rules().to_vec();
    let overrides = handle.registry().overrides().clone();
    let revision = handle.settings_revision();
    let now = handle.registry().now_unix();
    let store = handle.store();
    validate_match_query(&games, &params.name_hints)?;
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
    let total = games.len();
    emit(match_progress_value("inventory", 0, total, true, revision));
    let sink = std::cell::RefCell::new(emit);
    let results = sources::matching::match_games(
        store,
        &rules,
        &overrides,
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
        sources::matching::source_revisions(store, &rules),
        results,
    )
}

fn rematch_game_impl(
    params: &patchhub_protocol::RematchGameParams,
    cancel: &Arc<AtomicBool>,
    browser: Option<crate::BrowserReplies>,
    emit: &mut dyn FnMut(Value),
) -> Result<Value, DomainError> {
    let state = state(&params.host)?;
    state_safe(&state)?;
    let report = steam::scan(&scan_roots(&params.host));
    validate_state_boundary(&state, &report.installs)?;
    let game = game_from_target(params.instance_id.as_deref(), params.appid, &report)?;
    let handle = sources::Sources::open(&state).map_err(err)?;
    let rules = handle.registry().rules().to_vec();
    let overrides = handle.registry().overrides().clone();
    let revision = handle.settings_revision();
    let now = handle.registry().now_unix();
    let store = handle.store();
    validate_match_query(std::slice::from_ref(&game), &params.name_hints)?;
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
    emit(match_progress_value("inventory", 0, 1, true, revision));
    let sink = std::cell::RefCell::new(emit);
    let result = sources::matching::rematch_game(
        store,
        &rules,
        &overrides,
        &game,
        &params.name_hints,
        &mut ctx,
        cancel,
        now,
        |result| {
            let mut emit = sink.borrow_mut();
            emit(match_update_value(result, revision));
        },
    )
    .map_err(err)?;
    sink.borrow_mut()(match_progress_value("inventory", 1, 1, false, revision));
    match_games_result(
        revision,
        sources::matching::source_revisions(store, &rules),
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
    let runtime_result = if matches!(
        target,
        InstallTarget::PublisherExeSelection { .. }
            | InstallTarget::ManualDownload { .. }
            | InstallTarget::LocalArchive {
                input: LocalArchiveInput {
                    format: LocalArchiveFormat::Exe,
                    ..
                }
            }
    ) {
        Some(worker_runtime())
    } else {
        None
    };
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
            worker: runtime_result
                .as_ref()
                .and_then(|result| result.as_ref().ok()),
            control: &lease,
            emit: &mut |_| {},
        },
    )
    .map_err(|error| {
        if error.code == "bundled_worker_missing" {
            runtime_result
                .as_ref()
                .and_then(|result| result.as_ref().err())
                .cloned()
                .unwrap_or(error)
        } else {
            error
        }
    })?;
    value(result)
}

#[cfg(test)]
mod sources_tests {
    use super::*;
    use patchhub_core::sources::model::{Mirror, SourceDetail, SourceIndex, SourceIndexEntry};

    fn bundled_rules() -> sources::RulesConfig {
        serde_json::from_str(sources::DEFAULT_RULES_JSON).unwrap()
    }

    fn fixture_root(temp: &Path) -> PathBuf {
        let root = temp.join("Steam");
        std::fs::create_dir_all(root.join("steamapps/common/Test/game")).unwrap();
        std::fs::write(
            root.join("steamapps/appmanifest_42.acf"),
            "\"AppState\" { \"appid\" \"42\" \"name\" \"Synthetic\" \"installdir\" \"Test\" \"buildid\" \"100\" \"StateFlags\" \"4\" }",
        )
        .unwrap();
        root
    }

    /// Initializes the v5 source namespace (empty index/match state).
    fn seed(state: &Path) {
        sources::Sources::open(state).unwrap();
    }

    /// Recursive path -> bytes snapshot so a test can prove a read wrote nothing.
    fn state_files(root: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
        fn walk(base: &Path, dir: &Path, out: &mut std::collections::BTreeMap<String, Vec<u8>>) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(base, &path, out);
                } else {
                    let relative = path
                        .strip_prefix(base)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .into_owned();
                    out.insert(relative, fs::read(&path).unwrap_or_default());
                }
            }
        }
        let mut files = std::collections::BTreeMap::new();
        walk(root, root, &mut files);
        files
    }

    #[test]
    fn capabilities_and_unknown_method() {
        let capabilities = execute(
            &RequestParams::GetCapabilities(HostParams {
                host: test_host(Vec::new(), None),
            }),
            "test",
        )
        .unwrap();
        let methods: Vec<&str> = capabilities["methods"]
            .as_array()
            .unwrap()
            .iter()
            .map(|method| method.as_str().unwrap())
            .collect();
        assert_eq!(methods.len(), 29);
        assert!(methods.contains(&"match_games"));
        assert!(methods.contains(&"project_instances"));
        assert!(methods.contains(&"get_script_source_prompt"));
        assert!(methods.contains(&"source_update_targets"));
        assert_eq!(capabilities["sources"]["index_schema_version"], 1);
        assert_eq!(capabilities["sources"]["detail_schema_version"], 1);
        assert_eq!(capabilities["sources"]["match_schema_version"], 1);
        assert_eq!(capabilities["sources"]["schedule_schema_version"], 1);
        assert_eq!(capabilities["sources"]["parser_version"], 2);
        assert_eq!(capabilities["sources"]["encoding_version"], 1);
        assert_eq!(
            capabilities["sources"]["methods"].as_array().unwrap().len(),
            14
        );
        assert_eq!(capabilities["installer"]["schema_version"], 1);
        assert_eq!(
            crate::respond(br#"{"protocol_version":5,"request_id":"unknown","method":"bogus","params":{"host":{"roots":[],"state_dir":null,"platform":"windows"}}}"#)["error"]["code"],
            "unsupported_method"
        );
    }

    #[test]
    fn read_only_capabilities_never_create_installer_state() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        let first = HostParams {
            host: test_host(Vec::new(), Some(state.clone())),
        };
        let capabilities = execute(&RequestParams::GetCapabilities(first), "test").unwrap();
        assert_eq!(capabilities["installer"]["schema_version"], 1);
        assert!(
            !state.exists(),
            "read-only capabilities must not create the installer root"
        );
        // Repeated calls remain read-only.
        let second = HostParams {
            host: test_host(Vec::new(), Some(state.clone())),
        };
        execute(&RequestParams::GetCapabilities(second), "test").unwrap();
        assert!(!state.exists(), "capabilities must stay read-only");
    }

    #[test]
    fn list_sources_returns_defaults() {
        let temp = tempfile::tempdir().unwrap();
        let result = execute(
            &RequestParams::ListSources(HostParams {
                host: test_host(
                    vec![fixture_root(temp.path())],
                    Some(temp.path().join("state")),
                ),
            }),
            "test",
        )
        .unwrap();
        assert!(result["settings_revision"].is_u64());
        let array = result["sources"].as_array().unwrap();
        let config = bundled_rules();
        assert_eq!(array.len(), config.sources.len());
        for rule in config.sources {
            assert!(array.iter().any(|source| source["id"] == rule.id));
        }
        for source in array {
            assert_eq!(source["revision"], 0);
            assert_eq!(source["complete"], false);
            assert_eq!(
                source["interval_hours"],
                if source["role"] == "publisher" {
                    168
                } else {
                    0
                }
            );
            assert!(source["next_due_at"].is_null());
        }
    }

    #[test]
    fn set_source_name_returns_saved_name_and_persists_across_calls() {
        let temp = tempfile::tempdir().unwrap();
        let params = SetSourceNameParams {
            host: test_host(
                vec![fixture_root(temp.path())],
                Some(temp.path().join("state")),
            ),
            source_id: "patchmoe".to_string(),
            name: "  自定义发行商  ".to_string(),
        };
        let result = execute(&RequestParams::SetSourceName(params.clone()), "test").unwrap();
        assert_eq!(result["name"], "自定义发行商");
        assert_eq!(result["source_id"], "patchmoe");
        assert_eq!(result["settings_revision"], 2);
        let sources = execute(
            &RequestParams::ListSources(HostParams {
                host: params.host.clone(),
            }),
            "test",
        )
        .unwrap();
        assert_eq!(sources["settings_revision"], result["settings_revision"]);
        assert_eq!(sources["sources"][0]["name"], "自定义发行商");
        assert_eq!(
            sources["sources"][0]["pages"][0],
            "https://www.patch.moe/?flag=1"
        );
        assert_eq!(
            execute(
                &RequestParams::SetSourceName(SetSourceNameParams {
                    host: params.host.clone(),
                    name: "  ".into(),
                    ..params
                }),
                "test"
            )
            .unwrap_err()
            .code,
            "invalid_source_name"
        );
    }

    #[test]
    fn set_source_enabled_returns_bumped_revision() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        let result = execute(
            &RequestParams::SetSourceEnabled(SetSourceEnabledParams {
                host: test_host(vec![fixture_root(temp.path())], Some(state.clone())),
                source_id: "kagura-cn".to_string(),
                enabled: false,
            }),
            "test",
        )
        .unwrap();
        assert!(result["settings_revision"].as_u64().unwrap() >= 2);
        assert_eq!(result["enabled"], false);

        let list = execute(
            &RequestParams::ListSources(HostParams {
                host: test_host(vec![fixture_root(temp.path())], Some(state)),
            }),
            "test",
        )
        .unwrap();
        let kagura = list["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|source| source["id"] == "kagura-cn")
            .unwrap();
        assert_eq!(kagura["enabled"], false);
    }

    fn save_match_record(
        state: &Path,
        appid: u32,
        fallback_status: Option<sources::FallbackMatchStatus>,
    ) {
        let store = sources::store::SourceStore::open(state).unwrap();
        store
            .save_match(&sources::GameMatchRecord {
                schema_version: 1,
                appid,
                name: "Synthetic".to_string(),
                localized_name: None,
                input_key: String::new(),
                status: sources::GameMatchStatus::Pending,
                sources: Default::default(),
                fallback: fallback_status.map(|status| sources::FallbackMatchRecord {
                    sources_fingerprint: Some(sources::matching::fallback_sources_fingerprint(
                        sources::Sources::open(state).unwrap().registry().rules(),
                        &sources::model::Overrides::default(),
                        appid,
                    )),
                    query_key: "fixture".to_string(),
                    status,
                    candidates: Vec::new(),
                    checked_at: 1,
                    diagnostics: Vec::new(),
                }),
                updated_at: 1,
            })
            .unwrap();
    }

    #[test]
    fn scan_reads_the_persisted_match_summary() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        save_match_record(&state, 42, Some(sources::FallbackMatchStatus::Failed));
        let store = sources::store::SourceStore::open(&state).unwrap();
        let mut record = store.load_match(42).unwrap().unwrap();
        record.fallback.as_mut().unwrap().diagnostics = vec![sources::model::Diagnostic {
            source_id: Some("hgamer".into()),
            code: "discovery_network_error".into(),
            detail: None,
        }];
        store.save_match(&record).unwrap();
        let params = HostParams {
            host: test_host(vec![fixture_root(temp.path())], Some(state)),
        };
        let result = execute(&RequestParams::Scan(params.clone()), "test").unwrap();
        let instance = &result["installs"][0];
        let instance_id = instance["game"]["instance_id"].as_str().unwrap();
        let focused = execute(
            &RequestParams::ProjectInstances(ProjectInstancesParams {
                host: params.host.clone(),
                instance_ids: vec![instance_id.to_owned()],
            }),
            "test",
        )
        .unwrap();
        assert_eq!(&focused["instances"][0], instance);
        assert_eq!(focused["settings_revision"], result["settings_revision"]);
        assert_eq!(result["pending_match_instances"], json!([]));
        assert_eq!(result["installs"][0]["discovery"]["status"], "no_match");
        assert_eq!(instance["discovery"]["candidates"], json!([]));
        assert_eq!(
            instance["discovery"]["diagnostics"][0]["source_id"],
            "hgamer"
        );
        assert_eq!(
            instance["discovery"]["diagnostics"][0]["code"],
            "discovery_network_error"
        );
        assert_eq!(
            result["sources"].as_array().unwrap().len(),
            bundled_rules().sources.len()
        );
    }

    #[test]
    fn scan_without_state_reports_pending_discovery_without_creating_state() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("absent-state");
        let result = execute(
            &RequestParams::Scan(HostParams {
                host: test_host(vec![fixture_root(temp.path())], Some(state.clone())),
            }),
            "test",
        )
        .unwrap();
        assert_eq!(result["installs"][0]["discovery"]["status"], "pending");
        assert!(result["installs"][0]["discovery"]["candidates"]
            .as_array()
            .unwrap()
            .is_empty());
        assert_eq!(
            result["pending_match_instances"],
            json!([result["installs"][0]["game"]["instance_id"]])
        );
        assert!(!state.exists(), "scan must stay read-only");
    }

    #[test]
    fn match_games_streams_inventory_for_an_empty_library() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        let mut events = Vec::new();
        let result = execute_streaming_with_browser(
            &RequestParams::MatchGames(MatchGamesParams {
                host: test_host(vec![temp.path().to_path_buf()], Some(state)),
                instances: Vec::new(),
                name_hints: Vec::new(),
                force_details: false,
            }),
            &Arc::new(AtomicBool::new(false)),
            None,
            &mut |event| events.push(event),
        )
        .unwrap();
        assert!(events
            .iter()
            .any(|event| { event["event"] == "match_progress" && event["phase"] == "inventory" }));
        assert!(result["settings_revision"].is_number());
        assert!(result["source_revisions"].is_object());
        assert!(result["results"].as_array().unwrap().is_empty());
    }

    #[test]
    fn rematch_game_requires_an_instance_or_appid() {
        let request = patchhub_protocol::Request {
            protocol_version: patchhub_protocol::PROTOCOL_VERSION,
            request_id: "target".into(),
            call: RequestParams::RematchGame(RematchGameParams {
                host: test_host(Vec::new(), None),
                instance_id: None,
                appid: None,
                name_hints: Vec::new(),
            }),
        };
        let error = patchhub_protocol::decode_request(&serde_json::to_vec(&request).unwrap(), true)
            .unwrap_err();
        assert_eq!(error.code, "instance_required");
    }

    #[test]
    fn project_instances_projects_requested_rows_and_reports_missing_instances() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        save_match_record(&state, 42, Some(sources::FallbackMatchStatus::NoMatch));
        let root = fixture_root(temp.path());
        let instance_id = steam::scan(std::slice::from_ref(&root))
            .installs
            .remove(0)
            .instance_id;
        let result = execute(
            &RequestParams::ProjectInstances(ProjectInstancesParams {
                host: test_host(vec![root.clone()], Some(state.clone())),
                instance_ids: vec![instance_id.clone()],
            }),
            "test",
        )
        .unwrap();
        assert!(result["settings_revision"].is_number());
        assert_eq!(result["instances"].as_array().unwrap().len(), 1);
        assert_eq!(
            result["instances"][0]["game"]["instance_id"],
            instance_id.as_str()
        );
        assert_eq!(result["instances"][0]["discovery"]["status"], "no_match");

        let missing = execute(
            &RequestParams::ProjectInstances(ProjectInstancesParams {
                host: test_host(vec![root], Some(state)),
                instance_ids: vec!["missing".to_string()],
            }),
            "test",
        )
        .unwrap_err();
        assert_eq!(missing.code, "instance_not_found");
    }

    #[test]
    fn project_instances_without_source_state_returns_no_settings_revision() {
        let temp = tempfile::tempdir().unwrap();
        let root = fixture_root(temp.path());
        let instance_id = steam::scan(std::slice::from_ref(&root))
            .installs
            .remove(0)
            .instance_id;
        let result = execute(
            &RequestParams::ProjectInstances(ProjectInstancesParams {
                host: test_host(vec![root], None),
                instance_ids: vec![instance_id],
            }),
            "test",
        )
        .unwrap();
        assert!(result["settings_revision"].is_null());
        assert!(result["instances"][0]["discovery"].is_null());
    }

    /// P6 matrix 9: `scan` / `project_instances` are read-only projections and
    /// never create or rewrite source state (and never touch the network).
    #[test]
    fn scan_and_project_instances_do_not_modify_existing_source_state() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        seed(&state);
        let store = sources::store::SourceStore::open(&state).unwrap();
        store
            .save_index(&SourceIndex {
                parser_fingerprint: sources::index::parser_fingerprint(&fixture_source_rule(
                    "patchmoe",
                )),
                schema_version: sources::SOURCE_INDEX_SCHEMA_VERSION,
                source_id: "patchmoe".to_string(),
                revision: 3,
                complete: true,
                checked_at: 100,
                updated_at: 100,
                etag: None,
                modified: None,
                entries: vec![SourceIndexEntry {
                    title: "Synthetic".to_string(),
                    aliases: Vec::new(),
                    page: "https://www.patch.moe/zh".to_string(),
                    appid: Some(42),
                    current_step: 1,
                    total_steps: 1,
                    step_data: None,
                    details: vec![SourceDetail {
                        title: "Synthetic".to_string(),
                        page: "https://www.patch.moe/zh".to_string(),
                        steam_ids: vec![42],
                        mirrors: vec![Mirror {
                            url: "https://download.patch.moe/synthetic.zip".to_string(),
                            label: None,
                            format: "zip".to_string(),
                        }],
                        languages: vec!["zh-CN".to_string()],
                        reported_format: Some("zip".to_string()),
                        ..Default::default()
                    }],
                }],
                pending: Vec::new(),
            })
            .unwrap();
        drop(store);
        let root = fixture_root(temp.path());
        let instance_id = steam::scan(std::slice::from_ref(&root))
            .installs
            .remove(0)
            .instance_id;
        let before = state_files(&state);

        let scan = execute(
            &RequestParams::Scan(HostParams {
                host: test_host(vec![root.clone()], Some(state.clone())),
            }),
            "test",
        )
        .unwrap();
        let projected = execute(
            &RequestParams::ProjectInstances(ProjectInstancesParams {
                host: test_host(vec![root], Some(state.clone())),
                instance_ids: vec![instance_id],
            }),
            "test",
        )
        .unwrap();

        assert_eq!(scan["installs"].as_array().unwrap().len(), 1);
        assert_eq!(projected["instances"].as_array().unwrap().len(), 1);
        assert_eq!(
            state_files(&state),
            before,
            "scan/project_instances must not write source state"
        );
        let patchmoe = scan["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|source| source["id"] == "patchmoe")
            .unwrap();
        assert_eq!(patchmoe["revision"], 3);
    }

    /// P6 matrix 8 (removed game): a persisted match record can never re-add a
    /// game row; projection is derived from the current Steam inventory.
    #[test]
    fn scan_does_not_reintroduce_a_removed_game_from_a_persisted_match() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        let root = fixture_root(temp.path());
        seed(&state);
        save_match_record(&state, 42, Some(sources::FallbackMatchStatus::NoMatch));

        let before_removal = execute(
            &RequestParams::Scan(HostParams {
                host: test_host(vec![root.clone()], Some(state.clone())),
            }),
            "test",
        )
        .unwrap();
        assert_eq!(before_removal["installs"].as_array().unwrap().len(), 1);
        assert_eq!(
            before_removal["installs"][0]["discovery"]["status"],
            "no_match"
        );

        fs::remove_file(root.join("steamapps/appmanifest_42.acf")).unwrap();
        let after_removal = execute(
            &RequestParams::Scan(HostParams {
                host: test_host(vec![root], Some(state)),
            }),
            "test",
        )
        .unwrap();
        assert!(
            after_removal["installs"].as_array().unwrap().is_empty(),
            "a persisted match record must not re-add a removed game row"
        );
    }

    #[test]
    fn source_update_targets_uses_persisted_enabled_rules_and_active_ids() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        let roots = vec![fixture_root(temp.path())];
        execute(
            &RequestParams::SetSourceEnabled(SetSourceEnabledParams {
                host: test_host(roots.clone(), Some(state.clone())),
                source_id: "patchmoe".into(),
                enabled: false,
            }),
            "test",
        )
        .unwrap();
        let handle = sources::Sources::open(&state).unwrap();
        let expected =
            sources::update_targets::source_update_targets(handle.registry().rules(), &[]);
        assert!(!expected.iter().any(|id| id == "patchmoe"));
        let result = execute(
            &RequestParams::SourceUpdateTargets(SourceUpdateTargetsParams {
                host: test_host(roots.clone(), Some(state.clone())),
                active_source_ids: Vec::new(),
            }),
            "test",
        )
        .unwrap();
        assert_eq!(result, json!({"source_ids": expected}));
        let active = execute(
            &RequestParams::SourceUpdateTargets(SourceUpdateTargetsParams {
                host: test_host(roots, Some(state)),
                active_source_ids: expected,
            }),
            "test",
        )
        .unwrap();
        assert_eq!(active, json!({"source_ids": []}));
    }

    #[test]
    fn set_source_update_interval_persists_and_derives_next_due_at() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        let result = execute(
            &RequestParams::SetSourceUpdateInterval(SetSourceUpdateIntervalParams {
                host: test_host(vec![fixture_root(temp.path())], Some(state.clone())),
                source_id: "patchmoe".to_string(),
                interval_hours: 6,
            }),
            "test",
        )
        .unwrap();
        assert_eq!(result["interval_hours"], 6);
        assert!(result["settings_revision"].as_u64().unwrap() >= 2);

        let store = sources::store::SourceStore::open(&state).unwrap();
        store.save_index(&fixture_source_index("patchmoe")).unwrap();
        store
            .save_status(
                "patchmoe",
                &sources::SourceStatus {
                    checked_at: 1_000,
                    cached_at: Some(1_000),
                    entry_count: 1,
                    code: "source_refreshed".to_string(),
                },
            )
            .unwrap();
        let list = execute(
            &RequestParams::ListSources(HostParams {
                host: test_host(vec![fixture_root(temp.path())], Some(state)),
            }),
            "test",
        )
        .unwrap();
        let patchmoe = list["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|source| source["id"] == "patchmoe")
            .unwrap();
        assert_eq!(patchmoe["interval_hours"], 6);
        assert_eq!(patchmoe["next_due_at"], 1_000 + 6 * 3_600);
    }

    #[test]
    fn set_source_update_interval_rejects_unknown_and_fallback_sources() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        let unknown = execute(
            &RequestParams::SetSourceUpdateInterval(SetSourceUpdateIntervalParams {
                host: test_host(vec![fixture_root(temp.path())], Some(state.clone())),
                source_id: "missing".to_string(),
                interval_hours: 6,
            }),
            "test",
        )
        .unwrap_err();
        assert_eq!(unknown.code, "unknown_source");
        let fallback = execute(
            &RequestParams::SetSourceUpdateInterval(SetSourceUpdateIntervalParams {
                host: test_host(vec![fixture_root(temp.path())], Some(state)),
                source_id: "hgamer".to_string(),
                interval_hours: 6,
            }),
            "test",
        )
        .unwrap_err();
        assert_eq!(fallback.code, "source_not_indexable");
    }

    #[test]
    fn update_source_rejects_unknown_and_fallback_sources_without_network() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        let unknown = execute_streaming_with_browser(
            &RequestParams::UpdateSource(UpdateSourceParams {
                host: test_host(vec![fixture_root(temp.path())], Some(state.clone())),
                source_id: "missing".to_string(),
                force: false,
            }),
            &Arc::new(AtomicBool::new(false)),
            None,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(unknown.code, "unknown_source");
        let fallback = execute_streaming_with_browser(
            &RequestParams::UpdateSource(UpdateSourceParams {
                host: test_host(vec![fixture_root(temp.path())], Some(state)),
                source_id: "hgamer".to_string(),
                force: false,
            }),
            &Arc::new(AtomicBool::new(false)),
            None,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(fallback.code, "source_not_indexable");
    }

    #[test]
    fn legacy_marker_does_not_block_scan_or_install_routes() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        seed(&state);
        let roots = vec![fixture_root(temp.path())];
        let result = execute(
            &RequestParams::Scan(HostParams {
                host: test_host(roots.clone(), Some(state.clone())),
            }),
            "test",
        )
        .unwrap();
        let instance = result["installs"][0]["game"]["instance_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let paths = installer::InstallerPaths::new(&state);
        fs::create_dir_all(paths.root()).unwrap();
        for marker in [
            serde_json::to_vec(&json!({"schema_version":1,"instances":["old-library-identity"],"appids":[result["installs"][0]["game"]["appid"]]})).unwrap(),
            b"{broken".to_vec(),
        ] {
            fs::write(paths.root().join("preexisting-installations.json"), marker).unwrap();
            let result = execute(&RequestParams::Scan(HostParams { host: test_host(roots.clone(), Some(state.clone())) }), "test",
            ).unwrap();
            assert!(result["installs"][0].get("preexisting_installation").is_none());
            assert!(result["installs"][0]["patches"].as_array().unwrap().iter().all(|patch| {
                !patch["blockers"].as_array().unwrap().iter().any(|blocker|
                    blocker == "preexisting_installation_requires_review")
            }));
            for selection_id in [Some("zip-selection-test".into()), Some("exe-selection-test".into())] {
                let error = execute(&RequestParams::InstallPatch(InstallPatchParams { host: test_host(roots.clone(), Some(state.clone())), instance_id: instance.clone(), selection_id, manual_download: None, local_archive: None, operation: install::InstallOperation::Overwrite, cleanup_policy: installer::service::CleanupPolicy::Disabled }), "new-user-action",
                ).unwrap_err().code;
                assert_ne!(error, "preexisting_installation_requires_review");
                assert_ne!(error, "preexisting_protection_invalid");
            }
        }
    }

    #[test]
    fn scan_projects_cached_sources() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        seed(&state);
        let result = execute(
            &RequestParams::Scan(HostParams {
                host: test_host(vec![fixture_root(temp.path())], Some(state)),
            }),
            "test",
        )
        .unwrap();
        assert!(result["settings_revision"].as_u64().unwrap() >= 1);
        assert!(result["sources"].as_array().is_some());
        let install = &result["installs"][0];
        assert_eq!(install["discovery"]["status"], "pending");
        assert!(install["sources"].as_array().is_some());
    }

    /// Seeds a patchmoe index entry that carries AppID 42 so matching is offline.
    fn seed_patchmoe(state: &Path) {
        let handle = sources::Sources::open(state).unwrap();
        handle
            .store()
            .save_index(&SourceIndex {
                parser_fingerprint: sources::index::parser_fingerprint(&fixture_source_rule(
                    "patchmoe",
                )),
                schema_version: sources::SOURCE_INDEX_SCHEMA_VERSION,
                source_id: "patchmoe".to_string(),
                revision: 1,
                complete: true,
                checked_at: 1000,
                updated_at: 1000,
                etag: None,
                modified: None,
                entries: vec![SourceIndexEntry {
                    title: "Synthetic".to_string(),
                    aliases: Vec::new(),
                    page: "https://www.patch.moe/synthetic".to_string(),
                    appid: Some(42),
                    current_step: 1,
                    total_steps: 1,
                    step_data: None,
                    details: vec![SourceDetail {
                        title: "Synthetic".to_string(),
                        page: "https://www.patch.moe/synthetic".to_string(),
                        steam_ids: vec![42],
                        mirrors: vec![Mirror {
                            url: "https://download.patch.moe/synthetic.zip".to_string(),
                            label: None,
                            format: "zip".to_string(),
                        }],
                        languages: vec!["en".to_string()],
                        reported_format: Some("zip".to_string()),
                        ..Default::default()
                    }],
                }],
                pending: Vec::new(),
            })
            .unwrap();
    }

    #[test]
    fn deleted_source_methods_are_not_in_the_whitelist() {
        for method in [
            "refresh_sources",
            "scan_sources",
            "discover_game",
            "list_source_matches",
            "get_source_state",
            "get_source_settings",
            "get_source_policy",
            "resolve_source_record",
        ] {
            assert_eq!(
                crate::respond(&serde_json::to_vec(&json!({"protocol_version":5,"request_id":"deleted","method":method,"params":{"host":{"roots":[],"state_dir":null,"platform":"windows"}}})).unwrap())["error"]["code"],
                "unsupported_method",
                "deleted source method {method} must be rejected"
            );
        }
    }

    #[test]
    fn list_sources_includes_origin() {
        let temp = tempfile::tempdir().unwrap();
        let result = execute(
            &RequestParams::ListSources(HostParams {
                host: test_host(
                    vec![fixture_root(temp.path())],
                    Some(temp.path().join("state")),
                ),
            }),
            "test",
        )
        .unwrap();
        let array = result["sources"].as_array().unwrap();
        assert!(array
            .iter()
            .all(|source| matches!(source["origin"].as_str(), Some("builtin" | "added"))));
        let patchmoe = array
            .iter()
            .find(|source| source["id"] == "patchmoe")
            .unwrap();
        assert_eq!(patchmoe["origin"], "builtin");
    }

    #[test]
    fn scan_projects_matches_per_install() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        seed_patchmoe(&state);
        let result = execute(
            &RequestParams::Scan(HostParams {
                host: test_host(vec![fixture_root(temp.path())], Some(state)),
            }),
            "test",
        )
        .unwrap();
        let matches = result["installs"][0]["matches"].as_array().unwrap();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0]["release_id"], "patchmoe-42");
    }

    #[test]
    fn scan_projects_index_source_candidate_as_publisher_zip() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        seed_patchmoe(&state);
        let result = execute(
            &RequestParams::Scan(HostParams {
                host: test_host(vec![fixture_root(temp.path())], Some(state)),
            }),
            "test",
        )
        .unwrap();
        let patches = result["installs"][0]["patches"].as_array().unwrap();
        let zip = patches
            .iter()
            .find(|patch| patch["support_level"] == "publisher_zip")
            .expect("index candidate projected as publisher_zip");
        assert_eq!(zip["release_id"], "patchmoe-42");
        assert!(!zip["selection_id"].as_str().unwrap().is_empty());
    }

    #[test]
    fn set_game_source_by_appid_reflects_in_subscriptions() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        let root = fixture_root(temp.path());
        let write = execute(
            &RequestParams::SetGameSource(SetGameSourceParams {
                host: test_host(vec![root.clone()], Some(state.clone())),
                source_id: "kagura-cn".to_string(),
                subscribed: false,
                instance_id: None,
                appid: Some(42),
            }),
            "test",
        )
        .unwrap();
        assert!(write["settings_revision"].as_u64().unwrap() >= 2);

        let subscriptions = execute(
            &RequestParams::ListGameSources(ListGameSourcesParams {
                host: test_host(vec![root], Some(state)),
                instance_id: None,
                appid: Some(42),
            }),
            "test",
        )
        .unwrap();
        assert!(subscriptions.is_array());
    }

    #[test]
    fn set_source_update_interval_streams_no_events_and_returns_the_setting() {
        let temp = tempfile::tempdir().unwrap();
        let request = patchhub_protocol::Request {
            protocol_version: patchhub_protocol::PROTOCOL_VERSION,
            request_id: "setting".into(),
            call: RequestParams::SetSourceUpdateInterval(SetSourceUpdateIntervalParams {
                host: test_host(
                    vec![temp.path().to_path_buf()],
                    Some(temp.path().join("state")),
                ),
                source_id: "patchmoe".into(),
                interval_hours: 24,
            }),
        };
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = std::rc::Rc::clone(&events);
        let response = crate::run_task_with_browser(
            &serde_json::to_vec(&request).unwrap(),
            Arc::new(AtomicBool::new(false)),
            None,
            move |event| sink.borrow_mut().push(event),
        );
        assert!(events.borrow().is_empty());
        assert_eq!(response["ok"], true);
        assert_eq!(response["result"]["interval_hours"], 24);
        assert!(response["result"]["settings_revision"].is_number());
    }
}

#[cfg(test)]
mod dynamic_projection_tests {
    use super::*;
    use patchhub_core::sources::model::{
        ArtifactFormat, CacheStatus, Capability, GameMatchRecord, GameMatchStatus, MatchBasis,
        Mirror, SourceCandidate, SourceMatchRecord, SourceMatchStatus,
    };
    use sha2::{Digest, Sha256};

    const APPID: u32 = 42;

    fn dynamic_candidate() -> SourceCandidate {
        SourceCandidate {
            parser_fingerprint: sources::index::parser_fingerprint(&fixture_source_rule(
                "kagura-cn",
            )),
            candidate_id: "candidate-000000000000000000000000".to_string(),
            source_id: "kagura-cn".to_string(),
            source_record_id: "https://kagurafan.com/patches/game".to_string(),
            game_appid: Some(APPID),
            parent_appid: None,
            aliases: Vec::new(),
            game_title: "Test".to_string(),
            patch_title: "Test patch".to_string(),
            variant: patchhub_core::sources::model::Variant::Base,
            requires_dlc: None,
            excludes_dlc: None,
            platforms: vec!["steam".to_string()],
            patch_kind: "adult_content".to_string(),
            languages: vec!["zh-CN".to_string()],
            version_raw: Some("1".to_string()),
            version_evidence: Vec::new(),
            version_identity: "1".to_string(),
            published_at: None,
            patch_updated_at: None,
            source_page: "https://kagurafan.com/patches/game".to_string(),
            upstream_page: None,
            mirrors: vec![Mirror {
                url: "https://kaguraserver.com/a.zip".to_string(),
                label: None,
                format: "zip".to_string(),
            }],
            format_reported: ArtifactFormat::Zip,
            format_observed: ArtifactFormat::Zip,
            capability: Capability::DiscoverOnly,
            identity_evidence: Vec::new(),
            provenance: Vec::new(),
            match_basis: MatchBasis::Appid,
            observed_at: "2026-01-01T00:00:00+00:00".to_string(),
            cache_status: CacheStatus::Cached,
            warnings: Vec::new(),
            fingerprint: "f".repeat(64),
            related_index_pages: Vec::new(),
        }
    }

    fn save_dynamic_match(sources: &sources::Sources, candidate: SourceCandidate) {
        let source_id = candidate.source_id.clone();
        sources
            .store()
            .save_index(&fixture_source_index(&source_id))
            .unwrap();
        sources
            .store()
            .save_match(&GameMatchRecord {
                schema_version: 1,
                appid: APPID,
                name: "Test".to_string(),
                localized_name: None,
                input_key: "key".to_string(),
                status: GameMatchStatus::PublisherMatch,
                sources: std::collections::BTreeMap::from([(
                    source_id,
                    SourceMatchRecord {
                        index_revision: 1,
                        status: SourceMatchStatus::Matched,
                        candidates: vec![candidate],
                        detail_pages: Vec::new(),
                        checked_at: 100,
                        diagnostics: Vec::new(),
                    },
                )]),
                fallback: None,
                updated_at: 100,
            })
            .unwrap();
    }

    fn seed_dynamic(state: &Path) {
        let handle = sources::Sources::open(state).unwrap();
        save_dynamic_match(&handle, dynamic_candidate());
    }

    /// Synthetic installed game + seeded source candidate + dynamic archive.
    fn fixture() -> (
        tempfile::TempDir,
        HostInputs,
        steam::GameInstall,
        PathBuf,
        String,
    ) {
        let temp = tempfile::tempdir().unwrap();
        let library = temp.path().join("Steam");
        let install = library.join("steamapps").join("common").join("Test");
        fs::create_dir_all(&install).unwrap();
        fs::write(
            library
                .join("steamapps")
                .join(format!("appmanifest_{APPID}.acf")),
            "\"AppState\" { \"appid\" \"42\" \"name\" \"Test\" \"installdir\" \"Test\" \
             \"buildid\" \"100\" \"StateFlags\" \"4\" \
             \"UserConfig\" { \"language\" \"schinese\" } \
             \"MountedConfig\" { \"language\" \"schinese\" } }",
        )
        .unwrap();
        let mut report = steam::scan(std::slice::from_ref(&library));
        let game = report.installs.remove(0);
        let archive = temp.path().join("dynamic.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        zip.start_file(
            "data.txt",
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
        use std::io::Write as _;
        zip.write_all(b"patched").unwrap();
        zip.finish().unwrap();
        let state = temp.path().join("state");
        seed_dynamic(&state);
        let selection_id = installer::zip_selection_id(&dynamic_candidate()).unwrap();
        let params = HostInputs {
            roots: vec![library],
            state_dir: Some(state),
            platform: Platform::Windows,
        };
        (temp, params, game, archive, selection_id)
    }

    fn install_dynamic_committed(
        state: &Path,
        game: &steam::GameInstall,
        archive: &Path,
        release_id: &str,
    ) -> String {
        let paths = installer::InstallerPaths::new(state);
        installer::init_atomic(&paths).unwrap();
        let mappings = {
            let mut zip = zip::ZipArchive::new(fs::File::open(archive).unwrap()).unwrap();
            let mut mappings = Vec::new();
            for index in 0..zip.len() {
                let mut member = zip.by_index(index).unwrap();
                let source = member.name().to_string();
                let mut hasher = Sha256::new();
                std::io::copy(&mut member, &mut hasher).unwrap();
                let destination = source.clone();
                let original_sha256 = fs::read(game.install_path.join(&destination))
                    .ok()
                    .map(|bytes| format!("{:x}", Sha256::digest(&bytes)));
                mappings.push(catalog::FileMapping {
                    source,
                    destination,
                    original_sha256,
                    installed_sha256: format!("{:x}", hasher.finalize()),
                });
            }
            mappings
        };
        // Seed a historical committed plan directly. No public catalog is needed
        // to project/recover transactions written by earlier versions.
        let id = uuid_for_fixture();
        let plan = install::InstallPlan {
            operation: install::InstallOperation::Overwrite,
            recipe_sha256: None,
            plan_id: id.clone(),
            instance_id: game.instance_id.clone(),
            release_id: release_id.into(),
            catalog_revision: 1,
            created_at: 100,
            expires_at: None,
            install: game.clone(),
            changes: mappings
                .iter()
                .map(|m| install::PlannedChange {
                    path: m.destination.clone(),
                    action: "add".into(),
                    original_sha256: None,
                    installed_sha256: Some(m.installed_sha256.clone()),
                    size: 7,
                    source: None,
                })
                .collect(),
            disk_requirement: 7,
            space_budget: None,
            blockers: vec![],
            preconditions: vec![],
        };
        for m in &mappings {
            fs::write(game.install_path.join(&m.destination), b"patched").unwrap();
        }
        let job = paths.root().join("jobs").join(&id);
        fs::create_dir_all(&job).unwrap();
        fs::write(job.join("plan.json"), serde_json::to_vec(&plan).unwrap()).unwrap();
        let conn = rusqlite::Connection::open(paths.root().join("journal.sqlite")).unwrap();
        conn.execute_batch("CREATE TABLE IF NOT EXISTS jobs(id TEXT PRIMARY KEY NOT NULL, document TEXT NOT NULL); CREATE TABLE IF NOT EXISTS transactions(id TEXT PRIMARY KEY NOT NULL, document TEXT NOT NULL);").unwrap();
        let transaction = install::Transaction {
            transaction_id: id.clone(),
            plan_id: id.clone(),
            instance_id: game.instance_id.clone(),
            release_id: release_id.into(),
            state: "committed".into(),
            error: None,
            created_at: 100,
            updated_at: 100,
            has_replacements: false,
            selection_id: None,
            content_id: None,
            direct: false,
        };
        let job = json!({"plan": plan, "transaction": transaction, "progress": ["installed"], "created_dirs": []});
        conn.execute(
            "INSERT INTO jobs(id,document) VALUES(?1,?2)",
            rusqlite::params![id, serde_json::to_string(&job).unwrap()],
        )
        .unwrap();
        id
    }
    fn uuid_for_fixture() -> String {
        "00000000-0000-4000-8000-000000000042".into()
    }

    #[test]
    fn stale_actions_cannot_bypass_source_or_subscription_changes() {
        for source_disabled in [true, false] {
            let (_temp, mut params, game, _archive, selection_id) = fixture();
            params.platform = host_platform();
            let scan = HostParams {
                host: params.clone(),
            };
            let snapshot = execute(&RequestParams::Scan(scan.clone()), "test").unwrap();
            assert_eq!(
                snapshot["installs"][0]["patches"][0]["actions"]["automatic"]["available"],
                true
            );
            if source_disabled {
                execute(
                    &RequestParams::SetSourceEnabled(SetSourceEnabledParams {
                        host: params.clone(),
                        source_id: "kagura-cn".into(),
                        enabled: false,
                    }),
                    "setting",
                )
                .unwrap();
            } else {
                execute(
                    &RequestParams::SetGameSource(SetGameSourceParams {
                        host: params.clone(),
                        source_id: "kagura-cn".into(),
                        subscribed: false,
                        instance_id: Some(game.instance_id.clone()),
                        appid: None,
                    }),
                    "setting",
                )
                .unwrap();
            }
            assert_eq!(
                execute(
                    &RequestParams::InstallPatch(InstallPatchParams {
                        host: params.clone(),
                        instance_id: game.instance_id.clone(),
                        selection_id: Some(selection_id),
                        manual_download: None,
                        local_archive: None,
                        operation: install::InstallOperation::Overwrite,
                        cleanup_policy: installer::service::CleanupPolicy::Disabled
                    }),
                    "stale-actions-source"
                )
                .unwrap_err()
                .code,
                // Disabled/unsubscribed discoveries are removed from the live
                // candidate set, so the old selection is no longer resolvable.
                "selection_not_found"
            );
            assert!(!game.install_path.join("data.txt").exists());
            let paths = installer::InstallerPaths::new(params.state_dir.as_ref().unwrap());
            assert!(install::list_transactions_at(paths.root())
                .unwrap()
                .is_empty());
            let fresh = execute(&RequestParams::Scan(scan), "test").unwrap();
            assert!(!fresh["installs"][0]["patches"]
                .as_array()
                .unwrap()
                .iter()
                .any(|patch| patch["actions"]["automatic"]["available"] == true));
        }
    }

    #[test]
    fn scan_projects_the_dynamic_selection_with_full_fields() {
        let (_temp, params, _game, _archive, selection_id) = fixture();
        let scan = HostParams {
            host: params.clone(),
        };
        let result = execute(&RequestParams::Scan(scan), "test").unwrap();
        let patches = result["installs"][0]["patches"].as_array().unwrap();
        let dynamic = patches
            .iter()
            .find(|patch| patch["selection_id"] == selection_id.as_str())
            .expect("dynamic selection projected");
        assert_eq!(dynamic["release_id"], "source-kagura-cn-42");
        assert_eq!(dynamic["support_level"], "publisher_zip");
        assert_eq!(dynamic["actions"]["automatic"]["available"], true);
        assert!(dynamic["blockers"].as_array().unwrap().is_empty());
        assert_eq!(result["installs"][0]["patch_installed"], false);
        assert!(dynamic["compatibility"].is_string());
    }

    #[test]
    fn scan_projects_exe_release_id_without_masquerading_selection() {
        let temp = tempfile::tempdir().unwrap();
        let library = temp.path().join("Steam");
        let install = library.join("steamapps").join("common").join("Test");
        fs::create_dir_all(&install).unwrap();
        fs::write(
            library
                .join("steamapps")
                .join(format!("appmanifest_{APPID}.acf")),
            "\"AppState\" { \"appid\" \"42\" \"name\" \"Test\" \"installdir\" \"Test\" \
             \"buildid\" \"100\" \"StateFlags\" \"4\" \
             \"UserConfig\" { \"language\" \"schinese\" } \
             \"MountedConfig\" { \"language\" \"schinese\" } }",
        )
        .unwrap();
        let state = temp.path().join("state");
        let mut candidate = dynamic_candidate();
        candidate.mirrors[0].format = "exe".into();
        candidate.mirrors[0].url = "https://kaguraserver.com/a.exe".into();
        // Same-named second whitelisted mirror (the real kagura-cn v4 shape):
        // resolution must deterministically pick the first, not block.
        let mut second = candidate.mirrors[0].clone();
        second.url = "https://kaguragamespatch.com/a.exe".into();
        candidate.mirrors.push(second);
        candidate.format_reported = ArtifactFormat::Exe;
        candidate.format_observed = ArtifactFormat::Exe;
        let selection_id = installer::exe_resolve::exe_selection_id(&candidate).unwrap();
        let handle = sources::Sources::open(&state).unwrap();
        save_dynamic_match(&handle, candidate);
        let params = HostInputs {
            roots: vec![library],
            state_dir: Some(state),
            platform: Platform::Windows,
        };
        let result = execute(&RequestParams::Scan(HostParams { host: params }), "test").unwrap();
        let patches = result["installs"][0]["patches"].as_array().unwrap();
        let dynamic = patches
            .iter()
            .find(|patch| patch["selection_id"] == selection_id.as_str())
            .expect("exe selection projected");
        assert_eq!(dynamic["release_id"], "source-kagura-cn-42");
        assert_eq!(dynamic["support_level"], "publisher_exe");
        let blockers = dynamic["blockers"].as_array().unwrap();
        assert!(
            !blockers
                .iter()
                .any(|blocker| blocker == "exe_download_ambiguous"),
            "homogeneous mirrors must not block resolution: {blockers:?}"
        );
        assert_eq!(dynamic["actions"]["automatic"]["available"], true);
    }

    #[test]
    fn scan_allows_exe_demo_variant_for_static_extraction() {
        let temp = tempfile::tempdir().unwrap();
        let library = temp.path().join("Steam");
        let install = library.join("steamapps").join("common").join("Test");
        fs::create_dir_all(&install).unwrap();
        fs::write(
            library
                .join("steamapps")
                .join(format!("appmanifest_{APPID}.acf")),
            "\"AppState\" { \"appid\" \"42\" \"name\" \"Test\" \"installdir\" \"Test\" \
             \"buildid\" \"100\" \"StateFlags\" \"4\" \
             \"UserConfig\" { \"language\" \"schinese\" } \
             \"MountedConfig\" { \"language\" \"schinese\" } }",
        )
        .unwrap();
        let state = temp.path().join("state");
        let mut candidate = dynamic_candidate();
        candidate.variant = patchhub_core::sources::model::Variant::Demo;
        candidate.mirrors[0].format = "exe".into();
        candidate.mirrors[0].url = "https://kaguraserver.com/a.exe".into();
        candidate.format_reported = ArtifactFormat::Exe;
        candidate.format_observed = ArtifactFormat::Exe;
        // Variant describes the source; the chosen archive is still extractable.
        let selection_id = installer::exe_resolve::exe_selection_id(&candidate).unwrap();
        let handle = sources::Sources::open(&state).unwrap();
        save_dynamic_match(&handle, candidate);
        let params = HostInputs {
            roots: vec![library],
            state_dir: Some(state),
            platform: Platform::Windows,
        };
        let result = execute(&RequestParams::Scan(HostParams { host: params }), "test").unwrap();
        let patches = result["installs"][0]["patches"].as_array().unwrap();
        let dynamic = patches
            .iter()
            .find(|patch| patch["selection_id"] == selection_id.as_str())
            .expect("exe demo selection projected");
        assert_eq!(dynamic["release_id"], "source-kagura-cn-42");
        assert_eq!(dynamic["actions"]["automatic"]["available"], true);
        assert!(dynamic["blockers"].as_array().unwrap().is_empty());
    }

    #[test]
    fn preview_selection_is_read_only_and_reflects_a_committed_plan() {
        let (_temp, params, game, archive, selection_id) = fixture();
        let preview = PreviewParams {
            host: params.clone(),
            instance_id: game.instance_id.clone(),
            selection_id: Some(selection_id.clone()),
        };

        let read_only = execute(&RequestParams::Preview(preview.clone()), "preview").unwrap();
        assert_eq!(read_only["executable"], false);
        assert_eq!(read_only["selection_id"], selection_id.as_str());
        assert_eq!(read_only["release_id"], "source-kagura-cn-42");
        assert!(read_only["blockers"].as_array().unwrap().is_empty());
        assert!(read_only["changes"].as_array().unwrap().is_empty());
        assert!(!game.install_path.join("data.txt").exists());

        let state = params.state_dir.clone().unwrap();
        install_dynamic_committed(&state, &game, &archive, "source-kagura-cn-42");

        let after = execute(&RequestParams::Preview(preview.clone()), "preview").unwrap();
        let changes = after["changes"].as_array().unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0]["path"], "data.txt");
        assert_eq!(changes[0]["action"], "add");
    }

    #[test]
    fn outcome_reports_needs_recovery_explicitly() {
        let transaction = install::Transaction {
            transaction_id: "11111111-1111-1111-1111-111111111111".to_string(),
            plan_id: "11111111-1111-1111-1111-111111111111".to_string(),
            instance_id: "inst".to_string(),
            release_id: "source-kagura-cn-42".to_string(),
            state: "needs_recovery".to_string(),
            error: Some("recovery_conflict".to_string()),
            created_at: 1,
            updated_at: 2,
            has_replacements: true,
            selection_id: None,
            content_id: None,
            direct: false,
        };
        let value = serde_json::to_value(installer::outcome::InstallerOutcome::from_transaction(
            &transaction,
            Some("zip-selection-000000000000000000000000-42"),
            None,
        ))
        .unwrap();
        assert_eq!(value["state"], "needs_recovery");
        assert_eq!(value["recovery"]["required"], true);
        assert_eq!(value["content_id"], Value::Null);
        assert_eq!(
            value["selection_id"],
            "zip-selection-000000000000000000000000-42"
        );
    }
}
