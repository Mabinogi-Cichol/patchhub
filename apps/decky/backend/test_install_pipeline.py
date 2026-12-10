"""One RPC owns preparation and installation, including a lost reply retry."""
import asyncio, tempfile, unittest, uuid
from unittest.mock import AsyncMock, ANY, Mock
from protocol_test_support import load_plugin_module, make_plugin
from types import SimpleNamespace
from tasks import TaskManager


module = load_plugin_module()
SEL = "zip-selection-0123456789abcdef01234567-42"


class InstallPipelineTests(unittest.IsolatedAsyncioTestCase):
    async def test_install_dedup_validation_startup_gate_and_status(self):
        with tempfile.TemporaryDirectory() as tmp:
            p = make_plugin(state_dir=tmp,
                install_patch=AsyncMock(return_value={"disposition": "completed", "state": "committed", "transaction_id": "tx-1",
                                                      "cleanup": {"status": "completed", "performed": True, "removed_bytes": 12, "failures": []}}),
                cleanup_cache=AsyncMock(return_value={"performed": True, "removed_bytes": 12}))
            rid = str(uuid.uuid4())
            args = ("local", "zip-selection-value-1", "install", rid)
            first = await p.start_patch_install_task(*args)
            t = p.tasks.get(first["task_id"]); await t.worker
            self.assertEqual(first, await p.start_patch_install_task(*args))
            self.assertEqual((t.snapshot()["state"], t.snapshot()["result"]["transaction_id"]), ("completed", "tx-1"))
            p.bridge.install_patch.assert_awaited_once_with("local", "zip-selection-value-1", "install", rid, "after_commit")
            p.bridge.cleanup_cache.assert_not_awaited()
            with self.assertRaisesRegex(ValueError, "request_identity_changed"):
                await p.start_patch_install_task("local", "zip-selection-changed-1", "install", rid)
            with self.assertRaises(TypeError):
                await p.start_patch_install_task("local", "exe-selection-a-1", archive="a.zip", operation="install")
            with self.assertRaisesRegex(ValueError, "invalid_request"):
                await p.start_patch_install_task("local", "zip-selection-a-1", manual_download={})
            p._startup_ready, p._startup_error = asyncio.Event(), None
            pending = asyncio.create_task(p.list_tasks()); await asyncio.sleep(0)
            self.assertFalse(pending.done()); p._startup_ready.set(); await pending
            p._startup_error = RuntimeError("installer_busy")
            with self.assertRaisesRegex(RuntimeError, "plugin_startup_failed"): await p.list_tasks()
            p._startup_error, finish = None, asyncio.Event()
            async def work(tk): await finish.wait(); tk.check(); return {"disposition": "completed", "state": "committed"}
            t2 = p.tasks.get(p.tasks.start("install", work)["task_id"])
            try:
                await p.list_tasks()
                self.assertEqual((await p.task_status(t2.value["task_id"]))["state"], "running")
            finally:
                t2.request_cancel(); finish.set(); await t2.worker


