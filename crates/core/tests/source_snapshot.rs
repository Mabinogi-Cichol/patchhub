use std::fs;

use patchhub_core::sources::{
    snapshot::SourceSnapshot,
    store::{read_bounded, SourceStore},
    GameQuery,
};

fn game(appid: u32) -> GameQuery {
    GameQuery {
        appid,
        name: format!("Game {appid}"),
        localized_name: None,
        related_dlc: vec![],
        instance_id: None,
    }
}

fn dir_link(target: &std::path::Path, link: &std::path::Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        let o = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
}

#[test]
fn snapshot_reads_without_initializing_or_repairing_state() {
    let tmp = tempfile::tempdir().unwrap();
    let absent = tmp.path().join("absent");
    assert!(
        SourceSnapshot::load(&absent, &[game(42)], 1234)
            .unwrap()
            .is_none()
            && !absent.exists()
    );

    let state = tmp.path().join("state");
    let store = SourceStore::open(&state).unwrap();
    let (sp, scp, lock_before) = (
        store.paths().settings(),
        store.paths().schema(),
        store.paths().settings_lock().exists(),
    );
    let (sb, scb) = (fs::read(&sp).unwrap(), fs::read(&scp).unwrap());
    drop(store);
    let snap = SourceSnapshot::load(&state, &[game(42)], 1_700_000_000)
        .unwrap()
        .unwrap();
    assert_eq!(
        (snap.now_unix(), snap.settings_revision()),
        (1_700_000_000, 1)
    );
    assert_eq!(
        (
            fs::read(&sp).unwrap(),
            fs::read(&scp).unwrap(),
            state.join("sources/rust-v1/settings.lock").exists()
        ),
        (sb, scb, lock_before)
    );

    fs::write(&sp, b"{broken").unwrap();
    assert!(
        SourceSnapshot::load(&state, &[game(42)], 1234).is_err()
            && fs::read(&sp).unwrap() == b"{broken"
    );
}

#[test]
fn linked_legacy_dirs_ignored_and_current_dirs_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    let root = SourceStore::open(&state).unwrap().paths().root().to_owned();
    let rm_link = |link: &std::path::Path| {
        #[cfg(unix)]
        fs::remove_file(link).unwrap();
        #[cfg(windows)]
        fs::remove_dir(link).unwrap();
    };
    for (sub, expect_ok) in [("cache", true), ("index", false)] {
        let out = tempfile::tempdir().unwrap();
        fs::write(out.path().join("record.json"), b"{}").unwrap();
        let link = root.join(sub);
        dir_link(out.path(), &link);
        assert_eq!(
            read_bounded(&link.join("record.json"))
                .unwrap_err()
                .to_string(),
            "linked_source_state"
        );
        assert_eq!(
            SourceSnapshot::load(&state, &[game(42)], 1234).is_ok(),
            expect_ok,
            "{sub}"
        );
        rm_link(&link);
    }
}
