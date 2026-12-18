//! Publisher ZIP acquisition, static member mapping and direct extraction.
//! Mapping and streaming share one archive handle. History failures accompany
//! the real result; they never authorize or stop directory writes.

use super::acquire::{self, DownloadRequest, Transport};
use super::exe_orchestrator;
use super::outcome::CancellationCause;
use super::requests::{RequestBinding, RequestLedger, RequestRecord};
use super::resolve::ResolvedZipCandidate;
use super::store::InstallerPaths;
use super::{archive_recipe, sevenz_recipe, zip_recipe};
use crate::catalog::FileMapping;
use crate::install::{self, InstallOperation, Transaction};
use crate::operation;
use crate::steam::GameInstall;
use std::fmt;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

pub use crate::projection::DomainError as ZipTaskError;
pub type ZipTaskResult<T> = std::result::Result<T, ZipTaskError>;

/// Injected environment for one dynamic ZIP task.
pub(crate) struct ZipInstallDeps<'a> {
    pub paths: &'a InstallerPaths,
    pub transport: &'a dyn Transport,
    pub cancel: &'a AtomicBool,
    pub cancel_reason: &'a (dyn Fn() -> Option<CancellationCause> + Sync),
}

fn now_unix() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

fn operation_name(operation: InstallOperation) -> &'static str {
    match operation {
        InstallOperation::Install => "install",
        InstallOperation::Reinstall => "reinstall",
        InstallOperation::Overwrite => "overwrite",
    }
}

fn is_terminal(state: &str) -> bool {
    [
        "committed",
        "superseded",
        "rolled_back",
        "uninstalled",
        "needs_recovery",
        "failed",
    ]
    .contains(&state)
}

pub fn installer_error(error: impl fmt::Display) -> ZipTaskError {
    ZipTaskError::new("plan_failed", error.to_string())
}

/// Builds a ledger binding (p1-zip-orchestration §3.4). `content_id` starts
/// `None` and is back-filled after the plan resolves the content identity.
pub fn request_binding(
    instance_id: &str,
    selection_id: Option<&str>,
    release_id: Option<&str>,
    operation: InstallOperation,
    content_id: Option<&str>,
) -> RequestBinding {
    RequestBinding {
        instance_id: instance_id.to_string(),
        selection_id: selection_id.map(str::to_string),
        release_id: release_id.map(str::to_string),
        operation: operation_name(operation).to_string(),
        content_id: content_id.map(str::to_string),
    }
}

impl RequestRecord {
    fn pending(request_id: &str, binding: &RequestBinding) -> Self {
        let now = now_unix();
        Self {
            request_id: request_id.to_string(),
            binding: binding.clone(),
            transaction_id: None,
            plan_id: None,
            state: None,
            error: None,
            created_at: now,
            updated_at: now,
        }
    }
}

/// Idempotency gate (p1-zip-orchestration §3.4). Returns `Some(transaction)`
/// when a terminal record must be replayed, `None` when the caller should
/// proceed, and a binding conflict otherwise. Callers first claim OS request
/// ownership; a non-terminal journal left by a dead owner is not an active task.
pub fn begin_request(
    paths: &InstallerPaths,
    request_id: &str,
    binding: &RequestBinding,
) -> ZipTaskResult<Option<Transaction>> {
    let ledger = RequestLedger::open(paths).map_err(installer_error)?;
    let Some(record) = ledger.get(request_id).map_err(installer_error)? else {
        ledger
            .record(&RequestRecord::pending(request_id, binding))
            .map_err(installer_error)?;
        return Ok(None);
    };
    // Compare (instance_id, operation, selection identity) first (N6 step 1).
    if record.binding.instance_id != binding.instance_id
        || record.binding.operation != binding.operation
        || record.binding.selection_id != binding.selection_id
        || record.binding.release_id != binding.release_id
    {
        return Err(ZipTaskError::code("request_id_binding_conflict"));
    }
    if let Some(plan_id) = record.plan_id.as_deref() {
        let transactions = install::list_transactions_at(paths.root()).map_err(installer_error)?;
        if let Some(transaction) = transactions
            .into_iter()
            .find(|item| item.plan_id == plan_id)
        {
            if is_terminal(&transaction.state) {
                return Ok(Some(transaction));
            }
        }
        // RequestClaim already proves no live owner holds this request. Retry
        // the selected archive directly; old applying state requires no recovery.
    }
    Ok(None)
}

/// Back-fills `plan_id` / `content_id` once the plan exists (step 5).
pub fn record_plan(
    paths: &InstallerPaths,
    request_id: &str,
    binding: &RequestBinding,
    plan_id: &str,
    content_id: &str,
) -> ZipTaskResult<()> {
    let ledger = RequestLedger::open(paths).map_err(installer_error)?;
    let mut record = RequestRecord::pending(request_id, binding);
    record.binding.content_id = Some(content_id.to_string());
    record.plan_id = Some(plan_id.to_string());
    record.state = Some("planned".to_string());
    ledger.record(&record).map_err(installer_error)
}

