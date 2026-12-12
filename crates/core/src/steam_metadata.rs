//! Optional Steam name metadata; failures leave the manifest scan intact.
use crate::appinfo::{self, ResolvedName};
use crate::keyvalues::{self, field, Value};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

type AppinfoCacheKey = (PathBuf, u64, Option<SystemTime>, Option<String>, Vec<u32>);
static APPINFO_CACHE: OnceLock<Mutex<HashMap<AppinfoCacheKey, HashMap<u32, ResolvedName>>>> =
    OnceLock::new();

const MAX_CONFIG_BYTES: u64 = 4 * 1024 * 1024;
const MAX_APPINFO_BYTES: u64 = 256 * 1024 * 1024;

// Unix lookups stay relative to these handles. Windows directory handles
// exclude write/delete sharing to prevent traversal components being replaced.
pub(crate) struct MetadataFile {
    pub(crate) file: File,
    _directories: Vec<File>,
}

enum OpenDirError {
    NotFound(String),
    Blocked(String),
}

impl OpenDirError {
    #[cfg(any(unix, windows))]
    fn from_open(error: std::io::Error) -> Self {
        match error.kind() {
            std::io::ErrorKind::NotFound => Self::NotFound(error.to_string()),
            _ => Self::Blocked(error.to_string()),
        }
    }

    fn into_message(self) -> String {
        match self {
            Self::NotFound(message) | Self::Blocked(message) => message,
        }
    }
}

#[cfg(unix)]
fn open_dir_chain(root: &Path, dirs: &[&str]) -> Result<Vec<File>, OpenDirError> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::fs::OpenOptionsExt;

    let root_file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(root)
        .map_err(OpenDirError::from_open)?;
    let mut handles = vec![root_file];
    for &dir in dirs {
        let name = CString::new(dir).map_err(|e| OpenDirError::Blocked(e.to_string()))?;
        let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_DIRECTORY;
        let parent = handles.last().unwrap();
        let fd = unsafe { libc::openat(parent.as_raw_fd(), name.as_ptr(), flags) };
        if fd < 0 {
            let err = std::io::Error::last_os_error();
            return Err(if err.raw_os_error() == Some(libc::ENOENT) {
                OpenDirError::NotFound(err.to_string())
            } else {
                OpenDirError::Blocked(err.to_string())
            });
        }
        handles.push(unsafe { File::from_raw_fd(fd) });
    }
    Ok(handles)
}

#[cfg(unix)]
pub(crate) fn open_metadata_path(
    root: &Path,
    dirs: &[&str],
    filename: &str,
) -> Result<MetadataFile, String> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd};

    let directories = open_dir_chain(root, dirs).map_err(OpenDirError::into_message)?;
    let name = CString::new(filename).map_err(|e| e.to_string())?;
    let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK;
    let parent = directories.last().unwrap();
    // Component names are fixed and have no separators; the parent handle
    // anchors lookup even if the path is replaced between operations.
    let fd = unsafe { libc::openat(parent.as_raw_fd(), name.as_ptr(), flags) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // Successful openat transfers this fresh descriptor to File.
    let file = unsafe { File::from_raw_fd(fd) };
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("Steam name metadata is not a regular file".into());
    }
    Ok(MetadataFile {
        file,
        _directories: directories,
    })
}

#[cfg(windows)]
fn open_windows_dir(path: &Path) -> Result<File, OpenDirError> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    const FILE_READ_ATTRIBUTES: u32 = 0x80;
    const FILE_SHARE_READ: u32 = 1;

    let file = fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
        .map_err(OpenDirError::from_open)?;
    let metadata = file
        .metadata()
        .map_err(|e| OpenDirError::Blocked(e.to_string()))?;
    if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(OpenDirError::Blocked(
            "Steam metadata directory is a reparse point or not a directory".into(),
        ));
    }
    Ok(file)
}

