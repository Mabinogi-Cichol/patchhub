use patchhub_core::sources::{
    http::{FakeFetcher, FetchResponse, RequestContext},
    update::update_source,
    Sources,
};
use std::{
    fs,
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};

fn response(url: &str, body: &str) -> FetchResponse {
    FetchResponse {
        status: 200,
        final_url: url.into(),
        body: body.as_bytes().to_vec(),
        ..Default::default()
    }
}

#[test]
fn bundled_readonly_and_empty_registry_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let mut sources = Sources::open(dir.path()).unwrap();
    let settings = sources.store().paths().settings();
    let before = fs::read(&settings).unwrap();
    let builtin = sources.get_script_source("patchmoe").unwrap();
    assert_eq!(
        builtin.code,
        include_str!("../resources/source-scripts/patchmoe.lua")
    );
    assert_eq!(
        sources
            .import_script_source(Some("patchmoe"), 1, &builtin.code)
            .unwrap_err()
            .to_string(),
        "source_builtin_readonly"
    );
    assert_eq!(
        sources
            .registry_mut()
            .remove_source("patchmoe")
            .unwrap_err()
            .to_string(),
        "source_builtin_readonly"
    );
    assert_eq!(fs::read(&settings).unwrap(), before);

    let sources_json: serde_json::Value =
        serde_json::from_str(include_str!("../resources/sources.json")).unwrap();
    let expected_ids: Vec<&str> = sources_json["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["id"].as_str().unwrap())
        .collect();
    assert!(!expected_ids.is_empty());

    let bundled: Vec<_> = sources
        .registry()
        .rules()
        .iter()
        .map(|r| sources.get_script_source(&r.id).unwrap())
        .collect();
    let bundled_ids: Vec<&str> = bundled.iter().map(|doc| doc.source_id.as_str()).collect();
    assert_eq!(bundled_ids, expected_ids);
    drop(sources);
    let open =
        || Sources::open_with_rules(dir.path(), r#"{"schema_version":2,"sources":[]}"#).unwrap();
    let mut empty = open();
    assert!(empty.registry().rules().is_empty());
    let mut restored = Vec::new();
    for doc in bundled {
        let imported = empty
            .import_script_source(None, doc.api_version, &doc.code)
            .unwrap();
        restored.push((doc, imported.rule.id));
    }
    drop(empty);
    let empty = open();
    assert_eq!(empty.registry().rules().len(), expected_ids.len());
    for (doc, id) in &restored {
        let actual = empty.get_script_source(id).unwrap();
        assert_eq!(actual.code, doc.code);
        let mut expected = doc.rule.clone();
        expected.id = id.clone();
        assert_eq!(actual.sha256, doc.sha256);
        expected.enabled = true;
        assert_eq!(actual.rule, expected);
    }
    let (_, id) = restored
        .iter()
        .find(|(doc, _)| doc.source_id == builtin.source_id)
        .unwrap();
    let rule = empty
        .registry()
        .rules()
        .iter()
        .find(|r| r.id == *id)
        .unwrap();
    let fake = Arc::new(FakeFetcher::new());
    fake.push(response(
        "https://www.patch.moe/?flag=1",
        r#"<form name="form_en" method="post" action="/en"><input name="lang" value="en"></form>"#,
    ));
    fake.push(response(
        "https://www.patch.moe/en",
        r#"<table><tr><td class="title">Game</td><td class="release">2025/1/21</td>
        <td class="patch"><a href="https://download.patch.moe/game.zip">Patch</a></td></tr></table>"#,
    ));
    let mut ctx = RequestContext::with_settings(Box::new(fake), Duration::ZERO);
    let result = update_source(
        empty.store(),
        rule,
        true,
        &mut ctx,
        &Arc::new(AtomicBool::new(false)),
        |_| {},
    )
    .unwrap();
    assert!(result.complete && result.status.entry_count == 1);
}
