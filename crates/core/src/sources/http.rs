//! Public-HTML fetching: a [`Fetcher`] trait with a real
//! [`ReqwestFetcher`] plus the [`RequestContext`] throttle / retry / redirect /
//! request policy ported from `discovery.py` (P2 network foundation).
//!
//! This layer never downloads patches or executes page scripts: it only reads
//! public metadata, rejects unsafe hops, and decodes the body to text.

use super::{invalid, Result};
use reqwest::redirect::Policy;
use reqwest::Client;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Value used by every bounded discovery request (discovery.py `min(15, ...)`).
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// Client-level default timeout for [`ReqwestFetcher`].
const CLIENT_TIMEOUT: Duration = Duration::from_secs(20);
/// Default per-host interval throttle.
const DEFAULT_INTERVAL: Duration = Duration::from_secs(1);
/// Maximum redirect hops followed inside one logical fetch.
const MAX_REDIRECTS: usize = 5;

/// A bounded request handed to a [`Fetcher`].
#[derive(Debug, Clone)]
pub struct FetchRequest {
    pub url: String,
    /// HTTP or browser method.
    pub method: String,
    pub headers: Vec<(String, String)>,
    /// Request body for a body-bearing method, already encoded by the caller.
    pub body: Option<Vec<u8>>,
    /// `Content-Type` value describing [`FetchRequest::body`].
    pub content_type: Option<String>,
    pub timeout: Duration,
}

/// Internal request description carried through redirect handling so a POST's
/// method/body can be preserved (307/308) or downgraded to GET (301/302/303).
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
            method: "GET".to_string(),
            headers,
            body: None,
            content_type: None,
        }
    }
}

/// A bounded response returned by a [`Fetcher`].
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
    /// All response headers, lower/upper-case preserved, for `Retry-After` etc.
    pub headers: Vec<(String, String)>,
}

impl FetchResponse {
    /// Case-insensitive header lookup.
    pub fn header(&self, name: &str) -> Option<&str> {
        header_value(&self.headers, name)
    }

    /// Decodes the body to text honouring BOM, `Content-Type` charset and
    /// `<meta charset>` sniffing.
    pub fn text(&self) -> String {
        decode_body(&self.body, self.content_type.as_deref())
    }
}

pub trait Fetcher: Send + Sync {
    fn fetch(&self, request: &FetchRequest) -> Result<FetchResponse>;
}

/// Real HTTPS fetcher: validated redirects, complete body and cancellable IO.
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
        for (name, value) in &request.headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        if let Some(content_type) = &request.content_type {
            builder = builder.header(reqwest::header::CONTENT_TYPE, content_type.as_str());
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
            .map(|(name, value)| {
                (
                    name.as_str().to_string(),
                    String::from_utf8_lossy(value.as_bytes()).into_owned(),
                )
            })
            .collect();
        let etag = header_value(&headers, "etag").map(str::to_string);
        let last_modified = header_value(&headers, "last-modified").map(str::to_string);
        let content_type = header_value(&headers, "content-type").map(str::to_string);
        let content_encoding = header_value(&headers, "content-encoding").map(str::to_string);
        let location = header_value(&headers, "location").map(str::to_string);

        // Full body read: no fixed byte cap, so a large legitimate page is
        // decoded and parsed completely instead of being rejected.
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

/// In-memory transport for offline tests: queues canned responses and records
/// every request. Wrap in `Arc` and pass `Box::new(Arc::clone(&fake))` to a
/// [`RequestContext`].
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
            .push_back(Err(code.to_string()));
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
            Some(Ok(response)) => Ok(response),
            Some(Err(code)) => Err(invalid(code)),
            None => Err(invalid("discovery_fake_empty")),
        }
    }
}

/// One game's bounded request context: per-host throttle, response cache,
/// visited-URL dedup and transient-retry policy (discovery.py
/// `RequestContext`; design §6.2/§9).
pub struct RequestContext {
    fetcher: Box<dyn Fetcher>,
    browser: Option<Box<dyn Fetcher>>,
    pub interval: Duration,
    pub visited: HashSet<String>,
    pub responses: HashMap<String, FetchResponse>,
    pub last_request: HashMap<String, Instant>,
}

impl RequestContext {
    /// Builds a context with the real HTTPS fetcher (1s throttle).
    pub fn new() -> Result<Self> {
        let fetcher = Box::new(ReqwestFetcher::new()?);
        Ok(Self::with_settings(fetcher, DEFAULT_INTERVAL))
    }

