//! Publisher ZIP acquisition, static member mapping and direct extraction.
//! Mapping and streaming share one archive handle. History failures accompany
//! the real result; they never authorize or stop directory writes.

use super::acquire::{self, DownloadRequest, Transport};
use super::exe_orchestrator;
use super::outcome::CancellationCause;
use super::resolve::ResolvedZipCandidate;
use super::store::InstallerPaths;
use super::{zip_direct, zip_recipe};
use crate::catalog::FileMapping;
use crate::install::{self, InstallOperation, Transaction};
use crate::operation;
use crate::steam::GameInstall;
use patchhub_installer_worker::production::WorkerRuntime;
use std::fmt;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

/// Structured orchestrator failure carrying a stable host error `code`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipTaskError {
    pub code: String,
    pub detail: Option<String>,
}

impl ZipTaskError {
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
}

impl fmt::Display for ZipTaskError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.detail {
            Some(detail) => write!(formatter, "{}: {detail}", self.code),
            None => formatter.write_str(&self.code),
        }
    }
}

impl std::error::Error for ZipTaskError {}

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

fn internal(error: impl fmt::Display) -> ZipTaskError {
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
) -> super::requests::RequestBinding {
    super::requests::RequestBinding {
        instance_id: instance_id.to_string(),
        selection_id: selection_id.map(str::to_string),
        release_id: release_id.map(str::to_string),
        operation: operation_name(operation).to_string(),
        content_id: content_id.map(str::to_string),
    }
}

/// Idempotency gate (p1-zip-orchestration §3.4). Returns `Some(transaction)`
/// when a terminal record must be replayed, `None` when the caller should
/// proceed, and a binding conflict otherwise. Callers first claim OS request
/// ownership; a non-terminal journal left by a dead owner is not an active task.
pub fn begin_request(
    paths: &InstallerPaths,
    request_id: &str,
    binding: &super::requests::RequestBinding,
) -> ZipTaskResult<Option<Transaction>> {
    let ledger = super::requests::RequestLedger::open(paths).map_err(internal)?;
    let Some(record) = ledger.get(request_id).map_err(internal)? else {
        let now = now_unix();
        let record = super::requests::RequestRecord {
            request_id: request_id.to_string(),
            binding: binding.clone(),
            transaction_id: None,
            plan_id: None,
            state: None,
            error: None,
            created_at: now,
            updated_at: now,
        };
        ledger.record(&record).map_err(internal)?;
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
        let transactions = install::list_transactions_at(paths.root()).map_err(internal)?;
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
    binding: &super::requests::RequestBinding,
    plan_id: &str,
    content_id: &str,
) -> ZipTaskResult<()> {
    let ledger = super::requests::RequestLedger::open(paths).map_err(internal)?;
    let now = now_unix();
    let mut binding = binding.clone();
    binding.content_id = Some(content_id.to_string());
    let record = super::requests::RequestRecord {
        request_id: request_id.to_string(),
        binding,
        transaction_id: None,
        plan_id: Some(plan_id.to_string()),
        state: Some("planned".to_string()),
        error: None,
        created_at: now,
        updated_at: now,
    };
    ledger.record(&record).map_err(internal)
}

/// Back-fills the terminal transaction summary (step 5).
pub fn record_terminal(
    paths: &InstallerPaths,
    request_id: &str,
    binding: &super::requests::RequestBinding,
    content_id: &str,
    transaction: &Transaction,
) -> ZipTaskResult<()> {
    let ledger = super::requests::RequestLedger::open(paths).map_err(internal)?;
    let now = now_unix();
    let mut binding = binding.clone();
    binding.content_id = Some(content_id.to_string());
    let record = super::requests::RequestRecord {
        request_id: request_id.to_string(),
        binding,
        transaction_id: Some(transaction.transaction_id.clone()),
        plan_id: Some(transaction.plan_id.clone()),
        state: Some(transaction.state.clone()),
        error: transaction.error.clone(),
        created_at: now,
        updated_at: now,
    };
    ledger.record(&record).map_err(internal)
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
    if code == "zip_metadata_invalid" {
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
    members: &[zip_recipe::Member],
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
    binding: &super::requests::RequestBinding,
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
    binding: &super::requests::RequestBinding,
    content: &str,
    transaction: &mut Transaction,
) {
    if let Err(error) = record_terminal(paths, request, binding, content, transaction) {
        append_warning(transaction, format!("request_history_failed: {error}"));
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ArchiveKind<'a> {
    Zip,
    Exe(&'a WorkerRuntime),
}

pub(crate) struct ArchiveInstallInputs<'a> {
    pub game: &'a GameInstall,
    pub selection: Option<&'a ResolvedZipCandidate>,
    pub operation: InstallOperation,
    pub request_id: &'a str,
}

fn cancellation_code(deps: &ZipInstallDeps<'_>, kind: ArchiveKind<'_>) -> Option<&'static str> {
    match kind {
        ArchiveKind::Zip => (deps.cancel_reason)()
            .map(CancellationCause::code)
            .or_else(|| deps.cancel.load(Ordering::Relaxed).then_some("cancelled")),
        ArchiveKind::Exe(_) => (deps.cancel.load(Ordering::Acquire)
            || (deps.cancel_reason)().is_some())
        .then_some("cancelled"),
    }
}

pub(crate) fn boundary(deps: &ZipInstallDeps<'_>, kind: ArchiveKind<'_>) -> ZipTaskResult<()> {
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
    kind: ArchiveKind<'_>,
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
            let acquire = match kind {
                ArchiveKind::Zip => acquire::acquire_with,
                ArchiveKind::Exe(_) => acquire::acquire_exe_with,
            };
            acquire(deps.transport, &request, deps.paths, deps.cancel, |_, _| {})
                .map_err(map_download_error)?
        }
    };
    warnings.append(&mut acquired.warnings);
    boundary(&deps, kind)?;
    operation::stage("reading_archive", None, None);
    // Keep the game's write lock until the terminal request record is saved.
    let (_plan, mut transaction, content) = match kind {
        ArchiveKind::Zip => extract_zip(&inputs, &deps, &binding, acquired, warnings),
        ArchiveKind::Exe(runtime) => {
            exe_orchestrator::extract_exe(&inputs, &deps, &binding, acquired, warnings, runtime)
        }
    }?;
    operation::stage("cleanup", None, None);
    record_extraction_terminal(deps.paths, request_id, &binding, &content, &mut transaction);
    Ok(super::InstallExecution::fresh(transaction))
}

