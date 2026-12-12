use base64::Engine;
use patchhub_core::installer::service::{LocalArchiveFormat, LocalArchiveInput};
use patchhub_core::projection::DomainError;
use patchhub_protocol::*;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
use uuid::Uuid;

use crate::runtime;

pub const PREFERRED_PORT: u16 = 47625;
const CSP_BASE: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'";
const UPLOAD_CHUNK: usize = 256 * 1024;

struct HttpErr(u16, String, Option<String>);
impl HttpErr {
    fn of(status: u16, code: &str) -> Self {
        Self(status, code.into(), None)
    }
    fn msg(status: u16, code: &str, detail: impl Into<String>) -> Self {
        Self(status, code.into(), Some(detail.into()))
    }
    fn domain(e: DomainError) -> Self {
        let st = if e.code.ends_with("_busy")
            || matches!(
                e.code.as_str(),
                "app_closing"
                    | "plugin_update_in_progress"
                    | "source_task_running"
                    | "remote_closed"
            ) {
            409
        } else if matches!(
            e.code.as_str(),
            "not_found" | "source_not_found" | "task_not_found" | "game_not_found"
        ) {
            404
        } else {
            422
        };
        Self(st, e.code, e.detail)
    }
}

#[derive(Clone)]
struct GameEntry {
    instance_id: String,
    appid: u64,
    game: Value,
}

#[derive(Clone)]
struct TaskRec {
    task_id: String,
    method: String,
    source_id: Option<String>,
    running: bool,
    cancel_requested: bool,
    cancel: Arc<AtomicBool>,
    progress: Value,
    result: Option<Value>,
    error: Option<Value>,
}

impl TaskRec {
    fn new(
        task_id: String,
        method: &str,
        source_id: Option<String>,
        cancel: Arc<AtomicBool>,
    ) -> Self {
        Self {
            task_id,
            method: method.into(),
            source_id,
            running: true,
            cancel_requested: false,
            cancel,
            progress: Value::Null,
            result: None,
            error: None,
        }
    }
    fn snapshot(&self) -> Value {
        json!({
            "task_id": self.task_id, "method": self.method, "running": self.running,
            "cancel_requested": self.cancel_requested, "progress": self.progress,
            "result": self.result, "error": self.error, "control_error": Value::Null, "diagnostics": [],
        })
    }
    fn finish(&mut self, outcome: Result<Value, DomainError>) {
        self.running = false;
        match outcome {
            Ok(v) => self.result = Some(v),
            Err(e) => {
                let d = e.detail.unwrap_or_else(|| e.code.clone());
                self.error = Some(json!({"code": e.code, "detail": d}));
            }
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Gate {
    closing: bool,
    app_update_gate: bool,
    host_install_busy: bool,
}

struct Session {
    gen: u64,
    url: String,
    host_hdr: String,
    key: String,
    assets: PathBuf,
    host: HostInputs,
    addr: SocketAddr,
    stopped: Arc<AtomicBool>,
    cleaned: bool,
    recv_cancel: Option<Arc<AtomicBool>>,
    installation: Option<Value>,
    next_gid: u64,
    games: HashMap<String, GameEntry>,
    tasks: HashMap<String, TaskRec>,
    installs: HashMap<String, TaskRec>,
    install_order: VecDeque<String>,
}

struct Controller {
    session: Mutex<Option<Session>>,
    gate: Mutex<Gate>,
    write_lock: Mutex<()>,
    last_pin: Mutex<Option<u32>>,
    gen: AtomicU64,
    sink: Mutex<Box<dyn FnMut(Value) + Send>>,
}

impl Controller {
    fn new(sink: impl FnMut(Value) + Send + 'static) -> Arc<Self> {
        Arc::new(Self {
            session: Mutex::new(None),
            gate: Mutex::new(Gate::default()),
            write_lock: Mutex::new(()),
            last_pin: Mutex::new(None),
            gen: AtomicU64::new(0),
            sink: Mutex::new(Box::new(sink)),
        })
    }
    fn emit(&self, v: Value) {
        if let Ok(mut s) = self.sink.lock() {
            s(v);
        }
    }
    fn with_gen<R>(
        &self,
        gen: u64,
        f: impl FnOnce(&mut Session) -> Result<R, HttpErr>,
    ) -> Result<R, HttpErr> {
        let mut g = self.session.lock().unwrap();
        let s = g
            .as_mut()
            .filter(|s| s.gen == gen)
            .ok_or_else(|| HttpErr::of(409, "remote_closed"))?;
        f(s)
    }
    fn host(&self, gen: u64) -> Result<HostInputs, HttpErr> {
        self.with_gen(gen, |s| Ok(s.host.clone()))
    }
    fn status(&self) -> Value {
        match self.session.lock().unwrap().as_ref() {
            Some(s) => {
                json!({"enabled": true, "url": s.url, "access_key": s.key, "receiving": s.recv_cancel.is_some()})
            }
            None => json!({"enabled": false, "url": null, "access_key": null, "receiving": false}),
        }
    }
    fn check_gate(&self) -> Result<(), HttpErr> {
        let g = *self.gate.lock().unwrap();
        if g.closing {
            return Err(HttpErr::of(409, "app_closing"));
        }
        if g.app_update_gate {
            return Err(HttpErr::of(409, "plugin_update_in_progress"));
        }
        Ok(())
    }
    fn start(
        self: &Arc<Self>,
        address: &str,
        port: Option<u16>,
        assets: PathBuf,
        host: HostInputs,
    ) -> Result<Value, DomainError> {
        let mut guard = self.session.lock().unwrap();
        if guard.is_some() {
            return Err(DomainError::code("remote_busy"));
        }
        let ip: Ipv4Addr = address
            .parse()
            .map_err(|_| DomainError::new("invalid_address", "请选择本机 IPv4 地址"))?;
        if ip.is_multicast() || ip.is_unspecified() {
            return Err(DomainError::new("invalid_address", "请选择本机 IPv4 地址"));
        }
        for name in ["index.html", "app.js", "style.css"] {
            if !assets.join(name).is_file() {
                return Err(DomainError::new("remote_asset_missing", name));
            }
        }
        let listener = match port {
            Some(p) => TcpListener::bind(SocketAddr::from((ip, p))),
            None => TcpListener::bind(SocketAddr::from((ip, PREFERRED_PORT))).or_else(|e| {
                if matches!(
                    e.kind(),
                    io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied
                ) {
                    TcpListener::bind(SocketAddr::from((ip, 0)))
                } else {
                    Err(e)
                }
            }),
        }
        .map_err(DomainError::from_operation)?;
        let addr = listener.local_addr().map_err(DomainError::from_operation)?;
        let pin = next_pin(&self.last_pin)?;
        let key = format!("{pin:06}");
        let host_hdr = format!("{}:{}", addr.ip(), addr.port());
        let url = format!("http://{host_hdr}");
        let gen = self.gen.fetch_add(1, Ordering::SeqCst) + 1;
        let stopped = Arc::new(AtomicBool::new(false));
        *guard = Some(Session {
            gen,
            url: url.clone(),
            host_hdr,
            key: key.clone(),
            assets,
            host,
            addr,
            stopped: Arc::clone(&stopped),
            cleaned: false,
            recv_cancel: None,
            installation: None,
            next_gid: 0,
            games: HashMap::new(),
            tasks: HashMap::new(),
            installs: HashMap::new(),
            install_order: VecDeque::new(),
        });
        drop(guard);
        let ctrl = Arc::clone(self);
        thread::spawn(move || loop {
            match listener.accept() {
                Ok((stream, _)) if !stopped.load(Ordering::Acquire) => {
                    let c = Arc::clone(&ctrl);
                    thread::spawn(move || handle_conn(c, stream, gen));
                }
                Ok(_) => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        });
        Ok(json!({"enabled": true, "url": url, "access_key": key, "receiving": false}))
    }
    fn stop(&self) -> Value {
        if let Some(s) = self.session.lock().unwrap().take() {
            s.stopped.store(true, Ordering::SeqCst);
            if let Some(c) = s.recv_cancel {
                c.store(true, Ordering::SeqCst);
            }
            for t in s.tasks.values().chain(s.installs.values()) {
                t.cancel.store(true, Ordering::SeqCst);
            }
            let _ = TcpStream::connect_timeout(&s.addr, Duration::from_millis(150));
        }
        self.status()
    }
}

fn rand_bytes<const N: usize>() -> Result<[u8; N], DomainError> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|e| DomainError::new("rng_failed", e.to_string()))?;
    Ok(b)
}
fn next_pin(last: &Mutex<Option<u32>>) -> Result<u32, DomainError> {
    let mut g = last.lock().unwrap();
    loop {
        let pin = u32::from_le_bytes(rand_bytes::<4>()?) % 1_000_000;
        if Some(pin) != *g {
            *g = Some(pin);
            return Ok(pin);
        }
    }
}
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (&x, &y)| acc | (x ^ y)) == 0
}

