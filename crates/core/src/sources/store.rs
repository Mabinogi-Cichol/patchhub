//! Persistent `rust-v1` store: atomic writes, short lock + monotonic revision, index/detail/match persistence.

use super::model::{DetailRecord, GameMatchRecord, SettingsFile, SourceIndex, SourceStatus};
use super::{
    canonical, invalid, Result, SOURCE_DETAIL_SCHEMA_VERSION, SOURCE_INDEX_SCHEMA_VERSION,
    SOURCE_SETTINGS_SCHEMA_VERSION, STORE_SCHEMA_VERSION,
};
use crate::detection::linked;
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
    pub fn index(&self, source_id: &str) -> PathBuf {
        self.root.join("index").join(format!("{source_id}.json"))
    }
    pub fn index_progress(&self, source_id: &str) -> PathBuf {
        self.root
            .join("index-progress")
            .join(format!("{source_id}.json"))
    }
    pub fn details(&self, source_id: &str) -> PathBuf {
        self.root.join("details").join(source_id)
    }
    pub fn detail(&self, source_id: &str, key: &str) -> PathBuf {
        self.details(source_id).join(format!("{key}.json"))
    }
    pub fn matches(&self, appid: u32) -> PathBuf {
        self.root.join("matches").join(format!("{appid}.json"))
    }
    pub fn cleanable_cache_dirs(&self) -> Vec<PathBuf> {
        GAME_CACHE_DIRS.iter().map(|n| self.root.join(n)).collect()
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

pub fn detail_key(canonical_page: &str) -> String {
    format!("{:x}", Sha256::digest(canonical_page.as_bytes()))[..32].to_string()
}

struct FileLock(File);
impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub struct SourceStore {
    paths: StorePaths,
    settings: Mutex<SettingsFile>,
    lock: Mutex<()>,
}

impl SourceStore {
    pub fn open(state_dir: &Path) -> Result<Self> {
        let paths = StorePaths::new(state_dir);
        ensure_directory(paths.root())?;
        let store = Self {
            paths,
            settings: Mutex::new(default_settings()),
            lock: Mutex::new(()),
        };
        let _file = store.acquire_file_lock()?;
        let settings_present = store.paths.settings().exists();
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

    pub(crate) fn open_readonly(state_dir: &Path) -> Result<Self> {
        let paths = StorePaths::new(state_dir);
        let meta = fs::symlink_metadata(paths.root())?;
        if linked(&meta) || !meta.is_dir() {
            return Err(invalid("linked_source_state"));
        }
        let settings_bytes = read_bounded(&paths.settings())?;
        let schema_bytes = read_bounded(&paths.schema())?;
        if settings_bytes.is_none() && schema_bytes.is_none() {
            return Err(invalid("invalid_source_state"));
        }
        if let Some(bytes) = schema_bytes {
            let marker: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|e| invalid(e.to_string()))?;
            if marker
                .get("schema_version")
                .and_then(serde_json::Value::as_u64)
                != Some(STORE_SCHEMA_VERSION as u64)
            {
                return Err(invalid("invalid_source_schema"));
            }
        }
        let settings = match settings_bytes {
            Some(bytes) => decode_settings(&bytes)?,
            None => default_settings(),
        };
        if settings.revision == 0 {
            return Err(invalid("invalid_source_state"));
        }
        Ok(Self {
            paths,
            settings: Mutex::new(settings),
            lock: Mutex::new(()),
        })
    }

    fn schema_is_current(&self) -> Result<bool> {
        let version = read_bounded(&self.paths.schema())?
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .and_then(|m| m.get("schema_version").and_then(serde_json::Value::as_u64));
        match version {
            Some(v) if v != STORE_SCHEMA_VERSION as u64 => Err(invalid("invalid_source_schema")),
            Some(_) => Ok(true),
            None => Ok(false),
        }
    }

    fn write_schema_marker(&self) -> Result<()> {
        let created_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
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
        self.settings_guard().map(|g| g.revision)
    }
    pub fn settings(&self) -> Result<SettingsFile> {
        self.settings_guard().map(|g| g.clone())
    }

    pub fn load_settings(&self) -> Result<SettingsFile> {
        match read_bounded(&self.paths.settings())? {
            Some(bytes) => decode_settings(&bytes),
            None => self.settings(),
        }
    }

    fn save_settings(&self) -> Result<()> {
        write_json(&self.paths.settings(), &self.settings()?)
    }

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
            let mut next = match read_bounded(&self.paths.settings())? {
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

    pub fn set_interval(&self, source_id: &str, interval_hours: u64) -> Result<()> {
        self.update_settings(|s| {
            s.intervals.insert(source_id.into(), interval_hours);
            Ok(())
        })
    }

    pub fn set_name(&self, source_id: &str, name: &str) -> Result<()> {
        self.update_settings(|s| {
            s.names.insert(source_id.into(), name.into());
            Ok(())
        })
    }

    fn with_short_lock<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let _process = self.lock.lock().map_err(|_| invalid("source_state_busy"))?;
        let _file = self.acquire_file_lock()?;
        f()
    }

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
    pub fn load_index_progress(&self, source_id: &str) -> Result<Option<SourceIndex>> {
        read_versioned_json(
            &self.paths.index_progress(source_id),
            SOURCE_INDEX_SCHEMA_VERSION,
            "invalid_source_index",
        )
    }
    pub fn save_index_progress(&self, index: &SourceIndex) -> Result<()> {
        write_json(&self.paths.index_progress(&index.source_id), index)
    }

    pub fn clear_index_progress(&self, source_id: &str) -> Result<()> {
        match fs::remove_file(self.paths.index_progress(source_id)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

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
                Err(_) if Instant::now() < deadline => std::thread::sleep(WRITE_RETRY_DELAY),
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
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            state.fail(failure(path, &e));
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
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                state.fail(failure(&path, &e));
                continue;
            }
        };
        match node.metadata() {
            Ok(m) if m.is_dir() => {
                if delete {
                    tree::remove_children(&node, false, state, |_, _, _| Ok(true));
                } else {
                    tree::inspect_open(node, state, |_, _, _| Ok(true));
                }
            }
            Ok(_) => state.fail(failure(&path, &invalid("cleanup_unknown_path"))),
            Err(e) => state.fail(failure(&path, &e)),
        }
    }
}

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

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| invalid("linked_source_state"))?;
    ensure_directory(parent)?;
    if let Ok(meta) = fs::symlink_metadata(path) {
        if linked(&meta) || !meta.is_file() {
            return Err(invalid("linked_source_state"));
        }
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "state".into());
    let tmp = parent.join(format!(".{name}.{}.tmp", uuid::Uuid::new_v4().simple()));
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
    for attempt in 0..=WRITE_RETRIES {
        if attempt > 0 {
            std::thread::sleep(WRITE_RETRY_DELAY);
        }
        if fs::rename(&tmp, path).is_ok() {
            #[cfg(unix)]
            sync_dir(parent);
            return Ok(());
        }
    }
    let _ = fs::remove_file(&tmp);
    Err(invalid("source_state_busy"))
}

