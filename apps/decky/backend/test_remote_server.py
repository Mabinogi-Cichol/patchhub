"""Real loopback HTTP checks; source operations remain mocked at the host boundary."""
import asyncio, io, json, socket, sys, tempfile, types, unittest
from pathlib import Path
from unittest.mock import AsyncMock, Mock, patch, call
from urllib.parse import urlsplit
from uuid import uuid4
from aiohttp import ClientSession, ClientConnectorError, web
from bridge import CoreError
from remote_server import PREFERRED_PORT, RemoteServer, local_ipv4_addresses
from source_service import SourceService
from protocol_test_support import load_plugin_module

TASK = {"task_id": "remote-task", "kind": "update_source", "key": "custom", "state": "running",
        "progress": {"phase": "fetch_index", "completed": 1, "total": 2}, "result": None, "error": None, "error_detail": None}
SOURCE = {"id": "custom", "role": "publisher", "enabled": True}


class RemoteServerTests(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        root = Path(self.temp.name)
        for name in ("app.js", "style.css"): (root / name).write_text(f"static {name}", encoding="utf-8")
        (root / "index.html").write_text('<meta name="patchhub-style-nonce" content="__PATCHHUB_STYLE_NONCE__">', encoding="utf-8")
        self.plugin = types.SimpleNamespace(
            sources=types.SimpleNamespace(settings_revision=9, task_status=Mock(return_value=[dict(TASK)])),
            list_sources=AsyncMock(return_value={"sources": [dict(SOURCE)], "settings_revision": 9}),
            bridge=types.SimpleNamespace(call_sync=AsyncMock(return_value={"source_ids": ["custom"]})),
            import_script_source=AsyncMock(return_value={"rule": dict(SOURCE), "settings_revision": 9}),
            get_script_source=AsyncMock(return_value={"code": "return {}", "source_id": "custom"}),
            get_script_source_prompt=AsyncMock(return_value={"prompt": "完整 AI 提示词"}),
            set_source_enabled=AsyncMock(return_value=[dict(SOURCE)]),
            set_source_name=AsyncMock(return_value=[dict(SOURCE)]),
            set_source_update_interval=AsyncMock(return_value={"interval_hours": 24}),
            remove_source=AsyncMock(return_value=[]),
            update_source=AsyncMock(return_value=dict(TASK)),
            source_task_status=AsyncMock(return_value=dict(TASK)),
            cancel_source_task=AsyncMock(return_value={**TASK, "state": "cancelling"}),
        )
        self.server = RemoteServer(self.plugin, root)
        self.addresses = patch("remote_server.local_ipv4_addresses", return_value=["127.0.0.1"])
        self.addresses.start(); self.addCleanup(self.addresses.stop)
        self.status = await self.server.start("127.0.0.1")
        self.client = ClientSession()

    async def asyncTearDown(self):
        await self.client.close()
        await self.server.stop()

    async def request(self, method, path, *, body=None, headers=None):
        vals = {"Authorization": f"Bearer {self.status['access_key']}", "Origin": self.status["url"], **(headers or {})}
        payload = None
        if body is not None:
            payload = io.BytesIO(json.dumps(body, ensure_ascii=False).encode())
            vals["Content-Type"] = "application/json"
        async with self.client.request(method, self.status["url"] + path, data=payload, headers=vals) as resp:
            return resp.status, await resp.json()

    async def test_games_upload_install_and_rejections(self):
        from tasks import TaskManager
        state = Path(self.temp.name) / "state"; uploads = state / "host-v3/remote-uploads"; uploads.mkdir(parents=True)
        games = [{"instance_id": "one", "appid": 42, "name": "A", "localized_name": "本地名", "library_path": "/one", "availability": "installed"},
                 {"instance_id": "two", "appid": 42, "name": "A", "localized_name": None, "library_path": "/two", "availability": "installed"}]
        self.plugin.bridge = types.SimpleNamespace(state_dir=state, process_identity={}, scan=AsyncMock(return_value={"installs": [{"game": g} for g in games]}))
        self.plugin.tasks = TaskManager()
        self.plugin.task_status = AsyncMock(side_effect=self.plugin.tasks.status)
        self.plugin.cancel_task = AsyncMock(side_effect=self.plugin.tasks.status)
        started, release = asyncio.Event(), asyncio.Event()
        def start(instance, upload_id, fmt, path):
            async def work(task):
                self.assertEqual((instance, fmt, path.read_bytes()), ("one", "zip", b"archive"))
                started.set(); await release.wait(); return {"disposition": "completed", "state": "committed"}
            r = self.plugin.tasks.start("install", work)
            self.plugin.tasks.get(r["task_id"]).worker.add_done_callback(lambda _: path.unlink(missing_ok=True))
            return r
        self.plugin._start_remote_install = start
        _, listing = await self.request("GET", "/api/games")
        self.assertEqual(([g["library"] for g in listing["games"]], listing["games"][0]["name"]), (["/one", "/two"], "本地名"))
        self.assertEqual(listing, (await self.request("GET", "/api/games"))[1])
        gid, sub = listing["games"][0]["game_id"], str(uuid4())
        hdrs = {"Authorization": f"Bearer {self.status['access_key']}", "Origin": self.status["url"],
                "Content-Type": "application/octet-stream", "X-Patch-Format": "zip", "X-Submission-Id": sub}
        async with self.client.post(self.status["url"] + f"/api/games/{gid}/installations", data=b"archive", headers=hdrs) as resp:
            self.assertEqual(resp.status, 202); receipt = await resp.json()
        await started.wait()
        self.assertEqual(((await self.request("GET", "/api/games/installations/current"))[1]["installation"]["task_id"]), receipt["task_id"])
        self.assertTrue((await self.request("GET", "/api/tasks/" + receipt["task_id"]))[1]["running"])
        for target, chg, exp in (("missing", {}, (404, "game_not_found")), (gid, {"X-Patch-Format": "rar"}, (400, "invalid_request")), (gid, {}, (409, "installer_busy"))):
            async with self.client.post(self.status["url"] + f"/api/games/{target}/installations", data=b"x", headers={**hdrs, **chg}) as resp:
                self.assertEqual((resp.status, (await resp.json())["code"]), exp)
        release.set(); await self.plugin.tasks.get(receipt["task_id"]).worker; await asyncio.sleep(0)
        self.assertEqual((await self.request("GET", "/api/tasks/" + receipt["task_id"]))[1]["result"]["state"], "committed")
        self.assertEqual(list(uploads.iterdir()), [])

    async def test_disconnected_upload_cleans_up(self):
        state = Path(self.temp.name) / "state"; uploads = state / "host-v3/remote-uploads"; uploads.mkdir(parents=True)
        self.plugin.tasks = types.SimpleNamespace(busy=lambda: False)
        self.plugin._start_remote_install = Mock()
        self.plugin.bridge = types.SimpleNamespace(state_dir=state, process_identity=None)
        self.server._games["game"] = ({"game_id": "game", "appid": 42, "name": "Game"}, "instance")
        origin, sub = urlsplit(self.status["url"]), str(uuid4())
        _, writer = await asyncio.open_connection(origin.hostname, origin.port)
        try:
            writer.write((f"POST /api/games/game/installations HTTP/1.1\r\nHost: {origin.netloc}\r\nOrigin: {self.status['url']}\r\n"
                          f"Authorization: Bearer {self.status['access_key']}\r\nContent-Type: application/octet-stream\r\n"
                          f"Content-Length: 4096\r\nX-Patch-Format: zip\r\nX-Submission-Id: {sub}\r\n\r\npartial").encode())
            await writer.drain()
            async with asyncio.timeout(5):
                while self.server._installation is None: await asyncio.sleep(0)
            self.assertEqual(self.server._installation["state"], "receiving")
        finally:
            writer.close(); await writer.wait_closed()
        async with asyncio.timeout(5):
            while self.server._receiving is not None: await asyncio.sleep(0)
        inst = (await self.request("GET", "/api/games/installations/current"))[1]["installation"]
        self.assertEqual((inst["submission_id"], inst["state"], inst["error"]["code"]), (sub, "upload_failed", "upload_incomplete"))
        self.plugin._start_remote_install.assert_not_called()
        self.assertEqual(list(uploads.iterdir()), [])

    async def test_static_auth_boundaries_and_artwork(self):
        nonces = []
        for path in ("/", "/index.html", "/app.js", "/style.css"):
            async with self.client.get(self.status["url"] + path) as resp:
                body = await resp.text()
                self.assertEqual((resp.status, resp.headers["X-Content-Type-Options"]), (200, "nosniff"))
                self.assertNotIn(self.status["access_key"], body)
                if path in ("/", "/index.html"):
                    nonce = resp.headers["Content-Security-Policy"].split("'nonce-", 1)[1].split("'", 1)[0]
                    self.assertIn(f'content="{nonce}"', body); nonces.append(nonce)
        self.assertEqual(len(set(nonces)), 2)
        for m, p, b, h, exp in (
            ("GET", "/main.py", None, None, 404), ("GET", "/api/sources", None, {"Authorization": ""}, 401),
            ("GET", "/api/sources", None, {"Authorization": "Bearer wrong"}, 401),
            ("GET", "/api/sources", None, {"Host": "attacker.invalid"}, 403),
            ("POST", "/api/sources", {"code": "return {}"}, {"Origin": "http://attacker.invalid"}, 403),
            ("POST", "/api/install_patch", {}, None, 404), ("POST", "/api/sources", ["bad"], None, 400),
            ("POST", "/api/sources", {"code": False}, None, 400)):
            self.assertEqual((await self.request(m, p, body=b, headers=h))[0], exp)
        game = {"instance_id": "one", "appid": 42, "name": "Game", "availability": "installed"}
        artwork = {"posters": {"42": {"mime": "image/png", "base64": "AA=="}}}
        self.plugin.bridge = types.SimpleNamespace(scan=AsyncMock(return_value={"installs": [{"game": game}]}), call_sync=AsyncMock(return_value=artwork))
        self.assertEqual((await self.request("GET", "/api/games/artwork?appids=42"))[0], 404)
        await self.request("GET", "/api/games")
        for q, exp in (("42", 401),): self.assertEqual((await self.request("GET", f"/api/games/artwork?appids={q}", headers={"Authorization": ""}))[0], exp)
        self.assertEqual((await self.request("GET", "/api/games/artwork?appids=42,no"))[0], 400)
        self.assertEqual((await self.request("GET", "/api/games/artwork?appids=42,99"))[0], 404)
        self.assertEqual(await self.request("GET", "/api/games/artwork?appids=42,42"), (200, artwork))
        self.plugin.bridge.call_sync.assert_awaited_once_with("steam_library_artwork", {"appids": [42]})

    async def test_source_routes_tasks_updates_and_errors(self):
        self.assertEqual(await self.request("GET", "/api/sources"), (200, {"sources": [SOURCE], "settings_revision": 9}))
        code = "-- " + "完整来源" * 100000 + "\nreturn {}"
        st, data = await self.request("POST", "/api/sources", body={"code": code})
        self.assertEqual((st, data["task_id"]), (200, "remote-task"))
        self.plugin.update_source.assert_awaited_once_with("custom", True)
        self.assertNotIn("task_id", (await self.request("PUT", "/api/sources/custom/script", body={"code": "edited"}))[1])
        self.assertEqual((await self.request("GET", "/api/sources/custom/script"))[1]["code"], "return {}")
        self.assertEqual((await self.request("GET", "/api/script-prompt"))[1]["prompt"], "完整 AI 提示词")
        for op, body in (("enabled", {"enabled": False}), ("name", {"name": "新名称"}), ("interval", {"interval_hours": 24})):
            self.assertEqual((await self.request("PUT", f"/api/sources/custom/{op}", body=body))[0], 200)
        self.assertEqual(await self.request("DELETE", "/api/sources/custom"), (200, []))
        self.plugin.update_source.side_effect = RuntimeError("plugin_update_in_progress")
        self.assertEqual((await self.request("POST", "/api/sources", body={"code": "return {}"}))[1]["task_error"]["code"], "plugin_update_in_progress")
        self.plugin.update_source.side_effect = None
        detail = "source.lua:12: " + "完整错误" * 1000
        for fail, exp in ((CoreError("script_source_syntax_error", detail), (400, "script_source_syntax_error")),
                          (RuntimeError("installer_busy"), (409, "installer_busy")), (OSError("disk"), (500, "storage_error"))):
            self.plugin.import_script_source.side_effect = fail
            st, d = await self.request("POST", "/api/sources", body={"code": "x"})
            self.assertEqual((st, d["code"]), exp)
            if exp[1] == "script_source_syntax_error": self.assertEqual(d["detail"], detail)
        self.assertEqual((await self.request("GET", "/api/tasks/missing"))[0], 404)
        self.assertEqual(await self.request("POST", "/api/sources/custom/updates", body={"force": True}), (200, {"task_id": "remote-task"}))
        self.assertTrue((await self.request("POST", "/api/tasks/remote-task/cancel"))[1]["cancel_requested"])
        self.plugin.source_task_status.return_value = {**TASK, "state": "failed", "error": "network_failed", "error_detail": "offline"}
        self.assertEqual((await self.request("GET", "/api/tasks/remote-task"))[1]["error"], {"code": "network_failed", "detail": "offline"})
        self.plugin.source_task_status.return_value = [{**TASK, "key": "active"}, {**TASK, "key": "done", "state": "completed"}]
        self.plugin.bridge.call_sync.return_value = {"source_ids": ["first", "second"]}
        self.plugin.update_source.reset_mock()
        st, d = await self.request("POST", "/api/updates", body={"force": True})
        self.assertEqual((st, [x["source_id"] for x in d["tasks"]]), (200, ["first", "second"]))
        self.plugin.bridge.call_sync.assert_awaited_with("source_update_targets", {"active_source_ids": ["active"]})
        self.assertEqual(self.plugin.update_source.await_args_list, [call("first", True), call("second", True)])

    async def test_saved_settings_without_refresh_and_lifecycle_ports(self):
        plugin = load_plugin_module().Plugin()
        plugin.tasks = types.SimpleNamespace(busy=lambda: False)
        receipt = {"source_id": "custom", "settings_revision": 10}
        async def cs(m, p):
            if m == "list_sources": raise CoreError("source_read_failed", "read unavailable")
            return dict(receipt)
        bridge = types.SimpleNamespace(call_sync=AsyncMock(side_effect=cs))
        plugin.sources = SourceService(bridge, self.temp.name)
        self.server.plugin = plugin
        for m, p, b in (("PUT", "/api/sources/custom/name", {"name": "s"}), ("PUT", "/api/sources/custom/enabled", {"enabled": False}),
                        ("PUT", "/api/sources/custom/interval", {"interval_hours": 24}), ("DELETE", "/api/sources/custom", None)):
            self.assertEqual(await self.request(m, p, body=b), (200, receipt))
        self.assertNotIn("list_sources", [c.args[0] for c in bridge.call_sync.await_args_list])
        self.assertEqual((await self.request("GET", "/api/sources"))[0], 400)
        original = self.status
        self.assertRegex(original["access_key"], r"^[0-9]{6}$")
        self.assertEqual(int(original["url"].rsplit(":", 1)[1]), PREFERRED_PORT)
        self.assertEqual(await self.server.start("127.0.0.1"), original)
        await self.server.stop()
        with self.assertRaises(ClientConnectorError): await self.client.get(original["url"])
        occupied = await asyncio.start_server(lambda r, w: w.close(), "127.0.0.1", PREFERRED_PORT)
        try:
            st = await self.server.start("127.0.0.1")
            self.assertNotEqual(int(st["url"].rsplit(":", 1)[1]), PREFERRED_PORT)
            self.assertNotEqual(st["access_key"], original["access_key"])
            await self.server.stop()
        finally:
            occupied.close(); await occupied.wait_closed()
        with self.assertRaisesRegex(ValueError, "invalid_remote_address"): await self.server.start("0.0.0.0")
        with patch.object(web.TCPSite, "start", AsyncMock(side_effect=OSError("cannot bind"))):
            with self.assertRaisesRegex(OSError, "cannot bind"): await self.server.start("127.0.0.1")
        self.assertFalse(self.server.status()["enabled"])


@unittest.skipUnless(sys.platform == "linux", "requires Linux network interfaces")
class AddressTests(unittest.TestCase):
    def test_linux_interfaces_are_real_bindable_ipv4_addresses(self):
        for address in local_ipv4_addresses():
            with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as listener:
                listener.bind((address, 0))
