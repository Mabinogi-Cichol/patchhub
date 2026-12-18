"""Isolated installer fault tests: no Steam, network or real plugin writes."""
import contextlib, http.server, importlib.util, io, json, os, shutil, socket, struct, tempfile, threading, unittest, zipfile
from pathlib import Path
from unittest.mock import Mock, patch

SPEC = importlib.util.spec_from_file_location("install_decky", Path(__file__).with_name("install-decky.py"))
m = importlib.util.module_from_spec(SPEC); SPEC.loader.exec_module(m)

def create_package(path, version="0.2.0", changes=None):
    elf = b"\x7fELF\x02\x01\x01" + b"\0" * 11 + struct.pack("<H", 62) + b"fixture"
    files = {n: b"fixture" for n in ("main.py", "dist/index.js", "backend/bridge.py", "backend/tasks.py", "backend/protocol.py", "backend/v5.schema.json", "LICENSE", "licenses/sfextract-MIT.txt", "dependencies.cdx.json")}
    files["plugin.json"] = json.dumps({"name": m.NAME, "api_version": 1, "flags": []}).encode()
    files["package.json"] = json.dumps({"name": "@patchhub/decky", "version": version, "type": "module"}).encode()
    entries = [{"path": "bin/patchhub-core", "size": len(elf), "sha256": m.hashlib.sha256(elf).hexdigest()}]
    files["bin/patchhub-core"] = elf
    files["bin/runtime.json"] = json.dumps({"protocol_version": 5, "worker_protocol": 1, "files": entries}).encode()
    files.update(changes or {})
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as b:
        for n, data in files.items():
            if data is None: continue
            info = zipfile.ZipInfo(m.FOLDER + "/" + n); info.create_system = 3
            info.external_attr = (0o100755 if n == "bin/patchhub-core" else 0o100644) << 16
            b.writestr(info, data)
    return {"tag": "v" + version, "sha256": m.digest(path), **m.validate_package(path)} if not changes else None

def unpack_fixture(archive, root):
    if root.exists(): shutil.rmtree(root)
    root.mkdir(parents=True)
    with zipfile.ZipFile(archive) as b:
        for info in b.infolist():
            t = root / Path(*Path(info.filename).parts[1:]); t.parent.mkdir(parents=True, exist_ok=True)
            t.write_bytes(b.read(info)); t.chmod((info.external_attr >> 16) & 0o777)

class FakeLoader(m.Loader):
    def __init__(self, root):
        self.plugin, self.timeout, self.boot = root / "plugins" / m.FOLDER, 0, "loader-1"
        self.settings, self.jobs, self.calls = {k: [] for k in m.SETTINGS}, {}, []
        self.fail_install = self.guard_id = None; self.fail_verify = self.fail_rollback = self.active = self.lost = self.busy = False
        self.cdp = type("Conn", (), {"close": lambda _: None})()
    def identity(self): return self.boot
    def root(self): return self.plugin.parent.parent
    def call(self, op, **args):
        self.calls.append((op, args))
        if op == "acquire": self.guard_id = args["id"]; return True
        if op == "guard": return self.guard_id == args["id"]
        if op == "release": self.guard_id = None; return True
        if op == "probe":
            present = self.plugin.exists(); ver = m.json_read(self.plugin / "package.json")["version"] if present else None
            return {"plugins": [{"version": ver, "disabled": m.NAME in self.settings["disabled_plugins"]}] if present else [], "settings": {k: list(v) for k, v in self.settings.items()}, "instances": [{"version": ver, "valid": True}] if present else [], "user": {"path": str(Path.home())}}
        if op == "tasks": m.require(not self.active, "active_or_unknown_tasks"); return True
        if op == "status":
            if self.lost: return {"known": False, "done": False, "ok": False, "busy": self.busy}
            j = self.jobs.get(args["id"])
            return {"known": bool(j), "done": bool(j), "ok": bool(j and j["ok"]), "error": j.get("error") if j else None, "busy": self.busy}
        if op == "forget": self.jobs.pop(args["id"], None); return True
        if op == "launch":
            kind, j = args["kind"], self.jobs.setdefault(args["id"], {"ok": True})
            if kind == "install":
                rb = args["artifact"].endswith("rollback.zip")
                if (rb and self.fail_rollback) or (self.fail_install == "before" and not rb): j.update(ok=False, error="rollback_failed" if rb else "install_failed"); return True
                unpack_fixture(Path(m.urllib.request.url2pathname(m.urllib.parse.urlsplit(args["artifact"]).path)), self.plugin)
                for k in m.SETTINGS: self.settings[k] = [x for x in self.settings[k] if x != m.NAME]
                if not rb:
                    if self.fail_install == "after": j.update(ok=False, error="reload_failed")
                    elif self.fail_install == "lost": self.lost = self.busy = True
                    elif self.fail_install == "cancel": raise KeyboardInterrupt()
            elif kind == "settings":
                name = args.get("name", m.NAME)
                for k in m.SETTINGS: self.settings[k] = [x for x in self.settings[k] if x != m.NAME] + ([name] if name in args["settings"][k] else [])
            elif kind == "uninstall": shutil.rmtree(self.plugin)
            return True
        raise AssertionError(op)
    def verify(self, work, orig, present=True):
        if self.fail_verify and orig.get("version") == "0.2.0": raise m.InstallError("runtime_failed")
        m.require(m.json_read(self.plugin / "package.json")["version"] == orig["version"] if present else not self.plugin.exists(), "verify_failed")

