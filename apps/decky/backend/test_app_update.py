import asyncio, json, tempfile, unittest
from pathlib import Path
from unittest.mock import Mock, AsyncMock, patch
from app_update import AppUpdate, debug_source
from bridge import CoreBridge, CoreError
from source_service import SourceService
from tasks import TaskManager
from protocol_test_support import load_plugin_module, ControlledPeer

available = lambda current='0.3.0': {'current': current, 'tag': 'v0.4.0', 'state': 'available'}


def _make_service(root, version='0.3.0', **kw):
    root.mkdir(parents=True, exist_ok=True)
    (root / 'package.json').write_text(json.dumps({'version': version}))
    (root / 'backend').mkdir(exist_ok=True)
    (root / 'backend/install-decky.py').write_text('# fixture')
    svc = AppUpdate(root, root, **kw)
    svc.worker_dir = root / 'worker'
    svc.worker_dir.mkdir(exist_ok=True)
    return svc


class AppUpdateTests(unittest.IsolatedAsyncioTestCase):
    async def test_restart_retry_recovery_and_worker_completion_race(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            svc = _make_service(root, '0.5.3')
            (svc.worker_dir / 'result.json').write_text(json.dumps({'state': 'completed', 'version': 'v0.5.3', 'restart': 'failed'}))
            with patch('app_update.shutil.which', return_value='python3'), patch('app_update.subprocess.Popen', return_value=Mock(pid=123)):
                svc.start(restart_only=True, client_context=123)
            req = json.loads((svc.worker_dir / 'request.json').read_text())
            self.assertEqual((req['restart_only'], req['installed_version'], req['client_context'], req['candidate']['tag']), (True, 'v0.5.3', 123, 'v0.5.3'))
            svc.snapshot = Mock(return_value={'execution': {'state': 'applying', 'stage': 'restarting'}})
            with self.assertRaises(RuntimeError): svc.start(restart_only=True)
            svc2 = _make_service(root / 'r2')
            svc2.snapshot = lambda: {'execution': json.loads((svc2.worker_dir / 'result.json').read_text())} if (svc2.worker_dir / 'result.json').exists() else {}
            with patch('app_update.shutil.which', return_value='python3'), patch('app_update.subprocess.Popen', return_value=Mock(pid=123)):
                self.assertEqual(svc2.start(recover=True)['execution'], {'state': 'applying', 'stage': 'recovering'})
            with self.assertRaisesRegex(RuntimeError, '正在替换或恢复'): svc2.cancel()
            svc3 = _make_service(root / 'r3')
            res_file = svc3.worker_dir / 'result.json'
            res_file.write_text('{"state":"applying"}')
            (svc3.worker_dir / 'worker.json').write_text('{"pid":123}')
            orig_exists = Path.exists
            def finish(_): res_file.write_text('{"state":"completed","version":"v0.4.0"}'); return b''
            with patch.object(Path, 'exists', lambda p: True if p == Path('/proc/123/cmdline') else orig_exists(p)), patch.object(Path, 'read_bytes', finish):
                self.assertEqual(svc3.snapshot()['execution']['state'], 'completed')

    async def test_cache_skip_coalesce_upgrade_and_debug_source(self):
        with tempfile.TemporaryDirectory() as tmp:
            root, calls = Path(tmp), []
            fetch = lambda: (calls.append(1) or available())
            svc = _make_service(root, query=fetch, clock=lambda: 100000)
            self.assertEqual((await svc.check())['state'], 'available')
            self.assertEqual(svc.claim_notice()['tag'], 'v0.4.0')
            self.assertIsNone(svc.claim_notice())
            self.assertTrue(svc.skip('v0.4.0')['skipped'])
            await svc.check(); self.assertEqual(len(calls), 1)
            await asyncio.gather(svc.check(manual=True), svc.check(manual=True)); self.assertEqual(len(calls), 2)
            svc.query = lambda: {'state': 'failed', 'current': '0.3.0', 'retry_at': 200000, 'error': 'rate limited'}
            self.assertEqual((await svc.check(manual=True))['state'], 'failed')
            svc.query = fetch; await svc.check(manual=True); self.assertEqual(len(calls), 2)
            r2 = root / 'up'; (r2 / 'host-v3').mkdir(parents=True)
            (r2 / 'host-v3/app-update.json').write_text(json.dumps({'last_attempt_at': 100000, 'candidate': available()}))
            svc2 = _make_service(r2, '0.4.0', query=lambda: {'current': '0.4.0', 'tag': 'v0.4.0', 'state': 'up_to_date'}, clock=lambda: 100001)
            self.assertEqual((await svc2.check())['state'], 'up_to_date')
            r3 = root / 'dbg'; (r3 / 'host-v3').mkdir(parents=True)
            prod = r3 / 'host-v3/app-update.json'; prod.write_text('{"last_notified_tag":"v0.4.0","retry_at":99999999999}')
            self.assertIsNone(debug_source(r3))
            for bad in ('http://example.com:80/s', 'http://127.0.0.1:80', 'https://127.0.0.1:80/s', 'http://u@127.0.0.1:80/s', 'http://127.0.0.1:80/s?x=1'):
                (r3 / 'debug-update-source.json').write_text(json.dumps({'base_url': bad}))
                with self.assertRaises(ValueError): debug_source(r3)
            src = 'http://127.0.0.1:43210/session'
            (r3 / 'debug-update-source.json').write_text(json.dumps({'base_url': src}))
            (r3 / 'package.json').write_text('{"version":"0.3.0"}')
            svc3 = AppUpdate(r3, r3)
            with patch('app_update.subprocess.run', return_value=Mock(returncode=0, stdout=json.dumps(available()))) as run:
                self.assertEqual((await svc3.check(manual=True))['state'], 'available')
            self.assertEqual(run.call_args.args[0][-1], src)
            self.assertEqual(svc3.worker_dir.name, 'patchhub-app-update-debug')
            self.assertEqual(prod.read_text(), '{"last_notified_tag":"v0.4.0","retry_at":99999999999}')

    async def test_maintenance_gate_drain_and_blockers(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp); binary = root / 'binary'; binary.touch()
            plugin = load_plugin_module().Plugin()
            plugin.bridge = CoreBridge(binary); plugin.bridge._preflight_done = True; plugin.bridge.recover = AsyncMock(return_value=[])
            plugin.tasks, plugin.sources = TaskManager(), SourceService(plugin.bridge, root)
            plugin.app_update = Mock(start=Mock(return_value={'execution': {'state': 'preparing', 'percent': 0}}), check=AsyncMock(return_value={'state': 'available'}))
            proc = ControlledPeer(restoring=True, auto_progress=True)
            with patch('bridge.asyncio.create_subprocess_exec', return_value=proc):
                rec = plugin.tasks.start('install', lambda _: plugin.bridge.install_patch('instance', 'zip-selection-0123456789abcdef01234567-42', operation='overwrite'))
                while proc.request is None: await asyncio.sleep(0)
                self.assertEqual((await plugin.start_app_update('v0.5.4'))['execution']['state'], 'preparing')
                await asyncio.wait_for(proc.cancelled.wait(), 1)
                prep = asyncio.create_task(plugin.prepare_app_update()); await asyncio.sleep(0)
                self.assertFalse(prep.done())
                self.assertEqual(plugin.tasks.status(rec['task_id'])['state'], 'rolling_back')
                with self.assertRaisesRegex(RuntimeError, 'plugin_update_in_progress'): await plugin.update_source('patchmoe')
                proc.finish('rolled_back')
                self.assertTrue((await prep)['ready'])
                self.assertEqual(plugin.tasks.status(rec['task_id'])['state'], 'cancelled')
            started = asyncio.Event()
            plugin._app_update_gate = False
            async def slow_scan(): started.set(); await asyncio.Event().wait()
            plugin.bridge.scan = slow_scan
            sc = asyncio.create_task(plugin.scan()); await asyncio.wait_for(started.wait(), 5)
            await plugin.start_app_update('v0.5.4')
            self.assertTrue((await plugin.prepare_app_update())['ready'])
            with self.assertRaisesRegex(RuntimeError, 'app_update_cancelled'): await sc
            self.assertIsNone(plugin._start_pending_match({'installs': []}))
            plugin._app_update_gate = False; started.clear()
            async def fail_src(m, params, on_event=None, cancel=None, **kw):
                started.set()
                while not cancel.is_set(): await asyncio.sleep(0)
                raise CoreError('source_disk_failed', 'write failed')
            plugin.bridge._call = fail_src
            plugin.sources.start_update_source('patchmoe'); await asyncio.wait_for(started.wait(), 5)
            await plugin.start_app_update('v0.5.4')
            with self.assertRaisesRegex(RuntimeError, '取消收尾失败'): await plugin.prepare_app_update()
            plugin._app_update_gate = False; plugin.bridge.recover.return_value = [{'state': 'needs_recovery'}]
            await plugin.start_app_update('v0.5.4')
            with self.assertRaisesRegex(RuntimeError, '恢复尚未完成'): await plugin.prepare_app_update()
