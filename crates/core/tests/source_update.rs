//! P2 per-source index update: official snapshot vs. progress file, adapter
//! index collection, revision semantics, and Lua Step detail resolution (`resolve_detail`).
//!
//! Every request goes through `FakeFetcher`; no test touches the network.

use serde_json::{json, Value};
use std::fs;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

fn resolve_detail(
    rule: &SourceRule,
    page: &str,
    step_data: Option<Value>,
    ctx: &mut RequestContext,
) -> std::io::Result<patchhub_core::sources::adapters::script::DetailStepOutcome> {
    let state = patchhub_core::sources::adapters::script::DetailStepState {
        title: String::new(),
        aliases: Vec::new(),
        page: page.to_string(),
        appid: None,
        current_step: 1,
        total_steps: 2,
        step_data,
        details: Vec::new(),
    };
    patchhub_core::sources::adapters::source_adapter(rule, None)?.resolve_detail(
        rule,
        &state,
        ctx,
        &Arc::new(AtomicBool::new(false)),
    )
}
use patchhub_core::sources::http::{FakeFetcher, FetchResponse, RequestContext};
use patchhub_core::sources::model::*;
use patchhub_core::sources::store::SourceStore;
use patchhub_core::sources::update::{update_source, SourceUpdateOutcome};

#[test]
fn published_index_only_backfills_subscribed_apps_and_preserves_partial_work() {
    use patchhub_core::sources::{
        update::{update_source_with_matches, SourceRefreshEvent},
        Sources,
    };
    use std::sync::atomic::Ordering;

    let temp = tempfile::tempdir().unwrap();
    let mut sources = Sources::open(temp.path()).unwrap();
    let imported = sources.import_script_source(None, 1, ENTRY_SCRIPT).unwrap();
    let id = imported.rule.id;
    sources
        .registry_mut()
        .set_game_source(44, &id, false)
        .unwrap();
    let fake = Arc::new(FakeFetcher::new());
    let queue_index = |slug: &str| {
        let body = table_html(&[
            table_row("First", &format!("first-{slug}"), "42"),
            table_row("Second", &format!("second-{slug}"), "43"),
            table_row("Unsubscribed", "unsubscribed", "44"),
        ]);
        fake.push(response(200, &body, "https://example.com/list1"));
        fake.push(response(
            200,
            "<table></table>",
            "https://example.com/list2",
        ));
    };
    let games = || {
        Ok([
            (42, "First"),
            (42, "First"),
            (43, "Second"),
            (44, "Unsubscribed"),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (appid, name))| GameQuery {
            appid,
            name: name.into(),
            localized_name: None,
            related_dlc: Vec::new(),
            instance_id: Some(format!("fixture-{index}")),
        })
        .collect())
    };
    let cancel = Arc::new(AtomicBool::new(false));
    queue_index("v1");
    let first = update_source_with_matches(
        &sources,
        &id,
        true,
        &[],
        &mut context(&fake),
        &cancel,
        games,
        |_| {},
    )
    .unwrap();
    assert_eq!(first.affected_appids, [42, 43]);
    assert!(first.rematch_error.is_none());
    let second_game = sources.store().load_match(43).unwrap().unwrap();
    assert!(sources.store().load_match(44).unwrap().is_none());

    queue_index("v1");
    let same = update_source_with_matches(
        &sources,
        &id,
        true,
        &[],
        &mut context(&fake),
        &cancel,
        || panic!("an unchanged index must not scan games"),
        |_| {},
    )
    .unwrap();
    assert_eq!(same.published.revision, first.published.revision);
    assert!(same.affected_appids.is_empty());

    queue_index("v2");
    let mut published_revision = None;
    let partial = update_source_with_matches(
        &sources,
        &id,
        true,
        &[],
        &mut context(&fake),
        &cancel,
        games,
        |event| match event {
            SourceRefreshEvent::Published(published) => {
                published_revision = Some(published.revision)
            }
            SourceRefreshEvent::Match(matched) => {
                assert_eq!(matched.appid, 42);
                assert!(published_revision.is_some());
                cancel.store(true, Ordering::Relaxed);
            }
            SourceRefreshEvent::Progress { .. } => {}
        },
    )
    .unwrap();
    assert!(partial.published.revision > first.published.revision);
    assert_eq!(published_revision, Some(partial.published.revision));
    assert_eq!(partial.affected_appids, [42]);
    assert_eq!(partial.rematch_error.unwrap().code, "task_cancelled");
    assert_eq!(
        sources.store().load_index(&id).unwrap().unwrap().revision,
        partial.published.revision
    );
    let first_game = sources.store().load_match(42).unwrap().unwrap();
    assert_eq!(
        first_game.sources[&id].index_revision,
        partial.published.revision
    );
    let second_game_after_cancel = sources.store().load_match(43).unwrap().unwrap();
    assert_eq!(
        second_game_after_cancel.sources[&id].index_revision,
        second_game.sources[&id].index_revision
    );

    cancel.store(false, Ordering::Relaxed);
    queue_index("v3");
    let second_path = sources.store().paths().matches(43);
    let previous_second = fs::read(&second_path).unwrap();
    let failed = update_source_with_matches(
        &sources,
        &id,
        true,
        &[],
        &mut context(&fake),
        &cancel,
        games,
        |event| {
            if let SourceRefreshEvent::Match(matched) = event {
                assert_eq!(matched.appid, 42);
                fs::write(&second_path, b"{").unwrap();
            }
        },
    )
    .unwrap();
    assert_eq!(failed.affected_appids, [42]);
    assert!(failed.rematch_error.is_some());
    assert!(failed.published.revision > partial.published.revision);
    assert_eq!(
        sources.store().load_index(&id).unwrap().unwrap().revision,
        failed.published.revision
    );
    let first_game = sources.store().load_match(42).unwrap().unwrap();
    assert_eq!(
        first_game.sources[&id].index_revision,
        failed.published.revision
    );
    fs::write(&second_path, previous_second).unwrap();
    assert_eq!(
        sources.store().load_match(43).unwrap().unwrap(),
        second_game_after_cancel
    );
}

