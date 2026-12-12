#!/usr/bin/env python3
"""Install this project's Release ZIP through Steam's existing Decky connection."""
import argparse, base64, contextlib, hashlib, io, json, os, re, secrets, shlex, signal, socket, stat, struct, subprocess, sys, time, urllib.parse, urllib.request, zipfile
from pathlib import Path, PurePosixPath

REPOSITORY, ASSET, NAME, FOLDER = "Mabinogi-Cichol/patchhub", "patchhub-decky.zip", "PatchHub", "patchhub"
SETTINGS = ("pluginOrder", "frozenPlugins", "hiddenPlugins", "disabled_plugins")
DOWNLOAD_PROGRESS = UPDATE_PROGRESS = None
_STAGE_PERCENT = {'validating': 80, 'preparing': 85, 'backing_up': 85, 'cancelling': 80, 'installing': 90, 'verifying': 95, 'cleanup': 99}

class InstallError(RuntimeError): pass
def require(cond, msg):
    if not cond: raise InstallError(msg)
def update_progress(state, stage):
    if UPDATE_PROGRESS: UPDATE_PROGRESS({'state': state, 'stage': stage, 'percent': _STAGE_PERCENT.get(stage, 0)})
def download_progress(size, total, url, expected_size=0):
    if UPDATE_PROGRESS and urllib.parse.urlsplit(url).path.endswith('/' + ASSET):
        t = expected_size or total
        UPDATE_PROGRESS({'state': 'preparing', 'stage': 'downloading', 'bytes': size, 'total': t, 'percent': min(80, int(size / t * 80)) if t else 0})

def reload_client_ui(loader, gui, version):
    res = {'state': 'completed', 'version': version, 'percent': 100}
    try:
        res.update(restart='requested', restart_context=gui.get('client_context')); atomic_json(Path(gui['status']), res)
        try: loader.call('reload_ui')
        except (OSError, EOFError): pass
        except InstallError as err:
            if str(err) not in ('CEF 连接已关闭', 'CEF 连接已断开'): raise
    except Exception as err:
        res.update(restart='failed', restart_error=str(err)); atomic_json(Path(gui['status']), res)

def _digest(stream):
    h = hashlib.sha256()
    for blk in iter(lambda: stream.read(1024 * 1024), b""): h.update(blk)
    return h.hexdigest()

def digest(path):
    with path.open("rb") as s: return hashlib.file_digest(s, "sha256").hexdigest() if hasattr(hashlib, "file_digest") else _digest(s)

def no_links(path):
    path = Path(os.path.abspath(path))
    for part in (path, *path.parents): require(not part.is_symlink(), f"拒绝符号链接：{part}")
    return path

def json_read(path):
    def unique(pairs):
        r = {}
        for k, v in pairs: require(k not in r, "JSON 存在重复字段"); r[k] = v
        return r
    return json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique)

def _fsync_dir(d):
    if sys.platform == "linux":
        fd = os.open(d, os.O_RDONLY | os.O_DIRECTORY)
        try: os.fsync(fd)
        finally: os.close(fd)

def atomic_json(path, data):
    tmp = no_links(path.with_suffix(".tmp"))
    with tmp.open("w", encoding="utf-8") as s: json.dump(data, s, ensure_ascii=False); s.flush(); os.fsync(s.fileno())
    os.replace(tmp, path); _fsync_dir(path.parent)