pub fn read_bounded(path: &Path) -> Result<Option<Vec<u8>>> {
    crate::detection::read_bounded(path).map_err(|e| match e.to_string().as_str() {
        "evidence_linked_path" | "evidence_not_regular_file" => invalid("linked_source_state"),
        "evidence_changed" => invalid("source_state_changed"),
        _ => e,
    })
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match read_bounded(path)? {
        Some(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| invalid(e.to_string())),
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
        serde_json::from_slice(&bytes).map_err(|e| invalid(e.to_string()))?;
    let Some(v) = raw
        .get("schema_version")
        .and_then(serde_json::Value::as_u64)
    else {
        return Err(invalid(invalid_code));
    };
    if v > u64::from(current_version) {
        return Err(invalid(invalid_code));
    }
    if v < u64::from(current_version) {
        return Ok(None);
    }
    serde_json::from_value(raw)
        .map(Some)
        .map_err(|e| invalid(e.to_string()))
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    write_atomic(
        path,
        &serde_json::to_vec_pretty(value).map_err(|e| invalid(e.to_string()))?,
    )
}

fn ensure_directory(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    for ancestor in dir.ancestors().filter(|a| !a.as_os_str().is_empty()) {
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
        serde_json::from_slice(bytes).map_err(|e| invalid(e.to_string()))?;
    if raw
        .get("schema_version")
        .and_then(serde_json::Value::as_u64)
        != Some(u64::from(SOURCE_SETTINGS_SCHEMA_VERSION))
    {
        return Err(invalid("invalid_source_schema"));
    }
    let mut settings: SettingsFile =
        serde_json::from_value(raw).map_err(|e| invalid(e.to_string()))?;
    settings.retire_table_sources();
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        installer::outcome::{CleanupErrorCode, CleanupStatus},
        sources::validate,
    };
    use std::sync::Arc;

    fn builtins() -> Vec<crate::sources::model::SourceRule> {
        crate::sources::builtin::default_builtins()
            .into_iter()
            .map(|e| e.rule)
            .collect()
    }
    fn entry(title: &str, url: &str, appid: Option<u32>) -> super::super::model::SourceEntry {
        super::super::model::SourceEntry {
            title: title.into(),
            aliases: vec![],
            url: url.into(),
            source_page: "https://www.patch.moe/".into(),
            language: "en".into(),
            date: None,
            appid,
        }
    }

    #[test]
    fn settings_lifecycle_schema_recovery_and_legacy_isolation() {
        let t = tempfile::tempdir().unwrap();
        let store = SourceStore::open(t.path()).unwrap();
        let s = store.load_settings().unwrap();
        assert!(
            store.revision().unwrap() == 1
                && store.paths().schema().exists()
                && store.paths().settings().exists()
        );
        assert!(
            s.revision == 1
                && s.schema_version == SOURCE_SETTINGS_SCHEMA_VERSION
                && s.added.is_empty()
                && s.enabled.is_empty()
                && s.games.is_empty()
        );
        let rule = builtins()
            .into_iter()
            .find(|r| r.id == "kagura-cn")
            .unwrap();
        let bumped = store
            .update_settings(|st| {
                st.enabled.insert("patchmoe".into(), false);
                st.added.push(rule);
                st.games
                    .insert("42".into(), BTreeMap::from([("kagura-cn".into(), true)]));
                Ok(st.revision)
            })
            .unwrap();
        let saved = store.load_settings().unwrap();
        assert_eq!(bumped, 2);
        drop(store);

        let paths = StorePaths::new(t.path());
        fs::remove_file(paths.schema()).unwrap();
        let r = SourceStore::open(t.path()).unwrap();
        assert_eq!(
            (r.revision().unwrap(), r.load_settings().unwrap()),
            (2, saved.clone())
        );
        assert!(paths.schema().exists());
        drop(r);
        fs::write(paths.schema(), b"{not json").unwrap();
        assert_eq!(
            SourceStore::open(t.path())
                .unwrap()
                .load_settings()
                .unwrap(),
            saved
        );

        // Legacy python state is never read
        let t2 = tempfile::tempdir().unwrap();
        let py = t2.path().join("sources");
        for d in ["cache", "status", "discovery/patchmoe", "discovery-index"] {
            fs::create_dir_all(py.join(d)).unwrap();
        }
        fs::write(py.join("overrides.json"), br#"{"enabled":{"patchmoe":false},"added":[{"id":"legacy","name":"L","adapter":"patchmoe","enabled":true,"pages":["https://www.patch.moe/"],"page_hosts":["www.patch.moe"],"download_hosts":["download.patch.moe"],"root_layout":"game_root"}],"games":{"42":{"patchmoe":true}}}"#).unwrap();
        for f in [
            "cache/patchmoe.json",
            "status/patchmoe.json",
            "discovery/patchmoe/42.json",
            "discovery-index/patchmoe.json",
        ] {
            fs::write(py.join(f), b"{bad").unwrap();
        }
        let s2 = SourceStore::open(t2.path()).unwrap();
        let st2 = s2.settings().unwrap();
        assert!(
            st2.revision == 1
                && st2.added.is_empty()
                && st2.enabled.is_empty()
                && st2.games.is_empty()
        );
        assert!(
            s2.load_status("patchmoe").unwrap().is_none()
                && s2.load_index("patchmoe").unwrap().is_none()
                && s2.load_match(42).unwrap().is_none()
        );
        assert!(
            !s2.paths().cache("patchmoe").exists()
                && !s2.paths().discovery("patchmoe", 42).exists()
        );
    }

    #[test]
    fn concurrency_lock_poison_and_atomic_write_rollback() {
        let t = tempfile::tempdir().unwrap();
        let store = Arc::new(SourceStore::open(t.path()).unwrap());
        let start = store.revision().unwrap();
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let s = Arc::clone(&store);
                std::thread::spawn(move || s.update_settings(|st| Ok(st.revision)).unwrap())
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(store.revision().unwrap(), start + 4);

        // Rollback on write failure
        let (before, bytes) = (
            store.settings().unwrap(),
            fs::read(store.paths().settings()).unwrap(),
        );
        let mut rule = builtins().remove(0);
        rule.id = "custom".into();
        rule.adapter = "lua".into();
        rule.script =
            Some(crate::sources::script::validate_code(&rule.id, 1, b"return {}").unwrap());
        let expected = rule.clone();
        let err = store
            .update_settings_with(
                |st| {
                    st.added.push(rule);
                    st.script_sources
                        .insert("custom".into(), "return {}".into());
                    Ok(())
                },
                |p, next| {
                    assert_eq!(
                        (
                            p,
                            next.added.as_slice(),
                            next.script_sources["custom"].as_str(),
                            next.revision
                        ),
                        (
                            store.paths().settings().as_path(),
                            &[expected][..],
                            "return {}",
                            before.revision + 1
                        )
                    );
                    Err(invalid("injected_settings_write_failure"))
                },
            )
            .unwrap_err();
        assert!(
            err.to_string() == "injected_settings_write_failure"
                && store.settings().unwrap() == before
                && fs::read(store.paths().settings()).unwrap() == bytes
        );

        // Poisoned mutex
        let poisoned = Arc::clone(&store);
        let _ = std::thread::spawn(move || {
            let _g = poisoned.settings.lock().unwrap();
            panic!("poison");
        })
        .join();
        assert_eq!(
            (
                store.revision().unwrap_err().to_string(),
                store.settings().unwrap_err().to_string(),
                store.save_settings().unwrap_err().to_string()
            ),
            (
                "source_state_busy".into(),
                "source_state_busy".into(),
                "source_state_busy".into()
            )
        );
        assert_eq!(fs::read(store.paths().settings()).unwrap(), bytes);

        // Atomic replace, large write, non-regular & symlink rejection, entry validation
        let t2 = tempfile::tempdir().unwrap();
        let p = t2.path().join("val.json");
        write_atomic(&p, b"first").unwrap();
        let large = vec![0u8; 8 * 1024 * 1024];
        write_atomic(&p, &large).unwrap();
        assert!(
            fs::read(&p).unwrap() == large
                && fs::read_dir(t2.path())
                    .unwrap()
                    .flatten()
                    .all(|e| !e.file_name().to_string_lossy().ends_with(".tmp"))
        );
        let dir = t2.path().join("dir.json");
        fs::create_dir(&dir).unwrap();
        assert_eq!(
            (
                write_atomic(&dir, b"x").unwrap_err().to_string(),
                read_bounded(&dir).unwrap_err().to_string()
            ),
            ("linked_source_state".into(), "linked_source_state".into())
        );
        #[cfg(unix)]
        {
            let (real, link) = (t2.path().join("real.json"), t2.path().join("link.json"));
            fs::write(&real, b"real").unwrap();
            std::os::unix::fs::symlink(&real, &link).unwrap();
            assert_eq!(
                (
                    read_bounded(&link).unwrap_err().to_string(),
                    write_atomic(&link, b"n").unwrap_err().to_string()
                ),
                ("linked_source_state".into(), "linked_source_state".into())
            );
        }
        let pm = builtins().into_iter().find(|r| r.id == "patchmoe").unwrap();
        assert_eq!(
            validate::validate_entries(
                &pm,
                &vec![entry("G", "https://download.patch.moe/G.zip", Some(1)); 4097]
            )
            .unwrap()
            .len(),
            4097
        );
        assert_eq!(
            validate::validate_entries(&pm, &[])
                .unwrap_err()
                .to_string(),
            "empty_or_oversized_source"
        );
    }

    #[test]
    fn game_cache_inspect_cleanup_links_and_nesting() {
        let t = tempfile::tempdir().unwrap();
        let empty = inspect_game_cache(t.path());
        assert!(
            empty.total_bytes == 0
                && empty.entries == 0
                && empty.diagnostics.is_empty()
                && !StorePaths::new(t.path()).root().exists()
        );

        let store = SourceStore::open(t.path()).unwrap();
        store
            .update_settings(|st| {
                st.script_sources
                    .insert("custom".into(), "return {}".into());
                Ok(())
            })
            .unwrap();
        let paths = store.paths().clone();
        let mut expected = 0u64;
        for (i, d) in paths.cleanable_cache_dirs().into_iter().enumerate() {
            let n = d.join("nested");
            fs::create_dir_all(&n).unwrap();
            let pay = format!("{{\"item\":{i}}}");
            fs::write(n.join(format!("i-{i}.json")), &pay).unwrap();
            expected += pay.len() as u64;
        }
        let before = inspect_game_cache(t.path());
        assert_eq!(
            (
                before.entries,
                before.total_bytes,
                before.diagnostics.is_empty()
            ),
            (GAME_CACHE_DIRS.len() as u64, expected, true)
        );
        let res = cleanup_game_cache(t.path()).unwrap();
        assert_eq!(
            (
                res.status,
                res.performed,
                res.removed_bytes,
                res.failures.is_empty()
            ),
            (CleanupStatus::Completed, true, expected, true)
        );
        let after = inspect_game_cache(t.path());
        assert!(
            after.entries == 0
                && after.total_bytes == 0
                && paths.settings().exists()
                && paths.schema().exists()
                && store.load_settings().unwrap().script_sources["custom"] == "return {}"
        );

        // Hardlink isolation + deep nesting
        let cache = paths.root().join("details");
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join("safe"), b"safe").unwrap();
        let ext = t.path().join("external");
        fs::write(&ext, b"outside").unwrap();
        fs::hard_link(&ext, cache.join("linked")).unwrap();
        let inv = inspect_game_cache(t.path());
        assert!(
            inv.entries == 1
                && inv.total_bytes == 4
                && inv
                    .diagnostics
                    .iter()
                    .any(|f| f.code == CleanupErrorCode::CleanupLinkedPath)
        );
        let res = cleanup_game_cache(t.path()).unwrap();
        assert!(
            res.status == CleanupStatus::Partial
                && res.removed_bytes == 4
                && res
                    .failures
                    .iter()
                    .any(|f| f.code == CleanupErrorCode::CleanupLinkedPath)
                && fs::read(&ext).unwrap() == b"outside"
                && cache.join("linked").is_file()
        );
        fs::remove_file(&ext).unwrap();
        assert_eq!(cleanup_game_cache(t.path()).unwrap().removed_bytes, 7);

        let mut deep = cache.clone();
        for _ in 0..160 {
            deep.push("x");
        }
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("entry"), b"cache").unwrap();
        assert_eq!(
            (
                inspect_game_cache(t.path()).entries,
                cleanup_game_cache(t.path()).unwrap().removed_bytes,
                inspect_game_cache(t.path()).entries
            ),
            (1, 5, 0)
        );

        #[cfg(unix)]
        {
            let t2 = tempfile::tempdir().unwrap();
            let s2 = SourceStore::open(t2.path()).unwrap();
            let ext2 = t2.path().join("ext");
            fs::create_dir(&ext2).unwrap();
            fs::write(ext2.join("s"), b"out").unwrap();
            std::os::unix::fs::symlink(&ext2, s2.paths().root().join("details")).unwrap();
            let r = cleanup_game_cache(t2.path()).unwrap();
            assert!(
                r.removed_bytes == 0
                    && r.failures
                        .iter()
                        .any(|f| f.code == CleanupErrorCode::CleanupLinkedPath)
                    && fs::read(ext2.join("s")).unwrap() == b"out"
            );
        }
    }
}
