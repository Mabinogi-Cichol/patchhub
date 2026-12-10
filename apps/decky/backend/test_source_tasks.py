"""RPC boundaries for v5 source tasks, projection and installation isolation."""
import asyncio, json, tempfile, types, unittest
from pathlib import Path
from unittest.mock import AsyncMock, Mock, patch
from bridge import CoreError
from protocol_test_support import load_plugin_module, response, make_plugin


module = load_plugin_module()


TASK = {"task_id": "task-1", "kind": "update_source", "key": "patchmoe", "state": "running",
        "instances": [], "appid": None, "progress": None, "match_updates": [], "result": None, "error": None, "error_detail": None}


PUBLISHER = {"id": "patchmoe", "name": "patch.moe", "adapter": "patchmoe", "enabled": True, "role": "publisher",
             "complete": False, "revision": 0, "entry_count": 0, "interval_hours": 0, "cached_at": None, "checked_at": None,
             "status": "not_refreshed", "origin": "builtin", "pages": [], "page_hosts": [], "download_hosts": [], "priority": 100, "official_title_match": False}


def pending_report(status="pending", sources=None):
    return {"installs": [
        {"game": {"instance_id": "local", "appid": 123, "availability": "installed"}, "patches": [], "discovery": {"status": status, "candidates": [], "diagnostics": []}},
        {"game": {"instance_id": "matched", "appid": 124, "availability": "installed"}, "patches": [], "discovery": {"status": "publisher_match", "candidates": [], "diagnostics": []}},
        {"game": {"instance_id": "uninstalled", "appid": 125, "availability": "not_installed"}, "patches": [], "discovery": {"status": "pending", "candidates": [], "diagnostics": []}},
    ], "sources": [PUBLISHER] if sources is None else sources, "settings_revision": 2,
        "pending_match_instances": ["local"] if status == "pending" else []}


