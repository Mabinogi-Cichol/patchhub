use std::{fs, io::Cursor, path::Path};

use image::{DynamicImage, ImageFormat};
use patchhub_core::steam_artwork::library_posters;

fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, bytes).unwrap();
}
fn img(fmt: ImageFormat) -> Vec<u8> {
    let mut b = Cursor::new(Vec::new());
    DynamicImage::new_rgb8(2, 3).write_to(&mut b, fmt).unwrap();
    b.into_inner()
}

#[test]
fn poster_precedence_account_isolation_and_legacy_fallback() {
    let (custom, localized, default) = (
        img(ImageFormat::WebP),
        img(ImageFormat::Png),
        img(ImageFormat::Jpeg),
    );
    // 1. Custom poster > localized > default cache.
    let r1 = tempfile::tempdir().unwrap();
    write(r1.path(), "config/loginusers.vdf", br#""users" { "76561197960265770" { "MostRecent" "1" } "76561197960265771" { "MostRecent" "0" } }"#);
    write(
        r1.path(),
        "config/config.vdf",
        br#""InstallConfigStore" { "Software" { "Valve" { "Steam" { "Language" "schinese" } } } }"#,
    );
    write(r1.path(), "userdata/42/config/grid/10p.WEBP", &custom);
    write(r1.path(), "userdata/43/config/grid/11p.webp", &custom);
    write(
        r1.path(),
        "appcache/librarycache/10/hash/library_600x900_schinese.PNG",
        &localized,
    );
    write(
        r1.path(),
        "appcache/librarycache/11/hash/library_600x900_schinese.PNG",
        &localized,
    );
    write(
        r1.path(),
        "appcache/librarycache/11/library_600x900.jpg",
        &default,
    );
    write(
        r1.path(),
        "appcache/librarycache/11/library_capsule_schinese.webp",
        &custom,
    );
    let p1 = library_posters(&[r1.path().into()], &[10, 11, 11]);
    assert_eq!(
        (p1.len(), p1[&10].mime, p1[&11].mime),
        (2, "image/webp", "image/png")
    );
    assert_eq!((&p1[&10].bytes, &p1[&11].bytes), (&custom, &localized));

    write(
        r1.path(),
        "appcache/librarycache/12/library_600x900.jpg",
        b"damaged",
    );
    write(
        r1.path(),
        "appcache/librarycache/12_library_capsule.png",
        &default,
    );
    let fallback = library_posters(&[r1.path().into()], &[12, 99]);
    assert_eq!(fallback.len(), 1);
    assert_eq!(
        (fallback[&12].mime, &fallback[&12].bytes),
        ("image/jpeg", &default)
    );
}

#[test]
fn image_directory_links_cannot_escape_steam_root() {
    let (root, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    write(out.path(), "10/library_600x900.png", &img(ImageFormat::Png));
    fs::create_dir_all(root.path().join("appcache")).unwrap();
    let dst = root.path().join("appcache").join("librarycache");
    #[cfg(unix)]
    std::os::unix::fs::symlink(out.path(), &dst).unwrap();
    #[cfg(windows)]
    {
        let o = std::process::Command::new("cmd.exe")
            .args(["/C", "mklink", "/J"])
            .arg(&dst)
            .arg(out.path())
            .output()
            .unwrap();
        assert!(o.status.success(), "{o:?}");
    }
    assert!(library_posters(&[root.path().into()], &[10]).is_empty());
}
