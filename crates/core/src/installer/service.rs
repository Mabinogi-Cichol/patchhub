//! Validated public installation boundary. Recipes and game paths are never caller inputs.
use super::{
    outcome::{
        CancellationCause, CleanupErrorCode, CleanupFailure, CleanupResult, CleanupStatus,
        InstallerOutcome,
    },
    InstallerPaths, Transport,
};
use crate::{
    catalog::Platform,
    install::{self, InstallOperation},
    operation,
    projection::DomainError,
    sources, steam,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

fn checked(value: &str, max: usize, code: &str) -> Result<String, DomainError> {
    if value.is_empty() || value.len() > max || value.chars().any(char::is_control) {
        return Err(DomainError::code(code));
    }
    Ok(value.to_owned())
}
macro_rules! identity {
    ($name:ident,$max:expr,$code:literal) => {
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct $name(String);
        impl $name {
            pub fn new(value: &str) -> Result<Self, DomainError> {
                Ok(Self(checked(value, $max, $code)?))
            }
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}
identity!(RequestId, 128, "invalid_request_id");
/// Steam identity includes both complete paths; never hash or truncate durable IDs.
pub const MAX_INSTANCE_ID_BYTES: usize = 16 * 1024;
identity!(InstanceId, MAX_INSTANCE_ID_BYTES, "invalid_instance_id");
identity!(PlanId, 256, "invalid_plan_id");
#[derive(Debug, Clone)]
pub struct ZipSelectionId(String);
impl ZipSelectionId {
    pub fn new(value: &str) -> Result<Self, DomainError> {
        checked(value, 256, "invalid_selection_id")?;
        super::resolve::parse_zip_selection_id(value)
            .ok_or_else(|| DomainError::code("invalid_selection_id"))?;
        Ok(Self(value.to_owned()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
#[derive(Debug, Clone)]
pub struct SevenZipSelectionId(String);
impl SevenZipSelectionId {
    pub fn new(value: &str) -> Result<Self, DomainError> {
        checked(value, 256, "invalid_selection_id")?;
        super::resolve::parse_7z_selection_id(value)
            .ok_or_else(|| DomainError::code("invalid_selection_id"))?;
        Ok(Self(value.to_owned()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
#[derive(Debug, Clone)]
pub struct ExeSelectionId(String);
impl ExeSelectionId {
    pub fn new(value: &str) -> Result<Self, DomainError> {
        checked(value, 256, "invalid_selection_id")?;
        if super::exe_resolve::parse_exe_selection_id(value).is_none() {
            return Err(DomainError::code("invalid_selection_id"));
        }
        Ok(Self(value.to_owned()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct ManualDownloadInput {
    pub source_id: String,
    pub candidate_id: String,
    pub url: String,
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct LocalArchiveInput {
    pub upload_id: String,
    pub format: LocalArchiveFormat,
}
impl LocalArchiveInput {
    pub fn validate(&self) -> Result<(), DomainError> {
        let id = uuid::Uuid::parse_str(&self.upload_id)
            .map_err(|_| DomainError::code("invalid_upload_id"))?;
        if id.get_version() != Some(uuid::Version::Random)
            || id.get_variant() != uuid::Variant::RFC4122
            || id.hyphenated().to_string() != self.upload_id
        {
            return Err(DomainError::code("invalid_upload_id"));
        }
        Ok(())
    }
}
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
    ts_rs::TS,
)]
#[serde(rename_all = "snake_case")]
pub enum LocalArchiveFormat {
    Exe,
    Zip,
    #[serde(rename = "7z")]
    SevenZip,
}
impl LocalArchiveFormat {
    fn extension(self) -> &'static str {
        match self {
            Self::Exe => "exe",
            Self::Zip => "zip",
            Self::SevenZip => "7z",
        }
    }
}
#[derive(Debug, Clone)]
pub enum InstallTarget {
    LocalArchive { input: LocalArchiveInput },
    ManualDownload { input: ManualDownloadInput },
    PublisherZipSelection { selection_id: ZipSelectionId },
    Publisher7zSelection { selection_id: SevenZipSelectionId },
    PublisherExeSelection { selection_id: ExeSelectionId },
}
#[derive(
    Debug,
    Default,
    Clone,
    Copy,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
    ts_rs::TS,
)]
#[serde(rename_all = "snake_case")]
pub enum CleanupPolicy {
    #[default]
    Disabled,
    AfterCommit,
}
pub struct InstallRequest {
    pub request_id: RequestId,
    pub instance_id: InstanceId,
    pub operation: InstallOperation,
    pub target: InstallTarget,
    pub cleanup_policy: CleanupPolicy,
}

/// Only trusted Steam roots and a single state root are stored. Every write re-reads them.
#[derive(Debug)]
pub struct ValidatedHostContext {
    state: PathBuf,
    roots: Vec<PathBuf>,
    platform: Platform,
    paths: InstallerPaths,
}
impl ValidatedHostContext {
    pub fn new(state: &Path, roots: &[PathBuf], platform: Platform) -> Result<Self, DomainError> {
        if roots.len() > 32 {
            return Err(DomainError::code("too_many_roots"));
        }
        let actual = if cfg!(windows) {
            Platform::Windows
        } else {
            Platform::Steamos
        };
        if platform != actual {
            return Err(DomainError::code("platform_mismatch"));
        }
        let state = std::path::absolute(state)?;
        let roots = if roots.is_empty() {
            steam::discover_roots()
        } else {
            roots.to_vec()
        };
        let report = steam::scan(&roots);
        install::validate_projection_state(&state, &report.installs)?;
        let paths = InstallerPaths::new(&state);
        Ok(Self {
            state,
            roots,
            platform,
            paths,
        })
    }
    pub fn state_dir(&self) -> &Path {
        &self.state
    }
    pub fn installer_paths(&self) -> &InstallerPaths {
        &self.paths
    }
    pub fn platform(&self) -> Platform {
        self.platform
    }
    pub fn ensure_write_identity(&self) -> Result<(), DomainError> {
        if let Some(code) = super::host_identity_blocker() {
            Err(DomainError::code(code))
        } else {
            Ok(())
        }
    }
    pub(crate) fn refresh(&self) -> Result<steam::ScanReport, DomainError> {
        self.ensure_write_identity()?;
        self.refresh_ro()
    }
    pub(crate) fn refresh_ro(&self) -> Result<steam::ScanReport, DomainError> {
        let report = steam::scan(&self.roots);
        install::validate_projection_state(&self.state, &report.installs)?;
        install::validate_projection_state(self.paths.root(), &report.installs)?;
        Ok(report)
    }
}
pub trait TaskLease: Sync {
    fn cancelled(&self) -> bool;
    fn cancellation_cause(&self) -> Option<CancellationCause>;
}
pub struct InstallerDeps<'a> {
    pub host: &'a ValidatedHostContext,
    pub transport: &'a dyn Transport,
    pub control: &'a dyn TaskLease,
    pub emit: &'a mut dyn FnMut(operation::Progress),
}
pub fn install(
    request: InstallRequest,
    deps: InstallerDeps<'_>,
) -> Result<InstallerOutcome, DomainError> {
    let report = deps.host.refresh()?;
    let game = report
        .installs
        .iter()
        .find(|game| game.instance_id == request.instance_id.as_str())
        .ok_or_else(|| DomainError::code("instance_not_found"))?;
    let reason = || {
        deps.control.cancellation_cause().or_else(|| {
            deps.control
                .cancelled()
                .then_some(CancellationCause::UserCancelled)
        })
    };
    let cancel = Arc::new(AtomicBool::new(deps.control.cancelled()));
    let done = AtomicBool::new(false);
    let paths = &deps.host.paths;
    let cache_guard = super::cache_lock::CacheLock::shared(deps.host)?;
    let initialization_warning = super::init_atomic(paths)
        .err()
        .map(|error| format!("history_initialization_failed: {error}"));
    (deps.emit)(operation::Progress {
        stage: "planning".into(),
        ..Default::default()
    });
    let mut execution = std::thread::scope(|scope| {
        let control = deps.control;
        let flag = cancel.clone();
        let done = &done;
        scope.spawn(move || {
            while !done.load(Ordering::Acquire) {
                if control.cancelled() {
                    flag.store(true, Ordering::Release);
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        struct Finish<'a>(&'a AtomicBool);
        impl Drop for Finish<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
            }
        }
        let _finish = Finish(done);
        use super::{orchestrator::ArchiveKind, resolve::MirrorKind};
        let execute = |selection: Option<&super::ResolvedZipCandidate>, acquired, kind| {
            super::orchestrator::execute_archive(
                super::orchestrator::ArchiveInstallInputs {
                    game,
                    selection,
                    operation: request.operation,
                    request_id: request.request_id.as_str(),
                },
                super::ZipInstallDeps {
                    paths,
                    transport: deps.transport,
                    cancel: &cancel,
                    cancel_reason: &reason,
                },
                acquired,
                kind,
            )
        };
        operation::with_cancel(cancel.clone(), || match &request.target {
            InstallTarget::LocalArchive { input } => {
                input.validate()?;
                let path = deps
                    .host
                    .state_dir()
                    .join("host-v3/remote-uploads")
                    .join(format!("{}.{}", input.upload_id, input.format.extension()));
                if !super::archive_recipe::no_links(&path)
                    || !std::fs::symlink_metadata(&path)?.is_file()
                {
                    return Err(DomainError::code("local_archive_not_regular"));
                }
                let acquired =
                    super::acquire::local_archive(&path, input.format.extension(), &cancel)
                        .map_err(|error| {
                            if matches!(
                                error.to_string().as_str(),
                                "download_cancelled" | "task_cancelled"
                            ) {
                                DomainError::code("cancelled")
                            } else {
                                DomainError::new("local_archive_invalid", error.to_string())
                            }
                        })?;
                let kind = match input.format {
                    LocalArchiveFormat::Zip => ArchiveKind::Zip,
                    LocalArchiveFormat::SevenZip => ArchiveKind::SevenZip,
                    LocalArchiveFormat::Exe => ArchiveKind::Exe,
                };
                execute(None, Some(acquired), kind)
            }
            InstallTarget::ManualDownload { input } => {
                let source = sources::Sources::open(deps.host.state_dir())?;
                let selection = super::manual_selection::resolve_download(
                    source.registry(),
                    &sources::GameQuery::from(game),
                    input,
                )
                .map_err(|e| DomainError::code(e.code))?;
                let mut warnings = Vec::new();
                let claim = super::orchestrator::claim_request(
                    paths,
                    request.request_id.as_str(),
                    &mut warnings,
                )?;
                let binding = super::orchestrator::request_binding(
                    &game.instance_id,
                    Some(&selection.selection_id),
                    None,
                    request.operation,
                    None,
                );
                if let Some(transaction) = super::orchestrator::begin_extraction_request(
                    paths,
                    request.request_id.as_str(),
                    &binding,
                    &mut warnings,
                )? {
                    return Ok(super::InstallExecution::replay(transaction));
                }
                operation::stage("connecting", None, None);
                let mut acquired = super::acquire::acquire_manual_with(
                    deps.transport,
                    &selection.download_url,
                    paths,
                    &cancel,
                )
                .map_err(super::orchestrator::map_download_error)?;
                acquired.warnings.extend(warnings);
                drop(claim);
                let kind = match acquired.format.as_str() {
                    "zip" => ArchiveKind::Zip,
                    "7z" => ArchiveKind::SevenZip,
                    "exe" => ArchiveKind::Exe,
                    _ => unreachable!(),
                };
                execute(Some(&selection), Some(acquired), kind)
            }
            InstallTarget::PublisherZipSelection { .. }
            | InstallTarget::Publisher7zSelection { .. }
            | InstallTarget::PublisherExeSelection { .. } => {
                let (selection_id, mirror, archive) = match &request.target {
                    InstallTarget::PublisherExeSelection { selection_id } => {
                        (selection_id.as_str(), MirrorKind::Exe, ArchiveKind::Exe)
                    }
                    InstallTarget::PublisherZipSelection { selection_id } => {
                        (selection_id.as_str(), MirrorKind::Zip, ArchiveKind::Zip)
                    }
                    InstallTarget::Publisher7zSelection { selection_id } => (
                        selection_id.as_str(),
                        MirrorKind::SevenZip,
                        ArchiveKind::SevenZip,
                    ),
                    _ => unreachable!(),
                };
                let source = sources::Sources::open(deps.host.state_dir())?;
                let selection = super::resolve::resolve_selection(
                    source.registry(),
                    &sources::GameQuery::from(game),
                    selection_id,
                    mirror,
                )
                .map_err(|e| DomainError::code(e.code))?;
                execute(Some(&selection), None, archive)
            }
        })
    })
    .map_err(|error| {
        if matches!(
            error.code.as_str(),
            "cancelled" | "task_cancelled" | "download_cancelled"
        ) {
            DomainError::new("cancelled", error.code)
        } else {
            error
        }
    })?;
    if let Some(warning) = initialization_warning {
        super::orchestrator::append_warning(&mut execution.transaction, warning);
    }
    let mut outcome = InstallerOutcome::from_transaction(&execution.transaction, None, None);
    // Never upgrade a shared lock. The route's task/request owners are gone here.
    drop(cache_guard);
    if !matches!(request.target, InstallTarget::LocalArchive { .. })
        && request.cleanup_policy == CleanupPolicy::AfterCommit
        && !execution.replayed
        && execution.transaction.state == "committed"
    {
        operation::stage("cleanup", None, None);
        (deps.emit)(operation::Progress {
            stage: "cleanup".into(),
            ..Default::default()
        });
        outcome.cleanup = super::cache::CacheService::new(deps.host)
            .cleanup()
            .unwrap_or_else(|error| {
                let busy = error.code == "installer_busy";
                CleanupResult {
                    status: if busy {
                        CleanupStatus::Busy
                    } else {
                        CleanupStatus::Failed
                    },
                    performed: false,
                    removed_bytes: 0,
                    failures: vec![CleanupFailure {
                        code: if busy {
                            CleanupErrorCode::InstallerBusy
                        } else {
                            CleanupErrorCode::CleanupFailed
                        },
                        detail: Some(error.code),
                    }],
                }
            });
    }
    (deps.emit)(operation::Progress {
        stage: "finalizing".into(),
        ..Default::default()
    });
    Ok(outcome)
}
fn validate_saved_plan(
    report: &steam::ScanReport,
    plan: &install::InstallPlan,
) -> Result<(), DomainError> {
    let game = report
        .installs
        .iter()
        .find(|game| game.instance_id == plan.instance_id)
        .ok_or_else(|| DomainError::code("recovery_instance_not_found"))?;
    if plan.install.instance_id != game.instance_id
        || plan.install.appid != game.appid
        || plan.install.install_path != game.install_path
        || plan.install.library_path != game.library_path
    {
        return Err(DomainError::code("recovery_instance_mismatch"));
    }
    Ok(())
}
pub fn recover(host: &ValidatedHostContext) -> Result<Vec<install::Transaction>, DomainError> {
    host.refresh()?;
    // A missing/empty journal stays read-only: there is no lifecycle write to guard.
    if install::list_transactions_at(host.paths.root())?.is_empty() {
        return Ok(Vec::new());
    }
    let _cache_guard = super::cache_lock::CacheLock::shared(host)?;
    install::recover_interrupted_direct(host.paths.root()).map_err(Into::into)
}
pub fn discard_plan(
    host: &ValidatedHostContext,
    id: &PlanId,
) -> Result<install::Transaction, DomainError> {
    host.refresh()?;
    install::get_plan_ro(host.paths.root(), id.as_str())?;
    let cache_guard = super::cache_lock::CacheLock::shared(host)?;
    install::discard_plan_checked_at(host.paths.root(), id.as_str(), |plan| {
        cache_guard
            .validate()
            .map_err(|error| std::io::Error::other(error.code))?;
        let report = host
            .refresh()
            .map_err(|error| std::io::Error::other(error.code))?;
        validate_saved_plan(&report, plan).map_err(|error| std::io::Error::other(error.code))
    })
    .map_err(Into::into)
}