// ---- helpers -------------------------------------------------------------

fn context(fake: &Arc<FakeFetcher>) -> RequestContext {
    RequestContext::with_settings(Box::new(Arc::clone(fake)), Duration::ZERO)
}

fn response(status: u16, html: &str, final_url: &str) -> FetchResponse {
    FetchResponse {
        status,
        body: html.as_bytes().to_vec(),
        final_url: final_url.to_string(),
        ..FetchResponse::default()
    }
}

fn response_with_etag(html: &str, final_url: &str, etag: &str) -> FetchResponse {
    FetchResponse {
        status: 200,
        body: html.as_bytes().to_vec(),
        final_url: final_url.to_string(),
        etag: Some(etag.to_string()),
        ..FetchResponse::default()
    }
}

fn run_update(
    store: &SourceStore,
    rule: &SourceRule,
    force: bool,
    fake: &Arc<FakeFetcher>,
) -> std::io::Result<SourceUpdateOutcome> {
    if rule.id == "table-source" && !store.load_settings()?.script_sources.contains_key(&rule.id) {
        store.update_settings(|settings| {
            settings
                .script_sources
                .insert(rule.id.clone(), ENTRY_SCRIPT.into());
            Ok(())
        })?;
    }
    let mut ctx = context(fake);
    update_source(
        store,
        rule,
        force,
        &mut ctx,
        &Arc::new(AtomicBool::new(false)),
        |_| {},
    )
}

fn patchmoe_rule() -> SourceRule {
    SourceRule {
        script: patchhub_core::sources::builtin::descriptor("patchmoe"),
        id: "patchmoe".to_string(),
        adapter: "patchmoe".to_string(),
        role: SourceRole::Publisher,
        official_title_match: true,
        priority: 100,
        enabled: true,
        pages: vec!["https://www.patch.moe/?flag=1".to_string()],
        page_hosts: vec!["www.patch.moe".to_string()],
        download_hosts: vec!["download.patch.moe".to_string()],
    }
}

const PATCHMOE_FORMS: &str = r#"<html><body>
<form name="form_zh_cn" method="post" action="/zh"><input type="hidden" name="lang" value="zh-CN"></form>
<form name="form_en" method="post" action="/en"><input type="hidden" name="lang" value="en"></form>
</body></html>"#;

const PATCHMOE_INDEX: &str = include_str!("fixtures/sources/patchmoe-index.html");

/// Queues one full patch.moe collection: entry GET + two localized form POSTs.
fn push_patchmoe_full(fake: &FakeFetcher, html: &str, etag: Option<&str>) {
    match etag {
        Some(etag) => fake.push(response_with_etag(
            PATCHMOE_FORMS,
            "https://www.patch.moe/?flag=1",
            etag,
        )),
        None => fake.push(response(
            200,
            PATCHMOE_FORMS,
            "https://www.patch.moe/?flag=1",
        )),
    }
    fake.push(response(200, html, "https://www.patch.moe/zh"));
    fake.push(response(200, html, "https://www.patch.moe/en"));
}

const ENTRY_SCRIPT: &str = include_str!("fixtures/script-sources/list-entries.lua");

fn table_rule() -> SourceRule {
    SourceRule {
        script: Some(
            patchhub_core::sources::script::validate_code(
                "table-source",
                1,
                ENTRY_SCRIPT.as_bytes(),
            )
            .unwrap(),
        ),
        id: "table-source".to_string(),
        adapter: "lua".to_string(),
        role: SourceRole::Publisher,
        official_title_match: true,
        priority: 100,
        enabled: true,
        pages: vec![
            "https://example.com/list1".to_string(),
            "https://example.com/list2".to_string(),
        ],
        page_hosts: vec!["example.com".to_string()],
        download_hosts: vec!["download.example.com".to_string()],
    }
}

fn table_row(title: &str, slug: &str, appid: &str) -> String {
    format!(
        r#"<tr><td>{title}</td><td><a href="https://download.example.com/{slug}.zip">dl</a></td><td>2024/1/2</td><td>en</td><td>{appid}</td></tr>"#
    )
}

fn table_html(rows: &[String]) -> String {
    format!("<table>{}</table>", rows.concat())
}

fn kagura_cn_rule() -> SourceRule {
    SourceRule {
        script: patchhub_core::sources::builtin::descriptor("kagura_wordpress"),
        id: "kagura-cn".to_string(),
        adapter: "kagura_wordpress".to_string(),
        role: SourceRole::Publisher,
        official_title_match: false,
        priority: 10,
        enabled: true,
        pages: vec!["https://kagurafan.com/".to_string()],
        page_hosts: vec!["kagurafan.com".to_string()],
        download_hosts: vec!["kaguraserver.com".to_string()],
    }
}

