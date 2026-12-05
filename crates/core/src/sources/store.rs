//! Persistent `rust-v1` store: atomic writes, short lock + monotonic revision,
//! current-schema index/detail/match persistence.
//!
//! First open initializes the Rust default state directly; the legacy Python
//! `<state_dir>/sources/` namespace is never read (p0-contracts §1.3, §7.3).

use super::model::{DetailRecord, GameMatchRecord, SettingsFile, SourceIndex, SourceStatus};
use super::{
    canonical, invalid, Result, SOURCE_DETAIL_SCHEMA_VERSION, SOURCE_INDEX_SCHEMA_VERSION,
    SOURCE_SETTINGS_SCHEMA_VERSION, STORE_SCHEMA_VERSION,
};
use fs2::FileExt;
use serde::{de::DeserializeOwned, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SHORT_LOCK_TIMEOUT: Duration = Duration::from_secs(2);
const WRITE_RETRY_DELAY: Duration = Duration::from_millis(20);
const WRITE_RETRIES: u32 = 5;

/// Namespace layout (design §4.1).
#[derive(Debug, Clone)]
pub struct StorePaths {
    root: PathBuf,
}

impl StorePaths {
    pub fn new(state_dir: &Path) -> Self {
        Self {
            root: state_dir.join("sources").join("rust-v1"),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn schema(&self) -> PathBuf {
        self.root.join("schema.json")
    }

    pub fn settings(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    pub fn settings_lock(&self) -> PathBuf {
        self.root.join("settings.lock")
    }

    pub fn cache(&self, source_id: &str) -> PathBuf {
        self.root.join("cache").join(format!("{source_id}.json"))
    }

    pub fn status(&self, source_id: &str) -> PathBuf {
        self.root.join("status").join(format!("{source_id}.json"))
    }

    pub fn discovery(&self, source_id: &str, appid: u32) -> PathBuf {
        self.root
            .join("discovery")
            .join(source_id)
            .join(format!("{appid}.json"))
    }

    pub fn discovery_index(&self, source_id: &str) -> PathBuf {
        self.root
            .join("discovery-index")
            .join(format!("{source_id}.json"))
    }

    /// Published per-source index snapshot (schema 2).
    pub fn index(&self, source_id: &str) -> PathBuf {
        self.root.join("index").join(format!("{source_id}.json"))
    }

    /// Unpublished update progress for a source (same shape as [`Self::index`]);
    /// removed after a complete update publishes the official snapshot.
    pub fn index_progress(&self, source_id: &str) -> PathBuf {
        self.root
            .join("index-progress")
            .join(format!("{source_id}.json"))
    }

    /// Per-source detail cache directory.
    pub fn details(&self, source_id: &str) -> PathBuf {
        self.root.join("details").join(source_id)
    }

    /// Shared detail record for one canonical page (schema 2).
    pub fn detail(&self, source_id: &str, key: &str) -> PathBuf {
        self.details(source_id).join(format!("{key}.json"))
    }

    /// Persisted match record for one AppID (schema 2).
    pub fn matches(&self, appid: u32) -> PathBuf {
        self.root.join("matches").join(format!("{appid}.json"))
    }

    /// Subdirectories under `sources/rust-v1/` that hold rebuildable game/source cache data.
    pub fn cleanable_cache_dirs(&self) -> Vec<PathBuf> {
        GAME_CACHE_DIRS
            .iter()
            .map(|name| self.root.join(name))
            .collect()
    }
}

pub const GAME_CACHE_DIRS: [&str; 8] = [
    "index",
    "index-progress",
    "details",
    "matches",
    "discovery",
    "discovery-index",
    "status",
    "cache",
];

/// `sha256(canonical_page)` truncated to 32 lowercase hex characters
/// (p1-contract §2). The page is expected to already be `canonical_page_url()`.
pub fn detail_key(canonical_page: &str) -> String {
    let digest = format!("{:x}", Sha256::digest(canonical_page.as_bytes()));
    digest[..32].to_string()
}

/// RAII guard releasing the advisory `settings.lock`.
struct FileLock(File);

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Owns `<state_dir>/sources/rust-v1` and the in-memory `settings.json`.
pub struct SourceStore {
    paths: StorePaths,
    settings: Mutex<SettingsFile>,
    /// In-process serialization; the file lock covers cross-process.
    lock: Mutex<()>,
}

impl SourceStore {
    /// Opens the current store or initializes a new Rust namespace.
    /// The legacy Python `sources/` namespace is never read.
    pub fn open(state_dir: &Path) -> Result<Self> {
        let paths = StorePaths::new(state_dir);
        ensure_directory(paths.root())?;
        let store = Self {
            paths,
            settings: Mutex::new(default_settings()),
            lock: Mutex::new(()),
        };
        // Serialize initialization/format upgrades with normal settings edits.
        let _file = store.acquire_file_lock()?;
        let settings_present = store.paths.settings().exists();
        // The completion marker is not the source of truth for user state: a
        // missing/corrupt `schema.json` must never discard an intact
        // `settings.json` (F7). Reuse persisted settings whenever they exist.
        if settings_present {
            *store.settings_guard()? = store.load_settings()?;
        }
        let schema_current = store.schema_is_current()?;
        if !settings_present {
            store.save_settings()?;
        }
        if !schema_current {
            store.write_schema_marker()?;
        }
        Ok(store)
    }

    /// Opens an existing source namespace without creating, repairing, or writing files.
    /// A wholly absent namespace is handled by `SourceSnapshot::load` before this call.
    ///
    /// Linked and non-current state is rejected without changing files.
    pub(crate) fn open_readonly(state_dir: &Path) -> Result<Self> {
        let paths = StorePaths::new(state_dir);
        let metadata = fs::symlink_metadata(paths.root())?;
        if linked(&metadata) || !metadata.is_dir() {
            return Err(invalid("linked_source_state"));
        }
        let settings_bytes = read_bounded(&paths.settings())?;
        let schema_bytes = read_bounded(&paths.schema())?;
        if settings_bytes.is_none() && schema_bytes.is_none() {
            return Err(invalid("invalid_source_state"));
        }
        if let Some(bytes) = schema_bytes {
            let marker: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|error| invalid(error.to_string()))?;
            let version = marker
                .get("schema_version")
                .and_then(serde_json::Value::as_u64);
            if version != Some(STORE_SCHEMA_VERSION as u64) {
                return Err(invalid("invalid_source_schema"));
            }
        }
        let settings: SettingsFile = if let Some(bytes) = settings_bytes {
            decode_settings(&bytes)?
        } else {
            default_settings()
        };
        // Missing `intervals` use registry defaults; explicit values are retained.
        if settings.revision == 0 {
            return Err(invalid("invalid_source_state"));
        }
        Ok(Self {
            paths,
            settings: Mutex::new(settings),
            lock: Mutex::new(()),
        })
    }

    /// Missing/corrupt markers are repairable; explicit non-current versions are rejected.
    fn schema_is_current(&self) -> Result<bool> {
        let version = match read_bounded(&self.paths.schema())? {
            Some(bytes) => serde_json::from_slice::<serde_json::Value>(&bytes)
                .ok()
                .and_then(|marker| {
                    marker
                        .get("schema_version")
                        .and_then(serde_json::Value::as_u64)
                }),
            None => None,
        };
        match version {
            Some(version) if version != STORE_SCHEMA_VERSION as u64 => {
                Err(invalid("invalid_source_schema"))
            }
            Some(version) => Ok(version == STORE_SCHEMA_VERSION as u64),
            None => Ok(false),
        }
    }

    /// Writes the `schema.json` completion marker (idempotent; never touches
    /// `settings.json`).
    fn write_schema_marker(&self) -> Result<()> {
        let created_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs())
            .unwrap_or(0);
        write_atomic(
            &self.paths.schema(),
            format!("{{\"schema_version\":{STORE_SCHEMA_VERSION},\"created_at\":{created_at}}}")
                .as_bytes(),
        )
    }

    pub fn paths(&self) -> &StorePaths {
        &self.paths
    }

    pub fn revision(&self) -> Result<u64> {
        self.settings_guard().map(|guard| guard.revision)
    }

    pub fn settings(&self) -> Result<SettingsFile> {
        self.settings_guard().map(|guard| guard.clone())
    }

    /// Reads `settings.json` from disk, falling back to the in-memory copy.
    pub fn load_settings(&self) -> Result<SettingsFile> {
        match read_bounded(&self.paths.settings())? {
            Some(bytes) => decode_settings(&bytes),
            None => self.settings(),
        }
    }

    /// Persists the in-memory settings atomically.
    fn save_settings(&self) -> Result<()> {
        let settings = self.settings()?;
        write_json(&self.paths.settings(), &settings)
    }

    /// Commits an edit to the latest on-disk settings under the process/file
    /// lock. The in-memory snapshot changes only after the entire file saves.
    pub fn update_settings<T>(
        &self,
        edit: impl FnOnce(&mut SettingsFile) -> Result<T>,
    ) -> Result<T> {
        self.update_settings_with(edit, write_json)
    }

    fn update_settings_with<T>(
        &self,
        edit: impl FnOnce(&mut SettingsFile) -> Result<T>,
        persist: impl FnOnce(&Path, &SettingsFile) -> Result<()>,
    ) -> Result<T> {
        self.with_short_lock(|| {
            let mut memory = self.settings_guard()?;
            let mut next: SettingsFile = match read_bounded(&self.paths.settings())? {
                Some(bytes) => decode_settings(&bytes)?,
                None => memory.clone(),
            };
            if next.revision == 0 {
                return Err(invalid("invalid_source_schema"));
            }
            next.retire_table_sources();
            next.revision = next.revision.saturating_add(1);
            let result = edit(&mut next)?;
            persist(&self.paths.settings(), &next)?;
            *memory = next;
            Ok(result)
        })
    }

    /// Persists one automatic update interval (hours, `0` = off).
    pub fn set_interval(&self, source_id: &str, interval_hours: u64) -> Result<()> {
        self.update_settings(|settings| {
            settings
                .intervals
                .insert(source_id.to_string(), interval_hours);
            Ok(())
        })
    }

    /// Persists a display-name override without changing parsing identity.
    pub fn set_name(&self, source_id: &str, name: &str) -> Result<()> {
        self.update_settings(|settings| {
            settings
                .names
                .insert(source_id.to_string(), name.to_string());
            Ok(())
        })
    }

    /// Runs `f` while holding the independent `rust-v1/settings.lock`.
    ///
    /// Never uses `journal.lock` (design §4.1). `try_lock` with a 2s bound →
    /// `source_state_busy`; no lock is held during network activity.
    fn with_short_lock<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let _process = self.lock.lock().map_err(|_| invalid("source_state_busy"))?;
        let _file = self.acquire_file_lock()?;
        f()
    }

    // --- status / index / detail / match (p1-contract §4–§7) --------------

    pub fn load_status(&self, source_id: &str) -> Result<Option<SourceStatus>> {
        read_json(&self.paths.status(source_id))
    }

    pub fn save_status(&self, source_id: &str, status: &SourceStatus) -> Result<()> {
        write_json(&self.paths.status(source_id), status)
    }

    pub fn load_index(&self, source_id: &str) -> Result<Option<SourceIndex>> {
        read_versioned_json(
            &self.paths.index(source_id),
            SOURCE_INDEX_SCHEMA_VERSION,
            "invalid_source_index",
        )
    }

    pub fn save_index(&self, index: &SourceIndex) -> Result<()> {
        write_json(&self.paths.index(&index.source_id), index)
    }

    /// Reads the unpublished update progress for a source (if an earlier
    /// attempt failed or was cancelled before completing).
    pub fn load_index_progress(&self, source_id: &str) -> Result<Option<SourceIndex>> {
        read_versioned_json(
            &self.paths.index_progress(source_id),
            SOURCE_INDEX_SCHEMA_VERSION,
            "invalid_source_index",
        )
    }

    /// Atomically saves partial update progress. The official `index/<source>.json`
    /// is never touched here.
    pub fn save_index_progress(&self, index: &SourceIndex) -> Result<()> {
        write_json(&self.paths.index_progress(&index.source_id), index)
    }

    /// Removes the progress file after the official snapshot is published.
    /// A missing file is not an error.
    pub fn clear_index_progress(&self, source_id: &str) -> Result<()> {
        match fs::remove_file(self.paths.index_progress(source_id)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Reads the shared detail record for a source page, keyed by
    /// `detail_key(canonical_page_url(page))` so every game reuses one file.
    pub fn load_detail(&self, source_id: &str, page: &str) -> Result<Option<DetailRecord>> {
        let key = detail_key(&canonical::canonical_page_url(page));
        read_versioned_json(
            &self.paths.detail(source_id, &key),
            SOURCE_DETAIL_SCHEMA_VERSION,
            "invalid_source_detail",
        )
    }

    pub fn save_detail(&self, record: &DetailRecord) -> Result<()> {
        let key = detail_key(&canonical::canonical_page_url(&record.page));
        write_json(&self.paths.detail(&record.source_id, &key), record)
    }

    pub fn load_match(&self, appid: u32) -> Result<Option<GameMatchRecord>> {
        read_json(&self.paths.matches(appid))
    }

    pub fn save_match(&self, record: &GameMatchRecord) -> Result<()> {
        write_json(&self.paths.matches(record.appid), record)
    }

    // --- internals --------------------------------------------------------

    fn settings_guard(&self) -> Result<MutexGuard<'_, SettingsFile>> {
        self.settings
            .lock()
            .map_err(|_| invalid("source_state_busy"))
    }

    fn acquire_file_lock(&self) -> Result<FileLock> {
        ensure_directory(self.paths.root())?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.paths.settings_lock())?;
        let deadline = Instant::now() + SHORT_LOCK_TIMEOUT;
        loop {
            match file.try_lock_exclusive() {
                Ok(()) => return Ok(FileLock(file)),
                Err(_) if Instant::now() < deadline => {
                    std::thread::sleep(WRITE_RETRY_DELAY);
                }
                Err(_) => return Err(invalid("source_state_busy")),
            }
        }
    }
}

fn game_cache_root(
    path: &Path,
    state: &mut crate::installer::cache::tree::TreeWalk,
) -> Option<crate::installer::cache::Node> {
    use crate::installer::cache::{failure, Node};
    match Node::absolute(path) {
        Ok(node) => Some(node),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            state.fail(failure(path, &error));
            None
        }
    }
}

