//! Typed read-only scan and preview service. Inputs are frozen caller facts;
//! this module never discovers Steam again or opens a writable source/store.
use crate::{
    actions::{ActionBlocker, ActionBlockerCode, PatchActions},
    catalog::{self, PatchMatch, Platform, SupportLevel},
    detection,
    install::{self, TransactionSnapshot},
    installer::{self, resolve::MirrorKind},
    sources::{self, snapshot::SourceSnapshot},
    steam,
};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    fmt,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, ts_rs::TS, schemars::JsonSchema, serde::Deserialize,
)]
#[serde(deny_unknown_fields)]
pub struct DomainError {
    pub code: String,
    #[ts(optional = nullable)]
    pub detail: Option<String>,
}
impl DomainError {
    pub fn code(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            detail: None,
        }
    }
    pub fn new(code: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            detail: Some(detail.into()),
        }
    }

    /// Preserve recognized operation codes and keep free-form I/O text as detail.
    pub fn from_operation(error: impl fmt::Display) -> Self {
        let text = error.to_string();
        if !text.is_empty()
            && text.len() <= 128
            && text
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return Self::code(text);
        }
        for prefix in [
            "invalid_source_meta",
            "script_source_syntax_error",
            "script_source_runtime_error",
            "script_source_contract_error",
            "script_source_digest_mismatch",
            "unsupported_script_api_version",
            "journal_error",
            "invalid_zip",
            "zip_member",
            "file_changed",
            "recovery_conflict",
            "baseline_conflict",
        ] {
            if let Some(detail) = text.strip_prefix(prefix).and_then(|s| s.strip_prefix(':')) {
                return Self::new(prefix, detail);
            }
        }
        Self::new("io_error", text)
    }
}
impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.detail {
            Some(detail) => write!(f, "{}: {detail}", self.code),
            None => f.write_str(&self.code),
        }
    }
}
impl std::error::Error for DomainError {}
impl From<std::io::Error> for DomainError {
    fn from(error: std::io::Error) -> Self {
        if let Some(domain) = error
            .get_ref()
            .and_then(|error| error.downcast_ref::<Self>())
        {
            return domain.clone();
        }
        let text = error.to_string();
        if text.len() <= 128
            && text
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            Self::code(text)
        } else {
            Self::new("projection_read_failed", text)
        }
    }
}
#[derive(Debug, Clone, Serialize, ts_rs::TS, schemars::JsonSchema, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectionDiagnostic {
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub path: Option<PathBuf>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub instance_id: Option<String>,
}
#[derive(Debug, Clone)]
pub struct LinkCapability {
    pub available: bool,
    pub blockers: Vec<DomainError>,
}
#[derive(Debug, Clone)]
pub struct HostCapabilities {
    pub zip: LinkCapability,
    pub seven_zip: LinkCapability,
    pub exe: LinkCapability,
}
impl Default for HostCapabilities {
    fn default() -> Self {
        let available = LinkCapability {
            available: true,
            blockers: vec![],
        };
        Self {
            zip: available.clone(),
            seven_zip: available.clone(),
            exe: available,
        }
    }
}
pub struct ProjectionInputs<'a> {
    pub steam: &'a steam::ScanReport,
    pub sources: Option<&'a SourceSnapshot>,
    pub transactions: &'a TransactionSnapshot,
    pub roots: &'a [PathBuf],
    pub now: u64,
    pub platform: Platform,
    pub capabilities: &'a HostCapabilities,
    pub cancel: &'a AtomicBool,
}
pub struct ProjectionState {
    pub transactions: TransactionSnapshot,
    pub sources: Option<SourceSnapshot>,
}