/// Back-fills the terminal transaction summary (step 5).
pub fn record_terminal(
    paths: &InstallerPaths,
    request_id: &str,
    binding: &RequestBinding,
    content_id: &str,
    transaction: &Transaction,
) -> ZipTaskResult<()> {
    let ledger = RequestLedger::open(paths).map_err(installer_error)?;
    let mut record = RequestRecord::pending(request_id, binding);
    record.binding.content_id = Some(content_id.to_string());
    record.transaction_id = Some(transaction.transaction_id.clone());
    record.plan_id = Some(transaction.plan_id.clone());
    record.state = Some(transaction.state.clone());
    record.error = transaction.error.clone();
    ledger.record(&record).map_err(installer_error)
}

pub(crate) fn map_download_error(error: io::Error) -> ZipTaskError {
    let code = error.to_string();
    if code == "task_cancelled" || code == "cancelled" {
        return ZipTaskError::code("download_cancelled");
    }
    if code.starts_with("insufficient_space:") {
        return ZipTaskError::new("insufficient_space", code);
    }
    if [
        "download_cancelled",
        "download_hash_mismatch",
        "download_not_7z",
        "download_size_overflow",
    ]
    .contains(&code.as_str())
    {
        ZipTaskError::code(code)
    } else {
        ZipTaskError::new("download_failed", code)
    }
}

fn map_recipe_error(error: io::Error) -> ZipTaskError {
    let code = error.to_string();
    if code == "download_cancelled" {
        return ZipTaskError::code("cancelled");
    }
    if matches!(
        code.as_str(),
        "zip_metadata_invalid"
            | "invalid_7z"
            | "sevenz_encrypted_unsupported"
            | "sevenz_link_or_special_file"
    ) {
        return ZipTaskError::code(code);
    }
    if ["zip_size_overflow"].contains(&code.as_str()) {
        ZipTaskError::code(code)
    } else {
        ZipTaskError::new("analysis_failed", code)
    }
}

pub(crate) fn map_plan_error(error: io::Error) -> ZipTaskError {
    let code = error.to_string();
    if code.starts_with("insufficient_space:") {
        return ZipTaskError::new("insufficient_space", code);
    }
    if [
        "insufficient_space",
        "zip_size_overflow",
        "installer_busy",
        "game_busy",
        "managed_install_exists_or_needs_recovery",
        "needs_recovery",
        "reinstall_content_identity_changed",
        "reinstall_unowned_or_incomplete",
        "plan_has_blockers",
        "release_not_compatible",
    ]
    .contains(&code.as_str())
    {
        ZipTaskError::code(code)
    } else {
        ZipTaskError::new("plan_failed", code)
    }
}

/// Identity of the archive plus the resolved target mapping. The per-file
/// installed digests are produced by the single extraction pass, so they are
/// not part of this pre-write identity.
fn content_identity(
    appid: u32,
    release_id: &str,
    language: &str,
    artifact_sha256: &str,
    members: &[archive_recipe::Member],
) -> io::Result<String> {
    let mappings: Vec<FileMapping> = members
        .iter()
        .map(|member| FileMapping {
            source: member.source.clone(),
            destination: member.destination.clone(),
            original_sha256: None,
            installed_sha256: String::new(),
        })
        .collect();
    install::mapping_identity(appid, release_id, language, artifact_sha256, &mappings)
}

fn map_direct_error(error: io::Error) -> ZipTaskError {
    if error.to_string() == "cancelled" {
        return ZipTaskError::code("cancelled");
    }
    ZipTaskError::new("zip_extract_failed", error.to_string())
}

