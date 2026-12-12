//! Public write-boundary regression tests.

use std::{fs, io, path::Path};

use patchhub_core::{
    catalog::Platform,
    install::{self, InstallOperation},
    installer::{outcome::CancellationCause, service::*, HttpResponse, Transport},
    projection::DomainError,
    sources::{
        model::{GameQuery, Mirror, SourceDetail, SourceIndex, SourceIndexEntry},
        Sources,
    },
};

fn platform() -> Platform {
    if cfg!(windows) {
        Platform::Windows
    } else {
        Platform::Steamos
    }
}

struct Offline;
impl Transport for Offline {
    fn get(&self, _: &str, _: Option<&str>, _: Option<&str>) -> io::Result<HttpResponse> {
        panic!("invalid boundary before network")
    }
}

struct Lease;
impl TaskLease for Lease {
    fn cancelled(&self) -> bool {
        false
    }
    fn cancellation_cause(&self) -> Option<CancellationCause> {
        None
    }
}

fn manifest(root: &Path, name: &str) {
    fs::create_dir_all(root.join("steamapps/common").join(name)).unwrap();
    fs::write(root.join("steamapps/appmanifest_42.acf"), format!("\"AppState\" {{ \"appid\" \"42\" \"name\" \"Fixture\" \"installdir\" \"{name}\" \"buildid\" \"100\" \"StateFlags\" \"4\" }}")).unwrap();
}

fn invoke(host: &ValidatedHostContext, id: &str) -> DomainError {
    let mut emit = |_| {};
    install(
        InstallRequest {
            request_id: RequestId::new("request").unwrap(),
            instance_id: InstanceId::new(id).unwrap(),
            operation: InstallOperation::Overwrite,
            target: InstallTarget::PublisherZipSelection {
                selection_id: ZipSelectionId::new(&format!("zip-selection-{}-42", "a".repeat(24)))
                    .unwrap(),
            },
            cleanup_policy: CleanupPolicy::Disabled,
        },
        InstallerDeps {
            host,
            transport: &Offline,
            worker: None,
            control: &Lease,
            emit: &mut emit,
        },
    )
    .unwrap_err()
}