struct Req {
    method: String,
    path: String,
    query: Option<String>,
    headers: HashMap<String, String>,
}

fn read_head(r: &mut BufReader<TcpStream>) -> io::Result<Option<Req>> {
    let mut line = String::new();
    if r.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let mut parts = line.trim_end_matches(['\r', '\n']).split_whitespace();
    let method = parts.next().ok_or(io::ErrorKind::InvalidData)?.to_string();
    let target = parts.next().ok_or(io::ErrorKind::InvalidData)?;
    let (path, query) = target
        .split_once('?')
        .map_or((target.into(), None), |(p, q)| (p.into(), Some(q.into())));
    let (mut headers, mut total) = (HashMap::new(), line.len());
    loop {
        line.clear();
        let n = r.read_line(&mut line)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        total += n;
        if total > 64 * 1024 || headers.len() >= 128 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let t = line.trim_end_matches(['\r', '\n']);
        if t.is_empty() {
            break;
        }
        if let Some((k, v)) = t.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    Ok(Some(Req {
        method,
        path,
        query,
        headers,
    }))
}

fn is_chunked(h: &HashMap<String, String>) -> bool {
    h.get("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"))
}
fn content_len(h: &HashMap<String, String>) -> Result<Option<u64>, HttpErr> {
    h.get("content-length")
        .map(|v| {
            v.parse::<u64>()
                .map_err(|_| HttpErr::of(400, "invalid_request"))
        })
        .transpose()
}

fn read_chunked(
    r: &mut BufReader<TcpStream>,
    w: &mut impl Write,
    limit: Option<u64>,
    cancel: Option<&AtomicBool>,
) -> io::Result<u64> {
    let (mut total, mut line, mut buf) = (0u64, String::new(), vec![0u8; UPLOAD_CHUNK]);
    loop {
        if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        line.clear();
        if r.read_line(&mut line)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let hex = line.trim().split(';').next().unwrap_or("").trim();
        let mut rem = u64::from_str_radix(hex, 16).map_err(|_| io::ErrorKind::InvalidData)?;
        if rem == 0 {
            loop {
                line.clear();
                if r.read_line(&mut line)? == 0 || line.trim_end_matches(['\r', '\n']).is_empty() {
                    break;
                }
            }
            return Ok(total);
        }
        while rem > 0 {
            if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let want = (rem as usize).min(buf.len());
            let n = r.read(&mut buf[..want])?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            total += n as u64;
            if limit.is_some_and(|m| total > m) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            w.write_all(&buf[..n])?;
            rem -= n as u64;
        }
        r.read_exact(&mut [0u8; 2])?;
    }
}

fn read_json(
    r: &mut BufReader<TcpStream>,
    h: &HashMap<String, String>,
    allow_empty: bool,
) -> Result<serde_json::Map<String, Value>, HttpErr> {
    let mut raw = Vec::new();
    if is_chunked(h) {
        read_chunked(r, &mut raw, Some(4 * 1024 * 1024), None)
            .map_err(|_| HttpErr::of(400, "invalid_request"))?;
    } else if let Some(len) = content_len(h)? {
        if len > 4 * 1024 * 1024 {
            return Err(HttpErr::of(400, "invalid_request"));
        }
        raw.resize(len as usize, 0);
        r.read_exact(&mut raw)
            .map_err(|_| HttpErr::of(400, "invalid_request"))?;
    }
    if raw.is_empty() {
        return if allow_empty {
            Ok(Default::default())
        } else {
            Err(HttpErr::of(400, "invalid_request"))
        };
    }
    match serde_json::from_slice::<Value>(&raw)
        .map_err(|e| HttpErr::msg(400, "invalid_request", e.to_string()))?
    {
        Value::Object(m) => Ok(m),
        _ => Err(HttpErr::msg(400, "invalid_request", "需要 JSON 对象")),
    }
}

