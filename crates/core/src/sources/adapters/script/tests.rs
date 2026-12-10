use crate::{
    operation,
    sources::{
        adapters::script as runtime,
        builtin::default_builtins,
        http::{FakeFetcher, FetchRequest, FetchResponse, Fetcher, RequestContext},
        model::{SourceDetail, SourceIndexEntry, SourceRule},
    },
};
use mlua::{chunk::ChunkMode, HookTriggers, VmState};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value as Json};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc,
    },
    time::Duration,
};

const CODE: &str =
    include_str!("../../../../tests/fixtures/script-sources/kagura-en-prototype.lua");
const LIST: &str = include_str!("../../../../tests/fixtures/script-sources/kagura-en.html");
const CATEGORY: &str =
    include_str!("../../../../tests/fixtures/script-sources/kagura-en-category.html");
const DETAIL: &str =
    include_str!("../../../../tests/fixtures/script-sources/kagura-en-detail.html");
const DETAIL_URL: &str = "https://www.kaguragames.com/product/sacrifice-sanctuary-the-ritual-maidens-life-with-monsters-patch/";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IndexOutput {
    entries: Vec<SourceIndexEntry>,
    pending: Vec<String>,
    complete: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DetailStepOutput {
    current_step: u32,
    total_steps: u32,
    #[serde(default)]
    step_data: Option<Json>,
    #[serde(default)]
    details: Vec<SourceDetail>,
}

fn invoke<T: DeserializeOwned>(
    code: &str,
    entry: &str,
    rule: &SourceRule,
    input: &Json,
    ctx: &mut RequestContext,
    cancel: Arc<AtomicBool>,
    progress: &mut Vec<String>,
) -> mlua::Result<runtime::Invocation<T>> {
    runtime::execute(
        code,
        entry,
        rule,
        std::slice::from_ref(input),
        ctx,
        cancel,
        |m| progress.push(m.to_owned()),
        &std::cell::Cell::new("script_source_runtime_error"),
    )
}

fn rule() -> SourceRule {
    default_builtins()
        .into_iter()
        .find(|e| e.rule.id == "kagura-en")
        .unwrap()
        .rule
}

fn resp(html: &str, url: &str) -> FetchResponse {
    FetchResponse {
        status: 200,
        body: html.as_bytes().to_vec(),
        final_url: url.into(),
        ..Default::default()
    }
}

fn ctx(fake: &Arc<FakeFetcher>) -> RequestContext {
    RequestContext::with_settings(Box::new(Arc::clone(fake)), Duration::ZERO)
}

fn run_lua(code: &str, input: Json, fake: &Arc<FakeFetcher>) -> mlua::Result<Json> {
    invoke(
        code,
        "run",
        &rule(),
        &input,
        &mut ctx(fake),
        Arc::new(AtomicBool::new(false)),
        &mut Vec::new(),
    )
    .map(|r| r.value)
}

fn detail_state(page: &str) -> Json {
    json!({"title": "Sacrifice Sanctuary - The Ritual Maiden's Life With Monsters Patch", "aliases": [], "page": page, "appid": null, "current_step": 1, "total_steps": 2, "step_data": null, "details": []})
}

#[test]
fn recorded_list_pagination_and_multi_root() {
    let mut r = rule();
    r.pages.truncate(1);
    let fake = Arc::new(FakeFetcher::new());
    fake.push(resp(LIST, &r.pages[0]));
    let mut progress = Vec::new();
    let actual = invoke::<IndexOutput>(
        CODE,
        "collect_index",
        &r,
        &Json::Null,
        &mut ctx(&fake),
        Arc::new(AtomicBool::new(false)),
        &mut progress,
    )
    .unwrap();
    let expected: Vec<SourceIndexEntry> = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/script-sources/kagura-en-index-baseline.json"
    ))
    .unwrap();
    assert_eq!(actual.value.entries, expected);
    assert!(actual.value.complete && actual.value.pending.is_empty() && actual.lua_bytes > 0);
    assert_eq!((fake.call_count(), progress), (1, r.pages));

    // Pagination failure
    let mut r2 = rule();
    r2.pages.remove(0);
    let fake = Arc::new(FakeFetcher::new());
    fake.push(resp(CATEGORY, &r2.pages[0]));
    fake.push_error("fixture_next_page_unavailable");
    fake.push_error("fixture_next_page_unavailable");
    let err = invoke::<IndexOutput>(
        CODE,
        "collect_index",
        &r2,
        &Json::Null,
        &mut ctx(&fake),
        Arc::new(AtomicBool::new(false)),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("fixture_next_page_unavailable"));
    assert_eq!(
        fake.calls().last().unwrap().url,
        "https://www.kaguragames.com/product-category/patches/patch/page/2/"
    );

    // Multi-root + synthetic terminal page
    let r3 = rule();
    let fake = Arc::new(FakeFetcher::new());
    fake.push(resp(LIST, &r3.pages[0]));
    fake.push(resp(CATEGORY, &r3.pages[1]));
    fake.push(resp(
        LIST,
        "https://www.kaguragames.com/product-category/patches/patch/page/2/",
    ));
    let res = invoke::<IndexOutput>(
        CODE,
        "collect_index",
        &r3,
        &Json::Null,
        &mut ctx(&fake),
        Arc::new(AtomicBool::new(false)),
        &mut Vec::new(),
    )
    .unwrap()
    .value;
    assert!(
        res.complete && res.pending.is_empty() && res.entries.len() == 2 && fake.call_count() == 3
    );
}

