use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use patchhub_core::sources::builtin::default_builtins;
use patchhub_core::sources::http::{
    FakeFetcher, FetchRequest, FetchResponse, Fetcher, RequestContext,
};
use patchhub_core::sources::matching::{game_match_summary, match_games, rematch_game};
use patchhub_core::sources::model::{GameMatchStatus, GameQuery, Overrides, SourceRule};
use patchhub_core::sources::snapshot::SourceSnapshot;
use patchhub_core::sources::store::SourceStore;
use patchhub_core::sources::update::update_source;

const ROOT: &str = "https://kagurafan.com/";
const PAGE: &str = "https://kagurafan.com/article/game/";
const LIST: &str =
    r#"<article><h2 class="entry-title"><a href="/article/game/">Game</a></h2></article>"#;
const DETAIL: &str = r#"<article><h1 class="entry-title">Game</h1><div class="entry-content">
<p>中文 补丁 v1.2.3 ZIP</p><a href="https://store.steampowered.com/app/42/Game/">Steam</a>
<a href="https://kaguraserver.com/42.zip">下载 Mirror 1</a></div></article>"#;

fn rule() -> SourceRule {
    default_builtins()
        .into_iter()
        .find(|source| source.rule.id == "kagura-cn")
        .unwrap()
        .rule
}

fn response(url: &str, body: &str) -> FetchResponse {
    FetchResponse {
        status: 200,
        body: body.as_bytes().to_vec(),
        final_url: url.into(),
        ..FetchResponse::default()
    }
}

struct DuringRequest<F>(Arc<FakeFetcher>, F);

impl<F: Fn() + Send + Sync> Fetcher for DuringRequest<F> {
    fn fetch(&self, request: &FetchRequest) -> std::io::Result<FetchResponse> {
        let response = self.0.fetch(request)?;
        (self.1)();
        Ok(response)
    }
}

#[test]
fn published_list_drives_matching_and_unsubscribe_discards_inflight_result() {
    let root = tempfile::tempdir().unwrap();
    let store = Arc::new(SourceStore::open(root.path()).unwrap());
    let rules = [rule()];
    let game = GameQuery {
        appid: 42,
        name: "Game".into(),
        localized_name: None,
        related_dlc: vec![],
        instance_id: None,
    };
    let fake = Arc::new(FakeFetcher::new());
    let cancel = Arc::new(AtomicBool::new(false));
    let overrides = Overrides::default();
    let mut context = RequestContext::with_settings(Box::new(Arc::clone(&fake)), Duration::ZERO);
    fake.push(response(ROOT, LIST));
    let update = update_source(&store, &rules[0], true, &mut context, &cancel, |_| {}).unwrap();
    assert_eq!(update.revision, 1);
    assert_eq!(fake.calls()[0].url, ROOT);
    assert_eq!(fake.call_count(), 1);

    let index_path = store.paths().index("kagura-cn");
    let index = fs::read(&index_path).unwrap();
    fake.push(response(PAGE, DETAIL));
    let matched = match_games(
        &store,
        &rules,
        &overrides,
        std::slice::from_ref(&game),
        &[],
        false,
        &mut context,
        &cancel,
        200,
        |_| {},
        |_| {},
    )
    .unwrap();
    assert_eq!(matched[0].status, GameMatchStatus::PublisherMatch);
    assert_eq!(fake.calls()[1].url, PAGE);

    let record_path = store.paths().matches(42);
    let record = fs::read(&record_path).unwrap();
    let snapshot = SourceSnapshot::load(root.path(), std::slice::from_ref(&game), 300)
        .unwrap()
        .unwrap();
    assert_eq!(snapshot.now_unix(), 300);
    assert_eq!(
        game_match_summary(&store, 42).status,
        GameMatchStatus::PublisherMatch
    );
    assert_eq!(fs::read(&record_path).unwrap(), record);

    let changed = Arc::clone(&store);
    let fake = Arc::new(FakeFetcher::new());
    fake.push(response(PAGE, DETAIL));
    let mut context = RequestContext::with_settings(
        Box::new(DuringRequest(fake, move || {
            changed
                .update_settings(|settings| {
                    settings
                        .games
                        .entry("42".into())
                        .or_default()
                        .insert("kagura-cn".into(), false);
                    Ok(())
                })
                .unwrap();
        })),
        Duration::ZERO,
    );
    let rematched = rematch_game(
        &store,
        &rules,
        &overrides,
        &game,
        &[],
        &mut context,
        &cancel,
        400,
        |_| {},
    )
    .unwrap();
    assert_eq!(rematched.status, GameMatchStatus::Pending);
    assert!(rematched.candidates.is_empty());
    assert_eq!(fs::read(record_path).unwrap(), record);
    assert_eq!(fs::read(index_path).unwrap(), index);
}

#[test]
fn cancelling_refresh_preserves_the_published_index() {
    let root = tempfile::tempdir().unwrap();
    let store = SourceStore::open(root.path()).unwrap();
    let rule = rule();
    let fake = Arc::new(FakeFetcher::new());
    fake.push(response(ROOT, LIST));
    let mut context = RequestContext::with_settings(Box::new(fake), Duration::ZERO);
    let cancel = Arc::new(AtomicBool::new(false));
    update_source(&store, &rule, true, &mut context, &cancel, |_| {}).unwrap();
    let index_path = store.paths().index(&rule.id);
    let before = fs::read(&index_path).unwrap();

    let fake = Arc::new(FakeFetcher::new());
    fake.push(response(
        ROOT,
        &format!("{LIST}<a rel='next' href='/page/2/'>Next</a>"),
    ));
    let flag = Arc::clone(&cancel);
    let mut context = RequestContext::with_settings(
        Box::new(DuringRequest(fake, move || {
            flag.store(true, Ordering::SeqCst);
        })),
        Duration::ZERO,
    );
    let error = update_source(&store, &rule, true, &mut context, &cancel, |_| {}).unwrap_err();
    assert_eq!(error.to_string(), "task_cancelled");
    assert_eq!(fs::read(index_path).unwrap(), before);
    assert!(store.load_index_progress(&rule.id).unwrap().is_none());
}