fn write_resp(s: &mut TcpStream, method: &str, status: u16, ct: &str, csp: &str, body: &[u8]) {
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        422 => "Unprocessable Entity",
        500 => "Internal Server Error",
        507 => "Insufficient Storage",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\n\
         X-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
         Content-Security-Policy: {csp}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = s.write_all(head.as_bytes());
    if method != "HEAD" {
        let _ = s.write_all(body);
    }
    let _ = s.flush();
}
fn write_json(s: &mut TcpStream, method: &str, status: u16, v: &Value) {
    let body = serde_json::to_vec(v).unwrap_or_else(|_| b"{}".to_vec());
    write_resp(
        s,
        method,
        status,
        "application/json; charset=utf-8",
        CSP_BASE,
        &body,
    );
}
fn write_err(s: &mut TcpStream, method: &str, e: HttpErr) {
    let d = e.2.unwrap_or_else(|| e.1.clone());
    write_json(s, method, e.0, &json!({"code": e.1, "detail": d}));
}

fn handle_conn(ctrl: Arc<Controller>, stream: TcpStream, gen: u64) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let mut reader = BufReader::new(stream);
    let Ok(Some(req)) = read_head(&mut reader) else {
        return;
    };
    let Ok((host_hdr, url, key, assets)) = ctrl.with_gen(gen, |s| {
        Ok((
            s.host_hdr.clone(),
            s.url.clone(),
            s.key.clone(),
            s.assets.clone(),
        ))
    }) else {
        write_err(
            reader.get_mut(),
            &req.method,
            HttpErr::of(403, "invalid_host"),
        );
        return;
    };
    if req.headers.get("host").map(String::as_str) != Some(host_hdr.as_str()) {
        write_err(
            reader.get_mut(),
            &req.method,
            HttpErr::of(403, "invalid_host"),
        );
        return;
    }
    if !req.path.starts_with("/api/") {
        serve_static(&mut reader, &req, &assets);
        return;
    }
    let auth = req
        .headers
        .get("authorization")
        .map(String::as_str)
        .unwrap_or("");
    if !ct_eq(auth.as_bytes(), format!("Bearer {key}").as_bytes()) {
        write_err(
            reader.get_mut(),
            &req.method,
            HttpErr::of(401, "unauthorized"),
        );
        return;
    }
    if !matches!(req.method.as_str(), "GET" | "HEAD")
        && req.headers.get("origin").map(String::as_str) != Some(url.as_str())
    {
        write_err(
            reader.get_mut(),
            &req.method,
            HttpErr::of(403, "invalid_origin"),
        );
        return;
    }
    if let Err(e) = ctrl.check_gate() {
        write_err(reader.get_mut(), &req.method, e);
        return;
    }
    match dispatch(&ctrl, &mut reader, &req, gen) {
        Ok((st, v)) => write_json(reader.get_mut(), &req.method, st, &v),
        Err(e) => write_err(reader.get_mut(), &req.method, e),
    }
}

fn serve_static(r: &mut BufReader<TcpStream>, req: &Req, assets: &Path) {
    let asset = match req.path.as_str() {
        "/" | "/index.html" => Some(("index.html", "text/html; charset=utf-8")),
        "/app.js" => Some(("app.js", "application/javascript; charset=utf-8")),
        "/style.css" => Some(("style.css", "text/css; charset=utf-8")),
        _ => None,
    };
    let Some((name, ct)) = asset.filter(|_| matches!(req.method.as_str(), "GET" | "HEAD")) else {
        write_err(r.get_mut(), &req.method, HttpErr::of(404, "not_found"));
        return;
    };
    let Ok(bytes) = fs::read(assets.join(name)) else {
        write_err(r.get_mut(), &req.method, HttpErr::of(500, "remote_failed"));
        return;
    };
    if name == "index.html" {
        let Ok(nb) = rand_bytes::<18>() else {
            write_err(r.get_mut(), &req.method, HttpErr::of(500, "remote_failed"));
            return;
        };
        let nonce = base64::engine::general_purpose::URL_SAFE.encode(nb);
        let csp = CSP_BASE.replacen(
            "style-src 'self'",
            &format!("style-src 'self' 'nonce-{nonce}'"),
            1,
        );
        let html = String::from_utf8_lossy(&bytes).replacen("__PATCHHUB_STYLE_NONCE__", &nonce, 1);
        write_resp(r.get_mut(), &req.method, 200, ct, &csp, html.as_bytes());
    } else {
        write_resp(r.get_mut(), &req.method, 200, ct, CSP_BASE, &bytes);
    }
}

fn field_str(m: &serde_json::Map<String, Value>, k: &str) -> Result<String, HttpErr> {
    m.get(k)
        .and_then(Value::as_str)
        .map(Into::into)
        .ok_or_else(|| HttpErr::msg(400, "invalid_request", format!("无效字段：{k}")))
}
fn field_bool(m: &serde_json::Map<String, Value>, k: &str) -> Result<bool, HttpErr> {
    m.get(k)
        .and_then(Value::as_bool)
        .ok_or_else(|| HttpErr::msg(400, "invalid_request", format!("无效字段：{k}")))
}

