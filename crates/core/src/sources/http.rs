//! Public-HTML fetching: [`Fetcher`], [`ReqwestFetcher`], [`FakeFetcher`], and [`RequestContext`].

use super::{invalid, Result};
use reqwest::{redirect::Policy, Client};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const CLIENT_TIMEOUT: Duration = Duration::from_secs(20);
const DEFAULT_INTERVAL: Duration = Duration::from_secs(1);
const MAX_REDIRECTS: usize = 5;

#[derive(Debug, Clone)]
pub struct FetchRequest {
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    pub content_type: Option<String>,
    pub timeout: Duration,
}

#[derive(Debug, Clone)]
struct RequestOptions {
    method: String,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
    content_type: Option<String>,
}
impl RequestOptions {
    fn get(headers: Vec<(String, String)>) -> Self {
        Self {
            method: "GET".into(),
            headers,
            body: None,
            content_type: None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct FetchResponse {
    pub status: u16,
    pub body: Vec<u8>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub final_url: String,
    pub content_type: Option<String>,
    pub content_encoding: Option<String>,
    pub location: Option<String>,
    pub headers: Vec<(String, String)>,
}
impl FetchResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        header_value(&self.headers, name)
    }
    pub fn text(&self) -> String {
        decode_body(&self.body, self.content_type.as_deref())
    }
}

pub trait Fetcher: Send + Sync {
    fn fetch(&self, request: &FetchRequest) -> Result<FetchResponse>;
}

pub struct ReqwestFetcher {
    client: Client,
    runtime: tokio::runtime::Runtime,
}
impl ReqwestFetcher {
    pub fn new() -> Result<Self> {
        let client = Client::builder()
            .redirect(Policy::none())
            .cookie_store(true)
            .timeout(CLIENT_TIMEOUT)
            .user_agent("PatchHubDiscovery/1")
            .build()
            .map_err(|_| invalid("discovery_client_failed"))?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        Ok(Self { client, runtime })
    }
}
impl Fetcher for ReqwestFetcher {
    fn fetch(&self, request: &FetchRequest) -> Result<FetchResponse> {
        let method = reqwest::Method::from_bytes(request.method.as_bytes())
            .map_err(|_| invalid("discovery_method_invalid"))?;
        let mut builder = self
            .client
            .request(method, &request.url)
            .timeout(request.timeout);
        for (k, v) in &request.headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        if let Some(ct) = &request.content_type {
            builder = builder.header(reqwest::header::CONTENT_TYPE, ct.as_str());
        }
        if let Some(body) = &request.body {
            builder = builder.body(body.clone());
        }
        let mut response = self.runtime.block_on(crate::operation::cancellable(async {
            builder
                .send()
                .await
                .map_err(|_| invalid("discovery_network_error"))
        }))?;
        let status = response.status().as_u16();
        let final_url = response.url().to_string();
        let headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .map(|(k, v)| {
                (
                    k.as_str().to_string(),
                    String::from_utf8_lossy(v.as_bytes()).into_owned(),
                )
            })
            .collect();
        let hdr = |n| header_value(&headers, n).map(str::to_string);
        let (etag, last_modified, content_type, content_encoding, location) = (
            hdr("etag"),
            hdr("last-modified"),
            hdr("content-type"),
            hdr("content-encoding"),
            hdr("location"),
        );
        let body = self.runtime.block_on(async {
            let mut body = Vec::new();
            while let Some(chunk) = crate::operation::cancellable(async {
                response
                    .chunk()
                    .await
                    .map_err(|_| invalid("discovery_network_error"))
            })
            .await?
            {
                body.extend_from_slice(&chunk);
            }
            Ok::<_, std::io::Error>(body)
        })?;
        Ok(FetchResponse {
            status,
            body,
            etag,
            last_modified,
            final_url,
            content_type,
            content_encoding,
            location,
            headers,
        })
    }
}

#[derive(Default)]
pub struct FakeFetcher {
    queue: Mutex<VecDeque<std::result::Result<FetchResponse, String>>>,
    calls: Mutex<Vec<FetchRequest>>,
}
impl FakeFetcher {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn push(&self, response: FetchResponse) {
        self.queue
            .lock()
            .expect("fake fetcher queue")
            .push_back(Ok(response));
    }
    pub fn push_error(&self, code: &str) {
        self.queue
            .lock()
            .expect("fake fetcher queue")
            .push_back(Err(code.into()));
    }
    pub fn calls(&self) -> Vec<FetchRequest> {
        self.calls.lock().expect("fake fetcher calls").clone()
    }
    pub fn call_count(&self) -> usize {
        self.calls.lock().expect("fake fetcher calls").len()
    }
}
impl Fetcher for Arc<FakeFetcher> {
    fn fetch(&self, request: &FetchRequest) -> Result<FetchResponse> {
        self.calls
            .lock()
            .expect("fake fetcher calls")
            .push(request.clone());
        match self.queue.lock().expect("fake fetcher queue").pop_front() {
            Some(Ok(r)) => Ok(r),
            Some(Err(c)) => Err(invalid(c)),
            None => Err(invalid("discovery_fake_empty")),
        }
    }
}

pub struct RequestContext {
    fetcher: Box<dyn Fetcher>,
    browser: Option<Box<dyn Fetcher>>,
    pub interval: Duration,
    pub visited: HashSet<String>,
    pub responses: HashMap<String, FetchResponse>,
    pub last_request: HashMap<String, Instant>,
}

impl RequestContext {
    pub fn new() -> Result<Self> {
        Ok(Self::with_settings(
            Box::new(ReqwestFetcher::new()?),
            DEFAULT_INTERVAL,
        ))
    }
    pub fn with_fetcher(fetcher: Box<dyn Fetcher>) -> Self {
        Self::with_settings(fetcher, DEFAULT_INTERVAL)
    }
    pub fn with_settings(fetcher: Box<dyn Fetcher>, interval: Duration) -> Self {
        Self {
            fetcher,
            browser: None,
            interval,
            visited: HashSet::new(),
            responses: HashMap::new(),
            last_request: HashMap::new(),
        }
    }
    pub fn set_browser_transport(&mut self, browser: Box<dyn Fetcher>) {
        self.browser = Some(browser);
    }
    pub fn has_browser_transport(&self) -> bool {
        self.browser.is_some()
    }