impl ProjectionState {
    pub fn load_ro(
        state_dir: Option<&std::path::Path>,
        steam: &steam::ScanReport,
        now: u64,
    ) -> Result<Self, DomainError> {
        let Some(state_dir) = state_dir else {
            return Ok(Self {
                transactions: TransactionSnapshot::default(),
                sources: None,
            });
        };
        let transactions =
            TransactionSnapshot::load_ro(state_dir, steam).map_err(DomainError::from_operation)?;
        let queries: Vec<_> = steam
            .installs
            .iter()
            .map(sources::GameQuery::from)
            .collect();
        let sources =
            SourceSnapshot::load(state_dir, &queries, now).map_err(DomainError::from_operation)?;
        Ok(Self {
            transactions,
            sources,
        })
    }
}
#[derive(Debug, Clone, Copy, Serialize, ts_rs::TS, schemars::JsonSchema, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchStatus {
    Matched,
    NoMatch,
}
#[derive(Debug, Serialize, ts_rs::TS, schemars::JsonSchema, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanReport {
    pub platform: Platform,
    pub roots: Vec<PathBuf>,
    /// Steam interface language by canonical install root, including roots with no localized names.
    pub steam_languages: std::collections::BTreeMap<PathBuf, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub settings_revision: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub sources: Option<Vec<sources::SourceSummary>>,
    pub installs: Vec<InstanceProjection>,
    pub pending_match_instances: Vec<String>,
    pub diagnostics: Vec<ProjectionDiagnostic>,
}
#[derive(Debug, Serialize, ts_rs::TS, schemars::JsonSchema, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceProjection {
    pub game: steam::GameInstall,
    pub match_status: MatchStatus,
    pub patches: Vec<PatchMatch>,
    pub patch_installed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub sources: Option<Vec<sources::GameSourceSummary>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub matches: Option<Vec<sources::SourceMatch>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub discovery: Option<sources::GameDiscovery>,
    pub diagnostics: Vec<ProjectionDiagnostic>,
}
#[derive(Debug, Clone)]
pub enum PreviewTarget {
    PublisherZipSelection(String),
    Publisher7zSelection(String),
    PublisherExeSelection(String),
}
#[derive(Debug, Clone)]
pub struct PreviewRequest {
    pub instance_id: String,
    pub target: PreviewTarget,
}
#[derive(Debug, Serialize, ts_rs::TS, schemars::JsonSchema, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposedChange {
    pub path: String,
    pub action: String,
    pub baseline_matches: Option<bool>,
    pub actual_sha256: Option<String>,
}
#[derive(Debug, Serialize, ts_rs::TS, schemars::JsonSchema, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewReport {
    pub instance_id: String,
    pub release_id: Option<String>,
    pub selection_id: Option<String>,
    #[ts(type = "false")]
    pub executable: bool,
    pub blockers: Vec<String>,
    pub changes: Vec<ProposedChange>,
    pub diagnostics: Vec<ProjectionDiagnostic>,
}
fn check_cancel(inputs: &ProjectionInputs<'_>) -> Result<(), DomainError> {
    if inputs.cancel.load(Ordering::Relaxed) {
        Err(DomainError::code("cancelled"))
    } else {
        Ok(())
    }
}
fn validate(inputs: &ProjectionInputs<'_>) -> Result<(), DomainError> {
    check_cancel(inputs)?;
    if inputs.roots.len() > 32 {
        return Err(DomainError::code("too_many_roots"));
    }
    if let Some(root) = inputs.transactions.state_root() {
        install::validate_projection_state(root, &inputs.steam.installs)?;
    }
    if let Some(snapshot) = inputs.sources {
        if snapshot.now_unix() != inputs.now {
            return Err(DomainError::code("invalid_snapshot_time"));
        }
        if inputs.transactions.state_root() != Some(snapshot.state_root()) {
            install::validate_projection_state(snapshot.state_root(), &inputs.steam.installs)?;
        }
    }
    Ok(())
}
fn check_instance_id(id: &str) -> Result<(), DomainError> {
    if id.is_empty() || id.chars().any(char::is_control) {
        return Err(DomainError::code("invalid_instance_id"));
    }
    Ok(())
}
fn game<'a>(
    inputs: &'a ProjectionInputs<'_>,
    id: &str,
) -> Result<&'a steam::GameInstall, DomainError> {
    check_instance_id(id)?;
    inputs
        .steam
        .installs
        .iter()
        .find(|game| game.instance_id == id)
        .ok_or_else(|| DomainError::code("instance_not_found"))
}
fn diagnostics(inputs: &ProjectionInputs<'_>) -> Vec<ProjectionDiagnostic> {
    let entry = |code: &String, path: &PathBuf, message: &String| ProjectionDiagnostic {
        code: code.clone(),
        path: Some(path.clone()),
        message: message.clone(),
        instance_id: None,
    };
    inputs
        .steam
        .diagnostics
        .iter()
        .map(|d| entry(&d.code, &d.path, &d.message))
        .chain(
            inputs
                .transactions
                .diagnostics()
                .iter()
                .map(|d| entry(&d.code, &d.path, &d.message)),
        )
        .chain(
            inputs
                .sources
                .into_iter()
                .flat_map(|snapshot| snapshot.diagnostics())
                .map(|d| ProjectionDiagnostic {
                    code: d.code.clone(),
                    path: None,
                    message: d.detail.clone().unwrap_or_default(),
                    instance_id: None,
                }),
        )
        .collect()
}
pub fn scan(inputs: ProjectionInputs<'_>) -> Result<ScanReport, DomainError> {
    validate(&inputs)?;
    let ids: Vec<_> = inputs
        .steam
        .installs
        .iter()
        .map(|g| g.instance_id.clone())
        .collect();
    let installs = project_batch_impl(&inputs, &ids)?;
    let mut report = ScanReport {
        platform: inputs.platform,
        roots: inputs.roots.to_vec(),
        steam_languages: inputs.steam.steam_languages.clone(),
        settings_revision: inputs.sources.map(|s| s.settings_revision()),
        sources: inputs.sources.map(|s| s.registry().list_sources()),
        installs,
        pending_match_instances: Vec::new(),
        diagnostics: diagnostics(&inputs),
    };
    report.pending_match_instances = sources::schedule::pending_match_instances(&report);
    Ok(report)
}
pub fn project_batch(
    inputs: &ProjectionInputs<'_>,
    instances: &[String],
) -> Result<Vec<InstanceProjection>, DomainError> {
    validate(inputs)?;
    project_batch_impl(inputs, instances)
}
fn project_batch_impl(
    inputs: &ProjectionInputs<'_>,
    instances: &[String],
) -> Result<Vec<InstanceProjection>, DomainError> {
    let by_id: HashMap<_, _> = inputs
        .steam
        .installs
        .iter()
        .rev()
        .map(|g| (g.instance_id.as_str(), g))
        .collect();
    let mut seen = HashSet::new();
    instances
        .iter()
        .filter(|id| seen.insert(id.as_str()))
        .map(|id| {
            check_instance_id(id)?;
            let game = by_id
                .get(id.as_str())
                .ok_or_else(|| DomainError::code("instance_not_found"))?;
            project_instance_impl(inputs, game)
        })
        .collect()
}
pub fn project_instance(
    inputs: &ProjectionInputs<'_>,
    instance_id: &str,
) -> Result<InstanceProjection, DomainError> {
    validate(inputs)?;
    project_instance_impl(inputs, game(inputs, instance_id)?)
}
fn project_instance_impl(
    inputs: &ProjectionInputs<'_>,
    game: &steam::GameInstall,
) -> Result<InstanceProjection, DomainError> {
    let mut patches = Vec::<PatchMatch>::new();
    let mut diagnostics = vec![];
    let instance_blockers = instance_action_blockers(game, inputs.cancel);
    let (source_summaries, matches, discovery) = if let Some(snapshot) = inputs.sources {
        let registry = snapshot.registry();
        let query = sources::GameQuery::from(game);
        let candidates = registry.dynamic_zip_candidates(&query);
        let mut choices = Vec::new();
        for candidate in &candidates {
            let (automatic, kind) = if candidate.mirrors.iter().any(|m| m.format == "zip") {
                (installer::zip_selection_id(candidate), MirrorKind::Zip)
            } else if candidate.mirrors.iter().any(|m| m.format == "7z") {
                (
                    installer::sevenz_selection_id(candidate),
                    MirrorKind::SevenZip,
                )
            } else {
                (
                    installer::exe_resolve::exe_selection_id(candidate),
                    MirrorKind::Exe,
                )
            };
            let usable = if let Some(id) = automatic {
                let usable =
                    installer::resolve::resolve_selection(registry, &query, &id, kind).is_ok();
                choices.push((candidate, id, false));
                usable
            } else {
                false
            };
            let archive_count = candidate
                .mirrors
                .iter()
                .filter(|m| MirrorKind::from_format(&m.format).is_some())
                .count();
            if !usable || archive_count > 1 {
                choices.extend(
                    candidate
                        .mirrors
                        .iter()
                        .filter_map(|mirror| {
                            installer::manual_selection::selection_id(candidate, &query, mirror)
                        })
                        .map(|id| (candidate, id, true)),
                );
            }
        }
        for (candidate, selection_id, manual) in choices {
            check_cancel(inputs)?;
            let release_id =
                installer::resolve::source_release_id_from_source(&candidate.source_id, game.appid);
            if patches
                .iter()
                .any(|p| p.selection_id.as_deref() == Some(&selection_id))
            {
                continue;
            }
            let (format, _) = selection_id
                .split_once('-')
                .expect("generated selection id");
            let kind = MirrorKind::from_format(format).expect("generated selection format");
            let mut blockers =
                installer::resolve::source_admission_blockers(registry, candidate, game.appid);
            // Resolve the exact selection, including URL and mirror ambiguity.
            // Admission alone does not prove a usable automatic input.
            let resolved = if manual {
                installer::manual_selection::resolve(registry, &query, &selection_id, kind.format())
            } else {
                installer::resolve::resolve_selection(registry, &query, &selection_id, kind)
            };
            let mut automatic = instance_blockers.clone();
            automatic.extend(
                blockers
                    .iter()
                    .map(|code| ActionBlocker::from_domain(&DomainError::code(code))),
            );
            let download_url = match resolved {
                Ok(resolved) => Some(resolved.download_url),
                Err(error) => {
                    blockers.push(error.code.clone());
                    automatic.push(ActionBlocker::from_domain(&error));
                    None
                }
            };
            let download_label = download_url
                .as_ref()
                .and_then(|url| candidate.mirrors.iter().find(|m| &m.url == url))
                .and_then(|m| m.label.clone());
            let (link, support_level) = match kind {
                MirrorKind::Zip => (&inputs.capabilities.zip, SupportLevel::PublisherZip),
                MirrorKind::SevenZip => (&inputs.capabilities.seven_zip, SupportLevel::Publisher7z),
                MirrorKind::Exe => (&inputs.capabilities.exe, SupportLevel::PublisherExe),
            };
            let capability = capability_blockers(link);
            blockers.extend(capability.iter().map(|b| {
                serde_json::to_value(b.code)
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .to_owned()
            }));
            automatic.extend(capability);
            let receipt = receipt_evidence(inputs, game, &release_id, Some(&selection_id));
            let actions = PatchActions::evaluate(automatic, receipt);
            patches.push(PatchMatch {
                download_url,
                download_label,
                source_id: Some(candidate.source_id.clone()),
                candidate_id: Some(candidate.candidate_id.clone()),
                release_id,
                selection_id: Some(selection_id),
                name: candidate.patch_title.clone(),
                source_page: candidate.source_page.clone(),
                support_level,
                actions,
                compatibility: if manual {
                    "manual_selection_required"
                } else {
                    "archive_extraction"
                }
                .into(),
                blockers,
            });
        }
        (
            Some(registry.list_game_sources(&query)),
            Some(registry.matches(&query, false)),
            Some(registry.cached_discovery(&query)),
        )
    } else {
        (
            None,
            None,
            inputs
                .transactions
                .state_root()
                .map(|_| sources::GameDiscovery::pending()),
        )
    };
    check_cancel(inputs)?;
    let patch_installed = project_installation(game, inputs.transactions, &mut diagnostics);
    Ok(InstanceProjection {
        game: game.clone(),
        match_status: if patches.is_empty() {
            MatchStatus::NoMatch
        } else {
            MatchStatus::Matched
        },
        patches,
        patch_installed,
        sources: source_summaries,
        matches,
        discovery,
        diagnostics,
    })
}
fn project_installation(
    game: &steam::GameInstall,
    snapshot: &TransactionSnapshot,
    diagnostics: &mut Vec<ProjectionDiagnostic>,
) -> bool {
    let (code, message) = match snapshot.current_commit(&game.instance_id) {
        Ok(Some(transaction)) => match transaction_plan(snapshot, game, transaction) {
            Some(plan) if !plan.changes.is_empty() => return true,
            Some(plan) => ("committed_plan_empty", &plan.plan_id),
            None => ("committed_plan_unreadable", &game.instance_id),
        },
        Ok(None) => return false,
        Err(code) => (code, &game.instance_id),
    };
    diagnostics.push(ProjectionDiagnostic {
        code: code.into(),
        path: None,
        message: message.clone(),
        instance_id: Some(game.instance_id.clone()),
    });
    false
}

