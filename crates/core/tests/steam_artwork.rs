use image::{DynamicImage, ImageFormat};
use patchhub_core::steam_artwork::library_posters;
use std::fs;
use std::io::Cursor;
use std::path::Path;

fn write(root: &Path, relative: &str, bytes: &[u8]) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn image(format: ImageFormat) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::new_rgb8(2, 3)
        .write_to(&mut bytes, format)
        .unwrap();
    bytes.into_inner()
}

#[test]
fn selected_accounts_custom_poster_precedes_language_and_default_cache() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "config/loginusers.vdf", br#""users" { "76561197960265770" { "MostRecent" "1" } "76561197960265771" { "MostRecent" "0" } }"#);
    write(
        root.path(),
        "config/config.vdf",
        br#""InstallConfigStore" { "Software" { "Valve" { "Steam" { "Language" "schinese" } } } }"#,
    );
    let custom = image(ImageFormat::WebP);
    let localized = image(ImageFormat::Png);
    let default = image(ImageFormat::Jpeg);
    write(root.path(), "userdata/42/config/grid/10p.WEBP", &custom);
    write(root.path(), "userdata/43/config/grid/11p.webp", &custom);
    write(
        root.path(),
        "appcache/librarycache/10/hash/library_600x900_schinese.PNG",
        &localized,
    );
    write(
        root.path(),
        "appcache/librarycache/11/hash/library_600x900_schinese.PNG",
        &localized,
    );
    write(
        root.path(),
        "appcache/librarycache/11/library_600x900.jpg",
        &default,
    );
    write(
        root.path(),
        "appcache/librarycache/11/library_capsule_schinese.webp",
        &custom,
    );
    let posters = library_posters(&[root.path().into()], &[10, 11, 11]);
    assert_eq!(posters.len(), 2);
    assert_eq!(posters[&10].bytes, custom);
    assert_eq!(posters[&10].mime, "image/webp");
    assert_eq!(posters[&11].bytes, localized);
    assert_eq!(posters[&11].mime, "image/png");
}

#[test]
fn legacy_flat_cache_actual_mime_corruption_and_requested_scope() {
    let root = tempfile::tempdir().unwrap();
    let valid = image(ImageFormat::Jpeg);
    write(
        root.path(),
        "appcache/librarycache/10_library_600x900.jpg",
        b"damaged",
    );
    write(
        root.path(),
        "appcache/librarycache/10_library_capsule.png",
        &valid,
    );
    write(
        root.path(),
        "appcache/librarycache/11/library_600x900.jpg",
        &valid[..valid.len() / 2],
    );
    write(
        root.path(),
        "appcache/librarycache/12/library_600x900.jpg",
        &valid,
    );
    write(
        root.path(),
        "appcache/librarycache/13/library_header.jpg",
        &valid,
    );
    let posters = library_posters(&[root.path().into()], &[10, 11, 13, 99]);
    assert_eq!(posters.len(), 1);
    assert_eq!(posters[&10].bytes, valid);
    assert_eq!(posters[&10].mime, "image/jpeg");
    assert!(library_posters(&[root.path().into()], &[]).is_empty());
}

#[test]
fn ambiguous_recent_accounts_do_not_leak_another_users_custom_poster() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "config/loginusers.vdf", br#""users" { "76561197960265770" { "MostRecent" "1" } "76561197960265771" { "MostRecent" "1" } }"#);
    write(
        root.path(),
        "userdata/42/config/grid/10p.png",
        &image(ImageFormat::Png),
    );
    assert!(library_posters(&[root.path().into()], &[10]).is_empty());
}

#[test]
fn image_directory_links_cannot_escape_steam_root() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    write(
        outside.path(),
        "10/library_600x900.png",
        &image(ImageFormat::Png),
    );
    fs::create_dir_all(root.path().join("appcache")).unwrap();
    let destination = root.path().join("appcache").join("librarycache");
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path(), &destination).unwrap();
    #[cfg(windows)]
    {
        let output = std::process::Command::new("cmd.exe")
            .args(["/C", "mklink", "/J"])
            .arg(&destination)
            .arg(outside.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    assert!(library_posters(&[root.path().into()], &[10]).is_empty());
}