    pub fn fetch_browser(
        &self,
        url: &str,
        hosts: &[String],
        form: Option<(String, String)>,
    ) -> Result<FetchResponse> {
        match form {
            Some((ct, body)) => {
                self.browser_exchange(url, hosts, "POST", Some(ct), Some(body.into_bytes()))
            }
            None => self.browser_exchange(url, hosts, "GET", None, None),
        }
    }

    pub fn snapshot_browser(&self, url: &str, hosts: &[String]) -> Result<FetchResponse> {
        sleep_interruptible(Duration::from_millis(250))?;
        self.browser_exchange(url, hosts, "SNAPSHOT", None, None)
    }

    pub fn click_browser(
        &self,
        url: &str,
        hosts: &[String],
        selector: &str,
    ) -> Result<FetchResponse> {
        self.browser_exchange(
            url,
            hosts,
            "CLICK",
            None,
            Some(selector.as_bytes().to_vec()),
        )
    }

    fn browser_exchange(
        &self,
        url: &str,
        hosts: &[String],
        method: &str,
        content_type: Option<String>,
        body: Option<Vec<u8>>,
    ) -> Result<FetchResponse> {
        crate::operation::check()?;
        discovery_safe_url(url, Some(hosts))?;
        let browser = self
            .browser
            .as_ref()
            .ok_or_else(|| invalid("source_browser_verification_required"))?;
        let res = browser.fetch(&FetchRequest {
            url: url.into(),
            method: method.into(),
            headers: Vec::new(),
            body,
            content_type,
            timeout: REQUEST_TIMEOUT,
        })?;
        crate::operation::check()?;
        discovery_safe_url(&res.final_url, Some(hosts))?;
        Ok(res)
    }

