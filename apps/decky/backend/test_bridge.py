"""Generated v5 fixtures exercised through the actual Decky JSONL reader."""
import asyncio, copy, json, os, tempfile, unittest, time
from pathlib import Path
from unittest.mock import AsyncMock, patch, Mock
from bridge import CoreBridge, CoreError, _unique_object, METHODS
from protocol_validation import validate_event, validate_id, validate_capabilities
from protocol_test_support import (
    CASES, FakeProcess as _FakeProcess, FakeProcess, ControlledPeer as Peer,
    ControlledPeer as ControlledProcess, response, event, outcome, make_bridge,
    validate_request as validate_contract_request, validate_response as validate_contract_response,
    validate_event as validate_contract_event,
)
from tasks import Task, TaskManager, current_task


SEL = "zip-selection-0123456789abcdef01234567-42"


class GeneratedContractTests(unittest.TestCase):
    def test_all_generated_cases(self):
        for group, validate in (
            ("requests", lambda c: validate_contract_request(c["request"], c.get("task_channel"))),
            ("responses", lambda c: validate_contract_response(c["response"], c["method"], "fixture")),
            ("events", lambda c: validate_contract_event(c["event"], "fixture")),
        ):
            for case in CASES[group]:
                with self.subTest(group=group, name=case["name"]):
                    if case.get("error"):
                        with self.assertRaises((ValueError, RuntimeError)):
                            validate(case)
                    else:
                        validate(case)

    def test_startup_versions_sequences_raw_json_and_utf8_ids(self):
        for group, key, value, code in (("protocol_version", None, 5.0, "unsupported_protocol"),
                                        ("contracts", "outcome_version", True, "capability_mismatch"),
                                        ("installer", "schema_version", True, "installer_schema_unsupported"),
                                        ("sources", "script_api_version", 1.0, "installer_schema_unsupported")):
            caps = response("get_capabilities")["result"]
            if key is None: caps[group] = value
            else: caps[group][key] = value
            with self.assertRaisesRegex(ValueError, code): validate_capabilities(caps)
        for case in CASES["sequences"]:
            last, decisions = -1, []
            for idx, row in enumerate(case["events"]):
                if "terminal_after" in case and idx >= case["terminal_after"]:
                    decisions.append("drop"); continue
                try:
                    validate_event(row, "fixture")
                    seq = CoreBridge._source_event(row, last)
                    decisions.append("drop" if seq <= last else "accept")
                    last = max(last, seq)
                except RuntimeError:
                    decisions.append("error")
            self.assertEqual(decisions, case["expected"], case["name"])
        for case in CASES.get("raw_requests", []):
            payload = case["json"].encode() if "json" in case else bytes.fromhex(case["hex"])
            with self.assertRaises((ValueError, UnicodeDecodeError)):
                json.loads(payload, object_pairs_hook=_unique_object)
        self.assertEqual(validate_id("界" * 42, 128), "界" * 42)
        for bad in ("界" * 43, "a\u0085", "a\x7f", "a\x00", "\ud800"):
            with self.assertRaises(ValueError): validate_id(bad, 128)