fn extract_zip(
    inputs: &ArchiveInstallInputs<'_>,
    deps: &ZipInstallDeps<'_>,
    binding: &super::requests::RequestBinding,
    acquired: acquire::AcquiredArchive,
    warnings: Vec<String>,
) -> ZipTaskResult<(install::DirectPlan, Transaction, String)> {
    let ArchiveInstallInputs {
        game,
        selection,
        operation,
        request_id,
    } = *inputs;
    let mut zip = zip_recipe::open(&acquired.path).map_err(map_recipe_error)?;
    let members =
        zip_recipe::plan(&mut zip, &game.install_path, deps.cancel).map_err(map_recipe_error)?;
    let local_release = format!("zip-content-{}", acquired.sha256);
    let release = selection.map_or(local_release.as_str(), |s| s.release_id.as_str());
    let identity = content_identity(
        selection.map_or(game.appid, |s| s.appid),
        release,
        selection.map_or("", |s| s.language.as_str()),
        &acquired.sha256,
        &members,
    )
    .map_err(internal)?;
    let files: Vec<(String, u64)> = members
        .iter()
        .map(|m| (m.destination.clone(), m.size))
        .collect();
    let total = members.iter().try_fold(0u64, |sum, m| {
        sum.checked_add(m.size)
            .ok_or_else(|| ZipTaskError::code("zip_size_overflow"))
    })?;
    boundary(deps, ArchiveKind::Zip)?;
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
    let outcome = zip_direct::extract(&mut zip, &members, &plan.targets, deps.cancel, &mut wrote)
        .map_err(map_direct_error);
    let transaction = finish_extraction(&mut plan, outcome, wrote, deps, ArchiveKind::Zip)?;
    Ok((plan, transaction, identity))
}

