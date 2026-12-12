//! Immutable, fully materialized source state for projection and resolution.
use super::{
    builtin, invalid, model::*, registry::SourceRegistry, store::SourceStore, Clock, Result,
    DEFAULT_RULES_JSON,
};
use crate::detection::linked;
use std::path::{Path, PathBuf};
struct SnapshotClock(u64);
impl Clock for SnapshotClock {
    fn now_unix(&self) -> u64 {
        self.0
    }
}
/// Read-only source state captured for supplied games at one fixed time.
pub struct SourceSnapshot {
    state_root: PathBuf,
    now_unix: u64,
    registry: SourceRegistry,
}
impl SourceSnapshot {
    /// Missing source state returns `Ok(None)` without creating any directory.
    pub fn load(state_dir: &Path, games: &[GameQuery], now_unix: u64) -> Result<Option<Self>> {
        let absolute_state = std::path::absolute(state_dir)?;
        let state_dir = absolute_state.as_path();
        let paths = super::store::StorePaths::new(state_dir);
        let root = paths.root();
        let mut absent = false;
        for component in root.ancestors() {
            match std::fs::symlink_metadata(component) {
                Ok(metadata) if linked(&metadata) => return Err(invalid("linked_source_state")),
                Ok(metadata) if !metadata.is_dir() && component != root => {
                    return Err(invalid("linked_source_state"))
                }
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => absent = true,
                Err(error) => return Err(error),
            }
        }
        if absent {
            return Ok(None);
        }
        let store = SourceStore::open_readonly(state_dir)?;
        let builtins = builtin::load_rules(DEFAULT_RULES_JSON)?;
        let registry = SourceRegistry::load_registry(
            store,
            builtins,
            Box::new(SnapshotClock(now_unix)),
            Some(games),
        )?;
        Ok(Some(Self {
            state_root: state_dir.to_path_buf(),
            now_unix,
            registry,
        }))
    }
    pub fn settings_revision(&self) -> u64 {
        self.registry.settings_revision()
    }
    pub fn now_unix(&self) -> u64 {
        self.now_unix
    }
    pub fn diagnostics(&self) -> &[Diagnostic] {
        self.registry.diagnostics()
    }
    pub fn state_root(&self) -> &Path {
        &self.state_root
    }
    /// Explicit source access uses the same rule/code capture as this snapshot.
    /// Ordinary projection only uses metadata and never executes scripts.
    pub fn get_script_source(&self, source_id: &str) -> Result<ScriptSourceDocument> {
        self.registry.get_script_source(source_id)
    }
    /// Crate-only access keeps public callers away from the registry's store/mutators.
    pub(crate) fn registry(&self) -> &SourceRegistry {
        &self.registry
    }
}