fn dispatch(
    ctrl: &Arc<Controller>,
    r: &mut BufReader<TcpStream>,
    req: &Req,
    gen: u64,
) -> Result<(u16, Value), HttpErr> {
    let parts: Vec<&str> = req.path.trim_start_matches('/').split('/').collect();
    match (req.method.as_str(), parts.as_slice()) {
        ("GET", ["api", "games"]) => Ok((200, api_games(ctrl, gen)?)),
        ("GET", ["api", "games", "artwork"]) => {
            Ok((200, api_artwork(ctrl, gen, req.query.as_deref())?))
        }
        ("GET", ["api", "games", "installations", "current"]) => Ok((
            200,
            json!({"installation": ctrl.with_gen(gen, |s| Ok(s.installation.clone()))?}),
        )),
        ("POST", ["api", "games", gid, "installations"]) => {
            Ok((202, api_upload(ctrl, r, req, gen, gid)?))
        }
        ("GET", ["api", "sources"]) => {
            let snap = runtime::execute(
                &RequestParams::ListSources(HostParams {
                    host: ctrl.host(gen)?,
                }),
                "",
            )
            .map_err(HttpErr::domain)?;
            Ok((
                200,
                json!({"sources": snap["sources"], "settings_revision": snap["settings_revision"]}),
            ))
        }
        ("GET", ["api", "script-prompt"]) => Ok((
            200,
            runtime::execute(
                &RequestParams::GetScriptSourcePrompt(HostParams {
                    host: ctrl.host(gen)?,
                }),
                "",
            )
            .map_err(HttpErr::domain)?,
        )),
        ("POST", ["api", "sources"]) => {
            let code = field_str(&read_json(r, &req.headers, false)?, "code")?;
            let mut val = {
                let _lk = ctrl.write_lock.lock().unwrap();
                runtime::execute(
                    &RequestParams::ImportScriptSource(ImportScriptSourceParams {
                        host: ctrl.host(gen)?,
                        source_id: None,
                        api_version: 1,
                        code,
                    }),
                    "",
                )
                .map_err(HttpErr::domain)?
            };
            ctrl.emit(json!({"event": "sources_changed"}));
            if val["rule"]["role"].as_str() == Some("publisher")
                && val["rule"]["enabled"].as_bool() == Some(true)
            {
                if let Some(sid) = val["rule"]["id"].as_str().map(Into::into) {
                    match spawn_update(ctrl, gen, sid, true) {
                        Ok(tid) => {
                            val["task_id"] = json!(tid);
                        }
                        Err(e) => {
                            val["task_error"] =
                                json!({"code": e.1, "detail": e.2.unwrap_or_else(|| e.1.clone())});
                        }
                    }
                }
            }
            Ok((200, val))
        }
        ("POST", ["api", "updates"]) => {
            let body = read_json(r, &req.headers, true)?;
            let force = if body.contains_key("force") {
                field_bool(&body, "force")?
            } else {
                false
            };
            let (host, active) = ctrl.with_gen(gen, |s| {
                let a = s
                    .tasks
                    .values()
                    .filter(|t| t.method == "update_source" && t.running)
                    .filter_map(|t| t.source_id.clone())
                    .collect();
                Ok((s.host.clone(), a))
            })?;
            let targets = runtime::execute(
                &RequestParams::SourceUpdateTargets(SourceUpdateTargetsParams {
                    host,
                    active_source_ids: active,
                }),
                "",
            )
            .map_err(HttpErr::domain)?;
            let (mut tasks, mut task_ids) = (Vec::new(), Vec::new());
            for sid in targets["source_ids"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                let tid = spawn_update(ctrl, gen, sid.into(), force)?;
                task_ids.push(json!(tid));
                tasks.push(json!({"source_id": sid, "task_id": tid}));
            }
            Ok((200, json!({"task_ids": task_ids, "tasks": tasks})))
        }
        ("DELETE", ["api", "sources", id]) => {
            let res = {
                let _lk = ctrl.write_lock.lock().unwrap();
                runtime::execute(
                    &RequestParams::RemoveSource(RemoveSourceParams {
                        host: ctrl.host(gen)?,
                        source_id: (*id).into(),
                    }),
                    "",
                )
                .map_err(HttpErr::domain)?
            };
            let _ = ctrl.with_gen(gen, |s| {
                s.tasks
                    .retain(|_, t| t.running || t.source_id.as_deref() != Some(*id));
                Ok(())
            });
            ctrl.emit(json!({"event": "sources_changed"}));
            Ok((200, res))
        }
        ("GET", ["api", "sources", id, "script"]) => Ok((
            200,
            runtime::execute(
                &RequestParams::GetScriptSource(GetScriptSourceParams {
                    host: ctrl.host(gen)?,
                    source_id: (*id).into(),
                }),
                "",
            )
            .map_err(HttpErr::domain)?,
        )),
        ("PUT", ["api", "sources", id, op]) => {
            let body = read_json(r, &req.headers, false)?;
            let host = ctrl.host(gen)?;
            let p = match *op {
                "script" => RequestParams::ImportScriptSource(ImportScriptSourceParams {
                    host,
                    source_id: Some((*id).into()),
                    api_version: 1,
                    code: field_str(&body, "code")?,
                }),
                "enabled" => RequestParams::SetSourceEnabled(SetSourceEnabledParams {
                    host,
                    source_id: (*id).into(),
                    enabled: field_bool(&body, "enabled")?,
                }),
                "name" => RequestParams::SetSourceName(SetSourceNameParams {
                    host,
                    source_id: (*id).into(),
                    name: field_str(&body, "name")?,
                }),
                "interval" => {
                    RequestParams::SetSourceUpdateInterval(SetSourceUpdateIntervalParams {
                        host,
                        source_id: (*id).into(),
                        interval_hours: body
                            .get("interval_hours")
                            .and_then(Value::as_u64)
                            .ok_or_else(|| HttpErr::of(400, "invalid_request"))?,
                    })
                }
                _ => return Err(HttpErr::of(404, "not_found")),
            };
            let res = {
                let _lk = ctrl.write_lock.lock().unwrap();
                runtime::execute(&p, "").map_err(HttpErr::domain)?
            };
            ctrl.emit(json!({"event": "sources_changed"}));
            Ok((200, res))
        }
        ("POST", ["api", "sources", id, "updates"]) => {
            let body = read_json(r, &req.headers, true)?;
            let force = if body.contains_key("force") {
                field_bool(&body, "force")?
            } else {
                false
            };
            let snap = runtime::execute(
                &RequestParams::ListSources(HostParams {
                    host: ctrl.host(gen)?,
                }),
                "",
            )
            .map_err(HttpErr::domain)?;
            let src = snap["sources"]
                .as_array()
                .and_then(|a| a.iter().find(|s| s["id"].as_str() == Some(*id)))
                .ok_or_else(|| HttpErr::of(404, "source_not_found"))?;
            if src["role"].as_str() != Some("publisher") {
                return Err(HttpErr::of(422, "invalid_source_role"));
            }
            Ok((
                200,
                json!({"task_id": spawn_update(ctrl, gen, (*id).into(), force)?}),
            ))
        }
        ("GET", ["api", "tasks", id]) => ctrl.with_gen(gen, |s| {
            s.installs
                .get(*id)
                .or_else(|| s.tasks.get(*id))
                .map(|t| (200, t.snapshot()))
                .ok_or_else(|| HttpErr::of(404, "task_not_found"))
        }),
        ("POST", ["api", "tasks", id, "cancel"]) => {
            let _ = read_json(r, &req.headers, true)?;
            ctrl.with_gen(gen, |s| {
                let t = s
                    .installs
                    .get_mut(*id)
                    .or_else(|| s.tasks.get_mut(*id))
                    .ok_or_else(|| HttpErr::of(404, "task_not_found"))?;
                t.cancel_requested = true;
                t.cancel.store(true, Ordering::SeqCst);
                Ok((200, t.snapshot()))
            })
        }
        _ => {
            if parts.len() >= 3
                && parts[1] == "tasks"
                && !ctrl
                    .with_gen(gen, |s| {
                        Ok(s.installs.contains_key(parts[2]) || s.tasks.contains_key(parts[2]))
                    })
                    .unwrap_or(false)
            {
                return Err(HttpErr::of(404, "task_not_found"));
            }
            Err(HttpErr::of(404, "not_found"))
        }
    }
}