// A current committed receipt remains display evidence when its plan is
// unreadable. Ownership and strict reinstall still require a complete plan.
fn receipt_evidence(
    inputs: &ProjectionInputs<'_>,
    game: &steam::GameInstall,
    release: &str,
    selection: Option<&str>,
) -> bool {
    inputs
        .transactions
        .transactions()
        .iter()
        .any(|t| matches_receipt(t, game, release, selection))
}

fn matches_receipt(
    transaction: &install::Transaction,
    game: &steam::GameInstall,
    release: &str,
    selection: Option<&str>,
) -> bool {
    transaction.instance_id == game.instance_id
        && transaction.state == "committed"
        && (transaction.release_id == release
            || selection.is_some_and(|s| transaction.selection_id.as_deref() == Some(s)))
}

fn capability_blockers(link: &LinkCapability) -> Vec<ActionBlocker> {
    let mut blockers: Vec<_> = link
        .blockers
        .iter()
        .map(ActionBlocker::from_domain)
        .collect();
    if !link.available && blockers.is_empty() {
        blockers.push(ActionBlocker::new(
            ActionBlockerCode::SourceRequiresGuidance,
            "runtime_unavailable",
        ));
    }
    blockers
}
fn instance_action_blockers(game: &steam::GameInstall, cancel: &AtomicBool) -> Vec<ActionBlocker> {
    detection::validate_game_boundary(game, cancel)
        .err()
        .map(|e| ActionBlocker::new(ActionBlockerCode::GameNotReady, e.to_string()))
        .into_iter()
        .collect()
}
fn latest_plan<'a>(
    inputs: &'a ProjectionInputs<'_>,
    game: &steam::GameInstall,
    release: &str,
    selection: Option<&str>,
) -> Option<&'a install::InstallPlan> {
    if !inputs.transactions.receipts_complete() {
        return None;
    }
    let transaction = inputs
        .transactions
        .transactions()
        .iter()
        .filter(|t| matches_receipt(t, game, release, selection))
        .max_by_key(|t| (t.updated_at, &t.transaction_id))?;
    transaction_plan(inputs.transactions, game, transaction)
}
fn transaction_plan<'a>(
    snapshot: &'a TransactionSnapshot,
    game: &steam::GameInstall,
    transaction: &install::Transaction,
) -> Option<&'a install::InstallPlan> {
    snapshot.plan(&transaction.plan_id).filter(|p| {
        p.plan_id == transaction.plan_id
            && p.release_id == transaction.release_id
            && p.instance_id == game.instance_id
            && p.install.instance_id == game.instance_id
            && p.install.appid == game.appid
            && p.install.install_path == game.install_path
            && p.install.library_path == game.library_path
    })
}
pub fn preview(
    inputs: &ProjectionInputs<'_>,
    request: PreviewRequest,
) -> Result<PreviewReport, DomainError> {
    validate(inputs)?;
    let game = game(inputs, &request.instance_id)?;
    let mut report = PreviewReport {
        instance_id: game.instance_id.clone(),
        release_id: None,
        selection_id: None,
        executable: false,
        blockers: vec![],
        changes: vec![],
        diagnostics: diagnostics(inputs),
    };
    match request.target {
        target @ (PreviewTarget::PublisherZipSelection(_)
        | PreviewTarget::Publisher7zSelection(_)) => {
            let (id, appid, kind) = match target {
                PreviewTarget::PublisherZipSelection(id) => {
                    let appid = installer::parse_zip_selection_id(&id);
                    (id, appid, MirrorKind::Zip)
                }
                PreviewTarget::Publisher7zSelection(id) => {
                    let appid = installer::parse_7z_selection_id(&id);
                    (id, appid, MirrorKind::SevenZip)
                }
                _ => unreachable!(),
            };
            if appid.is_none() {
                return Err(DomainError::code("invalid_selection_id"));
            }
            report.selection_id = Some(id.clone());
            let Some(snapshot) = inputs.sources else {
                report.blockers.push("selection_not_found".into());
                return Ok(report);
            };
            match installer::resolve::resolve_selection(
                snapshot.registry(),
                &sources::GameQuery::from(game),
                &id,
                kind,
            ) {
                Ok(selection) => {
                    report.release_id = Some(selection.release_id.clone());
                    if let Some(plan) = latest_plan(inputs, game, &selection.release_id, Some(&id))
                    {
                        if plan.changes.is_empty() {
                            report.diagnostics.push(ProjectionDiagnostic {
                                code: "committed_plan_empty".into(),
                                path: None,
                                message: plan.plan_id.clone(),
                                instance_id: Some(game.instance_id.clone()),
                            });
                        } else {
                            for change in &plan.changes {
                                match catalog::relative_path(&change.path) {
                                    Ok(_) => report.changes.push(ProposedChange {
                                        path: change.path.clone(),
                                        action: change.action.clone(),
                                        baseline_matches: None,
                                        actual_sha256: None,
                                    }),
                                    Err(error) => report.diagnostics.push(ProjectionDiagnostic {
                                        code: "committed_plan_unsafe".into(),
                                        path: Some(PathBuf::from(&change.path)),
                                        message: error.to_string(),
                                        instance_id: Some(game.instance_id.clone()),
                                    }),
                                }
                            }
                        }
                    } else if receipt_evidence(inputs, game, &selection.release_id, Some(&id)) {
                        report.diagnostics.push(ProjectionDiagnostic {
                            code: "committed_plan_unreadable".into(),
                            path: None,
                            message: selection.release_id,
                            instance_id: Some(game.instance_id.clone()),
                        });
                    }
                }
                Err(error) => report.blockers.push(error.code),
            }
        }
        PreviewTarget::PublisherExeSelection(id) => {
            if installer::exe_resolve::parse_exe_selection_id(&id).is_none() {
                return Err(DomainError::code("invalid_selection_id"));
            }
            let snapshot = inputs
                .sources
                .ok_or_else(|| DomainError::code("selection_not_found"))?;
            installer::exe_resolve::resolve_exe(
                snapshot.registry(),
                &sources::GameQuery::from(game),
                &id,
            )?;
            report.selection_id = Some(id);
        }
    }
    check_cancel(inputs)?;
    Ok(report)
}
