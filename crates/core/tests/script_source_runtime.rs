//! P2 Lua script runtime entry points, validation, encoding, and cancellation tests.

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

use patchhub_core::sources::{
    adapters::{script, IndexOutcome},
    http::{FakeFetcher, FetchRequest, FetchResponse, Fetcher, RequestContext},
    model::{SourceRole, SourceRule},
    ScriptDescriptor, Sources,
};
use sha2::{Digest, Sha256};

fn rule(code: &str) -> SourceRule {
    SourceRule {
        id: "custom".into(),
        adapter: "lua".into(),
        role: SourceRole::Publisher,
        official_title_match: false,
        priority: 100,
        enabled: true,
        pages: vec!["https://example.com/".into()],
        page_hosts: vec!["example.com".into()],
        download_hosts: vec!["download.example.com".into()],
        script: Some(ScriptDescriptor {
            api_version: 1,
            sha256: format!("{:x}", Sha256::digest(code.as_bytes())),
        }),
    }
}
fn ctx(f: &Arc<FakeFetcher>) -> RequestContext {
    RequestContext::with_settings(Box::new(Arc::clone(f)), Duration::ZERO)
}
fn flag() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}
fn index(code: &str, f: &Arc<FakeFetcher>) -> std::io::Result<IndexOutcome> {
    script::collect_index(&rule(code), code, None, &mut ctx(f), flag(), |_| {})
}

struct CancellingFetcher(Arc<AtomicBool>);
impl Fetcher for CancellingFetcher {
    fn fetch(&self, _: &FetchRequest) -> std::io::Result<FetchResponse> {
        self.0.store(true, Ordering::Relaxed);
        Err(std::io::Error::other("task_cancelled"))
    }
}

#[test]
fn publisher_direct_and_multistep_prototype_execution() {
    // 1. Documented direct-entry publisher example.
    let code = r#"return {
        meta = { name = "Vendor", pages = { "https://vendor.example/list" }, download_hosts = { "downloads.vendor.example" } },
        collect_index = function(ctx, rule)
            local res = ctx.get(rule.pages[1])
            local entries = ctx.array()
            for _, row in ipairs(ctx.html(res.text):select("tr")) do
                local appid, title = tonumber(row:attr("data-appid")), row:select(".title")[1]:text()
                local url = ctx.url_join(res.url, row:select("a[href]")[1]:attr("href"))
                entries[#entries + 1] = { title = title, page = res.url, appid = appid, current_step = 1, total_steps = 1,
                    details = {{ title = title, page = res.url, steam_ids = appid and { appid } or ctx.array(), mirrors = {{ url = url, format = "zip" }}, reported_format = "zip" }} }
            end
            return { entries = entries, complete = true }
        end,
    }"#;
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Sources::open(tmp.path()).unwrap();
    let imp = s.import_script_source(None, 1, code).unwrap();
    let f = Arc::new(FakeFetcher::new());
    f.push(FetchResponse { status: 200, final_url: imp.rule.pages[0].clone(), body: br#"<table><tr data-appid="123"><td class="title">Game</td><td><a href="https://downloads.vendor.example/game.zip">Patch</a></td></tr></table>"#.to_vec(), ..Default::default() });
    let out = script::collect_index(&imp.rule, code, None, &mut ctx(&f), flag(), |_| {}).unwrap();
    assert!(
        out.complete
            && out.entries[0].appid == Some(123)
            && out.entries[0].details[0].mirrors[0].url
                == "https://downloads.vendor.example/game.zip"
    );

    // 2. Imported kagura-en prototype list + detail with host-bound progress.
    let proto = include_str!("fixtures/script-sources/kagura-en-prototype.lua");
    let pid = s.import_script_source(None, 1, proto).unwrap().rule.id;
    let doc = s.get_script_source(&pid).unwrap();
    let pr = s.registry().rules().iter().find(|r| r.id == pid).unwrap();
    let fp = Arc::new(FakeFetcher::new());
    fp.push(FetchResponse {
        status: 200,
        body: include_bytes!("fixtures/script-sources/kagura-en.html").to_vec(),
        final_url: pr.pages[0].clone(),
        ..Default::default()
    });
    let mut prog = Vec::new();
    let found = script::collect_index(pr, &doc.code, None, &mut ctx(&fp), flag(), |e| prog.push(e))
        .unwrap();
    assert!(
        found.complete
            && found.entries.len() == 2
            && prog
                .iter()
                .all(|p| p.source_id == pid && p.entry == "collect_index")
    );
    let fd = Arc::new(FakeFetcher::new());
    fd.push(FetchResponse {
        status: 200,
        body: include_bytes!("fixtures/script-sources/kagura-en-detail.html").to_vec(),
        final_url: found.entries[0].page.clone(),
        ..Default::default()
    });
    let det = script::resolve_detail(
        pr,
        &doc.code,
        &script::DetailStepState {
            title: found.entries[0].title.clone(),
            aliases: vec![],
            page: found.entries[0].page.clone(),
            appid: found.entries[0].appid,
            current_step: 1,
            total_steps: 2,
            step_data: None,
            details: vec![],
        },
        &mut ctx(&fd),
        flag(),
        |_| {},
    )
    .unwrap();
    assert_eq!(
        (
            det.current_step,
            det.total_steps,
            det.details[0].mirrors.len()
        ),
        (2, 2, 4)
    );
    assert!(det.details[0].mirrors.iter().any(|m| m.format == "exe"));
}

#[test]
fn cancellation_aborts_pcall_and_loops() {
    let cancel = flag();
    let mut c = RequestContext::with_settings(
        Box::new(CancellingFetcher(Arc::clone(&cancel))),
        Duration::ZERO,
    );
    let cap = "return {collect_index=function(ctx) pcall(ctx.get,'https://example.com/'); return {complete=true,entries={}} end}";
    assert_eq!(
        script::collect_index(&rule(cap), cap, None, &mut c, cancel, |_| {})
            .unwrap_err()
            .to_string(),
        "task_cancelled"
    );

    for code in ["while true do end", "pcall(function() while true do end end)", "return {collect_index=function() while true do end end}", "return {collect_index=function() string.gsub('x','x',function() while true do pcall(function() while true do end end) end end) end}"] {
        let cancel = flag();
        let wc = Arc::clone(&cancel);
        let th = std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(30)); wc.store(true, Ordering::Relaxed); });
        let res = script::collect_index(&rule(code), code, None, &mut ctx(&Arc::new(FakeFetcher::new())), cancel, |_| {});
        th.join().unwrap();
        assert_eq!(res.unwrap_err().to_string(), "task_cancelled");
    }
}

#[test]
fn rejects_runtime_errors_and_untrusted_urls() {
    let f = Arc::new(FakeFetcher::new());
    for (code, expected) in [
        ("return {", "script_source_syntax_error"),
        ("error('failed')", "script_source_runtime_error"),
        ("return {}", "script_source_contract_error"),
    ] {
        assert!(index(code, &f).unwrap_err().to_string().contains(expected));
    }
    let code = "return {collect_index=function(ctx) ctx.get('https://evil.example/') end}";
    assert!(index(code, &f)
        .unwrap_err()
        .to_string()
        .contains("invalid_discovery_url"));
}