class SourceTasksRpcTests(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)

    def plugin(self):
        p = make_plugin()
        p._scan_generation = 4
        p.sources = types.SimpleNamespace(
            settings_revision=2,
            start_update_source=Mock(return_value=dict(TASK)),
            start_match_games=Mock(return_value={**TASK, "kind": "match_games", "key": "match"}),
            start_rematch_game=Mock(return_value={**TASK, "kind": "rematch_game", "key": "local"}),
            task_status=Mock(side_effect=lambda tid=None: [dict(TASK)] if tid is None else dict(TASK)),
            cancel_task=Mock(return_value={**TASK, "state": "cancelling"}),
            set_update_interval=AsyncMock(return_value={"settings_revision": 3, "source_id": "patchmoe", "interval_hours": 6}),
            set_name=AsyncMock(),
            reload_snapshot=AsyncMock(return_value={"settings_revision": 2, "sources": [dict(PUBLISHER)]}),
            observe_revision=Mock(),
        )
        p.bridge = types.SimpleNamespace(
            scan=AsyncMock(return_value=pending_report(status="publisher_match")),
            call_sync=AsyncMock(return_value={"settings_revision": 2, "instances": []}),
            selection=module.CoreBridge.selection,
        )
        return p

    async def test_periodic_due_dedup_and_maintenance_gate(self):
        fixture = json.loads((Path(__file__).parents[3] / "packages/contracts/fixtures/automatic-source-scheduling.json").read_text(encoding="utf-8"))
        p, actual = self.plugin(), []
        p.sources.reload_snapshot.return_value = {"settings_revision": 2, "automatic_updates": {"periodic": fixture["periodic"] + [{"source_id": "running", "force": False}]}}
        p.sources.has_active_source_task = Mock(side_effect=lambda sid: sid in fixture["running"])
        p.sources.start_update_source = Mock(side_effect=lambda sid, force=False: actual.append({"source_id": sid, "force": force}))
        await p._check_due_sources()
        self.assertEqual(actual, fixture["periodic"])
        actual.clear(); p._app_update_gate = True; p.sources.reload_snapshot.reset_mock()
        await p._check_due_sources()
        self.assertEqual(actual, []); p.sources.reload_snapshot.assert_not_awaited()
        p._app_update_gate = False
        async def enter_maint(): p._app_update_gate = True; return {"settings_revision": 2, "automatic_updates": {"periodic": fixture["periodic"]}}
        p.sources.reload_snapshot.side_effect = enter_maint
        await p._check_due_sources()
        self.assertEqual(actual, [])

    async def test_delegation_scripts_status_and_busy_isolation(self):
        p = self.plugin()
        self.assertEqual((await p.update_source("patchmoe", True))["task_id"], "task-1")
        await p.match_games(["local"], ["Game"], True)
        await p.rematch_game("local", 123, ["Game"])
        p.sources.set_name.return_value = [{**PUBLISHER, "name": "Shiravune"}]
        self.assertEqual((await p.set_source_name("patchmoe", "Shiravune"))[0]["name"], "Shiravune")
        code = "-- " + "源码" * 40000 + "\nreturn {}"
        doc = {"source_id": "custom", "name": "Custom", "rule": {"id": "custom"}, "api_version": 1, "code": code, "sha256": "a" * 64}
        p.sources.get_script_source = AsyncMock(return_value=doc)
        p.sources.get_script_source_prompt = AsyncMock(return_value=response("get_script_source_prompt")["result"])
        p.sources.import_script_source = AsyncMock(return_value={"rule": doc["rule"], "name": "Custom", "settings_revision": 3})
        self.assertEqual(await p.get_script_source("custom"), doc)
        self.assertIn("prompt", await p.get_script_source_prompt())
        self.assertEqual((await p.import_script_source(code, "custom", 1))["settings_revision"], 3)
        detail = "source/custom.lua:8: " + "完整语法诊断" * 1000
        p.sources.import_script_source.side_effect = CoreError("script_source_syntax_error", detail)
        with self.assertRaises(RuntimeError) as f: await p.import_script_source("return {", "custom", 1)
        self.assertIn(detail, str(f.exception))
        self.assertEqual((await p.source_task_status("task-1"))["task_id"], "task-1")
        self.assertEqual(len(await p.source_task_status()), 1)
        self.assertEqual((await p.cancel_source_task("task-1"))["state"], "cancelling")
        finish = asyncio.Event()
        async def work(task): await finish.wait(); task.check(); return {"disposition": "completed", "state": "committed"}
        t = p.tasks.get(p.tasks.start("install", work)["task_id"])
        try:
            with self.assertRaisesRegex(RuntimeError, "installer_busy"): await p.set_source_update_interval("patchmoe", 6)
            with self.assertRaisesRegex(RuntimeError, "installer_busy"): await p.set_source_name("patchmoe", "Shiravune")
            await p.update_source("patchmoe"); await p.project_instances(["local"])
            self.assertEqual((await p.list_sources())["sources"][0]["id"], "patchmoe")
        finally:
            t.request_cancel(); finish.set(); await t.worker
        p.bridge.install_patch = AsyncMock(return_value={"disposition": "completed", "state": "committed"})
        started = await p.start_patch_install_task("local", "zip-selection-0123456789abcdef01234567-42", "install", "req-1")
        await p.tasks.get(started["task_id"]).worker
        self.assertEqual((await p.task_status(started["task_id"]))["state"], "completed")

    async def test_scan_projection_pending_match_and_dedup(self):
        p = self.plugin()
        report = await p.scan()
        self.assertEqual((report["generation"], report["settings_revision"]), (5, 2))
        p.bridge.call_sync.return_value = {"settings_revision": 2, "instances": [{"game": {"instance_id": "local"}}]}
        self.assertEqual((await p.project_instances(["local"]))["instances"][0]["game"]["instance_id"], "local")
        limit = module.MAX_INSTANCE_ID_BYTES
        inst = "界" * (limit // 3) + "a" * (limit % 3)
        await p.project_instances([inst])
        for bad in (None, "local", [1], [inst + "a"], ["local\u0085"], ["local\x7f"]):
            with self.assertRaises((ValueError, RuntimeError)): await p.project_instances(bad)
        p.bridge.scan.return_value = pending_report()
        await p.scan()
        p.sources.start_match_games.assert_called_once_with(["local"], force_details=False)
        p.sources.start_match_games.reset_mock()
        await p._startup_match_check()
        p.sources.start_match_games.assert_called_once_with(["local"], force_details=False)
        p.sources.start_match_games.reset_mock()
        p.bridge.scan.return_value = {**pending_report(), "pending_match_instances": []}
        await p.scan()
        p.sources.start_match_games.assert_not_called()
        for removed in ("_project_row", "_refresh_rows", "scan_status", "start_game_discovery", "cancel_source_query", "discover_game"):
            self.assertFalse(hasattr(p, removed))
        class MatchBridge:
            def __init__(self): self.gate, self.stream_calls = asyncio.Event(), []
            async def call_sync(self, m, params=None):
                return response("get_capabilities")["result"] if m == "get_capabilities" else {"settings_revision": 2, "sources": [dict(PUBLISHER)]}
            async def _call(self, m, params, on_event=None, cancel=None, controlled=None, request_id=None, browser_request=None):
                assert callable(browser_request); self.stream_calls.append((m, params))
                while not self.gate.is_set():
                    if cancel and cancel.is_set(): raise CoreError("task_cancelled")
                    await asyncio.sleep(0)
                return {"settings_revision": 2, "source_revisions": {}, "results": []}
        mb = MatchBridge()
        svc = await module.SourceService(mb, self.temp.name).initialize()
        p2 = module.Plugin(); p2._scan_generation = 0; p2.sources = svc; p2.bridge = types.SimpleNamespace(scan=AsyncMock(return_value=pending_report()))
        try:
            await p2.scan()
            while not mb.stream_calls: await asyncio.sleep(0)
            await p2.scan()
            self.assertEqual(len(mb.stream_calls), 1)
            mb.gate.set(); await svc._tasks[svc.task_status()[0]["task_id"]]["worker"]
            await p2.scan()
            while len(mb.stream_calls) < 2: await asyncio.sleep(0)
            self.assertEqual(len(mb.stream_calls), 2)
        finally:
            await svc.shutdown()


class FakeSources:
    def __init__(self, *batches):
        self.settings_revision, self.batches, self.reloads, self.started, self.active = 2, list(batches), 0, [], set()
    async def reload_snapshot(self):
        idx = min(self.reloads, len(self.batches) - 1); self.reloads += 1
        return {"settings_revision": self.settings_revision, "automatic_updates": {"periodic": self.batches[idx]}}
    def has_active_source_task(self, sid): return sid in self.active
    def start_update_source(self, sid, force): self.started.append((sid, force))


def plugin_with(sources):
    p = module.Plugin(); p.sources = sources; return p


class SchedulerTests(unittest.IsolatedAsyncioTestCase):
    async def test_due_eligibility_loop_failure_recovery_and_revision_guard(self):
        s = FakeSources([{"source_id": "busy", "force": False}, {"source_id": "due", "force": False}], [])
        s.active.add("busy"); p = plugin_with(s)
        self.assertEqual((await p._check_due_sources(), await p._check_due_sources(), s.started), (["due"], [], [("due", False)]))
        s2, waits = FakeSources([{"source_id": "due", "force": False}]), []
        async def sleep1(sec): waits.append(sec); raise asyncio.CancelledError()
        with patch.object(module.asyncio, "sleep", new=sleep1):
            with self.assertRaises(asyncio.CancelledError): await plugin_with(s2)._scheduler_loop()
        self.assertEqual((s2.reloads, s2.started, waits), (1, [("due", False)], [60]))
        class FailOnce(FakeSources):
            async def reload_snapshot(self):
                if not self.started: self.started.append(("failed-once", False)); raise RuntimeError("core_process_failed")
                return {"settings_revision": self.settings_revision, "automatic_updates": {"periodic": [{"source_id": "due", "force": False}]}}
        s3, waits3 = FailOnce(), []
        async def sleep2(sec):
            waits3.append(sec)
            if len(waits3) == 2: raise asyncio.CancelledError()
        with patch.object(module.asyncio, "sleep", new=sleep2), self.assertLogs(level="WARNING"):
            with self.assertRaises(asyncio.CancelledError): await plugin_with(s3)._scheduler_loop()
        self.assertEqual((waits3, s3.started), ([60, 60], [("failed-once", False), ("due", False)]))
        class Late(FakeSources):
            async def reload_snapshot(self):
                snap = await super().reload_snapshot(); self.settings_revision += 1; return snap
        s4 = Late([{"source_id": "disabled", "force": False}])
        self.assertEqual((await plugin_with(s4)._check_due_sources(), s4.started), ([], []))


class ProjectionTests(unittest.IsolatedAsyncioTestCase):
    async def test_scan_and_project_instances(self):
        row = {"game": {"instance_id": "local", "appid": 1, "name": "Game", "availability": "installed", "buildid": "123"},
               "patches": [{"release_id": "zip-release"}], "discovery": {"status": "publisher_match", "candidates": [], "diagnostics": []}}
        p = module.Plugin(); p._scan_generation = 6
        p.bridge = types.SimpleNamespace(
            scan=AsyncMock(return_value={"installs": [row], "sources": [], "settings_revision": 9, "diagnostics": [], "pending_match_instances": []}),
            call_sync=AsyncMock(return_value={"settings_revision": 9, "instances": [{"game": {"instance_id": "one", "appid": 1}, "patches": []}, {"game": {"instance_id": "two", "appid": 2}, "patches": []}]}))
        p.sources = types.SimpleNamespace(observe_revision=Mock(), settings_revision=9)
        res = await p.scan()
        p.bridge.scan.assert_awaited_once_with(); p.sources.observe_revision.assert_called_once_with(9)
        self.assertEqual((res["installs"], res["generation"], res["settings_revision"]), ([row], 7, 9))
        p.bridge.scan.reset_mock()
        proj = await p.project_instances(["one", "two"])
        p.bridge.scan.assert_not_awaited()
        p.bridge.call_sync.assert_awaited_once_with("project_instances", {"instance_ids": ["one", "two"]})
        self.assertEqual([r["game"]["instance_id"] for r in proj["instances"]], ["one", "two"])
