//! P3 script-source update and matching integration.
use patchhub_core::sources::{
    http::{FakeFetcher, FetchResponse, RequestContext},
    matching,
    model::*,
    update, Sources,
};
use std::{
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};
const CODE: &str = r#"return {
    meta = {name = "Custom", pages = {"https://example.com/list"},
        download_hosts = {"download.example.com"}},
    collect_index = function(ctx, rule)
        local page = ctx.get(rule.pages[1]).url
        return {complete = true, entries = {{
            title = "Game", page = page, appid = 42, current_step = 1, total_steps = 1,
            details = {{title = "Game", page = page, steam_ids = {42},
                mirrors = {{url = "https://download.example.com/a.zip", format = "zip"}}}}
        }}}
    end,
}"#;

fn ctx(f: &Arc<FakeFetcher>) -> RequestContext {
    RequestContext::with_settings(Box::new(Arc::clone(f)), Duration::ZERO)
}
fn game() -> GameQuery {
    GameQuery {
        appid: 42,
        name: "Game".into(),
        localized_name: None,
        related_dlc: vec![],
        instance_id: Some("test".into()),
    }
}
#[test]
fn update_match_offline_cache_and_replacement_retirement() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s =
        Sources::open_with_rules(tmp.path(), r#"{"schema_version":2,"sources":[]}"#).unwrap();
    let imp = s.import_script_source(None, 1, CODE).unwrap();
    let list = Arc::new(FakeFetcher::new());
    list.push(FetchResponse {
        status: 200,
        final_url: imp.rule.pages[0].clone(),
        ..Default::default()
    });
    let cancel = Arc::new(AtomicBool::new(false));
    update::update_source(
        s.store(),
        &imp.rule,
        false,
        &mut ctx(&list),
        &cancel,
        |_| {},
    )
    .unwrap();
    let offline = Arc::new(FakeFetcher::new());
    let result = matching::match_games(
        s.store(),
        s.registry().rules(),
        s.registry().overrides(),
        &[game()],
        &[],
        false,
        &mut ctx(&offline),
        &cancel,
        500,
        |_| {},
        |_| {},
    )
    .unwrap();
    assert_eq!(result[0].candidates.len(), 1);
    let cached = matching::match_games(
        s.store(),
        s.registry().rules(),
        s.registry().overrides(),
        &[game()],
        &[],
        false,
        &mut ctx(&offline),
        &cancel,
        501,
        |_| {},
        |_| {},
    )
    .unwrap();
    assert_eq!(cached, result);
    assert_eq!(offline.call_count(), 0);
    s.import_script_source(Some(&imp.rule.id), 1, &CODE.replace("Game", "Other"))
        .unwrap();
    assert!(s.registry().cached_candidates(&game()).is_empty());
}