@unittest.skipIf(os.name == "nt", "POSIX only")
class InstallerTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(); self.root = Path(self.tmp.name).resolve()
        self.work = self.root / "patchhub-decky-install"; self.work.mkdir(mode=0o700)
        self.loader = FakeLoader(self.root / "homebrew"); self.installer = m.Installer(self.work, self.loader.plugin, self.loader)
        self.package = create_package(self.work / "package.zip")
        self.out = contextlib.redirect_stdout(io.StringIO()); self.out.__enter__()
    def tearDown(self): self.out.__exit__(None, None, None); self.tmp.cleanup()
    def old(self):
        old = self.root / "original.zip"; create_package(old, "0.1.0"); unpack_fixture(old, self.loader.plugin)
        for k in ("pluginOrder", "frozenPlugins", "hiddenPlugins"): self.loader.settings[k] = ["other", m.NAME, "another"]
        self.original_files = m.tree_manifest(self.loader.plugin)
    def assert_original(self):
        self.assertEqual(m.tree_manifest(self.loader.plugin), self.original_files); self.assertFalse(self.work.exists())
        for k in ("pluginOrder", "frozenPlugins", "hiddenPlugins"): self.assertTrue({m.NAME, "other"} <= set(self.loader.settings[k]))
    def _reset_work(self): self.work.mkdir(mode=0o700); self.package = create_package(self.work / "package.zip")

    def test_install_update_faults_and_guards(self):
        obs, real = [], self.loader.call
        def spy(op, **a):
            if op in ("launch", "forget"): obs.append((op, bool(m.json_read(self.work / "journal.json").get("pending"))))
            return real(op, **a)
        with patch.object(self.loader, "call", side_effect=spy): self.installer.install(self.package, yes=True)
        self.assertFalse(self.work.exists()); self.assertEqual(m.json_read(self.loader.plugin / "package.json")["version"], "0.2.0")
        self.assertTrue(all(p == (op == "launch") for op, p in obs))
        self._reset_work(); self.old(); events = []
        with patch.object(m, 'UPDATE_PROGRESS', events.append): self.installer.install(self.package, yes=True)
        self.assertEqual([(e['stage'], e['percent']) for e in events], [('backing_up', 85), ('installing', 90), ('verifying', 95), ('cleanup', 99)])
        for k in ("pluginOrder", "frozenPlugins", "hiddenPlugins"): self.assertEqual(set(self.loader.settings[k]), {"other", "another", m.NAME})
        for mode in ("before", "after", "cancel", "verify", "corrupt", "broken_rpc", "obsolete_old"):
            with self.subTest(mode=mode):
                self.tearDown(); self.setUp(); self.old()
                if mode == "obsolete_old":
                    for f in ("dependencies.cdx.json", "licenses/sfextract-MIT.txt", "backend/v5.schema.json", "bin/runtime.json"): (self.loader.plugin / f).unlink()
                    self.original_files = m.tree_manifest(self.loader.plugin); self.loader.fail_verify = True
                elif mode in ("before", "after", "cancel"): self.loader.fail_install = mode
                elif mode in ("verify", "broken_rpc"): self.loader.fail_verify = True
                actual = self.loader.call
                def wrap(op, **a):
                    if mode == "broken_rpc" and op == "tasks" and self.loader.plugin.exists() and m.json_read(self.loader.plugin / "package.json")["version"] == "0.2.0": raise m.InstallError("plugin_startup_failed")
                    r = actual(op, **a)
                    if mode == "corrupt" and op == "launch" and a.get("kind") == "install" and a["artifact"].endswith("package.zip"): (self.loader.plugin / "main.py").write_text("corrupt")
                    return r
                with patch.object(self.loader, "call", side_effect=wrap), self.assertRaisesRegex(m.InstallError, "已恢复"): self.installer.install(self.package, yes=True)
                self.assert_original(); self.assertIsNone(self.loader.guard_id)
        self.tearDown(); self.setUp(); self.loader.fail_verify = True
        with self.assertRaisesRegex(m.InstallError, "已恢复"): self.installer.install(self.package, yes=True)
        self.assertFalse(self.loader.plugin.exists() or self.work.exists())
        self._reset_work(); self.old(); self.loader.fail_verify = False; self.loader.fail_install = "lost"
        with self.assertRaisesRegex(m.InstallError, "无法确认"): self.installer.install(self.package, yes=True)
        self.assertTrue((self.work / "rollback.zip").is_file() and (self.work / "package.zip").is_file()); self.loader.busy = False
        with self.assertRaisesRegex(m.InstallError, "无法确认"): self.installer.recover()
        with patch.object(self.loader, "root", return_value=self.root / "diff"), self.assertRaisesRegex(m.InstallError, "根目录"): self.installer.recover()
        self.loader.boot = "loader-2"; real_m = self.loader.mutate
        with patch.object(self.loader, "mutate", side_effect=lambda *a, **kw: (setattr(self.loader, "lost", False) or real_m(*a, **kw))): self.installer.recover()
        self.assert_original(); self._reset_work(); self.loader.fail_install = None; self.loader.fail_verify = self.loader.fail_rollback = True
        with self.assertRaisesRegex(m.InstallError, "rollback_failed"): self.installer.install(self.package, yes=True)
        self.assertEqual({f.name for f in self.work.iterdir()}, {"rollback.zip", "journal.json"})
        self.loader.fail_rollback = False; self.installer.recover(); self.assert_original(); self.installer.recover()
        self._reset_work(); self.loader.fail_verify = False
        with patch.object(m, "cleanup", side_effect=PermissionError("cf")), self.assertRaisesRegex(m.InstallError, "新版已验证"): self.installer.install(self.package, yes=True)
        self.assertEqual(m.json_read(self.work / "journal.json")["phase"], "complete"); self.installer.recover(); self.assertFalse(self.work.exists())
        self._reset_work(); self.loader.active = True
        with self.assertRaisesRegex(m.InstallError, "active"): self.installer.install(self.package, yes=True)
        self.loader.active = False; self.loader.settings["disabled_plugins"] = [m.NAME]
        with self.assertRaisesRegex(m.InstallError, "已禁用"): self.installer.install(self.package, yes=True)
        self.loader.settings["disabled_plugins"] = []
        with self.assertRaisesRegex(m.InstallError, "已取消"): self.installer.install(self.package, confirm=lambda _: "n")
        (self.work / "user.zip").write_text("keep")
        with self.assertRaises(m.InstallError): m.cleanup(self.work)
        (self.work / "user.zip").unlink(); outside = self.root / "outside"; outside.write_text("keep"); (self.work / "rollback.zip").symlink_to(outside)
        with self.assertRaisesRegex(m.InstallError, "符号链接"): m.cleanup(self.work)
        cache = self.root / "cache"
        with m.workspace_lock(cache):
            with self.assertRaisesRegex(m.InstallError, "另一个"), m.workspace_lock(cache): self.fail()
        self.assertEqual(list(cache.iterdir()), [])

