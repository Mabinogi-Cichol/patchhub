#[path = "../src/sources/integration_fixtures.rs"]
mod fixtures;
use fixtures::{ctx, response, rule};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use patchhub_core::sources::http::FakeFetcher;
use patchhub_core::sources::index::parser_fingerprint;
use patchhub_core::sources::matching::{match_games, rematch_game};
use patchhub_core::sources::model::*;
use patchhub_core::sources::store::SourceStore;
use patchhub_core::sources::SOURCE_INDEX_SCHEMA_VERSION;
use patchhub_core::steam::SteamDlc;

fn entry(title: &str, page: &str) -> SourceIndexEntry {
    SourceIndexEntry {
        title: title.into(),
        aliases: Vec::new(),
        page: page.into(),
        appid: None,
        current_step: 1,
        total_steps: 2,
        step_data: None,
        details: Vec::new(),
    }
}

fn save_index(store: &SourceStore, rule: &SourceRule, entries: Vec<SourceIndexEntry>) {
    store
        .save_index(&SourceIndex {
            parser_fingerprint: parser_fingerprint(rule),
            schema_version: SOURCE_INDEX_SCHEMA_VERSION,
            source_id: rule.id.clone(),
            revision: 1,
            complete: true,
            checked_at: 100,
            updated_at: 100,
            etag: None,
            modified: None,
            entries,
            pending: Vec::new(),
        })
        .unwrap();
}

fn article(title: &str, appids: &[u32]) -> String {
    let links: String = appids
        .iter()
        .map(|id| {
            format!(
                "<a href=\"https://store.steampowered.com/app/{id}/Game/\">Steam</a>\
                 <a href=\"https://kaguraserver.com/{id}.zip\">下载 Mirror 1</a>"
            )
        })
        .collect();
    format!(
        "<html><body><article><h1 class=\"entry-title\">{title}</h1>\
         <div class=\"entry-content\"><p>中文 补丁 v1.2.3 ZIP</p>{links}</div></article></body></html>"
    )
}

fn game(appid: u32, name: &str) -> GameQuery {
    GameQuery {
        appid,
        name: name.into(),
        localized_name: None,
        related_dlc: Vec::new(),
        instance_id: None,
    }
}

fn run(
    store: &SourceStore,
    rules: &[SourceRule],
    ov: &Overrides,
    games: &[GameQuery],
    fake: &Arc<FakeFetcher>,
    now: u64,
) -> Vec<GameMatch> {
    match_games(
        store,
        rules,
        ov,
        games,
        &[],
        false,
        &mut ctx(fake),
        &Arc::new(AtomicBool::new(false)),
        now,
        |_| {},
        |_| {},
    )
    .unwrap()
}

#[test]
fn matching_deduplicates_instances_reuses_cache_and_preserves_candidates_on_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(tmp.path()).unwrap();
    let rules = [rule("kagura-cn")];
    let page = "https://kagurafan.com/game/";
    save_index(
        &store,
        &rules[0],
        vec![
            entry("Game", page),
            entry("Other", "https://kagurafan.com/other/"),
        ],
    );
    let fake = Arc::new(FakeFetcher::new());
    fake.push(response(&article("Game", &[42]), page));
    let queries = ["instance-a", "instance-b"].map(|instance| GameQuery {
        instance_id: Some(instance.into()),
        ..game(42, "Game")
    });
    let overrides = Overrides::default();
    let first = run(&store, &rules, &overrides, &queries, &fake, 200);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].instance_id.as_deref(), Some("instance-a"));
    assert_eq!(first[0].status, GameMatchStatus::PublisherMatch);
    assert_eq!(first[0].candidates[0].source_page, page);
    assert_eq!(fake.call_count(), 1);

    let reopened = SourceStore::open(tmp.path()).unwrap();
    let offline = Arc::new(FakeFetcher::new());
    let warm = run(&reopened, &rules, &overrides, &queries, &offline, 300);
    assert_eq!(warm[0].candidates, first[0].candidates);
    assert_eq!(offline.call_count(), 0);
    let index_path = store.paths().index("kagura-cn");
    let published = std::fs::read(&index_path).unwrap();
    for _ in 0..2 {
        offline.push_error("discovery_network_error");
    }
    let failed = rematch_game(
        &reopened,
        &rules,
        &overrides,
        &queries[0],
        &[],
        &mut ctx(&offline),
        &Arc::new(AtomicBool::new(false)),
        400,
        |_| {},
    )
    .unwrap();
    assert_eq!(failed.status, GameMatchStatus::Incomplete);
    let persisted = reopened.load_match(42).unwrap().unwrap();
    let evidence = &persisted.sources["kagura-cn"];
    assert_eq!(evidence.status, SourceMatchStatus::DetailIncomplete);
    assert_eq!(evidence.candidates, first[0].candidates);
    assert_eq!(std::fs::read(index_path).unwrap(), published);
}