#[test]
fn recorded_and_synthetic_detail_extraction() {
    let fake = Arc::new(FakeFetcher::new());
    fake.push(resp(DETAIL, DETAIL_URL));
    let actual = invoke::<DetailStepOutput>(
        CODE,
        "resolve_detail",
        &rule(),
        &detail_state(DETAIL_URL),
        &mut ctx(&fake),
        Arc::new(AtomicBool::new(false)),
        &mut Vec::new(),
    )
    .unwrap()
    .value;
    let expected: SourceDetail = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/script-sources/kagura-en-detail-baseline.json"
    ))
    .unwrap();
    assert_eq!(
        (actual.current_step, actual.total_steps, actual.step_data),
        (2, 2, None)
    );
    assert_eq!(actual.details, vec![expected]);
    assert!(actual.details[0].mirrors.len() == 4 && actual.details[0].steam_ids.is_empty());

    let html = DETAIL.replace(
        "</div>",
        "<a href=\"https://store.steampowered.com/app/4294967295/\">Steam</a></div>",
    );
    let fake = Arc::new(FakeFetcher::new());
    fake.push(resp(&html, DETAIL_URL));
    let out = invoke::<DetailStepOutput>(
        CODE,
        "resolve_detail",
        &rule(),
        &detail_state(DETAIL_URL),
        &mut ctx(&fake),
        Arc::new(AtomicBool::new(false)),
        &mut Vec::new(),
    )
    .unwrap()
    .value;
    assert_eq!(out.details[0].steam_ids, [u32::MAX]);
}

