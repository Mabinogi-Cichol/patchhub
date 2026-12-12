//! Backup-only inventory and cleanup; journals never grant or restrict deletion.
use super::{
    cache::{self, tree, Node},
    cache_lock::CacheLock,
    outcome::{CleanupErrorCode, CleanupFailure, CleanupStatus},
    service::ValidatedHostContext,
};
use crate::projection::DomainError;
use serde::{Deserialize, Serialize};
use std::{ffi::OsStr, io, path::Path};
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct BackupInventory {
    pub total_bytes: u64,
    pub files: u64,
    pub failures: Vec<CleanupFailure>,
}
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct BackupCleanupResult {
    pub status: CleanupStatus,
    pub removed_bytes: u64,
    pub removed_files: u64,
    pub failures: Vec<CleanupFailure>,
}
pub struct BackupService<'a> {
    host: &'a ValidatedHostContext,
}
impl<'a> BackupService<'a> {
    pub fn new(host: &'a ValidatedHostContext) -> Self {
        Self { host }
    }
    pub fn inspect(&self) -> Result<BackupInventory, DomainError> {
        self.host.refresh_ro()?;
        let mut scan = Scan::default();
        self.scan(false, None, &mut scan);
        Ok(BackupInventory {
            total_bytes: scan.tree.bytes,
            files: scan.tree.files,
            failures: scan.tree.failures,
        })
    }
    pub fn cleanup(&self) -> Result<BackupCleanupResult, DomainError> {
        self.host.refresh()?;
        let lock = CacheLock::exclusive(self.host)?;
        let mut scan = Scan::default();
        self.scan(true, Some(&lock), &mut scan);
        Ok(BackupCleanupResult {
            status: if scan.tree.files == 0
                && scan
                    .tree
                    .failures
                    .iter()
                    .any(|f| f.code == CleanupErrorCode::InstallerBusy)
            {
                CleanupStatus::Busy
            } else if scan.tree.failure_count == 0 {
                CleanupStatus::Completed
            } else if scan.tree.files > 0 {
                CleanupStatus::Partial
            } else {
                CleanupStatus::Failed
            },
            removed_bytes: scan.tree.bytes,
            removed_files: scan.tree.files,
            failures: scan.tree.failures,
        })
    }
    fn scan(&self, delete: bool, lock: Option<&CacheLock>, scan: &mut Scan) {
        let mut roots = Vec::new();
        for path in [
            self.host.installer_paths().root().to_path_buf(),
            self.host.state_dir().to_path_buf(),
        ] {
            if let Some(store) = scan.root(&path) {
                collect_jobs(store, &mut roots, scan);
            }
        }
        if let Some(publisher) = scan.root(&self.host.state_dir().join("publisher")) {
            children(&publisher, scan, |release, scan| {
                children(release, scan, |instance, scan| {
                    if let Some(store) = scan.root(instance.path()) {
                        collect_jobs(store, &mut roots, scan);
                    }
                });
            });
        }
        // Pin all stores and existing legacy journal locks for the entire sweep.
        // Current production writers additionally contend on CacheLock.
        let mut journal_locks = Vec::new();
        if delete {
            for (store, _) in &roots {
                match CacheLock::legacy_journal(store.path()) {
                    Ok(guard) => journal_locks.push(guard),
                    Err(e) => {
                        scan.fail(store.path(), &io::Error::other(e.code));
                        return;
                    }
                }
            }
        }
        for (_, root) in &roots {
            if journal_locks.iter().any(|guard| guard.validate().is_err()) {
                scan.fail(root.path(), &io::Error::other("cleanup_linked_path"));
                break;
            }
            jobs(root, delete, lock, scan);
        }
    }
}
fn collect_jobs(store: Node, roots: &mut Vec<(Node, Node)>, scan: &mut Scan) {
    match store.child(OsStr::new("jobs"), false) {
        Ok(root) => roots.push((store, root)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => scan.fail(store.path(), &e),
    }
}
#[derive(Default)]
struct Scan {
    tree: tree::TreeWalk,
}
impl Scan {
    fn root(&mut self, path: &Path) -> Option<Node> {
        match Node::absolute(path) {
            Ok(node) => Some(node),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => {
                self.fail(path, &e);
                None
            }
        }
    }
    fn fail(&mut self, path: &Path, e: &io::Error) {
        self.tree.fail(cache::failure(path, e));
    }
}
fn children(node: &Node, scan: &mut Scan, mut action: impl FnMut(&Node, &mut Scan)) {
    let names = match node.names() {
        Ok(v) => v,
        Err(e) => {
            scan.fail(node.path(), &e);
            return;
        }
    };
    for name in names {
        match node.child(&name, false) {
            Ok(child) => match child.metadata() {
                Ok(m) if m.is_dir() => action(&child, scan),
                Ok(_) => (),
                Err(e) => scan.fail(child.path(), &e),
            },
            Err(e) => scan.fail(&node.path().join(&name), &e),
        }
    }
}
fn jobs(root: &Node, delete: bool, lock: Option<&CacheLock>, scan: &mut Scan) {
    children(root, scan, |job, scan| {
        let names = match job.names() {
            Ok(n) => n,
            Err(e) => {
                scan.fail(job.path(), &e);
                return;
            }
        };
        for name in names {
            let Some(text) = name.to_str() else { continue };
            // Known backup directory and indexed transaction files only, never arbitrary .backup elsewhere.
            let indexed = text
                .strip_suffix(".backup")
                .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()));
            let interrupted_cleanup = text
                .strip_prefix(".backup-cleanup-")
                .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok_and(|v| v.to_string() == id));
            if text == "backup" || indexed || interrupted_cleanup {
                material(job, &name, delete, lock, scan);
            }
        }
    });
}
fn material(parent: &Node, name: &OsStr, delete: bool, lock: Option<&CacheLock>, scan: &mut Scan) {
    let check_lock = || {
        lock.map(CacheLock::validate)
            .transpose()
            .map(|_| ())
            .map_err(io::Error::other)
    };
    let node = match check_lock().and_then(|()| parent.child(name, delete)) {
        Ok(node) => node,
        Err(e) => {
            scan.fail(&parent.path().join(name), &e);
            return;
        }
    };
    if delete {
        tree::remove_open(node, parent, name, true, &mut scan.tree, |_, _, _| {
            check_lock().map(|()| true)
        });
    } else {
        tree::inspect_open(node, &mut scan.tree, |_, _, _| Ok(true));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn fixture() -> (tempfile::TempDir, ValidatedHostContext) {
        let dir = tempfile::tempdir().unwrap();
        let platform = if cfg!(windows) {
            crate::catalog::Platform::Windows
        } else {
            crate::catalog::Platform::Steamos
        };
        let host = ValidatedHostContext::new(
            &dir.path().join("state"),
            &[dir.path().join("no-steam")],
            platform,
        )
        .unwrap();
        (dir, host)
    }
    fn put(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    #[test]
    fn inventory_is_readonly_when_state_missing() {
        let (_dir, host) = fixture();
        let inventory = BackupService::new(&host).inspect().unwrap();
        assert_eq!((inventory.files, inventory.total_bytes), (0, 0));
        assert!(!host.state_dir().exists());
    }
    #[test]
    fn all_layouts_states_corrupt_and_orphan_journals_are_cleared_only_backups() {
        let (_dir, host) = fixture();
        let roots = [
            host.installer_paths().jobs_dir(),
            host.state_dir().join("jobs"),
            host.state_dir().join("publisher/release/instance/jobs"),
        ];
        let states = [
            "committed",
            "failed",
            "rolled_back",
            "planned",
            "applying",
            "needs_recovery",
            "orphan",
        ];
        for root in &roots {
            for state in states {
                let job = root.join(state);
                put(&job.join("0.backup"), b"original");
                put(&job.join("backup/nested/original.dat"), b"old");
                put(&job.join("0.stage"), b"stage");
                put(&job.join("authorization.json"), b"authorization");
                if state != "orphan" {
                    put(&job.join("journal.json"), state.as_bytes());
                }
            }
        }
        for file in [
            "journal.sqlite",
            "receipts/receipt",
            "downloads/archive.zip",
            "sources/cache/record",
            "settings.json",
            "publisher/release/instance/journal.sqlite",
        ] {
            put(&host.state_dir().join(file), b"sentinel");
        }
        let service = BackupService::new(&host);
        let before = service.inspect().unwrap();
        assert_eq!((before.files, before.total_bytes), (42, 231));
        assert!(before.failures.is_empty());
        let result = service.cleanup().unwrap();
        assert_eq!(result.status, CleanupStatus::Completed);
        assert_eq!((result.removed_files, result.removed_bytes), (42, 231));
        for root in &roots {
            for state in states {
                let job = root.join(state);
                assert!(!job.join("0.backup").exists());
                assert!(!job.join("backup").exists());
                assert_eq!(fs::read(job.join("0.stage")).unwrap(), b"stage");
                assert_eq!(
                    fs::read(job.join("authorization.json")).unwrap(),
                    b"authorization"
                );
                if state != "orphan" {
                    assert_eq!(
                        fs::read(job.join("journal.json")).unwrap(),
                        state.as_bytes()
                    );
                }
            }
        }
        assert_eq!(
            fs::read(host.state_dir().join("journal.sqlite")).unwrap(),
            b"sentinel"
        );
        let empty = service.cleanup().unwrap();
        assert_eq!((empty.removed_files, empty.removed_bytes), (0, 0));
        assert_eq!(service.inspect().unwrap().files, 0);
    }
    #[test]
    fn install_and_cleanup_lock_compete_before_any_deletion() {
        let (_dir, host) = fixture();
        let backup = host
            .installer_paths()
            .jobs_dir()
            .join("interrupted/0.backup");
        put(&backup, b"original");
        let writer = CacheLock::shared(&host).unwrap();
        assert_eq!(
            BackupService::new(&host).cleanup().unwrap_err().code,
            "installer_busy"
        );
        assert!(backup.exists());
        drop(writer);
        assert_eq!(
            BackupService::new(&host).cleanup().unwrap().removed_files,
            1
        );
    }
}