#[test]
fn ids_context_rescan_recovery_and_download_cancel_boundaries() {
    // 1. Checked IDs enforce UTF-8 byte lengths, controls, and selection shapes.
    assert!(
        RequestId::new(&"中".repeat(42)).is_ok()
            && RequestId::new(&"中".repeat(43)).is_err()
            && RequestId::new("\u{85}").is_err()
    );
    assert!(
        InstanceId::new(&"中".repeat(5461)).is_ok() && InstanceId::new(&"中".repeat(5462)).is_err()
    );
    assert!(
        ZipSelectionId::new("zip-selection-foo-42").is_err()
            && ExeSelectionId::new("exe-selection-foo-42").is_err()
    );

    // 2. Platform mismatch, state overlap, write-time Steam rescan, readonly empty recovery.
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("Steam");
    manifest(&root, "Old");
    let wrong = if cfg!(windows) {
        Platform::Steamos
    } else {
        Platform::Windows
    };
    let state = t.path().join("state");
    assert_eq!(
        ValidatedHostContext::new(&state, std::slice::from_ref(&root), wrong)
            .unwrap_err()
            .code,
        "platform_mismatch"
    );
    let nested = root.join("steamapps/common/Old/state");
    assert_eq!(
        ValidatedHostContext::new(&nested, std::slice::from_ref(&root), platform())
            .unwrap_err()
            .code,
        "state_overlaps_game"
    );
    assert!(!nested.exists() && !state.exists());

    let id = patchhub_core::steam::scan(std::slice::from_ref(&root))
        .installs
        .remove(0)
        .instance_id;
    let host = ValidatedHostContext::new(&state, std::slice::from_ref(&root), platform()).unwrap();
    if let Some(code) = patchhub_core::installer::host_identity_blocker() {
        assert_eq!(recover(&host).unwrap_err().code, code);
        assert!(!state.exists());
        return;
    }
    assert!(recover(&host).unwrap().is_empty());
    manifest(&root, "New");
    assert_eq!(invoke(&host, &id).code, "instance_not_found");
    assert!(!state.exists());

    // 3. Publisher download cancel/failure maps cleanly before any transaction.
    struct DownloadFailure(&'static str);
    impl Transport for DownloadFailure {
        fn get(&self, _: &str, _: Option<&str>, _: Option<&str>) -> io::Result<HttpResponse> {
            Err(io::Error::other(self.0))
        }
    }
    for (t_code, expected) in [
        ("task_cancelled", "cancelled"),
        ("download_cancelled", "cancelled"),
        ("network_unavailable", "download_failed"),
    ] {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("Steam");
        manifest(&root, "Game");
        let gdir = root.join("steamapps/common/Game");
        fs::write(gdir.join("original.txt"), b"original").unwrap();
        let id = patchhub_core::steam::scan(std::slice::from_ref(&root))
            .installs
            .remove(0)
            .instance_id;
        let state = t.path().join("state");
        let host = ValidatedHostContext::new(&state, &[root], platform()).unwrap();
        let now = patchhub_core::clock::now().unwrap();
        let s = Sources::open(&state).unwrap();
        let fp = patchhub_core::sources::index::parser_fingerprint(
            s.registry()
                .rules()
                .iter()
                .find(|r| r.id == "patchmoe")
                .unwrap(),
        );
        s.store()
            .save_index(&SourceIndex {
                parser_fingerprint: fp,
                schema_version: patchhub_core::sources::SOURCE_INDEX_SCHEMA_VERSION,
                source_id: "patchmoe".into(),
                revision: 1,
                complete: true,
                checked_at: now,
                updated_at: now,
                etag: None,
                modified: None,
                pending: vec![],
                entries: vec![SourceIndexEntry {
                    title: "Fixture".into(),
                    aliases: vec![],
                    page: "https://www.patch.moe/".into(),
                    appid: Some(42),
                    current_step: 1,
                    total_steps: 1,
                    step_data: None,
                    details: vec![SourceDetail {
                        title: "Fixture".into(),
                        page: "https://www.patch.moe/".into(),
                        steam_ids: vec![42],
                        mirrors: vec![Mirror {
                            url: "https://download.patch.moe/fixture.zip".into(),
                            label: None,
                            format: "zip".into(),
                        }],
                        languages: vec!["zh-CN".into()],
                        reported_format: Some("zip".into()),
                        ..Default::default()
                    }],
                }],
            })
            .unwrap();
        let q = GameQuery {
            appid: 42,
            name: "Fixture".into(),
            localized_name: None,
            related_dlc: vec![],
            instance_id: Some(id.clone()),
        };
        let sel = patchhub_core::installer::zip_selection_id(
            &Sources::open(&state)
                .unwrap()
                .registry()
                .index_candidates(&q)[0],
        )
        .unwrap();
        let mut emit = |_| {};
        let err = install(
            InstallRequest {
                request_id: RequestId::new("dl-cancel").unwrap(),
                instance_id: InstanceId::new(&id).unwrap(),
                operation: InstallOperation::Overwrite,
                target: InstallTarget::PublisherZipSelection {
                    selection_id: ZipSelectionId::new(&sel).unwrap(),
                },
                cleanup_policy: CleanupPolicy::AfterCommit,
            },
            InstallerDeps {
                host: &host,
                transport: &DownloadFailure(t_code),
                worker: None,
                control: &Lease,
                emit: &mut emit,
            },
        )
        .unwrap_err();
        assert_eq!(err.code, expected, "{t_code}");
        assert!(install::list_transactions_at(host.installer_paths().root())
            .unwrap()
            .is_empty());
        assert_eq!(
            (
                fs::read(gdir.join("original.txt")).unwrap(),
                fs::read_dir(&gdir).unwrap().count()
            ),
            (b"original".to_vec(), 1)
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn actual_root_identity_cannot_be_declared_away() {
    if unsafe { libc::geteuid() } != 0 {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let host =
        ValidatedHostContext::new(&t.path().join("state"), &[t.path().to_owned()], platform())
            .unwrap();
    assert_eq!(
        host.ensure_write_identity().unwrap_err().code,
        "installer_host_requires_non_root"
    );
    assert!(!host.state_dir().exists());
}

#[test]
fn isolated_zip_install_commits_and_is_visible_in_projection() {
    use patchhub_core::projection::{self, HostCapabilities, ProjectionInputs, ProjectionState};
    use std::{io::Write, sync::atomic::AtomicBool};

    if patchhub_core::installer::host_identity_blocker().is_some() {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Steam");
    manifest(&root, "Game");
    let roots = [root];
    let steam = patchhub_core::steam::scan(&roots);
    let game = &steam.installs[0];
    let path = game.install_path.join("data.txt");
    fs::write(&path, b"before").unwrap();

    let state = temp.path().join("state");
    let uploads = state.join("host-v3/remote-uploads");
    fs::create_dir_all(&uploads).unwrap();
    let upload_id = "a1b2c3d4-e5f6-41b2-83d4-e5f6a1b2c3d4";
    let upload = uploads.join(format!("{upload_id}.zip"));
    let mut zip = zip::ZipWriter::new(fs::File::create(&upload).unwrap());
    zip.start_file("data.txt", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"patched").unwrap();
    zip.finish().unwrap();

    let host = ValidatedHostContext::new(&state, &roots, platform()).unwrap();
    let result = install(
        InstallRequest {
            request_id: RequestId::new("local-zip").unwrap(),
            instance_id: InstanceId::new(&game.instance_id).unwrap(),
            operation: InstallOperation::Overwrite,
            target: InstallTarget::LocalArchive {
                input: LocalArchiveInput {
                    upload_id: upload_id.into(),
                    format: LocalArchiveFormat::Zip,
                },
            },
            cleanup_policy: CleanupPolicy::Disabled,
        },
        InstallerDeps {
            host: &host,
            transport: &Offline,
            worker: None,
            control: &Lease,
            emit: &mut |_| {},
        },
    )
    .unwrap();
    assert_eq!(result.state, "committed");
    assert!(result.selection_id.is_none());
    assert_eq!(fs::read(path).unwrap(), b"patched");
    assert!(upload.is_file());

    let snapshot = ProjectionState::load_ro(Some(&state), &steam, 100).unwrap();
    let projected = projection::project_instance(
        &ProjectionInputs {
            steam: &steam,
            sources: snapshot.sources.as_ref(),
            transactions: &snapshot.transactions,
            roots: &roots,
            now: 100,
            platform: platform(),
            capabilities: &HostCapabilities::default(),
            cancel: &AtomicBool::new(false),
        },
        &game.instance_id,
    )
    .unwrap();
    assert!(projected.patch_installed);
}
