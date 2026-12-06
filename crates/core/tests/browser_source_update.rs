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
const PATCHMOE_HOME: &str = "https://www.patch.moe/";
const PATCHMOE_AGE_GATE: &str = r##"<div class="agecheck">
    <h1>Age Verification</h1><h2>Are you 18 years or older?</h2>
    <a class="css-button-rounded--red" href="?flag=1">YES</a>
    <a class="css-button-rounded--red" href="#" onclick="window.close();">NO</a>
</div>"##;
const KAGURA_PATCH: &str = "https://www.kaguragames.com/patch/";
const KAGURA_CATEGORY: &str = "https://www.kaguragames.com/product-category/patches/patch/";
const KAGURA_PRODUCT: &str = r#"<article class="product type-product">
    <a href="/product/game/"><h2 class="woocommerce-loop-product__title">Game</h2></a>
</article>"#;
const KAGURA_AGE_GATE: &str = r#"<body class="age-restriction"><div class="age-gate__wrapper"><div class="age-gate">
    <form method="post" class="age-gate__form">
        <p class="age-gate__challenge">Are you over 18 years of age?</p>
        <button type="submit" class="age-gate__submit age-gate__submit--yes" name="age_gate[confirm]" value="1">Yes</button>
        <div class="age-gate__errors"></div>
    </form>
</div></div></body>"#;
/// The confirmed page keeps the same markup in an inert template; only the overlay is gone.
const KAGURA_GATE_TEMPLATE: &str = r#"<template id="tmpl-age-gate"><div class="age-gate__wrapper"><div class="age-gate">
    <form method="post" class="age-gate__form">
        <p class="age-gate__challenge">Are you over 18 years of age?</p>
        <button type="submit" class="age-gate__submit age-gate__submit--yes" name="age_gate[confirm]" value="1">Yes</button>
        <div class="age-gate__errors"></div>
    </form>
