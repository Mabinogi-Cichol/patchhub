use patchhub_core::{
    installer::resolve,
    sources::{
        browser::{BrowserFetcher, BrowserResponse},
        http::RequestContext,
        matching,
        model::*,
        update, Sources,
    },
};
use std::{
    fs,
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};

const URL: &str = "https://www.patch.moe/?flag=1";
const KAGURA_PATCH: &str = "https://www.kaguragames.com/patch/";
const KAGURA_CATEGORY: &str = "https://www.kaguragames.com/product-category/patches/patch/";
const KAGURA_PRODUCT: &str = r#"<article class="product type-product">
    <a href="/product/game/"><h2 class="woocommerce-loop-product__title">Game</h2></a>
</article>"#;
const ROOT: &str = r#"<form name="form_en" method="post" action="/"><input name="lang" value="en"></form>
<form name="form_zh_tw" method="post" action="/"><input name="lang" value="zh"></form>
<form name="form_zh_cn" method="post" action="/"><input name="lang" value="cn"></form>"#;
fn response(url: &str, method: &str, body: Option<&str>, text: &str) -> BrowserResponse {
    BrowserResponse {
        url: url.into(),
        method: method.into(),
        body: body.map(Into::into),
        response_url: url.into(),
        status: 200,
        text: text.into(),
    }
}
fn table(title: &str) -> String {
    format!(
        r#"<table><tr><td class="title">{title}</td><td class="release">2025/1/21</td><td class="patch"><a href="https://download.patch.moe/SACRIFICE_VILLAINS_Patch.zip">DLC</a></td></tr></table>"#
    )
}
fn context(pages: Vec<BrowserResponse>) -> RequestContext {
    RequestContext::with_settings(Box::new(BrowserFetcher::new(pages)), Duration::ZERO)
}
fn browser_context(pages: Vec<BrowserResponse>) -> RequestContext {
    let mut ctx = context(vec![response(
        URL,
        "GET",
        None,
        "Please wait while your request is being verified",
    )]);
    ctx.set_browser_transport(Box::new(BrowserFetcher::new(pages)));
    ctx
}
fn rule(s: &Sources, id: &str) -> SourceRule {
    s.registry()
        .rules()
        .iter()
        .find(|r| r.id == id)
        .unwrap()
        .clone()
}
fn cancel() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}

#[test]
fn captured_three_language_pages_use_real_lua_update_matching_and_zip_resolution() {
    for custom in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Sources::open(dir.path()).unwrap();
        let rule = if custom {
            let document = s.get_script_source("patchmoe").unwrap();
            s.import_script_source(None, 1, &document.code)
                .unwrap()
                .rule
        } else {
            rule(&s, "patchmoe")
        };
        let source_id = rule.id.clone();
        let mut pages = vec![
            response(
                URL,
                "GET",
                None,
                "Please wait while your request is being verified",
            ),
            response(URL, "SNAPSHOT", None, ROOT),
        ];
        for (lang, title) in [
            ("en", "SACRIFICE VILLAINS"),
            ("zh", "SACRIFICE VILLAINS：犧牲惡棍"),
            ("cn", "SACRIFICE VILLAINS：牺牲恶棍"),
        ] {
            pages.push(response(
                "https://www.patch.moe/",
                "POST",
                Some(&format!("lang={lang}")),
                &table(title),
            ));
        }
        let mut ctx = browser_context(pages);
        let result =
            update::update_source(s.store(), &rule, true, &mut ctx, &cancel(), |_| {}).unwrap();
        assert!(result.complete);
        assert_eq!(result.status.entry_count, 1);
        let game = GameQuery {
            appid: 3137110,
            name: "SACRIFICE VILLAINS".into(),
            localized_name: Some("SACRIFICE VILLAINS：牺牲恶棍".into()),
            related_dlc: Vec::new(),
            instance_id: None,
        };
        let matches = matching::match_games(
            s.store(),
            &[rule],
            s.registry().overrides(),
            std::slice::from_ref(&game),
            &[],
            false,
            &mut ctx,
            &cancel(),
            500,
            |_| {},
            |_| {},
        )
        .unwrap();
        assert_eq!(matches[0].candidates.len(), 1);
        assert_eq!(matches[0].status, GameMatchStatus::PublisherMatch);
        assert_eq!(
            matches[0].candidates[0].match_basis,
            MatchBasis::OfficialTitle
        );
        let reopened = Sources::open(dir.path()).unwrap();
        let candidate = reopened
            .registry()
            .dynamic_zip_candidates(&game)
            .into_iter()
            .next()
            .unwrap();
        assert_eq!(candidate.source_id, source_id);
        let selection = resolve::zip_selection_id(&candidate).unwrap();
        let resolved = resolve::resolve_zip(reopened.registry(), &game, &selection).unwrap();
        assert_eq!(
            resolved.download_url,
            "https://download.patch.moe/SACRIFICE_VILLAINS_Patch.zip"
        );
    }
}