fn kagura_en_rule() -> SourceRule {
    SourceRule {
        script: patchhub_core::sources::builtin::descriptor("kagura_woocommerce"),
        id: "kagura-en".to_string(),
        adapter: "kagura_woocommerce".to_string(),
        role: SourceRole::Publisher,
        official_title_match: false,
        priority: 20,
        enabled: true,
        pages: vec!["https://www.kaguragames.com/patch/".to_string()],
        page_hosts: vec!["www.kaguragames.com".to_string()],
        download_hosts: vec!["kaguragamespatch.com".to_string()],
    }
}

fn hgamer_rule() -> SourceRule {
    SourceRule {
        script: patchhub_core::sources::builtin::descriptor("hgamer_html"),
        id: "hgamer".to_string(),
        adapter: "hgamer_html".to_string(),
        role: SourceRole::FallbackIndexer,
        official_title_match: false,
        priority: 100,
        enabled: true,
        pages: vec!["https://hgamer.tw/zh-CN/patches".to_string()],
        page_hosts: vec!["hgamer.tw".to_string()],
        download_hosts: Vec::new(),
    }
}

// ---- 1. patch.moe --------------------------------------------------------

#[test]
fn patchmoe_publishes_complete_index_with_entry_mapping() {
    let temp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(temp.path()).unwrap();
    let rule = patchmoe_rule();
    let fake = Arc::new(FakeFetcher::new());
    push_patchmoe_full(&fake, PATCHMOE_INDEX, Some("\"v1\""));

    let mut progress_calls = 0;
    let mut ctx = context(&fake);
    let outcome = update_source(
        &store,
        &rule,
        true,
        &mut ctx,
        &Arc::new(AtomicBool::new(false)),
        |_| progress_calls += 1,
    )
    .unwrap();

    assert_eq!(outcome.status.code, "source_refreshed");
    assert_eq!(outcome.revision, 1);
    assert!(outcome.complete);
    assert_eq!(outcome.status.entry_count, 6);
    assert_eq!(progress_calls, 1);
    assert_eq!(fake.call_count(), 3, "entry GET + two localized POSTs");

    let index = store.load_index("patchmoe").unwrap().unwrap();
    assert!(index.complete);
    assert_eq!(index.revision, 1);
    assert_eq!(
        index.schema_version,
        patchhub_core::sources::SOURCE_INDEX_SCHEMA_VERSION
    );
    assert_eq!(index.entries.len(), 6);
    assert_eq!(index.etag.as_deref(), Some("\"v1\""));
    assert!(
        store.load_index_progress("patchmoe").unwrap().is_none(),
        "a complete publication clears the progress file"
    );

    let kudo = index
        .entries
        .iter()
        .find(|entry| {
            entry.details.iter().any(|detail| {
                detail
                    .mirrors
                    .iter()
                    .any(|mirror| mirror.url == "https://download.patch.moe/Kudos_Kuppa_patch.zip")
            })
        })
        .expect("Kudo's Kuppa is in the fixture");
    assert_eq!(kudo.title, "Kudo’s Kuppa");
    assert!(kudo.is_complete());
    assert_eq!(kudo.current_step, 1);
    assert_eq!(kudo.total_steps, 1);
    assert_eq!(kudo.page, "https://www.patch.moe/zh");
    assert_eq!(kudo.details[0].languages, vec!["zh-CN"]);
    assert_eq!(kudo.details[0].published_at.as_deref(), Some("2026/6/23"));
    assert_eq!(kudo.appid, None);
}

#[test]
fn patchmoe_conditional_repeat_keeps_the_revision() {
    let temp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(temp.path()).unwrap();
    let rule = patchmoe_rule();

    let first = Arc::new(FakeFetcher::new());
    push_patchmoe_full(&first, PATCHMOE_INDEX, Some("\"v1\""));
    run_update(&store, &rule, true, &first).unwrap();
    // Age the published snapshot so the `checked_at` refresh is observable
    // even when both attempts run inside the same wall-clock second.
    let mut published_index = store.load_index("patchmoe").unwrap().unwrap();
    published_index.checked_at = 100;
    store.save_index(&published_index).unwrap();
    let published = fs::read(store.paths().index("patchmoe")).unwrap();

    let second = Arc::new(FakeFetcher::new());
    second.push(response(304, "", ""));
    let outcome = run_update(&store, &rule, false, &second).unwrap();
    assert_eq!(outcome.status.code, "source_not_modified");
    assert_eq!(outcome.revision, 1, "a 304 does not bump the revision");
    assert!(outcome.complete);
    assert_eq!(outcome.status.entry_count, 6);
    assert_eq!(second.call_count(), 1);
    let calls = second.calls();
    assert!(calls[0]
        .headers
        .iter()
        .any(|(name, value)| name == "If-None-Match" && value == "\"v1\""));

    let index = store.load_index("patchmoe").unwrap().unwrap();
    assert_eq!(index.revision, 1);
    let before: serde_json::Value = serde_json::from_slice(&published).unwrap();
    let after: serde_json::Value =
        serde_json::from_slice(&fs::read(store.paths().index("patchmoe")).unwrap()).unwrap();
    assert_eq!(after["entries"], before["entries"], "304 keeps the entries");
    assert_ne!(after["checked_at"], before["checked_at"]);
}