</div></div></template>"#;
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
fn patchmoe_confirms_age_before_three_language_update_matching_and_zip_resolution() {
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
        let mut age_page = response(URL, "GET", None, PATCHMOE_AGE_GATE);
        age_page.response_url = PATCHMOE_HOME.into();
        let mut ctx = if custom {
            context(vec![age_page.clone()])
        } else {
            context(vec![response(
                URL,
                "GET",
                None,
                "Please wait while your request is being verified",
            )])
        };
        let mut pages = if custom {
            vec![age_page]
        } else {
            vec![
                response(
                    URL,
                    "GET",
                    None,
                    "Please wait while your request is being verified",
                ),
                BrowserResponse {
                    method: "SNAPSHOT".into(),
                    ..age_page
                },
            ]
        };
        let mut confirmed = response(URL, "GET", None, ROOT);
        confirmed.response_url = PATCHMOE_HOME.into();
        pages.push(confirmed);
        for (lang, title) in [
            ("en", "SACRIFICE VILLAINS"),
            ("zh", "SACRIFICE VILLAINS：犧牲惡棍"),
            ("cn", "SACRIFICE VILLAINS：牺牲恶棍"),
        ] {
            pages.push(response(
                PATCHMOE_HOME,
                "POST",
                Some(&format!("lang={lang}")),
                &table(title),
            ));
        }
        ctx.set_browser_transport(Box::new(BrowserFetcher::new(pages)));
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
fn patchmoe_unknown_age_prompt_does_not_confirm_or_publish_an_index() {
    let dir = tempfile::tempdir().unwrap();
    let s = Sources::open(dir.path()).unwrap();
    let rule = rule(&s, "patchmoe");
    let page = "<h1>Age Verification</h1>Are you 18 years or older?";
    let mut ctx = browser_context(vec![response(URL, "GET", None, page)]);

    let result =
        update::update_source(s.store(), &rule, true, &mut ctx, &cancel(), |_| {}).unwrap();
    assert!(!result.complete);
    assert_eq!(result.status.code, "source_age_verification_required");
    assert!(s.store().load_index("patchmoe").unwrap().is_none());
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
fn kagura_overseas_submits_age_gate_before_reading_the_index() {
    let dir = tempfile::tempdir().unwrap();
    let s = Sources::open(dir.path()).unwrap();
    let rule = rule(&s, "kagura-en");
    let mut denied = response(KAGURA_PATCH, "GET", None, "error code: 1010");
    denied.status = 403;
    let mut ctx = context(vec![denied]);
    let after_confirmation = format!("<body>{KAGURA_GATE_TEMPLATE}{KAGURA_PRODUCT}</body>");
    ctx.set_browser_transport(Box::new(BrowserFetcher::new(vec![
        response(KAGURA_PATCH, "GET", None, "正在进行安全验证"),
        response(KAGURA_PATCH, "SNAPSHOT", None, KAGURA_AGE_GATE),
        response(
            KAGURA_PATCH,
            "CLICK",
            Some("form.age-gate__form button.age-gate__submit--yes"),
            KAGURA_AGE_GATE,
        ),
        response(KAGURA_PATCH, "SNAPSHOT", None, &after_confirmation),
        response(KAGURA_CATEGORY, "GET", None, KAGURA_PRODUCT),
    ])));

    let result =
        update::update_source(s.store(), &rule, true, &mut ctx, &cancel(), |_| {}).unwrap();
    assert!(result.complete);
    assert_eq!(result.status.code, "source_refreshed");
    assert_eq!(result.status.entry_count, 1);
}

#[test]
fn kagura_overseas_submits_age_gate_during_one_game_match() {
    let dir = tempfile::tempdir().unwrap();
    let s = Sources::open(dir.path()).unwrap();
    let rule = rule(&s, "kagura-en");
    let mut index_ctx = context(vec![
        response(KAGURA_PATCH, "GET", None, KAGURA_PRODUCT),
        response(KAGURA_CATEGORY, "GET", None, KAGURA_PRODUCT),
    ]);
    assert!(
        update::update_source(s.store(), &rule, true, &mut index_ctx, &cancel(), |_| {})
            .unwrap()
            .complete
    );

    let page = "https://www.kaguragames.com/product/game/";
    let detail = format!(
        r#"<body>{KAGURA_GATE_TEMPLATE}<h1>Game Patch</h1><div id="tab-patch">
        <a href="https://store.steampowered.com/app/42/">Steam</a>
        <a href="https://kaguraserver.com/game.zip">Mirror 1</a>
    </div></body>"#
    );
    let mut denied = response(page, "GET", None, "error code: 1010");
    denied.status = 403;
    let mut ctx = context(vec![denied]);
    ctx.set_browser_transport(Box::new(BrowserFetcher::new(vec![
        response(page, "GET", None, KAGURA_AGE_GATE),
        response(
            page,
            "CLICK",
            Some("form.age-gate__form button.age-gate__submit--yes"),
            KAGURA_AGE_GATE,
        ),
        response(page, "SNAPSHOT", None, &detail),
    ])));
    let game = GameQuery {
        appid: 42,
        name: "Game".into(),
        localized_name: None,
        related_dlc: Vec::new(),
        instance_id: None,
    };
    let results = matching::match_games(
        s.store(),
        &[rule],
        s.registry().overrides(),
        &[game],
        &[],
        false,
        &mut ctx,
        &cancel(),
        500,
        |_| {},
        |_| {},
    )
    .unwrap();
    assert_eq!(results[0].status, GameMatchStatus::PublisherMatch);
    assert_eq!(
        results[0].candidates[0].mirrors[0].url,
        "https://kaguraserver.com/game.zip"
    );
}

#[test]
fn kagura_overseas_reports_unresolved_verification_and_preserves_published_index() {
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

    for (http_page, browser_page, expected) in [
        (
            "<title>Just a moment...</title>",
            None,
            "source_browser_verification_required",
        ),
        (KAGURA_AGE_GATE, None, "source_age_verification_required"),
        (
            "<title>Just a moment...</title>",
            Some("Verify you are human by completing the action below"),
            "source_browser_verification_required",
        ),
    ] {
        let mut ctx = context(vec![response(KAGURA_PATCH, "GET", None, http_page)]);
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
