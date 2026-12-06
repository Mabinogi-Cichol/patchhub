//! Current source data persistence, schema rejection, and pure revision/input/schedule helpers.

use patchhub_core::installer;
use patchhub_core::sources::{
    index::content_revision,
    model::*,
    r#match::{derive_game_status, input_key},
    schedule::{interval_hours, is_due, next_due_at},
    snapshot::SourceSnapshot,
    store::{detail_key, SourceStore},
    Sources, GAME_MATCH_SCHEMA_VERSION, SOURCE_DETAIL_SCHEMA_VERSION, SOURCE_INDEX_SCHEMA_VERSION,
    SOURCE_SETTINGS_SCHEMA_VERSION, STORE_SCHEMA_VERSION,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

// ---- fixtures ------------------------------------------------------------

fn write_json(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn current_patchmoe_fingerprint() -> Option<String> {
    let rule = patchhub_core::sources::builtin::default_builtins()
        .into_iter()
        .find(|entry| entry.rule.id == "patchmoe")
        .unwrap()
        .rule;
    patchhub_core::sources::index::parser_fingerprint(&rule)
}

fn index_entry(title: &str, page: &str, url: &str) -> SourceIndexEntry {
    SourceIndexEntry {
        title: title.to_string(),
        aliases: Vec::new(),
        page: page.to_string(),
        appid: None,
        current_step: 1,
        total_steps: 1,
        step_data: None,
        details: vec![SourceDetail {
            title: title.to_string(),
            page: page.to_string(),
            mirrors: vec![Mirror {
                url: url.to_string(),
                label: None,
                format: "zip".to_string(),
            }],
            languages: vec!["en".to_string()],
            reported_format: Some("zip".to_string()),
            ..SourceDetail::default()
        }],
    }
}

/// Minimal, structurally valid `SourceCandidate` JSON (the P1 code preserves
/// candidates verbatim and never re-derives them).
fn candidate_json(
    serial: u64,
    appid: u32,
    title: &str,
    source_id: &str,
    page: &str,
    basis: &str,
) -> Value {
    json!({
        "candidate_id": format!("candidate-{serial:024x}"),
        "source_id": source_id,
        "source_record_id": page,
        "game_appid": appid,
        "parent_appid": null,
        "game_title": title,
        "patch_title": format!("{title} Patch"),
        "variant": "base",
        "requires_dlc": null,
        "excludes_dlc": null,
        "patch_kind": "adult_content",
        "version_raw": null,
        "version_identity": "1.0",
        "published_at": null,
        "patch_updated_at": null,
        "source_page": page,
        "upstream_page": null,
        "format_reported": "zip",
        "format_observed": "zip",
        "capability": "discover_only",
        "match_basis": basis,
        "observed_at": "2024-01-02T00:00:00Z",
        "cache_status": "cached",
        "fingerprint": format!("fingerprint-{serial}"),
    })
}

fn candidate(
    serial: u64,
    appid: u32,
    title: &str,
    source_id: &str,
    page: &str,
    basis: &str,
) -> SourceCandidate {
    serde_json::from_value(candidate_json(serial, appid, title, source_id, page, basis)).unwrap()
}

fn source_match(index_revision: u64, status: SourceMatchStatus) -> SourceMatchRecord {
    SourceMatchRecord {
        index_revision,
        status,
        candidates: Vec::new(),
        detail_pages: Vec::new(),
        checked_at: 1,
        diagnostics: Vec::new(),
    }
}

fn fallback_match(status: FallbackMatchStatus) -> FallbackMatchRecord {
    FallbackMatchRecord {
        sources_fingerprint: None,
        query_key: "q".to_string(),
        status,
        candidates: Vec::new(),
        checked_at: 1,
        diagnostics: Vec::new(),
    }
}

fn game(
    sources: &[(&str, SourceMatchStatus)],
    fallback: Option<FallbackMatchStatus>,
) -> GameMatchRecord {
    GameMatchRecord {
        schema_version: GAME_MATCH_SCHEMA_VERSION,
        appid: 42,
        name: "Game".to_string(),
        localized_name: None,
        input_key: "key".to_string(),
        status: GameMatchStatus::Pending,
        sources: sources
            .iter()
            .map(|(id, status)| (id.to_string(), source_match(1, *status)))
            .collect(),
        fallback: fallback.map(fallback_match),
        updated_at: 1,
    }
}

fn collect_files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(directory) = stack.pop() {
        for entry in fs::read_dir(&directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                files.insert(path.clone(), fs::read(path).unwrap());
            }
        }
    }
    files
}

