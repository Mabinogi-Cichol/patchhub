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

    drop(sources);
    let mut empty =
        Sources::open_with_rules(dir.path(), r#"{"schema_version":2,"sources":[]}"#).unwrap();
    let imported = empty
        .import_script_source(
            None,
            1,
            include_str!("../resources/source-scripts/patchmoe.lua"),
        )
        .unwrap();
    drop(empty);
    let empty =
        Sources::open_with_rules(dir.path(), r#"{"schema_version":2,"sources":[]}"#).unwrap();
    assert_eq!(empty.registry().rules().len(), 1);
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
        &imported.rule,
        true,
        &mut ctx,
        &Arc::new(AtomicBool::new(false)),
        |_| {},
    )
    .unwrap();
    assert!(result.complete && result.status.entry_count == 1);
}