def version_tag(v):
    require(isinstance(v, str) and re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?", v), "版本必须是明确的 vX.Y.Z Tag")
    return v

def debug_source(root):
    p = Path(root) / 'debug-update-source.json'
    if not p.exists(): return None
    base = json_read(p)['base_url']; u = urllib.parse.urlsplit(base)
    require(u.scheme == 'http' and u.hostname == '127.0.0.1' and u.port and not (u.username or u.password or u.query or u.fragment) and re.fullmatch(r'/[a-zA-Z0-9-]+', u.path), 'debug 更新源必须是设备 loopback 的独立会话 HTTP 地址')
    return base

def fetch(url, output=None, source=None):
    req = urllib.request.Request(url, headers={"User-Agent": "patchhub-decky-installer", "Accept": "application/vnd.github+json" if "/api.github.com/" in url else "application/octet-stream"})
    ok = lambda v: v.startswith(source + '/') if source else urllib.parse.urlsplit(v).scheme == 'https'
    require(ok(url), "下载必须使用 HTTPS 或已启用的 debug 会话源")
    with urllib.request.urlopen(req, timeout=30) as resp:
        require(ok(resp.url), "拒绝更新源之外的重定向")
        with (output.open("wb") if output else io.BytesIO()) as out:
            sz = 0
            while blk := resp.read(1024 * 1024):
                sz += len(blk)
                if DOWNLOAD_PROGRESS: DOWNLOAD_PROGRESS(sz, int(resp.headers.get('Content-Length', 0)), url)
                out.write(blk)
            return b"" if output else out.getvalue()

def release_url(requested, source=None):
    suf = 'latest' if requested is None else 'tags/' + urllib.parse.quote(version_tag(requested), safe='')
    return f'{source}/{suf}' if source else f'https://api.github.com/repos/{REPOSITORY}/releases/{suf}'

def release_package(work, requested, download=fetch, source=None):
    rel = json.loads(download(release_url(requested, source))); tag = version_tag(rel.get("tag_name"))
    require(not rel.get("draft") and (requested is not None or not rel.get("prerelease")), "不是正式发布版本")
    require(requested is None or requested == tag, "Release Tag 不匹配")
    assets, selected = rel.get("assets", []), {}
    for name in (ASSET, "SHA256SUMS.txt"):
        ms = [i for i in assets if i.get("name") == name]; require(len(ms) == 1, f"Release 缺少唯一附件：{name}")
        exp = f"{source}/download/{tag}/{name}" if source else f"https://github.com/{REPOSITORY}/releases/download/{tag}/{name}"
        require(ms[0].get("browser_download_url") == exp, "附件不属于冻结后的仓库版本")
        selected[name] = ms[0]
    sums = download(selected["SHA256SUMS.txt"]["browser_download_url"]).decode("utf-8")
    hashes = [m[1].lower() for ln in sums.splitlines() if (m := re.fullmatch(r"([a-fA-F0-9]{64}) [ *](.+)", ln)) and m[2] == ASSET]
    require(len(hashes) == 1, "校验清单缺少唯一 Decky ZIP 哈希")
    arc = work / "package.zip"
    download(selected[ASSET]["browser_download_url"], arc)
    update_progress('preparing', 'validating')
    require(digest(arc) == hashes[0], "Release ZIP SHA-256 不匹配")
    api_d = selected[ASSET].get("digest")
    require(api_d is None or api_d == 'sha256:' + hashes[0], 'Release API digest 与校验清单不一致')
    return {**validate_package(arc, tag[1:]), "tag": tag, "sha256": hashes[0]}

def _inspect_zip(bundle):
    entries = bundle.infolist(); require(entries, "ZIP 为空")
    files, infos, seen = {}, {}, set()
    for it in entries:
        raw, path = it.orig_filename, PurePosixPath(it.orig_filename)
        require(raw and "\\" not in raw and "\x00" not in raw and ":" not in raw and not path.is_absolute() and all(p not in ("", ".", "..") for p in raw.rstrip("/").split("/")) and path.parts[0] == FOLDER, "ZIP 路径越界或插件目录错误")
        k = raw.casefold().rstrip("/"); require(k not in seen, "ZIP 存在重复路径"); seen.add(k)
        mode = it.external_attr >> 16
        require(stat.S_IFMT(mode) in (0, stat.S_IFREG, stat.S_IFDIR) and not mode & 0o7000 and not it.flag_bits & 1, "ZIP 含链接、特殊权限、特殊文件或加密成员")
        if it.is_dir(): continue
        require(len(path.parts) > 1 and not stat.S_ISDIR(mode), "ZIP 文件类型异常")
        rel = "/".join(path.parts[1:])
        with bundle.open(it) as s: sha = _digest(s)
        files[rel], infos[rel] = {"sha256": sha, "size": it.file_size, "executable": bool(mode & 0o111)}, it
    for n in files: require(not any(str(p) in files for p in PurePosixPath(n).parents if str(p) != "."), "ZIP 文件与目录冲突")
    return files, infos

def _read_zip_json(b, infos, n): require(n in infos, f"ZIP 缺少 {n}"); return json.loads(b.read(infos[n]))

def validate_backup(archive, expected_version=None):
    with zipfile.ZipFile(archive) as b:
        files, infos = _inspect_zip(b)
        pl, pk = _read_zip_json(b, infos, "plugin.json"), _read_zip_json(b, infos, "package.json")
        require(pl.get("name") == NAME, "旧插件身份不匹配")
        ver = pk.get("version"); version_tag("v" + str(ver))
        require(expected_version is None or ver == expected_version, "包内版本与旧插件版本不一致")
        return {"name": pl["name"], "version": ver, "files": files}

def validate_package(archive, expected_version=None):
    with zipfile.ZipFile(archive) as b:
        files, infos = _inspect_zip(b)
        pl, pk, rt = (_read_zip_json(b, infos, n) for n in ("plugin.json", "package.json", "bin/runtime.json"))
        require(pl.get("name") == NAME and pl.get("api_version") == 1 and pl.get("flags") == [], "插件身份/API/权限不匹配")
        ver = pk.get("version"); version_tag("v" + str(ver))
        require(pk.get("name") == "@patchhub/decky" and pk.get("type") == "module" and not pk.get("remote_binary"), "插件 package.json 不匹配")
        require(expected_version is None or ver == expected_version, "包内版本与 Release Tag 不一致")
        missing = sorted({"main.py", "dist/index.js"} - files.keys()); require(not missing, f"插件运行文件不完整：{', '.join(missing)}")
        bins = rt.get("files"); require(isinstance(bins, list) and len(bins) >= 1, "runtime 清单不完整")
        for e in bins:
            require(isinstance(e, dict) and isinstance(e.get("path"), str) and e["path"], "runtime 清单格式异常")
            n = e["path"]; require(n in files and files[n]["size"] == e.get("size") and files[n]["sha256"] == e.get("sha256") and files[n]["executable"], "runtime 哈希/大小/权限不匹配")
            with b.open(infos[n]) as s: hdr = s.read(20)
            require(len(hdr) == 20 and hdr[:7] == b"\x7fELF\x02\x01\x01" and struct.unpack("<H", hdr[18:20])[0] == 62, "runtime 必须是 Linux x86-64 ELF")
        return {"name": pl["name"], "version": ver, "files": files}

def tree_manifest(root):
    no_links(root); require(root.is_dir(), "插件目录不存在"); res = {}
    for p in sorted(root.rglob("*")):
        no_links(p); st = p.stat(); require(stat.S_ISDIR(st.st_mode) or stat.S_ISREG(st.st_mode), "插件含特殊文件")
        if p.is_file():
            require(st.st_nlink == 1, "插件含硬链接")
            res[p.relative_to(root).as_posix()] = {"sha256": digest(p), "size": st.st_size, "executable": bool(st.st_mode & 0o111)}
    return res

_strip_pycache = lambda files: {k: v for k, v in files.items() if "__pycache__" not in PurePosixPath(k).parts}

def verify_files(root, expected):
    act, exp = _strip_pycache(tree_manifest(root)), _strip_pycache(expected)
    require(act.keys() == exp.keys(), "正式插件文件清单不一致")
    for n, v in exp.items():
        require(act[n]["size"] == v["size"] and act[n]["sha256"] == v["sha256"], f"正式文件校验失败：{n}")
        require(not v["executable"] or act[n]["executable"], f"正式文件缺少执行权限：{n}")

def backup_plugin(root, output):
    mf = tree_manifest(root); require(json_read(root / "plugin.json").get("name") == NAME, "旧插件身份不匹配")
    ver = json_read(root / "package.json")["version"]
    with zipfile.ZipFile(output, "w", zipfile.ZIP_DEFLATED) as b:
        for n in _strip_pycache(mf):
            src = root / n; info = zipfile.ZipInfo(FOLDER + "/" + n)
            info.create_system, info.compress_type, info.external_attr = 3, zipfile.ZIP_DEFLATED, (stat.S_IFREG | stat.S_IMODE(src.stat().st_mode)) << 16
            b.writestr(info, src.read_bytes())
    require(tree_manifest(root) == mf, "备份时旧插件发生变化")
    val = validate_backup(output, ver); require(val["files"] == _strip_pycache(mf), "备份包清单与旧插件不一致")
    with output.open("rb") as s: os.fsync(s.fileno())
    return {"name": val["name"], "version": ver, "files": val["files"], "sha256": digest(output)}

def cleanup(work):
    no_links(work); require(work.name == "patchhub-decky-install", "清理目录错误")
    if not work.exists(): return
    require(work.is_dir(), "清理目标不是目录")
    for p in work.rglob("*"):
        no_links(p); require(p.is_file() and p.stat().st_nlink == 1, "暂存目录有非预期成员，拒绝清理")
        require(p.name in {"journal.json", "journal.tmp", "package.zip", "rollback.zip"} and p.parent == work, "暂存目录有非预期文件")
    for i in range(3):
        try:
            for p in work.iterdir(): no_links(p).unlink()
            work.rmdir(); require(not work.exists(), "清理后目录仍然存在"); return
        except OSError:
            if i == 2: raise
            time.sleep(.2)

class CDP:
    def __init__(self, port=8080, timeout=15): self.port, self.timeout, self.sock, self.sequence = port, timeout, None, 0
    def close(self):
        if self.sock: self.sock.close(); self.sock = None
    def connect(self):
        self.close()
        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(f"http://127.0.0.1:{self.port}/json/list", timeout=self.timeout) as r:
            tabs = [t for t in json.loads(r.read(2 * 1024 * 1024)) if t.get("title") == "SharedJSContext"]
        require(len(tabs) == 1, "未找到唯一 Steam SharedJSContext；请启动 Steam 并启用 CEF 调试")
        u = urllib.parse.urlsplit(tabs[0]["webSocketDebuggerUrl"])
        require(u.scheme == "ws" and u.hostname in ("localhost", "127.0.0.1", "::1") and not u.username and not u.fragment, "CEF WebSocket 地址异常")
        self.sock = socket.create_connection(("127.0.0.1", self.port), self.timeout)
        nonce, tgt = base64.b64encode(os.urandom(16)).decode(), u.path + (("?" + u.query) if u.query else "")
        require("\r" not in tgt and "\n" not in tgt, "CEF 路径异常")
        self.sock.sendall(f"GET {tgt} HTTP/1.1\r\nHost: 127.0.0.1:{self.port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {nonce}\r\nSec-WebSocket-Version: 13\r\n\r\n".encode())
        hdr = b""
        while not hdr.endswith(b"\r\n\r\n"): hdr += self._read(1); require(len(hdr) < 16384, "CEF 握手响应过大")
        exp = base64.b64encode(hashlib.sha1((nonce + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
        require(hdr.startswith(b"HTTP/1.1 101 ") and f"sec-websocket-accept: {exp}".lower() in hdr.decode().lower(), "CEF WebSocket 握手失败")
    def _read(self, sz):
        res = bytearray()
        while len(res) < sz: blk = self.sock.recv(sz - len(res)); require(blk, "CEF 连接已断开"); res.extend(blk)
        return bytes(res)
    def _send(self, data, op=1):
        m, n = os.urandom(4), len(data)
        hdr = bytes([0x80 | op, 0x80 | n]) if n < 126 else (bytes([0x80 | op, 0xfe]) + struct.pack("!H", n) if n < 65536 else bytes([0x80 | op, 0xff]) + struct.pack("!Q", n))
        self.sock.sendall(hdr + m + bytes(v ^ m[i % 4] for i, v in enumerate(data)))
    def _message(self):
        chunks, tot = [], 0
        while True:
            b1, b2 = self._read(2); op, n = b1 & 15, b2 & 127; require(not b2 & 128 and not b1 & 0x70, "CEF 帧格式异常")
            n = struct.unpack("!H", self._read(2))[0] if n == 126 else (struct.unpack("!Q", self._read(8))[0] if n == 127 else n)
            tot += n; require(tot <= 8 * 1024 * 1024, "CEF 响应过大"); data = self._read(n)
            if op == 8: raise InstallError("CEF 连接已关闭")
            if op == 9: self._send(data, 10); continue
            if op == 10: continue
            require(op in (0, 1), "CEF 帧类型异常"); chunks.append(data)
            if b1 & 128: return json.loads(b"".join(chunks))
    def evaluate(self, expr):
        if self.sock is None: self.connect()
        self.sequence += 1
        self._send(json.dumps({"id": self.sequence, "method": "Runtime.evaluate", "params": {"expression": expr, "returnByValue": True, "awaitPromise": True}}).encode())
        dl = time.monotonic() + self.timeout
        while time.monotonic() < dl:
            msg = self._message()
            if msg.get("id") != self.sequence: continue
            require("error" not in msg, "CEF 调用失败"); res = msg["result"]
            if "exceptionDetails" in res:
                d = res["exceptionDetails"]
                raise InstallError("Steam/Loader 接口调用失败：" + d.get("exception", {}).get("description", d.get("text", "未知错误")).splitlines()[0][:200])
            return res.get("result", {}).get("value")
        raise InstallError("CEF 调用超时")

BRIDGE = r"""async (op, a) => {
 const b = window.DeckyBackend, l = window.DeckyPluginLoader, name = 'PatchHub', fail = m => { throw new Error(m); };
 if (!b || !l || !(b.runningCalls instanceof Map) || !(b.eventListeners instanceof Map) || typeof b.call !== 'function' || typeof b.addEventListener !== 'function' || typeof b.removeEventListener !== 'function' || !Array.isArray(l.plugins) || b.ws?.readyState !== 1) fail('unsupported_loader_adapter');
 const muts = new Set(['utilities/install_plugin','utilities/install_plugins','utilities/confirm_plugin_install','utilities/uninstall_plugin','loader/reload_plugin','utilities/enable_plugin','utilities/disable_plugin','utilities/settings/set']);
 const reads = new Set(['list_tasks','get_capabilities','get_settings','list_sources','list_transactions','scan_status','task_status','prepare_app_update','finish_app_update','get_app_update_status','source_task_status','claim_app_update_notice']);
 const keys = ['pluginOrder','frozenPlugins','hiddenPlugins','disabled_plugins'], jobs = window.__patchhubTerminalJobs ||= Object.create(null);
 const busy = () => [...b.runningCalls.values()].some(r => muts.has(r.message?.route));
 const pWrite = (r, args) => r === 'loader/call_plugin_method' && args[0] === name && !reads.has(args[1]);
 const mkGuard = prev => function(r, ...args) { return pWrite(r, args) ? Promise.reject(new Error('plugin_update_in_progress')) : prev.call(this, r, ...args); };
 const chkTasks = async () => { const ts = await b.call('loader/call_plugin_method', name, 'list_tasks'); if (!Array.isArray(ts) || ts.some(t => !['completed','failed','cancelled'].includes(t.state))) fail('active_or_unknown_tasks'); };
 if (op === 'guard') return window.__patchhubTerminalGuard?.id === a.id;
 if (op === 'acquire') {
   const old = window.__patchhubTerminalGuard; if (old) { if (old.id !== a.id) fail('another_terminal_guard'); return true; }
   if (busy() || [...b.runningCalls.values()].some(r => pWrite(r.message?.route, r.message?.args || []))) fail('pending_plugin_write');
   const previous = b.call, guard = mkGuard(previous); window.__patchhubTerminalGuard = {id: a.id, previous, guard}; b.call = guard; return true;
 }
 if (op === 'release') {
   const g = window.__patchhubTerminalGuard;
   if (g) { if (g.id !== a.id || busy() || b.call !== g.guard) fail('cannot_release_terminal_guard'); b.call = g.previous; delete window.__patchhubTerminalGuard; }
   if (!Object.keys(jobs).length) delete window.__patchhubTerminalJobs; return true;
 }
 if (op === 'status') { const j = jobs[a.id]; return {known: !!j, done: j?.done ?? false, ok: j?.ok ?? false, busy: busy(), error: j?.error ?? null}; }
 if (op === 'forget') { if (busy()) fail('loader_busy'); delete jobs[a.id]; return true; }
 if (op === 'probe') {
   if (busy()) fail('loader_busy');
   const ps = await b.call('loader/get_plugins'); if (!Array.isArray(ps)) fail('invalid_plugin_list');
   const matches = ps.filter(p => p.name === name); if (matches.length > 1) fail('duplicate_plugin');
   const settings = {};
   for (const k of keys) { settings[k] = await b.call('utilities/settings/get', k, []); if (!Array.isArray(settings[k]) || settings[k].some(x => typeof x !== 'string')) fail('invalid_settings'); }
   if (!['v3.2.9','3.2.9','v3.3.0','3.3.0','v3.3.1','3.3.1'].includes((await b.call('updater/get_version_info'))?.current)) fail('unsupported_loader_version');
   return {plugins: matches, settings, instances: l.plugins.filter(p => p.name === name).map(p => ({version: p.version, valid: !!p.titleView})), user: await b.call('utilities/get_user_info')};
 }
 if (op === 'tasks') { await chkTasks(); return true; }
 if (op === 'prepare_app_update') {
   if (jobs[a.id]) fail('prepare_already_started');
   const j = jobs[a.id] = {done: false, ok: false};
   j.promise = b.call('loader/call_plugin_method', name, op).then(() => { j.ok = true; }, e => { j.error = String(e?.message || e); }).finally(() => { j.done = true; });
   return true;
 }
 if (op === 'finish_app_update') return await b.call('loader/call_plugin_method', name, op);
 if (op === 'reload_ui') { await b.call('utilities/restart_webhelper'); return true; }
 if (op === 'runtime') {
   const ps = (await b.call('loader/get_plugins')).filter(p => p.name === name), fr = l.plugins.filter(p => p.name === name);
   if (!a.present) { if (ps.length || fr.length) fail('plugin_still_present'); return true; }
   if (ps.length !== 1 || ps[0].name !== name || ps[0].version !== a.version || !!ps[0].disabled !== a.disabled) fail('backend_version_or_state');
   if (a.disabled) { if (fr.length) fail('disabled_frontend_present'); return true; }
   if (fr.length !== 1 || fr[0].name !== name || fr[0].version !== a.version || !fr[0].titleView) fail('frontend_version_or_instance');
   await chkTasks();
   const caps = await b.call('loader/call_plugin_method', name, 'get_capabilities');
   if (!caps || caps.protocol_version !== 5 || !Array.isArray(caps.methods)) fail('runtime_rpc_failed');
   const resp = await fetch('http://127.0.0.1:1337/plugins/' + encodeURIComponent(name) + '/dist/index.js'); if (!resp.ok) fail('frontend_http_failed');
   const hash = [...new Uint8Array(await crypto.subtle.digest('SHA-256', await resp.arrayBuffer()))].map(x => x.toString(16).padStart(2, '0')).join('');
   if (hash !== a.bundle) fail('frontend_http_hash'); return true;
 }
 if (op !== 'launch' || jobs[a.id] || busy()) fail('invalid_or_busy_operation');
 const j = jobs[a.id] = {done: false, ok: false};
 j.promise = (async () => {
   if (a.kind === 'install') {
     const ev = 'loader/add_plugin_install_prompt', orig = [...(b.eventListeners.get(ev) || [])];
     if (orig.length !== 1 || !orig[0].name.includes('addPluginInstallPrompt')) fail('unsupported_prompt_handler');
     if ([...b.runningCalls.values()].some(r => pWrite(r.message?.route, r.message?.args || []))) fail('pending_plugin_write');
     const prev = b.call, guard = mkGuard(prev); b.call = guard;
     let reqId, timer, resolvePrompt;
     const prompt = new Promise((res, rej) => { resolvePrompt = res; timer = setTimeout(() => rej(new Error('install_prompt_timeout')), 10000); });
     prompt.catch(() => {});
     const wrap = (...args) => { if (args[0] === name && args[1] === a.version && args[3] === a.hash && args[4] === a.installType && typeof args[2] === 'string' && !reqId) { reqId = args[2]; resolvePrompt(reqId); } else for (const f of orig) f(...args); };
     b.removeEventListener(ev, orig[0]); b.addEventListener(ev, wrap);
     try {
       await b.call('utilities/install_plugin', a.artifact, name, a.version, a.hash, a.installType);
       await prompt; if (a.checkTasks) await chkTasks();
       const id = reqId; reqId = null; await b.call('utilities/confirm_plugin_install', id);
     } finally {
       clearTimeout(timer);
       try { if (reqId) await b.call('utilities/cancel_plugin_install', reqId); }
       finally { b.removeEventListener(ev, wrap); b.addEventListener(ev, orig[0]); if (b.call === guard) b.call = prev; }
     }
   } else if (a.kind === 'uninstall') { await b.call('utilities/uninstall_plugin', name); }
   else if (a.kind === 'settings') {
     for (const k of keys) {
       const cur = await b.call('utilities/settings/get', k, []), old = a.settings[k];
       if (!Array.isArray(cur) || !Array.isArray(old)) fail('invalid_settings');
       const next = cur.filter(x => x !== name), idx = old.indexOf(name);
       if (idx >= 0) {
         const after = old.slice(idx + 1).find(x => next.includes(x)), before = old.slice(0, idx).reverse().find(x => next.includes(x));
         next.splice(after !== undefined ? next.indexOf(after) : before !== undefined ? next.indexOf(before) + 1 : next.length, 0, name);
       }
       if (JSON.stringify(next) !== JSON.stringify(cur)) await b.call('utilities/settings/set', k, next);
     }
     const p = (await b.call('loader/get_plugins')).find(x => x.name === name), dis = a.settings.disabled_plugins.includes(name);
     if (p && !!p.disabled !== dis) await b.call(dis ? 'utilities/disable_plugin' : 'utilities/enable_plugin', name);
     for (const k of keys) { if ((await b.call('utilities/settings/get', k, [])).includes(name) !== a.settings[k].includes(name)) fail('settings_verification_failed'); }
   } else fail('unknown_mutation');
 })().then(() => { j.ok = true; }, e => { j.error = String(e?.message || e); }).finally(() => { j.done = true; });
 return true;
}"""

def _systemctl_props(props):
    out = subprocess.run(["systemctl", "show", "plugin_loader", f"--property={props}"], check=True, capture_output=True, text=True, timeout=10).stdout
    return dict(ln.split("=", 1) for ln in out.splitlines() if "=" in ln)

def loader_identity():
    v = _systemctl_props("MainPID,ActiveState")
    require(v.get("ActiveState") == "active" and v.get("MainPID", "0").isdigit() and int(v["MainPID"]) > 0, "Decky Loader 服务未运行")
    pid = v["MainPID"]; start = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()[19]
    return f"{Path('/proc/sys/kernel/random/boot_id').read_text().strip()}:{pid}:{start}"

def loader_root():
    v = _systemctl_props("Environment,EnvironmentFiles,ExecStart")
    require(not v.get("EnvironmentFiles"), "当前 Loader 使用额外环境文件，无法确认插件根目录")
    env = dict(i.split("=", 1) for i in shlex.split(v.get("Environment", "")) if "=" in i)
    root = env.get("PRIVILEGED_PATH") or env.get("UNPRIVILEGED_PATH") or (str(Path(env["PLUGIN_PATH"]).parent) if env.get("PLUGIN_PATH") else None)
    if not root:
        m = re.search(r"(?:^|[ {])path=([^ ;]+)", v.get("ExecStart", ""))
        require(m is not None and Path(m[1]).name == "PluginLoader" and Path(m[1]).parent.name == "service", "无法确认 Loader 的标准安装根目录")
        root = str(Path(m[1]).parent.parent)
    require(Path(root).is_absolute() and "%" not in root and "$" not in root, "Loader 路径配置不受支持")
    return no_links(Path(root))

class Loader:
    def __init__(self, port=8080, timeout=90): self.cdp, self.timeout = CDP(port), timeout
    def call(self, op, **args): return self.cdp.evaluate(f"({BRIDGE})({json.dumps(op)}, {json.dumps(args, ensure_ascii=True)})")
    def identity(self): return loader_identity()
    def root(self): return loader_root()
    def prepare_app_update(self):
        ident = secrets.token_hex(16); self.call('prepare_app_update', id=ident)
        try:
            while True:
                st = self.call('status', id=ident); require(st['known'], '取消收尾执行上下文已丢失')
                if st['done']: require(st['ok'], '更新前取消收尾失败：' + str(st.get('error'))); return
                time.sleep(.5)
        finally: self.call('forget', id=ident)
    def settle(self, journal):
        if not (op := journal.get("pending")): return
        dl = time.monotonic() + self.timeout
        while True:
            try:
                st = self.call("status", id=op["id"])
                if not st["busy"]:
                    if st["known"] and st["done"]: return st
                    if not st["known"] and self.identity() != op["loader"]: return {"ok": False, "done": True, "known": False}
            except (OSError, InstallError): self.cdp.close()
            require(time.monotonic() < dl, "无法确认 Loader 已停止写入；保留必要恢复材料，下次运行自动继续"); time.sleep(.5)
    def mutate(self, state, **op):
        ident = secrets.token_hex(16)
        state.data["pending"] = {"id": ident, "loader": self.identity()}; state.data.setdefault("jobs", []).append(ident); state.save()
        self.call("launch", id=ident, **op); st = self.settle(state.data)
        require(st and st.get("ok"), "Loader 操作失败：" + str((st or {}).get("error") or "结果未确认"))
        state.data.pop("pending", None); state.save(); self.call("forget", id=ident); state.data["jobs"].remove(ident); state.save()
    def verify(self, work, orig, present=True):
        dl = time.monotonic() + self.timeout
        while True:
            try:
                self.call("runtime", name=NAME, present=present, version=orig.get("version"), disabled=orig.get("disabled", False), bundle=orig.get("files", {}).get("dist/index.js", {}).get("sha256"))
                return
            except (InstallError, OSError):
                self.cdp.close(); require(time.monotonic() < dl, "重载后版本、插件实例、HTTP 或 RPC 验证未通过"); time.sleep(.5)

class State:
    def __init__(self, work, data): self.work, self.data = work, data
    def save(self): atomic_json(self.work / "journal.json", self.data)

class Installer:
    def __init__(self, work, plugin, loader): self.work, self.plugin, self.loader = work, plugin, loader
    def restore_settings(self, state, first_install_success=False):
        cfg = {k: list(v) for k, v in state.data["settings"].items()}
        if first_install_success and NAME not in cfg["pluginOrder"]: cfg["pluginOrder"].append(NAME)
        self.loader.mutate(state, kind="settings", name=NAME, settings=cfg)
    def release_guard(self, state):
        if state.data.get("guard_id"): self.loader.call("release", id=state.data["guard_id"])
    def finish(self, state):
        st = {"prepared": "正式插件未变", "complete": "新版已验证", "restored": "安装前状态已恢复"}[state.data["phase"]]
        try: self.release_guard(state); cleanup(self.work)
        except (OSError, InstallError) as err: raise InstallError(f"{st}，临时材料或界面保护清理尚未完成；下次运行自动重试（{err}）") from err
    def recover(self):
        j = self.work / "journal.json"
        if not j.exists(): cleanup(self.work); return
        state = State(self.work, json_read(j))
        require(state.data.get("schema") == 1 and state.data.get("plugin") == str(self.plugin), "恢复记录与目标目录不匹配")
        if (ph := state.data["phase"]) in ("prepared", "complete", "restored"): self.finish(state); return
        require(ph in ("installing", "restoring"), "未知恢复阶段"); update_progress('applying', 'recovering')
        require(self.loader.root() / "plugins" / FOLDER == self.plugin, "Loader 插件根目录已变化，保留恢复材料")
        self.loader.settle(state.data); state.data.pop("pending", None); state.save()
        for ident in state.data.get("jobs", []): self.loader.call("forget", id=ident)
        state.data["jobs"] = []; state.save()
        if (tgt := no_links(self.work / "package.zip")).exists(): tgt.unlink()
        orig = state.data["original"]; state.data["phase"] = "restoring"; state.save(); probe = self.loader.call("probe")
        if not (state.data.get("guard_id") and self.loader.call("guard", id=state.data["guard_id"])) and probe["plugins"] and not probe["plugins"][0].get("disabled"):
            self.loader.call("tasks")
        if orig:
            arc = no_links(self.work / "rollback.zip"); require(digest(arc) == orig["sha256"], "唯一回滚包哈希异常，保留恢复材料")
            pkg = validate_backup(arc, orig["version"]); require(pkg["files"] == orig["files"], "回滚包清单异常")
            self.loader.mutate(state, kind="install", name=pkg["name"], artifact=arc.as_uri(), version=orig["version"], hash=orig["sha256"], installType=1, checkTasks=False)
            self.restore_settings(state); verify_files(self.plugin, orig["files"]); self.loader.verify(self.work, orig)
        else:
            if self.plugin.exists() or probe["plugins"]:
                require(self.plugin.is_dir() and json_read(self.plugin / "plugin.json").get("name") == NAME, "首次安装失败后的目录身份无法确认")
                self.loader.mutate(state, kind="uninstall")
            self.restore_settings(state); require(not self.plugin.exists(), "首次安装的文件尚未移除"); self.loader.verify(self.work, {}, present=False)
        state.data["phase"] = "restored"; state.save(); self.finish(state)
    def install(self, pkg, yes=False, confirm=None):
        probe = self.loader.call("probe")
        require(Path(probe["user"]["path"]).resolve() == Path.home().resolve(), "Steam 用户与终端用户不同")
        require(len(probe["plugins"]) == int(self.plugin.exists()), "Loader 与插件目录状态不一致")
        dis = bool(probe["plugins"] and probe["plugins"][0].get("disabled"))
        require(not dis and NAME not in probe["settings"]["disabled_plugins"], "插件已禁用，无法确认运行中任务；请先在 Decky 启用后再更新")
        if self.plugin.exists():
            self.loader.call("tasks"); require(len(probe["instances"]) == 1 and probe["instances"][0].get("valid"), "当前插件前端实例异常")
        old_ver = probe["plugins"][0].get("version") if probe["plugins"] else "未安装"
        print(f"PatchHub：{old_ver} → {pkg['version']}")
        if not yes:
            prompt = "通过 Decky 安装此版本？[y/N] "
            if confirm is not None: ans = confirm(prompt)
            elif sys.stdin.isatty(): ans = input(prompt)
            else:
                try:
                    with open("/dev/tty", "r+") as tty: tty.write(prompt); tty.flush(); ans = tty.readline()
                except OSError as err: raise InstallError("非交互终端需要显式传入 --yes") from err
            require(ans.strip().lower() in ("y", "yes"), "已取消")
        update_progress('applying', 'backing_up')
        orig = backup_plugin(self.plugin, self.work / "rollback.zip") if self.plugin.exists() else None
        if orig: require(orig["version"] == old_ver, "运行版本与旧包版本不一致"); orig["disabled"] = dis
        state = State(self.work, {"schema": 1, "plugin": str(self.plugin), "phase": "prepared", "original": orig, "settings": probe["settings"], "target": pkg, "guard_id": secrets.token_hex(16)})
        try:
            state.save(); self.loader.call("acquire", id=state.data["guard_id"])
            if orig: self.loader.call("tasks")
            state.data["phase"] = "installing"; state.save(); update_progress('applying', 'installing')
            self.loader.mutate(state, kind="install", name=pkg["name"], artifact=(self.work / "package.zip").as_uri(), version=pkg["version"], hash=pkg["sha256"], installType=1 if orig else 0, checkTasks=bool(orig))
            self.restore_settings(state, first_install_success=not orig)
            update_progress('applying', 'verifying'); verify_files(self.plugin, pkg["files"]); self.loader.verify(self.work, pkg)
            with recovery_signals(): state.data["phase"] = "complete"; state.save(); update_progress('applying', 'cleanup'); self.finish(state)
        except BaseException as err:
            with recovery_signals(): self.recover()
            if state.data["phase"] == "complete": return
            raise InstallError(f"安装未完成（{err or '已取消'}）；已恢复安装前状态并清理本次材料") from err

@contextlib.contextmanager
def recovery_signals():
    prev = {s: signal.signal(s, signal.SIG_IGN) for s in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP) if hasattr(signal, s.name)} if sys.platform == "linux" else {}
    try: yield
    finally:
        for s, h in prev.items(): signal.signal(s, h)

@contextlib.contextmanager
def workspace_lock(cache):
    import fcntl
    no_links(cache); cache.mkdir(mode=0o700, parents=True, exist_ok=True)
    fd = os.open(cache, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        try: fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as err: raise InstallError("另一个终端安装器正在运行") from err
        yield
    finally: os.close(fd)

def main(argv=None):
    p = argparse.ArgumentParser(description="在 Steam Deck 上通过 Decky 安装/更新 PatchHub（Python 3.10+，Steam/Decky 已运行）")
    p.add_argument("--version", type=version_tag, help="指定 Release Tag；省略时使用最新正式版")
    p.add_argument("--yes", action="store_true", help="显式同意无人交互安装")
    p.add_argument("--check", action="store_true", help="只下载并校验，不操作 Loader")
    p.add_argument("--recover", action="store_true", help="只续做上次恢复和清理，不开始新安装")
    p.add_argument("--cef-port", type=int, default=8080, help="本机 Steam CEF 调试端口（默认 8080）")
    p.add_argument("--homebrew", type=Path, default=Path.home() / "homebrew", help="Decky homebrew 目录；必须与 Loader 实际目录一致")
    p.add_argument('--gui-request', type=Path, help=argparse.SUPPRESS)
    opts = p.parse_args(argv); gui = json_read(opts.gui_request) if opts.gui_request else None
    if gui:
        opts.recover = gui.get('recover', False)
        opts.version = None if opts.recover else version_tag(gui['candidate']['tag'])
        opts.yes, opts.homebrew = not opts.recover, Path(gui['plugin']).parent.parent
        global DOWNLOAD_PROGRESS, UPDATE_PROGRESS
        UPDATE_PROGRESS = lambda v: atomic_json(Path(gui['status']), v)
        exp_sz = gui.get('candidate', {}).get('asset', {}).get('size', 0)
        DOWNLOAD_PROGRESS = lambda sz, tot, u: download_progress(sz, tot, u, exp_sz)
    require(sys.version_info >= (3, 10) and sys.platform == "linux", "请使用 Steam Deck 上的 Python 3.10+ 运行")
    require(os.geteuid() != 0, "请以 Steam 用户运行，不要使用 sudo")
    require(not opts.recover or not (opts.version or opts.check or opts.yes), "--recover 不能与版本、安装或检查参数组合")
    require(1 <= opts.cef_port <= 65535, "CEF 端口无效")
    cache = no_links(Path.home() / ".cache")
    work, plugin, loader = cache / "patchhub-decky-install", no_links(opts.homebrew.absolute() / "plugins" / FOLDER), Loader(opts.cef_port)
    inst = Installer(work, plugin, loader)
    for sig in (signal.SIGTERM, signal.SIGHUP): signal.signal(sig, lambda *_: (_ for _ in ()).throw(KeyboardInterrupt()))
    with workspace_lock(cache):
        if gui and gui.get('restart_only'):
            try: reload_client_ui(loader, gui, gui['installed_version'])
            finally: loader.cdp.close()
            return
        if work.exists():
            no_links(work); require(work.is_dir() and work.stat().st_uid == os.geteuid() and stat.S_IMODE(work.stat().st_mode) == 0o700, "恢复目录所有者/权限异常")
            print("先续做上次恢复与清理…")
            with recovery_signals(): inst.recover()
        if opts.recover:
            if (plugin / 'backend/app_update.py').exists(): loader.call('finish_app_update')
            if gui: atomic_json(Path(gui['status']), {'state': 'completed', 'message': '恢复与清理完成'})
            print("恢复与清理完成。"); return
        work.mkdir(mode=0o700); _fsync_dir(cache)
        try:
            src = debug_source(plugin) if gui else None
            dl = (lambda url, output=None: fetch(url, output, source=src)) if src else fetch
            pkg = release_package(work, opts.version, download=dl, source=src)
            if gui:
                rel, sel = json.loads(dl(release_url(opts.version, src))), gui['candidate']
                require(rel['id'] == sel['release_id'], 'Release identity changed')
                for k in ('asset', 'sums'):
                    orig = sel[k]; ms = [a for a in rel['assets'] if a['name'] == orig['name']]
                    require(len(ms) == 1 and all(ms[0].get(f) == orig.get(f) for f in ('id', 'digest', 'size', 'updated_at', 'browser_download_url')), 'Release asset changed')
            if opts.check:
                with recovery_signals(): cleanup(work)
                print(f"{pkg['tag']} 校验通过；本次下载与暂存已清理。"); return
            require(plugin.parent.is_dir(), "找不到 Decky 插件目录，请核对 --homebrew")
            require(loader_root() / "plugins" / FOLDER == plugin, "--homebrew 与 Loader 实际插件根目录不同")
            loader.identity()
            if gui: update_progress('preparing', 'cancelling'); loader.prepare_app_update(); update_progress('applying', 'preparing')
            inst.install(pkg, yes=opts.yes)
            if 'backend/app_update.py' in pkg['files']: loader.call('finish_app_update')
            if gui: reload_client_ui(loader, gui, opts.version)
            print(f"{pkg['tag']} 安装及运行验证通过；本次备份、下载与恢复记录已清理。")
        finally:
            loader.cdp.close()
            if work.exists() and not (work / "journal.json").exists():
                with recovery_signals(): cleanup(work)

if __name__ == "__main__":
    try: main()
    except (Exception, KeyboardInterrupt) as error:
        if '--gui-request' in sys.argv:
            try:
                req = json_read(Path(sys.argv[sys.argv.index('--gui-request') + 1]))
                res = ({'state': 'completed', 'version': req['installed_version'], 'percent': 100, 'restart': 'failed', 'restart_error': str(error) or '已取消'}
                       if req.get('restart_only') else {'state': 'failed', 'error': str(error) or '已取消'})
                atomic_json(Path(req['status']), res)
            except Exception as se: print(f'无法写入更新结果：{se}', file=sys.stderr)
        print(f"未完成：{error or '已取消'}。", file=sys.stderr); sys.exit(1)
    finally:
        if '--gui-request' in sys.argv:
            gdir = Path(sys.argv[sys.argv.index('--gui-request') + 1]).parent
            for n in ('request.json', 'worker.json', 'worker.log', 'install-decky.py'): (gdir / n).unlink(missing_ok=True)