fn api_games(ctrl: &Controller, gen: u64) -> Result<Value, HttpErr> {
    let report = runtime::execute(
        &RequestParams::Scan(HostParams {
            host: ctrl.host(gen)?,
        }),
        "",
    )
    .map_err(HttpErr::domain)?;
    let installs = report["installs"].as_array().cloned().unwrap_or_default();
    let rows: Vec<&Value> = installs
        .iter()
        .filter_map(|r| r.get("game"))
        .filter(|g| g["availability"].as_str() == Some("installed"))
        .collect();
    let mut counts: HashMap<u64, usize> = HashMap::new();
    for g in &rows {
        if let Some(a) = g["appid"].as_u64() {
            *counts.entry(a).or_insert(0) += 1;
        }
    }
    ctrl.with_gen(gen, |s| {
        let prev: HashMap<String, String> = s
            .games
            .iter()
            .map(|(k, v)| (v.instance_id.clone(), k.clone()))
            .collect();
        s.games.clear();
        let mut out = Vec::with_capacity(rows.len());
        for g in rows {
            let (Some(inst), Some(appid)) = (g["instance_id"].as_str(), g["appid"].as_u64()) else {
                continue;
            };
            let gid = prev.get(inst).cloned().unwrap_or_else(|| {
                s.next_gid += 1;
                s.next_gid.to_string()
            });
            let name = g["localized_name"]
                .as_str()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .or_else(|| g["name"].as_str())
                .unwrap_or("");
            let mut item = json!({"game_id": gid, "appid": appid, "name": name});
            if counts.get(&appid).copied().unwrap_or(0) > 1 {
                if let Some(lib) = g["library_path"].as_str() {
                    item["library"] = json!(lib);
                }
            }
            s.games.insert(
                gid,
                GameEntry {
                    instance_id: inst.into(),
                    appid,
                    game: item.clone(),
                },
            );
            out.push(item);
        }
        Ok(json!({"games": out}))
    })
}

fn api_artwork(ctrl: &Controller, gen: u64, query: Option<&str>) -> Result<Value, HttpErr> {
    let vals: Vec<&str> = query
        .unwrap_or("")
        .split('&')
        .filter_map(|p| p.split_once('='))
        .filter(|(k, _)| *k == "appids")
        .map(|(_, v)| v)
        .collect();
    if vals.len() != 1 || vals[0].is_empty() {
        return Err(HttpErr::of(400, "invalid_request"));
    }
    let (host, allowed) = ctrl.with_gen(gen, |s| {
        Ok((
            s.host.clone(),
            s.games.values().map(|g| g.appid).collect::<HashSet<_>>(),
        ))
    })?;
    let (mut appids, mut seen) = (Vec::new(), HashSet::new());
    for part in vals[0].split(',') {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return Err(HttpErr::of(400, "invalid_request"));
        }
        let id = part
            .parse::<u64>()
            .map_err(|_| HttpErr::of(400, "invalid_request"))?;
        if !allowed.contains(&id) {
            return Err(HttpErr::of(404, "game_not_found"));
        }
        if seen.insert(id) {
            appids.push(u32::try_from(id).map_err(|_| HttpErr::of(400, "invalid_request"))?);
        }
    }
    let res = runtime::execute(
        &RequestParams::SteamLibraryArtwork(SteamLibraryArtworkParams { host, appids }),
        "",
    )
    .map_err(HttpErr::domain)?;
    ctrl.host(gen)?;
    Ok(res)
}

fn spawn_update(
    ctrl: &Arc<Controller>,
    gen: u64,
    source_id: String,
    force: bool,
) -> Result<String, HttpErr> {
    let (tid, cancel) = (Uuid::new_v4().to_string(), Arc::new(AtomicBool::new(false)));
    let host = ctrl.with_gen(gen, |s| {
        s.tasks
            .retain(|_, t| t.running || t.source_id.as_deref() != Some(source_id.as_str()));
        s.tasks.insert(
            tid.clone(),
            TaskRec::new(
                tid.clone(),
                "update_source",
                Some(source_id.clone()),
                Arc::clone(&cancel),
            ),
        );
        Ok(s.host.clone())
    })?;
    let (c, id) = (Arc::clone(ctrl), tid.clone());
    thread::spawn(move || {
        let p = RequestParams::UpdateSource(UpdateSourceParams {
            host,
            source_id,
            force,
        });
        let out = patchhub_core::operation::with_cancel(Arc::clone(&cancel), || {
            runtime::execute_streaming_with_browser(&p, &cancel, None, &mut |ev| {
                if ev["event"].as_str() == Some("source_progress") {
                    let _ = c.with_gen(gen, |s| {
                        if let Some(t) = s.tasks.get_mut(&id) {
                            t.progress = ev;
                        }
                        Ok(())
                    });
                }
            })
        });
        let _ = c.with_gen(gen, |s| {
            if let Some(t) = s.tasks.get_mut(&id) {
                t.finish(out);
            }
            Ok(())
        });
        c.emit(json!({"event": "sources_changed"}));
    });
    Ok(tid)
}