#[test]
fn patchmoe_transport_failure_preserves_the_old_snapshot() {
    let temp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(temp.path()).unwrap();
    let rule = patchmoe_rule();

    let first = Arc::new(FakeFetcher::new());
    push_patchmoe_full(&first, PATCHMOE_INDEX, Some("\"v1\""));
    run_update(&store, &rule, true, &first).unwrap();
    let published = fs::read(store.paths().index("patchmoe")).unwrap();

    let failing = Arc::new(FakeFetcher::new());
    // The HTTP context retries one transport error, then reports failure.
    failing.push_error("discovery_network_error");
    failing.push_error("discovery_network_error");
    let outcome = run_update(&store, &rule, true, &failing).unwrap();

    assert_eq!(outcome.status.code, "source_offline_cached");
    assert_eq!(outcome.status.entry_count, 6);
    assert_eq!(outcome.revision, 1);
    assert!(outcome.complete);
    assert_eq!(
        fs::read(store.paths().index("patchmoe")).unwrap(),
        published,
        "the last successful snapshot must not be replaced"
    );
    let progress = store
        .load_index_progress("patchmoe")
        .unwrap()
        .expect("a failed attempt leaves the list page queued");
    assert!(!progress.complete);
    assert!(progress.entries.is_empty(), "nothing was collected");
    assert_eq!(
        progress.pending,
        vec!["https://www.patch.moe/?flag=1".to_string()]
    );

    // The next successful attempt publishes and clears the queued progress.
    let recovered = Arc::new(FakeFetcher::new());
    push_patchmoe_full(&recovered, PATCHMOE_INDEX, Some("\"v2\""));
    let outcome = run_update(&store, &rule, false, &recovered).unwrap();
    assert_eq!(outcome.status.code, "source_refreshed");
    assert!(store.load_index_progress("patchmoe").unwrap().is_none());
}

#[test]
fn patchmoe_cancel_before_start_makes_no_request_or_new_progress() {
    let temp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(temp.path()).unwrap();
    let rule = patchmoe_rule();
    let fake = Arc::new(FakeFetcher::new());
    let mut ctx = context(&fake);
    let cancel = Arc::new(AtomicBool::new(true));
    let error = update_source(&store, &rule, true, &mut ctx, &cancel, |_| {}).unwrap_err();
    assert_eq!(error.to_string(), "task_cancelled");
    assert_eq!(
        fake.call_count(),
        0,
        "cancellation must not start a request"
    );

    // P2 contract: no returned facts means no invented VM-local checkpoint.
    assert!(store.load_index_progress("patchmoe").unwrap().is_none());
    assert!(store.load_index("patchmoe").unwrap().is_none());
}

#[test]
fn patchmoe_revision_only_tracks_content_changes() {
    let temp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(temp.path()).unwrap();
    let rule = patchmoe_rule();

    let first = Arc::new(FakeFetcher::new());
    push_patchmoe_full(&first, PATCHMOE_INDEX, Some("\"v1\""));
    assert_eq!(run_update(&store, &rule, true, &first).unwrap().revision, 1);

    // Same entries, new validator: a full re-collection is still revision 1.
    let second = Arc::new(FakeFetcher::new());
    push_patchmoe_full(&second, PATCHMOE_INDEX, Some("\"v2\""));
    assert_eq!(
        run_update(&store, &rule, true, &second).unwrap().revision,
        1
    );

    // One genuinely new row bumps the revision exactly once.
    let grown = format!(
        "{PATCHMOE_INDEX}<table><tr><td class=\"title\">Brand New Game</td>\
         <td class=\"release\">2024/3/4</td>\
         <td class=\"patch\"><a href=\"https://download.patch.moe/Brand_New_Game_patch.zip\">dl</a>\
         </td></tr></table>"
    );
    let third = Arc::new(FakeFetcher::new());
    push_patchmoe_full(&third, &grown, Some("\"v3\""));
    let outcome = run_update(&store, &rule, true, &third).unwrap();
    assert_eq!(outcome.revision, 2);
    assert_eq!(outcome.status.entry_count, 7);
}

// ---- 2. generic table ----------------------------------------------------

#[test]
fn table_collects_every_page_and_maps_columns() {
    let temp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(temp.path()).unwrap();
    let rule = table_rule();

    let fake = Arc::new(FakeFetcher::new());
    fake.push(response(
        200,
        &table_html(&[table_row("Game A", "a", "42")]),
        "https://example.com/list1",
    ));
    fake.push(response(
        200,
        &table_html(&[table_row("Game B", "b", "43")]),
        "https://example.com/list2",
    ));

    let outcome = run_update(&store, &rule, true, &fake).unwrap();
    assert_eq!(outcome.status.code, "source_refreshed");
    assert_eq!(outcome.status.entry_count, 2);
    assert_eq!(fake.call_count(), 2);

    let index = store.load_index("table-source").unwrap().unwrap();
    assert!(index.complete);
    assert_eq!(index.entries.len(), 2);
    let game_a = index
        .entries
        .iter()
        .find(|entry| entry.title == "Game A")
        .unwrap();
    assert!(game_a.is_complete());
    assert_eq!(game_a.page, "https://example.com/list1");
    assert_eq!(
        game_a.details[0].mirrors[0].url,
        "https://download.example.com/a.zip"
    );
    assert_eq!(game_a.details[0].languages, vec!["en"]);
    assert_eq!(game_a.details[0].published_at.as_deref(), Some("2024/1/2"));
    assert_eq!(game_a.appid, Some(42));
    assert!(index.entries.iter().any(|entry| entry.title == "Game B"
        && entry.page == "https://example.com/list2"
        && entry.appid == Some(43)));
}