fn has_temp_leftovers(root: &Path) -> bool {
    collect_files(root).keys().any(|path| {
        path.extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension == "tmp")
    })
}

// ---- 1. record round trips, atomic writes, failure isolation -------------

#[test]
fn schema2_records_round_trip_and_failed_writes_keep_the_last_snapshot() {
    let temp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(temp.path()).unwrap();
    assert_eq!(STORE_SCHEMA_VERSION, 2);

    let index = SourceIndex {
        parser_fingerprint: None,
        schema_version: SOURCE_INDEX_SCHEMA_VERSION,
        source_id: "patchmoe".to_string(),
        revision: 3,
        complete: true,
        checked_at: 10,
        updated_at: 9,
        etag: Some("etag-1".to_string()),
        modified: None,
        entries: vec![
            index_entry(
                "A",
                "https://www.patch.moe/",
                "https://download.patch.moe/a.zip",
            ),
            index_entry(
                "B",
                "https://www.patch.moe/",
                "https://download.patch.moe/b.zip",
            ),
        ],
        pending: Vec::new(),
    };
    store.save_index(&index).unwrap();
    assert_eq!(store.load_index("patchmoe").unwrap(), Some(index.clone()));
    assert!(store.paths().index("patchmoe").is_file());
    assert_eq!(
        read_json(&store.paths().index("patchmoe"))["schema_version"],
        json!(SOURCE_INDEX_SCHEMA_VERSION)
    );

    let detail = DetailRecord {
        schema_version: SOURCE_DETAIL_SCHEMA_VERSION,
        source_id: "patchmoe".to_string(),
        page: "https://www.patch.moe/".to_string(),
        index_revision: 3,
        checked_at: 11,
        current_step: 1,
        total_steps: 1,
        step_data: None,
        details: vec![SourceDetail {
            title: "Game".to_string(),
            page: "https://www.patch.moe/".to_string(),
            ..SourceDetail::default()
        }],
        diagnostics: Vec::new(),
    };
    store.save_detail(&detail).unwrap();
    // The key keeps the page query chosen by the script and drops the fragment.
    assert_eq!(
        store
            .load_detail("patchmoe", "https://www.patch.moe/#top")
            .unwrap(),
        Some(detail.clone())
    );
    assert_eq!(
        store
            .load_detail("patchmoe", "https://www.patch.moe/?p=150")
            .unwrap(),
        None
    );
    assert!(store
        .paths()
        .detail("patchmoe", &detail_key(&detail.page))
        .is_file());

    let record = GameMatchRecord {
        schema_version: GAME_MATCH_SCHEMA_VERSION,
        appid: 42,
        name: "Game".to_string(),
        localized_name: Some("游戏".to_string()),
        input_key: "digest".to_string(),
        status: GameMatchStatus::PublisherMatch,
        sources: BTreeMap::from([(
            "patchmoe".to_string(),
            SourceMatchRecord {
                index_revision: 3,
                status: SourceMatchStatus::Matched,
                candidates: vec![candidate(
                    1,
                    42,
                    "Game",
                    "patchmoe",
                    "https://www.patch.moe/",
                    "appid",
                )],
                detail_pages: vec!["https://www.patch.moe/".to_string()],
                checked_at: 11,
                diagnostics: Vec::new(),
            },
        )]),
        fallback: None,
        updated_at: 11,
    };
    store.save_match(&record).unwrap();
    assert_eq!(store.load_match(42).unwrap(), Some(record.clone()));
    assert!(store.paths().matches(42).is_file());
    assert!(!has_temp_leftovers(store.paths().root()));

    // A failed write must not disturb an already published snapshot.
    let index_before = fs::read(store.paths().index("patchmoe")).unwrap();
    fs::create_dir_all(store.paths().index("blocked")).unwrap();
    let blocked = SourceIndex {
        source_id: "blocked".to_string(),
        ..index.clone()
    };
    assert_eq!(
        store.save_index(&blocked).unwrap_err().to_string(),
        "linked_source_state"
    );
    assert_eq!(
        fs::read(store.paths().index("patchmoe")).unwrap(),
        index_before
    );

    let detail_before = fs::read(
        store
            .paths()
            .detail("patchmoe", &detail_key("https://www.patch.moe/")),
    )
    .unwrap();
    let blocked_page = "https://www.patch.moe/blocked/";
    fs::create_dir_all(store.paths().detail("patchmoe", &detail_key(blocked_page))).unwrap();
    let blocked_detail = DetailRecord {
        page: blocked_page.to_string(),
        ..detail.clone()
    };
    assert_eq!(
        store.save_detail(&blocked_detail).unwrap_err().to_string(),
        "linked_source_state"
    );
    assert_eq!(
        fs::read(
            store
                .paths()
                .detail("patchmoe", &detail_key("https://www.patch.moe/"))
        )
        .unwrap(),
        detail_before
    );
    assert_eq!(
        store
            .load_detail("patchmoe", "https://www.patch.moe/")
            .unwrap(),
        Some(detail)
    );
    assert!(!has_temp_leftovers(store.paths().root()));
}