fn walk_game_cache(
    root: &crate::installer::cache::Node,
    delete: bool,
    state: &mut crate::installer::cache::tree::TreeWalk,
) {
    use crate::installer::cache::{failure, tree};
    for name in GAME_CACHE_DIRS {
        let path = root.path().join(name);
        let node = match root.child(std::ffi::OsStr::new(name), delete) {
            Ok(node) => node,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                state.fail(failure(&path, &error));
                continue;
            }
        };
        match node.metadata() {
            Ok(meta) if meta.is_dir() => {
                if delete {
                    tree::remove_children(&node, false, state, |_, _, _| Ok(true));
                } else {
                    tree::inspect_open(node, state, |_, _, _| Ok(true));
                }
            }
            Ok(_) => state.fail(failure(&path, &invalid("cleanup_unknown_path"))),
            Err(error) => state.fail(failure(&path, &error)),
        }
    }
}

/// Inspects rebuildable local game/source cache without creating state.
pub fn inspect_game_cache(state_dir: &Path) -> crate::installer::cache::CacheInventory {
    use crate::installer::cache::{tree::TreeWalk, CacheInventory};
    let mut state = TreeWalk::default();
    if let Some(root) = game_cache_root(StorePaths::new(state_dir).root(), &mut state) {
        walk_game_cache(&root, false, &mut state);
    }
    CacheInventory {
        total_bytes: state.bytes,
        entries: state.files,
        diagnostics: state.failures,
    }
}