    /// Builds a context with an injected fetcher (offline / fixture use).
    pub fn with_fetcher(fetcher: Box<dyn Fetcher>) -> Self {
        Self::with_settings(fetcher, DEFAULT_INTERVAL)
    }

    /// Full constructor controlling the per-host interval.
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

    /// Attach the task-owned browser transport alongside ordinary HTTP.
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
            Some((content_type, body)) => self.browser_exchange(
                url,
                hosts,
                "POST",
                Some(content_type),
                Some(body.into_bytes()),
            ),
            None => self.browser_exchange(url, hosts, "GET", None, None),
        }
    }

    pub fn snapshot_browser(&self, url: &str, hosts: &[String]) -> Result<FetchResponse> {
        // Avoid spinning while a browser document is still updating itself.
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
        let response = browser.fetch(&FetchRequest {
            url: url.to_string(),
            method: method.to_string(),
            headers: Vec::new(),
            body,
            content_type,
            timeout: REQUEST_TIMEOUT,
        })?;
        crate::operation::check()?;
        discovery_safe_url(&response.final_url, Some(hosts))?;
        Ok(response)
    }

    /// Fetches `url`, following validated redirect hops. Returns the final
    /// response for any non-transient status (e.g. 304) so adapters can handle
    /// conditional caching; only transport/transient failures error.
    pub fn fetch(&mut self, url: &str, hosts: &[String]) -> Result<FetchResponse> {
        self.fetch_with(url, hosts, RequestOptions::get(Vec::new()))
    }

    /// Conditional variant that forwards `If-None-Match` / `If-Modified-Since`.
    pub fn fetch_conditional(
        &mut self,
        url: &str,
        hosts: &[String],
        etag: Option<&str>,
        modified: Option<&str>,
    ) -> Result<FetchResponse> {
        let mut headers = Vec::new();
        if let Some(etag) = etag {
            headers.push(("If-None-Match".to_string(), etag.to_string()));
        }
        if let Some(modified) = modified {
            headers.push(("If-Modified-Since".to_string(), modified.to_string()));
        }
        self.fetch_with(url, hosts, RequestOptions::get(headers))
    }

    /// Issues a `POST` with `body`, following validated redirect hops and
    /// reusing the context cookie jar.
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
                method: "POST".to_string(),
                headers: Vec::new(),
                body: Some(body),
                content_type: content_type.map(str::to_string),
            },
        )
    }

    /// Submits an `application/x-www-form-urlencoded` form body via `POST`.
    pub fn fetch_form(
        &mut self,
        url: &str,
        hosts: &[String],
        fields: &[(String, String)],
    ) -> Result<FetchResponse> {
        self.fetch_post(
            url,
            hosts,
            Some("application/x-www-form-urlencoded"),
            url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs(fields)
                .finish()
                .into_bytes(),
        )
    }

    /// Fetches and requires a 200 HTML body: challenge detection only.
    pub fn fetch_html(&mut self, url: &str, hosts: &[String]) -> Result<String> {
        let response = self.fetch(url, hosts)?;
        if response.status != 200 {
            return Err(invalid(format!("discovery_http_{}", response.status)));
        }
        let text = response.text();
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
        // Validate the initial URL before any cache lookup or network request
        // (discovery.py `RequestContext.fetch` -> `safe_url(url, hosts)`).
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
            if self.visited.contains(url) {
                return Err(invalid("discovery_request_cycle"));
            }
            self.visited.insert(url.to_string());
        }

        let mut current = url.to_string();
        for _ in 0..=MAX_REDIRECTS {
            let response = self.request_once(
                &current,
                &headers,
                &method,
                body.as_deref(),
                content_type.as_deref(),
            )?;
            if is_redirect(response.status) {
                let location = response
                    .location
                    .clone()
                    .ok_or_else(|| invalid("discovery_redirect_missing"))?;
                let next = join_url(&current, &location)?;
                // Reject every hop that leaves the rule hosts before issuing the
                // next request (discovery.py `_Redirect.redirect_request` ->
                // `safe_url(newurl, hosts)`). This also rejects the real
                // kaguragames.com -> kaguragamesjp.com cross-host redirect.
                discovery_safe_url(&next, Some(hosts))?;
                // 301/302/303 downgrade a POST to a GET and drop the body
                // (urllib `HTTPRedirectHandler`); 307/308 preserve them.
                if method != "GET" && matches!(response.status, 301..=303) {
                    method = "GET".to_string();
                    body = None;
                    content_type = None;
                }
                current = next;
                continue;
            }
            if is_get {
                self.responses.insert(url.to_string(), response.clone());
            }
            return Ok(response);
        }
        Err(invalid("discovery_too_many_redirects"))
    }

    /// One logical request (throttle + transport retry), no redirects.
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
            .and_then(|url| url.host_str().map(str::to_owned))
            .unwrap_or_default();
        let wait = self
            .last_request
            .get(&host)
            .map(|last| self.interval.saturating_sub(last.elapsed()))
            .unwrap_or(Duration::ZERO);
        if !wait.is_zero() {
            sleep_interruptible(wait)?;
        }
        self.last_request.insert(host.clone(), Instant::now());

        let mut headers: Vec<(String, String)> =
            vec![("Accept".to_string(), "text/html".to_string())];
        headers.extend_from_slice(extra);

        for attempt in 0..2 {
            crate::operation::check()?;
            let request = FetchRequest {
                url: url.to_string(),
                method: method.to_string(),
                headers: headers.clone(),
                body: body.map(|bytes| bytes.to_vec()),
                content_type: content_type.map(str::to_string),
                timeout: REQUEST_TIMEOUT,
            };
            let result = self.fetcher.fetch(&request);
            match result {
                Ok(response) if !is_transient(response.status) => {
                    check_encoding(&response)?;
                    return Ok(response);
                }
                Ok(response) => {
                    if attempt == 1 {
                        return Err(invalid("discovery_retry_exhausted"));
                    }
                    let retry_after = response.header("retry-after").unwrap_or("1");
                    let wait = self.interval.max(parse_retry_after(retry_after));
                    sleep_interruptible(wait)?;
                    self.last_request.insert(host.clone(), Instant::now());
                }
                Err(error) => {
                    if attempt == 1 {
                        return Err(error);
                    }
                    let wait = self.interval.max(Duration::from_secs(1));
                    sleep_interruptible(wait)?;
                    self.last_request.insert(host.clone(), Instant::now());
                }
            }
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

/// Port of `discovery.py::safe_url` for the discovery/source navigation layer.
///
/// Unlike `validate::allowed_url` (which returns `invalid_source_*` and backs
/// the ZIP/source validation path), this returns the discovery error codes
/// `invalid_discovery_url` / `invalid_discovery_host` and enforces the same
/// host policy as `_Redirect` when `hosts` is supplied.
fn discovery_safe_url(url: &str, hosts: Option<&[String]>) -> Result<String> {
    if url.is_empty() || url != url.trim() || url.chars().any(|c| (c as u32) < 33) {
        return Err(invalid("invalid_discovery_url"));
    }
    let parsed = url::Url::parse(url).map_err(|_| invalid("invalid_discovery_url"))?;
    let host = parsed.host_str().unwrap_or_default().to_string();
    let authority = url
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or_default();
    let raw_authority = authority.split(['/', '?', '#']).next().unwrap_or_default();
    let raw_host = raw_authority
        .rsplit('@')
        .next()
        .unwrap_or_default()
        .split(':')
        .next()
        .unwrap_or_default();
    // `ipaddress.ip_address` on the parsed hostname; IPv4 dotted-quad and
    // bracketed IPv6 are both rejected as literal hosts.
    if host.contains(':') || is_ipv4_literal(&host) {
        return Err(invalid("invalid_discovery_host"));
    }
    let port = parsed.port();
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
    let credentials = !parsed.username().is_empty()
        || parsed
            .password()
            .is_some_and(|password| !password.is_empty());
    let host_allowed = hosts.is_none_or(|list| list.iter().any(|allowed| allowed == &host));
    if parsed.scheme() != "https"
        || !raw_host.eq_ignore_ascii_case(&host)
        || !valid_host
        || credentials
        || !matches!(port, None | Some(443))
        || !host_allowed
    {
        return Err(invalid("invalid_discovery_url"));
    }
    Ok(url.to_string())
}

/// Mirrors `ipaddress.ip_address` for the strings that reach a dotted-quad
/// hostname: a leading-zero octet is not a valid IPv4 address.
fn is_ipv4_literal(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4
        && parts.iter().all(|part| {
            !part.is_empty()
                && part.len() <= 3
                && part.bytes().all(|b| b.is_ascii_digit())
                && (part.len() == 1 || !part.starts_with('0'))
                && part.parse::<u16>().is_ok_and(|octet| octet <= 255)
        })
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn check_encoding(response: &FetchResponse) -> Result<()> {
    if let Some(encoding) = &response.content_encoding {
        let normalized = encoding.trim().to_ascii_lowercase();
        if !matches!(normalized.as_str(), "" | "identity" | "gzip" | "deflate") {
            return Err(invalid("discovery_compressed_response"));
        }
    }
    Ok(())
}

fn parse_retry_after(value: &str) -> Duration {
    if let Ok(seconds) = value.trim().parse::<f64>() {
        if seconds.is_finite() && seconds >= 0.0 {
            // Cap to a value guaranteed representable.
            return Duration::from_secs_f64(seconds.min(1_000_000_000.0));
        }
    }
    // HTTP-date forms fall back to the discovery.py default of one second.
    Duration::from_secs(1)
}

fn sleep_interruptible(wait: Duration) -> Result<()> {
    crate::operation::check()?;
    std::thread::sleep(wait);
    crate::operation::check()
}

fn join_url(base: &str, reference: &str) -> Result<String> {
    let base = url::Url::parse(base).map_err(|_| invalid("discovery_redirect_url"))?;
    let joined = base
        .join(reference)
        .map_err(|_| invalid("discovery_redirect_url"))?;
    Ok(joined.to_string())
}

/// Case-insensitive challenge / interstitial title detection.
fn is_challenge(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    let mut search = 0;
    while let Some(offset) = lower[search..].find("<title") {
        let after_tag = search + offset + "<title".len();
        let Some(gt) = lower[after_tag..].find('>') else {
            return false;
        };
        let content = after_tag + gt + 1;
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

/// Decodes bytes to text using BOM, then `Content-Type` charset, then
/// `<meta charset>` sniffing; UTF-8 is the final fallback.
pub fn decode_body(body: &[u8], content_type: Option<&str>) -> String {
    if let Some((encoding, bom_len)) = encoding_rs::Encoding::for_bom(body) {
        return encoding.decode(&body[bom_len..]).0.into_owned();
    }
    let label = content_type
        .and_then(charset_from_content_type)
        .or_else(|| sniff_meta_charset(body));
    let encoding = label
        .as_deref()
        .and_then(|label| encoding_rs::Encoding::for_label(label.as_bytes()))
        .unwrap_or(encoding_rs::UTF_8);
    encoding.decode(body).0.into_owned()
}

fn charset_from_content_type(content_type: &str) -> Option<String> {
    let lower = content_type.to_ascii_lowercase();
    let index = lower.find("charset")?;
    let after = content_type[index + "charset".len()..].trim_start();
    let after = after.strip_prefix('=')?.trim_start();
    let after = after.trim_start_matches(['"', '\'']);
    let end = after
        .find([';', '"', '\'', ' ', '\t'])
        .unwrap_or(after.len());
    let label = after[..end].trim();
    if label.is_empty() {
        None
    } else {
        Some(label.to_string())
    }
}

fn sniff_meta_charset(body: &[u8]) -> Option<String> {
    let window = &body[..body.len().min(1024)];
    let lower = String::from_utf8_lossy(window).to_ascii_lowercase();
    for needle in ["<meta charset", "charset="] {
        let Some(index) = lower.find(needle) else {
            continue;
        };
        let after = &lower[index..];
        let Some(eq) = after.find('=') else {
            continue;
        };
        let value = after[eq + 1..].trim_start();
        let value = value.trim_start_matches(['"', '\'']);
        let end = value
            .find(['"', '\'', ';', '>', ' ', '\t', '\n', '\r'])
            .unwrap_or(value.len());
        let label = value[..end].trim();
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

    fn new_fake() -> Arc<FakeFetcher> {
        Arc::new(FakeFetcher::new())
    }

    fn hosts() -> Vec<String> {
        vec!["example.com".to_string()]
    }

    fn ok(status: u16, body: &[u8]) -> FetchResponse {
        FetchResponse {
            status,
            body: body.to_vec(),
            final_url: "https://example.com/".to_string(),
            ..FetchResponse::default()
        }
    }

    fn context(fake: &Arc<FakeFetcher>, interval: Duration) -> RequestContext {
        RequestContext::with_settings(Box::new(Arc::clone(fake)), interval)
    }

    #[test]
    fn sequential_requests_are_not_capped() {
        let fake = new_fake();
        fake.push(ok(200, b"a"));
        fake.push(ok(200, b"b"));
        let mut ctx = context(&fake, Duration::ZERO);
        assert_eq!(
            ctx.fetch("https://example.com/a", &hosts()).unwrap().status,
            200
        );
        assert_eq!(
            ctx.fetch("https://example.com/b", &hosts()).unwrap().status,
            200
        );
        assert_eq!(fake.call_count(), 2);
    }

    #[test]
    fn request_without_deadline_still_calls_network() {
        let fake = new_fake();
        fake.push(ok(200, b"a"));
        let mut ctx = context(&fake, Duration::ZERO);
        assert_eq!(
            ctx.fetch("https://example.com/a", &hosts()).unwrap().status,
            200
        );
        assert_eq!(fake.call_count(), 1);
    }

    #[test]
    fn per_host_throttle_delays_back_to_back_requests() {
        let fake = new_fake();
        fake.push(ok(200, b"a"));
        fake.push(ok(200, b"b"));
        let interval = Duration::from_millis(120);
        let mut ctx = context(&fake, interval);
        let start = Instant::now();
        ctx.fetch("https://example.com/a", &hosts()).unwrap();
        ctx.fetch("https://example.com/b", &hosts()).unwrap();
        assert!(start.elapsed() >= interval);
    }

    #[test]
    fn transient_retry_honours_retry_after_zero() {
        let fake = new_fake();
        let mut throttled = ok(503, b"");
        throttled
            .headers
            .push(("Retry-After".to_string(), "0".to_string()));
        fake.push(throttled);
        fake.push(ok(200, b"page"));
        let mut ctx = context(&fake, Duration::ZERO);
        let response = ctx.fetch("https://example.com/", &hosts()).unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(fake.call_count(), 2);
    }

    #[test]
    fn transient_retry_exhausts_after_two_attempts() {
        let fake = new_fake();
        for _ in 0..2 {
            let mut throttled = ok(503, b"");
            throttled
                .headers
                .push(("Retry-After".to_string(), "0".to_string()));
            fake.push(throttled);
        }
        let mut ctx = context(&fake, Duration::ZERO);
        assert_eq!(
            ctx.fetch("https://example.com/", &hosts())
                .unwrap_err()
                .to_string(),
            "discovery_retry_exhausted"
        );
        assert_eq!(fake.call_count(), 2);
    }

    #[test]
    fn retry_after_without_deadline_retries_instead_of_deferring() {
        let fake = new_fake();
        let mut throttled = ok(503, b"");
        throttled
            .headers
            .push(("Retry-After".to_string(), "0.02".to_string()));
        fake.push(throttled);
        fake.push(ok(200, b"page"));
        let mut ctx = context(&fake, Duration::ZERO);
        let response = ctx.fetch("https://example.com/", &hosts()).unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(fake.call_count(), 2);
    }

    #[test]
    fn conditional_304_passes_through_without_retry() {
        let fake = new_fake();
        fake.push(ok(304, b""));
        let mut ctx = context(&fake, Duration::ZERO);
        let response = ctx
            .fetch_conditional("https://example.com/", &hosts(), Some("\"etag\""), None)
            .unwrap();
        assert_eq!(response.status, 304);
        assert_eq!(fake.call_count(), 1);
        assert!(fake.calls()[0]
            .headers
            .iter()
            .any(|(name, value)| name == "If-None-Match" && value == "\"etag\""));
    }

    #[test]
    fn large_body_is_processed_in_full() {
        // Raw body and its decoded text are both above the old 4 MiB cap; the
        // full body must be read and decoded, not rejected.
        let size = 4 * 1024 * 1024 + 4096;
        assert!(size > 4 * 1024 * 1024);
        let fake = new_fake();
        fake.push(FetchResponse {
            status: 200,
            body: vec![b'a'; size],
            final_url: "https://example.com/".to_string(),
            ..FetchResponse::default()
        });
        let mut ctx = context(&fake, Duration::ZERO);
        let text = ctx.fetch_html("https://example.com/", &hosts()).unwrap();
        assert_eq!(text.len(), size);
        assert!(text.len() > 4 * 1024 * 1024);
        assert!(text.bytes().all(|byte| byte == b'a'));
    }

    #[test]
    fn unsupported_content_encoding_is_rejected() {
        let fake = new_fake();
        let mut compressed = ok(200, b"x");
        compressed.content_encoding = Some("br".to_string());
        fake.push(compressed);
        let mut ctx = context(&fake, Duration::ZERO);
        assert_eq!(
            ctx.fetch("https://example.com/", &hosts())
                .unwrap_err()
                .to_string(),
            "discovery_compressed_response"
        );
    }

    #[test]
    fn redirect_hops_are_revalidated() {
        let fake = new_fake();
        let mut redirect = ok(302, b"");
        redirect.location = Some("https://10.0.0.1/x".to_string());
        fake.push(redirect);
        let mut ctx = context(&fake, Duration::ZERO);
        assert_eq!(
            ctx.fetch("https://example.com/start", &hosts())
                .unwrap_err()
                .to_string(),
            "invalid_discovery_host"
        );

        let fake2 = new_fake();
        let mut redirect = ok(302, b"");
        redirect.location = Some("https://user@example.com/x".to_string());
        fake2.push(redirect);
        let mut ctx = context(&fake2, Duration::ZERO);
        assert_eq!(
            ctx.fetch("https://example.com/start", &hosts())
                .unwrap_err()
                .to_string(),
            "invalid_discovery_url"
        );
    }

    #[test]
    fn safe_redirect_is_followed_and_final_host_enforced() {
        let fake = new_fake();
        let mut redirect = ok(302, b"");
        redirect.location = Some("https://example.com/next".to_string());
        fake.push(redirect);
        fake.push(ok(200, b"final"));
        let mut ctx = context(&fake, Duration::ZERO);
        assert_eq!(
            ctx.fetch("https://example.com/start", &hosts())
                .unwrap()
                .status,
            200
        );
        assert_eq!(fake.call_count(), 2);

        // Final host outside page_hosts is rejected even though the hop was safe.
        let fake2 = new_fake();
        let mut redirect = ok(302, b"");
        redirect.location = Some("https://other.example/next".to_string());
        fake2.push(redirect);
        fake2.push(ok(200, b"final"));
        let mut ctx = context(&fake2, Duration::ZERO);
        assert!(ctx.fetch("https://example.com/start", &hosts()).is_err());
    }

    #[test]
    fn cancellation_aborts_before_any_request() {
        let fake = new_fake();
        let mut ctx = context(&fake, Duration::ZERO);
        let cancel = Arc::new(AtomicBool::new(true));
        let result = crate::operation::run(
            Arc::clone(&cancel),
            |_| {},
            || ctx.fetch("https://example.com/", &hosts()),
        );
        assert!(result.is_err());
        assert_eq!(fake.call_count(), 0);
    }

    #[test]
    fn post_request_carries_method_body_and_content_type() {
        let fake = new_fake();
        fake.push(ok(200, b"localized"));
        let mut ctx = context(&fake, Duration::ZERO);
        ctx.fetch_form(
            "https://example.com/zh",
            &hosts(),
            &[("lang".to_string(), "zh-CN".to_string())],
        )
        .unwrap();

        let call = &fake.calls()[0];
        assert_eq!(call.method, "POST");
        assert_eq!(
            call.content_type.as_deref(),
            Some("application/x-www-form-urlencoded")
        );
        assert_eq!(call.body.as_deref(), Some(&b"lang=zh-CN"[..]));
    }

    #[test]
    fn post_redirect_downgrades_to_get() {
        let fake = new_fake();
        let mut redirect = ok(302, b"");
        redirect.location = Some("https://example.com/after".to_string());
        fake.push(redirect);
        fake.push(ok(200, b"done"));

        let mut ctx = context(&fake, Duration::ZERO);
        ctx.fetch_form(
            "https://example.com/zh",
            &hosts(),
            &[("lang".to_string(), "zh-CN".to_string())],
        )
        .unwrap();

        let calls = fake.calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].method, "POST");
        assert_eq!(calls[1].method, "GET");
        assert!(calls[1].body.is_none());
    }

    #[test]
    fn cross_host_redirect_is_rejected_before_request() {
        let fake = new_fake();
        let mut redirect = ok(302, b"");
        redirect.location = Some("https://kaguragamesjp.com/product/x/".to_string());
        fake.push(redirect);
        fake.push(ok(200, b"should not be fetched"));

        let hosts = vec!["kaguragames.com".to_string()];
        let mut ctx = context(&fake, Duration::ZERO);
        assert_eq!(
            ctx.fetch("https://kaguragames.com/product/x/", &hosts)
                .unwrap_err()
                .to_string(),
            "invalid_discovery_url"
        );
        assert_eq!(fake.call_count(), 1);
    }

    #[test]
    fn initial_url_is_validated_before_request() {
        let fake = new_fake();
        let mut ctx = context(&fake, Duration::ZERO);
        assert_eq!(
            ctx.fetch("https://evil.example/x", &hosts())
                .unwrap_err()
                .to_string(),
            "invalid_discovery_url"
        );
        assert_eq!(
            ctx.fetch("http://example.com/x", &hosts())
                .unwrap_err()
                .to_string(),
            "invalid_discovery_url"
        );
        assert_eq!(
            ctx.fetch("https://10.0.0.1/x", &hosts())
                .unwrap_err()
                .to_string(),
            "invalid_discovery_host"
        );
        assert_eq!(fake.call_count(), 0);
    }

    #[test]
    fn challenge_titles_are_rejected() {
        for body in [
            "<html><head><title>Just a moment...</title></head></html>",
            "<html><head><title>Access denied</title></head></html>",
            "<html><head><title>Captcha</title></head></html>",
        ] {
            let fake = new_fake();
            fake.push(ok(200, body.as_bytes()));
            let mut ctx = context(&fake, Duration::ZERO);
            assert_eq!(
                ctx.fetch_html("https://example.com/", &hosts())
                    .unwrap_err()
                    .to_string(),
                "discovery_challenge"
            );
        }
    }

    #[test]
    fn charset_decoding_honours_content_type_meta_and_bom() {
        assert_eq!(
            decode_body(&[0xD6, 0xD0], Some("text/html; charset=gbk")),
            "中"
        );
        assert_eq!(decode_body(&[0xEF, 0xBB, 0xBF, b'h', b'i'], None), "hi");
        assert_eq!(decode_body(b"plain", None), "plain");
        let mut body = br#"<meta charset="gbk">"#.to_vec();
        body.extend_from_slice(&[0xD6, 0xD0]);
        assert_eq!(decode_body(&body, None), "<meta charset=\"gbk\">中");
    }

    #[test]
    fn cached_response_is_reused_without_new_request() {
        let fake = new_fake();
        fake.push(ok(200, b"page"));
        let mut ctx = context(&fake, Duration::ZERO);
        ctx.fetch("https://example.com/", &hosts()).unwrap();
        ctx.fetch("https://example.com/", &hosts()).unwrap();
        assert_eq!(fake.call_count(), 1);
    }

    #[test]
    fn request_errors_propagate_after_one_retry() {
        let fake = new_fake();
        fake.push_error("discovery_network_error");
        fake.push_error("discovery_network_error");
        let mut ctx = context(&fake, Duration::ZERO);
        assert_eq!(
            ctx.fetch("https://example.com/", &hosts())
                .unwrap_err()
                .to_string(),
            "discovery_network_error"
        );
        assert_eq!(fake.call_count(), 2);
    }

    #[test]
    fn operation_check_reports_cancellation() {
        let cancelled = Arc::new(AtomicBool::new(true));
        let result = crate::operation::run(Arc::clone(&cancelled), |_| {}, crate::operation::check);
        assert!(result.is_err());
        let result = crate::operation::run(
            Arc::new(AtomicBool::new(false)),
            |_| {},
            crate::operation::check,
        );
        assert!(result.is_ok());
    }

    /// `Read` source that yields fixed data and can flip a cancel flag on a
    /// chosen read number.
    #[test]
    fn retry_after_parses_seconds_and_falls_back() {
        assert_eq!(parse_retry_after("0"), Duration::ZERO);
        assert_eq!(parse_retry_after("2.5"), Duration::from_secs_f64(2.5));
        assert_eq!(
            parse_retry_after("Wed, 21 Oct 2015 07:28:00 GMT"),
            Duration::from_secs(1)
        );
        assert_eq!(parse_retry_after("-1"), Duration::from_secs(1));
    }

    fn local_request(url: String) -> FetchRequest {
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
        let mut fetcher = ReqwestFetcher::new().unwrap();
        // Test server only; production keeps its existing proxy policy.
        fetcher.client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .cookie_store(true)
            .build()
            .unwrap();
        fetcher
    }

    fn read_request_headers(socket: &mut std::net::TcpStream) {
        use std::io::{BufRead, BufReader};
        let mut reader = BufReader::new(socket);
        loop {
            let mut line = String::new();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" {
                break;
            }
        }
    }

    #[test]
    fn real_transport_cookie_redirect_deletion_and_isolation() {
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for response in [
                "HTTP/1.1 302 Found\r\nLocation: /next\r\nSet-Cookie: session=abc; Path=/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                "HTTP/1.1 200 OK\r\nSet-Cookie: session=; Max-Age=0; Path=/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            ] {
                let (mut socket, _) = listener.accept().unwrap();
                let mut request = String::new();
                let mut reader = BufReader::new(&mut socket);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" { break; }
                    request.push_str(&line);
                }
                requests.push(request.to_ascii_lowercase());
                socket.write_all(response.as_bytes()).unwrap();
            }
            requests
        });
        let fetcher = local_fetcher();
        assert_eq!(
            fetcher
                .fetch(&local_request(format!("{base}/start")))
                .unwrap()
                .status,
            302
        );
        fetcher
            .fetch(&local_request(format!("{base}/next")))
            .unwrap();
        fetcher
            .fetch(&local_request(format!("{base}/after")))
            .unwrap();
        local_fetcher()
            .fetch(&local_request(format!("{base}/isolated")))
            .unwrap();
        let requests = server.join().unwrap();
        assert!(!requests[0].contains("cookie:"));
        assert!(requests[1].contains("cookie: session=abc"));
        assert!(!requests[2].contains("cookie:"));
        assert!(!requests[3].contains("cookie:"));
    }

    #[test]
    fn form_roundtrips_through_real_transport() {
        use std::{
            io::{BufRead, BufReader, Read, Write},
            net::TcpListener,
        };
        struct Loopback {
            fetcher: ReqwestFetcher,
            url: String,
        }
        impl Fetcher for Loopback {
            fn fetch(&self, request: &FetchRequest) -> Result<FetchResponse> {
                let mut request = request.clone();
                request.url.clone_from(&self.url);
                self.fetcher.fetch(&request)
            }
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':') {
                    if name.eq_ignore_ascii_case("content-length") {
                        length = value.trim().parse().unwrap();
                    }
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .unwrap();
            url::form_urlencoded::parse(&body)
                .into_owned()
                .collect::<Vec<_>>()
        });
        let mut context = RequestContext::with_settings(
            Box::new(Loopback {
                fetcher: local_fetcher(),
                url,
            }),
            Duration::ZERO,
        );
        let fields = vec![
            ("lang".to_string(), "简体 中文~".to_string()),
            ("lang".to_string(), "en".to_string()),
        ];
        context
            .fetch_form("https://example.com/", &hosts(), &fields)
            .unwrap();
        assert_eq!(server.join().unwrap(), fields);
    }

    #[test]
    fn real_transport_cancels_while_waiting_for_headers_or_body() {
        use std::{io::Write, net::TcpListener, sync::mpsc};
        for send_headers in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/", listener.local_addr().unwrap());
            let flag = Arc::new(AtomicBool::new(false));
            let cancel = Arc::clone(&flag);
            let (release, wait) = mpsc::channel();
            let server = std::thread::spawn(move || {
                let (mut socket, _) = listener.accept().unwrap();
                read_request_headers(&mut socket);
                if send_headers {
                    socket
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\npart")
                        .unwrap();
                }
                // Give the client its headers, then hold the response open.
                // These durations belong to the fixture, not a product limit.
                std::thread::sleep(Duration::from_millis(100));
                cancel.store(true, Ordering::Relaxed);
                let _ = wait.recv_timeout(Duration::from_secs(5));
            });
            let fetcher = local_fetcher();
            let start = Instant::now();
            let error = crate::operation::with_cancel(flag, || fetcher.fetch(&local_request(url)))
                .unwrap_err();
            release.send(()).unwrap();
            server.join().unwrap();
            assert_eq!(error.to_string(), "task_cancelled");
            assert!(
                start.elapsed() < Duration::from_secs(2),
                "cancellation waited for request timeout"
            );
        }
    }

    #[test]
    fn real_transport_reads_the_complete_large_body() {
        use std::{io::Write, net::TcpListener};
        let data: Vec<u8> = (0..9 * 1024 * 1024).map(|i| (i % 251) as u8).collect();
        let payload = data.clone();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            read_request_headers(&mut socket);
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                payload.len()
            )
            .unwrap();
            socket.write_all(&payload).unwrap();
        });
        let result = local_fetcher().fetch(&local_request(url)).unwrap();
        server.join().unwrap();
        assert_eq!(result.body, data);
    }

    #[test]
    fn transient_and_redirect_classification() {
        for status in [429, 500, 502, 503, 504] {
            assert!(is_transient(status), "{status}");
        }
        assert!(!is_transient(200));
        assert!(!is_transient(404));
        for status in [301, 302, 303, 307, 308] {
            assert!(is_redirect(status), "{status}");
        }
        assert!(!is_redirect(200));
    }
}
