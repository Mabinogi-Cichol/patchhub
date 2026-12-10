//! Conservative local installer state, recovery and direct-extraction targets.
//! SQLite journals intent before mutation; recovery is hash guarded, not globally atomic.
use crate::detection::linked;
use crate::operation;
use crate::{
    catalog::{self, valid_hash, FileMapping, PatchRelease},
    steam::{self, GameInstall},
};
use fs2::FileExt;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io,
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
    ts_rs::TS,
)]
#[serde(rename_all = "snake_case")]
pub enum InstallOperation {
    #[default]
    Install,
    Reinstall,
    Overwrite,
}

/// Content identity excludes pre-operation hashes, which are snapshots during reinstall.
pub fn recipe_identity(release: &PatchRelease) -> io::Result<String> {
    let recipe = release
        .recipe
        .as_ref()
        .ok_or_else(|| invalid("recipe_missing"))?;
    mapping_identity(
        release.appid,
        &release.release_id,
        &release.language,
        &recipe.artifact_sha256,
        &recipe.files,
    )
}

/// Same identity shape as [`recipe_identity`] for callers whose mapping is not
/// a signed catalog recipe (dynamic publisher ZIP).
pub fn mapping_identity(
    appid: u32,
    release_id: &str,
    language: &str,
    artifact_sha256: &str,
    mappings: &[FileMapping],
) -> io::Result<String> {
    let mappings: Vec<_> = mappings
        .iter()
        .map(|m| (&m.source, &m.destination, &m.installed_sha256))
        .collect();
    let bytes = serde_json::to_vec(&(appid, release_id, language, artifact_sha256, mappings))
        .map_err(|e| invalid(e.to_string()))?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlannedChange {
    pub path: String,
    pub action: String,
    pub original_sha256: Option<String>,
    /// Digest of the installed bytes. `None` before a direct extraction has
    /// produced them; archive-backed plans always set it during preparation.
    #[serde(default)]
    pub installed_sha256: Option<String>,
    pub size: u64,
    /// Archive member this change was extracted from (`None` for journals written
    /// before the field existed, or for non-recipe callers).
    ///
    /// The member *name* is the stable locator (design §4.2): prepare rejects
    /// duplicate or case-colliding member names and verifies that the name maps
    /// to exactly one member, so a later re-open (`write_archive_member` /
    /// `verified_archive_prefix`) resolves the same member by name. No persisted
    /// member index is needed while that uniqueness check holds.
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InstallPlan {
    #[serde(default)]
    pub operation: InstallOperation,
    #[serde(default)]
    pub recipe_sha256: Option<String>,
    pub plan_id: String,
    pub instance_id: String,
    pub release_id: String,
    pub catalog_revision: u64,
    pub created_at: u64,
    /// Legacy plan-expiry timestamp written before the local plan TTL was
    /// removed (design D01). Read-only compatibility for journals created by
    /// older builds: it is never written again and never gates anything.
    #[serde(default, skip_serializing)]
    pub expires_at: Option<u64>,
    pub install: GameInstall,
    pub changes: Vec<PlannedChange>,
    pub disk_requirement: u64,
    #[serde(default)]
    pub space_budget: Option<crate::installer::space::ZipSpaceBudget>,
    pub blockers: Vec<String>,
    /// Legacy diagnostic field, empty for new automatic tasks. Cooperating
    /// locks do not detect or stop a running game or Steam updater.
    #[serde(default)]
    pub preconditions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct Transaction {
    pub transaction_id: String,
    pub plan_id: String,
    pub instance_id: String,
    pub release_id: String,
    #[ts(type = "TransactionState")]
    pub state: String,
    pub error: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
    /// Whether this operation temporarily snapshots existing bytes for failure
    /// recovery. Successful new installations do not retain those snapshots.
    #[serde(default)]
    pub has_replacements: bool,
    /// Dynamic publisher selection identity (`zip-selection-*` / `exe-selection-*`).
    /// `None` for signed (`managed_zip`) transactions and for journals written
    /// before the field existed (p1-host-contract §1.1/§6.3).
    #[serde(default)]
    pub selection_id: Option<String>,
    /// Dynamic publisher content identity (`exe-content-*`). `None` for ZIP and
    /// signed transactions, and for journals written before the field existed.
    #[serde(default)]
    pub content_id: Option<String>,
    /// Direct EXE extraction: an unfinished journal is reported as incomplete
    /// and never blocks a fresh install. Legacy rows omit this field.
    #[serde(default)]
    pub direct: bool,
}

pub fn can_finalize_interrupted_direct(transaction: &Transaction) -> bool {
    transaction.direct
        && matches!(
            transaction.state.as_str(),
            "backing_up" | "applying" | "rolling_back" | "uninstalling" | "needs_recovery"
        )
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
pub struct TransactionRecord {
    #[serde(flatten)]
    pub transaction: Transaction,
    pub can_finalize_interrupted_direct: bool,
}

impl From<Transaction> for TransactionRecord {
    fn from(transaction: Transaction) -> Self {
        Self {
            can_finalize_interrupted_direct: can_finalize_interrupted_direct(&transaction),
            transaction,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ArchiveSource {
    path: PathBuf,
    sha256: String,
    size: u64,
    #[serde(default)]
    managed: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Job {
    plan: InstallPlan,
    transaction: Transaction,
    // pending -> backed_up -> writing -> installed -> restoring -> restored.
    progress: Vec<String>,
    // Relative directories whose creation intent was durably recorded.
    created_dirs: Vec<String>,
    #[serde(default)]
    uninstall_requested: bool,
    #[serde(default)]
    transient_recovery: bool,
    /// New jobs opt into durable file progress overlays. Old documents keep
    /// their original recovery representation when this field is absent.
    #[serde(default)]
    progress_format: u32,
    /// New task plans read members from this content-bound archive. Legacy
    /// plans omit it and keep the original stage-based recovery representation.
    #[serde(default)]
    archive_source: Option<ArchiveSource>,
}

fn invalid(code: impl Into<String>) -> io::Error {
    io::Error::other(code.into())
}
fn sql<T>(result: rusqlite::Result<T>) -> io::Result<T> {
    result.map_err(|e| invalid(format!("journal_error:{e}")))
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn valid_id(id: &str) -> io::Result<()> {
    if Uuid::parse_str(id).is_ok_and(|u| u.to_string() == id) {
        Ok(())
    } else {
        Err(invalid("invalid_transaction_id"))
    }
}
/// Check all existing ancestors, including ancestors outside the Steam library.
fn safe_path(path: &Path) -> io::Result<()> {
    if !path.is_absolute() {
        return Err(invalid("absolute_path_required"));
    }
    let mut current = PathBuf::new();
    let mut missing = false;
    for component in path.components() {
        if matches!(component, Component::ParentDir | Component::CurDir) {
            return Err(invalid("unsafe_path_component"));
        }
        current.push(component);
        // A bare Windows prefix is not a filesystem object.
        if matches!(component, Component::Prefix(_)) {
            continue;
        }
        if missing {
            continue;
        }
        match fs::symlink_metadata(&current) {
            Ok(m) if linked(&m) => return Err(invalid("linked_path")),
            Ok(_) => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => missing = true,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

// Resolve the existing ancestor first so Windows verbatim prefixes/casing cannot
// defeat overlap checks for a state directory that has not been created yet.
fn canonical_future(path: &Path) -> io::Result<PathBuf> {
    safe_path(path)?;
    let mut ancestor = path.to_owned();
    let mut suffix = Vec::new();
    while !ancestor.exists() {
        suffix.push(
            ancestor
                .file_name()
                .ok_or_else(|| invalid("invalid_state_path"))?
                .to_owned(),
        );
        if !ancestor.pop() {
            return Err(invalid("invalid_state_path"));
        }
    }
    let mut resolved = fs::canonicalize(ancestor)?;
    for part in suffix.into_iter().rev() {
        resolved.push(part);
    }
    Ok(resolved)
}

fn relative(path: &str) -> io::Result<PathBuf> {
    let result = catalog::relative_path(path)?;
    if path
        .split('/')
        .any(|s| s.to_lowercase().starts_with(".patchhub-"))
    {
        return Err(invalid("reserved_installer_path"));
    }
    Ok(result)
}

fn regular_file(path: &Path) -> io::Result<File> {
    safe_path(path)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Linux O_NOFOLLOW prevents the final component becoming a link between check and open.
        options.custom_flags(0x20000);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Open the reparse point itself, disallow other writers while hashing/copying.
        options.custom_flags(0x0020_0000).share_mode(1);
    }
    let file = options.open(path)?;
    let m = file.metadata()?;
    if !m.is_file() || linked(&m) {
        return Err(invalid("not_regular_file"));
    }
    ensure_single_link(&file, &m)?;
    Ok(file)
}

fn ensure_single_link(file: &File, m: &fs::Metadata) -> io::Result<()> {
    #[cfg(unix)]
    let _ = file;
    #[cfg(windows)]
    let _ = m;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if m.nlink() != 1 {
            return Err(invalid("hard_link_rejected"));
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        #[repr(C)]
        struct FileInformation {
            attributes: u32,
            times: [u32; 6],
            volume: u32,
            size_high: u32,
            size_low: u32,
            links: u32,
            index_high: u32,
            index_low: u32,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetFileInformationByHandle(
                handle: *mut std::ffi::c_void,
                info: *mut FileInformation,
            ) -> i32;
        }
        let mut info: FileInformation = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if info.links != 1 {
            return Err(invalid("hard_link_rejected"));
        }
    }
    Ok(())
}

fn sync_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        File::open(path)?.sync_all()?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

pub(crate) fn sync_directory(path: &Path) -> io::Result<()> {
    sync_dir(path)
}

/// Open a direct-extraction target for overwrite, or create it after making its
/// parents. Existing permissions are preserved by opening the existing inode;
/// links and non-regular files are rejected before any truncation.
pub(crate) fn open_direct_target(path: &Path) -> io::Result<File> {
    safe_path(path)?;
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() && !linked(&m) => {
            let mut opts = OpenOptions::new();
            opts.write(true);
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                opts.custom_flags(0x0020_0000);
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.custom_flags(0x2_0000);
            }
            let file = opts.open(path)?;
            if linked(&fs::symlink_metadata(path)?) {
                return Err(invalid("target_not_file"));
            }
            let m = file.metadata()?;
            if !m.is_file() || linked(&m) {
                return Err(invalid("target_not_file"));
            }
            // Reject extra links before truncating: a hard-linked game file is
            // shared with other paths and must not be emptied by a failed run.
            ensure_single_link(&file, &m)?;
            file.set_len(0)?;
            Ok(file)
        }
        Ok(_) => Err(invalid("target_not_file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let parent = path
                .parent()
                .ok_or_else(|| invalid("unsafe_path_component"))?;
            safe_path(parent)?;
            let mut missing = Vec::new();
            let mut current = parent;
            while !current.exists() {
                missing.push(current.to_path_buf());
                current = current
                    .parent()
                    .ok_or_else(|| invalid("unsafe_path_component"))?;
            }
            for dir in missing.iter().rev() {
                fs::create_dir(dir)?;
            }
            if let Some(top) = missing.last().and_then(|p| p.parent()) {
                sync_dir(top)?;
            }
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                opts.custom_flags(0x0020_0000);
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.custom_flags(0x2_0000);
            }
            Ok(opts.open(path)?)
        }
        Err(e) => Err(e),
    }
}

/// Legacy/default transactional root for a state dir: the state dir itself.
///
/// P1's `installer/rust-v1/` schema roots transactions under
/// [`crate::installer::InstallerPaths::root`] instead; callers that opt in pass
/// that root to [`Store::open_at`].
pub fn transaction_root(state_dir: &Path) -> PathBuf {
    state_dir.to_path_buf()
}

pub(crate) struct Store {
    root: PathBuf,
    conn: Connection,
    has_progress: bool,
    _lock: Option<File>,
}
impl Store {
    /// Opens the transactional store with an explicit root, letting callers
    /// point `journal.lock` / `journal.sqlite` / `jobs/` at the P1 installer
    /// directory (`<state_dir>/installer/rust-v1/`).
    pub(crate) fn open_at(root: &Path) -> io::Result<Self> {
        let root = std::path::absolute(root)?;
        safe_path(&root)?;
        fs::create_dir_all(&root)?;
        safe_path(&root)?;
        let root = fs::canonicalize(root)?;
        for name in [
            "journal.lock",
            "journal.sqlite",
            "journal.sqlite-wal",
            "journal.sqlite-shm",
            "journal.sqlite-journal",
            "jobs",
        ] {
            let path = root.join(name);
            safe_path(&path)?;
            if name != "jobs" && path.exists() {
                match regular_file(&path) {
                    Ok(file) => drop(file),
                    Err(error) if name == "journal.lock" && error.raw_os_error() == Some(32) => {
                        return Err(invalid("installer_busy"))
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.join("journal.lock"))?;
        lock.try_lock_exclusive()
            .map_err(|_| invalid("installer_busy"))?;
        // A single cooperating writer and DELETE journaling avoid unvalidated WAL files.
        let conn = sql(Connection::open(root.join("journal.sqlite")))?;
        sql(conn.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON; CREATE TABLE IF NOT EXISTS jobs(id TEXT PRIMARY KEY NOT NULL, document TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS job_progress(job_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE, item INTEGER NOT NULL, state TEXT NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY(job_id,item));
            CREATE TABLE IF NOT EXISTS job_directories(job_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE, item INTEGER NOT NULL, path TEXT NOT NULL, PRIMARY KEY(job_id,item));"))?;
        fs::create_dir_all(root.join("jobs"))?;
        Ok(Self {
            root,
            conn,
            has_progress: true,
            _lock: Some(lock),
        })
    }

    /// Opens a **read-only** snapshot of the journal without taking the
    /// cross-process write lock (p0-contracts §4.1). Used by `scan` /
    /// `list_transactions` so a cooperating writer is not reported as busy.
    pub(crate) fn open_ro(root: &Path) -> io::Result<Self> {
        let root = std::path::absolute(root)?;
        safe_path(&root)?;
        let database = root.join("journal.sqlite");
        if !database.exists() {
            return Err(invalid("installer_state_missing"));
        }
        let root = fs::canonicalize(&root)?;
        let database = root.join("journal.sqlite");
        let conn =
            Connection::open_with_flags(&database, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|e| invalid(format!("journal_error:{e}")))?;
        // An `init_atomic` bootstrap leaves an empty journal until the first
        // writer creates the schema; an absent `jobs` table means "no
        // transactions" for read-only callers.
        let has_jobs: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='jobs')",
                [],
                |row| row.get(0),
            )
            .map_err(|e| invalid(format!("journal_error:{e}")))?;
        if !has_jobs {
            return Err(invalid("installer_state_missing"));
        }
        let has_progress: bool = sql(conn.query_row(
            "SELECT count(*)=2 FROM sqlite_master WHERE type='table' AND name IN ('job_progress','job_directories')",
            [], |row| row.get(0),
        ))?;
        Ok(Self {
            root,
            conn,
            has_progress,
            _lock: None,
        })
    }
    fn directory(&self, id: &str) -> io::Result<PathBuf> {
        valid_id(id)?;
        Ok(self.root.join("jobs").join(id))
    }
    fn item(&self, id: &str, index: usize, kind: &str) -> io::Result<PathBuf> {
        Ok(self.directory(id)?.join(format!("{index}.{kind}")))
    }
    fn save(&self, job: &mut Job) -> io::Result<()> {
        job.transaction.updated_at = now();
        let document = serde_json::to_string(job).map_err(|e| invalid(e.to_string()))?;
        sql(self.conn.execute_batch("SAVEPOINT save_job"))?;
        let result = (|| {
            sql(self.conn.execute("INSERT INTO jobs(id,document) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET document=excluded.document", params![job.plan.plan_id, document]))?;
            sql(self.conn.execute(
                "DELETE FROM job_progress WHERE job_id=?1",
                [&job.plan.plan_id],
            ))?;
            sql(self.conn.execute(
                "DELETE FROM job_directories WHERE job_id=?1",
                [&job.plan.plan_id],
            ))?;
            sql(self.conn.execute_batch("RELEASE save_job"))
        })();
        if result.is_err() {
            let _ = self
                .conn
                .execute_batch("ROLLBACK TO save_job; RELEASE save_job");
        }
        result
    }
    fn load(&self, id: &str) -> io::Result<Job> {
        valid_id(id)?;
        // Base and overlay are read in one SQL snapshot. Old stores need no
        // migration for read-only scans; their documents default to format 0.
        let query = if self.has_progress {
            "SELECT document,
            (SELECT json_group_array(json_array(item,state)) FROM (SELECT item,state FROM job_progress WHERE job_id=?1 ORDER BY item)),
            (SELECT max(updated_at) FROM job_progress WHERE job_id=?1),
            (SELECT json_group_array(json_array(item,path)) FROM (SELECT item,path FROM job_directories WHERE job_id=?1 ORDER BY item))
            FROM jobs WHERE id=?1"
        } else {
            "SELECT document,'[]',NULL,'[]' FROM jobs WHERE id=?1"
        };
        let (document, progress, updated, directories): (String, String, Option<i64>, String) =
            sql(self.conn.query_row(query, [id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            }))?;
        let mut job: Job =
            serde_json::from_str(&document).map_err(|_| invalid("journal_invalid"))?;
        if job.progress_format == 1 {
            if !self.has_progress {
                return Err(invalid("journal_progress_missing"));
            }
            let deltas: Vec<(usize, String)> =
                serde_json::from_str(&progress).map_err(|_| invalid("journal_invalid"))?;
            for (index, state) in deltas {
                *job.progress
                    .get_mut(index)
                    .ok_or_else(|| invalid("journal_invalid"))? = state;
            }
            let dirs: Vec<(usize, String)> = serde_json::from_str(&directories)
                .map_err(|_| invalid("journal_invalid_directory"))?;
            for (index, path) in dirs {
                if index != job.created_dirs.len() {
                    return Err(invalid("journal_invalid_directory"));
                }
                job.created_dirs.push(path);
            }
            if let Some(updated) = updated {
                let updated = u64::try_from(updated).map_err(|_| invalid("journal_invalid"))?;
                job.transaction.updated_at = job.transaction.updated_at.max(updated);
            }
        }
        validate_job(&job, id)?;
        Ok(job)
    }
    fn ids(&self) -> io::Result<Vec<String>> {
        let mut statement = sql(self.conn.prepare("SELECT id FROM jobs ORDER BY id"))?;
        let rows = sql(statement.query_map([], |row| row.get(0)))?;
        rows.map(sql).collect()
    }
}

fn validate_job(job: &Job, id: &str) -> io::Result<()> {
    if let Some(source) = &job.archive_source {
        if !source.path.is_absolute()
            || !valid_hash(&source.sha256)
            || source.size == 0
            || job.plan.changes.iter().any(|c| c.source.is_none())
        {
            return Err(invalid("journal_invalid_archive_source"));
        }
    }
    let p = &job.plan;
    if p.plan_id != id
        || job.transaction.plan_id != id
        || job.transaction.transaction_id != id
        || p.instance_id != p.install.instance_id
        || job.transaction.instance_id != p.instance_id
        || job.transaction.release_id != p.release_id
        || job.progress_format > 1
        || p.changes.is_empty()
        || job.progress.len() != p.changes.len()
    {
        return Err(invalid("journal_invalid"));
    }
    if p.recipe_sha256.as_ref().is_some_and(|h| !valid_hash(h)) {
        return Err(invalid("journal_invalid_identity"));
    }
    if ![
        "planned",
        "backing_up",
        "applying",
        "committed",
        "superseded",
        "uninstalling",
        "rolling_back",
        "rolled_back",
        "uninstalled",
        "needs_recovery",
        "failed",
    ]
    .contains(&job.transaction.state.as_str())
        || job.progress.iter().any(|state| {
            ![
                "pending",
                "backed_up",
                "writing",
                "installed",
                "restoring",
                "restored",
            ]
            .contains(&state.as_str())
        })
    {
        return Err(invalid("journal_invalid_state"));
    }
    if ["committed", "superseded"].contains(&job.transaction.state.as_str())
        && !job.uninstall_requested
        && job.progress.iter().any(|state| state != "installed")
    {
        return Err(invalid("journal_invalid_terminal"));
    }
    if ["rolled_back", "uninstalled"].contains(&job.transaction.state.as_str())
        && !job.progress.iter().all(|state| state == "restored")
        && !(job.transaction.state == "rolled_back"
            && job.progress.iter().all(|state| state == "pending"))
    {
        return Err(invalid("journal_invalid_terminal"));
    }
    let mut names = HashSet::new();
    for change in &p.changes {
        if job.transaction.direct {
            crate::installer::zip_recipe::relative(&change.path)?;
        } else {
            relative(&change.path)?;
        }
        if (!job.transaction.direct && !names.insert(change.path.to_lowercase()))
            || change
                .installed_sha256
                .as_ref()
                .is_some_and(|h| !valid_hash(h))
            || change
                .original_sha256
                .as_ref()
                .is_some_and(|h| !valid_hash(h))
        {
            return Err(invalid("journal_invalid"));
        }
    }
    let parents: HashSet<&str> = p
        .changes
        .iter()
        .flat_map(|c| c.path.match_indices('/').map(|(at, _)| &c.path[..at]))
        .collect();
    let mut seen_dirs = HashSet::new();
    for dir in &job.created_dirs {
        relative(dir)?;
        if !parents.contains(dir.as_str()) || !seen_dirs.insert(dir) {
            return Err(invalid("journal_invalid_directory"));
        }
    }
    Ok(())
}

fn game_lock(install: &GameInstall) -> io::Result<File> {
    let path = install.install_path.join(".patchhub.lock");
    safe_path(&path)?;
    if path.exists() {
        drop(regular_file(&path)?);
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    file.try_lock_exclusive()
        .map_err(|_| invalid("game_busy"))?;
    Ok(file)
}

/// Read-only variant of [`get_plan_at`] for `scan`/`preview` projections
/// (p0-contracts §4.1). Uses the shared read-only snapshot ([`Store::open_ro`]):
/// it never takes the exclusive `journal.lock` and never creates the installer
/// root, so a cooperating writer is not reported as `installer_busy`.
pub fn get_plan_ro(root: &Path, plan_id: &str) -> io::Result<InstallPlan> {
    Ok(Store::open_ro(root)?.load(plan_id)?.plan)
}

pub(crate) fn discard_plan_checked_at(
    root: &Path,
    plan_id: &str,
    validate: impl Fn(&InstallPlan) -> io::Result<()>,
) -> io::Result<Transaction> {
    let store = Store::open_at(root)?;
    let mut job = store.load(plan_id)?;
    validate(&job.plan)?;
    let _lock = game_lock(&job.plan.install)?;
    if job.transaction.state != "planned" {
        return Err(invalid("plan_already_consumed"));
    }
    revoke(&store, plan_id)?;
    job.transaction.state = "rolled_back".into();
    job.transaction.error = Some("task_cancelled".into());
    store.save(&mut job)?;
    let cleanup = (|| {
        for i in 0..job.plan.changes.len() {
            let path = store.item(plan_id, i, "stage")?;
            safe_path(&path)?;
            match fs::remove_file(path) {
                Ok(()) => (),
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(e),
            }
        }
        Ok(())
    })();
    record_cleanup_result(&store, &mut job, cleanup);
    Ok(job.transaction)
}

/// Cache cleanup must retain sources referenced by unfinished new journals.
pub(crate) fn protected_archive_sources_at(root: &Path) -> io::Result<Vec<PathBuf>> {
    let store = match Store::open_ro(root) {
        Ok(store) => store,
        Err(e)
            if e.kind() == io::ErrorKind::NotFound
                || e.to_string() == "installer_state_missing" =>
        {
            return Ok(Vec::new())
        }
        Err(e) => return Err(e),
    };
    let mut sources = Vec::new();
    for id in store.ids()? {
        let job = store.load(&id)?;
        if !["committed", "superseded", "rolled_back", "uninstalled"]
            .contains(&job.transaction.state.as_str())
        {
            if let Some(source) = job.archive_source {
                // Only non-managed sources point into the shared download cache
                // and must be retained for cache cleanup. A managed source is the
                // journal-owned plan archive (`jobs/<id>/payload.zip`) and is
                // released with its own journal, never by the cache cleaner.
                if source.managed {
                    continue;
                }
                match fs::canonicalize(&source.path) {
                    Ok(path) => sources.push(path),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                    Err(e) => return Err(e),
                }
            }
        }
    }
    Ok(sources)
}

/// One resolved direct-extraction target, already checked to be inside the game.
#[derive(Debug)]
pub(crate) struct DirectTarget {
    pub path: String,
    pub file: PathBuf,
}

/// Holds the target lock and the in-memory result. History is auxiliary: an
/// unavailable journal never prevents writing the selected directory.
#[derive(Debug)]
pub(crate) struct DirectPlan {
    pub plan_id: String,
    pub targets: Vec<DirectTarget>,
    root: PathBuf,
    job: Job,
    pub _lock: File,
}
impl DirectPlan {
    pub(crate) fn warning(&mut self, warning: impl std::fmt::Display) {
        let warning = warning.to_string();
        match &mut self.job.transaction.error {
            Some(existing) => {
                existing.push_str("; ");
                existing.push_str(&warning);
            }
            error @ None => *error = Some(warning),
        }
    }
    fn save_history(&mut self) {
        let result = (|| {
            let store = Store::open_at(&self.root)?;
            fs::create_dir_all(store.directory(&self.plan_id)?)?;
            store.save(&mut self.job)
        })();
        if let Err(error) = result {
            self.warning(format!("history_save_failed: {error}"));
        }
    }
}

/// Resolve relative paths without imposing case, Unicode or Steam-state gates.
#[allow(clippy::too_many_arguments)]
pub(crate) fn begin_direct_at(
    root: &Path,
    install: &GameInstall,
    release_id: &str,
    selection_id: Option<&str>,
    content_id: Option<&str>,
    operation: InstallOperation,
    files: &[(String, u64)],
    recipe_sha256: Option<&str>,
) -> io::Result<DirectPlan> {
    if !install.install_path.is_absolute() || !install.install_path.is_dir() {
        return Err(invalid("unsafe_game_root"));
    }
    safe_path(&install.install_path)?;
    let state = std::path::absolute(root)?;
    let game = fs::canonicalize(&install.install_path)?;
    if game.starts_with(&state) || state.starts_with(&game) {
        return Err(invalid("install_or_state_path_outside_boundary"));
    }
    let lock = game_lock(install)?;
    if files.is_empty() {
        return Err(invalid("empty_archive"));
    }
    let mut changes: Vec<PlannedChange> = Vec::new();
    let mut targets = Vec::with_capacity(files.len());
    let mut disk = 0u64;
    for (path, size) in files {
        crate::installer::zip_recipe::relative(path)?;
        let dest = install.install_path.join(path);
        safe_path(&dest)?;
        disk = disk
            .checked_add(*size)
            .ok_or_else(|| invalid("size_overflow"))?;
        let change = PlannedChange {
            path: path.clone(),
            action: if dest.exists() { "replace" } else { "add" }.into(),
            original_sha256: None,
            installed_sha256: None,
            size: *size,
            source: None,
        };
        if let Some(previous) = changes.iter_mut().find(|c| c.path == *path) {
            *previous = change;
        } else {
            changes.push(change);
        }
        targets.push(DirectTarget {
            path: path.clone(),
            file: dest,
        });
    }
    let id = Uuid::new_v4().to_string();
    let plan = InstallPlan {
        operation,
        recipe_sha256: recipe_sha256.map(str::to_owned),
        plan_id: id.clone(),
        instance_id: install.instance_id.clone(),
        release_id: release_id.to_owned(),
        catalog_revision: 0,
        created_at: now(),
        expires_at: None,
        install: serde_json::from_value(
            serde_json::to_value(install).map_err(|e| invalid(e.to_string()))?,
        )
        .map_err(|e| invalid(e.to_string()))?,
        changes,
        disk_requirement: disk,
        space_budget: None,
        blockers: Vec::new(),
        preconditions: Vec::new(),
    };
    let transaction = Transaction {
        transaction_id: id.clone(),
        plan_id: id.clone(),
        instance_id: plan.instance_id.clone(),
        release_id: plan.release_id.clone(),
        state: "applying".into(),
        error: None,
        created_at: now(),
        updated_at: now(),
        has_replacements: false,
        selection_id: selection_id.map(str::to_owned),
        content_id: content_id.map(str::to_owned),
        direct: true,
    };
    let job = Job {
        progress: vec!["pending".into(); plan.changes.len()],
        plan,
        transaction,
        created_dirs: Vec::new(),
        uninstall_requested: false,
        transient_recovery: false,
        progress_format: 1,
        archive_source: None,
    };
    let mut plan = DirectPlan {
        plan_id: id,
        targets,
        root: root.to_path_buf(),
        job,
        _lock: lock,
    };
    plan.save_history();
    Ok(plan)
}

/// Commit the actual stream result. Duplicate paths retain the last digest.
pub(crate) fn commit_direct_at(
    plan: &mut DirectPlan,
    installed: &[(String, String)],
) -> io::Result<Transaction> {
    // Use the target filesystem's resolved names for history only. On Windows,
    // differently cased members can overwrite the same file; Linux may keep
    // both. The receipt must describe the final write to each actual file.
    let mut destinations = HashSet::new();
    let mut final_paths = HashSet::new();
    let mut warnings = Vec::new();
    for (path, _) in installed.iter().rev() {
        let destination = plan.job.plan.install.install_path.join(path);
        match fs::canonicalize(&destination) {
            Ok(destination) => {
                if !destinations.insert(destination) {
                    continue;
                }
            }
            Err(error) => warnings.push(format!("history_target_lookup_failed: {path}: {error}")),
        }
        final_paths.insert(path.as_str());
    }
    for warning in warnings {
        plan.warning(warning);
    }
    plan.job
        .plan
        .changes
        .retain(|change| final_paths.contains(change.path.as_str()));
    let observed: std::collections::HashMap<&str, &str> = installed
        .iter()
        .map(|(p, s)| (p.as_str(), s.as_str()))
        .collect();
    for change in &mut plan.job.plan.changes {
        let sha = observed
            .get(change.path.as_str())
            .ok_or_else(|| invalid("missing_member_digest"))?;
        if !valid_hash(sha) {
            return Err(invalid("invalid_member_digest"));
        }
        change.installed_sha256 = Some((*sha).into());
    }
    plan.job.progress = vec!["installed".into(); plan.job.plan.changes.len()];
    plan.job.transaction.state = "committed".into();
    plan.job.transaction.updated_at = now();
    operation::committed();
    plan.save_history();
    // Superseding old history is descriptive and must not alter extraction.
    let supersede = (|| {
        let store = Store::open_at(&plan.root)?;
        for id in store.ids()? {
            if id == plan.plan_id {
                continue;
            }
            let mut previous = store.load(&id)?;
            if previous.plan.instance_id == plan.job.plan.instance_id
                && previous.transaction.state == "committed"
            {
                previous.transaction.state = "superseded".into();
                store.save(&mut previous)?;
            }
        }
        Ok::<_, io::Error>(())
    })();
    if let Err(error) = supersede {
        plan.warning(format!("history_update_failed: {error}"));
    }
    Ok(plan.job.transaction.clone())
}

pub(crate) fn fail_direct_at(plan: &mut DirectPlan, error: &str) -> io::Result<Transaction> {
    plan.job.transaction.state = "failed".into();
    let warnings = plan.job.transaction.error.take();
    plan.job.transaction.error = Some(error.to_owned());
    if let Some(warnings) = warnings {
        plan.warning(warnings);
    }
    plan.job.transaction.updated_at = now();
    plan.save_history();
    Ok(plan.job.transaction.clone())
}

pub(crate) fn recover_checked_at(
    root: &Path,
    _validate: impl Fn(&InstallPlan) -> io::Result<()>,
) -> io::Result<Vec<Transaction>> {
    let ids = match Store::open_ro(root) {
        Ok(store) => store.ids()?,
        Err(error) if error.to_string() == "installer_state_missing" => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let store = Store::open_at(root)?;
    let mut result = Vec::new();
    for id in store.ids()? {
        let mut job = store.load(&id)?;
        if !can_finalize_interrupted_direct(&job.transaction) {
            continue;
        }
        job.transaction.has_replacements = job.plan.changes.iter().any(|c| c.action != "add");
        if [
            "planned",
            "rolled_back",
            "uninstalled",
            "superseded",
            "failed",
            "committed",
        ]
        .contains(&job.transaction.state.as_str())
        {
            continue;
        }
        match game_lock(&job.plan.install) {
            Ok(lock) => drop(lock),
            Err(error) if error.to_string() == "game_busy" => continue,
            Err(_) => {}
        }
        job.transaction.state = "failed".into();
        job.transaction.error = Some("install_incomplete".into());
        job.transaction.updated_at = now();
        store.save(&mut job)?;
        result.push(job.transaction);
    }
    Ok(result)
}

pub fn list_transactions(state_dir: &Path) -> io::Result<Vec<Transaction>> {
    list_transactions_at(&transaction_root(state_dir))
}

/// Frozen read-only journal facts. Committed plans and transactions are read
/// through the same connection and SQL snapshot; projection never reopens it.
#[derive(Debug, Default)]
pub struct TransactionSnapshot {
    state_root: Option<PathBuf>,
    transactions: Vec<Transaction>,
    current_commits: HashMap<String, (u64, Option<usize>)>,
    plans: HashMap<String, InstallPlan>,
    diagnostics: Vec<SnapshotDiagnostic>,
    incomplete_receipts: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SnapshotDiagnostic {
    pub code: String,
    pub path: PathBuf,
    pub message: String,
}

impl TransactionSnapshot {
    /// Uses the existing installer/rust-v1 store without initialization or writes.
    pub fn load_ro(state_dir: &Path, steam: &steam::ScanReport) -> io::Result<Self> {
        validate_projection_state(state_dir, &steam.installs)?;
        let root = crate::installer::InstallerPaths::new(state_dir)
            .root()
            .to_owned();
        let mut snapshot = Self {
            state_root: Some(std::path::absolute(state_dir)?),
            ..Self::default()
        };
        // Validate the actual database and journal paths as well as their root.
        for name in [
            "journal.sqlite",
            "journal.sqlite-wal",
            "journal.sqlite-shm",
            "journal.sqlite-journal",
        ] {
            safe_path(&root.join(name))?;
        }
        let store = match Store::open_ro(&root) {
            Ok(store) => store,
            Err(error) if error.to_string() == "installer_state_missing" => return Ok(snapshot),
            Err(error) => {
                snapshot.incomplete_receipts = true;
                snapshot.diagnostics.push(SnapshotDiagnostic {
                    code: "transaction_snapshot_unreadable".into(),
                    path: root,
                    message: error.to_string(),
                });
                return Ok(snapshot);
            }
        };
        sql(store.conn.execute_batch("BEGIN DEFERRED TRANSACTION"))?;
        let ids = match store.ids() {
            Ok(ids) => ids,
            Err(error) => {
                snapshot.incomplete_receipts = true;
                snapshot.diagnostics.push(SnapshotDiagnostic {
                    code: "transaction_snapshot_unreadable".into(),
                    path: root,
                    message: error.to_string(),
                });
                return Ok(snapshot);
            }
        };
        for id in ids {
            match store.load(&id) {
                Ok(mut job) => {
                    job.transaction.has_replacements =
                        job.plan.changes.iter().any(|change| change.action != "add");
                    if job.transaction.state == "committed" {
                        snapshot.plans.insert(job.plan.plan_id.clone(), job.plan);
                    }
                    snapshot.transactions.push(job.transaction);
                }
                Err(error) => {
                    // Preserve the current receipt identity if only its plan/overlay is
                    // corrupt. An unreadable newest plan must never select an older one.
                    #[derive(Deserialize)]
                    struct ReceiptOnly {
                        transaction: Transaction,
                    }
                    let document: rusqlite::Result<String> = store.conn.query_row(
                        "SELECT document FROM jobs WHERE id=?1",
                        [&id],
                        |row| row.get(0),
                    );
                    let mut recovered_identity = false;
                    if let Ok(document) = document {
                        if let Ok(mut receipt) = serde_json::from_str::<ReceiptOnly>(&document) {
                            if receipt.transaction.plan_id == id
                                && receipt.transaction.transaction_id == id
                            {
                                // Failed overlay validation must not discard its newer
                                // timestamp and make an older receipt win the selection.
                                let updated: rusqlite::Result<Option<i64>> = if store.has_progress {
                                    store.conn.query_row(
                                        "SELECT max(updated_at) FROM job_progress WHERE job_id=?1",
                                        [&id],
                                        |row| row.get(0),
                                    )
                                } else {
                                    Ok(None)
                                };
                                let updated = match updated {
                                    Ok(Some(value)) => u64::try_from(value).ok(),
                                    Ok(None) => Some(receipt.transaction.updated_at),
                                    Err(_) => None,
                                };
                                if let Some(updated) = updated {
                                    receipt.transaction.updated_at =
                                        receipt.transaction.updated_at.max(updated);
                                    snapshot.transactions.push(receipt.transaction);
                                    recovered_identity = true;
                                }
                            }
                        }
                    }
                    snapshot.incomplete_receipts |= !recovered_identity;
                    snapshot.diagnostics.push(SnapshotDiagnostic {
                        code: "transaction_plan_unreadable".into(),
                        path: root.join("jobs").join(id),
                        message: error.to_string(),
                    });
                }
            }
        }
        snapshot.index_current_commits();
        Ok(snapshot)
    }

    /// Builds owned fixed facts for callers which already hold a trusted snapshot.
    /// Projection still validates each matched plan's instance and game paths.
    pub fn from_records(transactions: Vec<Transaction>, plans: Vec<InstallPlan>) -> Self {
        let mut snapshot = Self {
            state_root: None,
            transactions,
            current_commits: HashMap::new(),
            plans: plans
                .into_iter()
                .map(|plan| (plan.plan_id.clone(), plan))
                .collect(),
            diagnostics: Vec::new(),
            incomplete_receipts: false,
        };
        snapshot.index_current_commits();
        snapshot
    }
    fn index_current_commits(&mut self) {
        use std::cmp::Ordering;
        for (index, receipt) in self.transactions.iter().enumerate() {
            if receipt.state != "committed" {
                continue;
            }
            let (timestamp, current) = self
                .current_commits
                .entry(receipt.instance_id.clone())
                .or_insert((receipt.updated_at, Some(index)));
            match receipt.updated_at.cmp(timestamp) {
                Ordering::Greater => {
                    *timestamp = receipt.updated_at;
                    *current = Some(index);
                }
                // Receipt IDs are random and cannot resolve a same-second tie.
                Ordering::Equal if *current != Some(index) => *current = None,
                _ => {}
            }
        }
    }
    pub(crate) fn current_commit(
        &self,
        instance_id: &str,
    ) -> Result<Option<&Transaction>, &'static str> {
        if !self.receipts_complete() {
            return Err("transaction_snapshot_unreadable");
        }
        match self.current_commits.get(instance_id) {
            Some((_, Some(index))) => Ok(Some(&self.transactions[*index])),
            Some((_, None)) => Err("committed_transaction_ambiguous"),
            None => Ok(None),
        }
    }
    pub fn receipts_complete(&self) -> bool {
        !self.incomplete_receipts
    }
    pub fn transactions(&self) -> &[Transaction] {
        &self.transactions
    }
    pub fn plan(&self, plan_id: &str) -> Option<&InstallPlan> {
        self.plans.get(plan_id)
    }
    pub fn diagnostics(&self) -> &[SnapshotDiagnostic] {
        &self.diagnostics
    }
    pub fn state_root(&self) -> Option<&Path> {
        self.state_root.as_deref()
    }
}

/// Shared direct-API state boundary for read-only snapshots and projection.
pub(crate) fn validate_projection_state(
    state_dir: &Path,
    installs: &[GameInstall],
) -> io::Result<()> {
    let state = canonical_future(&std::path::absolute(state_dir)?)?;
    for game in installs {
        let game_path = canonical_future(&std::path::absolute(&game.install_path)?)?;
        if state.starts_with(&game_path) || game_path.starts_with(&state) {
            return Err(invalid("state_overlaps_game"));
        }
    }
    Ok(())
}

/// Explicit-root variant of [`list_transactions`] using a read-only snapshot
/// that does not take the `journal.lock` exclusive lock (p0-contracts §4.1).
pub fn list_transactions_at(root: &Path) -> io::Result<Vec<Transaction>> {
    let store = match Store::open_ro(root) {
        Ok(store) => store,
        Err(error) if error.to_string() == "installer_state_missing" => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut result = Vec::new();
    for id in store.ids()? {
        let mut job = store.load(&id)?;
        job.transaction.has_replacements =
            job.plan.changes.iter().any(|change| change.action != "add");
        result.push(job.transaction);
    }
    Ok(result)
}

fn revoke(store: &Store, id: &str) -> io::Result<()> {
    let directory = store.directory(id)?;
    fs::create_dir_all(&directory)?;
    let marker = directory.join("revoked");
    safe_path(&marker)?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(marker)?;
    file.sync_all()?;
    sync_dir(&directory)
}

fn record_cleanup_result(store: &Store, job: &mut Job, cleanup: io::Result<()>) {
    let previous_error = job.transaction.error.as_deref().and_then(|error| {
        if error.starts_with("cleanup_pending:") {
            None
        } else {
            Some(
                error
                    .split("; cleanup_pending:")
                    .next()
                    .unwrap_or(error)
                    .to_owned(),
            )
        }
    });
    if let Err(error) = cleanup {
        job.transaction.error = Some(format!(
            "{}cleanup_pending:{error}",
            previous_error.map(|e| format!("{e}; ")).unwrap_or_default()
        ));
        let _ = store.save(job);
    } else if previous_error != job.transaction.error {
        job.transaction.error = previous_error;
        let _ = store.save(job);
    }
}

#[cfg(test)]
#[path = "../tests/install/transaction_binding.rs"]
mod transaction_binding_tests;
