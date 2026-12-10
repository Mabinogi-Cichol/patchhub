use patchhub_core::sources::{
    self,
    adapters::{source_adapter, DiscoverPrevious},
    http::{FakeFetcher, FetchResponse, RequestContext},
    model::*,
};
use std::{
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};

fn response(body: &str, url: &str) -> FetchResponse {
    FetchResponse {
        status: 200,
        body: body.as_bytes().to_vec(),
        final_url: url.into(),
        ..Default::default()
    }
}
fn context(fake: &Arc<FakeFetcher>) -> RequestContext {
    RequestContext::with_settings(Box::new(fake.clone()), Duration::ZERO)
}
fn rule(id: &str) -> SourceRule {
    sources::builtin::default_builtins()
        .into_iter()
        .find(|entry| entry.rule.id == id)
        .unwrap()
        .rule
}

#[test]
fn patchmoe_language_pair_and_error_code() {
    let r = rule("patchmoe");
    let fake = Arc::new(FakeFetcher::new());
    fake.push(response(r#"<form name="form_zh_cn" method="post" action="/zh"><input name="lang" value="zh-CN"></form><form name="form_en" method="post" action="/en"><input name="lang" value="en"></form>"#, "https://www.patch.moe/"));
    for (url, title) in [
        ("https://www.patch.moe/zh", "Game"),
        ("https://www.patch.moe/en", "Game English"),
    ] {
        fake.push(response(&format!(r#"<table><tr><td class="title">{title}</td><td class="release">2025/1/21</td><td class="patch"><a href="https://download.patch.moe/game.zip">Patch</a></td></tr></table>"#), url));
    }
    let out = source_adapter(&r, None)
        .unwrap()
        .collect_index(
            &r,
            None,
            &mut context(&fake),
            &Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
    assert_eq!(out.entries.len(), 1);
    assert_eq!(out.entries[0].aliases, ["Game English"]);
    let bad = Arc::new(FakeFetcher::new());
    bad.push(response("<body>no forms</body>", "https://www.patch.moe/"));
    assert!(source_adapter(&r, None)
        .unwrap()
        .collect_index(
            &r,
            None,
            &mut context(&bad),
            &Arc::new(AtomicBool::new(false))
        )
        .unwrap_err()
        .to_string()
        .contains("patchmoe_language_forms_missing"));
}

#[test]
fn hgamer_search_to_patch_and_structure_error() {
    let r = rule("hgamer");
    let q = QueryContext {
        appid: 42,
        name: "Game".into(),
        localized_name: None,
        related_dlc: vec![],
        name_hints: vec![],
        legacy_match: false,
        force: false,
        source_context: vec![],
        parser_version: 2,
        query_version: 1,
        settings_revision: 1,
        generation: None,
    };
    let fake = Arc::new(FakeFetcher::new());
    fake.push(response(r#"<div class="summary"><h1>Search</h1><p>找到 1 笔 results for Game</p></div><section><h2>游戏</h2><ul><li><a href="/zh-CN/games/1">Game</a></li></ul></section>"#, "https://hgamer.tw/zh-CN/search?q=Game"));
    fake.push(response(
        r#"<div data-game-body><h1>Game</h1><a href="https://store.steampowered.com/app/42/Game/">Steam</a><a href="/zh-CN/patches/p1">Patch</a></div>"#,
        "https://hgamer.tw/zh-CN/games/1",
    ));
    fake.push(response(r#"<div data-patch-body><h1>Patch</h1><a href="https://store.steampowered.com/app/42/Game/">Steam</a><p>ZIP</p><a href="https://mirror.example/patch.zip">下载 Mirror 1</a></div>"#, "https://hgamer.tw/zh-CN/patches/p1"));
    let out = source_adapter(&r, None)
        .unwrap()
        .discover(
            &r,
            &q,
            &mut context(&fake),
            &DiscoverPrevious::default(),
            &Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
    assert_eq!(
        (
            out.candidates.len(),
            out.candidates[0].game_appid,
            out.candidates[0].match_basis
        ),
        (1, Some(42), MatchBasis::Appid)
    );
    let bad = Arc::new(FakeFetcher::new());
    bad.push(response(
        "<h1>Search</h1><p>no count</p>",
        "https://hgamer.tw/zh-CN/search?q=Game",
    ));
    assert!(source_adapter(&r, None)
        .unwrap()
        .discover(
            &r,
            &q,
            &mut context(&bad),
            &DiscoverPrevious::default(),
            &Arc::new(AtomicBool::new(false))
        )
        .unwrap_err()
        .to_string()
        .contains("discovery_search_structure_changed"));
}
