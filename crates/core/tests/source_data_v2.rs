use std::fs;

use patchhub_core::installer;
use patchhub_core::sources::{
    builtin::default_builtins,
    index::{content_revision, parser_fingerprint},
    model::*,
    snapshot::SourceSnapshot,
    store::{detail_key, SourceStore},
    Sources, SOURCE_DETAIL_SCHEMA_VERSION, SOURCE_INDEX_SCHEMA_VERSION,
};
use serde_json::json;

fn patchmoe_fp() -> Option<String> {
    parser_fingerprint(
        &default_builtins()
            .into_iter()
            .find(|e| e.rule.id == "patchmoe")
            .unwrap()
            .rule,
    )
}

fn idx_entry(title: &str, url: &str) -> SourceIndexEntry {
    SourceIndexEntry {
        title: title.into(),
        aliases: vec![],
        page: "https://www.patch.moe/".into(),
        appid: None,
        current_step: 1,
        total_steps: 1,
        step_data: None,
        details: vec![SourceDetail {
            title: title.into(),
            page: "https://www.patch.moe/".into(),
            mirrors: vec![Mirror {
                url: url.into(),
                label: None,
                format: "zip".into(),
            }],
            languages: vec!["en".into()],
            reported_format: Some("zip".into()),
            ..SourceDetail::default()
        }],
    }
}

#[test]
fn published_index_round_trips_and_resolves_installer_selection() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path();
    let store = SourceStore::open(state).unwrap();
    let legacy_dir = store.paths().root().join("cache");
    fs::create_dir_all(&legacy_dir).unwrap();
    fs::write(legacy_dir.join("patchmoe.json"), br#"{"legacy":true}"#).unwrap();
    assert!(store.load_index("patchmoe").unwrap().is_none());

    let index = SourceIndex {
        parser_fingerprint: patchmoe_fp(),
        schema_version: SOURCE_INDEX_SCHEMA_VERSION,
        source_id: "patchmoe".into(),
        revision: 9,
        complete: true,
        checked_at: 500,
        updated_at: 500,
        etag: None,
        modified: None,
        entries: vec![idx_entry("Game 42", "https://download.patch.moe/42.zip")],
        pending: vec![],
    };
    store.save_index(&index).unwrap();
    assert_eq!(store.load_index("patchmoe").unwrap().as_ref(), Some(&index));
    assert_eq!(
        content_revision(9, Some(&index), &index.entries, true, &[]),
        9
    );
    assert_eq!(content_revision(9, Some(&index), &[], true, &[]), 10);
    let sources = Sources::open(state).unwrap();
    let g = GameQuery {
        appid: 42,
        name: "Game 42".into(),
        localized_name: None,
        related_dlc: vec![],
        instance_id: None,
    };
    let cands = sources.registry().index_candidates(&g);
    assert_eq!(cands.len(), 1);
    let sel = installer::zip_selection_id(&cands[0]).unwrap();
    assert_eq!(
        installer::resolve_zip(sources.registry(), &g, &sel)
            .unwrap()
            .download_url,
        "https://download.patch.moe/42.zip"
    );
}

#[test]
fn incompatible_schema_and_unsafe_detail_destination_are_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(tmp.path()).unwrap();
    let page = "https://www.patch.moe/";
    let detail = DetailRecord {
        schema_version: SOURCE_DETAIL_SCHEMA_VERSION,
        source_id: "patchmoe".into(),
        page: page.into(),
        index_revision: 3,
        checked_at: 11,
        current_step: 1,
        total_steps: 1,
        step_data: None,
        details: vec![],
        diagnostics: vec![],
    };
    store.save_detail(&detail).unwrap();
    assert_eq!(
        store
            .load_detail("patchmoe", "https://www.patch.moe/#top")
            .unwrap(),
        Some(detail.clone())
    );

    let blocked = "https://www.patch.moe/blocked/";
    fs::create_dir_all(store.paths().detail("patchmoe", &detail_key(blocked))).unwrap();
    let error = store
        .save_detail(&DetailRecord {
            page: blocked.into(),
            ..detail
        })
        .unwrap_err();
    assert_eq!(error.to_string(), "linked_source_state");

    let path = store.paths().schema();
    let future = serde_json::to_vec(&json!({"schema_version": 999})).unwrap();
    fs::write(&path, &future).unwrap();
    let error = SourceSnapshot::load(tmp.path(), &[], 0).err().unwrap();
    assert_eq!(error.to_string(), "invalid_source_schema");
    assert_eq!(fs::read(path).unwrap(), future);
}
