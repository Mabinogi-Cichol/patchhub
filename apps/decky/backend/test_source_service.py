"""Offline checks for the Rust-backed `SourceService` adapter (no real binary)."""
import asyncio, tempfile, unittest
from pathlib import Path
from bridge import CoreError
from source_service import SourceService
from protocol_test_support import FakeBridge, response, event

SUMMARIES = [
    {"id": "patchmoe", "name": "patch.moe", "adapter": "patchmoe", "role": "publisher", "official_title_match": True,
     "priority": 100, "enabled": True, "pages": ["https://www.patch.moe/"], "page_hosts": ["www.patch.moe"],
     "download_hosts": ["download.patch.moe"], "status": "cached", "entry_count": 2, "revision": 1, "complete": True,
     "interval_hours": 24, "next_due_at": 1000, "cached_at": None, "checked_at": None, "origin": "builtin"},
    {"id": "hgamer", "name": "HGamer", "adapter": "hgamer", "role": "fallback_indexer", "official_title_match": False,
     "priority": 100, "enabled": True, "pages": ["https://hgamer.tw/"], "page_hosts": ["hgamer.tw"], "download_hosts": [],
     "status": "not_refreshed", "entry_count": 0, "revision": 0, "complete": False, "interval_hours": 0,
     "next_due_at": None, "cached_at": None, "checked_at": None, "origin": "builtin"},
]