class CacheCleanupTests(unittest.IsolatedAsyncioTestCase):
    def make_plugin(self, enabled=True, state="committed", cleanup=None):
        out = {"disposition": "completed" if state == "committed" else "failed", "state": state, "transaction_id": "t",
               "cleanup": cleanup or {"status": "not_requested", "performed": False, "removed_bytes": 0, "failures": []}}
        p = make_plugin(auto_cleanup=enabled, install_patch=AsyncMock(return_value=out),
                        cleanup_cache=AsyncMock(return_value={"status": "completed", "performed": True, "removed_bytes": 12, "failures": []}))
        p.settings.snapshot = lambda: {"schema_version": 4, "auto_cleanup": enabled}
        return p

    async def install(self, p):
        task = p.tasks.get((await p.start_patch_install_task("instance", SEL, operation="install"))["task_id"])
        await task.worker
        return task.snapshot()

    async def test_install_cleanup_policies_and_outcomes(self):
        for enabled, policy, state, cleanup, exp_state in (
            (True, "after_commit", "committed", {"status": "completed", "performed": True, "removed_bytes": 12, "failures": []}, "completed"),
            (False, "disabled", "committed", {"status": "not_requested", "performed": False, "removed_bytes": 0, "failures": []}, "completed"),
            (True, "after_commit", "rolled_back", None, "failed"),
            (True, "after_commit", "needs_recovery", None, "failed"),
            (True, "after_commit", "committed", {"status": "partial", "performed": True, "removed_bytes": 12, "failures": [{"code": "disk_unavailable", "detail": "full"}]}, "completed"),
            (True, "after_commit", "committed", {"status": "failed", "performed": False, "removed_bytes": 0, "failures": [{"code": "permission_denied", "detail": "denied"}]}, "completed"),
        ):
            p = self.make_plugin(enabled, state, cleanup)
            res = await self.install(p)
            self.assertEqual((res["state"], res["result"]["state"]), (exp_state, state))
            p.bridge.install_patch.assert_awaited_once_with("instance", SEL, "install", ANY, policy)
            p.bridge.cleanup_cache.assert_not_awaited()

    async def test_manual_and_game_cache_rpcs_and_busy_guard(self):
        p = self.make_plugin()
        self.assertIsNone((await p.get_settings())["cache"])
        self.assertEqual((await p.clear_cache())["removed_bytes"], 12)
        inv = {"total_bytes": 1536, "entries": 2, "diagnostics": [{"code": "permission_denied", "detail": "denied"}]}
        p.bridge.cache_status = AsyncMock(return_value=inv)
        self.assertEqual(await p.cache_status(), inv)
        p.bridge.cache_status = AsyncMock(side_effect=RuntimeError("disk_unavailable"))
        with self.assertRaisesRegex(RuntimeError, "disk_unavailable"): await p.cache_status()
        ginv, gclean = {"total_bytes": 4096, "entries": 4, "diagnostics": []}, {"status": "completed", "performed": True, "removed_bytes": 4096, "failures": []}
        p.bridge.game_cache_status, p.bridge.cleanup_game_cache = AsyncMock(return_value=ginv), AsyncMock(return_value=gclean)
        self.assertEqual((await p.game_cache_status(), await p.cleanup_game_cache()), (ginv, gclean))
        p.sources = SimpleNamespace(tasks={"t1": SimpleNamespace(snapshot=lambda: {"state": "running"})})
        with self.assertRaisesRegex(RuntimeError, "source_task_running"): await p.cleanup_game_cache()