fn valid_uuid4(raw: &str) -> bool {
    Uuid::parse_str(raw)
        .is_ok_and(|u| u.get_version_num() == 4 && u.hyphenated().to_string() == raw)
}
fn map_io(e: io::Error) -> HttpErr {
    #[cfg(windows)]
    let full = matches!(e.raw_os_error(), Some(112 | 39));
    #[cfg(not(windows))]
    let full = e.raw_os_error() == Some(28);
    HttpErr::msg(
        if full { 507 } else { 500 },
        if full {
            "upload_storage_full"
        } else {
            "storage_error"
        },
        e.to_string(),
    )
}
fn check_dir_safe(dir: &Path) -> Result<(), HttpErr> {
    for cur in dir.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        match fs::symlink_metadata(cur) {
            Ok(m) => {
                #[cfg(windows)]
                let linked = std::os::windows::fs::MetadataExt::file_attributes(&m) & 0x400 != 0;
                #[cfg(not(windows))]
                let linked = m.file_type().is_symlink();
                if linked || !m.file_type().is_dir() {
                    return Err(HttpErr::msg(500, "storage_error", "暂存路径不是普通目录"));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(map_io(e)),
        }
    }
    Ok(())
}
fn clean_orphan_uploads(state_dir: &Path) -> Result<bool, HttpErr> {
    let dir = state_dir.join("host-v3").join("remote-uploads");
    check_dir_safe(&dir)?;
    if !dir.is_dir() {
        return Ok(true);
    }
    for entry in fs::read_dir(&dir).map_err(map_io)?.flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        if let Some((stem, ext)) = entry.file_name().to_str().and_then(|n| n.rsplit_once('.')) {
            if matches!(ext, "partial" | "zip" | "exe") && valid_uuid4(stem) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    Ok(true)
}

fn api_upload(
    ctrl: &Arc<Controller>,
    r: &mut BufReader<TcpStream>,
    req: &Req,
    gen: u64,
    gid: &str,
) -> Result<Value, HttpErr> {
    let ct = req
        .headers
        .get("content-type")
        .and_then(|v| v.split(';').next())
        .map(str::trim)
        .unwrap_or("");
    let fmt = req
        .headers
        .get("x-patch-format")
        .map(String::as_str)
        .unwrap_or("");
    let sub = req
        .headers
        .get("x-submission-id")
        .map(String::as_str)
        .unwrap_or("");
    let rcancel = Arc::new(AtomicBool::new(false));
    let (entry, host, need_clean) = ctrl.with_gen(gen, |s| {
        let entry = s
            .games
            .get(gid)
            .cloned()
            .ok_or_else(|| HttpErr::of(404, "game_not_found"))?;
        if ct != "application/octet-stream" || !matches!(fmt, "zip" | "exe") || !valid_uuid4(sub) {
            return Err(HttpErr::of(400, "invalid_request"));
        }
        ctrl.check_gate()?;
        if ctrl.gate.lock().unwrap().host_install_busy
            || s.recv_cancel.is_some()
            || s.installs.values().any(|t| t.running)
        {
            return Err(HttpErr::of(409, "installer_busy"));
        }
        s.recv_cancel = Some(Arc::clone(&rcancel));
        s.installation = Some(
            json!({"submission_id": sub, "game": entry.game, "format": fmt, "state": "receiving"}),
        );
        Ok((entry, s.host.clone(), !s.cleaned))
    })?;
    let ident = json!({"submission_id": sub, "game": entry.game, "format": fmt});
    let res = do_upload(
        ctrl, r, req, gen, &entry, &host, fmt, need_clean, &rcancel, &ident,
    );
    let _ = ctrl.with_gen(gen, |s| {
        s.recv_cancel = None;
        if let Err(ref e) = res {
            let d = e.2.clone().unwrap_or_else(|| e.1.clone());
            s.installation = Some(json!({"submission_id": sub, "game": entry.game, "format": fmt, "state": "upload_failed", "error": {"code": e.1, "detail": d}}));
        }
        Ok(())
    });
    res
}

#[allow(clippy::too_many_arguments)]
fn do_upload(
    ctrl: &Arc<Controller>,
    r: &mut BufReader<TcpStream>,
    req: &Req,
    gen: u64,
    entry: &GameEntry,
    host: &HostInputs,
    fmt: &str,
    need_clean: bool,
    rcancel: &AtomicBool,
    ident: &Value,
) -> Result<Value, HttpErr> {
    let state_dir = host
        .state_dir
        .as_ref()
        .ok_or_else(|| HttpErr::msg(500, "storage_error", "state_dir_required"))?;
    let dir = state_dir.join("host-v3").join("remote-uploads");
    check_dir_safe(&dir)?;
    fs::create_dir_all(&dir).map_err(map_io)?;
    if need_clean {
        let cleaned = clean_orphan_uploads(state_dir)?;
        let _ = ctrl.with_gen(gen, |s| {
            s.cleaned = cleaned;
            Ok(())
        });
    }
    let upload_id = Uuid::new_v4().to_string();
    let (partial, final_path) = (
        dir.join(format!("{upload_id}.partial")),
        dir.join(format!("{upload_id}.{fmt}")),
    );
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)
        .map_err(map_io)?;
    let _ = r.get_mut().set_read_timeout(None);
    let recv = stream_to_file(r, &req.headers, &mut file, rcancel);
    drop(file);
    if !matches!(recv, Ok(n) if n > 0) || rcancel.load(Ordering::Acquire) {
        let _ = fs::remove_file(&partial);
        return Err(recv
            .err()
            .unwrap_or_else(|| HttpErr::of(400, "upload_incomplete")));
    }
    if let Err(e) = fs::rename(&partial, &final_path) {
        let _ = fs::remove_file(&partial);
        return Err(map_io(e));
    }
    let (tid, cancel) = (Uuid::new_v4().to_string(), Arc::new(AtomicBool::new(false)));
    let reg = ctrl.with_gen(gen, |s| {
        ctrl.check_gate()?;
        if ctrl.gate.lock().unwrap().host_install_busy || s.installs.values().any(|t| t.running) {
            return Err(HttpErr::of(409, "installer_busy"));
        }
        s.installs.insert(
            tid.clone(),
            TaskRec::new(tid.clone(), "install_patch", None, Arc::clone(&cancel)),
        );
        s.install_order.push_back(tid.clone());
        while s.install_order.len() > 64 {
            if let Some(old) = s.install_order.pop_front() {
                s.installs.remove(&old);
            }
        }
        let mut started = ident.as_object().cloned().unwrap_or_default();
        started.insert("state".into(), json!("started"));
        started.insert("task_id".into(), json!(tid));
        s.installation = Some(Value::Object(started));
        Ok(())
    });
    if let Err(e) = reg {
        let _ = fs::remove_file(&final_path);
        return Err(e);
    }
    let (c, id, inst_id, host_c) = (
        Arc::clone(ctrl),
        tid.clone(),
        entry.instance_id.clone(),
        host.clone(),
    );
    let afmt = if fmt == "zip" {
        LocalArchiveFormat::Zip
    } else {
        LocalArchiveFormat::Exe
    };
    thread::spawn(move || {
        let p = RequestParams::InstallPatch(InstallPatchParams {
            host: host_c,
            instance_id: inst_id.clone(),
            selection_id: None,
            manual_download: None,
            local_archive: Some(LocalArchiveInput {
                upload_id,
                format: afmt,
            }),
            operation: patchhub_core::install::InstallOperation::Overwrite,
            cleanup_policy: patchhub_core::installer::service::CleanupPolicy::Disabled,
        });
        let mut cur =
            runtime::ProgressCursor::new(PROTOCOL_VERSION, id.clone(), Some(inst_id), None);
        let (cp, ip) = (Arc::clone(&c), id.clone());
        let out = patchhub_core::operation::run(
            Arc::clone(&cancel),
            move |prog| {
                if prog.stage != "finalizing" {
                    let ev = cur.event(prog);
                    let _ = cp.with_gen(gen, |s| {
                        if let Some(t) = s.installs.get_mut(&ip) {
                            t.progress = ev;
                        }
                        Ok(())
                    });
                }
            },
            || runtime::execute_controlled(&p, &id, &cancel),
        );
        let _ = fs::remove_file(&final_path);
        let _ = c.with_gen(gen, |s| {
            if let Some(t) = s.installs.get_mut(&id) {
                t.finish(out);
            }
            Ok(())
        });
        c.emit(json!({"event": "install_changed"}));
    });
    Ok(json!({"task_id": tid}))
}

fn stream_to_file(
    r: &mut BufReader<TcpStream>,
    h: &HashMap<String, String>,
    f: &mut File,
    cancel: &AtomicBool,
) -> Result<u64, HttpErr> {
    if is_chunked(h) {
        return read_chunked(r, f, None, Some(cancel)).map_err(|e| {
            let mapped = map_io(e);
            if mapped.0 == 507 {
                mapped
            } else {
                HttpErr::of(400, "upload_incomplete")
            }
        });
    }
    let expected = content_len(h)?;
    let (mut buf, mut got) = (vec![0u8; UPLOAD_CHUNK], 0u64);
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(HttpErr::of(400, "upload_incomplete"));
        }
        let lim = match expected {
            Some(tot) if tot <= got => break,
            Some(tot) => ((tot - got) as usize).min(buf.len()),
            None => buf.len(),
        };
        let n = r
            .read(&mut buf[..lim])
            .map_err(|_| HttpErr::of(400, "upload_incomplete"))?;
        if n == 0 {
            break;
        }
        f.write_all(&buf[..n]).map_err(map_io)?;
        got += n as u64;
    }
    if expected.is_some_and(|tot| got != tot) {
        return Err(HttpErr::of(400, "upload_incomplete"));
    }
    Ok(got)
}

