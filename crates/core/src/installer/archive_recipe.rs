//! Common archive path planning and verified direct writes.
use super::{invalid, Result};
use crate::{
    detection::linked,
    install::{self, DirectTarget},
    operation,
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, HashSet},
    fs,
    io::{BufWriter, Read, Write},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub index: usize,
    pub source: String,
    pub destination: String,
    pub size: u64,
    pub expected_sha256: Option<String>,
}
/// Filename support otherwise follows the target filesystem.
pub(crate) fn relative(name: &str) -> Result<()> {
    // A colon names an alternate data stream on Windows, rather than a
    // regular archive member. Linux permits colons in ordinary filenames.
    #[cfg(windows)]
    if name.contains(':') {
        return Err(invalid("unsafe_relative_path"));
    }
    if name.is_empty()
        || name.contains('\0')
        || name.starts_with(['/', '\\'])
        || (name.as_bytes().get(1) == Some(&b':') && name.as_bytes()[0].is_ascii_alphabetic())
        || name.split(['/', '\\']).any(|p| p == "..")
        || !name.split(['/', '\\']).any(|p| !p.is_empty() && p != ".")
    {
        return Err(invalid("unsafe_relative_path"));
    }
    Ok(())
}

pub(crate) struct RawMember {
    pub index: usize,
    pub source: String,
    pub directory: bool,
    pub size: u64,
}

pub(crate) fn plan_members(
    raw: impl IntoIterator<Item = Result<RawMember>>,
    root: &Path,
    cancel: &AtomicBool,
) -> Result<Vec<Member>> {
    if !root.is_absolute() || !root.is_dir() || !no_links(root) {
        return Err(invalid("unsafe_game_root"));
    }
    let mut members = Vec::new();
    let mut raw = raw.into_iter();
    loop {
        check_cancel(cancel)?;
        let Some(entry) = raw.next() else { break };
        let RawMember {
            index,
            source,
            directory,
            size,
        } = entry?;
        let source = source.trim_end_matches(['/', '\\']);
        if directory && source.split(['/', '\\']).all(|part| part == ".") {
            continue;
        }
        let destination = source.replace('\\', "/");
        relative(&destination)?;
        if !directory {
            let destination = destination
                .split('/')
                .filter(|part| !part.is_empty() && *part != ".")
                .collect::<Vec<_>>()
                .join("/");
            members.push(Member {
                index,
                source: source.into(),
                destination,
                size,
                expected_sha256: None,
            });
        }
    }
    if members.is_empty() {
        return Err(invalid("empty_recipe"));
    }
    strip_wrapper(&mut members, root, cancel)?;
    Ok(members)
}

fn strip_wrapper(members: &mut [Member], root: &Path, cancel: &AtomicBool) -> Result<()> {
    let first = &members[0].destination;
    let common_boundaries = first
        .match_indices('/')
        .map(|(index, _)| index + 1)
        .take_while(|&offset| {
            members
                .iter()
                .all(|member| member.destination.starts_with(&first[..offset]))
        });
    let mut offsets = common_boundaries.peekable();
    if offsets.peek().is_none() {
        return Ok(());
    }

    // Prefer the layout closest to the archive when multiple prefixes match the game.
    let mut matched_offset = 0;
    'offsets: for offset in std::iter::once(0).chain(offsets) {
        let paths = members.iter().map(|member| &member.destination[offset..]);
        if !paths.clone().all(|path| relative(path).is_ok()) {
            continue;
        }
        let mut checked = HashSet::new();
        for path in paths {
            operation::check()?;
            if cancel.load(Ordering::Relaxed) {
                return Err(invalid("cancelled"));
            }
            let (name, directory) = path
                .split_once('/')
                .map_or((path, false), |(name, _)| (name, true));
            if !checked.insert((name, directory)) {
                continue;
            }
            let target = root.join(name);
            if (if directory {
                target.is_dir()
            } else {
                target.is_file()
            }) && no_links(&target)
            {
                matched_offset = offset;
                break 'offsets;
            }
        }
    }
    if matched_offset != 0 {
        for member in members {
            member.destination.replace_range(..matched_offset, "");
        }
    }
    Ok(())
}

/// `no_links` port: true when neither `path` nor any ancestor is a symlink /
/// reparse point. Missing components are not links.
pub(crate) fn no_links(path: &Path) -> bool {
    path.ancestors().all(|ancestor| {
        if ancestor.as_os_str().is_empty() {
            return true;
        }
        match fs::symlink_metadata(ancestor) {
            Ok(metadata) => !linked(&metadata),
            Err(_) => true,
        }
    })
}

