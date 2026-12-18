use std::{collections::BTreeMap, fs, path::Path, sync::atomic::AtomicBool};

use patchhub_core::{
    catalog::Platform,
    install::TransactionSnapshot,
    projection::*,
    sources::{
        self,
        model::{
            GameMatchRecord, GameMatchStatus, SourceCandidate, SourceMatchRecord, SourceMatchStatus,
        },
        snapshot::SourceSnapshot,
    },
    steam,
};

fn fixture() -> (tempfile::TempDir, steam::ScanReport) {
    let temp = tempfile::tempdir().unwrap();
    let lib = temp.path().join("Steam");
    fs::create_dir_all(lib.join("steamapps/common/Test")).unwrap();
    fs::write(lib.join("steamapps/appmanifest_42.acf"), r#""AppState" { "appid" "42" "name" "Test" "installdir" "Test" "buildid" "100" "StateFlags" "4" }"#).unwrap();
    (temp, steam::scan(&[lib]))
}

fn candidate() -> SourceCandidate {
    let mut c: SourceCandidate = serde_json::from_value(serde_json::json!({
        "candidate_id":"candidate-000000000000000000000000", "source_id":"kagura-cn", "source_record_id":"https://kagurafan.com/patches/game",
        "game_appid":42,"parent_appid":null,"game_title":"Test","patch_title":"Test patch","variant":"base","requires_dlc":null,"excludes_dlc":null,
        "platforms":["steam"],"patch_kind":"adult_content","languages":["zh-CN"],"version_raw":"1","version_identity":"1","published_at":null,"patch_updated_at":null,
        "source_page":"https://kagurafan.com/patches/game","upstream_page":null,"mirrors":[{"url":"https://kaguraserver.com/a.zip","label":null,"format":"zip"}],
        "format_reported":"zip","format_observed":"zip","capability":"discover_only","match_basis":"appid","observed_at":"2026-01-01T00:00:00+00:00","cache_status":"cached","fingerprint":"f".repeat(64)
    })).unwrap();
    c.parser_fingerprint = sources::index::parser_fingerprint(
        &sources::builtin::default_builtins()
            .into_iter()
            .find(|e| e.rule.id == "kagura-cn")
            .unwrap()
            .rule,
    );
    c
}

fn seed(state: &Path, c: SourceCandidate) {
    let handle = sources::Sources::open(state).unwrap();
    let sid = c.source_id.clone();
    handle
        .store()
        .save_index(&sources::SourceIndex {
            parser_fingerprint: c.parser_fingerprint.clone(),
            schema_version: sources::SOURCE_INDEX_SCHEMA_VERSION,
            source_id: sid.clone(),
            revision: 1,
            complete: true,
            checked_at: 100,
            updated_at: 100,
            etag: None,
            modified: None,
            entries: vec![],
            pending: vec![],
        })
        .unwrap();
    handle
        .store()
        .save_match(&GameMatchRecord {
            schema_version: sources::GAME_MATCH_SCHEMA_VERSION,
            appid: 42,
            name: "Test".into(),
            localized_name: None,
            input_key: "key".into(),
            status: GameMatchStatus::PublisherMatch,
            sources: BTreeMap::from([(
                sid,
                SourceMatchRecord {
                    index_revision: 1,
                    status: SourceMatchStatus::Matched,
                    candidates: vec![c],
                    detail_pages: vec![],
                    checked_at: 100,
                    diagnostics: vec![],
                },
            )]),
            fallback: None,
            updated_at: 100,
        })
        .unwrap();
}

#[test]
fn projection_is_instance_scoped_readonly_and_uses_frozen_sources() {
    let (temp, steam) = fixture();
    let state = temp.path().join("state");
    seed(&state, candidate());
    let game = &steam.installs[0];
    let query = sources::GameQuery {
        appid: 42,
        name: "Test".into(),
        localized_name: None,
        related_dlc: vec![],
        instance_id: Some(game.instance_id.clone()),
    };
    let queries = std::slice::from_ref(&query);
    let now = sources::Clock::now_unix(&sources::SystemClock);
    let source = SourceSnapshot::load(&state, queries, now).unwrap().unwrap();
    let tx = TransactionSnapshot::load_ro(&state, &steam).unwrap();
    let caps = HostCapabilities::default();
    let cancel = AtomicBool::new(false);
    let input = ProjectionInputs {
        steam: &steam,
        sources: Some(&source),
        transactions: &tx,
        roots: &[],
        now,
        platform: Platform::Windows,
        capabilities: &caps,
        cancel: &cancel,
    };
    let row = project_instance(&input, &game.instance_id).unwrap();
    assert!(row.patches[0].actions.automatic.available);
    assert!(!row.patch_installed);
    assert_eq!(
        project_instance(&input, "missing").unwrap_err().code,
        "instance_not_found"
    );

    // Preview must remain read-only and reject malformed selections.
    let pv = preview(
        &input,
        PreviewRequest {
            instance_id: game.instance_id.clone(),
            target: PreviewTarget::PublisherZipSelection(
                "zip-selection-0123456789abcdef01234567-42".into(),
            ),
        },
    )
    .unwrap();
    assert!(!pv.executable);
    assert_eq!(
        preview(
            &input,
            PreviewRequest {
                instance_id: game.instance_id.clone(),
                target: PreviewTarget::PublisherZipSelection("bad".into()),
            }
        )
        .unwrap_err()
        .code,
        "invalid_selection_id"
    );
    assert!(!state.join("installer").exists());

    // Existing input is frozen; a fresh snapshot observes an unsubscribe.
    sources::Sources::open(&state)
        .unwrap()
        .registry_mut()
        .set_game_source(42, "kagura-cn", false)
        .unwrap();
    assert!(
        project_instance(&input, &game.instance_id).unwrap().patches[0]
            .actions
            .automatic
            .available
    );
    let refreshed = SourceSnapshot::load(&state, queries, now).unwrap().unwrap();
    let changed = ProjectionInputs {
        sources: Some(&refreshed),
        ..input
    };
    assert!(project_instance(&changed, &game.instance_id)
        .unwrap()
        .patches
        .is_empty());
}

#[test]
fn sevenz_produces_installable_projection_and_resolves_preview() {
    use patchhub_core::{catalog::SupportLevel, sources::model::ArtifactFormat};

    let (temp, steam) = fixture();
    let state = temp.path().join("state");
    let game = &steam.installs[0];
    let mut candidate = candidate();
    candidate.mirrors[0].url = "https://kaguraserver.com/a.7z".into();
    candidate.mirrors[0].format = "7z".into();
    candidate.format_observed = ArtifactFormat::SevenZip;
    candidate.format_reported = ArtifactFormat::SevenZip;
    seed(&state, candidate);

    let snapshot = ProjectionState::load_ro(Some(&state), &steam, 100).unwrap();
    let inputs = ProjectionInputs {
        steam: &steam,
        sources: snapshot.sources.as_ref(),
        transactions: &snapshot.transactions,
        roots: &[],
        now: 100,
        platform: Platform::Windows,
        capabilities: &HostCapabilities::default(),
        cancel: &AtomicBool::new(false),
    };
    let row = project_instance(&inputs, &game.instance_id).unwrap();
    let patch = &row.patches[0];
    assert_eq!(patch.support_level, SupportLevel::Publisher7z);
    assert!(patch.actions.automatic.available);
    let id = patch.selection_id.clone().unwrap();
    assert!(id.starts_with("7z-selection-"));
    let report = preview(
        &inputs,
        PreviewRequest {
            instance_id: game.instance_id.clone(),
            target: PreviewTarget::Publisher7zSelection(id.clone()),
        },
    )
    .unwrap();
    assert_eq!(report.selection_id, Some(id));
    assert_eq!(
        report.release_id.as_deref(),
        Some(patch.release_id.as_str())
    );
    assert!(report.blockers.is_empty());
    assert!(!report.executable);
}

#[test]
fn overlap_and_cancel_are_rejected_and_corrupt_journal_is_readonly() {
    let (temp, steam) = fixture();
    let overlapping = steam.installs[0].install_path.join("state");
    assert_eq!(
        TransactionSnapshot::load_ro(&overlapping, &steam)
            .unwrap_err()
            .to_string(),
        "state_overlaps_game"
    );

    let state = temp.path().join("state");
    let root = state.join("installer/rust-v1");
    fs::create_dir_all(&root).unwrap();
    let db = root.join("journal.sqlite");
    fs::write(&db, b"corrupt").unwrap();
    let tx = TransactionSnapshot::load_ro(&state, &steam).unwrap();
    assert!(!tx.diagnostics().is_empty());
    assert_eq!(fs::read(db).unwrap(), b"corrupt");
    assert!(!root.join("journal.lock").exists());

    let error = scan(ProjectionInputs {
        steam: &steam,
        sources: None,
        transactions: &tx,
        roots: &[],
        now: 1500,
        platform: Platform::Windows,
        capabilities: &HostCapabilities::default(),
        cancel: &AtomicBool::new(true),
    })
    .unwrap_err();
    assert_eq!(error.code, "cancelled");
}