    pub fn fetch(&mut self, url: &str, hosts: &[String]) -> Result<FetchResponse> {
        self.fetch_with(url, hosts, RequestOptions::get(Vec::new()))
    }

    pub fn fetch_conditional(
        &mut self,
        url: &str,
        hosts: &[String],
        etag: Option<&str>,
        modified: Option<&str>,
    ) -> Result<FetchResponse> {
        let mut headers = Vec::new();
        if let Some(e) = etag {
            headers.push(("If-None-Match".into(), e.into()));
        }
        if let Some(m) = modified {
            headers.push(("If-Modified-Since".into(), m.into()));
        }
        self.fetch_with(url, hosts, RequestOptions::get(headers))
    }

    pub fn fetch_post(
        &mut self,
        url: &str,
        hosts: &[String],
        content_type: Option<&str>,
        body: Vec<u8>,
    ) -> Result<FetchResponse> {
        self.fetch_with(
            url,
            hosts,
            RequestOptions {
                method: "POST".into(),
                headers: Vec::new(),
                body: Some(body),
                content_type: content_type.map(str::to_string),
            },
        )
    }

    pub fn fetch_form(
        &mut self,
        url: &str,
        hosts: &[String],
        fields: &[(String, String)],
    ) -> Result<FetchResponse> {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish()
            .into_bytes();
        self.fetch_post(url, hosts, Some("application/x-www-form-urlencoded"), body)
    }

    pub fn fetch_html(&mut self, url: &str, hosts: &[String]) -> Result<String> {
        let res = self.fetch(url, hosts)?;
        if res.status != 200 {
            return Err(invalid(format!("discovery_http_{}", res.status)));
        }
        let text = res.text();
        if is_challenge(&text) {
            return Err(invalid("discovery_challenge"));
        }
        Ok(text)
    }

    fn fetch_with(
        &mut self,
        url: &str,
        hosts: &[String],
        options: RequestOptions,
    ) -> Result<FetchResponse> {
        crate::operation::check()?;
        discovery_safe_url(url, Some(hosts))?;
        let RequestOptions {
            mut method,
            headers,
            mut body,
            mut content_type,
        } = options;
        let is_get = method == "GET";
        if is_get {
            if let Some(cached) = self.responses.get(url) {
                return Ok(cached.clone());
            }
            if !self.visited.insert(url.to_string()) {
                return Err(invalid("discovery_request_cycle"));
            }
        }
        let mut current = url.to_string();
        for _ in 0..=MAX_REDIRECTS {
            let res = self.request_once(
                &current,
                &headers,
                &method,
                body.as_deref(),
                content_type.as_deref(),
            )?;
            if is_redirect(res.status) {
                let loc = res
                    .location
                    .clone()
                    .ok_or_else(|| invalid("discovery_redirect_missing"))?;
                let next = join_url(&current, &loc)?;
                discovery_safe_url(&next, Some(hosts))?;
                if method != "GET" && matches!(res.status, 301..=303) {
                    method = "GET".into();
                    body = None;
                    content_type = None;
                }
                current = next;
                continue;
            }
            if is_get {
                self.responses.insert(url.to_string(), res.clone());
            }
            return Ok(res);
        }
        Err(invalid("discovery_too_many_redirects"))
    }