// ---- non-current state is rejected without changing user data -------------

#[test]
fn non_current_store_and_settings_schemas_are_rejected_without_rewriting_data() {
    for (marker, settings_version) in [
        (1, SOURCE_SETTINGS_SCHEMA_VERSION),
        (3, SOURCE_SETTINGS_SCHEMA_VERSION),
        (STORE_SCHEMA_VERSION, 1),
        (STORE_SCHEMA_VERSION, 3),
        (STORE_SCHEMA_VERSION, SOURCE_SETTINGS_SCHEMA_VERSION + 1),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let store = SourceStore::open(temp.path()).unwrap();
        let root = store.paths().root().to_owned();
        let mut settings = read_json(&store.paths().settings());
        settings["schema_version"] = json!(settings_version);
        write_json(&store.paths().settings(), &settings);
        write_json(&store.paths().schema(), &json!({"schema_version": marker}));
        drop(store);
        let before = collect_files(&root);
        let error = SourceStore::open(temp.path()).err().unwrap();
        assert_eq!(error.to_string(), "invalid_source_schema");
        assert_eq!(collect_files(&root), before);
        let error = SourceSnapshot::load(temp.path(), &[], 0).err().unwrap();
        assert_eq!(error.to_string(), "invalid_source_schema");
        assert_eq!(collect_files(&root), before);
    }
}

// ---- 4. content revision -------------------------------------------------

#[test]
fn content_revision_ignores_timestamps_but_tracks_real_changes() {
    let previous = SourceIndex {
        parser_fingerprint: None,
        schema_version: SOURCE_INDEX_SCHEMA_VERSION,
        source_id: "patchmoe".to_string(),
        revision: 4,
        complete: true,
        checked_at: 100,
        updated_at: 100,
        etag: Some("etag".to_string()),
        modified: None,
        entries: vec![index_entry(
            "A",
            "https://www.patch.moe/",
            "https://download.patch.moe/a.zip",
        )],
        pending: Vec::new(),
    };
    // A newer check with identical content must not bump the revision.
    let mut recheck = previous.clone();
    recheck.checked_at = 500;
    recheck.updated_at = 500;
    recheck.etag = Some("etag-2".to_string());
    assert_eq!(
        content_revision(4, Some(&recheck), &previous.entries, true, &[]),
        4
    );
    // Real content changes bump exactly once.
    let mut entries = previous.entries.clone();
    entries.push(index_entry(
        "B",
        "https://www.patch.moe/",
        "https://download.patch.moe/b.zip",
    ));
    assert_eq!(content_revision(4, Some(&previous), &entries, true, &[]), 5);
    assert_eq!(
        content_revision(4, Some(&previous), &previous.entries, false, &[]),
        5
    );
    assert_eq!(
        content_revision(
            4,
            Some(&previous),
            &previous.entries,
            true,
            &["https://www.patch.moe/page/2/".to_string()]
        ),
        5
    );
    // A brand-new index starts at revision 1.
    assert_eq!(content_revision(0, None, &previous.entries, true, &[]), 1);
}

// ---- 5. input key --------------------------------------------------------