class PackageAdapterAndDebugTests(unittest.TestCase):
    def setUp(self): self.tmp = tempfile.TemporaryDirectory(); self.root = Path(self.tmp.name); self.zip = self.root / "input.zip"
    def tearDown(self): self.tmp.cleanup()

    def test_reload_validation_cdp_and_debug_http(self):
        events = []
        with patch.object(m, 'UPDATE_PROGRESS', events.append):
            for args in ((100, 100, 'https://example.com/SHA256SUMS.txt'), (25, 0, 'https://example.com/' + m.ASSET, 100), (100, 0, 'https://example.com/' + m.ASSET, 100), (25, 0, 'https://example.com/' + m.ASSET)):
                m.download_progress(*args)
        self.assertEqual([e['percent'] for e in events], [20, 80, 0])
        status, ldr = self.root / 'result.json', Mock()
        ldr.call.side_effect = m.InstallError('CEF 连接已断开')
        m.reload_client_ui(ldr, {'status': str(status), 'client_context': 123}, 'v0.5.4')
        self.assertEqual((m.json_read(status)['restart'], m.json_read(status)['restart_context']), ('requested', 123))
        ldr.call.side_effect = m.InstallError('unsupported loader'); m.reload_client_ui(ldr, {'status': str(status)}, 'v0.5.4')
        self.assertEqual((m.json_read(status)['state'], m.json_read(status)['restart']), ('completed', 'failed'))
        ldr2 = m.Loader.__new__(m.Loader); ldr2.timeout = 0
        st = iter([{'known': True, 'done': False}, {'known': True, 'done': True, 'ok': True}])
        ldr2.call = Mock(side_effect=lambda op, **a: next(st) if op == 'status' else True)
        with patch.object(m.time, 'sleep'): ldr2.prepare_app_update()
        self.assertEqual([c.args[0] for c in ldr2.call.call_args_list], ['prepare_app_update', 'status', 'status', 'forget'])
        ldr2.call = Mock(side_effect=lambda op, **a: {'known': True, 'done': True, 'ok': False, 'error': 'rb'} if op == 'status' else True)
        with self.assertRaisesRegex(m.InstallError, 'rb'): ldr2.prepare_app_update()
        for name, mode in (("../escape", 0o100644), ("/abs", 0o100644), ("other/f", 0o100644), ("patchhub/a/../f", 0o100644), ("patchhub\\f", 0o100644), ("patchhub/link", 0o120777), ("patchhub/suid", 0o104755), ("patchhub/MAIN.PY", 0o100644)):
            create_package(self.zip)
            with zipfile.ZipFile(self.zip, "a") as b: info = zipfile.ZipInfo(name); info.filename = name; info.external_attr = mode << 16; b.writestr(info, "bad")
            with self.assertRaises(m.InstallError): m.validate_package(self.zip)
        for chg, exp in (({"plugin.json": b'{"name":"other"}'}, None), ({"plugin.json": None}, None), ({"package.json": None}, None), ({}, "9.9.9")):
            create_package(self.zip, changes=chg)
            with self.assertRaises(m.InstallError): m.validate_package(self.zip, exp)
        for chg in ({"bin/runtime.json": None, "bin/patchhub-core": None}, {"main.py": None, "dist/index.js": None}, {"plugin.json": json.dumps({"name": m.NAME, "api_version": 2, "flags": ["root"]}).encode()}):
            create_package(self.zip, changes=chg)
            self.assertEqual(m.validate_package(self.zip, "0.2.0")["version"], "0.2.0")
        old_dir, old_zip, rb = self.root / "old", self.root / "old.zip", self.root / "rb.zip"
        create_package(old_zip, "0.6.2"); unpack_fixture(old_zip, old_dir)
        for ob in ("dependencies.cdx.json", "licenses/sfextract-MIT.txt", "backend/v5.schema.json", "bin/runtime.json"): (old_dir / ob).unlink()
        with (patch.object(m.os, "fsync") if os.name == "nt" else contextlib.nullcontext()): orig = m.backup_plugin(old_dir, rb)
        self.assertEqual(m.validate_backup(rb, "0.6.2")["files"], orig["files"])
        with self.assertRaisesRegex(m.InstallError, "旧插件版本不一致"): m.validate_backup(rb, "0.6.3")
        create_package(self.zip); prefix = f"https://github.com/{m.REPOSITORY}/releases/download/v0.2.0/"
        rel = {"tag_name": "v0.2.0", "assets": [{"name": n, "browser_download_url": prefix + n} for n in (m.ASSET, "SHA256SUMS.txt")]}
        chk = m.digest(self.zip)
        dl = lambda url, out=None: json.dumps(rel).encode() if "api.github.com" in url else (f"{chk}  {m.ASSET}\n".encode() if url.endswith("SHA256SUMS.txt") else out.write_bytes(self.zip.read_bytes()))
        self.assertEqual(m.release_package(self.root, None, dl)["tag"], "v0.2.0")
        chk = "0" * 64
        with self.assertRaisesRegex(m.InstallError, "SHA-256"): m.release_package(self.root, None, dl)
        cdp = m.CDP(); cdp.sock = object()
        with patch.object(cdp, "_send"), patch.object(cdp, "_message", return_value={"id": 1, "result": {"exceptionDetails": {"exception": {"description": "Error: unsupported_loader_version\nstack"}}}}):
            with self.assertRaisesRegex(m.InstallError, "unsupported_loader_version"): cdp.evaluate("x")
        if os.name != "nt":
            for cfg, exp in (('Environment=PRIVILEGED_PATH=/home/deck/custom\nEnvironmentFiles=\n', '/home/deck/custom'), ('Environment=\nEnvironmentFiles=\nExecStart={ path=/home/deck/homebrew/service/PluginLoader ; }', '/home/deck/homebrew')):
                with patch.object(m.subprocess, "run", return_value=type("R", (), {"stdout": cfg})()): self.assertEqual(m.loader_root(), Path(exp).absolute())
            with patch.object(m.subprocess, "run", return_value=type("R", (), {"stdout": "EnvironmentFiles=/etc/c"})()), self.assertRaises(m.InstallError): m.loader_root()
            c, s = socket.socketpair(); c.settimeout(2); s.settimeout(2); cdp2 = m.CDP(timeout=1); cdp2.sock = c
            try:
                cdp2._send(b"hello"); f = s.recv(1024); mask = f[2:6]
                self.assertEqual(bytes(x ^ mask[i % 4] for i, x in enumerate(f[6:])), b"hello")
                s.sendall(b'\x01\x05{"ok"\x89\x01?\x80\x06:true}'); self.assertEqual(cdp2._message(), {"ok": True}); self.assertEqual(s.recv(1024)[0], 0x8a)
            finally: cdp2.close(); s.close()
        with self.assertRaises(m.InstallError): m.fetch('http://127.0.0.1:34567/session/latest')
        for u in ('http://example.com:34567/session/latest', 'http://127.0.0.1:34567/other/latest'):
            with self.assertRaises(m.InstallError): m.fetch(u, source='http://127.0.0.1:34567/session')
        data = b'actual HTTP bytes'
        class H(http.server.BaseHTTPRequestHandler):
            def do_GET(self): self.send_response(200); self.send_header('Content-Length', str(len(data))); self.end_headers(); self.wfile.write(data)
            def log_message(self, *a): pass
        srv = http.server.ThreadingHTTPServer(('127.0.0.1', 0), H); th = threading.Thread(target=srv.serve_forever); th.start()
        try:
            base = f'http://127.0.0.1:{srv.server_port}/session'; (self.root / 'debug-update-source.json').write_text(json.dumps({'base_url': base}))
            self.assertEqual(m.debug_source(self.root), base); evs = []
            with patch.object(m, 'DOWNLOAD_PROGRESS', lambda *e: evs.append(e)): m.fetch(base + '/download/v0.5.4/' + m.ASSET, self.root / 'pkg.zip', source=base)
            self.assertEqual(((self.root / 'pkg.zip').read_bytes(), evs[0][:2]), (data, (len(data), len(data))))
        finally: srv.shutdown(); th.join(); srv.server_close()
