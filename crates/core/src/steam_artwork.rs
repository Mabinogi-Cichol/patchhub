//! Read-only posters from the current Steam user's local library cache.
use crate::detection::linked;
use crate::{keyvalues, steam, steam_metadata};
use image::ImageFormat;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct Poster {
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

/// An empty roots slice uses the same discovery as the ordinary Steam scan.
pub fn library_posters(roots: &[PathBuf], appids: &[u32]) -> BTreeMap<u32, Poster> {
    let roots = if roots.is_empty() {
        steam::discover_roots()
    } else {
        roots.to_vec()
    };
    let mut posters = BTreeMap::new();
    let appids: BTreeSet<_> = appids.iter().copied().collect();
    if appids.is_empty() {
        return posters;
    }
    for root in roots {
        let Ok(root) = fs::canonicalize(root) else {
            continue;
        };
        let account = current_account(&root);
        let custom = account
            .map(|account| {
                image_files(&root.join(format!("userdata/{account}/config/grid")), false)
            })
            .unwrap_or_default();
        let language = steam_metadata::interface_language(&root);
        let cache = root.join("appcache/librarycache");
        // The legacy cache stores all apps in one flat directory; list it once.
        let flat = image_files(&cache, false);
        for &appid in &appids {
            if posters.contains_key(&appid) {
                continue;
            }
            let custom_name = format!("{appid}p");
            let mut candidates: Vec<_> = custom
                .iter()
                .filter(|file| {
                    file.file_stem()
                        .and_then(|s| s.to_str())
                        .is_some_and(|stem| stem.eq_ignore_ascii_case(&custom_name))
                })
                .collect();
            let nested = image_files(&cache.join(appid.to_string()), true);
            for stem in ["library_600x900", "library_capsule"] {
                for name in language
                    .as_ref()
                    .map(|language| format!("{stem}_{language}"))
                    .into_iter()
                    .chain(std::iter::once(stem.to_owned()))
                {
                    for (files, is_flat) in [(&nested, false), (&flat, true)] {
                        candidates.extend(
                            files
                                .iter()
                                .filter(|file| cache_name(file, &name, appid, is_flat)),
                        );
                    }
                }
            }
            if let Some(poster) = candidates
                .into_iter()
                .find_map(|path| read_poster(&root, path))
            {
                posters.insert(appid, poster);
            }
        }
    }
    posters
}

fn cache_name(file: &Path, name: &str, appid: u32, flat: bool) -> bool {
    let Some(stem) = file.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    stem.eq_ignore_ascii_case(&format!("{appid}_{name}"))
        || !flat && stem.eq_ignore_ascii_case(name)
}

fn image_files(directory: &Path, recursive: bool) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![directory.to_owned()];
    while let Some(directory) = pending.pop() {
        let Ok(metadata) = fs::symlink_metadata(&directory) else {
            continue;
        };
        if !metadata.is_dir() || linked(&metadata) {
            continue;
        }
        let Ok(entries) = fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(metadata) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if linked(&metadata) {
                continue;
            }
            if recursive && metadata.is_dir() {
                pending.push(entry.path());
            } else if metadata.is_file()
                && entry
                    .path()
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|ext| {
                        ["jpg", "jpeg", "png", "webp"]
                            .iter()
                            .any(|candidate| ext.eq_ignore_ascii_case(candidate))
                    })
            {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    files
}

fn read_local(root: &Path, path: &Path) -> Option<Vec<u8>> {
    let relative = path.strip_prefix(root).ok()?;
    let names: Option<Vec<_>> = relative.iter().map(|name| name.to_str()).collect();
    let names = names?;
    let (filename, dirs) = names.split_last()?;
    let mut opened = steam_metadata::open_metadata_path(root, dirs, filename).ok()?;
    let mut bytes = Vec::new();
    opened.file.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn read_poster(root: &Path, path: &Path) -> Option<Poster> {
    let bytes = read_local(root, path)?;
    let format = image::guess_format(&bytes).ok()?;
    let mime = match format {
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::Png => "image/png",
        ImageFormat::WebP => "image/webp",
        _ => return None,
    };
    // Decode to reject corrupt/truncated files, while returning the original bytes.
    image::ImageReader::with_format(Cursor::new(&bytes), format)
        .decode()
        .ok()?;
    Some(Poster { mime, bytes })
}

fn current_account(root: &Path) -> Option<u32> {
    #[cfg(windows)]
    if let Ok(key) = winreg::HKCU.open_subkey(r"Software\Valve\Steam") {
        let same_root = key
            .get_value::<String, _>("SteamPath")
            .ok()
            .and_then(|path| fs::canonicalize(path).ok())
            .is_some_and(|path| path == root);
        if same_root {
            if let Ok(active) = winreg::HKCU
                .open_subkey(r"Software\Valve\Steam\ActiveProcess")
                .and_then(|key| key.get_value::<u32, _>("ActiveUser"))
            {
                if active != 0 {
                    return Some(active);
                }
            }
        }
    }
    let bytes = read_local(root, &root.join("config/loginusers.vdf"))?;
    let document = keyvalues::parse(&bytes).ok()?;
    let users = keyvalues::field(&document, "users")?.object()?;
    let mut recent = users.iter().filter_map(|(steam_id, user)| {
        let recent = keyvalues::field(user.object()?, "MostRecent")?.text()?;
        (recent == "1").then_some(steam_id)
    });
    let account = recent.next()?;
    if recent.next().is_some() {
        return None;
    }
    account
        .parse::<u64>()
        .ok()?
        .checked_sub(76_561_197_960_265_728)?
        .try_into()
        .ok()
}