#[test]
fn input_key_changes_only_with_matching_inputs() {
    let subscriptions = BTreeMap::from([("patchmoe".to_string(), true)]);
    let base = input_key("Game", Some("游戏"), &[], &subscriptions);
    assert_eq!(base, input_key("Game", Some("游戏"), &[], &subscriptions));
    assert_ne!(base, input_key("Game 2", Some("游戏"), &[], &subscriptions));
    assert_ne!(base, input_key("Game", None, &[], &subscriptions));
    assert_ne!(base, input_key("Game", Some("Game"), &[], &subscriptions));
    // Name hints participate in the digest.
    assert_ne!(
        base,
        input_key("Game", Some("游戏"), &["Alias".to_string()], &subscriptions)
    );
    assert_ne!(
        base,
        input_key(
            "Game",
            Some("游戏"),
            &[],
            &BTreeMap::from([("patchmoe".to_string(), false)])
        )
    );
    // Map insertion order is irrelevant; the encoded key is deterministic.
    let mut other = BTreeMap::new();
    other.insert("hgamer".to_string(), false);
    other.insert("patchmoe".to_string(), true);
    assert_eq!(
        input_key("Game", Some("游戏"), &[], &other),
        input_key(
            "Game",
            Some("游戏"),
            &[],
            &BTreeMap::from([
                ("hgamer".to_string(), false),
                ("patchmoe".to_string(), true),
            ])
        )
    );
    assert_ne!(base, input_key("Game", Some("游戏"), &[], &other));
}

// ---- 6. schedule ---------------------------------------------------------

#[test]
fn schedule_boundaries_match_the_p1_contract() {
    assert_eq!(next_due_at(0, 1_000), None, "0 hours disables updates");
    assert_eq!(next_due_at(24, 0), None, "no attempt means nothing is due");
    assert_eq!(next_due_at(6, 1_000), Some(1_000 + 6 * 3_600));
    assert_eq!(next_due_at(u64::MAX, u64::MAX), Some(u64::MAX));
    assert!(!is_due(1_000, None));
    assert!(!is_due(1_000 - 1, Some(1_000)));
    assert!(is_due(1_000, Some(1_000)));
    assert!(is_due(1_001, Some(1_000)));

    let settings = SettingsFile {
        script_sources: BTreeMap::new(),
        schema_version: STORE_SCHEMA_VERSION,
        revision: 1,
        enabled: BTreeMap::new(),
        added: Vec::new(),
        games: BTreeMap::new(),
        intervals: BTreeMap::from([("patchmoe".to_string(), 12)]),
        names: BTreeMap::new(),
    };
    assert_eq!(interval_hours(&settings, "patchmoe"), 12);
    assert_eq!(interval_hours(&settings, "kagura-cn"), 0);
}

// ---- 7. top-level status derivation (design §3.2) ------------------------

#[test]
fn game_status_derivation_uses_the_fallback_result_after_publishers() {
    assert_eq!(
        derive_game_status(&game(
            &[("patchmoe", SourceMatchStatus::Matched)],
            Some(FallbackMatchStatus::Matched)
        )),
        GameMatchStatus::PublisherMatch
    );
    assert_eq!(
        derive_game_status(&game(
            &[("kagura-cn", SourceMatchStatus::NoCandidate)],
            Some(FallbackMatchStatus::Matched)
        )),
        GameMatchStatus::FallbackMatch
    );
    assert_eq!(
        derive_game_status(&game(
            &[("kagura-cn", SourceMatchStatus::NoCandidate)],
            Some(FallbackMatchStatus::NoMatch)
        )),
        GameMatchStatus::NoMatch
    );
    assert_eq!(
        derive_game_status(&game(
            &[("patchmoe", SourceMatchStatus::NoIndex)],
            Some(FallbackMatchStatus::Matched)
        )),
        GameMatchStatus::FallbackMatch
    );
    assert_eq!(
        derive_game_status(&game(
            &[("kagura-cn", SourceMatchStatus::NoCandidate)],
            None
        )),
        GameMatchStatus::Incomplete
    );
    assert_eq!(
        derive_game_status(&game(
            &[("kagura-cn", SourceMatchStatus::DetailFailed)],
            Some(FallbackMatchStatus::Failed)
        )),
        GameMatchStatus::NoMatch
    );
    assert_eq!(
        derive_game_status(&game(&[], Some(FallbackMatchStatus::Disabled))),
        GameMatchStatus::NoMatch
    );
    assert_eq!(
        derive_game_status(&game(&[], None)),
        GameMatchStatus::Pending
    );
}

// ---- 8. detail keys are stable and shared per canonical page -------------