#[test]
fn table_validation_failure_returns_an_error_and_keeps_the_snapshot() {
    let temp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(temp.path()).unwrap();
    let rule = table_rule();

    let good = Arc::new(FakeFetcher::new());
    good.push(response(
        200,
        &table_html(&[table_row("Game A", "a", "42")]),
        "https://example.com/list1",
    ));
    good.push(response(
        200,
        &table_html(&[table_row("Game B", "b", "43")]),
        "https://example.com/list2",
    ));
    run_update(&store, &rule, true, &good).unwrap();
    let published = fs::read(store.paths().index("table-source")).unwrap();

    let bad = Arc::new(FakeFetcher::new());
    bad.push(response(
        200,
        &table_html(&[table_row("Game A", "a", "not-an-appid")]),
        "https://example.com/list1",
    ));
    let error = run_update(&store, &rule, true, &bad).unwrap_err();
    assert!(error.to_string().contains("invalid_source_appid"));

    assert_eq!(
        fs::read(store.paths().index("table-source")).unwrap(),
        published,
        "a hard validation failure must not touch the published index"
    );
    assert!(store.load_index_progress("table-source").unwrap().is_none());
}

// ---- 3. Kagura CN list index --------------------------------------------

const CN_PAGE_1: &str = r#"<html><body>
<a href="/category/patch/">Patch Category</a>
<article><h2 class="entry-title"><a href="/article/1/">Article One</a></h2></article>
<a rel="next" href="/page/2/">Next</a>
</body></html>"#;

const CN_PAGE_2: &str = r#"<html><body>
<article><h2 class="entry-title"><a href="/article/2/">Article Two</a></h2></article>
</body></html>"#;

fn assert_no_detail_or_category_requests(fake: &FakeFetcher) {
    assert!(
        !fake
            .calls()
            .iter()
            .any(|call| call.url.contains("/article/") || call.url.contains("/category/")),
        "the index update must not fetch detail/category pages"
    );
}

#[test]
fn kagura_cn_update_crawls_only_list_pages() {
    let temp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(temp.path()).unwrap();
    let rule = kagura_cn_rule();
    let fake = Arc::new(FakeFetcher::new());
    fake.push(response(200, CN_PAGE_1, "https://kagurafan.com/"));
    fake.push(response(200, CN_PAGE_2, "https://kagurafan.com/page/2/"));

    let outcome = run_update(&store, &rule, true, &fake).unwrap();
    assert_eq!(outcome.status.code, "source_refreshed");
    assert!(outcome.complete);
    assert_eq!(outcome.status.entry_count, 3);
    assert_eq!(fake.call_count(), 2, "both list pages, in order");
    let urls: Vec<String> = fake.calls().into_iter().map(|call| call.url).collect();
    assert_eq!(urls[0], "https://kagurafan.com/");
    assert_eq!(urls[1], "https://kagurafan.com/page/2/");
    assert_no_detail_or_category_requests(&fake);

    let index = store.load_index("kagura-cn").unwrap().unwrap();
    assert!(index.complete);
    assert_eq!(index.entries.len(), 3);
    assert!(index.entries.iter().any(|entry| {
        entry.title == "Patch Category"
            && !entry.is_complete()
            && entry
                .step_data
                .as_ref()
                .and_then(|v| v.get("kind"))
                .and_then(|v| v.as_str())
                == Some("category")
            && entry.page == "https://kagurafan.com/category/patch/"
    }));
    assert!(index.entries.iter().any(|entry| {
        entry.title == "Article One"
            && !entry.is_complete()
            && entry.step_data.is_none()
            && entry.page == "https://kagurafan.com/article/1/"
    }));
    assert!(index.entries.iter().any(|entry| {
        entry.title == "Article Two"
            && !entry.is_complete()
            && entry.step_data.is_none()
            && entry.page == "https://kagurafan.com/article/2/"
    }));
}

#[test]
fn kagura_cn_page_failure_keeps_the_official_snapshot_and_saves_pending() {
    let temp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(temp.path()).unwrap();
    let rule = kagura_cn_rule();

    let first = Arc::new(FakeFetcher::new());
    first.push(response(200, CN_PAGE_1, "https://kagurafan.com/"));
    first.push(response(200, CN_PAGE_2, "https://kagurafan.com/page/2/"));
    run_update(&store, &rule, true, &first).unwrap();
    let published = fs::read(store.paths().index("kagura-cn")).unwrap();

    let failing = Arc::new(FakeFetcher::new());
    failing.push(response(200, CN_PAGE_1, "https://kagurafan.com/"));
    // The HTTP context retries one transport error, then reports failure.
    failing.push_error("discovery_network_error");
    failing.push_error("discovery_network_error");
    let outcome = run_update(&store, &rule, true, &failing).unwrap();

    assert_eq!(outcome.status.code, "source_partial");
    assert_eq!(outcome.status.entry_count, 3, "old snapshot entry count");
    assert_eq!(outcome.revision, 1, "the official revision is unchanged");
    assert!(
        outcome.complete,
        "the official snapshot is still the last complete one"
    );
    assert_eq!(
        fs::read(store.paths().index("kagura-cn")).unwrap(),
        published,
        "a partial pass must not replace the official snapshot"
    );

    let progress = store
        .load_index_progress("kagura-cn")
        .unwrap()
        .expect("partial pass saves progress");
    assert!(!progress.complete);
    assert_eq!(progress.pending, vec!["https://kagurafan.com/page/2/"]);
    assert_eq!(progress.entries.len(), 2, "page 1 entries are kept");
    assert_no_detail_or_category_requests(&failing);
}

