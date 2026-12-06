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
fn query(game: &steam::GameInstall) -> sources::GameQuery {
    sources::GameQuery {
        appid: game.appid,
        name: game.name.clone(),
        localized_name: game.localized_name.clone(),
        related_dlc: game.related_dlc.clone(),
        instance_id: Some(game.instance_id.clone()),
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
                match input.format {
                    LocalArchiveFormat::Zip => super::orchestrator::execute_zip_archive(
                        game,
                        None,
                        request.operation,
                        request.request_id.as_str(),
                        super::ZipInstallDeps {
                            paths,
                            transport: deps.transport,
                            cancel: &cancel,
                            cancel_reason: &reason,
                        },
                        Some(acquired),
                    )
                    .map_err(task_error),
                    LocalArchiveFormat::Exe => {
                        let runtime = deps
                            .worker
                            .ok_or_else(|| DomainError::code("bundled_worker_missing"))?;
                        super::exe_orchestrator::execute_exe_archive(
                            game,
                            None,
                            request.operation,
                            request.request_id.as_str(),
                            super::exe_orchestrator::ExeInstallDeps {
                                paths,
                                transport: deps.transport,
                                runtime,
                                cancel: &cancel,
                                cancel_reason: &reason,
                            },
                            Some(acquired),
                        )
                        .map_err(task_error)
                    }
                }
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
                if acquired.format == "exe" {
                    let runtime = deps
                        .worker
                        .ok_or_else(|| DomainError::code("bundled_worker_missing"))?;
                    super::exe_orchestrator::execute_exe_acquired(
                        super::exe_orchestrator::ExeInstallInputs {
                            game,
                            selection: &selection,
                            operation: request.operation,
                            request_id: request.request_id.as_str(),
                        },
                        super::exe_orchestrator::ExeInstallDeps {
                            paths,
                            transport: deps.transport,
                            runtime,
                            cancel: &cancel,
                            cancel_reason: &reason,
                        },
                        Some(acquired),
                    )
                    .map_err(task_error)
                } else {
                    super::orchestrator::execute_zip_acquired(
                        super::ZipInstallInputs {
                            game,
                            selection: &selection,
                            operation: request.operation,
                            request_id: request.request_id.as_str(),
                        },
                        super::ZipInstallDeps {
                            paths,
                            transport: deps.transport,
                            cancel: &cancel,
                            cancel_reason: &reason,
                        },
                        Some(acquired),
                    )
                    .map_err(task_error)
                }
            }
            InstallTarget::PublisherZipSelection { selection_id } => {
                let source = sources::Sources::open(deps.host.state_dir())?;
                let selection = super::resolve::resolve_zip(
                    source.registry(),
                    &query(game),
                    selection_id.as_str(),
                )
                .map_err(|e| DomainError::code(e.code))?;
                super::orchestrator::execute_zip(
                    super::ZipInstallInputs {
                        game,
                        selection: &selection,
                        operation: request.operation,
                        request_id: request.request_id.as_str(),
                    },
                    super::ZipInstallDeps {
                        paths,
                        transport: deps.transport,
                        cancel: &cancel,
                        cancel_reason: &reason,
                    },
                )
                .map_err(task_error)
            }
            InstallTarget::PublisherExeSelection { selection_id } => {
                let source = sources::Sources::open(deps.host.state_dir())?;
                let selection = super::exe_resolve::resolve_exe(
                    source.registry(),
                    &query(game),
                    selection_id.as_str(),
                )
                .map_err(|e| DomainError::code(e.code))?;
                let runtime = deps
                    .worker
                    .ok_or_else(|| DomainError::code("bundled_worker_missing"))?;
                super::exe_orchestrator::execute_exe(
                    super::exe_orchestrator::ExeInstallInputs {
                        game,
                        selection: &selection,
                        operation: request.operation,
                        request_id: request.request_id.as_str(),
                    },
                    super::exe_orchestrator::ExeInstallDeps {
                        paths,
                        transport: deps.transport,
                        runtime,
                        cancel: &cancel,
                        cancel_reason: &reason,
                    },
                )
                .map_err(task_error)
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
    /// Opt-in local acceptance: uses the public service with a file-backed HTTP
    /// transport and a synthetic Steam library. Never starts the input EXE.
    #[test]
    #[ignore = "requires PATCHHUB_TEST_ARCHIVE, PATCHHUB_TEST_OUTPUT and PATCHHUB_TEST_WORKER"]
    fn local_archive_through_production_service() {
        use std::{collections::BTreeMap, fs};
        let archive = PathBuf::from(std::env::var_os("PATCHHUB_TEST_ARCHIVE").expect("archive"));
        let output = PathBuf::from(std::env::var_os("PATCHHUB_TEST_OUTPUT").expect("output"));
        fs::create_dir(&output).expect("use a fresh independent output directory");
        let library = output.join("Steam");
        let target = library.join("steamapps/common/ExtractionTest");
        fs::create_dir_all(&target).unwrap();
        // No build ID and no game CRC/DLC fixtures: neither is an extraction prerequisite.
        fs::write(library.join("steamapps/appmanifest_42.acf"), r#""AppState" { "appid" "42" "name" "ExtractionTest" "installdir" "ExtractionTest" "StateFlags" "4" }"#).unwrap();
        let game = steam::scan(std::slice::from_ref(&library))
            .installs
            .remove(0);
        let state = output.join("state");
        let source = sources::Sources::open(&state).unwrap();
        let mut candidate = fixtures::candidate();
        candidate.mirrors.clear();
        candidate.variant = sources::model::Variant::Unknown;
        candidate.languages = vec!["unmatched-language".into()];
        candidate.requires_dlc = Some(vec![999999]);
        fixtures::save_match(&source, game.appid, candidate.clone());
        drop(source);
        let cached = std::env::var_os("PATCHHUB_TEST_SHA256");
        if let Some(hash) = &cached {
            let hash = hash.to_str().unwrap();
            let format = archive.extension().unwrap().to_str().unwrap();
            let downloads = InstallerPaths::new(&state).downloads_dir();
            fs::create_dir_all(&downloads).unwrap();
            fs::copy(&archive, downloads.join(format!("{hash}.{format}"))).unwrap();
            fs::write(
                downloads.join(format!("{hash}.json")),
                serde_json::to_vec(&serde_json::json!({
                    "format":format,"url":"https://local.example/archive","sha256":hash,
                    "size":archive.metadata().unwrap().len(),"etag":"fixture"
                }))
                .unwrap(),
            )
            .unwrap();
        }
        struct FileTransport(PathBuf, bool);
        impl Transport for FileTransport {
            fn get(
                &self,
                url: &str,
                _: Option<&str>,
                _: Option<&str>,
            ) -> std::io::Result<HttpResponse> {
                let file = fs::File::open(&self.0)?;
                Ok(HttpResponse {
                    status: if self.1 { 304 } else { 200 },
                    location: None,
                    content_type: None,
                    content_length: Some(file.metadata()?.len()),
                    etag: None,
                    last_modified: None,
                    final_url: url.into(),
                    body: Box::new(file),
                })
            }
        }
        let host = ValidatedHostContext::new(
            &state,
            &[library],
            if cfg!(windows) {
                Platform::Windows
            } else {
                Platform::Steamos
            },
        )
        .unwrap();
        let worker = WorkerRuntime::new(PathBuf::from(
            std::env::var_os("PATCHHUB_TEST_WORKER").expect("worker"),
        ))
        .unwrap();
        let cancel_during_extraction = std::env::var_os("PATCHHUB_TEST_CANCEL_EXTRACT").is_some();
        struct LocalLease(Arc<AtomicBool>);
        impl TaskLease for LocalLease {
            fn cancelled(&self) -> bool {
                self.0.load(Ordering::Relaxed)
            }
            fn cancellation_cause(&self) -> Option<CancellationCause> {
                self.cancelled().then_some(CancellationCause::UserCancelled)
            }
        }
        let lease = LocalLease(Arc::new(AtomicBool::new(false)));
        let cancellation = lease.0.clone();
        let started = std::time::Instant::now();
        let stages = Arc::new(std::sync::Mutex::new(Vec::<(String, f64)>::new()));
        let reports = stages.clone();
        let cleanup_policy = if std::env::var_os("PATCHHUB_TEST_AFTER_COMMIT").is_some() {
            CleanupPolicy::AfterCommit
        } else {
            CleanupPolicy::Disabled
        };
        let result = operation::run(
            Arc::new(AtomicBool::new(false)),
            move |progress| {
                if cancel_during_extraction
                    && progress.stage == "extracting"
                    && progress.bytes_done > 0
                {
                    cancellation.store(true, Ordering::Relaxed);
                }
                let mut stages = reports.lock().unwrap();
                if stages
                    .last()
                    .is_none_or(|(stage, _)| stage != &progress.stage)
                {
                    stages.push((progress.stage.clone(), started.elapsed().as_secs_f64()));
                }
            },
            || {
                install(
                    InstallRequest {
                        request_id: RequestId::new("local-archive-acceptance").unwrap(),
                        instance_id: InstanceId::new(&game.instance_id).unwrap(),
                        operation: InstallOperation::Overwrite,
                        target: InstallTarget::ManualDownload {
                            input: ManualDownloadInput {
                                source_id: candidate.source_id,
                                candidate_id: candidate.candidate_id,
                                url: "https://local.example/archive".into(),
                            },
                        },
                        cleanup_policy,
                    },
                    InstallerDeps {
                        host: &host,
                        transport: &FileTransport(archive, cached.is_some()),
                        worker: Some(&worker),
                        control: &lease,
                        emit: &mut |progress| {
                            stages.lock().unwrap().push((
                                format!("service:{}", progress.stage),
                                started.elapsed().as_secs_f64(),
                            ));
                        },
                    },
                )
            },
        )
        .unwrap();
        let service_seconds = started.elapsed().as_secs_f64();
        assert_eq!(
            result.disposition,
            if cancel_during_extraction {
                super::super::outcome::Disposition::Cancelled
            } else {
                super::super::outcome::Disposition::Completed
            },
            "{result:?}"
        );
        let mut files = BTreeMap::new();
        fn collect(root: &Path, directory: &Path, files: &mut BTreeMap<String, (u64, String)>) {
            for entry in fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                if path == root.join(".patchhub.lock") {
                    continue;
                }
                if path.is_dir() {
                    collect(root, &path, files);
                } else {
                    let digest =
                        super::super::facts::digest_file(&path, &AtomicBool::new(false)).unwrap();
                    files.insert(
                        path.strip_prefix(root)
                            .unwrap()
                            .to_str()
                            .unwrap()
                            .replace('\\', "/"),
                        (digest.size, digest.sha256),
                    );
                }
            }
        }
        collect(&target, &target, &mut files);
        let bytes: u64 = files.values().map(|(size, _)| *size).sum();
        let mut groups = BTreeMap::<String, usize>::new();
        for path in files.keys() {
            *groups
                .entry(path.split('/').next().unwrap().into())
                .or_default() += 1;
        }
        let summary = serde_json::json!({"platform":std::env::consts::OS,"outcome":result,"files":files,"file_count":files.len(),"bytes":bytes,"groups":groups,"service_seconds":service_seconds,"stage_starts":*stages.lock().unwrap()});
        fs::write(
            output.join("production-verification.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        if let Some(reference) =
            std::env::var_os("PATCHHUB_TEST_REFERENCE").filter(|_| !cancel_during_extraction)
        {
            let rows: Vec<serde_json::Value> =
                serde_json::from_slice(&fs::read(reference).unwrap()).unwrap();
            assert_eq!(files.len(), rows.len());
            for row in rows {
                let name = row["path"]
                    .as_str()
                    .unwrap()
                    .strip_prefix("payload/")
                    .unwrap();
                let actual = files.get(name).unwrap_or_else(|| panic!("missing {name}"));
                assert_eq!(actual.0, row["size"].as_u64().unwrap(), "{name}");
                assert_eq!(actual.1, row["sha256"].as_str().unwrap(), "{name}");
            }
        }
        println!(
            "production extraction: {} files, {} bytes, evidence {}",
            files.len(),
            bytes,
            output.display()
        );
    }
    #[test]
    fn after_commit_cleanup_preserves_success_and_skips_replay_failure_and_cancel() {
        use super::super::{cache::CacheService, cache_lock::CacheLock};
        use std::fs;
        for scenario in ["completed", "busy", "failed", "invalid", "cancelled"] {
            let (temp, game, bytes) = fixtures::setup();
            let state = temp.path().join("state");
            let sources = sources::Sources::open(&state).unwrap();
            let mut candidate = fixtures::candidate();
            candidate.mirrors.clear();
            fixtures::save_match(&sources, game.appid, candidate.clone());
            drop(sources);
            let host = ValidatedHostContext::new(
                &state,
                std::slice::from_ref(&game.library_path),
                if cfg!(windows) {
                    Platform::Windows
                } else {
                    Platform::Steamos
                },
            )
            .unwrap();
            super::super::init_atomic(&host.paths).unwrap();
            let sentinel = host.paths.downloads_dir().join("cleanup-sentinel");
            fs::write(&sentinel, b"unused cache").unwrap();
            let url = "https://user.example/patch.zip";
            let transport = FakeTransport::new(vec![response(
                url,
                if scenario == "invalid" {
                    b"invalid ZIP".to_vec()
                } else {
                    bytes
                },
            )]);
            let request = || InstallRequest {
                request_id: RequestId::new("cleanup-regression").unwrap(),
                instance_id: InstanceId::new(&game.instance_id).unwrap(),
                operation: InstallOperation::Overwrite,
                target: InstallTarget::ManualDownload {
                    input: ManualDownloadInput {
                        source_id: candidate.source_id.clone(),
                        candidate_id: candidate.candidate_id.clone(),
                        url: url.into(),
                    },
                },
                cleanup_policy: CleanupPolicy::AfterCommit,
            };
            let invoke = |emit: &mut dyn FnMut(operation::Progress)| {
                install(
                    request(),
                    InstallerDeps {
                        host: &host,
                        transport: &transport,
                        worker: None,
                        control: &Lease(scenario == "cancelled"),
                        emit,
                    },
                )
            };
            // An active cleaner rejects installation at entry, before network or game writes.
            let cleaner = CacheLock::exclusive(&host).unwrap();
            assert_eq!(invoke(&mut |_| {}).unwrap_err().code, "installer_busy");
            assert!(transport.calls().is_empty());
            drop(cleaner);
            let mut competitor = None;
            let mut cleanups = 0;
            let result = operation::run(
                Arc::new(AtomicBool::new(false)),
                |_| {},
                || {
                    invoke(&mut |p| {
                        if p.stage == "planning" {
                            assert_eq!(
                                CacheService::new(&host).cleanup().unwrap_err().code,
                                "installer_busy"
                            );
                        }
                        if p.stage == "cleanup" {
                            cleanups += 1;
                            if scenario == "busy" {
                                competitor = Some(CacheLock::shared(&host).unwrap());
                            } else if scenario == "failed" {
                                fs::remove_dir(host.paths.reports_dir()).unwrap();
                                fs::write(host.paths.reports_dir(), b"not a directory").unwrap();
                            }
                        }
                    })
                },
            );
            drop(competitor);
            if matches!(scenario, "invalid" | "cancelled") {
                assert!(result.is_err());
                assert_eq!(cleanups, 0);
                assert!(sentinel.exists());
            } else {
                let result = result.unwrap();
                assert_eq!(result.state, "committed");
                assert_eq!(
                    result.disposition,
                    super::super::outcome::Disposition::Completed
                );
                assert_eq!(cleanups, 1);
                let expected = match scenario {
                    "busy" => CleanupStatus::Busy,
                    "failed" => CleanupStatus::Failed,
                    _ => CleanupStatus::Completed,
                };
                assert_eq!(result.cleanup.status, expected);
                assert_eq!(sentinel.exists(), scenario != "completed");
                fs::write(&sentinel, b"must survive replay").unwrap();
                let replay = invoke(&mut |p| assert_ne!(p.stage, "cleanup")).unwrap();
                assert_eq!(replay.transaction_id, result.transaction_id);
                assert_eq!(replay.cleanup.status, CleanupStatus::NotRequested);
                assert!(sentinel.exists());
                assert_eq!(
                    fs::read(game.install_path.join("data.txt")).unwrap(),
                    b"patched"
                );
            }
            // Every terminal path releases the installer's shared lock.
            CacheLock::exclusive(&host).unwrap();
        }
    }

    #[test]
    fn manual_download_installs_extensionless_redirect_and_binds_identity() {
        let (temp, game, bytes) = fixtures::setup();
        let state = temp.path().join("state");
        let sources = sources::Sources::open(&state).unwrap();
        let mut candidate = fixtures::candidate();
        candidate.mirrors.clear();
        fixtures::save_match(&sources, game.appid, candidate.clone());
        drop(sources);
        let url = "https://user.example/download?id=42";
        let landed = "https://cdn.other.example/payload";
        let mut redirect = response(url, vec![]);
        redirect.status = 302;
        redirect.location = Some(landed.into());
        let transport = FakeTransport::new(vec![redirect, response(landed, bytes)]);
        let roots = vec![game.library_path.clone()];
        let host = ValidatedHostContext::new(
            &state,
            &roots,
            if cfg!(windows) {
                Platform::Windows
            } else {
                Platform::Steamos
            },
        )
        .unwrap();
        let input = ManualDownloadInput {
            source_id: candidate.source_id,
            candidate_id: candidate.candidate_id,
            url: url.into(),
        };
        let run =
            |request_id: &str, instance: &str, input: ManualDownloadInput, cancelled: bool| {
                operation::run(
                    Arc::new(AtomicBool::new(false)),
                    |_| {},
                    || {
                        install(
                            InstallRequest {
                                request_id: RequestId::new(request_id).unwrap(),
                                instance_id: InstanceId::new(instance).unwrap(),
                                operation: InstallOperation::Overwrite,
                                target: InstallTarget::ManualDownload { input },
                                cleanup_policy: CleanupPolicy::Disabled,
                            },
                            InstallerDeps {
                                host: &host,

                                transport: &transport,
                                worker: None,
                                control: &Lease(cancelled),

                                emit: &mut |_| {},
                            },
                        )
                    },
                )
            };
        let installed = run("manual-url", &game.instance_id, input.clone(), false).unwrap();
        assert_eq!(installed.state, "committed");
        assert_eq!(
            std::fs::read(game.install_path.join("data.txt")).unwrap(),
            b"patched"
        );
        assert_eq!(
            transport.calls().len(),
            2,
            "one download, with its normal redirect"
        );
        let replay = run("manual-url", &game.instance_id, input.clone(), false).unwrap();
        assert_eq!(installed.transaction_id, replay.transaction_id);
        assert_eq!(transport.calls().len(), 2, "replay never downloads again");
        let mut changed = input.clone();
        changed.url.push_str("&v=2");
        assert_eq!(
            run("manual-url", &game.instance_id, changed, false)
                .unwrap_err()
                .code,
            "request_id_binding_conflict"
        );
        let mut missing = input.clone();
        missing.candidate_id.push_str("-missing");
        assert_eq!(
            run("missing", &game.instance_id, missing, false)
                .unwrap_err()
                .code,
            "selection_not_found"
        );
        assert_eq!(
            run("wrong-game", "missing-instance", input.clone(), false)
                .unwrap_err()
                .code,
            "instance_not_found"
        );
        assert_eq!(
            run("cancelled", &game.instance_id, input, true)
                .unwrap_err()
                .code,
            "cancelled"
        );
        assert_eq!(transport.calls().len(), 2);
    }
    #[test]
    fn manual_download_task_cancels_stalled_headers_and_stalled_body() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
            sync::mpsc,
            time::{Duration, Instant},
        };
        struct FlagLease(AtomicBool);
        impl TaskLease for FlagLease {
            fn cancelled(&self) -> bool {
                self.0.load(Ordering::Acquire)
            }
            fn cancellation_cause(&self) -> Option<CancellationCause> {
                self.cancelled().then_some(CancellationCause::UserCancelled)
            }
        }
        for headers in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/download", listener.local_addr().unwrap());
            let (ready_tx, ready_rx) = mpsc::channel();
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut request = Vec::new();
                let mut buffer = [0u8; 1024];
                while !request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
                    let length = stream.read(&mut buffer).unwrap();
                    assert!(length > 0);
                    request.extend_from_slice(&buffer[..length]);
                }
                if headers {
                    stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nPK\x03\x04").unwrap();
                }
                ready_tx.send(()).unwrap();
                match stream.read(&mut buffer) {
                    Ok(0) => {}
                    Err(error)
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::ConnectionReset
                                | std::io::ErrorKind::ConnectionAborted
                        ) => {}
                    result => {
                        panic!("cancelled task left its network connection alive: {result:?}")
                    }
                }
            });
            let (temp, game, _) = fixtures::setup();
            let state = temp.path().join("state");
            let sources = sources::Sources::open(&state).unwrap();
            let mut candidate = fixtures::candidate();
            candidate.mirrors.clear();
            fixtures::save_match(&sources, game.appid, candidate.clone());
            drop(sources);
            let host = ValidatedHostContext::new(
                &state,
                std::slice::from_ref(&game.library_path),
                if cfg!(windows) {
                    Platform::Windows
                } else {
                    Platform::Steamos
                },
            )
            .unwrap();
            let transport = super::super::https_transport().unwrap();
            let lease = FlagLease(AtomicBool::new(false));
            let cancelled_at = std::thread::scope(|scope| {
                let lease = &lease;
                let canceller = scope.spawn(move || {
                    ready_rx.recv_timeout(Duration::from_secs(3)).unwrap();
                    let at = Instant::now();
                    lease.0.store(true, Ordering::Release);
                    at
                });
                let result = operation::run(
                    Arc::new(AtomicBool::new(false)),
                    |_| {},
                    || {
                        install(
                            InstallRequest {
                                request_id: RequestId::new("stall").unwrap(),
                                instance_id: InstanceId::new(&game.instance_id).unwrap(),
                                operation: InstallOperation::Overwrite,
                                target: InstallTarget::ManualDownload {
                                    input: ManualDownloadInput {
                                        source_id: candidate.source_id,
                                        candidate_id: candidate.candidate_id,
                                        url,
                                    },
                                },
                                cleanup_policy: CleanupPolicy::Disabled,
                            },
                            InstallerDeps {
                                host: &host,

                                transport: transport.as_ref(),
                                worker: None,
                                control: lease,

                                emit: &mut |_| {},
                            },
                        )
                    },
                );
                assert_eq!(result.unwrap_err().code, "cancelled");
                canceller.join().unwrap()
            });
            assert!(
                cancelled_at.elapsed() < Duration::from_secs(2),
                "task must cancel without waiting for network progress"
            );
            server.join().unwrap();
            assert!(install::list_transactions_at(host.installer_paths().root())
                .unwrap()
                .is_empty());
            assert!(!std::fs::read_dir(host.installer_paths().downloads_dir())
                .unwrap()
                .any(|entry| entry
                    .unwrap()
                    .path()
                    .extension()
                    .is_some_and(|extension| extension == "partial")));
        }
    }
    #[test]
    fn manual_download_exe_dispatches_to_the_bundled_parser() {
        let (temp, game, _) = fixtures::setup();
        let state = temp.path().join("state");
        let sources = sources::Sources::open(&state).unwrap();
        let mut candidate = fixtures::candidate();
        candidate.mirrors.clear();
        fixtures::save_match(&sources, game.appid, candidate.clone());
        drop(sources);
        let input = ManualDownloadInput {
            source_id: candidate.source_id,
            candidate_id: candidate.candidate_id,
            url: "https://user.example/no-extension".into(),
        };
        let transport = FakeTransport::new(vec![response(&input.url, b"MZ parser input".to_vec())]);
        let host = ValidatedHostContext::new(
            &state,
            std::slice::from_ref(&game.library_path),
            if cfg!(windows) {
                Platform::Windows
            } else {
                Platform::Steamos
            },
        )
        .unwrap();
        let result = operation::run(
            Arc::new(AtomicBool::new(false)),
            |_| {},
            || {
                install(
                    InstallRequest {
                        request_id: RequestId::new("exe").unwrap(),
                        instance_id: InstanceId::new(&game.instance_id).unwrap(),
                        operation: InstallOperation::Overwrite,
                        target: InstallTarget::ManualDownload { input },
                        cleanup_policy: CleanupPolicy::Disabled,
                    },
                    InstallerDeps {
                        host: &host,

                        transport: &transport,
                        worker: None,
                        control: &Lease(false),

                        emit: &mut |_| {},
                    },
                )
            },
        );
        assert_eq!(result.unwrap_err().code, "bundled_worker_missing");
        assert_eq!(transport.calls().len(), 1);
        assert!(!game.install_path.join("data.txt").exists());
    }
}