/// Removes only rebuildable cache directories; settings and the schema marker are retained.
pub fn cleanup_game_cache(state_dir: &Path) -> Result<crate::installer::outcome::CleanupResult> {
    use crate::installer::{
        cache::tree::TreeWalk,
        outcome::{CleanupResult, CleanupStatus},
    };
    let mut state = TreeWalk::default();
    if let Some(root) = game_cache_root(StorePaths::new(state_dir).root(), &mut state) {
        let store = SourceStore::open(state_dir)?;
        let _lock = store.acquire_file_lock()?;
        walk_game_cache(&root, true, &mut state);
    }
    let status = if state.failures.is_empty() {
        CleanupStatus::Completed
    } else if state.files > 0 {
        CleanupStatus::Partial
    } else {
        CleanupStatus::Failed
    };
    Ok(CleanupResult {
        status,
        performed: true,
        removed_bytes: state.bytes,
        failures: state.failures,
    })
}

fn default_settings() -> SettingsFile {
    SettingsFile {
        schema_version: SOURCE_SETTINGS_SCHEMA_VERSION,
        revision: 1,
        enabled: BTreeMap::new(),
        added: Vec::new(),
        games: BTreeMap::new(),
        intervals: BTreeMap::new(),
        names: BTreeMap::new(),
        script_sources: BTreeMap::new(),
    }
}