#[test]
fn kagura_cn_cancel_saves_progress_and_resume_publishes() {
    let temp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(temp.path()).unwrap();
    let rule = kagura_cn_rule();

    // First-ever update fails on page 2: no official snapshot exists yet, so
    // the outcome must not claim coverage and only progress is saved.
    let failing = Arc::new(FakeFetcher::new());
    failing.push(response(200, CN_PAGE_1, "https://kagurafan.com/"));
    failing.push_error("discovery_network_error");
    failing.push_error("discovery_network_error");
    let partial = run_update(&store, &rule, true, &failing).unwrap();
    assert_eq!(partial.status.code, "source_partial");
    assert_eq!(partial.revision, 0, "no official snapshot yet");
    assert!(
        !partial.complete,
        "a partial first pass never claims coverage"
    );
    assert_eq!(partial.status.entry_count, 0);
    assert!(partial.status.cached_at.is_none());
    assert!(store.load_index("kagura-cn").unwrap().is_none());

    let mut progress = store.load_index_progress("kagura-cn").unwrap().unwrap();
    assert!(!progress.complete);
    assert_eq!(progress.entries.len(), 2);
    assert_eq!(progress.pending, vec!["https://kagurafan.com/page/2/"]);

    // Cancelling before the queued page is fetched returns task_cancelled but
    // keeps the already collected entries and the remaining page queue.
    let cancelled = Arc::new(FakeFetcher::new());
    let mut ctx = context(&cancelled);
    let cancel = Arc::new(AtomicBool::new(true));
    let error = update_source(&store, &rule, true, &mut ctx, &cancel, |_| {}).unwrap_err();
    assert_eq!(error.to_string(), "task_cancelled");
    assert_eq!(cancelled.call_count(), 0);
    progress = store.load_index_progress("kagura-cn").unwrap().unwrap();
    assert_eq!(progress.entries.len(), 2);
    assert_eq!(progress.pending, vec!["https://kagurafan.com/page/2/"]);
    assert!(store.load_index("kagura-cn").unwrap().is_none());

    // The next update resumes from the queued page and publishes the complete
    // snapshot without re-fetching the already collected page 1.
    let resumed = Arc::new(FakeFetcher::new());
    resumed.push(response(200, CN_PAGE_2, "https://kagurafan.com/page/2/"));
    let outcome = run_update(&store, &rule, true, &resumed).unwrap();
    assert_eq!(outcome.status.code, "source_refreshed");
    assert!(outcome.complete);
    assert_eq!(outcome.revision, 1, "first published revision");
    assert_eq!(outcome.status.entry_count, 3);
    assert_eq!(
        resumed.calls()[0].url,
        "https://kagurafan.com/page/2/",
        "resume starts from pending, not the entry page"
    );
    assert_eq!(resumed.call_count(), 1);

    let index = store.load_index("kagura-cn").unwrap().unwrap();
    assert!(index.complete);
    assert_eq!(index.entries.len(), 3);
    assert!(store.load_index_progress("kagura-cn").unwrap().is_none());
}

// ---- 4. Kagura EN product cards -----------------------------------------

const EN_PAGE: &str = r#"<html><body>
<li class="product type-product">
  <h2 class="woocommerce-loop-product__title">Game A</h2>
  <a href="/product/game-a/">Game A</a>
</li>
<li class="product type-product">
  <h2 class="woocommerce-loop-product__title">Game B</h2>
  <a href="/product/game-b/">Game B</a>
</li>
<div class="widget">
  <li class="product type-product">
    <h2 class="woocommerce-loop-product__title">Widget Patch</h2>
    <a href="/product/widget/">Widget Patch</a>
  </li>
</div>
<div class="related">
  <li class="product type-product">
    <h2 class="woocommerce-loop-product__title">Related Patch</h2>
    <a href="/product/related/">Related Patch</a>
  </li>
</div>
</body></html>"#;

#[test]
fn kagura_en_index_contains_product_cards_only() {
    let temp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(temp.path()).unwrap();
    let rule = kagura_en_rule();
    let fake = Arc::new(FakeFetcher::new());
    fake.push(response(200, EN_PAGE, "https://www.kaguragames.com/patch/"));

    let outcome = run_update(&store, &rule, true, &fake).unwrap();
    assert_eq!(outcome.status.code, "source_refreshed");
    assert_eq!(
        fake.call_count(),
        1,
        "a single entry keeps the old behavior"
    );
    assert_no_detail_or_category_requests(&fake);

    let index = store.load_index("kagura-en").unwrap().unwrap();
    assert!(index.complete);
    assert_eq!(index.entries.len(), 2, "widget/related cards are excluded");
    assert!(index.entries.iter().any(|entry| {
        entry.title == "Game A"
            && !entry.is_complete()
            && entry.current_step == 1
            && entry.total_steps == 2
            && entry.page == "https://www.kaguragames.com/product/game-a/"
    }));
    assert!(index
        .entries
        .iter()
        .all(|entry| !entry.is_complete() && entry.step_data.is_none()));
}

/// Second configured entry root (the WooCommerce product-category view), with
/// its own pagination.
const EN_ENTRY_2: &str = r#"<html><body>
<li class="product type-product">
  <h2 class="woocommerce-loop-product__title">Game C</h2>
  <a href="/product/game-c/">Game C</a>