class ExeRpcTests(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        self.sel = "exe-selection-" + "a" * 24 + "-42"
        p = self.plugin = make_plugin(auto_cleanup=False,
            preview=AsyncMock(return_value={"executable": False, "selection_id": self.sel, "changes": []}),
            install_patch=AsyncMock(return_value={"disposition": "completed", "state": "committed", "selection_id": self.sel,
                "content_id": "exe-content-actual", "release_id": "source-official-42", "transaction_id": "core-id"}),
            list_transactions=AsyncMock(return_value=[{"transaction_id": "core-id", "state": "needs_recovery"}]),
            recover=AsyncMock(return_value=[{"transaction_id": "core-id", "state": "rolled_back"}]))
        p._installation_epoch, p._installation_revision = "fixture", 0

    async def test_exe_rpc_preview_install_history_and_manual_download(self):
        p = self.plugin
        with self.assertRaises(TypeError):
            await p.start_patch_install_task("instance", self.sel, archive="/tmp/arbitrary.exe", operation="overwrite")
        p.bridge.install_patch.assert_not_awaited(); self.assertFalse(p.tasks.busy())
        self.assertFalse((await p.preview("instance", self.sel))["executable"])
        p.bridge.preview.assert_awaited_once_with("instance", self.sel)
        t = p.tasks.get((await p.start_patch_install_task("instance", self.sel, "reinstall", "request"))["task_id"])
        await t.worker; res = t.snapshot()["result"]
        self.assertEqual((res["transaction_id"], res["selection_id"], res["content_id"]), ("core-id", self.sel, "exe-content-actual"))
        p.bridge.install_patch.assert_awaited_once_with("instance", self.sel, "reinstall", "request", "disabled")
        self.assertEqual((await p.list_transactions())[0]["state"], "needs_recovery")
        self.assertEqual((await p.recover())[0]["state"], "rolled_back")
        self.assertEqual(await p.installation_revision(), {"epoch": "fixture", "revision": 1})
        self.assertFalse(hasattr(p, "_dispatch_id"))
        p.bridge.install_patch.reset_mock(); p.settings.auto_cleanup = True
        link = {"source_id": "fixture", "candidate_id": "candidate-" + "a" * 24, "url": "https://user.example/download"}
        snap = dict(link)
        t2 = p.tasks.get((await p.start_patch_install_task("instance", None, "overwrite", "manual", link))["task_id"])
        link["url"] = "https://user.example/changed"; await t2.worker
        p.bridge.install_patch.assert_awaited_once_with("instance", None, "overwrite", "manual", "after_commit", manual_download=snap)
        with self.assertRaisesRegex(ValueError, "request_identity_changed"):
            await p.start_patch_install_task("instance", None, "overwrite", "manual", link)
        with self.assertRaisesRegex(ValueError, "invalid_request"):
            await p.start_patch_install_task("instance", "signed", "overwrite", "conflict", link)


class BackupCleanupTests(unittest.IsolatedAsyncioTestCase):
    async def test_backup_cleanup_passthrough_busy_and_bridge(self):
        p = module.Plugin()
        p.tasks = SimpleNamespace(busy=Mock(return_value=False))
        p.bridge = SimpleNamespace(
            backup_status=AsyncMock(return_value={"total_bytes": 12, "files": 1, "failures": []}),
            cleanup_backups=AsyncMock(return_value={"status": "partial", "removed_bytes": 12, "removed_files": 1, "failures": [{"code": "cleanup_failed", "detail": "access denied"}]}))
        self.assertEqual((await p.backup_status())["files"], 1)
        res = await p.cleanup_backups()
        self.assertEqual((res["status"], res["failures"][0]["detail"]), ("partial", "access denied"))
        p.tasks.busy.return_value = True; p.bridge.cleanup_backups.reset_mock()
        with self.assertRaisesRegex(RuntimeError, "installer_busy"): await p.cleanup_backups()
        p.bridge.cleanup_backups.assert_not_awaited()
        self.assertEqual((await p.backup_status())["total_bytes"], 12)
        b = object.__new__(module.CoreBridge); b._call = AsyncMock(return_value={})
        await b.backup_status(); await b.cleanup_backups()
        self.assertEqual(b._call.await_args_list, [unittest.mock.call("backup_status", {}), unittest.mock.call("cleanup_backups", {})])


class TaskHistoryTests(unittest.IsolatedAsyncioTestCase):
    async def test_retry_after_restart_and_identity_conflict(self):
        with tempfile.TemporaryDirectory() as state_dir:
            calls = 0
            async def install(_task):
                nonlocal calls; calls += 1; return {"disposition": "completed", "state": "committed"}
            details = dict(instance_id="game", release_id="release", operation="install", archive_path="first.zip", request_id=str(uuid.uuid4()))
            mgr = TaskManager(state_dir=state_dir)
            first = mgr.start("install", install, **details)
            await mgr.get(first["task_id"]).worker
            self.assertEqual(mgr.get(first["task_id"]).snapshot()["state"], "completed")
            restarted = TaskManager(state_dir=state_dir)
            self.assertEqual(restarted.start("install", install, **details), first)
            self.assertEqual((calls, restarted.get(first["task_id"]).snapshot()["state"]), (1, "completed"))
            with self.assertRaisesRegex(ValueError, "request_identity_changed"):
                restarted.start("install", install, **{**details, "archive_path": "other.zip"})
