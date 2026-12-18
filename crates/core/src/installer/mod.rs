//! Shared installer services and persistent `installer/rust-v1/` state schema.
//!
//! The CLI calls [`service::install`] for publisher ZIP and publisher
//! EXE requests. The service validates the host and delegates to the shared
//! request ledger and direct-install orchestrators. Recovery and
//! discard also enter through [`service`]; [`cache::CacheService`] owns cache
//! deletion and coordinates with writers. All routes retain the same state root.

pub mod acquire;
pub(crate) mod archive_recipe;
pub mod backup;
pub mod cache;
mod cache_lock;
pub mod exe_format;
pub use orchestrator as exe_orchestrator;
pub use resolve as exe_resolve;
pub mod facts;
pub use resolve::manual_selection;
pub mod orchestrator;
pub mod outcome;
pub mod requests;
pub mod resolve;
pub mod service;
mod sevenz_recipe;
pub mod store;
pub mod zip_recipe;

pub use acquire::{
    acquire, acquire_with, https_transport, validate_download, AcquiredArchive, Acquisition,
    DownloadRequest, HttpResponse, Transport,
};
pub use facts::{digest_file, FileDigest};
pub(crate) use orchestrator::ZipInstallDeps;
pub use orchestrator::{
    begin_request, record_plan, record_terminal, request_binding, ZipTaskError,
};
pub use requests::{RequestBinding, RequestLedger, RequestRecord};
pub use resolve::{
    parse_7z_selection_id, parse_zip_selection_id, resolve_7z, resolve_zip, sevenz_selection_id,
    source_released, zip_selection_id, ResolveError, ResolvedZipCandidate,
};
pub use store::{init_atomic, instance_hash, InstallerPaths};

/// `installer/rust-v1/schema.json` version (p0-contracts §0).
pub const STORE_SCHEMA_VERSION: u32 = 1;

pub type Result<T> = std::io::Result<T>;

/// Uniform invalid-data error matching the `sources` module convention.
pub fn invalid(code: impl Into<String>) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, code.into())
}

/// The trusted Linux host must launch the whole core under its chosen non-root user.
pub fn host_identity_blocker() -> Option<&'static str> {
    #[cfg(target_os = "linux")]
    if unsafe { libc::geteuid() } == 0 {
        return Some("installer_host_requires_non_root");
    }
    None
}

/// Execution metadata is transient: a committed replay never repeats cache cleanup.
pub(crate) struct InstallExecution {
    pub transaction: crate::install::Transaction,
    pub replayed: bool,
}
impl InstallExecution {
    fn fresh(transaction: crate::install::Transaction) -> Self {
        Self {
            transaction,
            replayed: false,
        }
    }
    fn replay(transaction: crate::install::Transaction) -> Self {
        Self {
            transaction,
            replayed: true,
        }
    }
}