</li>
<a rel="next" href="/product-category/patches/patch/page/2/">Next</a>
</body></html>"#;

const EN_ENTRY_2_PAGE_2: &str = r#"<html><body>
<li class="product type-product">
  <h2 class="woocommerce-loop-product__title">Game D</h2>
  <a href="/product/game-d/">Game D</a>
</li>
</body></html>"#;

fn kagura_en_multi_entry_rule() -> SourceRule {
    SourceRule {
        pages: vec![
            "https://www.kaguragames.com/patch/".to_string(),
            "https://www.kaguragames.com/product-category/patches/patch/".to_string(),
        ],
        ..kagura_en_rule()
    }
}

#[test]
fn kagura_en_crawls_every_configured_entry_root() {
    let temp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(temp.path()).unwrap();
    let rule = kagura_en_multi_entry_rule();
    let fake = Arc::new(FakeFetcher::new());
    fake.push(response(200, EN_PAGE, "https://www.kaguragames.com/patch/"));
    fake.push(response(
        200,
        EN_ENTRY_2,
        "https://www.kaguragames.com/product-category/patches/patch/",
    ));
    fake.push(response(
        200,
        EN_ENTRY_2_PAGE_2,
        "https://www.kaguragames.com/product-category/patches/patch/page/2/",
    ));

    let outcome = run_update(&store, &rule, true, &fake).unwrap();
    assert_eq!(outcome.status.code, "source_refreshed");
    assert!(outcome.complete);
    assert_eq!(outcome.status.entry_count, 4);

    let urls: Vec<String> = fake.calls().into_iter().map(|call| call.url).collect();
    assert_eq!(
        urls,
        vec![
            "https://www.kaguragames.com/patch/",
            "https://www.kaguragames.com/product-category/patches/patch/",
            "https://www.kaguragames.com/product-category/patches/patch/page/2/",
        ],
        "both configured entry roots and the second root's pagination are fetched"
    );
    assert!(
        !urls.iter().any(|url| url.contains("/product/")),
        "only list pages are fetched, never product details"
    );

    let index = store.load_index("kagura-en").unwrap().unwrap();
    assert!(index.complete);
    assert_eq!(index.entries.len(), 4);
    let titles: Vec<&str> = index
        .entries
        .iter()
        .map(|entry| entry.title.as_str())
        .collect();
    for title in ["Game A", "Game B", "Game C", "Game D"] {
        assert!(titles.contains(&title), "missing {title}: {titles:?}");
    }
    assert!(index
        .entries
        .iter()
        .all(|entry| !entry.is_complete() && entry.step_data.is_none()));
}

// ---- 5. resolve_detail steps ----------------------------------------------

const ARTICLE: &str = r#"<html><body><article>
<h1 class="entry-title">Game</h1>
<time class="published" datetime="2024-01-02">Jan 2</time>
<div class="entry-content">
<p>中文 补丁 v1.2.3 ZIP</p>
<a href="https://kaguraserver.com/game_v1.2.3.zip">下载 Mirror 1</a>
<a href="https://store.steampowered.com/app/42/Game/">Steam</a>
<a href="/related/">Related</a>
</div>
</article></body></html>"#;

const CATEGORY: &str = r#"<html><body>
<h1>Patch Category</h1>
<article><h2 class="entry-title"><a href="/article/1/">Article One</a></h2>
<div class="entry-content"><p>中文 v1.0</p>
<a href="https://kaguraserver.com/one.zip">下载</a></div></article>
<article><h2 class="entry-title"><a href="/article/2/">Article Two</a></h2></article>
<a rel="next" href="/category/patch/page/2/">Next</a>
</body></html>"#;

const PRODUCT: &str = r#"<html><body><div class="product">
<h1 class="entry-title">Game A</h1>
<div id="tab-patch">
<p>English Patch v1.0</p>
<a href="https://kaguragamespatch.com/game-a.zip">Download</a>
<a href="https://store.steampowered.com/app/77/Game_A/">Steam</a>
</div>
</div></body></html>"#;

#[test]
fn resolve_detail_parses_article_details() {
    let rule = kagura_cn_rule();
    let fake = Arc::new(FakeFetcher::new());
    fake.push(response(200, ARTICLE, "https://kagurafan.com/game/"));
    let mut ctx = context(&fake);
    let outcome =
        resolve_detail(&rule, "https://kagurafan.com/game/?utm=x", None, &mut ctx).unwrap();

    assert_eq!(outcome.current_step, 2);
    assert_eq!(outcome.total_steps, 2);
    assert!(outcome.step_data.is_none());
    assert_eq!(outcome.details.len(), 1);
    let detail = &outcome.details[0];
    assert_eq!(detail.title, "Game");
    assert_eq!(detail.page, "https://kagurafan.com/game/");
    assert_eq!(detail.steam_ids, vec![42]);
    assert_eq!(detail.mirrors.len(), 1);
    assert_eq!(
        detail.mirrors[0].url,
        "https://kaguraserver.com/game_v1.2.3.zip"
    );
    assert!(detail.text.contains("v1.2.3"));
    assert_eq!(detail.published_at.as_deref(), Some("2024-01-02"));
    assert!(detail
        .body_links
        .contains(&"https://kagurafan.com/related/".to_string()));
    assert_eq!(fake.call_count(), 1);
}

