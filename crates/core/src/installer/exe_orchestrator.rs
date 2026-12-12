//! In-process static EXE member extraction into the selected target directory.
use super::{acquire, exe_format, orchestrator as common};
use crate::{install, operation};
use memmap2::MmapOptions;
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub type Error = common::ZipTaskError;
type Result<T> = std::result::Result<T, Error>;

fn extract_err(error: impl std::fmt::Display) -> Error {
    Error::new("exe_extract_failed", error.to_string())
}

fn write_err(error: impl std::fmt::Display) -> Error {
    Error::new("game_write_failed", error.to_string())
}

#[derive(PartialEq, Eq)]
struct FileIdentity {
    len: u64,
    modified: Option<std::time::SystemTime>,
    created: Option<std::time::SystemTime>,
    #[cfg(unix)]
    native: [u64; 6],
}

fn file_identity(file: &File) -> io::Result<FileIdentity> {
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
    Ok(FileIdentity {
        len: m.len(),
        modified: m.modified().ok(),
        created: m.created().ok(),
        #[cfg(unix)]
        native,
    })
}

fn open_input(path: &Path) -> Result<File> {
    if !path.is_absolute() {
        return Err(extract_err("input path must be absolute"));
    }
    for ancestor in path.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        let m = fs::symlink_metadata(ancestor).map_err(extract_err)?;
        if m.file_type().is_symlink() {
            return Err(extract_err("worker_path_link"));
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if m.file_attributes() & 0x400 != 0 {
                return Err(extract_err("worker_path_link"));
            }
        }
    }
    let mut opts = OpenOptions::new();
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
    let file = opts.open(path).map_err(extract_err)?;
    if !file.metadata().map_err(extract_err)?.is_file() {
        return Err(extract_err("worker_input_not_file"));
    }
    Ok(file)
}

struct TargetSink<'a> {
    writer: BufWriter<File>,
    cancel: &'a AtomicBool,
    cancelled: bool,
    write_failed: Option<String>,
}

impl Write for TargetSink<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.cancel.load(Ordering::Acquire) || operation::check().is_err() {
            self.cancelled = true;
            return Err(io::Error::new(io::ErrorKind::Interrupted, "task_cancelled"));
        }
        match self.writer.write(buf) {
            Ok(n) => {
                operation::advance(n as u64);
                Ok(n)
            }
            Err(e) => {
                self.write_failed = Some(format!("game write failed: {e}"));
                Err(e)
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}

pub(crate) fn extract_exe(
    inputs: &common::ArchiveInstallInputs<'_>,
    deps: &common::ZipInstallDeps<'_>,
    binding: &super::requests::RequestBinding,
    acquired: acquire::AcquiredArchive,
    warnings: Vec<String>,
) -> Result<(install::DirectPlan, install::Transaction, String)> {
    let common::ArchiveInstallInputs {
        game,
        selection,
        operation,
        request_id,
    } = *inputs;
    common::boundary(deps, common::ArchiveKind::Exe)?;
    let input_file = open_input(&acquired.path)?;
    let before = file_identity(&input_file).map_err(extract_err)?;
    if before.len != acquired.size {
        return Err(extract_err("exe_size_mismatch"));
    }
    // SAFETY: regular read-only input held open; Windows denies write/delete
    // sharing and file identity is rechecked after extraction completes.
    let data = unsafe { MmapOptions::new().map(&input_file).map_err(extract_err)? };
    let archive = exe_format::read(&data).map_err(extract_err)?;
    let members = archive.members();
    if members.is_empty() {
        return Err(extract_err("empty_archive"));
    }
    let files: Vec<(String, u64)> = members.iter().map(|m| (m.path.clone(), m.size)).collect();
    let total = members.iter().try_fold(0u64, |sum, m| {
        sum.checked_add(m.size)
            .ok_or_else(|| extract_err("archive_size_overflow"))
    })?;
    let content = format!("exe-content-{}", acquired.sha256);
    common::boundary(deps, common::ArchiveKind::Exe)?;
    let mut plan = install::begin_direct_at(
        deps.paths.root(),
        game,
        &content,
        selection.map(|s| s.selection_id.as_str()),
        Some(&content),
        operation,
        &files,
        None,
    )
    .map_err(common::map_plan_error)?;
    for warning in warnings {
        plan.warning(warning);
    }
    if let Err(error) =
        common::record_plan(deps.paths, request_id, binding, &plan.plan_id, &content)
    {
        plan.warning(format!("request_history_failed: {error}"));
    }
    let mut wrote = false;
    let outcome: Result<Vec<(String, String)>> = (|| {
        common::boundary(deps, common::ArchiveKind::Exe)?;
        operation::stage("extracting", Some(total), Some(files.len()));
        let mut installed = Vec::with_capacity(members.len());
        let mut parents = BTreeSet::<PathBuf>::new();
        for (index, (member, target)) in members.iter().zip(&plan.targets).enumerate() {
            common::boundary(deps, common::ArchiveKind::Exe)?;
            operation::file(index, &member.path);
            let file = install::open_direct_target(&target.file)
                .map_err(|e| write_err(format!("game write failed: {e}")))?;
            wrote = true;
            let mut sink = TargetSink {
                writer: BufWriter::new(file),
                cancel: deps.cancel,
                cancelled: false,
                write_failed: None,
            };
            let info = match archive.extract(&data, index, &mut sink) {
                Ok(info) => info,
                Err(err) => {
                    if sink.cancelled || deps.cancel.load(Ordering::Acquire) {
                        return Err(Error::code("cancelled"));
                    }
                    if let Some(msg) = sink.write_failed {
                        return Err(write_err(msg));
                    }
                    return Err(extract_err(err));
                }
            };
            if info.size != member.size || info.crc32 != member.crc32 {
                return Err(extract_err("member content changed"));
            }
            let file = sink
                .writer
                .into_inner()
                .map_err(|e| write_err(format!("game write failed: {e}")))?;
            file.sync_all()
                .map_err(|e| write_err(format!("game sync failed: {e}")))?;
            if let Some(parent) = target.file.parent() {
                parents.insert(parent.to_path_buf());
            }
            installed.push((member.path.clone(), info.sha256));
            operation::finish_file(index + 1);
        }
        if file_identity(&input_file).map_err(extract_err)? != before {
            return Err(extract_err("exe_changed_during_extraction"));
        }
        for parent in parents {
            install::sync_directory(&parent)
                .map_err(|e| write_err(format!("directory sync failed: {e}")))?;
        }
        Ok(installed)
    })();
    let transaction =
        common::finish_extraction(&mut plan, outcome, wrote, deps, common::ArchiveKind::Exe)?;
    Ok((plan, transaction, content))
}