#[cfg(windows)]
fn open_dir_chain(root: &Path, dirs: &[&str]) -> Result<Vec<File>, OpenDirError> {
    let mut handles = Vec::with_capacity(dirs.len() + 1);
    let mut current = root.to_path_buf();
    handles.push(open_windows_dir(&current)?);
    for &dir in dirs {
        current.push(dir);
        handles.push(open_windows_dir(&current)?);
    }
    Ok(handles)
}

#[cfg(windows)]
pub(crate) fn open_metadata_path(
    root: &Path,
    dirs: &[&str],
    filename: &str,
) -> Result<MetadataFile, String> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    const FILE_SHARE_READ: u32 = 1;

    let directories = open_dir_chain(root, dirs).map_err(OpenDirError::into_message)?;
    let mut file_path = root.to_path_buf();
    for &dir in dirs {
        file_path.push(dir);
    }
    file_path.push(filename);
    let file = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(file_path)
        .map_err(|e| e.to_string())?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err("Steam metadata is a reparse point or not a regular file".into());
    }
    Ok(MetadataFile {
        file,
        _directories: directories,
    })
}

#[cfg(not(any(unix, windows)))]
fn open_dir_chain(_root: &Path, _dirs: &[&str]) -> Result<Vec<File>, OpenDirError> {
    Err(OpenDirError::Blocked(
        "Safe Steam name metadata reading is unavailable on this platform".into(),
    ))
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn open_metadata_path(
    _root: &Path,
    _dirs: &[&str],
    _filename: &str,
) -> Result<MetadataFile, String> {
    Err("Safe Steam name metadata reading is unavailable on this platform".into())
}

#[cfg(test)]
fn open_metadata(root: &Path, directory: &str, filename: &str) -> Result<MetadataFile, String> {
    open_metadata_path(root, &[directory], filename)
}

fn read_metadata_path<T>(
    root: &Path,
    dirs: &[&str],
    filename: &str,
    max_bytes: u64,
    mut parse: impl FnMut(&mut File) -> Result<T, String>,
) -> Result<T, String> {
    let mut last_error = String::new();
    for _ in 0..2 {
        let attempt = (|| {
            let mut opened = open_metadata_path(root, dirs, filename)?;
            let before = opened.file.metadata().map_err(|e| e.to_string())?;
            if before.len() > max_bytes {
                return Err("Steam name metadata exceeds its size limit".into());
            }
            let parsed = parse(&mut opened.file)?;
            let after = opened.file.metadata().map_err(|e| e.to_string())?;
            if before.len() != after.len() || before.modified().ok() != after.modified().ok() {
                return Err("Steam name metadata changed while reading".into());
            }
            Ok(parsed)
        })();
        match attempt {
            Ok(value) => return Ok(value),
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

fn normalize_language(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_ascii_lowercase())
}

fn config_language(root: &Path) -> Option<String> {
    read_metadata_path(root, &["config"], "config.vdf", MAX_CONFIG_BYTES, |file| {
        let mut bytes = Vec::new();
        file.take(MAX_CONFIG_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        let document = keyvalues::parse(&bytes).map_err(|e| e.to_string())?;
        let mut object = &document;
        for key in ["InstallConfigStore", "Software", "Valve", "Steam"] {
            object = field(object, key)
                .and_then(Value::object)
                .ok_or("missing language path")?;
        }
        Ok(field(object, "Language")
            .and_then(Value::text)
            .and_then(normalize_language))
    })
    .ok()
    .flatten()
}

struct RegistryLanguage {
    root: PathBuf,
    language: String,
}

#[cfg(windows)]
fn registry_language() -> Option<RegistryLanguage> {
    let key = winreg::HKCU.open_subkey(r"Software\Valve\Steam").ok()?;
    Some(RegistryLanguage {
        root: PathBuf::from(key.get_value::<String, _>("SteamPath").ok()?),
        language: key.get_value("Language").ok()?,
    })
}

#[cfg(not(windows))]
fn registry_language() -> Option<RegistryLanguage> {
    None
}

fn language_for_root(root: &Path, registry: Option<RegistryLanguage>) -> Option<String> {
    config_language(root).or_else(|| {
        let registry = registry?;
        let registry_root = fs::canonicalize(registry.root).ok()?;
        (registry_root == root)
            .then(|| normalize_language(&registry.language))
            .flatten()
    })
}

pub(crate) fn interface_language(root: &Path) -> Option<String> {
    language_for_root(root, registry_language())
}

enum ShardedDir {
    Missing,
    Blocked,
    Present(Vec<String>),
}

fn is_sharded_appinfo_filename(name: &str) -> bool {
    let Some(hex) = name
        .strip_prefix("appinfo_")
        .and_then(|rest| rest.strip_suffix(".vdf"))
    else {
        return false;
    };
    !hex.is_empty()
        && hex
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn list_appinfo_shards(root: &Path) -> ShardedDir {
    let _guards = match open_dir_chain(root, &["appcache", "appinfo"]) {
        Ok(handles) => handles,
        Err(OpenDirError::NotFound(_)) => return ShardedDir::Missing,
        Err(OpenDirError::Blocked(_)) => return ShardedDir::Blocked,
    };
    let Ok(entries) = fs::read_dir(root.join("appcache").join("appinfo")) else {
        return ShardedDir::Blocked;
    };
    let mut shards = Vec::new();
    for entry in entries.flatten() {
        if let Some(name) = entry.file_name().to_str() {
            if is_sharded_appinfo_filename(name) {
                shards.push(name.to_owned());
            }
        }
    }
    shards.sort();
    ShardedDir::Present(shards)
}

fn collect_missing_dlc_targets(
    names: &HashMap<u32, ResolvedName>,
    targets: &HashSet<u32>,
) -> HashSet<u32> {
    names
        .values()
        .flat_map(|app| app.dlc_appids.iter().copied())
        .filter(|appid| !targets.contains(appid))
        .collect()
}

pub(crate) fn names_for_root(
    root: &Path,
    targets: &HashSet<u32>,
    language: Option<&str>,
) -> HashMap<u32, ResolvedName> {
    if targets.is_empty() {
        return HashMap::new();
    }
    match list_appinfo_shards(root) {
        ShardedDir::Blocked => HashMap::new(),
        ShardedDir::Present(shards) if !shards.is_empty() => {
            let read_shards = |targets| {
                shards
                    .iter()
                    .filter_map(move |shard| {
                        read_metadata_path(
                            root,
                            &["appcache", "appinfo"],
                            shard,
                            MAX_APPINFO_BYTES,
                            |file| appinfo::parse_names(file, targets, language),
                        )
                        .ok()
                    })
                    .flatten()
            };
            let mut names: HashMap<_, _> = read_shards(targets).collect();
            let dlc_targets = collect_missing_dlc_targets(&names, targets);
            if !dlc_targets.is_empty() {
                names.extend(read_shards(&dlc_targets));
            }
            names
        }
        ShardedDir::Missing | ShardedDir::Present(_) => {
            let mut sorted_targets: Vec<u32> = targets.iter().copied().collect();
            sorted_targets.sort_unstable();
            let lang_key = language.map(str::to_owned);
            let mut key_out: Option<AppinfoCacheKey> = None;
            let result = read_metadata_path(
                root,
                &["appcache"],
                "appinfo.vdf",
                MAX_APPINFO_BYTES,
                |file| {
                    let meta = file.metadata().map_err(|e| e.to_string())?;
                    let key = (
                        root.to_path_buf(),
                        meta.len(),
                        meta.modified().ok(),
                        lang_key.clone(),
                        sorted_targets.clone(),
                    );
                    if let Some(cached) = APPINFO_CACHE
                        .get_or_init(|| Mutex::new(HashMap::new()))
                        .lock()
                        .ok()
                        .and_then(|c| c.get(&key).cloned())
                    {
                        return Ok(cached);
                    }
                    let mut names = appinfo::parse_names(file, targets, language)?;
                    let dlc_targets = collect_missing_dlc_targets(&names, targets);
                    if !dlc_targets.is_empty() {
                        names.extend(appinfo::parse_names(file, &dlc_targets, language)?);
                    }
                    key_out = Some(key);
                    Ok(names)
                },
            );
            if let (Ok(names), Some(key)) = (&result, key_out) {
                if let Ok(mut cache) = APPINFO_CACHE
                    .get_or_init(|| Mutex::new(HashMap::new()))
                    .lock()
                {
                    if cache.len() >= 8 {
                        cache.clear();
                    }
                    cache.insert(key, names.clone());
                }
            }
            result.unwrap_or_default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(root: &Path, lang: &str) {
        fs::create_dir_all(root.join("config")).unwrap();
        fs::write(root.join("config/config.vdf"), format!(r#""InstallConfigStore" {{ "Software" {{ "Valve" {{ "Steam" {{ "Language" "{lang}" }} }} }} }}"#)).unwrap();
    }
    fn reg(root: &Path, lang: &str) -> Option<RegistryLanguage> {
        Some(RegistryLanguage {
            root: root.to_owned(),
            language: lang.into(),
        })
    }
    fn dir_link(src: &Path, dst: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(src, dst).unwrap();
        #[cfg(windows)]
        assert!(std::process::Command::new("cmd.exe")
            .args(["/C", "mklink", "/J"])
            .arg(dst)
            .arg(src)
            .output()
            .unwrap()
            .status
            .success());
    }
    fn v28(appid: u32, default: &str, zh: &str) -> Vec<u8> {
        use crate::appinfo::tests::{container, object, payload, text};
        let data = payload(vec![
            text("name", default),
            object("name_localized", vec![text("schinese", zh)]),
        ]);
        container(vec![(appid, data)])
    }
    fn v2a(bucket: u32, appid: u32, default: &str, zh: &str, dlc: Option<u32>) -> Vec<u8> {
        use crate::appinfo::tests::{idx_obj, idx_payload, idx_text, idx_u32, v2a_container};
        let keys = [
            "appinfo",
            "common",
            "name",
            "name_localized",
            "schinese",
            "extended",
            "listofdlc",
        ];
        let mut children = vec![idx_obj(
            1,
            vec![idx_text(2, default), idx_obj(3, vec![idx_text(4, zh)])],
        )];
        if let Some(dlc) = dlc {
            children.push(idx_obj(5, vec![idx_u32(6, dlc)]));
        }
        v2a_container(bucket, 256, &keys, vec![(appid, idx_payload(children))])
    }

    #[test]
    fn language_resolution_retry_and_size_limit() {
        let (t, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let root = fs::canonicalize(t.path()).unwrap();
        assert_eq!(
            language_for_root(&root, reg(&root, " SCHINESE ")).as_deref(),
            Some("schinese")
        );
        config(&root, " TCHINESE ");
        assert_eq!(
            language_for_root(&root, reg(&root, "schinese")).as_deref(),
            Some("tchinese")
        );
        for raw in [
            r#""InstallConfigStore" { "Software" { "Valve" { "Steam" { "Language" "  " } } } }"#,
            "broken {",
            r#""InstallConfigStore" { "Software" {} }"#,
        ] {
            fs::write(root.join("config/config.vdf"), raw).unwrap();
            assert_eq!(
                language_for_root(&root, reg(&root, "schinese")).as_deref(),
                Some("schinese")
            );
        }
        assert_eq!(
            language_for_root(&root, reg(other.path(), "schinese")),
            None
        );
        assert_eq!(language_for_root(&root, reg(&root, " ")), None);
        config(&root, " UNKNOWN_LANGUAGE ");
        assert_eq!(
            language_for_root(&root, None).as_deref(),
            Some("unknown_language")
        );

        fs::write(root.join("config/config.vdf"), b"abc").unwrap();
        let mut calls = 0;
        let val = read_metadata_path(&root, &["config"], "config.vdf", 3, |f| {
            calls += 1;
            let mut b = Vec::new();
            f.read_to_end(&mut b).unwrap();
            if calls == 1 {
                Err("transient".into())
            } else {
                Ok(b)
            }
        })
        .unwrap();
        assert_eq!((calls, val.as_slice()), (2, b"abc".as_slice()));
        calls = 0;
        assert!(
            read_metadata_path(&root, &["config"], "config.vdf", 3, |_| {
                calls += 1;
                Err::<(), _>("fail".into())
            })
            .is_err()
                && calls == 2
        );
        calls = 0;
        assert!(
            read_metadata_path(&root, &["config"], "config.vdf", 2, |_| {
                calls += 1;
                Ok(())
            })
            .is_err()
                && calls == 0
        );
    }

    #[test]
    fn security_links_and_sharded_appinfo_precedence() {
        let (t, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let root = fs::canonicalize(t.path()).unwrap();
        fs::write(out.path().join("config.vdf"), b"outside").unwrap();
        dir_link(out.path(), &root.join("config"));
        assert!(open_metadata(&root, "config", "config.vdf").is_err());
        fs::create_dir(root.join("appcache")).unwrap();
        dir_link(out.path(), &root.join("appcache/appinfo.vdf"));
        assert!(open_metadata(&root, "appcache", "appinfo.vdf").is_err());
        dir_link(out.path(), &root.join("appcache/appinfo"));
        assert!(matches!(list_appinfo_shards(&root), ShardedDir::Blocked));
        assert!(names_for_root(&root, &HashSet::from([1227890]), Some("schinese")).is_empty());

        let t2 = tempfile::tempdir().unwrap();
        let r2 = fs::canonicalize(t2.path()).unwrap();
        fs::create_dir(r2.join("appcache")).unwrap();
        fs::write(
            r2.join("appcache/appinfo.vdf"),
            v28(42, "Legacy", "老版本中文"),
        )
        .unwrap();
        let names = || names_for_root(&r2, &HashSet::from([42]), Some("schinese"));
        assert_eq!(names()[&42].name, "老版本中文");
        let shards = r2.join("appcache/appinfo");
        fs::create_dir(&shards).unwrap();
        assert_eq!(names()[&42].name, "老版本中文");
        for (file, content) in [
            (
                "appinfo_00.vdf",
                v2a(0, 42, "Sharded Game", "分片中文名", Some(43)),
            ),
            (
                "appinfo_01.vdf",
                v2a(1, 43, "Sharded DLC", "分片DLC中文", None),
            ),
            ("appinfo_02.vdf", b"corrupt".to_vec()),
            ("ignore_me.vdf", b"corrupt".to_vec()),
        ] {
            fs::write(shards.join(file), content).unwrap();
        }
        let sh = names();
        assert_eq!(
            (
                sh[&42].name.as_str(),
                sh[&43].name.as_str(),
                sh[&42].dlc_appids.as_slice()
            ),
            ("分片中文名", "分片DLC中文", &[43][..])
        );
        assert!(
            is_sharded_appinfo_filename("appinfo_0a.vdf")
                && !is_sharded_appinfo_filename("appinfo_0A.vdf")
                && !is_sharded_appinfo_filename("appinfo.vdf")
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_final_symlink_and_fifo_without_blocking() {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        let t = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(t.path()).unwrap();
        fs::create_dir(root.join("config")).unwrap();
        let (target, path) = (root.join("outside.vdf"), root.join("config/config.vdf"));
        fs::write(&target, b"outside").unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        assert!(open_metadata(&root, "config", "config.vdf").is_err());
        fs::remove_file(&path).unwrap();
        let c = CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert!(open_metadata(&root, "config", "config.vdf").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn held_handles_block_directory_replacement_and_file_writes() {
        let t = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(t.path()).unwrap();
        config(&root, "schinese");
        let opened = open_metadata(&root, "config", "config.vdf").unwrap();
        assert!(fs::rename(root.join("config"), root.join("moved")).is_err());
        assert!(fs::write(root.join("config/config.vdf"), b"changed").is_err());
        drop(opened);
        fs::rename(root.join("config"), root.join("moved")).unwrap();
    }
}