#[test]
fn compiled_hits_keep_source_order_and_dlc_identity() {
    let tmp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(tmp.path()).unwrap();
    let publisher = rule("patchmoe");
    let entries = [("First", Some(12)), ("Second", None), ("Third", None)]
        .into_iter()
        .map(|(name, id)| {
            let page = format!("https://www.patch.moe/{name}");
            SourceIndexEntry {
                appid: id,
                total_steps: 1,
                aliases: vec!["Alt / Game+ patch".into()],
                details: vec![SourceDetail {
                    title: name.into(),
                    page: page.clone(),
                    steam_ids: if name == "Third" { vec![98] } else { vec![] },
                    ..Default::default()
                }],
                ..entry(name, &page)
            }
        })
        .collect();
    save_index(&store, &publisher, entries);
    let mut dlc = game(9, "Base");
    dlc.related_dlc.push(SteamDlc {
        appid: 98,
        name: None,
    });
    let games = [
        dlc,
        game(12, "Unrelated"),
        game(34, "Game plus"),
        game(34, "Other"),
    ];
    let fake = Arc::new(FakeFetcher::new());
    let found = run(
        &store,
        &[publisher],
        &Overrides::default(),
        &games,
        &fake,
        200,
    );
    assert_eq!(
        found.iter().map(|r| r.appid).collect::<Vec<_>>(),
        [9, 12, 34]
    );
    assert_eq!(found[0].candidates[0].requires_dlc, Some(vec![98]));
    assert_eq!(found[1].candidates[0].match_basis, MatchBasis::Appid);
    let titles: Vec<_> = found[2]
        .candidates
        .iter()
        .map(|c| c.patch_title.as_str())
        .collect();
    assert_eq!(titles, ["First", "Second", "Third"]);
    assert_eq!(fake.call_count(), 0);
}

#[test]
fn cancellation_keeps_only_finished_matches() {
    let tmp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(tmp.path()).unwrap();
    let rules = [rule("kagura-cn")];
    let page = "https://kagurafan.com/a/";
    save_index(
        &store,
        &rules[0],
        vec![
            entry("Game A", page),
            entry("Game B", "https://kagurafan.com/b/"),
        ],
    );
    let fake = Arc::new(FakeFetcher::new());
    fake.push(response(&article("Game A", &[42]), page));
    let cancel = Arc::new(AtomicBool::new(false));
    let err = match_games(
        &store,
        &rules,
        &Overrides::default(),
        &[game(42, "Game A"), game(43, "Game B")],
        &[],
        false,
        &mut ctx(&fake),
        &cancel,
        200,
        |_| {},
        |_| cancel.store(true, Ordering::SeqCst),
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "task_cancelled");
    assert!(store.load_match(42).unwrap().is_some());
    assert!(store.load_match(43).unwrap().is_none());
}