pub(crate) fn append_warning(transaction: &mut Transaction, warning: impl fmt::Display) {
    let warning = warning.to_string();
    match &mut transaction.error {
        Some(error) => {
            error.push_str("; ");
            error.push_str(&warning);
        }
        slot @ None => *slot = Some(warning),
    }
}
pub(crate) fn claim_request(
    paths: &InstallerPaths,
    request: &str,
    warnings: &mut Vec<String>,
) -> ZipTaskResult<Option<super::requests::RequestClaim>> {
    match super::requests::RequestClaim::acquire(paths, request) {
        Ok(claim) => Ok(Some(claim)),
        Err(error) if error.to_string() == "install_request_in_progress_or_interrupted" => {
            Err(ZipTaskError::code(error.to_string()))
        }
        Err(error) => {
            warnings.push(format!("request_history_failed: {error}"));
            Ok(None)
        }
    }
}
pub(crate) fn begin_extraction_request(
    paths: &InstallerPaths,
    request: &str,
    binding: &RequestBinding,
    warnings: &mut Vec<String>,
) -> ZipTaskResult<Option<Transaction>> {
    match begin_request(paths, request, binding) {
        Ok(transaction) => Ok(transaction),
        Err(error)
            if matches!(
                error.code.as_str(),
                "request_id_binding_conflict" | "install_request_in_progress_or_interrupted"
            ) =>
        {
            Err(error)
        }
        Err(error) => {
            warnings.push(format!("request_history_failed: {error}"));
            Ok(None)
        }
    }
}
pub(crate) fn record_extraction_terminal(
    paths: &InstallerPaths,
    request: &str,
    binding: &RequestBinding,
    content: &str,
    transaction: &mut Transaction,
) {
    if let Err(error) = record_terminal(paths, request, binding, content, transaction) {
        append_warning(transaction, format!("request_history_failed: {error}"));
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ArchiveKind {
    Zip,
    SevenZip,
    Exe,
}

pub(crate) struct ArchiveInstallInputs<'a> {
    pub game: &'a GameInstall,
    pub selection: Option<&'a ResolvedZipCandidate>,
    pub operation: InstallOperation,
    pub request_id: &'a str,
}

fn cancellation_code(deps: &ZipInstallDeps<'_>, kind: ArchiveKind) -> Option<&'static str> {
    match kind {
        ArchiveKind::Zip | ArchiveKind::SevenZip => (deps.cancel_reason)()
            .map(CancellationCause::code)
            .or_else(|| deps.cancel.load(Ordering::Relaxed).then_some("cancelled")),
        ArchiveKind::Exe => (deps.cancel.load(Ordering::Acquire)
            || (deps.cancel_reason)().is_some())
        .then_some("cancelled"),
    }
}

pub(crate) fn boundary(deps: &ZipInstallDeps<'_>, kind: ArchiveKind) -> ZipTaskResult<()> {
    if let Some(code) = cancellation_code(deps, kind) {
        return Err(ZipTaskError::code(code));
    }
    operation::check().map_err(|error| {
        if error.to_string() == "task_cancelled" {
            ZipTaskError::code("cancelled")
        } else {
            map_plan_error(error)
        }
    })
}

pub(crate) fn execute_archive(
    inputs: ArchiveInstallInputs<'_>,
    deps: ZipInstallDeps<'_>,
    acquired: Option<acquire::AcquiredArchive>,
    kind: ArchiveKind,
) -> ZipTaskResult<super::InstallExecution> {
    let ArchiveInstallInputs {
        game,
        selection,
        operation,
        request_id,
    } = inputs;
    let mut warnings = Vec::new();
    let _claim = claim_request(deps.paths, request_id, &mut warnings)?;
    let binding = request_binding(
        &game.instance_id,
        selection.map(|s| s.selection_id.as_str()),
        acquired
            .as_ref()
            .filter(|_| selection.is_none())
            .map(|a| a.sha256.as_str()),
        operation,
        None,
    );
    if let Some(transaction) =
        begin_extraction_request(deps.paths, request_id, &binding, &mut warnings)?
    {
        return Ok(super::InstallExecution::replay(transaction));
    }
    boundary(&deps, kind)?;
    let mut acquired = match acquired {
        Some(archive) => archive,
        None => {
            let selection = selection.expect("source archive acquisition requires selection");
            operation::stage("connecting", None, None);
            let request = DownloadRequest {
                url: &selection.download_url,
                download_hosts: &selection.rule.download_hosts,
                expected_sha256: None,
                expected_size: None,
            };
            let kind = match kind {
                ArchiveKind::Zip => acquire::ArchiveKind::Zip,
                ArchiveKind::SevenZip => acquire::ArchiveKind::SevenZip,
                ArchiveKind::Exe => acquire::ArchiveKind::Exe,
            };
            acquire::acquire_kind(
                deps.transport,
                &request,
                deps.paths,
                deps.cancel,
                &mut |_, _| {},
                kind,
            )
            .map_err(map_download_error)?
        }
    };
    warnings.append(&mut acquired.warnings);
    boundary(&deps, kind)?;
    operation::stage("reading_archive", None, None);
    // Keep the game's write lock until the terminal request record is saved.
    let (_plan, mut transaction, content) = match kind {
        ArchiveKind::Zip | ArchiveKind::SevenZip => {
            extract_archive(&inputs, &deps, &binding, acquired, warnings, kind)
        }
        ArchiveKind::Exe => {
            exe_orchestrator::extract_exe(&inputs, &deps, &binding, acquired, warnings)
        }
    }?;
    operation::stage("cleanup", None, None);
    record_extraction_terminal(deps.paths, request_id, &binding, &content, &mut transaction);
    Ok(super::InstallExecution::fresh(transaction))
}

enum OpenedArchive {
    Zip(zip_recipe::Archive),
    SevenZip(Box<sevenz_recipe::Archive>),
}

fn extract_archive(
    inputs: &ArchiveInstallInputs<'_>,
    deps: &ZipInstallDeps<'_>,
    binding: &RequestBinding,
    acquired: acquire::AcquiredArchive,
    warnings: Vec<String>,
    kind: ArchiveKind,
) -> ZipTaskResult<(install::DirectPlan, Transaction, String)> {
    let ArchiveInstallInputs {
        game,
        selection,
        operation,
        request_id,
    } = *inputs;
    let mut archive = match kind {
        ArchiveKind::Zip => zip_recipe::open(&acquired.path).map(OpenedArchive::Zip),
        ArchiveKind::SevenZip => sevenz_recipe::open(&acquired.path)
            .map(Box::new)
            .map(OpenedArchive::SevenZip),
        ArchiveKind::Exe => unreachable!(),
    }
    .map_err(map_recipe_error)?;
    let members = match &mut archive {
        OpenedArchive::Zip(zip) => zip_recipe::plan(zip, &game.install_path, deps.cancel),
        OpenedArchive::SevenZip(sevenz) => {
            sevenz_recipe::plan(sevenz, &game.install_path, deps.cancel)
        }
    }
    .map_err(map_recipe_error)?;
    let local_release = format!("{}-content-{}", acquired.format, acquired.sha256);
    let release = selection.map_or(local_release.as_str(), |s| s.release_id.as_str());
    let identity = content_identity(
        selection.map_or(game.appid, |s| s.appid),
        release,
        selection.map_or("", |s| s.language.as_str()),
        &acquired.sha256,
        &members,
    )
    .map_err(installer_error)?;
    let files: Vec<(String, u64)> = members
        .iter()
        .map(|m| (m.destination.clone(), m.size))
        .collect();
    let total = members.iter().try_fold(0u64, |sum, m| {
        sum.checked_add(m.size).ok_or_else(|| {
            ZipTaskError::code(match kind {
                ArchiveKind::SevenZip => "invalid_7z",
                _ => "zip_size_overflow",
            })
        })
    })?;
    boundary(deps, kind)?;
    let mut plan = install::begin_direct_at(
        deps.paths.root(),
        game,
        release,
        selection.map(|s| s.selection_id.as_str()),
        Some(&identity),
        operation,
        &files,
        Some(&identity),
    )
    .map_err(map_plan_error)?;
    for warning in warnings {
        plan.warning(warning);
    }
    if let Err(error) = record_plan(deps.paths, request_id, binding, &plan.plan_id, &identity) {
        plan.warning(format!("request_history_failed: {error}"));
    }
    let mut wrote = false;
    operation::stage("extracting", Some(total), Some(files.len()));
    let outcome = match &mut archive {
        OpenedArchive::Zip(zip) => {
            zip_recipe::extract(zip, &members, &plan.targets, deps.cancel, &mut wrote)
                .map_err(map_direct_error)
        }
        OpenedArchive::SevenZip(sevenz) => {
            sevenz_recipe::extract(sevenz, &members, &plan.targets, deps.cancel, &mut wrote)
                .map_err(ZipTaskError::from)
        }
    };
    let transaction = finish_extraction(&mut plan, outcome, wrote, deps, kind)?;
    Ok((plan, transaction, identity))
}

pub(crate) fn finish_extraction(
    plan: &mut install::DirectPlan,
    outcome: ZipTaskResult<Vec<(String, String)>>,
    wrote: bool,
    deps: &ZipInstallDeps<'_>,
    kind: ArchiveKind,
) -> ZipTaskResult<Transaction> {
    match outcome {
        Ok(installed) => install::commit_direct_at(plan, &installed).map_err(map_plan_error),
        Err(error) => {
            let code = if cancellation_code(deps, kind).is_some() || error.code == "cancelled" {
                if wrote {
                    "cancelled_incomplete"
                } else {
                    "task_cancelled"
                }
                .to_owned()
            } else if wrote {
                format!("install_incomplete: {error}")
            } else {
                error.to_string()
            };
            install::fail_direct_at(plan, &code).map_err(map_plan_error)
        }
    }
}

#[derive(PartialEq, Eq)]
struct ExeInputId {
    len: u64,
    modified: Option<std::time::SystemTime>,
    created: Option<std::time::SystemTime>,
    #[cfg(unix)]
    native: [u64; 6],
}

fn exe_input_id(file: &std::fs::File) -> std::io::Result<ExeInputId> {
    let m = file.metadata()?;
    #[cfg(unix)]
    let native = {
        use std::os::unix::fs::MetadataExt;
        [
            m.dev(),
            m.ino(),
            m.mtime() as u64,
            m.mtime_nsec() as u64,
            m.ctime() as u64,
            m.ctime_nsec() as u64,
        ]
    };
    Ok(ExeInputId {
        len: m.len(),
        modified: m.modified().ok(),
        created: m.created().ok(),
        #[cfg(unix)]
        native,
    })
}

fn open_exe_input(path: &std::path::Path) -> ZipTaskResult<std::fs::File> {
    let e = |err: &dyn std::fmt::Display| ZipTaskError::new("exe_extract_failed", err.to_string());
    if !path.is_absolute() {
        return Err(e(&"input path must be absolute"));
    }
    for ancestor in path.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        let m = std::fs::symlink_metadata(ancestor).map_err(|err| e(&err))?;
        #[cfg(windows)]
        let linked = {
            use std::os::windows::fs::MetadataExt;
            m.file_type().is_symlink() || m.file_attributes() & 0x400 != 0
        };
        #[cfg(not(windows))]
        let linked = m.file_type().is_symlink();
        if linked {
            return Err(e(&"worker_path_link"));
        }
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(1).custom_flags(0x00200000);
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0x20000);
    }
    let file = opts.open(path).map_err(|err| e(&err))?;
    if !file.metadata().map_err(|err| e(&err))?.is_file() {
        return Err(e(&"worker_input_not_file"));
    }
    Ok(file)
}

