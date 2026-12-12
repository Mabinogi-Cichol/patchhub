use patchhub_core::sources::{
    browser::{BrowserFetcher, BrowserResponse},
    http::RequestContext,
    update, Sources,
};
use std::{
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};

const URL: &str = "https://www.patch.moe/?flag=1";
const HOME: &str = "https://www.patch.moe/";
const CHALLENGE: &str = "Please wait while your request is being verified";
const AGE: &str = r#"<div class="agecheck"><h1>Age Verification</h1>
<h2>Are you 18 years or older?</h2><a href="?flag=1">YES</a></div>"#;
const FORM: &str = r#"<form name="form_en" method="post" action="/">
<input name="lang" value="en"></form>"#;
const TABLE: &str = r#"<table><tr><td class="title">SACRIFICE VILLAINS</td>
<td class="release">2025/1/21</td>
<td class="patch"><a href="https://download.patch.moe/game.zip">DLC</a></td></tr></table>"#;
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
fn rule(s: &Sources) -> patchhub_core::sources::model::SourceRule {
    s.registry()
        .rules()
        .iter()
        .find(|r| r.id == "patchmoe")
        .unwrap()
        .clone()
}
fn context(pages: Vec<BrowserResponse>) -> RequestContext {
    RequestContext::with_settings(Box::new(BrowserFetcher::new(pages)), Duration::ZERO)
}
fn cancel() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}

#[test]
fn browser_age_gate_success_and_verification_errors() {
    let dir = tempfile::tempdir().unwrap();
    let s = Sources::open(dir.path()).unwrap();
    let mut c = context(vec![response(URL, "GET", None, CHALLENGE)]);
    c.set_browser_transport(Box::new(BrowserFetcher::new(vec![
        response(URL, "GET", None, CHALLENGE),
        BrowserResponse {
            method: "SNAPSHOT".into(),
            response_url: HOME.into(),
            ..response(URL, "GET", None, AGE)
        },
        BrowserResponse {
            response_url: HOME.into(),
            ..response(URL, "GET", None, FORM)
        },
        response(HOME, "POST", Some("lang=en"), TABLE),
    ])));
    let r = rule(&s);
    let out = update::update_source(s.store(), &r, true, &mut c, &cancel(), |_| {}).unwrap();
    assert!(out.complete && out.status.entry_count == 1);

    for (body, code) in [
        (
            "<h1>Age Verification</h1>Are you 18 years or older?",
            "source_age_verification_required",
        ),
        (
            "Please wait while your request is being verified",
            "source_browser_verification_required",
        ),
    ] {
        let d = tempfile::tempdir().unwrap();
        let src = Sources::open(d.path()).unwrap();
        let mut ctx = context(vec![response(URL, "GET", None, body)]);
        let result =
            update::update_source(src.store(), &rule(&src), true, &mut ctx, &cancel(), |_| {})
                .unwrap();
        assert!(!result.complete);
        assert_eq!(result.status.code, code);
        assert!(src.store().load_index("patchmoe").unwrap().is_none());
    }
}

#[test]
fn browser_capture_with_different_form_body_is_not_published() {
    let dir = tempfile::tempdir().unwrap();
    let sources = Sources::open(dir.path()).unwrap();
    let mut context = context(vec![response(URL, "GET", None, CHALLENGE)]);
    context.set_browser_transport(Box::new(BrowserFetcher::new(vec![
        BrowserResponse {
            response_url: HOME.into(),
            ..response(URL, "GET", None, FORM)
        },
        response(HOME, "POST", Some("lang=wrong"), TABLE),
    ])));
    let outcome = update::update_source(
        sources.store(),
        &rule(&sources),
        true,
        &mut context,
        &cancel(),
        |_| {},
    )
    .unwrap();
    assert!(!outcome.complete);
    assert!(sources.store().load_index("patchmoe").unwrap().is_none());
}
