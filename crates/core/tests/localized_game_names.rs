use std::fs;
use std::path::Path;

use patchhub_core::steam::{scan, SteamDlc};

fn write_manifest(root: &Path, appid: u32) {
    fs::create_dir_all(root.join("steamapps/common/Game")).unwrap();
    fs::write(root.join(format!("steamapps/appmanifest_{appid}.acf")), format!(r#""AppState" {{ "appid" "{appid}" "name" "Manifest {appid}" "installdir" "Game" "StateFlags" "4" }}"#)).unwrap();
}

fn language(root: &Path, value: &str) {
    fs::create_dir_all(root.join("config")).unwrap();
    fs::write(root.join("config/config.vdf"), format!(r#""InstallConfigStore" {{ "Software" {{ "Valve" {{ "Steam" {{ "Language" "{value}" }} }} }} }}"#)).unwrap();
}

fn vdf_str(buf: &mut Vec<u8>, k: &str, v: &str) {
    buf.push(1);
    buf.extend(k.as_bytes());
    buf.push(0);
    buf.extend(v.as_bytes());
    buf.push(0);
}
fn vdf_obj(buf: &mut Vec<u8>, k: &str) {
    buf.push(0);
    buf.extend(k.as_bytes());
    buf.push(0);
}

fn appinfo_entry(appid: u32, default: &str, localized: &str, dlc: Option<u32>) -> Vec<u8> {
    let mut p = Vec::new();
    vdf_obj(&mut p, "appinfo");
    vdf_obj(&mut p, "common");
    vdf_str(&mut p, "name", default);
    vdf_obj(&mut p, "name_localized");
    vdf_str(&mut p, "schinese", localized);
    p.extend([8, 8]);
    if let Some(d) = dlc {
        vdf_obj(&mut p, "extended");
        p.push(2);
        p.extend(b"listofdlc\0");
        p.extend(d.to_le_bytes());
        p.push(8);
    }
    p.extend([8, 8]);
    let mut h = vec![0; 68];
    h[..4].copy_from_slice(&appid.to_le_bytes());
    h[4..8].copy_from_slice(&(p.len() as u32 + 60).to_le_bytes());
    h.extend(p);
    h
}

fn write_appinfo(root: &Path, entries: impl IntoIterator<Item = Vec<u8>>) {
    let mut f = Vec::new();
    f.extend(0x0756_4428u32.to_le_bytes());
    f.extend(1u32.to_le_bytes());
    f.extend(entries.into_iter().flatten());
    f.extend(0u32.to_le_bytes());
    fs::create_dir_all(root.join("appcache")).unwrap();
    fs::write(root.join("appcache/appinfo.vdf"), f).unwrap();
}

fn v2a_shard(bucket: u32, entries: Vec<(u32, &str, &str, Option<u32>)>) -> Vec<u8> {
    let keys = [
        "appinfo",
        "common",
        "name",
        "name_localized",
        "schinese",
        "extended",
        "listofdlc",
    ];
    let mut kt = Vec::new();
    for k in keys {
        kt.extend(k.as_bytes());
        kt.push(0);
    }
    let (mut dir, mut data) = (Vec::new(), Vec::new());
    for (id, def, zh, dlc) in entries {
        let mut vdf = vec![0];
        vdf.extend(0i32.to_le_bytes());
        vdf.push(0);
        vdf.extend(1i32.to_le_bytes());
        vdf.push(1);
        vdf.extend(2i32.to_le_bytes());
        vdf.extend(def.as_bytes());
        vdf.push(0);
        vdf.push(0);
        vdf.extend(3i32.to_le_bytes());
        vdf.push(1);
        vdf.extend(4i32.to_le_bytes());
        vdf.extend(zh.as_bytes());
        vdf.extend([0, 8, 8]);
        if let Some(d) = dlc {
            vdf.push(0);
            vdf.extend(5i32.to_le_bytes());
            vdf.push(2);
            vdf.extend(6i32.to_le_bytes());
            vdf.extend(d.to_le_bytes());
            vdf.push(8);
        }
        vdf.extend([8, 8]);
        let mut rec = vec![0u8; 80];
        rec[0..4].copy_from_slice(&id.to_le_bytes());
        rec[4..8].copy_from_slice(&(data.len() as u32).to_le_bytes());
        rec[8..12].copy_from_slice(&((20 + vdf.len()) as u32).to_le_bytes());
        dir.extend(rec);
        data.extend([0u8; 20]);
        data.extend(vdf);
    }
    let mut out = Vec::new();
    for v in [
        0x0756_442Au32,
        1,
        bucket,
        256,
        (dir.len() / 80) as u32,
        dir.len() as u32,
        keys.len() as u32,
        kt.len() as u32,
        data.len() as u32,
        0,
        0,
    ] {
        out.extend(v.to_le_bytes());
    }
    out.extend(dir);
    out.extend(kt);
    out.extend(data);
    out
}

fn dir_link(src: &Path, dst: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(src, dst).unwrap();
    #[cfg(windows)]
    {
        let o = std::process::Command::new("cmd.exe")
            .args(["/C", "mklink", "/J"])
            .arg(dst)
            .arg(src)
            .output()
            .unwrap();
        assert!(o.status.success(), "{o:?}");
    }
}

#[test]
fn v28_and_v2a_read_localized_dlc_without_a_dlc_manifest() {
    let t = tempfile::tempdir().unwrap();
    write_manifest(t.path(), 1227890);
    language(t.path(), "schinese");
    write_appinfo(
        t.path(),
        [
            appinfo_entry(1390150, "Summer Memories+ DLC", "夏日狂想曲+", None),
            appinfo_entry(
                1227890,
                "Summer Memories",
                "夏日狂想曲：乡间的难忘回忆",
                Some(1390150),
            ),
        ],
    );
    assert_eq!(
        scan(&[t.path().to_path_buf()]).installs[0].related_dlc,
        [SteamDlc {
            appid: 1390150,
            name: Some("夏日狂想曲+".into())
        }]
    );

    let t2a = tempfile::tempdir().unwrap();
    write_manifest(t2a.path(), 1227890);
    language(t2a.path(), "schinese");
    fs::create_dir_all(t2a.path().join("appcache/appinfo")).unwrap();
    fs::write(
        t2a.path().join("appcache/appinfo/appinfo_0d.vdf"),
        v2a_shard(13, vec![]),
    )
    .unwrap();
    fs::write(
        t2a.path().join("appcache/appinfo/appinfo_2a.vdf"),
        v2a_shard(
            42,
            vec![(
                1227890,
                "Summer Memories",
                "夏日狂想曲：乡间的难忘回忆",
                Some(1390150),
            )],
        ),
    )
    .unwrap();
    fs::write(
        t2a.path().join("appcache/appinfo/appinfo_ff.vdf"),
        v2a_shard(
            255,
            vec![(1390150, "Summer Memories+ DLC", "夏日狂想曲+", None)],
        ),
    )
    .unwrap();
    let r2a = scan(&[t2a.path().to_owned()]);
    assert_eq!(
        (
            r2a.installs[0].localized_name.as_deref(),
            r2a.installs[0].related_dlc.as_slice()
        ),
        (
            Some("夏日狂想曲：乡间的难忘回忆"),
            &[SteamDlc {
                appid: 1390150,
                name: Some("夏日狂想曲+".into())
            }][..]
        )
    );
}

#[test]
fn root_aliases_work_but_linked_cache_and_config_sources_are_rejected() {
    let t = tempfile::tempdir().unwrap();
    let (root, alias, outside) = (
        t.path().join("Steam"),
        t.path().join("Alias"),
        t.path().join("Outside"),
    );
    write_manifest(&root, 42);
    language(&root, "schinese");
    write_appinfo(&root, [appinfo_entry(42, "Default", "中文显示", None)]);
    dir_link(&root, &alias);
    assert_eq!(
        scan(&[alias]).installs[0].localized_name.as_deref(),
        Some("中文显示")
    );
    fs::rename(root.join("config"), root.join("original-config")).unwrap();
    dir_link(&root.join("original-config"), &root.join("config"));
    assert_eq!(
        scan(std::slice::from_ref(&root)).installs[0]
            .localized_name
            .as_deref(),
        Some("Default")
    );
    fs::create_dir(&outside).unwrap();
    fs::rename(root.join("appcache"), outside.join("appcache")).unwrap();
    dir_link(&outside.join("appcache"), &root.join("appcache"));
    assert!(scan(&[root]).installs[0].localized_name.is_none());
}