#[test]
fn verification_and_age_pages_record_attempt_without_publishing_empty_index() {
    for (text,code) in [("<title>One moment, please...</title>Please wait while your request is being verified...","source_browser_verification_required"),
        ("<h1>Age Verification</h1>Are you 18 years or older?","source_age_verification_required")] {
        let dir=tempfile::tempdir().unwrap();let s=Sources::open(dir.path()).unwrap();let rule=rule(&s, "patchmoe");
        let result=update::update_source(s.store(),&rule,true,&mut context(vec![response(URL,"GET",None,text)]),&cancel(),|_|{}).unwrap();
        assert!(!result.complete);assert_eq!(result.status.code,code);assert!(result.status.checked_at>0);
        assert!(s.store().load_index("patchmoe").unwrap().is_none());
        let reopened=Sources::open(dir.path()).unwrap();
        let summary=reopened.registry().list_sources().into_iter().find(|v|v.rule.id=="patchmoe").unwrap();
        assert_eq!(summary.status,code);assert!(summary.checked_at.is_some());assert_eq!(summary.entry_count,0);
    }
}

#[test]
fn browser_response_must_match_lua_request() {
    let dir = tempfile::tempdir().unwrap();
    let s = Sources::open(dir.path()).unwrap();
    let rule = rule(&s, "patchmoe");
    let pages = vec![
        response(URL, "GET", None, ROOT),
        response(
            "https://www.patch.moe/",
            "POST",
            Some("lang=wrong"),
            &table("Other Game"),
        ),
    ];
    let result = update::update_source(
        s.store(),
        &rule,
        true,
        &mut browser_context(pages),
        &cancel(),
        |_| {},
    )
    .unwrap();
    assert!(!result.complete);
    assert!(s.store().load_index("patchmoe").unwrap().is_none());
}

#[test]
fn kagura_overseas_resumes_index_in_same_browser_after_security_page() {
    let dir = tempfile::tempdir().unwrap();
    let s = Sources::open(dir.path()).unwrap();
    let rule = rule(&s, "kagura-en");
    let mut denied = response(KAGURA_PATCH, "GET", None, "error code: 1010");
    denied.status = 403;
    let mut ctx = context(vec![denied]);
    ctx.set_browser_transport(Box::new(BrowserFetcher::new(vec![
        response(KAGURA_PATCH, "GET", None, "正在进行安全验证"),
        response(KAGURA_PATCH, "SNAPSHOT", None, KAGURA_PRODUCT),
        response(KAGURA_CATEGORY, "GET", None, KAGURA_PRODUCT),
    ])));

    let result =
        update::update_source(s.store(), &rule, true, &mut ctx, &cancel(), |_| {}).unwrap();
    assert!(result.complete);
    assert_eq!(result.status.code, "source_refreshed");
    assert_eq!(result.status.entry_count, 1);
}

#[test]
fn kagura_overseas_reports_verification_prompts_and_preserves_published_index() {
    let dir = tempfile::tempdir().unwrap();
    let s = Sources::open(dir.path()).unwrap();
    let rule = rule(&s, "kagura-en");
    let mut ctx = context(vec![
        response(KAGURA_PATCH, "GET", None, KAGURA_PRODUCT),
        response(KAGURA_CATEGORY, "GET", None, KAGURA_PRODUCT),
    ]);
    assert!(
        update::update_source(s.store(), &rule, true, &mut ctx, &cancel(), |_| {})
            .unwrap()
            .complete
    );
    let published = fs::read(s.store().paths().index(&rule.id)).unwrap();

    for (browser_page, expected) in [
        (None, "source_browser_verification_required"),
        (
            Some("Are you over 18 years of age?"),
            "source_age_verification_required",
        ),
        (
            Some("Verify you are human by completing the action below"),
            "source_browser_verification_required",
        ),
    ] {
        let mut ctx = context(vec![response(
            KAGURA_PATCH,
            "GET",
            None,
            "<title>Just a moment...</title>",
        )]);
        if let Some(page) = browser_page {
            ctx.set_browser_transport(Box::new(BrowserFetcher::new(vec![response(
                KAGURA_PATCH,
                "GET",
                None,
                page,
            )])));
        }
        let result =
            update::update_source(s.store(), &rule, true, &mut ctx, &cancel(), |_| {}).unwrap();
        assert_eq!(result.status.code, expected);
        assert_eq!(
            fs::read(s.store().paths().index(&rule.id)).unwrap(),
            published
        );
    }
}
