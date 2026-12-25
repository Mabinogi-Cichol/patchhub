//! Shared Steam patch domain services: projection, actions, trusted installation,
//! transaction recovery, cache policy and source discovery. Writing entry points
//! validate host identity, source selections and paths before mutating game files.
pub mod actions;
pub mod app_update;
mod appinfo;
pub mod catalog;
pub mod clock;
pub mod detection;
pub mod download;
pub mod i18n;
pub mod install;
pub mod installer;
pub mod keyvalues;
pub mod operation;
pub mod projection;
pub mod sources;
pub mod steam;
pub mod steam_artwork;
mod steam_metadata;

#[cfg(windows)]
mod windows_file;
pub mod zip_metadata;

#[cfg(test)]
extern crate self as patchhub_core;

mod atomic_file {
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, Write};
    use std::path::Path;
    use std::time::Duration;

    pub(crate) fn ensure_directory(dir: &Path, linked_code: &str) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
        }
        for ancestor in dir.ancestors().filter(|a| !a.as_os_str().is_empty()) {
            if super::detection::linked(&fs::symlink_metadata(ancestor)?) {
                return Err(io::Error::new(io::ErrorKind::InvalidData, linked_code));
            }
        }
        Ok(())
    }

    pub(crate) fn replace<'a>(
        path: &'a Path,
        bytes: &[u8],
        linked_code: &str,
        busy_code: &str,
    ) -> io::Result<&'a Path> {
        let linked_error = || io::Error::new(io::ErrorKind::InvalidData, linked_code);
        let parent = path.parent().ok_or_else(linked_error)?;
        ensure_directory(parent, linked_code)?;
        if let Ok(meta) = fs::symlink_metadata(path) {
            if super::detection::linked(&meta) || !meta.is_file() {
                return Err(linked_error());
            }
        }
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy())
            .unwrap_or("state".into());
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
        for attempt in 0..=5 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(20));
            }
            if fs::rename(&tmp, path).is_ok() {
                return Ok(parent);
            }
        }
        let _ = fs::remove_file(&tmp);
        Err(io::Error::new(io::ErrorKind::InvalidData, busy_code))
    }

    pub(crate) fn sync_dir(dir: &Path) {
        if let Ok(handle) = File::open(dir) {
            let _ = handle.sync_all();
        }
    }
}