// ---- atomic primitives (design §4.2) -------------------------------------

/// Writes `bytes` to `path` atomically: parent chain link-checked,
/// same-directory `create_new` tmp + `sync_all` + `rename`, bounded
/// Windows-overwrite retry → `source_state_busy` (never remove-then-write).
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| invalid("linked_source_state"))?;
    ensure_directory(parent)?;
    if let Ok(metadata) = fs::symlink_metadata(path) {
        if linked(&metadata) || !metadata.is_file() {
            return Err(invalid("linked_source_state"));
        }
    }
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "state".to_string());
    let tmp = parent.join(format!(".{}.{}.tmp", name, uuid::Uuid::new_v4().simple()));
    {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
        }
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    match fs::rename(&tmp, path) {
        Ok(()) => {
            #[cfg(unix)]
            sync_dir(parent);
            Ok(())
        }
        Err(_) => {
            for _ in 0..WRITE_RETRIES {
                std::thread::sleep(WRITE_RETRY_DELAY);
                if fs::rename(&tmp, path).is_ok() {
                    #[cfg(unix)]
                    sync_dir(parent);
                    return Ok(());
                }
            }
            let _ = fs::remove_file(&tmp);
            Err(invalid("source_state_busy"))
        }
    }
}

/// Reads a state file; missing → `None`, linked/non-regular →
/// `linked_source_state`, other IO errors propagate.
pub fn read_bounded(path: &Path) -> Result<Option<Vec<u8>>> {
    crate::detection::read_bounded(path).map_err(|error| match error.to_string().as_str() {
        "evidence_linked_path" | "evidence_not_regular_file" => invalid("linked_source_state"),
        "evidence_changed" => invalid("source_state_changed"),
        _ => error,
    })
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match read_bounded(path)? {
        Some(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|error| invalid(error.to_string())),
        None => Ok(None),
    }
}