#[test]
fn sandbox_env_syntax_dom_roundtrip_and_isolation() {
    let fake = Arc::new(FakeFetcher::new());
    let check = |b: &[u8]| {
        crate::sources::script::validate_code("prototype", 1, b)
            .map(|_| ())
            .map_err(mlua::Error::external)
    };
    check(b"while true do end").unwrap();
    check(b"error('no exec')").unwrap();
    assert!(check(b"return {").is_err());
    let bin = runtime::vm()
        .unwrap()
        .load("return {}")
        .into_function()
        .unwrap()
        .dump(false);
    assert!(check(&bin).is_err());

    assert_eq!(run_lua(r#"return { run = function()
        for _, k in ipairs({"io","os","package","debug","ffi","require","dofile","loadfile","load","coroutine","collectgarbage","print"}) do assert(_G[k] == nil, k) end
        assert(string.dump == nil and _VERSION == "Lua 5.4")
        local ok, a, b = pcall(function(x) return x, 2 end, '中文')
        assert(ok and a == '中文' and b == 2)
        local f1, m1 = pcall(function() error('ordinary failure') end)
        assert(not f1 and tostring(m1):find('ordinary failure', 1, true))
        local f2, h2 = xpcall(function(x) error(x) end, function(e) return 'handled:' .. tostring(e) end, 'boom')
        assert(not f2 and h2:find('handled:', 1, true))
        return true
    end }"#, Json::Null, &fake).unwrap(), true);

    assert_eq!(run_lua(r#"return { run = function(ctx)
        local c = ctx.html('<div data-x="one"><b>中文 &amp; text</b></div>'):select('b')[1]
        local o = ctx.html('<div data-x="two"><b>wrong</b></div>'):select('b')[1]
        local keep = {} for i = 1, 2000 do keep[i] = {i, i} end
        assert(c:text() == '中文 & text' and c:parent():attr('data-x') == 'one' and o:parent():attr('data-x') == 'two' and c:attr('absent') == nil)
        return ctx.url_join('https://www.kaguragames.com/catalog/', '../product/a/?x=1')
    end }"#, Json::Null, &fake).unwrap(), "https://www.kaguragames.com/product/a/?x=1");

    let input = json!({"empty": [], "object": {}, "null": null, "text": "中文🎮", "appid": u32::MAX, "integer": i64::MAX, "fraction": 1.25});
    assert_eq!(run_lua(r#"return { run = function(ctx, _, input)
        assert(input.null == ctx.null and ctx.json_encode(ctx.array()) == '[]' and ctx.json_encode({}) == '{}')
        return ctx.json_decode(ctx.json_encode(input))
    end }"#, input.clone(), &fake).unwrap(), input);

    let counter = "local count = 0; return {run=function() count=count+1; return count end}";
    assert_eq!(run_lua(counter, Json::Null, &fake).unwrap(), 1);
    assert_eq!(run_lua(counter, Json::Null, &fake).unwrap(), 1);

    let lua = runtime::vm().unwrap();
    let mut c = ctx(&fake);
    let func = lua
        .scope(|s| {
            s.create_function_mut(|_, ()| {
                c.fetch("https://www.kaguragames.com/", &rule().page_hosts)
                    .map(|r| r.status)
                    .map_err(mlua::Error::external)
            })
        })
        .unwrap();
    assert!(func.call::<u16>(()).is_err() && fake.call_count() == 0);
}

#[test]
fn malformed_values_css_and_script_errors_are_explicit() {
    let fake = Arc::new(FakeFetcher::new());
    for (code, expected) in [
        (
            "return {run = function() error('broken parser') end}",
            "broken parser",
        ),
        (
            "return {run = function(ctx) return ctx.html(''):select('[') end}",
            "invalid CSS selector",
        ),
        (
            "return {run = function(ctx) return ctx.json_encode({1, a=2}) end}",
            "mixed script table",
        ),
        (
            "return {run = function(ctx) return ctx.json_encode({[1]=1, [3]=3}) end}",
            "sparse script array",
        ),
        (
            "return {run = function(ctx) local t={} t.t=t return ctx.json_encode(t) end}",
            "recursive script table",
        ),
        (
            "return {run = function(ctx) return ctx.json_decode('18446744073709551615') end}",
            "signed 64-bit range",
        ),
        (
            "return {run = function() return math.huge end}",
            "non-finite script number",
        ),
        ("return {}", "function"),
        ("return 1", "module must return a table"),
    ] {
        let err = run_lua(code, Json::Null, &fake).unwrap_err();
        assert!(
            err.to_string().contains(expected),
            "expected {expected}: {err}"
        );
    }
    let err = invoke::<DetailStepOutput>(
        "return {resolve_detail=function() return {current_step=2,total_steps=2,details={{title='X',page='https://www.kaguragames.com/x/',steam_ids={'bad'}}}} end}",
        "resolve_detail", &rule(), &detail_state(DETAIL_URL), &mut ctx(&fake), Arc::new(AtomicBool::new(false)), &mut Vec::new(),
    ).unwrap_err();
    assert!(err.to_string().contains("invalid type") || err.to_string().contains("missing field"));
}

#[test]
fn network_policy_and_real_transport_cookies() {
    let fake = Arc::new(FakeFetcher::new());
    fake.push(resp("form", "https://www.kaguragames.com/"));
    fake.push(FetchResponse {
        status: 302,
        location: Some("/done".into()),
        ..Default::default()
    });
    fake.push(resp("完成", "https://www.kaguragames.com/done"));
    let res = run_lua(r#"return {run=function(ctx)
        assert(ctx.get('https://www.kaguragames.com/').text == 'form')
        return ctx.form('https://www.kaguragames.com/select', {{'lang', '简体 中文'}, {'lang', 'en'}}).text
    end}"#, Json::Null, &fake).unwrap();
    assert_eq!(res, "完成");
    let calls = fake.calls();
    assert_eq!(
        (calls[1].method.as_str(), calls[2].method.as_str()),
        ("POST", "GET")
    );
    assert_eq!(
        calls[1].body.as_deref(),
        Some(b"lang=%E7%AE%80%E4%BD%93+%E4%B8%AD%E6%96%87&lang=en".as_slice())
    );

    let fake2 = Arc::new(FakeFetcher::new());
    assert!(run_lua(
        "return {run=function(ctx) return ctx.get('https://example.com/') end}",
        Json::Null,
        &fake2
    )
    .unwrap_err()
    .to_string()
    .contains("invalid_discovery_url"));
    assert_eq!(fake2.call_count(), 0);
    fake2.push(FetchResponse {
        status: 302,
        location: Some("https://example.com/".into()),
        ..Default::default()
    });
    assert!(
        run_lua(
            "return {run=function(ctx) return ctx.get('https://www.kaguragames.com/') end}",
            Json::Null,
            &fake2
        )
        .is_err()
            && fake2.call_count() == 1
    );

    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
    };
    struct Loopback(crate::sources::http::ReqwestFetcher, String);
    impl Fetcher for Loopback {
        fn fetch(&self, req: &FetchRequest) -> std::io::Result<FetchResponse> {
            let mut local = req.clone();
            local.url.clone_from(&self.1);
            self.0.fetch(&local)
        }
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        ["HTTP/1.1 200 OK\r\nSet-Cookie: lang=zh; Path=/\r\nContent-Length: 4\r\nConnection: close\r\n\r\nform",
         "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"].into_iter().map(|r| {
            let (mut sock, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(&mut sock);
            let (mut hdrs, mut len) = (String::new(), 0);
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" { break; }
                if let Some((n, v)) = line.split_once(':') {
                    if n.eq_ignore_ascii_case("content-length") { len = v.trim().parse().unwrap(); }
                }
                hdrs.push_str(&line.to_ascii_lowercase());
            }
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            sock.write_all(r.as_bytes()).unwrap();
            (hdrs, body)
        }).collect::<Vec<_>>()
    });
    let mut c = RequestContext::with_settings(
        Box::new(Loopback(
            crate::sources::http::ReqwestFetcher::new().unwrap(),
            url,
        )),
        Duration::ZERO,
    );
    let res = invoke::<Json>(r#"return {run=function(ctx) assert(ctx.get('https://www.kaguragames.com/').text == 'form') return ctx.form('https://www.kaguragames.com/select', {{'lang', '简体 中文~'}, {'lang', 'en'}}).text end}"#, "run", &rule(), &Json::Null, &mut c, Arc::new(AtomicBool::new(false)), &mut Vec::new()).unwrap();
    assert_eq!(res.value, "ok");
    let reqs = server.join().unwrap();
    assert!(reqs[1].0.contains("cookie: lang=zh"));
    assert_eq!(
        url::form_urlencoded::parse(&reqs[1].1)
            .into_owned()
            .collect::<Vec<_>>(),
        [
            ("lang".into(), "简体 中文~".into()),
            ("lang".into(), "en".into())
        ]
    );
}

#[test]
fn cancellation_and_browser_chaining() {
    let cancel_chunk = |code: &str| {
        let (lua, flag, samples) = (
            runtime::vm().unwrap(),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicUsize::new(0)),
        );
        let (tx, rx) = mpsc::channel();
        let wf = Arc::clone(&flag);
        let w = std::thread::spawn(move || {
            rx.recv().unwrap();
            wf.store(true, Ordering::Relaxed);
        });
        let (obs, cf) = (Arc::clone(&samples), Arc::clone(&flag));
        lua.set_global_hook(
            HookTriggers::new().every_nth_instruction(10_000),
            move |_, _| {
                if obs.fetch_add(1, Ordering::Relaxed) == 0 {
                    tx.send(()).unwrap();
                }
                if cf.load(Ordering::Relaxed) {
                    Err(mlua::Error::runtime("task_cancelled"))
                } else {
                    Ok(VmState::Continue)
                }
            },
        )
        .unwrap();
        let chunk = lua
            .load(code)
            .set_mode(ChunkMode::Text)
            .set_environment(runtime::environment(&lua, &flag).unwrap())
            .into_function()
            .unwrap();
        let err = operation::with_cancel(Arc::clone(&flag), || runtime::call(chunk, (), &flag))
            .unwrap_err();
        w.join().unwrap();
        assert!(samples.load(Ordering::Relaxed) > 0 && err.to_string().contains("task_cancelled"));
    };
    for code in [
        "while true do end",
        "pcall(function() while true do end end)",
        "while true do pcall(function() while true do end end) end",
        "xpcall(function() while true do end end, function(e) return e end)",
        "string.gsub('x', 'x', function() while true do pcall(function() while true do end end) end end)",
        "table.sort({3,2,1}, function() while true do pcall(function() while true do end end) end end)",
        "xpcall(function() error('test') end, function() while true do pcall(function() while true do end end) end end)",
    ] {
        cancel_chunk(code);
    }

    struct CancelOnReq(Arc<AtomicBool>);
    impl Fetcher for CancelOnReq {
        fn fetch(&self, _: &FetchRequest) -> std::io::Result<FetchResponse> {
            self.0.store(true, Ordering::Relaxed);
            Err(std::io::Error::other("task_cancelled"))
        }
    }
    let flag = Arc::new(AtomicBool::new(false));
    for code in [
        "return {run=function(ctx) pcall(ctx.get, 'https://www.kaguragames.com/'); return true end}",
        "return {run=function(ctx) pcall(ctx.get, 'https://www.kaguragames.com/'); while true do end end}",
    ] {
        flag.store(false, Ordering::Relaxed);
        let mut c = RequestContext::with_settings(Box::new(CancelOnReq(Arc::clone(&flag))), Duration::ZERO);
        assert!(invoke::<Json>(code, "run", &rule(), &Json::Null, &mut c, Arc::clone(&flag), &mut Vec::new()).unwrap_err().to_string().contains("task_cancelled"));
    }

    let (r, http, browser) = (
        rule(),
        Arc::new(FakeFetcher::new()),
        Arc::new(FakeFetcher::new()),
    );
    browser.push(resp("<input name='token' value='live'>", DETAIL_URL));
    browser.push(resp("done", DETAIL_URL));
    let mut c = ctx(&http);
    c.set_browser_transport(Box::new(Arc::clone(&browser)));
    let res = invoke::<String>(
        r#"return { test = function(ctx, _, url)
            local tok = ctx.html(ctx.browser_get(url).text):select("input")[1]:attr("value")
            return ctx.browser_post(url, "application/x-www-form-urlencoded", "token=" .. tok).text
        end }"#,
        "test",
        &r,
        &json!(DETAIL_URL),
        &mut c,
        Arc::new(AtomicBool::new(false)),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(
        (res.value.as_str(), http.call_count(), browser.call_count()),
        ("done", 0, 2)
    );
    assert_eq!(
        browser.calls()[1].body.as_deref(),
        Some(b"token=live".as_slice())
    );
    let foreign = "https://outside.example/form";
    assert!(c.fetch_browser(foreign, &r.page_hosts, None).is_err() && browser.call_count() == 2);
    browser.push(resp("outside", foreign));
    assert!(c.fetch_browser(DETAIL_URL, &r.page_hosts, None).is_err());
}