class BridgeStreamTests(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        self.bridge = make_bridge(self, with_state=True, preflight=False)

    async def test_preflight_handshake_and_request_shape(self):
        for key, value, expected in [("version", v, "unsupported_protocol") for v in (1, 2, 3)] + [
            ("contracts", None, "capability_mismatch"), ("methods", [], "capability_mismatch"),
            ("schema", 99, "installer_schema_unsupported")]:
            captured = []
            def factory(rid, req):
                captured.append(req)
                row = response("get_capabilities", rid)
                if key == "version": row["protocol_version"] = value
                elif key == "schema": row["result"]["installer"]["schema_version"] = value
                else: row["result"][key] = value
                return [], row
            with patch("bridge.asyncio.create_subprocess_exec", side_effect=lambda *a, **kw: _FakeProcess(factory)):
                with self.assertRaisesRegex((RuntimeError, ValueError), expected):
                    await self.bridge.install_patch("instance", SEL, operation="overwrite")
            self.assertEqual([r["method"] for r in captured], ["get_capabilities"])
            self.assertFalse(self.bridge.state_dir.exists())
        for case in CASES["responses"]:
            if case["method"] != "get_capabilities" or not case["response"]["ok"]: continue
            self.bridge._preflight_done = False
            def cap_factory(rid, req, c=case):
                row = copy.deepcopy(c["response"]); row["request_id"] = rid; return [], row
            with patch("bridge.asyncio.create_subprocess_exec", return_value=_FakeProcess(cap_factory)):
                if case.get("error"):
                    with self.assertRaisesRegex((ValueError, RuntimeError), case["error"]): await self.bridge.preflight()
                    self.assertFalse(self.bridge._preflight_done)
                else:
                    await self.bridge.preflight()
                    self.assertTrue(self.bridge._preflight_done)
        captured = []
        with patch("bridge.asyncio.create_subprocess_exec", side_effect=lambda *a, **kw: _FakeProcess(lambda rid, req: (captured.append(req) or [], response(req["method"], rid)))):
            with self.assertRaisesRegex(ValueError, "invalid_operation"):
                await self.bridge.install_patch("instance", SEL)
            await self.bridge.install_patch("instance", SEL, operation="overwrite", request_id="same")
        self.assertEqual(captured[-1]["request_id"], "same")
        self.assertNotIn("request_id", captured[-1]["params"])
        self.assertEqual(set(captured[-1]["params"]["host"]), {"roots", "state_dir", "platform"})

    async def test_events_envelopes_and_errors(self):
        self.bridge._preflight_done = True
        seen = []
        with patch("bridge.asyncio.create_subprocess_exec", return_value=_FakeProcess(
                lambda rid, req: ([event("source_progress", rid, sequence=0), event("source_progress", rid, sequence=0),
                                   event("source_progress", rid, sequence=1), event("source_progress", rid, sequence=0),
                                   response("update_source", rid)], {"event": "source_progress"}))):
            await self.bridge._call("update_source", {"source_id": "fixture"}, on_event=seen.append)
        self.assertEqual([r["sequence"] for r in seen], [0, 1])
        for mutate in (lambda r: r.update(sequence=True), lambda r: r.update(request_id="wrong"),
                       lambda r: r.update(sequence=1), lambda r: r.update(protocol_version=3),
                       lambda r: r.update(sequence=9007199254740992)):
            def bad_ev(rid, req, m=mutate):
                r = event("source_progress", rid); m(r); return [r], response("update_source", rid)
            with patch("bridge.asyncio.create_subprocess_exec", return_value=_FakeProcess(bad_ev)):
                with self.assertRaisesRegex(RuntimeError, "contract_mismatch|unsupported_protocol"):
                    await self.bridge._call("update_source", {"source_id": "fixture"})
        for make in (lambda rid: {**response("scan", rid), "extra": True},
                     lambda rid: {"protocol_version": 5, "request_id": rid, "ok": False, "error": {"code": "bad; text", "detail": None}},
                     lambda rid: {"protocol_version": 5, "request_id": rid, "ok": False, "error": {"code": "valid", "detail": 1}}):
            with patch("bridge.asyncio.create_subprocess_exec", return_value=_FakeProcess(lambda rid, req, f=make: ([], f(rid)))):
                with self.assertRaisesRegex(RuntimeError, "contract_mismatch"): await self.bridge.scan()
        payload = {"future": {"value": 1.5}}
        with patch("bridge.asyncio.create_subprocess_exec", return_value=_FakeProcess(
                lambda rid, req: ([], {"protocol_version": 5, "request_id": rid, "ok": True, "result": payload}))):
            self.assertEqual(await self.bridge.scan(), payload)
        for detail in ({}, {"detail": None}, {"detail": "完整错误\n" * 1000}):
            err = {"code": "invalid_core_response", **detail}
            with patch("bridge.asyncio.create_subprocess_exec", return_value=_FakeProcess(
                    lambda rid, req, e=err: ([], {"protocol_version": 5, "request_id": rid, "ok": False, "error": e}))):
                with self.assertRaises(CoreError) as cap: await self.bridge.scan()
            self.assertEqual((cap.exception.code, cap.exception.detail), (err["code"], err.get("detail")))

    async def test_terminal_tail_and_nonzero_exit_and_large_io(self):
        self.bridge._preflight_done = True
        class TailProc:
            def __init__(self, tail):
                self.tail, self.returncode, self.reader, self.read_sizes, self.readline_calls, self.closed, self.drained = tail, None, asyncio.StreamReader(), [], 0, False, 0
                self.stdout = self.stdin = self
            def write(self, data):
                rid = json.loads(data)["request_id"]
                t = self.tail(rid) if callable(self.tail) else self.tail
                self.reader.feed_data(json.dumps(response("install_patch", rid)).encode() + b"\n" + t)
                self.reader.feed_eof()
            async def drain(self): pass
            def close(self): self.closed = True
            async def readline(self): self.readline_calls += 1; return await self.reader.readline()
            async def read(self, size):
                self.read_sizes.append(size); assert self.closed
                chunk = await self.reader.read(size); self.drained += len(chunk); return chunk
            async def wait(self): self.returncode = 0
        for tail in (b"{malformed\n", b"\xff\n", b"x" * (1 << 20) + b"\n",
                     lambda rid: json.dumps(response("install_patch", rid, outcome("rolled_back", "task_cancelled"))).encode() + b"\n"):
            peer = TailProc(tail)
            with patch("bridge.asyncio.create_subprocess_exec", return_value=peer), self.assertLogs("bridge", level="WARNING") as cap:
                res = await self.bridge.install_patch("instance", SEL, operation="overwrite")
            self.assertEqual((res["state"], res["disposition"], peer.readline_calls, peer.closed), ("committed", "completed", 1, True))
            self.assertTrue(peer.drained > 0 and all(s == 65536 for s in peer.read_sizes))
            self.assertIn("core_output_after_terminal:", cap.output[0])
        class NonZero(_FakeProcess):
            async def wait(self): self.returncode = 17
        for state, err, disp in (("committed", None, "completed"), ("rolled_back", "task_cancelled", "cancelled")):
            with patch("bridge.asyncio.create_subprocess_exec", return_value=NonZero(lambda rid, req: ([], response("install_patch", rid, outcome(state, err))))):
                with self.assertLogs("bridge", level="WARNING") as cap:
                    self.assertEqual((await self.bridge.install_patch("instance", SEL, operation="overwrite"))["disposition"], disp)
            self.assertIn("core_exit_after_terminal: 17", cap.output[0])
        params = copy.deepcopy(next(c["request"]["params"] for c in CASES["requests"] if c["name"] == "script-import-large-new"))
        params.pop("host", None)
        peer = _FakeProcess(lambda rid, req: ([], response("import_script_source", rid)))
        with patch("bridge.asyncio.create_subprocess_exec", return_value=peer):
            await self.bridge._call("import_script_source", params, request_id="large")
        self.assertEqual(json.loads(peer.payload.split(b"\n", 1)[0])["params"]["code"], params["code"])
        line_size, captured = 9 * 1024 * 1024, {}
        class BigProc(_FakeProcess):
            def __init__(self, limit): super().__init__(None); self.stdout = asyncio.StreamReader(limit=limit)
            def write(self, data):
                enc = json.dumps(response("scan", json.loads(data.split(b"\n", 1)[0])["request_id"])).encode()
                self.stdout.feed_data(enc + b" " * (line_size - len(enc)) + b"\n"); self.stdout.feed_eof()
            async def readline(self): return await self.stdout.readline()
            async def read(self, size=65536): return await self.stdout.read(size)
        with patch("bridge.asyncio.create_subprocess_exec", side_effect=lambda *a, **kw: (captured.update(kw) or BigProc(kw.get("limit", 65536)))):
            self.assertEqual((await self.bridge.scan())["installs"], response("scan")["result"]["installs"])
        self.assertEqual(captured["limit"], float("inf"))


class BridgeIntegrationAndQueueTests(unittest.IsolatedAsyncioTestCase):
    async def test_real_core_script_and_scan(self):
        from source_service import SourceService
        configured = os.environ.get("PATCHHUB_TEST_CORE")
        binary = Path(configured) if configured else Path(__file__).resolve().parents[3] / "target/debug" / ("patchhub-core.exe" if os.name == "nt" else "patchhub-core")
        if not configured and not binary.exists(): self.skipTest("core binary not built")
        with tempfile.TemporaryDirectory() as tmp:
            bridge = CoreBridge(binary, state_dir=Path(tmp) / "state")
            await bridge.preflight()
            self.assertNotIn("catalog_trust", await bridge.scan())
            with self.assertRaisesRegex(CoreError, "instance_not_found"):
                await bridge.preview("nonexistent-p5-instance", SEL)
            svc = SourceService(bridge, Path(tmp) / "state")
            self.assertIn("docs/custom-subscription-sources.md", (await svc.get_script_source_prompt())["prompt"])
            bundled = await svc.get_script_source("patchmoe")
            self.assertEqual(bundled["rule"]["adapter"], "lua")
            await svc.initialize()
            code = "-- " + "脚本源码" * 15000 + "\nreturn { meta = { name = 'Fixture', pages = {'https://example.com/list'}, page_hosts = {'example.com'}, download_hosts = {'download.example.com'} }, collect_index = function() while true do end end }"
            with self.assertRaises(CoreError) as f: await svc.import_script_source(code, "patchmoe", 1)
            self.assertEqual(f.exception.code, "source_builtin_readonly")
            sid = (await svc.import_script_source(code))["rule"]["id"]
            self.assertEqual((await svc.get_script_source(sid))["code"], code)
            updated = "return { meta = { name = 'Fixture', pages = {'https://example.com/list'} }, collect_index = function() error('x') end }"
            await svc.import_script_source(updated, sid, 1)
            for bad, exp in (("return {", "script_source_syntax_error"), ("return {}", "invalid_source_meta"),
                             ("while true do end\nreturn { meta = { pages = {'https://example.com/list'} } }", "script_source_init_limit_exceeded")):
                with self.assertRaises(CoreError) as f: await svc.import_script_source(bad, sid, 1)
                self.assertEqual(f.exception.code, exp)
            restarted = SourceService(bridge, Path(tmp) / "state")
            self.assertEqual((await restarted.get_script_source(sid))["code"], updated)
            self.assertNotIn(sid, [s["id"] for s in await restarted.remove_source(sid)])
            with self.assertRaises(CoreError) as f: await restarted.remove_source(sid)
            self.assertEqual(f.exception.code, "unknown_source")

    async def test_journal_read_queue_and_manual_download(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp); binary = root / "binary"; binary.write_bytes(b"stub")
            first, second, other = CoreBridge(binary, root / "state"), CoreBridge(binary, root / "state/../state"), CoreBridge(binary, root / "other")
            entered, release = asyncio.Event(), asyncio.Event()
            async def hold(*a): entered.set(); await release.wait(); return []
            first._exchange_call, second._exchange_call, other._exchange_call = hold, AsyncMock(return_value=[]), AsyncMock(return_value=[])
            running = asyncio.create_task(first.scan())
            await asyncio.wait_for(entered.wait(), 5)
            queued = asyncio.create_task(second.list_transactions())
            try:
                await asyncio.sleep(0)
                second._exchange_call.assert_not_awaited()
                await second.call_sync("list_sources", {}); await second._call("update_source", {"source_id": "fixture"})
                self.assertEqual(second._exchange_call.await_count, 2)
                await other.list_transactions(); other._exchange_call.assert_awaited_once()
                queued.cancel()
                with self.assertRaises(asyncio.CancelledError): await queued
                queued = asyncio.create_task(second.list_transactions()); await asyncio.sleep(0)
                release.set()
                await asyncio.wait_for(asyncio.gather(running, queued), 1)
                self.assertEqual(second._exchange_call.await_count, 3)
            finally:
                release.set(); await asyncio.gather(running, queued, return_exceptions=True)
            other._exchange_call = AsyncMock(side_effect=[RuntimeError("installer_busy"), []])
            with self.assertRaisesRegex(RuntimeError, "installer_busy"): await other.scan()
            self.assertEqual(await other.list_transactions(), [])
            other._call = AsyncMock(return_value={"state": "committed"})
            link = {"source_id": "fixture", "candidate_id": "candidate-a", "url": "https://user.example/download"}
            await other.install_patch("instance", operation="overwrite", request_id="manual", manual_download=link)
            other._call.assert_awaited_once_with("install_patch", {"instance_id": "instance", "manual_download": link, "operation": "overwrite", "cleanup_policy": "disabled"}, request_id="manual")
            with self.assertRaisesRegex(ValueError, "invalid_request"):
                await other.install_patch("instance", selection_id=SEL, operation="overwrite", manual_download=link)
            with self.assertRaises(TypeError):
                await other.install_patch("instance", archive="local.zip", operation="overwrite", manual_download=link)


class V5BridgeTests(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        self.bridge = make_bridge(self)

    async def test_control_cancel_cleanup_policy_and_background_task(self):
        peer = Peer()
        task = Task("install", {})
        token = current_task.set(task)
        try:
            with patch("bridge.asyncio.create_subprocess_exec", return_value=peer):
                pending = asyncio.create_task(self.bridge.install_patch("local", selection_id="exe-selection-aaaaaaaaaaaaaaaaaaaaaaaa-1", request_id="same", operation="overwrite"))
                while peer.request is None: await asyncio.sleep(0)
                self.assertEqual((peer.request["request_id"], peer.request["params"]["cleanup_policy"], peer.request["method"]), ("same", "disabled", "install_patch"))
                self.assertNotIn("request_id", peer.request["params"])
                task.request_cancel()
                await asyncio.wait_for(peer.cancelled.wait(), 1)
                self.assertFalse(pending.done())
                count = len(peer.lines)
                await asyncio.sleep(.15)
                self.assertEqual(len(peer.lines), count)
                peer.finish({"state": "rolled_back", "error": "task_cancelled"})
                self.assertEqual((await pending)["state"], "rolled_back")
        finally:
            current_task.reset(token)
        with patch("bridge.asyncio.create_subprocess_exec", new_callable=AsyncMock) as spawn:
            with self.assertRaisesRegex(ValueError, "invalid_cleanup_policy"):
                await self.bridge.install_patch("local", selection_id=SEL, operation="overwrite", cleanup_policy="enabled")
            spawn.assert_not_called()
        peer2 = Peer()
        with patch("bridge.asyncio.create_subprocess_exec", return_value=peer2):
            pending = asyncio.create_task(self.bridge.install_patch("local", selection_id=SEL, cleanup_policy="after_commit", operation="overwrite"))
            while peer2.request is None: await asyncio.sleep(0)
            self.assertEqual(peer2.request["params"]["cleanup_policy"], "after_commit")
            peer2.finish({"state": "committed"})
            await pending
        manager, peer3 = TaskManager(), Peer()
        with patch("bridge.asyncio.create_subprocess_exec", return_value=peer3):
            t = manager.get(manager.start("install", lambda _: self.bridge.install_patch("local", selection_id=SEL, operation="overwrite"))["task_id"])
            while peer3.request is None: await asyncio.sleep(0)
            t.request_cancel()
            await asyncio.wait_for(peer3.cancelled.wait(), 1)
            self.assertFalse(t.worker.done())
            peer3.finish({"state": "needs_recovery", "error": "restore_conflict"})
            await t.worker
        self.assertEqual(t.snapshot()["state"], "failed")
        self.assertTrue(t.snapshot()["result"]["recovery"]["required"])

    async def test_terminal_tail_and_deferred_observation(self):
        for extra in ({"event": "install_progress"}, {"ok": True, "result": {}}):
            with patch("bridge.asyncio.create_subprocess_exec", return_value=FakeProcess(lambda rid, req, e=extra: ([response("install_patch", rid)], e))):
                with self.assertLogs("bridge", level="WARNING") as cap:
                    self.assertEqual((await self.bridge.install_patch("local", SEL, operation="overwrite"))["state"], "committed")
            self.assertIn("core_output_after_terminal:", cap.output[0])
        class TailReader(asyncio.StreamReader):
            def __init__(self, mode): super().__init__(); self.mode, self.producing, self.read_sizes = mode, True, []
            async def read(self, size):
                self.read_sizes.append(size)
                if self.mode == "continuous_tail" and self.producing:
                    await asyncio.sleep(0); return b"x" * size
                return await super().read(size)
        class TailPeer(Peer):
            def __init__(self, mode): super().__init__(); self.stdout, self.mode, self.closed = TailReader(mode), mode, False
            def write(self, data):
                first = self.request is None; super().write(data)
                if first:
                    self.stdout.feed_data(json.dumps(response("install_patch", self.request["request_id"])).encode() + b"\n")
                    if self.mode == "exit_wait": self.stdout.feed_eof()
            def close(self): self.closed = True
            def kill(self): raise AssertionError("valid terminal receipt cannot kill a writer")
            def release(self):
                self.stdout.producing = False
                if not self.stdout.at_eof(): self.stdout.feed_eof()
                self.returncode = 0; self.finished.set()
        for mode, diag in (("never_eof", "timeout"), ("continuous_tail", "byte_limit"), ("exit_wait", "timeout")):
            peer, pending_call = TailPeer(mode), None
            try:
                with patch("bridge.asyncio.create_subprocess_exec", return_value=peer), patch("bridge.TERMINAL_DRAIN_SECONDS", .2), patch("bridge.TERMINAL_DRAIN_BYTES", 1024):
                    with self.assertLogs("bridge", level="WARNING") as cap:
                        pending_call = asyncio.create_task(self.bridge.install_patch("local", SEL, operation="overwrite"))
                        done, _ = await asyncio.wait({pending_call}, timeout=.5)
                        self.assertIn(pending_call, done)
                        self.assertEqual(pending_call.result()["disposition"], "completed")
                    self.assertIn("core_observation_after_terminal_deferred: " + diag, "\n".join(cap.output))
                    self.assertTrue(peer.closed and len(peer.lines) == 1 and not peer.cancelled.is_set() and self.bridge._terminal_observers)
            finally:
                peer.release()
                if pending_call: await asyncio.gather(pending_call, return_exceptions=True)
                await asyncio.gather(*self.bridge._terminal_observers); await asyncio.sleep(0)
            self.assertFalse(self.bridge._terminal_observers)

    async def test_method_guards_errors_root_identity_and_no_timeout(self):
        with patch("bridge.asyncio.create_subprocess_exec", new_callable=AsyncMock) as spawn:
            for m in ("migrate_state", "plan_install", "get_source_state", "fetch_artifact", "refresh_sources", "scan_sources", "discover_game"):
                self.assertNotIn(m, METHODS)
                with self.assertRaisesRegex(ValueError, "unsupported_method"): await self.bridge._call(m, {})
            with self.assertRaisesRegex(ValueError, "host_parameter_forbidden"):
                await self.bridge._call("scan", {"state_dir": "/tmp/attacker"})
            spawn.assert_not_called()
        manager = TaskManager()
        with patch("bridge.asyncio.create_subprocess_exec", return_value=FakeProcess(
                lambda rid, req: ([], {"protocol_version": 5, "request_id": rid, "ok": False, "error": {"code": "analysis_failed", "detail": "bounded diagnostic"}}))):
            t = manager.get(manager.start("install", lambda _: self.bridge.install_patch("local", SEL, operation="overwrite"))["task_id"])
            await t.worker
        self.assertEqual((t.snapshot()["error"], t.snapshot()["error_detail"]), ("analysis_failed", "bounded diagnostic"))
        async def commit_work(task): task.request_cancel(); return outcome()
        t2 = manager.get(manager.start("install", commit_work)["task_id"])
        await t2.worker
        t2.update(state="failed", stage="applying")
        self.assertEqual(t2.snapshot()["state"], "completed")
        with patch("bridge.os.geteuid", return_value=0, create=True):
            with self.assertRaisesRegex(ValueError, "unprivileged_user_required"): CoreBridge(self.bridge.binary)
            with self.assertRaisesRegex(ValueError, "unprivileged_user_required"): CoreBridge(self.bridge.binary, run_uid=0, run_gid=0)
            b = CoreBridge(self.bridge.binary, run_uid=1000, run_gid=1000)
            self.assertEqual(b.process_identity, {"user": 1000, "group": 1000, "extra_groups": []})
        with self.assertRaises(TypeError): CoreBridge(self.bridge.binary, timeout=1)
        self.assertFalse(hasattr(self.bridge, "timeout"))
        peer = Peer()
        with patch("bridge.asyncio.create_subprocess_exec", return_value=peer):
            pending = asyncio.create_task(self.bridge.install_patch("local", selection_id=SEL, operation="overwrite"))
            while peer.request is None: await asyncio.sleep(0)
            self.assertEqual((await asyncio.wait({pending}, timeout=.2))[0], set())
            peer.finish({"state": "committed"})
            self.assertEqual((await pending)["state"], "committed")


class ControlledBridgeAndTaskTests(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        self.bridge = make_bridge(self)

    async def test_controlled_progress_pre_cancel_and_rpc_cancel(self):
        task = Task("install", {}); task.update(archive_bytes=48)
        token = current_task.set(task); self.addCleanup(current_task.reset, token)
        p1 = ControlledProcess(auto_progress=True)
        with patch("bridge.asyncio.create_subprocess_exec", return_value=p1) as spawn:
            res = await self.bridge.install_patch("instance", SEL, operation="overwrite")
        self.assertEqual((spawn.call_args.args[1], res["state"], task.snapshot()["bytes_done"], task.snapshot()["archive_bytes"]), ("serve-task", "committed", 12, 48))
        p2 = ControlledProcess(restoring=True, auto_progress=True)
        task.request_cancel()
        with patch("bridge.asyncio.create_subprocess_exec", return_value=p2):
            call = asyncio.create_task(self.bridge.install_patch("instance", SEL, operation="overwrite"))
            await asyncio.wait_for(p2.cancelled.wait(), 1)
            await asyncio.sleep(.01)
            try:
                self.assertEqual((json.loads(p2.lines[0])["method"], p2.lines[1], task.snapshot()["state"]), ("install_patch", b"cancel\n", "rolling_back"))
            finally:
                p2.finish("rolled_back")
            self.assertEqual((await call)["state"], "rolled_back")
        p3 = ControlledProcess(restoring=True, auto_progress=True)
        task2 = Task("install", {}); token2 = current_task.set(task2); self.addCleanup(current_task.reset, token2)
        with patch("bridge.asyncio.create_subprocess_exec", return_value=p3):
            call = asyncio.create_task(self.bridge.install_patch("instance", SEL, operation="overwrite"))
            while p3.request is None: await asyncio.sleep(0)
            call.cancel()
            await asyncio.wait_for(p3.cancelled.wait(), 1)
            self.assertFalse(call.done())
            p3.finish("rolled_back")
            self.assertEqual((await call)["state"], "rolled_back")

    async def test_task_lifecycle_cancel_rollback_race_and_revision(self):
        changed = Mock()
        mgr = TaskManager(on_install_terminal=changed)
        restoring, finish = asyncio.Event(), asyncio.Event()
        async def work(t):
            while not t.cancel.is_set(): await asyncio.sleep(.002)
            t.stage("rolling_back"); restoring.set(); await finish.wait()
            return {"disposition": "cancelled", "state": "rolled_back", "error": "task_cancelled"}
        t = mgr.get(mgr.start("install", work, owner="remote")["task_id"])
        await asyncio.sleep(.01)
        self.assertEqual(mgr.status(t.value["task_id"])["state"], "running")
        t.request_cancel()
        await asyncio.wait_for(restoring.wait(), 1)
        self.assertTrue(mgr.busy() and t.snapshot()["state"] == "rolling_back")
        with self.assertRaisesRegex(RuntimeError, "installer_busy"): mgr.start("prepare", work)
        finish.set(); await t.worker
        self.assertEqual((t.snapshot()["state"], changed.call_count), ("cancelled", 1))
        for receipt, exp in (({"disposition": "completed", "state": "committed"}, "completed"),
                             ({"disposition": "failed", "state": "needs_recovery", "error": "task_cancelled; conflict"}, "failed")):
            async def race(tk, r=receipt): tk.request_cancel(); return r
            rt = mgr.get(mgr.start("install", race, owner="native")["task_id"])
            await rt.worker
            self.assertEqual((rt.snapshot()["state"], rt.snapshot()["result"], rt.snapshot()["owner"]), (exp, receipt, "native"))
        self.assertEqual(changed.call_count, 3)

    def test_speed_stalls_and_unknown_total(self):
        t = Task("prepare", {}); t.stage("downloading"); now = time.monotonic()
        t.samples.clear(); t.samples.extend([(now - 2, 0), (now, 100)]); t.value["bytes_done"] = 100
        self.assertGreater(t.snapshot()["speed_bps"], 0); self.assertIsNone(t.snapshot()["eta_seconds"])
        with patch("tasks.time.monotonic", return_value=now + 3): self.assertEqual(t.snapshot()["speed_bps"], 0)
        t.stage("connecting"); self.assertEqual(t.snapshot()["speed_bps"], 0)