fn read_versioned_json<T: DeserializeOwned>(
    path: &Path,
    current_version: u32,
    invalid_code: &'static str,
) -> Result<Option<T>> {
    let Some(bytes) = read_bounded(path)? else {
        return Ok(None);
    };
    let raw: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|error| invalid(error.to_string()))?;
    let Some(version) = raw
        .get("schema_version")
        .and_then(serde_json::Value::as_u64)
    else {
        return Err(invalid(invalid_code));
    };
    if version > u64::from(current_version) {
        return Err(invalid(invalid_code));
    }
    if version < u64::from(current_version) {
        // Older schema-1 caches remain on disk as stale and trigger refresh.
        return Ok(None);
    }
    serde_json::from_value(raw)
        .map(Some)
        .map_err(|error| invalid(error.to_string()))
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| invalid(error.to_string()))?;
    write_atomic(path, &bytes)
}

fn linked(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

fn ensure_directory(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    for ancestor in dir.ancestors() {
        if ancestor.as_os_str().is_empty() {
            continue;
        }
        if linked(&fs::symlink_metadata(ancestor)?) {
            return Err(invalid("linked_source_state"));
        }
    }
    Ok(())
}

#[cfg(unix)]
fn sync_dir(dir: &Path) {
    if let Ok(handle) = File::open(dir) {
        let _ = handle.sync_all();
    }
}

pub(crate) fn decode_settings(bytes: &[u8]) -> Result<SettingsFile> {
    let raw: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|error| invalid(error.to_string()))?;
    if raw
        .get("schema_version")
        .and_then(serde_json::Value::as_u64)
        != Some(u64::from(SOURCE_SETTINGS_SCHEMA_VERSION))
    {
        return Err(invalid("invalid_source_schema"));
    }
    let mut settings: SettingsFile =
        serde_json::from_value(raw).map_err(|error| invalid(error.to_string()))?;
    settings.retire_table_sources();
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::validate;
    use std::sync::Arc;

    fn builtins() -> Vec<crate::sources::model::SourceRule> {
        crate::sources::builtin::default_builtins()
            .into_iter()
            .map(|entry| entry.rule)
            .collect()
    }

    fn entry(title: &str, url: &str, appid: Option<u32>) -> super::super::model::SourceEntry {
        super::super::model::SourceEntry {
            title: title.to_string(),
            aliases: Vec::new(),
            url: url.to_string(),
            source_page: "https://www.patch.moe/".to_string(),
            language: "en".to_string(),
            date: None,
            appid,
        }
    }

    #[test]
    fn settings_round_trips_and_revision_is_persistent() {
        let temp = tempfile::tempdir().unwrap();
        let store = SourceStore::open(temp.path()).unwrap();
        assert_eq!(store.revision().unwrap(), 1);
        let bumped = store
            .update_settings(|settings| Ok(settings.revision))
            .unwrap();
        assert_eq!(bumped, 2);
        drop(store);

        let reopened = SourceStore::open(temp.path()).unwrap();
        assert_eq!(reopened.revision().unwrap(), 2);
        assert_eq!(reopened.load_settings().unwrap().revision, 2);
    }

    #[test]
    fn first_open_initializes_rust_default_state() {
        let temp = tempfile::tempdir().unwrap();
        let store = SourceStore::open(temp.path()).unwrap();
        assert_eq!(store.revision().unwrap(), 1);
        assert!(store.paths().schema().exists());
        assert!(store.paths().settings().exists());
        let settings = store.load_settings().unwrap();
        assert_eq!(settings.revision, 1);
        assert_eq!(settings.schema_version, SOURCE_SETTINGS_SCHEMA_VERSION);
        assert!(settings.added.is_empty());
        assert!(settings.enabled.is_empty());
        assert!(settings.games.is_empty());
        drop(store);

        // Reopen reads the persisted settings (schema marker is present).
        let reopened = SourceStore::open(temp.path()).unwrap();
        assert_eq!(reopened.revision().unwrap(), 1);
        assert_eq!(reopened.load_settings().unwrap(), settings);
    }

    #[test]
    fn missing_or_corrupt_schema_preserves_existing_settings() {
        let temp = tempfile::tempdir().unwrap();
        let store = SourceStore::open(temp.path()).unwrap();
        let rule = builtins()
            .into_iter()
            .find(|rule| rule.id == "kagura-cn")
            .unwrap();
        let overrides = super::super::model::Overrides {
            enabled: BTreeMap::from([("patchmoe".to_string(), false)]),
            added: vec![rule],
            games: BTreeMap::from([(
                "42".to_string(),
                BTreeMap::from([("kagura-cn".to_string(), true)]),
            )]),
        };
        store
            .update_settings(|settings| {
                settings.enabled = overrides.enabled;
                settings.added = overrides.added;
                settings.games = overrides.games;
                Ok(())
            })
            .unwrap();
        let settings = store.load_settings().unwrap();
        assert!(!settings.added.is_empty());
        drop(store);

        // A missing `schema.json` must not overwrite the intact user settings.
        let paths = StorePaths::new(temp.path());
        fs::remove_file(paths.schema()).unwrap();
        let reopened = SourceStore::open(temp.path()).unwrap();
        let restored = reopened.load_settings().unwrap();
        assert_eq!(restored.added, settings.added);
        assert_eq!(restored.games, settings.games);
        assert_eq!(restored.enabled, settings.enabled);
        assert!(paths.schema().exists(), "completion marker is recreated");
        drop(reopened);

        // A corrupt marker is equally ignored.
        fs::write(paths.schema(), b"{not json").unwrap();
        let reopened = SourceStore::open(temp.path()).unwrap();
        assert_eq!(reopened.load_settings().unwrap().added, settings.added);
        assert_eq!(reopened.load_settings().unwrap().games, settings.games);
    }

    #[test]
    fn lock_error_propagates_instead_of_default_settings() {
        let temp = tempfile::tempdir().unwrap();
        let store = Arc::new(SourceStore::open(temp.path()).unwrap());
        let before = fs::read(store.paths().settings()).unwrap();

        // Poison the settings mutex: a thread panics while holding the guard.
        let poisoned = Arc::clone(&store);
        let _ = std::thread::spawn(move || {
            let _guard = poisoned.settings.lock().unwrap();
            panic!("poison the settings mutex");
        })
        .join();

        // A poisoned lock must surface the real error, not a fake version 0 or
        // a default settings snapshot.
        assert_eq!(
            store.revision().unwrap_err().to_string(),
            "source_state_busy"
        );
        assert_eq!(
            store.settings().unwrap_err().to_string(),
            "source_state_busy"
        );
        // Saving must not write the default settings over the intact file.
        assert_eq!(
            store.save_settings().unwrap_err().to_string(),
            "source_state_busy"
        );
        assert_eq!(fs::read(store.paths().settings()).unwrap(), before);
    }

    #[test]
    fn legacy_python_state_is_not_read_on_open() {
        let temp = tempfile::tempdir().unwrap();
        let python = temp.path().join("sources");
        fs::create_dir_all(python.join("cache")).unwrap();
        fs::create_dir_all(python.join("status")).unwrap();
        fs::create_dir_all(python.join("discovery").join("patchmoe")).unwrap();
        fs::create_dir_all(python.join("discovery-index")).unwrap();
        // Deliberately valid-looking legacy state that must never be imported.
        fs::write(
            python.join("overrides.json"),
            br#"{"enabled":{"patchmoe":false},"added":[{"id":"legacy","name":"Legacy","adapter":"patchmoe","enabled":true,"pages":["https://www.patch.moe/"],"page_hosts":["www.patch.moe"],"download_hosts":["download.patch.moe"],"root_layout":"game_root"}],"games":{"42":{"patchmoe":true}}}"#,
        )
        .unwrap();
        fs::write(python.join("cache").join("patchmoe.json"), b"{not json").unwrap();
        fs::write(python.join("status").join("patchmoe.json"), b"{not json").unwrap();
        fs::write(
            python.join("discovery").join("patchmoe").join("42.json"),
            b"{not json",
        )
        .unwrap();
        fs::write(
            python.join("discovery-index").join("patchmoe.json"),
            b"{not json",
        )
        .unwrap();

        let store = SourceStore::open(temp.path()).unwrap();
        let settings = store.settings().unwrap();
        assert_eq!(settings.revision, 1);
        assert!(
            settings.added.is_empty(),
            "Python added rules must not import"
        );
        assert!(
            settings.enabled.is_empty(),
            "Python enabled flags must not import"
        );
        assert!(
            settings.games.is_empty(),
            "Python subscriptions must not import"
        );
        // The Rust namespace is initialized independently of the legacy files.
        assert!(store.paths().schema().exists());
        assert!(store.load_status("patchmoe").unwrap().is_none());
        assert!(store.load_index("patchmoe").unwrap().is_none());
        assert!(store.load_match(42).unwrap().is_none());
        // Legacy read paths are not created in the Rust namespace either.
        assert!(!store.paths().cache("patchmoe").exists());
        assert!(!store.paths().discovery("patchmoe", 42).exists());
    }

    #[test]
    fn atomic_replace_existing_file() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("value.json");
        write_atomic(&path, b"first").unwrap();
        write_atomic(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second".to_vec());
    }

    #[test]
    fn atomic_replace_writes_full_bytes_and_leaves_no_tmp() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("value.json");
        write_atomic(&path, b"original").unwrap();
        // No fixed byte cap: a large state file is written in full.
        let large = vec![0u8; 8 * 1024 * 1024];
        write_atomic(&path, &large).unwrap();
        assert_eq!(fs::read(&path).unwrap(), large);
        let leftovers: Vec<_> = fs::read_dir(temp.path())
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn reject_non_regular_and_linked_state() {
        let temp = tempfile::tempdir().unwrap();
        // A directory is not a regular file target.
        let dir_target = temp.path().join("state.json");
        fs::create_dir(&dir_target).unwrap();
        assert_eq!(
            write_atomic(&dir_target, b"x").unwrap_err().to_string(),
            "linked_source_state"
        );
        assert_eq!(
            read_bounded(&dir_target).unwrap_err().to_string(),
            "linked_source_state"
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let real = temp.path().join("real.json");
            fs::write(&real, b"real").unwrap();
            let link = temp.path().join("link.json");
            symlink(&real, &link).unwrap();
            assert_eq!(
                read_bounded(&link).unwrap_err().to_string(),
                "linked_source_state"
            );
            assert_eq!(
                write_atomic(&link, b"new").unwrap_err().to_string(),
                "linked_source_state"
            );
        }
    }

    #[test]
    fn validate_entries_accepts_large_lists_and_rejects_empty() {
        let rule = builtins().into_iter().find(|r| r.id == "patchmoe").unwrap();
        // No entry-count ceiling and no byte cap: a large but otherwise valid
        // entry list is accepted.
        let entries = vec![entry("G", "https://download.patch.moe/G.zip", Some(1)); 4097];
        assert_eq!(
            validate::validate_entries(&rule, &entries).unwrap().len(),
            4097
        );
        assert_eq!(
            validate::validate_entries(&rule, &[])
                .unwrap_err()
                .to_string(),
            "empty_or_oversized_source"
        );
    }

    #[test]
    fn short_lock_serializes_revision_bumps() {
        let temp = tempfile::tempdir().unwrap();
        let store = Arc::new(SourceStore::open(temp.path()).unwrap());
        let start = store.revision().unwrap();
        let mut handles = Vec::new();
        for _ in 0..4 {
            let store = Arc::clone(&store);
            handles.push(std::thread::spawn(move || {
                store
                    .update_settings(|settings| Ok(settings.revision))
                    .unwrap()
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }
        assert_eq!(store.revision().unwrap(), start + 4);
    }

    #[test]
    fn failed_full_settings_write_does_not_publish_partial_memory_or_disk() {
        let temp = tempfile::tempdir().unwrap();
        let store = SourceStore::open(temp.path()).unwrap();
        let before = store.settings().unwrap();
        let bytes = fs::read(store.paths().settings()).unwrap();
        let code = "return {}";
        let mut rule = builtins().remove(0);
        rule.id = "custom".into();
        rule.adapter = "lua".into();
        rule.script =
            Some(crate::sources::script::validate_code(&rule.id, 1, code.as_bytes()).unwrap());
        let expected = rule.clone();
        let error = store
            .update_settings_with(
                |settings| {
                    settings.added.push(rule);
                    settings.script_sources.insert("custom".into(), code.into());
                    Ok(())
                },
                |path, next| {
                    assert_eq!(path, store.paths().settings());
                    assert_eq!(next.added, [expected]);
                    assert_eq!(next.script_sources["custom"], code);
                    assert_eq!(next.revision, before.revision + 1);
                    assert_eq!(next.schema_version, SOURCE_SETTINGS_SCHEMA_VERSION);
                    Err(invalid("injected_settings_write_failure"))
                },
            )
            .unwrap_err();
        assert_eq!(error.to_string(), "injected_settings_write_failure");
        assert_eq!(store.settings().unwrap(), before);
        assert_eq!(fs::read(store.paths().settings()).unwrap(), bytes);
    }

    #[test]
    fn game_cache_cleanup_rejects_hardlinks_and_counts_only_removed_files() {
        use crate::installer::outcome::{CleanupErrorCode, CleanupStatus};
        let temp = tempfile::tempdir().unwrap();
        let store = SourceStore::open(temp.path()).unwrap();
        let cache = store.paths().root().join("details");
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join("safe"), b"safe").unwrap();
        let external = temp.path().join("external");
        fs::write(&external, b"outside").unwrap();
        fs::hard_link(&external, cache.join("linked")).unwrap();
        let inventory = inspect_game_cache(temp.path());
        assert_eq!((inventory.entries, inventory.total_bytes), (1, 4));
        assert!(inventory
            .diagnostics
            .iter()
            .any(|failure| failure.code == CleanupErrorCode::CleanupLinkedPath));
        let result = cleanup_game_cache(temp.path()).unwrap();
        assert_eq!(
            (result.status, result.removed_bytes),
            (CleanupStatus::Partial, 4)
        );
        assert!(result
            .failures
            .iter()
            .any(|failure| failure.code == CleanupErrorCode::CleanupLinkedPath));
        assert_eq!(fs::read(&external).unwrap(), b"outside");
        assert!(cache.join("linked").is_file());
        fs::remove_file(&external).unwrap();
        assert_eq!(cleanup_game_cache(temp.path()).unwrap().removed_bytes, 7);
    }

    #[test]
    fn deeply_nested_game_cache_uses_the_shared_iterative_walk() {
        let temp = tempfile::tempdir().unwrap();
        let store = SourceStore::open(temp.path()).unwrap();
        let mut nested = store.paths().root().join("details");
        for _ in 0..160 {
            nested.push("x");
        }
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("entry"), b"cache").unwrap();
        let inventory = inspect_game_cache(temp.path());
        assert_eq!((inventory.entries, inventory.total_bytes), (1, 5));
        assert!(inventory.diagnostics.is_empty());
        let result = cleanup_game_cache(temp.path()).unwrap();
        assert_eq!(result.removed_bytes, 5);
        assert!(result.failures.is_empty(), "{:?}", result.failures);
        assert_eq!(inspect_game_cache(temp.path()).entries, 0);
    }

    #[cfg(unix)]
    #[test]
    fn game_cache_links_never_reach_external_material() {
        use crate::installer::outcome::CleanupErrorCode;
        let temp = tempfile::tempdir().unwrap();
        let store = SourceStore::open(temp.path()).unwrap();
        let external = temp.path().join("external");
        fs::create_dir(&external).unwrap();
        fs::write(external.join("sentinel"), b"outside").unwrap();
        std::os::unix::fs::symlink(&external, store.paths().root().join("details")).unwrap();
        let result = cleanup_game_cache(temp.path()).unwrap();
        assert_eq!(result.removed_bytes, 0);
        assert!(result
            .failures
            .iter()
            .any(|failure| failure.code == CleanupErrorCode::CleanupLinkedPath));
        assert_eq!(fs::read(external.join("sentinel")).unwrap(), b"outside");
    }

    #[test]
    fn game_cache_inspect_and_cleanup_preserve_settings_and_schema() {
        let temp = tempfile::tempdir().unwrap();
        let empty = inspect_game_cache(temp.path());
        assert_eq!(empty.total_bytes, 0);
        assert_eq!(empty.entries, 0);
        assert!(empty.diagnostics.is_empty());
        assert!(!StorePaths::new(temp.path()).root().exists());

        let store = SourceStore::open(temp.path()).unwrap();
        store
            .update_settings(|settings| {
                settings
                    .script_sources
                    .insert("custom".into(), "return {}".into());
                Ok(())
            })
            .unwrap();
        let paths = store.paths().clone();
        let mut expected_bytes = 0u64;
        for (idx, dir) in paths.cleanable_cache_dirs().into_iter().enumerate() {
            let nested = dir.join("nested");
            fs::create_dir_all(&nested).unwrap();
            let file = nested.join(format!("item-{idx}.json"));
            let payload = format!("{{\"item\":{idx}}}");
            fs::write(&file, &payload).unwrap();
            expected_bytes += payload.len() as u64;
        }

        let before = inspect_game_cache(temp.path());
        assert_eq!(before.entries, GAME_CACHE_DIRS.len() as u64);
        assert_eq!(before.total_bytes, expected_bytes);
        assert!(before.diagnostics.is_empty());

        let result = cleanup_game_cache(temp.path()).unwrap();
        assert_eq!(
            result.status,
            crate::installer::outcome::CleanupStatus::Completed
        );
        assert!(result.performed);
        assert_eq!(result.removed_bytes, expected_bytes);
        assert!(result.failures.is_empty());

        let after = inspect_game_cache(temp.path());
        assert_eq!(after.entries, 0);
        assert_eq!(after.total_bytes, 0);
        assert!(paths.settings().exists());
        assert!(paths.schema().exists());
        assert_eq!(
            store
                .load_settings()
                .unwrap()
                .script_sources
                .get("custom")
                .map(String::as_str),
            Some("return {}")
        );
    }
}
