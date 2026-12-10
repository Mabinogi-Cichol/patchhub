use std::{fs, path::Path, sync::atomic::AtomicBool};

use patchhub_core::{
    detection::{self, EvidenceStatus},
    steam::GameInstall,
};
use sha2::{Digest, Sha256};

fn game(root: &Path) -> GameInstall {
    GameInstall {
        instance_id: "test".into(),
        appid: 1,
        name: "test".into(),
        localized_name: None,
        name_language: None,
        related_dlc: vec![],
        installed_dlc: vec![],
        library_path: root.into(),
        install_path: root.into(),
        buildid: None,
        availability: "installed".into(),
        kind: "unknown".into(),
    }
}
fn digest(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn inspect(g: &GameInstall, p: &str, exp: &str) -> detection::FileEvidence {
    detection::inspect_file(g, p, exp, None, &AtomicBool::new(false))
}
fn code(e: &detection::FileEvidence) -> &str {
    &e.diagnostic.as_ref().unwrap().code
}

#[test]
fn file_evidence_reports_match_mismatch_invalid_paths_size_and_cancel() {
    let tmp = tempfile::tempdir().unwrap();
    let g = game(tmp.path());
    let h = digest(b"patch");
    assert_eq!(inspect(&g, "patch.dat", &h).status, EvidenceStatus::Missing);
    fs::write(tmp.path().join("patch.dat"), b"patch").unwrap();
    assert_eq!(inspect(&g, "patch.dat", &h).status, EvidenceStatus::Match);
    let mm = inspect(&g, "patch.dat", &digest(b"other"));
    assert_eq!(
        (mm.status, mm.actual_sha256.as_deref()),
        (EvidenceStatus::Mismatch, Some(h.as_str()))
    );
    fs::create_dir(tmp.path().join("dir")).unwrap();
    assert_eq!(code(&inspect(&g, "dir", &h)), "evidence_not_regular_file");
    assert_eq!(
        code(&inspect(&g, "patch.dat", "invalid")),
        "evidence_invalid_hash"
    );
    for bad in [
        "../patch.dat",
        "/patch.dat",
        "a\\b",
        "C:/patch.dat",
        "patch.dat:stream",
        "NUL",
    ] {
        assert_eq!(code(&inspect(&g, bad, &h)), "evidence_invalid_path");
    }

    // Unsafe boundaries cannot report Missing.
    let (lib, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut gb = game(out.path());
    gb.library_path = lib.path().into();
    assert_eq!(
        code(&inspect(&gb, "missing", &digest(b""))),
        "evidence_boundary_violation"
    );
    gb.install_path = lib.path().join("missing-game");
    assert_eq!(
        inspect(&gb, "missing", &digest(b"")).status,
        EvidenceStatus::UnreadableOrUnsafe
    );

    let e_sz = detection::inspect_file(&g, "patch.dat", &h, Some(4), &AtomicBool::new(false));
    assert!(code(&e_sz) == "evidence_size_limit" && e_sz.actual_sha256.is_none());
    let e_can = detection::inspect_file(&g, "patch.dat", &h, None, &AtomicBool::new(true));
    assert!(code(&e_can) == "evidence_cancelled" && e_can.actual_sha256.is_none());
}

#[cfg(unix)]
#[test]
fn links_in_target_game_library_or_ancestors_are_unknown() {
    use std::os::unix::fs::symlink;
    let (tmp, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    fs::write(out.path().join("patch.dat"), b"patch").unwrap();
    symlink(out.path().join("patch.dat"), tmp.path().join("patch.dat")).unwrap();
    assert_eq!(
        code(&inspect(&game(tmp.path()), "patch.dat", &digest(b"patch"))),
        "evidence_linked_path"
    );
    symlink(out.path(), tmp.path().join("linked")).unwrap();
    let mut g = game(&tmp.path().join("linked"));
    assert_eq!(
        code(&inspect(&g, "missing", &digest(b""))),
        "evidence_linked_path"
    );
    g.install_path = tmp.path().to_owned();
    assert_eq!(
        code(&inspect(&g, "missing", &digest(b""))),
        "evidence_linked_path"
    );
}

#[cfg(windows)]
#[test]
fn junction_ancestor_is_rejected_even_when_target_is_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let (real, linked) = (tmp.path().join("real"), tmp.path().join("linked"));
    fs::create_dir_all(real.join("game")).unwrap();
    let st = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&linked)
        .arg(&real)
        .output()
        .unwrap();
    assert!(
        st.status.success(),
        "{}",
        String::from_utf8_lossy(&st.stderr)
    );
    let res = inspect(&game(&linked.join("game")), "missing", &digest(b""));
    fs::remove_dir(&linked).unwrap();
    assert_eq!(code(&res), "evidence_linked_path");
}
