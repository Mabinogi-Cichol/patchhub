//! P4 per-game script fallback discovery and cache behavior.
use patchhub_core::sources::{
    self,
    http::{FakeFetcher, FetchResponse, RequestContext},
    matching,
    model::*,
    Sources,
};
use serde_json::json;
use std::{
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};
const SCRIPT: &str = r#"return {
    meta = {name = "Fallback", pages = {"https://fallback.example.com/query"}},
    discover = function(ctx, rule, query)
        assert(query.appid == 42)
        return ctx.json_decode(ctx.get(rule.pages[1]).text)
    end,
}"#;

fn context(fake: &Arc<FakeFetcher>) -> RequestContext {
    RequestContext::with_settings(Box::new(Arc::clone(fake)), Duration::ZERO)
}

fn game() -> GameQuery {
    GameQuery {
        appid: 42,
        name: "Game".into(),
        localized_name: None,
        related_dlc: vec![],
        instance_id: None,
    }
}
#[test]
fn fallback_discovery_error_diagnostic_and_offline_cache() {
    let t = tempfile::tempdir().unwrap();
    let mut config: serde_json::Value = serde_json::from_str(sources::DEFAULT_RULES_JSON).unwrap();
    config["sources"]
        .as_array_mut()
        .unwrap()
        .retain(|rule| rule["id"] == "kagura-cn");
    let mut s = Sources::open_with_rules(t.path(), &config.to_string()).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let id = s.import_script_source(None, 1, SCRIPT).unwrap().rule.id;
    let data = json!({
        "details": [{
            "title": "Game",
            "page": "https://fallback.example.com/game",
            "steam_ids": [42],
            "mirrors": [{"url": "https://download.example.com/a.zip", "format": "zip"}]
        }],
        "complete": true
    });
    let net = Arc::new(FakeFetcher::new());
    net.push(FetchResponse {
        status: 200,
        body: serde_json::to_vec(&data).unwrap(),
        final_url: "https://fallback.example.com/query".into(),
        ..Default::default()
    });
    let r = matching::match_games(
        s.store(),
        s.registry().rules(),
        s.registry().overrides(),
        &[game()],
        &[],
        false,
        &mut context(&net),
        &cancel,
        500,
        |_| {},
        |_| {},
    )
    .unwrap();
    assert_eq!(r[0].status, GameMatchStatus::FallbackMatch);
    assert_eq!(net.call_count(), 1);
    let empty = Arc::new(FakeFetcher::new());
    let cached = matching::match_games(
        s.store(),
        s.registry().rules(),
        s.registry().overrides(),
        &[game()],
        &[],
        false,
        &mut context(&empty),
        &cancel,
        501,
        |_| {},
        |_| {},
    )
    .unwrap();
    assert_eq!(cached, r);
    assert_eq!(empty.call_count(), 0);
    let broken = r#"return {
        meta = {name = "Fallback", pages = {"https://fallback.example.com/query"}},
        discover = function() error("broken") end,
    }"#;
    s.import_script_source(Some(&id), 1, broken).unwrap();
    let failed = matching::match_games(
        s.store(),
        s.registry().rules(),
        s.registry().overrides(),
        &[game()],
        &[],
        false,
        &mut context(&empty),
        &cancel,
        502,
        |_| {},
        |_| {},
    )
    .unwrap();
    assert!(failed[0]
        .diagnostics
        .iter()
        .any(|d| d.code == "script_source_runtime_error"));
    assert_eq!(empty.call_count(), 0);
}