#[test]
fn detail_keys_are_stable_per_canonical_page_and_shared() {
    let temp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(temp.path()).unwrap();
    let page = "https://kagurafan.com/p/42/";
    let key = detail_key(page);
    assert_eq!(key.len(), 32);
    assert!(key
        .chars()
        .all(|character| character.is_ascii_digit() || ('a'..='f').contains(&character)));
    assert_eq!(key, detail_key(page), "same canonical page -> same key");
    assert_ne!(key, detail_key("https://kagurafan.com/p/43/"));

    let detail = DetailRecord {
        schema_version: SOURCE_DETAIL_SCHEMA_VERSION,
        source_id: "kagura-cn".to_string(),
        page: page.to_string(),
        index_revision: 1,
        checked_at: 10,
        current_step: 2,
        total_steps: 2,
        step_data: None,
        details: vec![SourceDetail {
            title: "Game".to_string(),
            page: page.to_string(),
            ..SourceDetail::default()
        }],
        diagnostics: Vec::new(),
    };
    store.save_detail(&detail).unwrap();
    // A second game referencing the same canonical URL reuses the single file.
    assert_eq!(store.load_detail("kagura-cn", page).unwrap(), Some(detail));
    let files: Vec<_> = fs::read_dir(store.paths().details("kagura-cn"))
        .unwrap()
        .collect();
    assert_eq!(files.len(), 1);
    assert_eq!(
        files[0].as_ref().unwrap().path(),
        store.paths().detail("kagura-cn", &key)
    );
}

// ---- 9. P5: legacy files migrate once and never feed the new read model ---

#[test]
fn legacy_files_are_ignored_and_current_snapshots_win() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let store = SourceStore::open(&state).unwrap();
    let root = store.paths().root().to_owned();
    write_json(&root.join("cache/patchmoe.json"), &json!({"legacy": true}));
    write_json(
        &root.join("discovery/kagura-cn/42.json"),
        &json!({"legacy": true}),
    );
    assert!(store.load_index("patchmoe").unwrap().is_none());
    assert!(store.load_match(42).unwrap().is_none());

    let fresh = SourceIndex {
        parser_fingerprint: current_patchmoe_fingerprint(),
        schema_version: SOURCE_INDEX_SCHEMA_VERSION,
        source_id: "patchmoe".to_string(),
        revision: 9,
        complete: true,
        checked_at: 500,
        updated_at: 500,
        etag: Some("fresh-etag".to_string()),
        modified: None,
        entries: vec![index_entry(
            "Fresh",
            "https://www.patch.moe/",
            "https://download.patch.moe/fresh.zip",
        )],
        pending: Vec::new(),
    };
    store.save_index(&fresh).unwrap();
    let mut matched_candidate = candidate(
        7,
        42,
        "Game 42",
        "patchmoe",
        "https://www.patch.moe/",
        "appid",
    );
    matched_candidate.parser_fingerprint = current_patchmoe_fingerprint();
    matched_candidate.mirrors = vec![Mirror {
        url: "https://download.patch.moe/fresh.zip".to_string(),
        label: None,
        format: "zip".to_string(),
    }];
    let record = GameMatchRecord {
        schema_version: GAME_MATCH_SCHEMA_VERSION,
        appid: 42,
        name: "Game 42".to_string(),
        localized_name: None,
        input_key: "key".to_string(),
        status: GameMatchStatus::PublisherMatch,
        sources: BTreeMap::from([(
            "patchmoe".to_string(),
            SourceMatchRecord {
                index_revision: 9,
                status: SourceMatchStatus::Matched,
                candidates: vec![matched_candidate],
                detail_pages: Vec::new(),
                checked_at: 500,
                diagnostics: Vec::new(),
            },
        )]),
        fallback: None,
        updated_at: 500,
    };
    store.save_match(&record).unwrap();
    drop(store);

    // Legacy files stay on disk but are no longer read.
    assert!(root.join("cache/patchmoe.json").is_file());
    assert!(root.join("discovery/kagura-cn/42.json").is_file());

    let reopened = SourceStore::open(&state).unwrap();
    assert_eq!(
        reopened.load_index("patchmoe").unwrap(),
        Some(fresh.clone())
    );
    assert_eq!(reopened.load_match(42).unwrap(), Some(record.clone()));
    drop(reopened);

    // A read model opened from the same directory sees the new snapshot. The
    // v1 fixture disables patchmoe, so re-enable it before reading matches.
    let mut sources = Sources::open(&state).unwrap();
    sources
        .registry_mut()
        .set_enabled("patchmoe", true)
        .unwrap();
    sources
        .registry_mut()
        .set_game_source(42, "patchmoe", true)
        .unwrap();
    assert_eq!(
        sources
            .store()
            .load_index("patchmoe")
            .unwrap()
            .unwrap()
            .revision,
        9
    );
    let game = GameQuery {
        appid: 42,
        name: "Game 42".to_string(),
        localized_name: None,
        related_dlc: Vec::new(),
        instance_id: None,
    };
    let matches = sources.registry().matches(&game, false);
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].release_id, "patchmoe-42");
    assert_eq!(matches[0].url, "https://download.patch.moe/fresh.zip");
}

