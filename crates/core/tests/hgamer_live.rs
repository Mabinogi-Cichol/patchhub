//! Opt-in HGamer metadata check; no downloads or persistence.
use patchhub_core::sources::{
    adapters::{self, DiscoverPrevious},
    builtin,
    http::RequestContext,
    model::{QueryContext, SourceRule},
    PARSER_VERSION, QUERY_VERSION,
};
use std::{
    sync::{atomic::AtomicBool, Arc},
    time::Instant,
};

fn run(appid: u32, name: &str) {
    let rule: SourceRule = builtin::default_builtins()
        .into_iter()
        .find(|e| e.rule.id == "hgamer")
        .unwrap()
        .rule;
    let query = QueryContext {
        appid,
        name: name.into(),
        localized_name: None,
        related_dlc: vec![],
        name_hints: vec![],
        legacy_match: false,
        force: true,
        source_context: vec![],
        parser_version: PARSER_VERSION,
        query_version: QUERY_VERSION,
        settings_revision: 1,
        generation: None,
    };
    let mut ctx = RequestContext::new().unwrap();
    let started = Instant::now();
    let result = adapters::source_adapter(&rule, None)
        .unwrap()
        .discover(
            &rule,
            &query,
            &mut ctx,
            &DiscoverPrevious::default(),
            &Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
    println!("appid={appid} elapsed_ms={} requests={} status={} candidates={} identities={} diagnostics={:?}", started.elapsed().as_millis(), ctx.visited.len(), result.status, result.candidates.len(), result.identities.len(), result.diagnostics.iter().map(|d| &d.code).collect::<Vec<_>>());
    for c in result.candidates {
        println!(
            "  appid={:?} basis={:?} title={} mirrors={}",
            c.game_appid,
            c.match_basis,
            c.patch_title,
            c.mirrors.len()
        );
    }
}

#[test]
#[ignore = "live network: verifies server-rendered HGamer search/detail pages"]
fn live_hgamer_discover() {
    run(1_250_180, "Re:從H開始的異世界生活");
    run(1_227_890, "夏日狂想曲：乡间的难忘回忆");
}
