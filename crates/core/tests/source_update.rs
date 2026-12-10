//! Source index publication, interrupted refresh, and detail URL validation.

use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use patchhub_core::sources::adapters::script::{DetailStepOutcome, DetailStepState};
use patchhub_core::sources::adapters::source_adapter;
use patchhub_core::sources::builtin::default_builtins;
use patchhub_core::sources::http::{FakeFetcher, FetchResponse, RequestContext};
use patchhub_core::sources::model::{GameQuery, SourceRule};
use patchhub_core::sources::store::SourceStore;
use patchhub_core::sources::update::{
    update_source, update_source_with_matches, SourceRefreshEvent, SourceUpdateOutcome,
};
use patchhub_core::sources::Sources;
use serde_json::Value;

const PATCHMOE_FORMS: &str = r#"<html><body><form name="form_zh_cn" method="post" action="/zh"><input type="hidden" name="lang" value="zh-CN"></form><form name="form_en" method="post" action="/en"><input type="hidden" name="lang" value="en"></form></body></html>"#;
const PATCHMOE_INDEX: &str = include_str!("fixtures/sources/patchmoe-index.html");
const ENTRY_SCRIPT: &str = include_str!("fixtures/script-sources/list-entries.lua");

fn ctx(fake: &Arc<FakeFetcher>) -> RequestContext {
    RequestContext::with_settings(Box::new(Arc::clone(fake)), Duration::ZERO)
}

fn resp(status: u16, html: &str, url: &str, etag: Option<&str>) -> FetchResponse {
    FetchResponse {
        status,
        body: html.as_bytes().to_vec(),
        final_url: url.into(),
        etag: etag.map(str::to_string),
        ..FetchResponse::default()
    }
}

fn resolve_detail(
    rule: &SourceRule,
    page: &str,
    step_data: Option<Value>,
    c: &mut RequestContext,
) -> std::io::Result<DetailStepOutcome> {
    let state = DetailStepState {
        title: String::new(),
        aliases: vec![],
        page: page.into(),
        appid: None,
        current_step: 1,
        total_steps: 2,
        step_data,
        details: vec![],
    };
    source_adapter(rule, None)?.resolve_detail(rule, &state, c, &Arc::new(AtomicBool::new(false)))
}

fn rule(id: &str) -> SourceRule {
    default_builtins()
        .into_iter()
        .find(|source| source.rule.id == id)
        .unwrap()
        .rule
}

fn run_update(
    store: &SourceStore,
    rule: &SourceRule,
    force: bool,
    fake: &Arc<FakeFetcher>,
) -> SourceUpdateOutcome {
    update_source(
        store,
        rule,
        force,
        &mut ctx(fake),
        &Arc::new(AtomicBool::new(false)),
        |_| {},
    )
    .unwrap()
}

fn push_patchmoe(fake: &FakeFetcher, html: &str, etag: Option<&str>) {
    fake.push(resp(
        200,
        PATCHMOE_FORMS,
        "https://www.patch.moe/?flag=1",
        etag,
    ));
    fake.push(resp(200, html, "https://www.patch.moe/zh", None));
    fake.push(resp(200, html, "https://www.patch.moe/en", None));
}

fn table_row(title: &str, slug: &str, appid: &str) -> String {
    format!(
        r#"<tr><td>{title}</td><td><a href="https://download.example.com/{slug}.zip">dl</a></td><td>2024/1/2</td><td>en</td><td>{appid}</td></tr>"#
    )
}