struct ExeTargetSink<'a> {
    writer: std::io::BufWriter<std::fs::File>,
    cancel: &'a AtomicBool,
    cancelled: bool,
    write_failed: Option<String>,
}

impl std::io::Write for ExeTargetSink<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.cancel.load(Ordering::Acquire) || operation::check().is_err() {
            self.cancelled = true;
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "task_cancelled",
            ));
        }
        match self.writer.write(buf) {
            Ok(n) => {
                operation::advance(n as u64);
                Ok(n)
            }
            Err(err) => {
                self.write_failed = Some(format!("game write failed: {err}"));
                Err(err)
            }
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.writer.flush()
    }
}

pub(crate) fn extract_exe(
    inputs: &ArchiveInstallInputs<'_>,
    deps: &ZipInstallDeps<'_>,
    binding: &super::requests::RequestBinding,
    acquired: acquire::AcquiredArchive,
    warnings: Vec<String>,
) -> ZipTaskResult<(install::DirectPlan, Transaction, String)> {
    let ee = |err: &dyn std::fmt::Display| ZipTaskError::new("exe_extract_failed", err.to_string());
    let we = |err: &dyn std::fmt::Display| ZipTaskError::new("game_write_failed", err.to_string());
    boundary(deps, ArchiveKind::Exe)?;
    let input_file = open_exe_input(&acquired.path)?;
    let before = exe_input_id(&input_file).map_err(|err| ee(&err))?;
    if before.len != acquired.size {
        return Err(ee(&"exe_size_mismatch"));
    }
    // SAFETY: regular read-only input held open; Windows denies write/delete
    // sharing and file identity is rechecked after extraction completes.
    let data = unsafe {
        memmap2::MmapOptions::new()
            .map(&input_file)
            .map_err(|err| ee(&err))?
    };
    let archive = super::exe_format::read(&data).map_err(|err| ee(&err))?;
    let members = archive.members();
    if members.is_empty() {
        return Err(ee(&"empty_archive"));
    }
    let files: Vec<(String, u64)> = members.iter().map(|m| (m.path.clone(), m.size)).collect();
    let total = members.iter().try_fold(0u64, |sum, m| {
        sum.checked_add(m.size)
            .ok_or_else(|| ee(&"archive_size_overflow"))
    })?;
    let content = format!("exe-content-{}", acquired.sha256);
    boundary(deps, ArchiveKind::Exe)?;
    let mut plan = install::begin_direct_at(
        deps.paths.root(),
        inputs.game,
        &content,
        inputs.selection.map(|s| s.selection_id.as_str()),
        Some(&content),
        inputs.operation,
        &files,
        None,
    )
    .map_err(map_plan_error)?;
    for warning in warnings {
        plan.warning(warning);
    }
    if let Err(error) = record_plan(
        deps.paths,
        inputs.request_id,
        binding,
        &plan.plan_id,
        &content,
    ) {
        plan.warning(format!("request_history_failed: {error}"));
    }
    let mut wrote = false;
    let outcome: ZipTaskResult<Vec<(String, String)>> = (|| {
        boundary(deps, ArchiveKind::Exe)?;
        operation::stage("extracting", Some(total), Some(files.len()));
        let mut installed = Vec::with_capacity(members.len());
        let mut parents = std::collections::BTreeSet::<std::path::PathBuf>::new();
        for (index, (member, target)) in members.iter().zip(&plan.targets).enumerate() {
            boundary(deps, ArchiveKind::Exe)?;
            operation::file(index, &member.path);
            let file = install::open_direct_target(&target.file)
                .map_err(|err| we(&format!("game write failed: {err}")))?;
            wrote = true;
            let mut sink = ExeTargetSink {
                writer: std::io::BufWriter::new(file),
                cancel: deps.cancel,
                cancelled: false,
                write_failed: None,
            };
            let info = match archive.extract(&data, index, &mut sink) {
                Ok(info) => info,
                Err(err) => {
                    if sink.cancelled || deps.cancel.load(Ordering::Acquire) {
                        return Err(ZipTaskError::code("cancelled"));
                    }
                    if let Some(msg) = sink.write_failed {
                        return Err(we(&msg));
                    }
                    return Err(ee(&err));
                }
            };
            if info.size != member.size || info.crc32 != member.crc32 {
                return Err(ee(&"member content changed"));
            }
            sink.writer
                .into_inner()
                .map_err(|err| we(&format!("game write failed: {err}")))?
                .sync_all()
                .map_err(|err| we(&format!("game sync failed: {err}")))?;
            if let Some(parent) = target.file.parent() {
                parents.insert(parent.to_path_buf());
            }
            installed.push((member.path.clone(), info.sha256));
            operation::finish_file(index + 1);
        }
        if exe_input_id(&input_file).map_err(|err| ee(&err))? != before {
            return Err(ee(&"exe_changed_during_extraction"));
        }
        for parent in parents {
            install::sync_directory(&parent)
                .map_err(|err| we(&format!("directory sync failed: {err}")))?;
        }
        Ok(installed)
    })();
    let transaction = finish_extraction(&mut plan, outcome, wrote, deps, ArchiveKind::Exe)?;
    Ok((plan, transaction, content))
}
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::installer::acquire::{FakeTransport, HttpResponse};
    use crate::installer::zip_selection_id;
    use crate::sources::model::{
        ArtifactFormat, CacheStatus, Capability, GameMatchRecord, GameMatchStatus, MatchBasis,
        Mirror, SourceCandidate, SourceMatchRecord, SourceMatchStatus, SourceRole, SourceRule,
    };
    use crate::sources::{GameQuery, Sources};
    use sha2::Digest;
    use std::fs;
    use std::io::{Read, Write};
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use tempfile::TempDir;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    const APPID: u32 = 42;

    pub(crate) fn build_zip(members: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = ZipWriter::new(&mut buf);
            let opt = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            for (name, data) in members {
                w.start_file(*name, opt).unwrap();
                w.write_all(data).unwrap();
            }
            w.finish().unwrap();
        }
        buf.into_inner()
    }

    pub(crate) fn setup() -> (TempDir, GameInstall, Vec<u8>) {
        let temp = tempfile::tempdir().unwrap();
        let lib = temp.path().join("Steam");
        fs::create_dir_all(lib.join("steamapps/common/Test")).unwrap();
        fs::write(
            lib.join(format!("steamapps/appmanifest_{APPID}.acf")),
            format!("\"AppState\" {{ \"appid\" \"{APPID}\" \"name\" \"Test\" \"installdir\" \"Test\" \"buildid\" \"100\" \"StateFlags\" \"4\" \"UserConfig\" {{ \"language\" \"schinese\" }} }}"),
        ).unwrap();
        let game = crate::steam::scan(std::slice::from_ref(&lib))
            .installs
            .remove(0);
        (temp, game, build_zip(&[("data.txt", b"patched")]))
    }

    pub(crate) fn candidate() -> SourceCandidate {
        SourceCandidate {
            parser_fingerprint: crate::sources::index::parser_fingerprint(
                &crate::sources::test_fixtures::default_rule("kagura-cn"),
            ),
            candidate_id: "candidate-000000000000000000000000".into(),
            source_id: "kagura-cn".into(),
            source_record_id: "https://kagurafan.com/patches/game".into(),
            game_appid: Some(APPID),
            parent_appid: None,
            aliases: Vec::new(),
            game_title: "Test".into(),
            patch_title: "Test patch".into(),
            variant: crate::sources::model::Variant::Base,
            requires_dlc: None,
            excludes_dlc: None,
            platforms: vec!["steam".into()],
            patch_kind: "adult_content".into(),
            languages: vec!["zh-CN".into()],
            version_raw: Some("1".into()),
            version_evidence: Vec::new(),
            version_identity: "1".into(),
            published_at: None,
            patch_updated_at: None,
            source_page: "https://kagurafan.com/patches/game".into(),
            upstream_page: None,
            mirrors: vec![Mirror {
                url: "https://kaguraserver.com/a.zip".into(),
                label: None,
                format: "zip".into(),
            }],
            format_reported: ArtifactFormat::Zip,
            format_observed: ArtifactFormat::Zip,
            capability: Capability::DiscoverOnly,
            identity_evidence: Vec::new(),
            provenance: Vec::new(),
            match_basis: MatchBasis::Appid,
            observed_at: "2026-01-01T00:00:00+00:00".into(),
            cache_status: CacheStatus::Cached,
            warnings: Vec::new(),
            fingerprint: "f".repeat(64),
            related_index_pages: Vec::new(),
        }
    }

    pub(crate) fn save_match(sources: &Sources, appid: u32, cand: SourceCandidate) {
        let sid = cand.source_id.clone();
        crate::sources::test_fixtures::save_match(
            sources.registry(),
            GameMatchRecord {
                schema_version: 1,
                appid,
                name: "Game".into(),
                localized_name: None,
                input_key: "key".into(),
                status: GameMatchStatus::PublisherMatch,
                sources: std::collections::BTreeMap::from([(
                    sid,
                    SourceMatchRecord {
                        index_revision: 1,
                        status: SourceMatchStatus::Matched,
                        candidates: vec![cand],
                        detail_pages: Vec::new(),
                        checked_at: 100,
                        diagnostics: Vec::new(),
                    },
                )]),
                fallback: None,
                updated_at: 100,
            },
        )
        .unwrap();
    }

    pub(crate) fn query() -> GameQuery {
        GameQuery {
            appid: APPID,
            name: "Test".into(),
            localized_name: None,
            related_dlc: Vec::new(),
            instance_id: None,
        }
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        format!("{:x}", sha2::Sha256::digest(bytes))
    }

    fn manual_selection(
        requires: Option<Vec<u32>>,
        excludes: Option<Vec<u32>>,
    ) -> ResolvedZipCandidate {
        let mut c = candidate();
        c.requires_dlc = requires;
        c.excludes_dlc = excludes;
        ResolvedZipCandidate {
            selection_id: zip_selection_id(&c).unwrap(),
            release_id: format!("source-kagura-cn-{APPID}"),
            appid: APPID,
            source_id: "kagura-cn".into(),
            source_record_id: c.source_record_id.clone(),
            candidate: c,
            rule: SourceRule {
                script: None,
                id: "kagura-cn".into(),
                adapter: "kagura_wordpress".into(),
                role: SourceRole::Publisher,
                official_title_match: false,
                priority: 10,
                enabled: true,
                pages: vec!["https://kagurafan.com/".into()],
                page_hosts: vec!["kagurafan.com".into()],
                download_hosts: vec!["kaguraserver.com".into()],
            },
            download_url: "https://kaguraserver.com/a.zip".into(),
            language: "zh-CN".into(),
            candidate_sha256: "f".repeat(64),
            rule_fingerprint: "a".repeat(64),
            settings_revision: 0,
        }
    }

    fn dynamic_paths(temp: &TempDir) -> (std::path::PathBuf, InstallerPaths) {
        let state = temp.path().join("state");
        let paths = InstallerPaths::new(&state);
        crate::installer::init_atomic(&paths).unwrap();
        (state, paths)
    }

    fn seed_and_resolve(state: &Path, id: &str) -> ResolvedZipCandidate {
        let h = Sources::open(state).unwrap();
        save_match(&h, APPID, candidate());
        crate::installer::resolve_zip(h.registry(), &query(), id).unwrap()
    }

    pub(crate) fn transport(archive: Vec<u8>) -> FakeTransport {
        transport_at("https://kaguraserver.com/a.zip", archive)
    }

    fn transport_at(url: &str, archive: Vec<u8>) -> FakeTransport {
        FakeTransport::new(vec![HttpResponse {
            status: 200,
            location: None,
            content_type: Some("application/octet-stream".into()),
            content_length: Some(archive.len() as u64),
            etag: None,
            last_modified: None,
            final_url: url.into(),
            body: Box::new(std::io::Cursor::new(archive)),
        }])
    }

    fn run_install(
        game: &GameInstall,
        sel: &ResolvedZipCandidate,
        paths: &InstallerPaths,
        tr: &dyn Transport,
        cancel: &AtomicBool,
        req: &str,
        op: InstallOperation,
    ) -> ZipTaskResult<Transaction> {
        operation::run(
            Arc::new(AtomicBool::new(false)),
            |_| {},
            || {
                execute_archive(
                    ArchiveInstallInputs {
                        game,
                        selection: Some(sel),
                        operation: op,
                        request_id: req,
                    },
                    ZipInstallDeps {
                        paths,
                        transport: tr,
                        cancel,
                        cancel_reason: &|| None,
                    },
                    None,
                    ArchiveKind::Zip,
                )
                .map(|run| run.transaction)
            },
        )
    }

    struct CancelBody {
        data: Vec<u8>,
        pos: usize,
        cancel: Arc<AtomicBool>,
    }
    impl Read for CancelBody {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.pos >= self.data.len() {
                return Ok(0);
            }
            let n = buf.len().min(4).min(self.data.len() - self.pos);
            buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            self.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(n)
        }
    }
    struct BodyTransport(Mutex<Option<HttpResponse>>);
    impl Transport for BodyTransport {
        fn get(&self, _: &str, _: Option<&str>, _: Option<&str>) -> std::io::Result<HttpResponse> {
            Ok(self.0.lock().unwrap().take().unwrap())
        }
    }
    fn cancelling_transport(data: Vec<u8>, cancel: Arc<AtomicBool>) -> BodyTransport {
        BodyTransport(Mutex::new(Some(HttpResponse {
            status: 200,
            location: None,
            content_type: Some("application/octet-stream".into()),
            content_length: Some(data.len() as u64),
            etag: None,
            last_modified: None,
            final_url: "https://kaguraserver.com/a.zip".into(),
            body: Box::new(CancelBody {
                data,
                pos: 0,
                cancel,
            }),
        })))
    }

    #[test]
    fn sevenz_publisher_download_commits_direct_overwrite() {
        let (temp, game, _) = setup();
        let (state, paths) = dynamic_paths(&temp);
        let sources = Sources::open(&state).unwrap();
        let mut candidate = candidate();
        candidate.mirrors[0].url = "https://kaguraserver.com/a.7z".into();
        candidate.mirrors[0].format = "7z".into();
        candidate.format_observed = ArtifactFormat::SevenZip;
        candidate.format_reported = ArtifactFormat::SevenZip;
        let id = crate::installer::sevenz_selection_id(&candidate).unwrap();
        save_match(&sources, APPID, candidate);
        let selection = crate::installer::resolve_7z(sources.registry(), &query(), &id).unwrap();
        let file = game.install_path.join("data.txt");
        fs::write(&file, b"before").unwrap();
        let patch = sevenz_recipe::tests::fixture(
            &[
                ("wrapper/data.txt", b"new data"),
                ("wrapper/extra.txt", b"extra"),
            ],
            true,
        );
        let execution = execute_archive(
            ArchiveInstallInputs {
                game: &game,
                selection: Some(&selection),
                operation: InstallOperation::Overwrite,
                request_id: "sevenz-overwrite",
            },
            ZipInstallDeps {
                paths: &paths,
                transport: &transport_at(&selection.download_url, patch),
                cancel: &AtomicBool::new(false),
                cancel_reason: &|| None,
            },
            None,
            ArchiveKind::SevenZip,
        )
        .unwrap();
        assert_eq!(execution.transaction.state, "committed");
        assert_eq!(
            execution.transaction.selection_id.as_deref(),
            Some(id.as_str())
        );
        assert_eq!(fs::read(file).unwrap(), b"new data");
        assert_eq!(
            fs::read(game.install_path.join("extra.txt")).unwrap(),
            b"extra"
        );
    }

    #[test]
    fn install_commits_replays_overwrites_and_retries_abandoned() {
        let (temp, game, archive) = setup();
        let (state, paths) = dynamic_paths(&temp);
        let sel = seed_and_resolve(&state, &zip_selection_id(&candidate()).unwrap());
        let stages = Arc::new(Mutex::new(Vec::new()));
        let s_ref = stages.clone();
        let tx = operation::run(
            Arc::new(AtomicBool::new(false)),
            move |p| s_ref.lock().unwrap().push(p.stage.to_string()),
            || {
                execute_archive(
                    ArchiveInstallInputs {
                        game: &game,
                        selection: Some(&sel),
                        operation: InstallOperation::Install,
                        request_id: "req-1",
                    },
                    ZipInstallDeps {
                        paths: &paths,
                        transport: &transport(archive.clone()),
                        cancel: &AtomicBool::new(false),
                        cancel_reason: &|| None,
                    },
                    None,
                    ArchiveKind::Zip,
                )
                .map(|r| r.transaction)
            },
        )
        .unwrap();
        assert_eq!(tx.state, "committed");
        assert_eq!(
            fs::read(game.install_path.join("data.txt")).unwrap(),
            b"patched"
        );
        let plan = install::get_plan_ro(paths.root(), &tx.plan_id).unwrap();
        assert_eq!(
            plan.changes[0].installed_sha256,
            Some(sha256_hex(b"patched"))
        );
        let st = stages.lock().unwrap();
        assert!(st.contains(&"downloading".into()) && st.contains(&"extracting".into()));
        // Replay same request_id
        let replay = run_install(
            &game,
            &sel,
            &paths,
            &FakeTransport::new(vec![]),
            &AtomicBool::new(false),
            "req-1",
            InstallOperation::Install,
        )
        .unwrap();
        assert_eq!(
            (replay.plan_id, replay.state),
            (tx.plan_id, "committed".into())
        );
        // Overwrite
        let tx2 = run_install(
            &game,
            &sel,
            &paths,
            &transport(build_zip(&[
                ("data.txt", b"first"),
                ("extra.txt", b"second"),
            ])),
            &AtomicBool::new(false),
            "req-dup",
            InstallOperation::Overwrite,
        )
        .unwrap();
        assert_eq!(tx2.state, "committed");
        assert_eq!(
            fs::read(game.install_path.join("extra.txt")).unwrap(),
            b"second"
        );
        // Retry abandoned applying
        let abandoned = install::begin_direct_at(
            paths.root(),
            &game,
            &sel.release_id,
            Some(&sel.selection_id),
            None,
            InstallOperation::Install,
            &[("data.txt".into(), 7)],
            Some("req-retry"),
        )
        .unwrap();
        drop(abandoned);
        let retried = run_install(
            &game,
            &sel,
            &paths,
            &transport(archive),
            &AtomicBool::new(false),
            "req-retry",
            InstallOperation::Install,
        )
        .unwrap();
        assert_eq!(retried.state, "committed");
    }

    #[test]
    fn non_blocking_conditions_and_cancellation_retry() {
        let (temp, game, archive) = setup();
        let (_state, paths) = dynamic_paths(&temp);
        let sel = manual_selection(Some(vec![999]), None);
        let err = run_install(
            &game,
            &sel,
            &paths,
            &FakeTransport::new(vec![]),
            &AtomicBool::new(true),
            "req-c1",
            InstallOperation::Install,
        )
        .unwrap_err();
        assert_eq!(err.code, "cancelled");
        let cancel = Arc::new(AtomicBool::new(false));
        let err = run_install(
            &game,
            &sel,
            &paths,
            &cancelling_transport(archive.clone(), cancel.clone()),
            &cancel,
            "req-c2",
            InstallOperation::Install,
        )
        .unwrap_err();
        assert_eq!(err.code, "download_cancelled");
        let tx = run_install(
            &game,
            &sel,
            &paths,
            &transport(archive),
            &AtomicBool::new(false),
            "req-c2",
            InstallOperation::Install,
        )
        .unwrap();
        assert_eq!(tx.state, "committed");
    }
}