#[cfg(test)]
mod local_archive_tests {
    use super::super::{acquire::FakeTransport, orchestrator::tests as fixtures};
    use super::*;
    use std::fs;

    struct Lease(Arc<AtomicBool>);
    impl TaskLease for Lease {
        fn cancelled(&self) -> bool {
            self.0.load(Ordering::Acquire)
        }
        fn cancellation_cause(&self) -> Option<CancellationCause> {
            self.cancelled().then_some(CancellationCause::UserCancelled)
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
    fn upload(
        state: &Path,
        format: LocalArchiveFormat,
        bytes: &[u8],
    ) -> (LocalArchiveInput, PathBuf) {
        let input = LocalArchiveInput {
            upload_id: uuid::Uuid::new_v4().to_string(),
            format,
        };
        let path = state.join("host-v3/remote-uploads").join(format!(
            "{}.{}",
            input.upload_id,
            format.extension()
        ));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        (input, path)
    }
    fn run(
        host: &ValidatedHostContext,
        instance: &str,
        input: LocalArchiveInput,
        request: &str,
        worker: Option<&WorkerRuntime>,
        cancel: Arc<AtomicBool>,
        emit: impl FnMut(&operation::Progress) + 'static,
    ) -> Result<InstallerOutcome, DomainError> {
        let transport = FakeTransport::new(vec![]);
        let result = operation::run(cancel.clone(), emit, || {
            install(
                InstallRequest {
                    request_id: RequestId::new(request).unwrap(),
                    instance_id: InstanceId::new(instance).unwrap(),
                    operation: InstallOperation::Overwrite,
                    target: InstallTarget::LocalArchive { input },
                    cleanup_policy: CleanupPolicy::AfterCommit,
                },
                InstallerDeps {
                    host,
                    transport: &transport,
                    worker,
                    control: &Lease(cancel),
                    emit: &mut |_| {},
                },
            )
        });
        assert!(transport.calls().is_empty());
        result
    }
    #[test]
    fn local_archive_zip_overwrites_without_source_and_keeps_upload_and_cache() {
        let (temp, game, bytes) = fixtures::setup();
        let state = temp.path().join("state");
        let host = host(&state, &game);
        let (input, path) = upload(&state, LocalArchiveFormat::Zip, &bytes);
        fs::write(game.install_path.join("data.txt"), b"old").unwrap();
        let downloads = host.paths.downloads_dir();
        fs::create_dir_all(&downloads).unwrap();
        fs::write(downloads.join("unrelated.zip"), b"cache").unwrap();
        let result = run(
            &host,
            &game.instance_id,
            input.clone(),
            "local",
            None,
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .unwrap();
        assert_eq!(
            result.disposition,
            super::super::outcome::Disposition::Completed
        );
        assert!(result.direct);
        assert_eq!(result.instance_id, game.instance_id);
        assert_eq!(result.selection_id, None);
        assert!(result.content_id.is_some());
        assert!(result.release_id.starts_with("zip-content-"));
        assert_eq!(result.cleanup.status, CleanupStatus::NotRequested);
        assert_eq!(
            fs::read(game.install_path.join("data.txt")).unwrap(),
            b"patched"
        );
        assert!(path.is_file());
        assert!(downloads.join("unrelated.zip").is_file());
        let replay = run(
            &host,
            &game.instance_id,
            input,
            "local",
            None,
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .unwrap();
        assert_eq!(result.transaction_id, replay.transaction_id);
        let (input, _) = upload(&state, LocalArchiveFormat::Zip, &bytes);
        let second = run(
            &host,
            &game.instance_id,
            input,
            "local-again",
            None,
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .unwrap();
        assert_eq!(
            second.disposition,
            super::super::outcome::Disposition::Completed
        );
    }
    #[test]
    fn local_archive_zip_overwrites_wrapped_pac_files_in_game_root() {
        use std::io::Write;

        let (temp, game, _) = fixtures::setup();
        let state = temp.path().join("state");
        let host = host(&state, &game);
        let pac = game.install_path.join("pac");
        fs::create_dir(&pac).unwrap();
        fs::write(pac.join("bn.ypf"), b"YPF\0old").unwrap();

        let wrapper = "sacrifice_villains_fullpatch";
        let files: [(&str, &[u8]); 3] = [
            ("bn.ypf", b"YPF\0patched"),
            ("update1.ypf", b"YPF\0new"),
            (
                "op.ypf",
                b"\x30\x26\xb2\x75\x8e\x66\xcf\x11\xa6\xd9\x00\xaa\x00\x62\xce\x6c",
            ),
        ];
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, data) in files {
            zip.start_file(
                format!("{wrapper}/pac/{name}"),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            zip.write_all(data).unwrap();
        }
        let bytes = zip.finish().unwrap().into_inner();
        let (input, _) = upload(&state, LocalArchiveFormat::Zip, &bytes);

        let result = run(
            &host,
            &game.instance_id,
            input,
            "local-wrapped-pac",
            None,
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .unwrap();
        assert_eq!(
            result.disposition,
            super::super::outcome::Disposition::Completed
        );
        for (name, data) in files {
            assert_eq!(fs::read(pac.join(name)).unwrap(), data);
        }
        assert!(!game.install_path.join(wrapper).exists());
    }
    #[test]
    fn local_archive_rejects_stale_instance_bad_format_and_non_regular_input() {
        let (temp, game, bytes) = fixtures::setup();
        let state = temp.path().join("state");
        let host = host(&state, &game);
        let (input, path) = upload(&state, LocalArchiveFormat::Exe, &bytes);
        let result = run(
            &host,
            &game.instance_id,
            input.clone(),
            "bad-format",
            None,
            Arc::new(AtomicBool::new(false)),
            |_| {},
        );
        assert_eq!(result.unwrap_err().code, "local_archive_invalid");
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        let result = run(
            &host,
            &game.instance_id,
            input.clone(),
            "directory",
            None,
            Arc::new(AtomicBool::new(false)),
            |_| {},
        );
        assert_eq!(result.unwrap_err().code, "local_archive_not_regular");
        fs::remove_file(game.library_path.join("steamapps/appmanifest_42.acf")).unwrap();
        let result = run(
            &host,
            &game.instance_id,
            input,
            "stale",
            None,
            Arc::new(AtomicBool::new(false)),
            |_| {},
        );
        assert_eq!(result.unwrap_err().code, "instance_not_found");
        assert!(!game.install_path.join("data.txt").exists());
    }
    #[test]
    fn local_archive_zip_cancel_after_write_reports_incomplete() {
        use std::io::Write;
        let (temp, game, _) = fixtures::setup();
        let state = temp.path().join("state");
        let host = host(&state, &game);
        let mut bytes = std::io::Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut bytes);
        zip.start_file("data.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&vec![42; 1024 * 1024]).unwrap();
        zip.finish().unwrap();
        let (input, _) = upload(&state, LocalArchiveFormat::Zip, bytes.get_ref());
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let result = run(
            &host,
            &game.instance_id,
            input,
            "cancel",
            None,
            cancel,
            move |progress| {
                if progress.stage == "extracting" && progress.bytes_done > 0 {
                    flag.store(true, Ordering::Release);
                    std::thread::sleep(Duration::from_millis(30));
                }
            },
        )
        .unwrap();
        assert_eq!(
            result.disposition,
            super::super::outcome::Disposition::Cancelled
        );
        assert!(result.direct);
        assert!(result.error.unwrap().starts_with("cancelled_incomplete"));
        assert!(game.install_path.join("data.txt").metadata().unwrap().len() > 0);
    }
    #[cfg(unix)]
    #[test]
    fn local_archive_rejects_linked_upload_directory() {
        let (temp, game, bytes) = fixtures::setup();
        let state = temp.path().join("state");
        let host = host(&state, &game);
        let (input, path) = upload(&state, LocalArchiveFormat::Zip, &bytes);
        let dir = path.parent().unwrap();
        let outside = temp.path().join("outside");
        fs::rename(dir, &outside).unwrap();
        std::os::unix::fs::symlink(&outside, dir).unwrap();
        let result = run(
            &host,
            &game.instance_id,
            input,
            "linked",
            None,
            Arc::new(AtomicBool::new(false)),
            |_| {},
        );
        assert_eq!(result.unwrap_err().code, "local_archive_not_regular");
        assert!(!game.install_path.join("data.txt").exists());
    }
    #[test]
    #[ignore = "requires PATCHHUB_TEST_WORKER with built production worker"]
    fn local_archive_exe_installs_static_golden_members() {
        use sha2::{Digest, Sha256};
        let worker = WorkerRuntime::new(PathBuf::from(
            std::env::var_os("PATCHHUB_TEST_WORKER").expect("worker"),
        ))
        .unwrap();
        let cases: serde_json::Value = serde_json::from_str(include_str!(
            "../../../installer-format/tests/fixtures/sf/worker-golden.json"
        ))
        .unwrap();
        for case in cases["cases"].as_array().unwrap() {
            let (temp, game, _) = fixtures::setup();
            let state = temp.path().join("state");
            let host = host(&state, &game);
            let hex = case["data_hex"].as_str().unwrap();
            let bytes: Vec<u8> = hex
                .as_bytes()
                .chunks_exact(2)
                .map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap())
                .collect();
            let (input, _) = upload(&state, LocalArchiveFormat::Exe, &bytes);
            let result = run(
                &host,
                &game.instance_id,
                input,
                "exe",
                Some(&worker),
                Arc::new(AtomicBool::new(false)),
                |_| {},
            )
            .unwrap();
            assert_eq!(
                result.disposition,
                super::super::outcome::Disposition::Completed,
                "{}",
                case["name"]
            );
            assert_eq!(result.selection_id, None);
            assert_eq!(
                result.content_id,
                Some(format!("exe-content-{:x}", Sha256::digest(&bytes)))
            );
            for member in case["conversion"]["files"].as_array().unwrap() {
                let bytes =
                    fs::read(game.install_path.join(member["path"].as_str().unwrap())).unwrap();
                assert_eq!(
                    format!("{:x}", Sha256::digest(&bytes)),
                    member["sha256"].as_str().unwrap()
                );
            }
        }
    }
}