    fn request_once(
        &mut self,
        url: &str,
        extra: &[(String, String)],
        method: &str,
        body: Option<&[u8]>,
        content_type: Option<&str>,
    ) -> Result<FetchResponse> {
        crate::operation::check()?;
        let host = url::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_default();
        let wait = self.last_request.get(&host).map_or(Duration::ZERO, |last| {
            self.interval.saturating_sub(last.elapsed())
        });
        if !wait.is_zero() {
            sleep_interruptible(wait)?;
        }
        self.last_request.insert(host.clone(), Instant::now());

        let mut headers = vec![("Accept".to_string(), "text/html".to_string())];
        headers.extend_from_slice(extra);
        let req = FetchRequest {
            url: url.into(),
            method: method.into(),
            headers,
            body: body.map(|b| b.to_vec()),
            content_type: content_type.map(str::to_string),
            timeout: REQUEST_TIMEOUT,
        };
        for attempt in 0..2 {
            crate::operation::check()?;
            let wait = match self.fetcher.fetch(&req) {
                Ok(res) if !is_transient(res.status) => {
                    check_encoding(&res)?;
                    return Ok(res);
                }
                Ok(res) => {
                    if attempt == 1 {
                        return Err(invalid("discovery_retry_exhausted"));
                    }
                    self.interval
                        .max(parse_retry_after(res.header("retry-after").unwrap_or("1")))
                }
                Err(e) => {
                    if attempt == 1 {
                        return Err(e);
                    }
                    self.interval.max(Duration::from_secs(1))
                }
            };
            sleep_interruptible(wait)?;
            self.last_request.insert(host.clone(), Instant::now());
        }
        Err(invalid("discovery_retry_exhausted"))
    }
}

fn is_transient(status: u16) -> bool {
    matches!(status, 429 | 500 | 502 | 503 | 504)
}
fn is_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

fn discovery_safe_url(url: &str, hosts: Option<&[String]>) -> Result<String> {
    if url.is_empty() || url != url.trim() || url.chars().any(|c| (c as u32) < 33) {
        return Err(invalid("invalid_discovery_url"));
    }
    let parsed = url::Url::parse(url).map_err(|_| invalid("invalid_discovery_url"))?;
    let host = parsed.host_str().unwrap_or_default().to_string();
    let raw_host = url
        .split_once("://")
        .map_or("", |(_, r)| r)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("");
    if host.contains(':') || is_ipv4_literal(&host) {
        return Err(invalid("invalid_discovery_host"));
    }
    let valid_host = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
        && host.contains('.')
        && !host.ends_with(".local")
        && !host.ends_with(".localhost")
        && !host.ends_with('.')
        && !host.contains("..")
        && host.bytes().any(|b| b.is_ascii_lowercase());
    let creds = !parsed.username().is_empty() || parsed.password().is_some_and(|p| !p.is_empty());
    let allowed = hosts.is_none_or(|list| list.iter().any(|h| h == &host));
    if parsed.scheme() != "https"
        || !raw_host.eq_ignore_ascii_case(&host)
        || !valid_host
        || creds
        || !matches!(parsed.port(), None | Some(443))
        || !allowed
    {
        return Err(invalid("invalid_discovery_url"));
    }
    Ok(url.to_string())
}

fn is_ipv4_literal(host: &str) -> bool {
    super::validate::is_ip_address(host)
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn check_encoding(response: &FetchResponse) -> Result<()> {
    if let Some(enc) = &response.content_encoding {
        if !matches!(
            enc.trim().to_ascii_lowercase().as_str(),
            "" | "identity" | "gzip" | "deflate"
        ) {
            return Err(invalid("discovery_compressed_response"));
        }
    }
    Ok(())
}

fn parse_retry_after(value: &str) -> Duration {
    match value.trim().parse::<f64>() {
        Ok(s) if s.is_finite() && s >= 0.0 => Duration::from_secs_f64(s.min(1_000_000_000.0)),
        _ => Duration::from_secs(1),
    }
}

fn sleep_interruptible(wait: Duration) -> Result<()> {
    crate::operation::check()?;
    std::thread::sleep(wait);
    crate::operation::check()
}

fn join_url(base: &str, reference: &str) -> Result<String> {
    url::Url::parse(base)
        .and_then(|b| b.join(reference))
        .map(|u| u.to_string())
        .map_err(|_| invalid("discovery_redirect_url"))
}

fn is_challenge(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    let mut search = 0;
    while let Some(off) = lower[search..].find("<title") {
        let after = search + off + "<title".len();
        let Some(gt) = lower[after..].find('>') else {
            return false;
        };
        let content = after + gt + 1;
        let trimmed = lower[content..].trim_start();
        if trimmed.starts_with("just a moment")
            || trimmed.starts_with("access denied")
            || trimmed.starts_with("captcha")
        {
            return true;
        }
        search = content;
    }
    false
}

pub fn decode_body(body: &[u8], content_type: Option<&str>) -> String {
    if let Some((enc, bom)) = encoding_rs::Encoding::for_bom(body) {
        return enc.decode(&body[bom..]).0.into_owned();
    }
    let label = content_type
        .and_then(charset_from_content_type)
        .or_else(|| sniff_meta_charset(body));
    let enc = label
        .as_deref()
        .and_then(|l| encoding_rs::Encoding::for_label(l.as_bytes()))
        .unwrap_or(encoding_rs::UTF_8);
    enc.decode(body).0.into_owned()
}

fn charset_from_content_type(ct: &str) -> Option<String> {
    let idx = ct.to_ascii_lowercase().find("charset")?;
    let after = ct[idx + "charset".len()..]
        .trim_start()
        .strip_prefix('=')?
        .trim_start()
        .trim_start_matches(['"', '\'']);
    let label = after[..after
        .find([';', '"', '\'', ' ', '\t'])
        .unwrap_or(after.len())]
        .trim();
    (!label.is_empty()).then(|| label.to_string())
}

fn sniff_meta_charset(body: &[u8]) -> Option<String> {
    let lower = String::from_utf8_lossy(&body[..body.len().min(1024)]).to_ascii_lowercase();
    for needle in ["<meta charset", "charset="] {
        let Some(idx) = lower.find(needle) else {
            continue;
        };
        let Some(eq) = lower[idx..].find('=') else {
            continue;
        };
        let val = lower[idx + eq + 1..]
            .trim_start()
            .trim_start_matches(['"', '\'']);
        let label = val[..val
            .find(['"', '\'', ';', '>', ' ', '\t', '\n', '\r'])
            .unwrap_or(val.len())]
            .trim();
        if !label.is_empty() {
            return Some(label.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn fake() -> Arc<FakeFetcher> {
        Arc::new(FakeFetcher::new())
    }
    fn hosts() -> Vec<String> {
        vec!["example.com".into()]
    }
    fn ok(status: u16, body: &[u8]) -> FetchResponse {
        FetchResponse {
            status,
            body: body.to_vec(),
            final_url: "https://example.com/".into(),
            ..Default::default()
        }
    }
    fn ctx(f: &Arc<FakeFetcher>, interval: Duration) -> RequestContext {
        RequestContext::with_settings(Box::new(Arc::clone(f)), interval)
    }
    fn local_req(url: String) -> FetchRequest {
        FetchRequest {
            url,
            method: "GET".into(),
            headers: vec![],
            body: None,
            content_type: None,
            timeout: Duration::from_secs(5),
        }
    }
    fn local_fetcher() -> ReqwestFetcher {
        let mut f = ReqwestFetcher::new().unwrap();
        f.client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .cookie_store(true)
            .build()
            .unwrap();
        f
    }
    fn read_req(sock: &mut std::net::TcpStream, read_body: bool) -> (String, Vec<u8>) {
        use std::io::{BufRead, BufReader, Read};
        let (mut r, mut hdrs, mut len) = (BufReader::new(sock), String::new(), 0);
        loop {
            let mut line = String::new();
            assert!(r.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            if let Some((n, v)) = line.split_once(':') {
                if n.eq_ignore_ascii_case("content-length") {
                    len = v.trim().parse().unwrap();
                }
            }
            hdrs.push_str(&line.to_ascii_lowercase());
        }
        let mut body = vec![0; if read_body { len } else { 0 }];
        if read_body {
            r.read_exact(&mut body).unwrap();
        }
        (hdrs, body)
    }

    #[test]
    fn fetch_cache_throttle_retry_and_conditional() {
        let f = fake();
        f.push(ok(200, b"a"));
        f.push(ok(200, b"b"));
        let mut c = ctx(&f, Duration::ZERO);
        assert_eq!(
            c.fetch("https://example.com/a", &hosts()).unwrap().status,
            200
        );
        assert_eq!(
            c.fetch("https://example.com/a", &hosts()).unwrap().status,
            200
        );
        assert_eq!(
            c.fetch("https://example.com/b", &hosts()).unwrap().status,
            200
        );
        assert_eq!(f.call_count(), 2);

        let f = fake();
        f.push(ok(200, b"a"));
        f.push(ok(200, b"b"));
        let iv = Duration::from_millis(120);
        let mut c = ctx(&f, iv);
        let t = Instant::now();
        c.fetch("https://example.com/a", &hosts()).unwrap();
        c.fetch("https://example.com/b", &hosts()).unwrap();
        assert!(t.elapsed() >= iv);

        for ra in ["0", "0.02"] {
            let f = fake();
            let mut r = ok(503, b"");
            r.headers.push(("Retry-After".into(), ra.into()));
            f.push(r);
            f.push(ok(200, b"ok"));
            assert_eq!(
                ctx(&f, Duration::ZERO)
                    .fetch("https://example.com/", &hosts())
                    .unwrap()
                    .status,
                200
            );
            assert_eq!(f.call_count(), 2);
        }
        let f = fake();
        for _ in 0..2 {
            let mut r = ok(503, b"");
            r.headers.push(("Retry-After".into(), "0".into()));
            f.push(r);
        }
        assert_eq!(
            ctx(&f, Duration::ZERO)
                .fetch("https://example.com/", &hosts())
                .unwrap_err()
                .to_string(),
            "discovery_retry_exhausted"
        );
        assert_eq!(f.call_count(), 2);

        let f = fake();
        f.push_error("discovery_network_error");
        f.push_error("discovery_network_error");
        assert_eq!(
            ctx(&f, Duration::ZERO)
                .fetch("https://example.com/", &hosts())
                .unwrap_err()
                .to_string(),
            "discovery_network_error"
        );
        assert_eq!(f.call_count(), 2);

        let f = fake();
        f.push(ok(304, b""));
        assert_eq!(
            ctx(&f, Duration::ZERO)
                .fetch_conditional("https://example.com/", &hosts(), Some("\"etag\""), None)
                .unwrap()
                .status,
            304
        );
        assert!(
            f.call_count() == 1
                && f.calls()[0]
                    .headers
                    .iter()
                    .any(|(n, v)| n == "If-None-Match" && v == "\"etag\"")
        );
    }

    #[test]
    fn validation_redirects_post_challenges_and_decoding() {
        let f = fake();
        let mut c = ctx(&f, Duration::ZERO);
        for (url, err) in [
            ("https://evil.example/x", "invalid_discovery_url"),
            ("http://example.com/x", "invalid_discovery_url"),
            ("https://10.0.0.1/x", "invalid_discovery_host"),
        ] {
            assert_eq!(c.fetch(url, &hosts()).unwrap_err().to_string(), err);
        }
        assert_eq!(f.call_count(), 0);

        for (loc, err) in [
            ("https://10.0.0.1/x", "invalid_discovery_host"),
            ("https://user@example.com/x", "invalid_discovery_url"),
            ("https://other.example/next", "invalid_discovery_url"),
        ] {
            let f = fake();
            let mut r = ok(302, b"");
            r.location = Some(loc.into());
            f.push(r);
            f.push(ok(200, b"no"));
            assert_eq!(
                ctx(&f, Duration::ZERO)
                    .fetch("https://example.com/start", &hosts())
                    .unwrap_err()
                    .to_string(),
                err
            );
            assert_eq!(f.call_count(), 1);
        }
        let f = fake();
        let mut r = ok(302, b"");
        r.location = Some("https://example.com/next".into());
        f.push(r);
        f.push(ok(200, b"final"));
        assert_eq!(
            ctx(&f, Duration::ZERO)
                .fetch("https://example.com/start", &hosts())
                .unwrap()
                .status,
            200
        );
        assert_eq!(f.call_count(), 2);

        let f = fake();
        let mut r = ok(302, b"");
        r.location = Some("https://example.com/after".into());
        f.push(r);
        f.push(ok(200, b"done"));
        ctx(&f, Duration::ZERO)
            .fetch_form(
                "https://example.com/zh",
                &hosts(),
                &[("lang".into(), "zh-CN".into())],
            )
            .unwrap();
        let calls = f.calls();
        assert_eq!(
            (
                calls[0].method.as_str(),
                calls[0].content_type.as_deref(),
                calls[0].body.as_deref()
            ),
            (
                "POST",
                Some("application/x-www-form-urlencoded"),
                Some(&b"lang=zh-CN"[..])
            )
        );
        assert_eq!(
            (calls[1].method.as_str(), calls[1].body.as_deref()),
            ("GET", None)
        );

        let f = fake();
        let mut comp = ok(200, b"x");
        comp.content_encoding = Some("br".into());
        f.push(comp);
        assert_eq!(
            ctx(&f, Duration::ZERO)
                .fetch("https://example.com/", &hosts())
                .unwrap_err()
                .to_string(),
            "discovery_compressed_response"
        );

        let size = 4 * 1024 * 1024 + 4096;
        let f = fake();
        f.push(ok(200, &vec![b'a'; size]));
        let text = ctx(&f, Duration::ZERO)
            .fetch_html("https://example.com/", &hosts())
            .unwrap();
        assert!(text.len() == size && text.bytes().all(|b| b == b'a'));

        for body in [
            "<html><head><title>Just a moment...</title></head></html>",
            "<html><head><title>Access denied</title></head></html>",
            "<html><head><title>Captcha</title></head></html>",
        ] {
            let f = fake();
            f.push(ok(200, body.as_bytes()));
            assert_eq!(
                ctx(&f, Duration::ZERO)
                    .fetch_html("https://example.com/", &hosts())
                    .unwrap_err()
                    .to_string(),
                "discovery_challenge"
            );
        }

        assert_eq!(
            decode_body(&[0xD6, 0xD0], Some("text/html; charset=gbk")),
            "中"
        );
        assert_eq!(decode_body(&[0xEF, 0xBB, 0xBF, b'h', b'i'], None), "hi");
        assert_eq!(decode_body(b"plain", None), "plain");
        assert_eq!(
            decode_body(
                &[&br#"<meta charset="gbk">"#[..], &[0xD6, 0xD0]].concat(),
                None
            ),
            "<meta charset=\"gbk\">中"
        );
        for (raw, exp) in [
            ("0", Duration::ZERO),
            ("2.5", Duration::from_secs_f64(2.5)),
            ("Wed, 21 Oct 2015 07:28:00 GMT", Duration::from_secs(1)),
            ("-1", Duration::from_secs(1)),
        ] {
            assert_eq!(parse_retry_after(raw), exp);
        }
        for s in [429, 500, 502, 503, 504] {
            assert!(is_transient(s));
        }
        assert!(!is_transient(200) && !is_transient(404));
        for s in [301, 302, 303, 307, 308] {
            assert!(is_redirect(s));
        }
        assert!(!is_redirect(200));

        let f = fake();
        assert!(
            crate::operation::run(
                Arc::new(AtomicBool::new(true)),
                |_| {},
                || ctx(&f, Duration::ZERO).fetch("https://example.com/", &hosts())
            )
            .is_err()
                && f.call_count() == 0
        );
        assert!(crate::operation::run(
            Arc::new(AtomicBool::new(true)),
            |_| {},
            crate::operation::check
        )
        .is_err());
        assert!(crate::operation::run(
            Arc::new(AtomicBool::new(false)),
            |_| {},
            crate::operation::check
        )
        .is_ok());
    }

    #[test]
    fn real_transport_cookies_form_cancel_and_large_body() {
        use std::{io::Write, net::TcpListener, sync::mpsc};
        // Cookies & isolation
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let srv = std::thread::spawn(move || {
            ["HTTP/1.1 302 Found\r\nLocation: /next\r\nSet-Cookie: session=abc; Path=/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
             "HTTP/1.1 200 OK\r\nSet-Cookie: session=; Max-Age=0; Path=/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
             "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
             "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"].into_iter().map(|r| {
                let (mut s, _) = l.accept().unwrap();
                let (h, _) = read_req(&mut s, false);
                s.write_all(r.as_bytes()).unwrap();
                h
            }).collect::<Vec<_>>()
        });
        let f = local_fetcher();
        assert_eq!(
            f.fetch(&local_req(format!("{base}/start"))).unwrap().status,
            302
        );
        for p in ["/next", "/after"] {
            f.fetch(&local_req(format!("{base}{p}"))).unwrap();
        }
        local_fetcher()
            .fetch(&local_req(format!("{base}/isolated")))
            .unwrap();
        let reqs = srv.join().unwrap();
        assert!(
            !reqs[0].contains("cookie:")
                && reqs[1].contains("cookie: session=abc")
                && !reqs[2].contains("cookie:")
                && !reqs[3].contains("cookie:")
        );

        // Form roundtrip
        struct Loopback(ReqwestFetcher, String);
        impl Fetcher for Loopback {
            fn fetch(&self, req: &FetchRequest) -> Result<FetchResponse> {
                let mut r = req.clone();
                r.url.clone_from(&self.1);
                self.0.fetch(&r)
            }
        }
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", l.local_addr().unwrap());
        let srv = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let (_, body) = read_req(&mut s, true);
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .unwrap();
            url::form_urlencoded::parse(&body)
                .into_owned()
                .collect::<Vec<_>>()
        });
        let fields = vec![
            ("lang".into(), "简体 中文~".into()),
            ("lang".into(), "en".into()),
        ];
        RequestContext::with_settings(Box::new(Loopback(local_fetcher(), url)), Duration::ZERO)
            .fetch_form("https://example.com/", &hosts(), &fields)
            .unwrap();
        assert_eq!(srv.join().unwrap(), fields);

        // Cancel on headers or body
        for send_hdrs in [false, true] {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/", l.local_addr().unwrap());
            let (flag, (tx, rx)) = (Arc::new(AtomicBool::new(false)), mpsc::channel());
            let cf = Arc::clone(&flag);
            let srv = std::thread::spawn(move || {
                let (mut s, _) = l.accept().unwrap();
                read_req(&mut s, false);
                if send_hdrs {
                    s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\npart")
                        .unwrap();
                }
                std::thread::sleep(Duration::from_millis(100));
                cf.store(true, Ordering::Relaxed);
                let _ = rx.recv_timeout(Duration::from_secs(5));
            });
            let t = Instant::now();
            let err =
                crate::operation::with_cancel(flag, || local_fetcher().fetch(&local_req(url)))
                    .unwrap_err();
            tx.send(()).unwrap();
            srv.join().unwrap();
            assert!(err.to_string() == "task_cancelled" && t.elapsed() < Duration::from_secs(2));
        }

        // Large body
        let data: Vec<u8> = (0..9 * 1024 * 1024).map(|i| (i % 251) as u8).collect();
        let pay = data.clone();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", l.local_addr().unwrap());
        let srv = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            read_req(&mut s, false);
            write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                pay.len()
            )
            .unwrap();
            s.write_all(&pay).unwrap();
        });
        assert_eq!(local_fetcher().fetch(&local_req(url)).unwrap().body, data);
        srv.join().unwrap();
    }
}