#[test]
fn exact_localized_titles_bind_base_and_dlc() {
    let tmp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(tmp.path()).unwrap();
    let kr = rule("kagura-cn");
    let (bt, dt, bp, dp) = (
        "夏日狂想曲：乡间的难忘回忆",
        "夏日狂想曲+",
        "https://kagurafan.com/patches/summer/",
        "https://kagurafan.com/patches/summer-plus/",
    );
    save_index(&store, &kr, vec![entry(bt, bp), entry(dt, dp)]);
    let fake = Arc::new(FakeFetcher::new());
    for (t, p, s) in [(bt, bp, "base"), (dt, dp, "plus")] {
        fake.push(response(
            &article(t, &[]).replace(
                "</p>",
                &format!("</p><a href='https://kaguraserver.com/{s}.zip'>下载 Mirror 1</a>"),
            ),
            p,
        ));
    }
    let q_dlc = GameQuery {
        localized_name: Some(bt.into()),
        related_dlc: vec![SteamDlc {
            appid: 1390150,
            name: Some(dt.into()),
        }],
        ..game(1227890, "Summer Memories")
    };
    let matched = run(
        &store,
        std::slice::from_ref(&kr),
        &Overrides::default(),
        &[q_dlc],
        &fake,
        200,
    );
    assert_eq!(matched[0].candidates.len(), 2);
    assert!(matched[0]
        .candidates
        .iter()
        .all(|c| c.match_basis == MatchBasis::OfficialTitle
            && patchhub_core::installer::resolve::zip_selection_id(c).is_some()));
}

#[test]
fn fallback_upstream_only_fetches_published_publisher_pages() {
    let page = "https://kagurafan.com/2020/02/07/venus-blood-frontier/";
    let name = "VenusBlood FRONTIER International";
    let patch = "https://hgamer.tw/zh-CN/patches/vbf";
    let search = r#"<div class="summary"><h1>Search</h1>
        <p>找到 1 笔 results for VenusBlood FRONTIER International</p></div>
        <div><h2>补丁</h2><ul><li><a href="/zh-CN/patches/vbf">VenusBlood FRONTIER International patch</a></li></ul></div>"#;
    let detail = r#"<article><h1 class="entry-title">Venus Blood Frontier</h1>
        <div class="entry-content">中文无码补丁包v5
        <a href="https://kaguraserver.com/venusblood-frontier-cn-v5.exe">神乐下载</a></div></article>"#;
    let rules = [rule("kagura-cn"), rule("hgamer")];
    for (upstream, status, requests) in [
        (page, GameMatchStatus::PublisherMatch, 3),
        (
            "https://kagurafan.com/not-indexed/",
            GameMatchStatus::FallbackMatch,
            2,
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let store = SourceStore::open(root.path()).unwrap();
        save_index(&store, &rules[0], vec![entry("Venus Blood Frontier", page)]);
        let fake = Arc::new(FakeFetcher::new());
        fake.push(response(
            search,
            "https://hgamer.tw/zh-CN/search?q=VenusBlood+FRONTIER+International",
        ));
        fake.push(response(
            &format!(
                r#"<div data-patch-body><h1>VenusBlood FRONTIER International patch</h1>
            <a href="https://store.steampowered.com/app/1189440/Game/">Steam</a>
            <p>ZIP</p><a href="{upstream}">下载 Mirror 1</a></div>"#
            ),
            patch,
        ));
        fake.push(response(detail, page));
        let found = run(
            &store,
            &rules,
            &Overrides::default(),
            &[game(1189440, name)],
            &fake,
            200,
        );
        assert_eq!(found[0].status, status, "{upstream}");
        assert_eq!(fake.call_count(), requests, "{upstream}");
        if status == GameMatchStatus::PublisherMatch {
            let candidate = &found[0].candidates[0];
            assert_eq!(candidate.match_basis, MatchBasis::VerifiedAlias);
            assert_eq!(candidate.source_page, page);
        }
    }
}