pub(crate) fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(invalid("cancelled"));
    }
    match operation::check() {
        Err(error) if error.to_string() == "task_cancelled" => Err(invalid("cancelled")),
        result => result,
    }
}

pub(crate) struct ArchiveWriter<'a> {
    targets: &'a [DirectTarget],
    cancel: &'a AtomicBool,
    wrote: &'a mut bool,
    format: &'static str,
    installed: Vec<(String, String)>,
    buffer: Vec<u8>,
}

impl<'a> ArchiveWriter<'a> {
    pub fn new(
        targets: &'a [DirectTarget],
        cancel: &'a AtomicBool,
        wrote: &'a mut bool,
        format: &'static str,
    ) -> Self {
        Self {
            targets,
            cancel,
            wrote,
            format,
            installed: Vec::with_capacity(targets.len()),
            buffer: vec![0; 256 * 1024],
        }
    }

    pub fn write_member_to_target(&mut self, member: &Member, mut reader: impl Read) -> Result<()> {
        check_cancel(self.cancel)?;
        let at = self.installed.len();
        let target = self
            .targets
            .get(at)
            .filter(|target| target.path == member.destination)
            .ok_or_else(|| invalid(format!("{}_member_plan_changed", self.format)))?;
        operation::file(at, &member.source);
        let mut out = BufWriter::with_capacity(
            self.buffer.len(),
            install::open_direct_target(&target.file)?,
        );
        *self.wrote = true;
        let mut hasher = Sha256::new();
        let mut total = 0;
        loop {
            check_cancel(self.cancel)?;
            let count = reader.read(&mut self.buffer)?;
            if count == 0 {
                break;
            }
            if count as u64 > member.size - total {
                return Err(invalid(format!("{}_member_size_mismatch", self.format)));
            }
            total += count as u64;
            check_cancel(self.cancel)?;
            out.write_all(&self.buffer[..count])?;
            hasher.update(&self.buffer[..count]);
            operation::advance(count as u64);
        }
        if total != member.size {
            return Err(invalid(format!("{}_member_size_mismatch", self.format)));
        }
        check_cancel(self.cancel)?;
        out.into_inner()
            .map_err(|e| std::io::Error::other(e.to_string()))?
            .sync_all()?;
        let sha = format!("{:x}", hasher.finalize());
        if member
            .expected_sha256
            .as_deref()
            .is_some_and(|expected| expected != sha)
        {
            return Err(invalid(format!("{}_member_hash_mismatch", self.format)));
        }
        self.installed.push((member.destination.clone(), sha));
        operation::finish_file(at + 1);
        Ok(())
    }

    pub fn finish(self) -> Result<Vec<(String, String)>> {
        let parents: BTreeSet<_> = self
            .targets
            .iter()
            .filter_map(|target| target.file.parent())
            .collect();
        for parent in parents {
            install::sync_directory(parent)?;
        }
        Ok(self.installed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_checks_target_before_opening_and_size_before_committing() {
        let temp = tempfile::tempdir().unwrap();
        let target = temp.path().join("file");
        fs::write(&target, b"original").unwrap();
        let targets = [DirectTarget {
            path: "file".into(),
            file: target.clone(),
        }];
        let cancel = AtomicBool::new(false);
        let mut wrote = false;
        let mut member = Member {
            index: 0,
            source: "file".into(),
            destination: "wrong".into(),
            size: 1,
            expected_sha256: None,
        };
        let mut writer = ArchiveWriter::new(&targets, &cancel, &mut wrote, "zip");
        assert_eq!(
            writer
                .write_member_to_target(&member, &b"a"[..])
                .unwrap_err()
                .to_string(),
            "zip_member_plan_changed"
        );
        assert_eq!(fs::read(&target).unwrap(), b"original");
        member.destination = "file".into();
        assert_eq!(
            writer
                .write_member_to_target(&member, &b"ab"[..])
                .unwrap_err()
                .to_string(),
            "zip_member_size_mismatch"
        );
        assert!(fs::read(target).unwrap().is_empty());
    }

    #[test]
    fn relative_boundaries() {
        for path in [
            "../outside",
            "/absolute",
            "a/../b",
            "C:/outside",
            "a\\..\\b",
        ] {
            assert!(relative(path).is_err());
        }
        for path in ["内容.txt", "A.txt", "a.txt", "dir/trailing.", "./dir//file"] {
            relative(path).unwrap();
        }
        #[cfg(windows)]
        assert!(relative("file:stream").is_err());
        #[cfg(unix)]
        relative("file:stream").unwrap();
    }
}
