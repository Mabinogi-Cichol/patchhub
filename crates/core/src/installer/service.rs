//! Validated public installation boundary. Recipes and game paths are never caller inputs.
use super::{
    outcome::{
        CancellationCause, CleanupErrorCode, CleanupFailure, CleanupResult, CleanupStatus,
        InstallerOutcome,
    },
    InstallerPaths, Transport, WorkerRuntime,
};
use crate::{
    catalog::Platform,
    install::{self, InstallOperation},
    operation,
    projection::{query, DomainError},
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
}
impl LocalArchiveFormat {
    fn extension(self) -> &'static str {
        match self {
            Self::Exe => "exe",
            Self::Zip => "zip",
        }
    }
}
#[derive(Debug, Clone)]
pub enum InstallTarget {
    LocalArchive { input: LocalArchiveInput },
    ManualDownload { input: ManualDownloadInput },
    PublisherZipSelection { selection_id: ZipSelectionId },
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
    pub worker: Option<&'a WorkerRuntime>,
    pub control: &'a dyn TaskLease,
    pub emit: &'a mut dyn FnMut(operation::Progress),
}
fn task_error(e: super::ZipTaskError) -> DomainError {
    match e.detail {
        Some(detail) => DomainError::new(e.code, detail),
        None => DomainError::code(e.code),
    }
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
        let execute = |selection: Option<&super::ResolvedZipCandidate>, acquired, exe| {
            let kind = if exe {
                super::orchestrator::ArchiveKind::Exe(
                    deps.worker
                        .ok_or_else(|| DomainError::code("bundled_worker_missing"))?,
                )
            } else {
                super::orchestrator::ArchiveKind::Zip
            };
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
            .map_err(task_error)
        };
        operation::with_cancel(cancel.clone(), || match &request.target {
            InstallTarget::LocalArchive { input } => {
                input.validate()?;
                let path = deps
                    .host
                    .state_dir()
                    .join("host-v3/remote-uploads")
                    .join(format!("{}.{}", input.upload_id, input.format.extension()));
                if !super::zip_recipe::no_links(&path)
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
                execute(
                    None,
                    Some(acquired),
                    input.format == LocalArchiveFormat::Exe,
                )
            }
            InstallTarget::ManualDownload { input } => {
                let source = sources::Sources::open(deps.host.state_dir())?;
                let selection = super::manual_selection::resolve_download(
                    source.registry(),
                    &query(game),
                    input,
                )
                .map_err(|e| DomainError::code(e.code))?;
                let mut warnings = Vec::new();
                let claim = super::orchestrator::claim_request(
                    paths,
                    request.request_id.as_str(),
                    &mut warnings,
                )
                .map_err(task_error)?;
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
                )
                .map_err(task_error)?
                {
                    return Ok(super::InstallExecution::replay(transaction));
                }
                operation::stage("connecting", None, None);
                let mut acquired = super::acquire::acquire_manual_with(
                    deps.transport,
                    &selection.download_url,
                    paths,
                    &cancel,
                )
                .map_err(super::orchestrator::map_download_error)
                .map_err(task_error)?;
                acquired.warnings.extend(warnings);
                drop(claim);
                let exe = acquired.format == "exe";
                execute(Some(&selection), Some(acquired), exe)
            }
            InstallTarget::PublisherZipSelection { selection_id } => {
                let source = sources::Sources::open(deps.host.state_dir())?;
                let selection = super::resolve::resolve_zip(
                    source.registry(),
                    &query(game),
                    selection_id.as_str(),
                )
                .map_err(|e| DomainError::code(e.code))?;
                execute(Some(&selection), None, false)
            }
            InstallTarget::PublisherExeSelection { selection_id } => {
                let source = sources::Sources::open(deps.host.state_dir())?;
                let selection = super::exe_resolve::resolve_exe(
                    source.registry(),
                    &query(game),
                    selection_id.as_str(),
                )
                .map_err(|e| DomainError::code(e.code))?;
                execute(Some(&selection), None, true)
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
        let error = &mut execution.transaction.error;
        *error = Some(match error.take() {
            Some(previous) => format!("{previous}; {warning}"),
            None => warning,
        });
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
    let cache_guard = super::cache_lock::CacheLock::shared(host)?;
    install::recover_checked_at(host.paths.root(), |plan| {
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

#[cfg(test)]
mod manual_download_tests {
    use super::super::{
        acquire::{FakeTransport, HttpResponse},
        orchestrator::tests as fixtures,
    };
    use super::*;

    struct Lease(bool);
    impl TaskLease for Lease {
        fn cancelled(&self) -> bool {
            self.0
        }
        fn cancellation_cause(&self) -> Option<CancellationCause> {
            self.0.then_some(CancellationCause::UserCancelled)
        }
    }

    fn response(url: &str, bytes: Vec<u8>) -> HttpResponse {
        HttpResponse {
            status: 200,
            location: None,
            content_type: Some("application/octet-stream".into()),
            content_length: Some(bytes.len() as u64),
            etag: None,
            last_modified: None,
            final_url: url.into(),
            body: Box::new(std::io::Cursor::new(bytes)),
        }
    }

    fn host(state: &Path, game: &steam::GameInstall) -> ValidatedHostContext {
        ValidatedHostContext::new(
            state,
            std::slice::from_ref(&game.library_path),
            if cfg!(windows) {
                Platform::Windows
            } else {
                Platform::Steamos
            },
        )
        .unwrap()
    }

    #[test]
    fn publisher_zip_installs_and_cleans_cache_when_requested() {
        let (temp, game, archive) = fixtures::setup();
        let state = temp.path().join("state");
        let src = sources::Sources::open(&state).unwrap();
        let cand = fixtures::candidate();
        fixtures::save_match(&src, game.appid, cand.clone());
        drop(src);

        let h = host(&state, &game);
        let sel_id = super::super::zip_selection_id(&cand).unwrap();
        let tr = FakeTransport::new(vec![response("https://kaguraserver.com/a.zip", archive)]);
        let outcome = install(
            InstallRequest {
                request_id: RequestId::new("req-svc-1").unwrap(),
                instance_id: InstanceId::new(&game.instance_id).unwrap(),
                operation: InstallOperation::Install,
                target: InstallTarget::PublisherZipSelection {
                    selection_id: ZipSelectionId::new(&sel_id).unwrap(),
                },
                cleanup_policy: CleanupPolicy::AfterCommit,
            },
            InstallerDeps {
                host: &h,
                transport: &tr,
                worker: None,
                control: &Lease(false),
                emit: &mut |_| {},
            },
        )
        .unwrap();
        assert_eq!(outcome.state, "committed");
        assert_eq!(
            std::fs::read(game.install_path.join("data.txt")).unwrap(),
            b"patched"
        );
    }

    #[test]
    fn local_archive_zip_installs_and_validates_inputs() {
        let (temp, game, _) = fixtures::setup();
        let state = temp.path().join("state");
        let h = host(&state, &game);
        std::fs::write(game.install_path.join("data.txt"), b"old").unwrap();
        let uploads = state.join("host-v3/remote-uploads");
        std::fs::create_dir_all(&uploads).unwrap();
        let upload_id = "a1b2c3d4-e5f6-41b2-83d4-e5f6a1b2c3d4";
        let upload_path = uploads.join(format!("{upload_id}.zip"));
        std::fs::write(
            &upload_path,
            fixtures::build_zip(&[("data.txt", b"new-local")]),
        )
        .unwrap();
        let tr = FakeTransport::new(vec![]);

        let outcome = install(
            InstallRequest {
                request_id: RequestId::new("req-local-1").unwrap(),
                instance_id: InstanceId::new(&game.instance_id).unwrap(),
                operation: InstallOperation::Overwrite,
                target: InstallTarget::LocalArchive {
                    input: LocalArchiveInput {
                        upload_id: upload_id.into(),
                        format: LocalArchiveFormat::Zip,
                    },
                },
                cleanup_policy: CleanupPolicy::Disabled,
            },
            InstallerDeps {
                host: &h,
                transport: &tr,
                worker: None,
                control: &Lease(false),
                emit: &mut |_| {},
            },
        )
        .unwrap();
        assert_eq!(outcome.state, "committed");
        assert_eq!(
            std::fs::read(game.install_path.join("data.txt")).unwrap(),
            b"new-local"
        );
        assert!(upload_path.exists());

        let err = install(
            InstallRequest {
                request_id: RequestId::new("req-local-bad").unwrap(),
                instance_id: InstanceId::new("stale-instance").unwrap(),
                operation: InstallOperation::Overwrite,
                target: InstallTarget::LocalArchive {
                    input: LocalArchiveInput {
                        upload_id: upload_id.into(),
                        format: LocalArchiveFormat::Zip,
                    },
                },
                cleanup_policy: CleanupPolicy::Disabled,
            },
            InstallerDeps {
                host: &h,
                transport: &tr,
                worker: None,
                control: &Lease(false),
                emit: &mut |_| {},
            },
        )
        .unwrap_err();
        assert_eq!(err.code, "instance_not_found");
    }
}