pub(crate) fn finish_extraction(
    plan: &mut install::DirectPlan,
    outcome: ZipTaskResult<Vec<(String, String)>>,
    wrote: bool,
    deps: &ZipInstallDeps<'_>,
    kind: ArchiveKind<'_>,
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
/// Convenience used by the CLI to classify an unexpected internal error.
pub fn installer_error(error: impl fmt::Display) -> ZipTaskError {
    ZipTaskError::new("plan_failed", error.to_string())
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

    fn transport(archive: Vec<u8>) -> FakeTransport {
        FakeTransport::new(vec![HttpResponse {
            status: 200,
            location: None,
            content_type: Some("application/octet-stream".into()),
            content_length: Some(archive.len() as u64),
            etag: None,
            last_modified: None,
            final_url: "https://kaguraserver.com/a.zip".into(),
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
    fn install_commits_with_stages_and_replays_same_request() {
        let (temp, game, archive) = setup();
        let (state, paths) = dynamic_paths(&temp);
        let sel = seed_and_resolve(&state, &zip_selection_id(&candidate()).unwrap());
        let stages = Arc::new(Mutex::new(Vec::new()));
        let s_ref = stages.clone();
        let tx = operation::run(
            Arc::new(AtomicBool::new(false)),
            move |p| {
                s_ref.lock().unwrap().push(p.stage.to_string());
            },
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
                .map(|run| run.transaction)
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
        assert_eq!(replay.plan_id, tx.plan_id);
        assert_eq!(replay.state, "committed");
    }

    #[test]
    fn duplicate_and_overwrite_reinstall_behavior() {
        let (temp, game, archive) = setup();
        let (_state, paths) = dynamic_paths(&temp);
        let sel = manual_selection(None, None);
        fs::write(game.install_path.join("data.txt"), b"existing").unwrap();
        let first_zip = build_zip(&[("data.txt", b"first"), ("extra.txt", b"second")]);
        let tx = run_install(
            &game,
            &sel,
            &paths,
            &transport(first_zip),
            &AtomicBool::new(false),
            "req-dup",
            InstallOperation::Overwrite,
        )
        .unwrap();
        assert_eq!(tx.state, "committed");
        assert_eq!(
            fs::read(game.install_path.join("data.txt")).unwrap(),
            b"first"
        );
        assert_eq!(
            fs::read(game.install_path.join("extra.txt")).unwrap(),
            b"second"
        );
        let tx2 = run_install(
            &game,
            &sel,
            &paths,
            &transport(archive),
            &AtomicBool::new(false),
            "req-re",
            InstallOperation::Overwrite,
        )
        .unwrap();
        assert_eq!(tx2.state, "committed");
        assert_eq!(
            fs::read(game.install_path.join("data.txt")).unwrap(),
            b"patched"
        );
    }

    #[test]
    fn non_blocking_manifest_and_dlc_conditions() {
        for (req, exc, lang, flags, remove_manifest) in [
            (Some(vec![999]), None, "schinese", "4", false),
            (None, Some(vec![999]), "english", "4", false),
            (None, None, "japanese", "2", false),
            (None, None, "schinese", "4", true),
        ] {
            let (temp, game, archive) = setup();
            let (_state, paths) = dynamic_paths(&temp);
            let acf = game
                .library_path
                .join(format!("steamapps/appmanifest_{APPID}.acf"));
            if remove_manifest {
                fs::remove_file(&acf).unwrap();
            } else {
                fs::write(&acf, format!("\"AppState\" {{ \"appid\" \"{APPID}\" \"name\" \"Test\" \"installdir\" \"Test\" \"StateFlags\" \"{flags}\" \"UserConfig\" {{ \"language\" \"{lang}\" }} }}")).unwrap();
            }
            let sel = manual_selection(req, exc);
            let tx = run_install(
                &game,
                &sel,
                &paths,
                &transport(archive),
                &AtomicBool::new(false),
                "req-ok",
                InstallOperation::Install,
            )
            .unwrap();
            assert_eq!(tx.state, "committed");
        }
    }

    #[test]
    fn cancellation_before_and_during_download_and_retry() {
        let (temp, game, archive) = setup();
        let (_state, paths) = dynamic_paths(&temp);
        let sel = manual_selection(None, None);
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
        assert!(install::list_transactions_at(paths.root())
            .unwrap()
            .is_empty());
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

    #[test]
    fn same_request_retries_abandoned_applying() {
        let (temp, game, archive) = setup();
        let (state, paths) = dynamic_paths(&temp);
        let sel = seed_and_resolve(&state, &zip_selection_id(&candidate()).unwrap());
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
        let tx = run_install(
            &game,
            &sel,
            &paths,
            &transport(archive),
            &AtomicBool::new(false),
            "req-retry",
            InstallOperation::Install,
        )
        .unwrap();
        assert_eq!(tx.state, "committed");
    }
}