#[test]
fn resolve_detail_parses_category_with_inline_articles() {
    let rule = kagura_cn_rule();
    let fake = Arc::new(FakeFetcher::new());
    fake.push(response(
        200,
        CATEGORY,
        "https://kagurafan.com/category/patch/",
    ));
    let mut ctx = context(&fake);
    let outcome = resolve_detail(
        &rule,
        "https://kagurafan.com/category/patch/",
        Some(json!({ "kind": "category" })),
        &mut ctx,
    )
    .unwrap();

    assert_eq!(outcome.current_step, 2);
    assert_eq!(outcome.total_steps, 3);
    let step_data = outcome.step_data.as_ref().unwrap();
    assert_eq!(
        step_data["pending_links"],
        json!([{ "title": "Article Two", "page": "https://kagurafan.com/article/2/" }])
    );
    assert_eq!(
        step_data["pending_pages"],
        json!(["https://kagurafan.com/category/patch/page/2/"])
    );
    // Only the article rendered in full becomes an inline detail in Step 2.
    assert_eq!(outcome.details.len(), 1);
    let inline = &outcome.details[0];
    assert_eq!(inline.title, "Article One");
    assert_eq!(inline.page, "https://kagurafan.com/article/1/");
    assert_eq!(inline.mirrors.len(), 1);
    assert!(inline.text.contains("v1.0"));
    assert_eq!(fake.call_count(), 1);
}

#[test]
fn resolve_detail_parses_en_product_details_and_reuses_the_page() {
    let rule = kagura_en_rule();
    let fake = Arc::new(FakeFetcher::new());
    fake.push(response(
        200,
        PRODUCT,
        "https://www.kaguragames.com/product/game-a/",
    ));
    let mut ctx = context(&fake);
    let page = "https://www.kaguragames.com/product/game-a/";
    let outcome = resolve_detail(&rule, page, None, &mut ctx).unwrap();

    assert_eq!(outcome.current_step, 2);
    assert_eq!(outcome.total_steps, 2);
    let detail = &outcome.details[0];
    assert_eq!(detail.title, "Game A");
    assert_eq!(detail.page, page);
    assert_eq!(detail.steam_ids, vec![77]);
    assert_eq!(detail.mirrors.len(), 1);
    assert_eq!(
        detail.mirrors[0].url,
        "https://kaguragamespatch.com/game-a.zip"
    );
    assert!(detail.text.contains("English Patch"));
    assert_eq!(fake.call_count(), 1);

    // Query variants of the same canonical page share the task's response cache.
    let again = resolve_detail(
        &rule,
        "https://www.kaguragames.com/product/game-a/?utm=1",
        None,
        &mut ctx,
    )
    .unwrap();
    assert_eq!(again.details, outcome.details);
    assert_eq!(fake.call_count(), 1, "same canonical page -> one request");
}

#[test]
fn resolve_detail_rejects_pages_outside_the_rule_hosts() {
    let rule = kagura_cn_rule();
    let fake = Arc::new(FakeFetcher::new());
    let mut ctx = context(&fake);
    let error = resolve_detail(&rule, "https://evil.example/x/", None, &mut ctx).unwrap_err();
    assert_eq!(error.to_string(), "invalid_source_url");
    assert_eq!(fake.call_count(), 0);
}

// ---- 6. source-scoped update / URL dedupe --------------------------------

#[test]
fn update_source_is_source_scoped_and_dedupes_urls_within_one_task() {
    // The call takes only source-level inputs (store, rule, force, one
    // RequestContext, cancel, progress); no installed-game list participates,
    // so the request count cannot grow with the game count.
    let temp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(temp.path()).unwrap();
    let rule = kagura_cn_rule();

    // A wrapper list page refers to the same category twice and loops its
    // `next` link back to itself: the repeated canonical URL is fetched/stored
    // once and does not make the index incomplete.
    const WRAPPER: &str = r#"<html><body>
<a href="/category/patch/">Patch</a>
<a href="/category/patch/?ref=again">Patch Again</a>
<article><h2 class="entry-title"><a href="/article/1/">Article One</a></h2></article>
<a rel="next" href="/">Next</a>
</body></html>"#;
    let fake = Arc::new(FakeFetcher::new());
    fake.push(response(200, WRAPPER, "https://kagurafan.com/"));
    let outcome = run_update(&store, &rule, true, &fake).unwrap();

    assert_eq!(outcome.status.code, "source_refreshed");
    assert_eq!(
        fake.call_count(),
        1,
        "the self-referenced page is fetched once"
    );
    assert_no_detail_or_category_requests(&fake);
    let index = store.load_index("kagura-cn").unwrap().unwrap();
    assert!(index.complete);
    assert_eq!(index.entries.len(), 2, "one category + one article");
    let categories: Vec<_> = index
        .entries
        .iter()
        .filter(|entry| {
            entry
                .step_data
                .as_ref()
                .and_then(|v| v.get("kind"))
                .and_then(|v| v.as_str())
                == Some("category")
        })
        .collect();
    assert_eq!(categories.len(), 1);
    assert_eq!(categories[0].title, "Patch", "first occurrence wins");
}

#[test]
fn fallback_indexer_is_not_globally_indexable() {
    let temp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(temp.path()).unwrap();
    let fake = Arc::new(FakeFetcher::new());
    let error = run_update(&store, &hgamer_rule(), true, &fake).unwrap_err();
    assert_eq!(error.to_string(), "source_not_indexable");
    assert_eq!(fake.call_count(), 0);
    assert!(store.load_index("hgamer").unwrap().is_none());
}