#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum Cmd {
    Start {
        #[serde(default)]
        id: Option<Value>,
        address: String,
        #[serde(default)]
        port: Option<u16>,
        assets_dir: PathBuf,
        host: HostInputs,
    },
    Stop {
        #[serde(default)]
        id: Option<Value>,
    },
    Status {
        #[serde(default)]
        id: Option<Value>,
    },
    SetGate {
        #[serde(default)]
        id: Option<Value>,
        #[serde(default)]
        closing: Option<bool>,
        #[serde(default)]
        app_update_gate: Option<bool>,
        #[serde(default)]
        host_install_busy: Option<bool>,
    },
    AbortReceive {
        #[serde(default)]
        id: Option<Value>,
    },
    RecoverUploads {
        #[serde(default)]
        id: Option<Value>,
        state_dir: PathBuf,
    },
}

pub fn serve_remote() -> io::Result<()> {
    let stdout = Arc::new(Mutex::new(io::stdout()));
    let emit = {
        let out = Arc::clone(&stdout);
        move |v: Value| {
            if let Ok(mut g) = out.lock() {
                let _ = g.write_all(&patchhub_protocol::json_line(&v));
                let _ = g.flush();
            }
        }
    };
    let ctrl = Controller::new(emit.clone());
    for line in io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let cmd: Cmd = match serde_json::from_str(&line) {
            Ok(c) => c,
            Err(e) => {
                emit(
                    json!({"ok": false, "error": {"code": "invalid_request", "detail": e.to_string()}}),
                );
                continue;
            }
        };
        let (id, out): (Option<Value>, Result<Value, DomainError>) = match cmd {
            Cmd::Start {
                id,
                address,
                port,
                assets_dir,
                host,
            } => (id, ctrl.start(&address, port, assets_dir, host)),
            Cmd::Stop { id } => (id, Ok(ctrl.stop())),
            Cmd::Status { id } => (id, Ok(ctrl.status())),
            Cmd::SetGate {
                id,
                closing,
                app_update_gate,
                host_install_busy,
            } => {
                let mut g = ctrl.gate.lock().unwrap();
                if let Some(v) = closing {
                    g.closing = v;
                }
                if let Some(v) = app_update_gate {
                    g.app_update_gate = v;
                }
                if let Some(v) = host_install_busy {
                    g.host_install_busy = v;
                }
                (id, Ok(json!({"ok": true})))
            }
            Cmd::AbortReceive { id } => {
                let aborted = ctrl
                    .session
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|s| s.recv_cancel.as_ref())
                    .is_some_and(|c| {
                        c.store(true, Ordering::SeqCst);
                        true
                    });
                (id, Ok(json!({"aborted": aborted})))
            }
            Cmd::RecoverUploads { id, state_dir } => (
                id,
                clean_orphan_uploads(&state_dir)
                    .map(|c| json!({"cleaned": c}))
                    .map_err(|e| DomainError::new(e.1, e.2.unwrap_or_default())),
            ),
        };
        let mut resp = match out {
            Ok(r) => json!({"ok": true, "result": r}),
            Err(e) => {
                json!({"ok": false, "error": {"code": e.code, "detail": e.detail.unwrap_or_else(|| e.code.clone())}})
            }
        };
        if let Some(i) = id {
            resp["id"] = i;
        }
        emit(resp);
    }
    ctrl.stop();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use patchhub_core::catalog::Platform;

    fn http(addr: &str, raw: &[u8]) -> (u16, HashMap<String, String>, Vec<u8>) {
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(raw).unwrap();
        s.flush().unwrap();
        let mut resp = Vec::new();
        s.read_to_end(&mut resp).unwrap();
        let split = resp.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&resp[..split]);
        let mut lines = head.lines();
        let st = lines
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        let hdrs = lines
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().into()))
            .collect();
        (st, hdrs, resp[split + 4..].to_vec())
    }

    #[test]
    fn remote_real_transport_full_lifecycle_and_security_boundaries() {
        let tmp = tempfile::tempdir().unwrap();
        let assets = tmp.path().join("assets");
        fs::create_dir_all(&assets).unwrap();
        fs::write(
            assets.join("index.html"),
            r#"<meta name="patchhub-style-nonce" content="__PATCHHUB_STYLE_NONCE__">"#,
        )
        .unwrap();
        fs::write(assets.join("app.js"), "console.log(1)").unwrap();
        fs::write(assets.join("style.css"), "body{}").unwrap();
        let lib = tmp.path().join("Steam");
        let gdir = lib.join("steamapps/common/TestGame");
        fs::create_dir_all(&gdir).unwrap();
        fs::write(lib.join("steamapps/appmanifest_42.acf"), r#""AppState" { "appid" "42" "name" "TestGame" "installdir" "TestGame" "StateFlags" "4" }"#).unwrap();
        let state = tmp.path().join("state");
        fs::create_dir_all(&state).unwrap();
        let host = HostInputs {
            roots: vec![lib],
            state_dir: Some(state.clone()),
            platform: if cfg!(windows) {
                Platform::Windows
            } else {
                Platform::Steamos
            },
        };

        let ctrl = Controller::new(|_| {});
        let s1 = ctrl
            .start("127.0.0.1", Some(0), assets.clone(), host.clone())
            .unwrap();
        let url = s1["url"].as_str().unwrap().to_string();
        let hh = url.strip_prefix("http://").unwrap().to_string();
        let key = s1["access_key"].as_str().unwrap().to_string();
        assert_eq!(key.len(), 6);

        // Host / Auth / Origin / CSP Nonce
        assert_eq!(http(&hh, b"GET / HTTP/1.1\r\nHost: evil\r\n\r\n").0, 403);
        let (st1, h1, b1) = http(
            &hh,
            format!("GET / HTTP/1.1\r\nHost: {hh}\r\n\r\n").as_bytes(),
        );
        let (st2, h2, b2) = http(
            &hh,
            format!("GET /index.html HTTP/1.1\r\nHost: {hh}\r\n\r\n").as_bytes(),
        );
        assert_eq!((st1, st2), (200, 200));
        assert_ne!(
            h1.get("content-security-policy"),
            h2.get("content-security-policy")
        );
        assert!(!String::from_utf8_lossy(&b1).contains("__PATCHHUB_STYLE_NONCE__"));
        assert_ne!(b1, b2);
        assert_eq!(
            http(
                &hh,
                format!("GET /api/sources HTTP/1.1\r\nHost: {hh}\r\n\r\n").as_bytes()
            )
            .0,
            401
        );
        assert_eq!(http(&hh, format!("POST /api/updates HTTP/1.1\r\nHost: {hh}\r\nAuthorization: Bearer {key}\r\nOrigin: http://evil\r\nContent-Length: 2\r\n\r\n{{}}").as_bytes()).0, 403);

        // Sources CRUD
        let lua = r#"return { meta = { name = "远端源", role = "fallback_indexer", pages = {"https://example.com/"} }, discover = function() error("no") end }"#;
        let body = serde_json::to_vec(&json!({"code": lua})).unwrap();
        let mut raw = format!("POST /api/sources HTTP/1.1\r\nHost: {hh}\r\nAuthorization: Bearer {key}\r\nOrigin: {url}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
        raw.extend_from_slice(&body);
        let (st, _, resp) = http(&hh, &raw);
        assert_eq!(st, 200);
        let sid = serde_json::from_slice::<Value>(&resp).unwrap()["rule"]["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(http(&hh, format!("DELETE /api/sources/{sid} HTTP/1.1\r\nHost: {hh}\r\nAuthorization: Bearer {key}\r\nOrigin: {url}\r\n\r\n").as_bytes()).0, 200);

        // Games + disconnected upload cleanup + valid ZIP upload & install
        let (_, _, gb) = http(
            &hh,
            format!("GET /api/games HTTP/1.1\r\nHost: {hh}\r\nAuthorization: Bearer {key}\r\n\r\n")
                .as_bytes(),
        );
        let gid = serde_json::from_slice::<Value>(&gb).unwrap()["games"][0]["game_id"]
            .as_str()
            .unwrap()
            .to_string();
        let sub = Uuid::new_v4().to_string();
        {
            let mut s = TcpStream::connect(&hh).unwrap();
            let _ = s.write_all(format!("POST /api/games/{gid}/installations HTTP/1.1\r\nHost: {hh}\r\nAuthorization: Bearer {key}\r\nOrigin: {url}\r\nContent-Type: application/octet-stream\r\nX-Patch-Format: zip\r\nX-Submission-Id: {sub}\r\nContent-Length: 4096\r\n\r\npartial").as_bytes());
        }
        for _ in 0..100 {
            let (_, _, cb) = http(
                &hh,
                format!("GET /api/games/installations/current HTTP/1.1\r\nHost: {hh}\r\nAuthorization: Bearer {key}\r\n\r\n").as_bytes(),
            );
            let cur: Value = serde_json::from_slice(&cb).unwrap();
            if cur["installation"]["state"] == "upload_failed"
                && ctrl.status()["receiving"] == false
            {
                assert_eq!(cur["installation"]["error"]["code"], "upload_incomplete");
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let udir = state.join("host-v3/remote-uploads");
        assert_eq!(fs::read_dir(&udir).map(|d| d.count()).unwrap_or(0), 0);

        let mut zbuf = Vec::new();
        {
            let mut z = zip::ZipWriter::new(io::Cursor::new(&mut zbuf));
            z.start_file("patch.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(b"remote zip ok").unwrap();
            z.finish().unwrap();
        }
        let mut ureq = format!("POST /api/games/{gid}/installations HTTP/1.1\r\nHost: {hh}\r\nAuthorization: Bearer {key}\r\nOrigin: {url}\r\nContent-Type: application/octet-stream\r\nX-Patch-Format: zip\r\nX-Submission-Id: {}\r\nContent-Length: {}\r\n\r\n", Uuid::new_v4(), zbuf.len()).into_bytes();
        ureq.extend_from_slice(&zbuf);
        let (st, _, ub) = http(&hh, &ureq);
        assert_eq!(st, 202);
        let tid = serde_json::from_slice::<Value>(&ub).unwrap()["task_id"]
            .as_str()
            .unwrap()
            .to_string();
        let mut snap = Value::Null;
        for _ in 0..100 {
            let (_, _, tb) = http(&hh, format!("GET /api/tasks/{tid} HTTP/1.1\r\nHost: {hh}\r\nAuthorization: Bearer {key}\r\n\r\n").as_bytes());
            snap = serde_json::from_slice(&tb).unwrap();
            if snap["running"] == false {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(snap["result"]["disposition"], "completed");
        assert_eq!(fs::read(gdir.join("patch.txt")).unwrap(), b"remote zip ok");
        assert_eq!(fs::read_dir(&udir).unwrap().count(), 0);

        // Stop & restart rotates PIN
        ctrl.stop();
        let s2 = ctrl.start("127.0.0.1", Some(0), assets, host).unwrap();
        assert_ne!(s2["access_key"], key);
        ctrl.stop();
    }
}
