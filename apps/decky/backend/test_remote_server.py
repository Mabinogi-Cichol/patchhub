"""Real loopback HTTP checks; source operations remain mocked at the host boundary."""
import asyncio
import io
import importlib.util
import json
from pathlib import Path
import socket
import sys
import tempfile
import types
import unittest
from unittest.mock import AsyncMock, Mock, patch
from urllib.parse import urlsplit
from uuid import uuid4

from aiohttp import ClientSession, ClientConnectorError, web
from bridge import CoreError
from remote_server import PREFERRED_PORT, RemoteServer, local_ipv4_addresses
from source_service import SourceService


TASK = {"task_id": "remote-task", "kind": "update_source", "key": "custom", "state": "running",
        "progress": {"phase": "fetch_index", "completed": 1, "total": 2}, "result": None,
        "error": None, "error_detail": None}
SOURCE = {"id": "custom", "role": "publisher", "enabled": True}


class RemoteServerTests(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        root = Path(self.temp.name)
        for name in ("index.html", "app.js", "style.css"):
            (root / name).write_text(f"static {name}", encoding="utf-8")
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
        self.addresses.start()
        self.addCleanup(self.addresses.stop)
        self.assertFalse(self.server.status()["enabled"])
        self.status = await self.server.start("127.0.0.1")
        self.client = ClientSession()

    async def asyncTearDown(self):
        await self.client.close()
        await self.server.stop()

    async def request(self, method, path, *, body=None, headers=None):
        values = {"Authorization": f"Bearer {self.status['access_key']}", "Origin": self.status["url"]}
        values.update(headers or {})
        payload = None
        if body is not None:
            payload = io.BytesIO(json.dumps(body, ensure_ascii=False).encode())
            values["Content-Type"] = "application/json"
        async with self.client.request(method, self.status["url"] + path, data=payload, headers=values) as response:
            return response.status, await response.json()

    async def test_games_upload_and_install_task(self):
        import uuid
        from tasks import TaskManager
        state = Path(self.temp.name) / "state"
        uploads = state / "host-v3/remote-uploads"
        uploads.mkdir(parents=True)
        games = [{"instance_id": "one", "appid": 42, "name": "A", "localized_name": "本地名", "library_path": "/one", "availability": "installed"},
                 {"instance_id": "two", "appid": 42, "name": "A", "localized_name": None, "library_path": "/two", "availability": "installed"}]
        self.plugin.bridge = types.SimpleNamespace(state_dir=state, process_identity={}, scan=AsyncMock(return_value={"installs": [{"game": g} for g in games]}))
        self.plugin.tasks = TaskManager()
        self.plugin.task_status = AsyncMock(side_effect=lambda task_id: self.plugin.tasks.status(task_id))
        self.plugin.cancel_task = AsyncMock(side_effect=lambda task_id: self.plugin.tasks.status(task_id))
        started = asyncio.Event()
        release = asyncio.Event()
        def start(instance, upload_id, fmt, path):
            async def work(task):
                self.assertEqual((instance, fmt, path.read_bytes()), ("one", "zip", b"archive"))
                started.set()
                await release.wait()
                return {"disposition": "completed", "state": "committed"}
            receipt = self.plugin.tasks.start("install", work)
            self.plugin.tasks.get(receipt["task_id"]).worker.add_done_callback(lambda _: path.unlink(missing_ok=True))
            return receipt
        self.plugin._start_remote_install = start
        _, listing = await self.request("GET", "/api/games")
        self.assertEqual([g["library"] for g in listing["games"]], ["/one", "/two"])
        self.assertEqual(listing["games"][0]["name"], "本地名")
        _, again = await self.request("GET", "/api/games")
        self.assertEqual(listing, again)
        game_id = listing["games"][0]["game_id"]
        submission = str(uuid.uuid4())
        headers = {"Authorization": f"Bearer {self.status['access_key']}", "Origin": self.status["url"],
                   "Content-Type": "application/octet-stream", "X-Patch-Format": "zip", "X-Submission-Id": submission}
        async with self.client.post(self.status["url"] + f"/api/games/{game_id}/installations", data=b"archive", headers=headers) as response:
            self.assertEqual(response.status, 202)
            receipt = await response.json()
        await started.wait()
        _, current = await self.request("GET", "/api/games/installations/current")
        self.assertEqual((current["installation"]["submission_id"], current["installation"]["task_id"]), (submission, receipt["task_id"]))
        _, task = await self.request("GET", "/api/tasks/" + receipt["task_id"])
        self.assertTrue(task["running"])
        self.assertIn("stage", task["progress"])
        release.set()
        await self.plugin.tasks.get(receipt["task_id"]).worker
        await asyncio.sleep(0)
        _, task = await self.request("GET", "/api/tasks/" + receipt["task_id"])
        self.assertEqual(task["result"]["state"], "committed")
        self.assertEqual(list(uploads.iterdir()), [])

    async def test_upload_rejects_invalid_and_busy_requests(self):
        import uuid
        self.plugin.tasks = types.SimpleNamespace(busy=lambda: True)
        self.server._games["game"] = ({"game_id": "game", "appid": 42, "name": "Game"}, "instance")
        headers = {"Authorization": f"Bearer {self.status['access_key']}", "Origin": self.status["url"],
                   "Content-Type": "application/octet-stream", "X-Patch-Format": "zip", "X-Submission-Id": str(uuid.uuid4())}
        for game_id, changes, expected in (("missing", {}, (404, "game_not_found")),
                                           ("game", {"X-Patch-Format": "rar"}, (400, "invalid_request")),
                                           ("game", {}, (409, "installer_busy"))):
            async with self.client.post(self.status["url"] + f"/api/games/{game_id}/installations", data=b"data", headers={**headers, **changes}) as response:
                self.assertEqual((response.status, (await response.json())["code"]), expected)

    async def test_disconnected_upload_reports_incomplete_without_starting_core(self):
        self.plugin.tasks = types.SimpleNamespace(busy=lambda: False)
        self.plugin._start_remote_install = Mock()
        state = Path(self.temp.name) / "state"
        uploads = state / "host-v3" / "remote-uploads"
        uploads.mkdir(parents=True)
        self.plugin.bridge = types.SimpleNamespace(state_dir=state, process_identity=None)
        self.server._games["game"] = ({"game_id": "game", "appid": 42, "name": "Game"}, "instance")
        origin = urlsplit(self.status["url"])
        submission = str(uuid4())
        _, writer = await asyncio.open_connection(origin.hostname, origin.port)
        try:
            writer.write((
                "POST /api/games/game/installations HTTP/1.1\r\n"
                f"Host: {origin.netloc}\r\n"
                f"Origin: {self.status['url']}\r\n"
                f"Authorization: Bearer {self.status['access_key']}\r\n"
                "Content-Type: application/octet-stream\r\n"
                "Content-Length: 4096\r\n"
                "X-Patch-Format: zip\r\n"
                f"X-Submission-Id: {submission}\r\n\r\n"
                "partial"
            ).encode("ascii"))
            await writer.drain()
            async with asyncio.timeout(5):
                while self.server._installation is None:
                    await asyncio.sleep(0)
            self.assertEqual(self.server._installation["state"], "receiving")
        finally:
            writer.close()
            await writer.wait_closed()
        async with asyncio.timeout(5):
            while self.server._receiving is not None:
                await asyncio.sleep(0)
        _, current = await self.request("GET", "/api/games/installations/current")
        self.assertEqual(current["installation"]["submission_id"], submission)
        self.assertEqual(current["installation"]["state"], "upload_failed")
        self.assertEqual(current["installation"]["error"]["code"], "upload_incomplete")
        self.plugin._start_remote_install.assert_not_called()
        self.assertEqual(list(uploads.iterdir()), [])

    async def test_static_resources_are_local_and_never_contain_key(self):
        nonces = []
        for path in ("/", "/index.html", "/app.js", "/style.css"):
            async with self.client.get(self.status["url"] + path) as response:
                self.assertEqual(response.status, 200)
                body = await response.text()
                self.assertNotIn(self.status["access_key"], body)
                self.assertEqual(response.headers["X-Content-Type-Options"], "nosniff")
                policy = response.headers["Content-Security-Policy"]
                self.assertNotIn("unsafe-inline", policy)
                if path in ("/", "/index.html"):
                    nonce = policy.split("'nonce-", 1)[1].split("'", 1)[0]
                    self.assertIn(f'content="{nonce}"', body)
                    nonces.append(nonce)
        self.assertEqual(len(set(nonces)), 2)
        status, _ = await self.request("GET", "/main.py")
        self.assertEqual(status, 404)

    async def test_artwork_is_scoped_to_authenticated_scanned_appids(self):
        game = {"instance_id": "one", "appid": 42, "name": "Game", "availability": "installed"}
        artwork = {"posters": {"42": {"mime": "image/png", "base64": "AA=="}}}
        bridge = self.plugin.bridge = types.SimpleNamespace(
            scan=AsyncMock(return_value={"installs": [{"game": game}]}),
            call_sync=AsyncMock(return_value=artwork),
        )
        self.assertEqual((await self.request("GET", "/api/games/artwork?appids=42"))[0], 404)
        self.assertEqual((await self.request("GET", "/api/games"))[0], 200)
        self.assertEqual((await self.request("GET", "/api/games/artwork?appids=42", headers={"Authorization": ""}))[0], 401)
        self.assertEqual((await self.request("GET", "/api/games/artwork?appids=42,no"))[0], 400)
        self.assertEqual((await self.request("GET", "/api/games/artwork?appids=42,99"))[0], 404)
        self.assertEqual(await self.request("GET", "/api/games/artwork?appids=42,42"), (200, artwork))
        bridge.call_sync.assert_awaited_once_with("steam_library_artwork", {"appids": [42]})

    async def test_auth_host_origin_and_fixed_route_boundaries(self):
        for authorization in ("", "Bearer wrong"):
            status, error = await self.request("GET", "/api/sources", headers={"Authorization": authorization})
            self.assertEqual((status, error["code"]), (401, "unauthorized"))
        status, error = await self.request("GET", "/api/sources", headers={"Host": "attacker.invalid"})
        self.assertEqual((status, error["code"]), (403, "invalid_host"))
        for origin in ("", "http://attacker.invalid"):
            status, error = await self.request("POST", "/api/sources", body={"code": "return {}"}, headers={"Origin": origin})
            self.assertEqual((status, error["code"]), (403, "invalid_origin"))
        self.plugin.import_script_source.assert_not_awaited()
        status, _ = await self.request("POST", "/api/install_patch", body={})
        self.assertEqual(status, 404)
        status, _ = await self.request("POST", "/api/sources", body=["invalid"])
        self.assertEqual(status, 400)
        status, _ = await self.request("POST", "/api/sources", body={"code": False})
        self.assertEqual(status, 400)

    async def test_source_routes_reuse_host_operations_and_full_lua(self):
        status, data = await self.request("GET", "/api/sources")
        self.assertEqual((status, data), (200, {"sources": [SOURCE], "settings_revision": 9}))
        code = "-- " + "完整来源" * 100000 + "\nreturn {}"
        status, data = await self.request("POST", "/api/sources", body={"code": code})
        self.assertEqual((status, data["task_id"]), (200, "remote-task"))
        self.plugin.import_script_source.assert_awaited_once_with(code, None)
        self.plugin.update_source.assert_awaited_once_with("custom", True)
        status, data = await self.request("PUT", "/api/sources/custom/script", body={"code": "edited"})
        self.assertEqual(status, 200)
        self.assertNotIn("task_id", data)
        self.plugin.import_script_source.assert_awaited_with("edited", "custom")
        status, data = await self.request("GET", "/api/sources/custom/script")
        self.assertEqual((status, data["code"]), (200, "return {}"))
        status, data = await self.request("GET", "/api/script-prompt")
        self.assertEqual((status, data["prompt"]), (200, "完整 AI 提示词"))
        for operation, body in (("enabled", {"enabled": False}), ("name", {"name": "新名称"}),
                                ("interval", {"interval_hours": 24})):
            status, _ = await self.request("PUT", f"/api/sources/custom/{operation}", body=body)
            self.assertEqual(status, 200)
        self.plugin.set_source_enabled.assert_awaited_once_with("custom", False, refresh=False)
        self.plugin.set_source_name.assert_awaited_once_with("custom", "新名称", refresh=False)
        self.plugin.set_source_update_interval.assert_awaited_once_with("custom", 24)
        status, data = await self.request("DELETE", "/api/sources/custom")
        self.assertEqual((status, data), (200, []))
        self.plugin.remove_source.assert_awaited_once_with("custom", refresh=False)

    async def test_import_update_start_failure_preserves_save_success(self):
        self.plugin.update_source.side_effect = RuntimeError("plugin_update_in_progress")
        status, data = await self.request("POST", "/api/sources", body={"code": "return {}"})
        self.assertEqual((status, data["settings_revision"]), (200, 9))
        self.assertEqual(data["task_error"]["code"], "plugin_update_in_progress")

    async def test_saved_settings_and_delete_succeed_when_followup_refresh_fails(self):
        sys.modules.setdefault("decky", types.ModuleType("decky"))
        spec = importlib.util.spec_from_file_location("remote_plugin_test", Path(__file__).parents[1] / "main.py")
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        plugin = module.Plugin()
        plugin.tasks = types.SimpleNamespace(busy=lambda: False)
        receipt = {"source_id": "custom", "settings_revision": 10}
        async def call_sync(method, params):
            if method == "list_sources":
                raise CoreError("source_read_failed", "read unavailable after save")
            return dict(receipt)
        bridge = types.SimpleNamespace(call_sync=AsyncMock(side_effect=call_sync))
        plugin.sources = SourceService(bridge, self.temp.name)
        self.server.plugin = plugin
        for method, path, body in (("PUT", "/api/sources/custom/name", {"name": "saved"}),
                                   ("PUT", "/api/sources/custom/enabled", {"enabled": False}),
                                   ("PUT", "/api/sources/custom/interval", {"interval_hours": 24}),
                                   ("DELETE", "/api/sources/custom", None)):
            status, data = await self.request(method, path, body=body)
            self.assertEqual((status, data), (200, receipt))
            self.assertEqual(plugin.sources.settings_revision, 10)
        self.assertNotIn("list_sources", [call.args[0] for call in bridge.call_sync.await_args_list])
        status, data = await self.request("GET", "/api/sources")
        self.assertEqual((status, data["code"]), (400, "source_read_failed"))

    async def test_domain_busy_and_storage_errors_keep_details(self):
        detail = "source.lua:12: " + "完整错误" * 1000
        for failure, expected_status, expected_code in (
                (CoreError("script_source_syntax_error", detail), 400, "script_source_syntax_error"),
                (RuntimeError("installer_busy"), 409, "installer_busy"),
                (OSError("disk unavailable"), 500, "storage_error")):
            self.plugin.import_script_source.side_effect = failure
            status, data = await self.request("POST", "/api/sources", body={"code": "invalid"})
            self.assertEqual((status, data["code"]), (expected_status, expected_code))
            if expected_code == "script_source_syntax_error":
                self.assertEqual(data["detail"], detail)

    async def test_remote_tasks_use_original_ids_progress_cancellation_and_result(self):
        status, _ = await self.request("GET", "/api/tasks/local-install-task")
        self.assertEqual(status, 404)
        status, task = await self.request("POST", "/api/sources/custom/updates", body={"force": True})
        self.assertEqual((status, task), (200, {"task_id": "remote-task"}))
        status, data = await self.request("GET", "/api/tasks/remote-task")
        self.assertTrue(data["running"])
        self.assertEqual(data["progress"], TASK["progress"])
        status, data = await self.request("POST", "/api/tasks/remote-task/cancel")
        self.assertEqual(status, 200)
        self.assertTrue(data["cancel_requested"])
        self.plugin.cancel_source_task.assert_awaited_once_with("remote-task")
        self.plugin.source_task_status.return_value = {**TASK, "state": "failed", "error": "network_failed", "error_detail": "upstream offline"}
        _, data = await self.request("GET", "/api/tasks/remote-task")
        self.assertFalse(data["running"])
        self.assertEqual(data["error"], {"code": "network_failed", "detail": "upstream offline"})
        self.plugin.source_task_status.return_value = {**TASK, "state": "completed", "result": {"settings_revision": 10}}
        _, data = await self.request("GET", "/api/tasks/remote-task")
        self.assertEqual(data["result"], {"settings_revision": 10})

    async def test_update_all_uses_core_targets_and_passes_active_sources(self):
        self.plugin.list_sources.return_value = {"settings_revision": 9, "sources": [SOURCE, {**SOURCE, "id": "disabled", "enabled": False},
                                                 {**SOURCE, "id": "fallback", "role": "fallback_indexer"},
                                                 {**SOURCE, "id": "active"}]}
        self.plugin.source_task_status.return_value = [
            {**TASK, "key": "active"}, {**TASK, "key": "done", "state": "completed"},
            {**TASK, "key": "match", "kind": "match_games"}]
        status, data = await self.request("POST", "/api/updates")
        self.assertEqual(status, 200)
        self.assertEqual(data, {
            "task_ids": ["remote-task"],
            "tasks": [{"source_id": "custom", "task_id": "remote-task"}],
        })
        self.plugin.list_sources.assert_awaited_once()
        self.plugin.bridge.call_sync.assert_awaited_once_with(
            "source_update_targets", {"active_source_ids": ["active"]})
        self.plugin.update_source.assert_awaited_once_with("custom", False)
        self.plugin.bridge.call_sync.return_value = {"source_ids": []}
        status, data = await self.request("POST", "/api/updates", body={"force": True})
        self.assertEqual((status, data), (200, {"task_ids": [], "tasks": []}))
        self.plugin.update_source.assert_awaited_once()

    async def test_update_all_forwards_force_and_core_target_order(self):
        self.plugin.source_task_status.return_value = []
        self.plugin.bridge.call_sync.return_value = {"source_ids": ["first", "second"]}
        status, data = await self.request("POST", "/api/updates", body={"force": True})
        self.assertEqual(status, 200)
        self.assertEqual([item["source_id"] for item in data["tasks"]], ["first", "second"])
        self.assertEqual(self.plugin.update_source.await_args_list,
                         [unittest.mock.call("first", True), unittest.mock.call("second", True)])

    async def test_stop_releases_port_and_restart_invalidates_old_key(self):
        original = self.status
        self.assertRegex(original["access_key"], r"^[0-9]{6}$")
        _, task = await self.request("POST", "/api/sources/custom/updates")
        self.assertEqual(await self.server.start("127.0.0.1"), original)
        await self.server.stop()
        self.assertEqual(self.server.status(), {"enabled": False, "addresses": ["127.0.0.1"], "url": None, "access_key": None})
        with self.assertRaises(ClientConnectorError):
            await self.client.get(original["url"])
        port = int(original["url"].rsplit(":", 1)[1])
        released = await asyncio.start_server(lambda reader, writer: writer.close(), "127.0.0.1", port)
        released.close()
        await released.wait_closed()
        self.status = await self.server.start("127.0.0.1")
        self.assertNotEqual(self.status["access_key"], original["access_key"])
        status, _ = await self.request("GET", "/api/sources", headers={"Authorization": f"Bearer {original['access_key']}"})
        self.assertEqual(status, 401)
        status, _ = await self.request("GET", f"/api/tasks/{task['task_id']}")
        self.assertEqual(status, 404)
        self.plugin.cancel_source_task.assert_not_awaited()

    async def test_default_port_stays_fixed_and_falls_back_while_occupied(self):
        self.assertEqual(int(self.status["url"].rsplit(":", 1)[1]), PREFERRED_PORT)
        await self.server.stop()
        occupied = await asyncio.start_server(lambda reader, writer: writer.close(), "127.0.0.1", PREFERRED_PORT)
        try:
            status = await self.server.start("127.0.0.1")
            self.assertNotEqual(int(status["url"].rsplit(":", 1)[1]), PREFERRED_PORT)
            await self.server.stop()
        finally:
            occupied.close()
            await occupied.wait_closed()
        status = await self.server.start("127.0.0.1")
        self.assertEqual(int(status["url"].rsplit(":", 1)[1]), PREFERRED_PORT)

    async def test_start_failures_do_not_publish_connection_details(self):
        await self.server.stop()
        with self.assertRaisesRegex(ValueError, "invalid_remote_address"):
            await self.server.start("0.0.0.0")
        with patch.object(web.TCPSite, "start", AsyncMock(side_effect=OSError("cannot bind"))):
            with self.assertRaisesRegex(OSError, "cannot bind"):
                await self.server.start("127.0.0.1")
        self.assertFalse(self.server.status()["enabled"])
        self.assertIsNone(self.server.status()["url"])
        self.assertIsNone(self.server.status()["access_key"])


@unittest.skipUnless(sys.platform == "linux", "requires Linux network interfaces")
class AddressTests(unittest.TestCase):
    def test_linux_interfaces_are_real_bindable_ipv4_addresses(self):
        for address in local_ipv4_addresses():
            with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as listener:
                listener.bind((address, 0))