#[test]
fn installer_resolve_works_from_a_published_index_before_any_match_task() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let store = SourceStore::open(&state).unwrap();
    store
        .save_index(&SourceIndex {
            parser_fingerprint: current_patchmoe_fingerprint(),
            schema_version: SOURCE_INDEX_SCHEMA_VERSION,
            source_id: "patchmoe".to_string(),
            revision: 1,
            complete: true,
            checked_at: 100,
            updated_at: 100,
            etag: None,
            modified: None,
            entries: vec![index_entry(
                "Game 42",
                "https://www.patch.moe/",
                "https://download.patch.moe/42.zip",
            )],
            pending: Vec::new(),
        })
        .unwrap();
    drop(store);

    let sources = Sources::open(&state).unwrap();
    let game = GameQuery {
        appid: 42,
        name: "Game 42".to_string(),
        localized_name: None,
        related_dlc: Vec::new(),
        instance_id: None,
    };
    // No `matches/<appid>.json` exists yet: the entry-index fallback keeps
    // installer resolution available right after a source update.
    let candidates = sources.registry().index_candidates(&game);
    assert_eq!(candidates.len(), 1);
    let selection = installer::zip_selection_id(&candidates[0]).unwrap();
    let resolved = installer::resolve_zip(sources.registry(), &game, &selection).unwrap();
    assert_eq!(resolved.download_url, "https://download.patch.moe/42.zip");
    let matches = sources.registry().matches(&game, false);
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].release_id, "patchmoe-42");
}

#[test]
fn schema_version_1_index_and_detail_caches_are_treated_as_stale_without_error() {
    let temp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(temp.path()).unwrap();

    fs::create_dir_all(store.paths().index("patchmoe").parent().unwrap()).unwrap();
    fs::write(
        store.paths().index("patchmoe"),
        serde_json::to_vec(&json!({
            "schema_version": 1,
            "source_id": "patchmoe",
            "revision": 3,
            "complete": true,
            "checked_at": 100,
            "updated_at": 100,
            "entries": [{
                "title": "Legacy Game",
                "page": "https://www.patch.moe/",
                "kind": "entry",
                "url": "https://download.patch.moe/legacy.zip"
            }]
        }))
        .unwrap(),
    )
    .unwrap();
    fs::create_dir_all(store.paths().index_progress("kagura-cn").parent().unwrap()).unwrap();
    fs::write(
        store.paths().index_progress("kagura-cn"),
        serde_json::to_vec(&json!({
            "schema_version": 1,
            "source_id": "kagura-cn",
            "checked_at": 100,
            "records": [],
            "pending": []
        }))
        .unwrap(),
    )
    .unwrap();
    let detail_path = store
        .paths()
        .detail("kagura-cn", &detail_key("https://kagurafan.com/p/1/"));
    fs::create_dir_all(detail_path.parent().unwrap()).unwrap();
    fs::write(
        &detail_path,
        serde_json::to_vec(&json!({
            "schema_version": 1,
            "source_id": "kagura-cn",
            "page": "https://kagurafan.com/p/1/",
            "index_revision": 1,
            "checked_at": 100,
            "complete": true,
            "fact": {
                "title": "Legacy",
                "page": "https://kagurafan.com/p/1/",
                "kind": "article"
            }
        }))
        .unwrap(),
    )
    .unwrap();

    assert_eq!(store.load_index("patchmoe").unwrap(), None);
    assert_eq!(store.load_index_progress("kagura-cn").unwrap(), None);
    assert_eq!(
        store
            .load_detail("kagura-cn", "https://kagurafan.com/p/1/")
            .unwrap(),
        None
    );

    // Future schema versions still error explicitly rather than silently dropping data.
    fs::write(
        store.paths().index("patchmoe"),
        serde_json::to_vec(&json!({
            "schema_version": SOURCE_INDEX_SCHEMA_VERSION + 1,
            "source_id": "patchmoe"
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        store.load_index("patchmoe").unwrap_err().to_string(),
        "invalid_source_index"
    );
}