#[test]
fn published_index_backfills_subscribed_apps_and_preserves_partial_work() {
    let tmp = tempfile::tempdir().unwrap();
    let mut sources = Sources::open(tmp.path()).unwrap();
    let id = sources
        .import_script_source(None, 1, ENTRY_SCRIPT)
        .unwrap()
        .rule
        .id;
    sources
        .registry_mut()
        .set_game_source(44, &id, false)
        .unwrap();
    let fake = Arc::new(FakeFetcher::new());
    let queue = |slug: &str| {
        let body = format!(
            "<table>{}{}{}</table>",
            table_row("First", &format!("first-{slug}"), "42"),
            table_row("Second", &format!("second-{slug}"), "43"),
            table_row("Unsubscribed", "unsub", "44")
        );
        fake.push(resp(200, &body, "https://example.com/list1", None));
        fake.push(resp(
            200,
            "<table></table>",
            "https://example.com/list2",
            None,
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
        .map(|(i, (appid, name))| GameQuery {
            appid,
            name: name.into(),
            localized_name: None,
            related_dlc: vec![],
            instance_id: Some(format!("f-{i}")),
        })
        .collect())
    };
    let cancel = Arc::new(AtomicBool::new(false));

    queue("v1");
    let first = update_source_with_matches(
        &sources,
        &id,
        true,
        &[],
        &mut ctx(&fake),
        &cancel,
        games,
        |_| {},
    )
    .unwrap();
    assert_eq!(first.affected_appids, [42, 43]);
    assert!(sources.store().load_match(44).unwrap().is_none());
    let rev_43 = sources.store().load_match(43).unwrap().unwrap().sources[&id].index_revision;

    queue("v2");
    let mut pub_rev = None;
    let partial = update_source_with_matches(
        &sources,
        &id,
        true,
        &[],
        &mut ctx(&fake),
        &cancel,
        games,
        |ev| match ev {
            SourceRefreshEvent::Published(p) => pub_rev = Some(p.revision),
            SourceRefreshEvent::Match(m) => {
                assert_eq!(m.appid, 42);
                cancel.store(true, Ordering::Relaxed);
            }
            SourceRefreshEvent::Progress { .. } => {}
        },
    )
    .unwrap();
    assert_eq!(
        (
            pub_rev,
            partial.affected_appids.as_slice(),
            partial.rematch_error.unwrap().code.as_str()
        ),
        (
            Some(partial.published.revision),
            &[42][..],
            "task_cancelled"
        )
    );
    assert_eq!(
        sources.store().load_match(43).unwrap().unwrap().sources[&id].index_revision,
        rev_43
    );
}

#[test]
fn patchmoe_conditional_refresh_preserves_published_entries_on_network_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let store = SourceStore::open(tmp.path()).unwrap();
    let pm = rule("patchmoe");
    let fake = Arc::new(FakeFetcher::new());
    push_patchmoe(&fake, PATCHMOE_INDEX, Some("\"v1\""));
    let first = run_update(&store, &pm, true, &fake);
    assert_eq!(
        (
            first.status.code.as_str(),
            first.revision,
            first.status.entry_count
        ),
        ("source_refreshed", 1, 6)
    );

    let mut index = store.load_index("patchmoe").unwrap().unwrap();
    index.checked_at = 100;
    store.save_index(&index).unwrap();
    fake.push(resp(304, "", "", None));
    let cached = run_update(&store, &pm, false, &fake);
    assert_eq!(
        (cached.status.code.as_str(), cached.revision),
        ("source_not_modified", 1)
    );
    assert!(fake.calls()[3]
        .headers
        .iter()
        .any(|(k, v)| k == "If-None-Match" && v == "\"v1\""));

    let path = store.paths().index("patchmoe");
    let published = fs::read(&path).unwrap();
    for _ in 0..2 {
        fake.push_error("discovery_network_error");
    }
    let failed = run_update(&store, &pm, true, &fake);
    assert_eq!(
        (failed.status.code.as_str(), failed.revision),
        ("source_offline_cached", 1)
    );
    assert_eq!(fs::read(path).unwrap(), published);
}

#[test]
fn kagura_refresh_resumes_pending_page_after_failure_and_cancel() {
    let p1 = r#"<html><body><a href="/category/patch/">Patch Category</a><article><h2 class="entry-title"><a href="/article/1/">Article One</a></h2></article><a rel="next" href="/page/2/">Next</a></body></html>"#;
    let p2 = r#"<html><body><article><h2 class="entry-title"><a href="/article/2/">Article Two</a></h2></article></body></html>"#;
    let cn = rule("kagura-cn");

    // First-ever partial failure -> cancel preserves pending -> resume publishes.
    let t1 = tempfile::tempdir().unwrap();
    let s1 = SourceStore::open(t1.path()).unwrap();
    let f_part = Arc::new(FakeFetcher::new());
    f_part.push(resp(200, p1, "https://kagurafan.com/", None));
    f_part.push_error("discovery_network_error");
    f_part.push_error("discovery_network_error");
    let o_part = run_update(&s1, &cn, true, &f_part);
    assert_eq!(
        (
            o_part.status.code.as_str(),
            o_part.revision,
            o_part.complete
        ),
        ("source_partial", 0, false)
    );
    assert_eq!(
        s1.load_index_progress("kagura-cn")
            .unwrap()
            .unwrap()
            .pending,
        vec!["https://kagurafan.com/page/2/"]
    );

    let f_can = Arc::new(FakeFetcher::new());
    assert_eq!(
        update_source(
            &s1,
            &cn,
            true,
            &mut ctx(&f_can),
            &Arc::new(AtomicBool::new(true)),
            |_| {}
        )
        .unwrap_err()
        .to_string(),
        "task_cancelled"
    );
    assert_eq!(
        s1.load_index_progress("kagura-cn")
            .unwrap()
            .unwrap()
            .entries
            .len(),
        2
    );

    let f_res = Arc::new(FakeFetcher::new());
    f_res.push(resp(200, p2, "https://kagurafan.com/page/2/", None));
    let o_res = run_update(&s1, &cn, true, &f_res);
    assert_eq!(
        (
            o_res.status.code.as_str(),
            o_res.revision,
            o_res.status.entry_count,
            f_res.call_count()
        ),
        ("source_refreshed", 1, 3, 1)
    );
    assert!(s1.load_index_progress("kagura-cn").unwrap().is_none());
}

#[test]
fn detail_rejects_url_outside_source_hosts_before_fetching() {
    let cn = rule("kagura-cn");
    let fake = Arc::new(FakeFetcher::new());
    let error = resolve_detail(&cn, "https://evil.example/x/", None, &mut ctx(&fake)).unwrap_err();
    assert_eq!(error.to_string(), "invalid_source_url");
    assert_eq!(fake.call_count(), 0);
}
