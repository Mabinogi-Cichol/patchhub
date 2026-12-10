use std::fs;
use std::path::Path;

use patchhub_core::steam::scan;

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}
fn kv(path: &Path) -> String {
    path.display().to_string().replace('\\', "\\\\")
}
fn add_acf(lib: &Path, id: u32, name: &str, dir: &str, flags: Option<&str>) {
    let fl = flags
        .map(|v| format!("\"StateFlags\" \"{v}\""))
        .unwrap_or_default();
    write(&lib.join(format!("steamapps/appmanifest_{id}.acf")), &format!("\"AppState\" {{ \"appid\" \"{id}\" \"name\" \"{name}\" \"installdir\" \"{dir}\" \"buildid\" \"12345\" {fl} }}"));
}

#[test]
fn scans_both_library_layouts_and_distinguishes_duplicate_appids() {
    let tmp = tempfile::tempdir().unwrap();
    let (r1, r2, r3) = (
        tmp.path().join("Steam"),
        tmp.path().join("SD Card 中文"),
        tmp.path().join("Old"),
    );
    for l in [&r1, &r2, &r3] {
        fs::create_dir_all(l.join("steamapps/common/Example")).unwrap();
    }
    write(
        &r1.join("steamapps/libraryfolders.vdf"),
        &format!(
            r#""libraryfolders" {{ "0" {{ "path" "{}" "apps" {{ "42" "1" }} }} "1" {{ "path" "{}" }} "2" "{}" }}"#,
            kv(&r1),
            kv(&r2),
            kv(&r3)
        ),
    );
    add_acf(&r1, 42, "First", "Example", Some("4"));
    add_acf(&r2, 42, "Second", "Example", Some("4"));
    add_acf(&r3, 7, "Third", "Example", Some("4"));
    add_acf(&r1, 99, "Escape", "../escape", Some("4"));
    let rep = scan(&[r1, r2]);
    assert_eq!(rep.installs.len(), 3);
    assert_eq!(rep.diagnostics[0].code, "manifest_invalid");
    let copies: Vec<_> = rep.installs.iter().filter(|g| g.appid == 42).collect();
    assert!(copies.len() == 2 && copies[0].instance_id != copies[1].instance_id);
}

#[cfg(any(windows, unix))]
#[test]
fn rejects_common_link_resolving_outside_library() {
    let tmp = tempfile::tempdir().unwrap();
    let (root, out) = (tmp.path().join("Steam"), tmp.path().join("Outside"));
    fs::create_dir_all(root.join("steamapps")).unwrap();
    fs::create_dir_all(out.join("Game")).unwrap();
    let link = root.join("steamapps/common");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&out, &link).unwrap();
    #[cfg(windows)]
    {
        let r = std::process::Command::new("cmd.exe")
            .args(["/C", "mklink", "/J"])
            .arg(link.to_string_lossy().replace('/', "\\"))
            .arg(out.to_string_lossy().replace('/', "\\"))
            .output()
            .unwrap();
        assert!(r.status.success(), "{r:?}");
    }
    add_acf(&root, 42, "Outside", "Game", Some("4"));
    let rep = scan(&[root]);
    assert!(rep.installs.is_empty() && rep.diagnostics[0].code == "manifest_invalid");
}