class SourceServiceTests(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.bridge = FakeBridge()
        self.bridge.sync_results = {"get_capabilities": response("get_capabilities")["result"], "list_sources": list(SUMMARIES)}
        self.service = SourceService(self.bridge, Path(self.temp.name))

    async def settle(self, task_id):
        await asyncio.wait_for(self.service._tasks[task_id]["worker"], 1)
        return self.service.task_status(task_id)

    async def test_initialize_revisions_and_write_serialization(self):
        await self.service.initialize()
        self.assertEqual([c[0] for c in self.bridge.sync_calls], ["get_capabilities", "list_sources"])
        self.service.observe_revision(8)
        self.bridge.sync_results["list_sources"] = {"settings_revision": 7, "sources": SUMMARIES}
        await self.service.reload_snapshot()
        self.service._on_event({"match_updates": [], "progress": None}, {"event": "source_update", "settings_revision": 6})
        self.assertEqual(self.service.settings_revision, 8)
        self.bridge.sync_results["list_sources"] = {"not": "a list"}
        with self.assertRaises(ValueError): await self.service.initialize()
        active, maximum, persisted = 0, 0, {}
        async def cs(method, params):
            nonlocal active, maximum
            if method == "list_sources": return {"settings_revision": len(persisted), "sources": list(SUMMARIES)}
            active += 1; maximum = max(active, maximum)
            before = dict(persisted); await asyncio.sleep(0)
            before[params.get("source_id", "imported")] = method
            persisted.clear(); persisted.update(before); active -= 1
            return {"settings_revision": len(persisted)}
        self.bridge.call_sync = cs
        await asyncio.gather(self.service.set_name("one", "First"), self.service.set_enabled("two", True),
                             self.service.import_script_source("return {}"))
        self.assertEqual((maximum, persisted), (1, {"one": "set_source_name", "two": "set_source_enabled", "imported": "import_script_source"}))

    async def test_script_and_local_writes_and_validation(self):
        await self.service.initialize()
        code = "-- " + "来源代码" * 20000 + "\nreturn {}"
        self.bridge.sync_results.update(
            import_script_source=response("import_script_source")["result"],
            get_script_source=response("get_script_source")["result"],
            get_script_source_prompt=response("get_script_source_prompt")["result"],
            set_source_enabled={"settings_revision": 6, "source_id": "patchmoe", "enabled": False},
            set_game_source={"settings_revision": 6, "source_id": "patchmoe", "subscribed": False},
            remove_source={"settings_revision": 7, "source_id": "custom"},
            set_source_name={"settings_revision": 7, "source_id": "patchmoe", "name": "自定义"},
            set_source_update_interval={"settings_revision": 7, "source_id": "patchmoe", "interval_hours": 6},
        )
        for sid, exp in ((None, {"code": code, "api_version": 1}), ("fixture", {"code": code, "api_version": 1, "source_id": "fixture"})):
            self.bridge.sync_calls.clear()
            res = await self.service.import_script_source(code, sid, 1)
            self.assertEqual(self.bridge.sync_calls, [("import_script_source", exp)])
            self.assertEqual(self.service.settings_revision, res["settings_revision"])
        self.assertEqual(await self.service.get_script_source("fixture"), self.bridge.sync_results["get_script_source"])
        self.assertEqual(await self.service.get_script_source_prompt(), self.bridge.sync_results["get_script_source_prompt"])
        await self.service.set_enabled("patchmoe", False)
        await self.service.remove_source("custom")
        await self.service.set_game_source(42, "patchmoe", False)
        await self.service.set_name("patchmoe", "自定义")
        self.assertEqual((await self.service.set_update_interval("patchmoe", 6))["interval_hours"], 6)
        with self.assertRaises(ValueError): await self.service.remove_source("")
        for bad in (-1, 1.5, "24", None, True):
            with self.assertRaisesRegex(ValueError, "invalid_interval"):
                await self.service.set_update_interval("patchmoe", bad)
        self.bridge.sync_results["import_script_source"] = lambda _: (_ for _ in ()).throw(CoreError("script_source_syntax_error", "err"))
        with self.assertRaises(CoreError): await self.service.import_script_source("return {", "fixture", 1)
        self.assertFalse(self.service.state_dir.exists())

    async def test_tasks_progress_dedup_cancel_failure_pruning_and_close(self):
        await self.service.initialize()
        self.bridge.stream_events["update_source"] = [
            {"event": "source_progress", "source_id": "patchmoe", "phase": "index", "completed": 2, "total": 5, "running": True, "settings_revision": 5},
            event("source_update", source_id="patchmoe", settings_revision=5, status={"checked_at": 9, "cached_at": 8, "entry_count": 4, "code": "source_refreshed"}),
        ]
        self.bridge.stream_results["update_source"] = {"source_id": "patchmoe", "settings_revision": 6, "status": {"checked_at": 10, "cached_at": 10, "entry_count": 5, "code": "source_refreshed"}, "revision": 3, "complete": True, "affected_appids": [42]}
        final = await self.settle(self.service.start_update_source("patchmoe", True)["task_id"])
        self.assertEqual((final["state"], final["result"]["affected_appids"], final["progress"]["completed"], self.service.settings_revision), ("completed", [42], 2, 6))
        self.bridge.stream_events["match_games"] = [
            {"event": "match_progress", "phase": "inventory", "completed": 0, "total": 1, "running": True, "settings_revision": 5},
            event("match_update", appid=42, instance_id="i1", status="publisher_match", candidates=[{"candidate_id": "c1"}], diagnostics=[], settings_revision=5),
        ]
        self.bridge.stream_results["match_games"] = {"settings_revision": 5, "source_revisions": {"patchmoe": 3}, "results": [{"appid": 42, "instance_id": "i1", "status": "publisher_match", "candidates": [{"candidate_id": "c1"}], "diagnostics": [], "source_revisions": {"patchmoe": 3}}]}
        mf = await self.settle(self.service.start_match_games(["i1"], ["Game"], True)["task_id"])
        self.assertEqual((mf["state"], mf["match_updates"][0]["status"], mf["progress"]["phase"]), ("completed", "publisher_match", "inventory"))
        for bad_kw in ({}, {"instance_id": "i1", "appid": 42}, {"instance_id": "i1", "name_hints": ["a"] * 4}, {"appid": -1}, {"appid": 2 ** 32}):
            with self.assertRaises(ValueError): self.service.start_rematch_game(**bad_kw)
        with self.assertRaises(ValueError): self.service.start_match_games(["i1"], None, 1)
        self.bridge.gate = asyncio.Event()
        self.bridge.stream_results["rematch_game"] = {"settings_revision": 5, "source_revisions": {}, "results": []}
        t1, t1b, t2 = self.service.start_update_source("patchmoe"), self.service.start_update_source("patchmoe"), self.service.start_update_source("hgamer")
        m1, m2 = self.service.start_match_games(), self.service.start_match_games()
        r1, r2 = self.service.start_rematch_game(appid=42), self.service.start_rematch_game(appid=42)
        self.assertEqual((t1["task_id"], m1["task_id"], r1["task_id"]), (t1b["task_id"], m2["task_id"], r2["task_id"]))
        self.assertNotEqual(t1["task_id"], t2["task_id"])
        self.assertEqual(self.service.cancel_task(t1["task_id"])["state"], "cancelling")
        self.bridge.gate.set()
        self.assertEqual((await self.settle(t1["task_id"]))["state"], "cancelled")
        for tid in (t2["task_id"], m1["task_id"], r1["task_id"]): await self.settle(tid)
        for bad in ("missing",):
            with self.assertRaisesRegex(ValueError, "task_not_found"): self.service.task_status(bad)
            with self.assertRaisesRegex(ValueError, "task_not_found"): self.service.cancel_task(bad)
        self.bridge.gate = None
        for i in range(70): await self.settle(self.service.start_update_source(f"source-{i}")["task_id"])
        self.assertLessEqual(len(self.service.task_status()), 64)
        self.bridge._call = lambda *a, **kw: (_ for _ in ()).throw(CoreError("source_refresh_failed", "offline"))
        failed = await self.settle(self.service.start_update_source("patchmoe")["task_id"])
        self.assertEqual((failed["state"], failed["error"], failed["error_detail"]), ("failed", "source_refresh_failed", "offline"))
        self.bridge.gate = asyncio.Event()
        self.bridge._call = FakeBridge._call.__get__(self.bridge, FakeBridge)
        pending = self.service.start_update_source("patchmoe")
        await self.service.close(); await self.service.close()
        self.assertEqual((self.service.task_status(pending["task_id"])["state"], self.service._closed), ("cancelled", True))
