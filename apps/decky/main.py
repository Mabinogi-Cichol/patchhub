"""Decky host for the bundled protocol-v5 Rust core."""
from functools import wraps
from pathlib import Path
import asyncio, logging, os, sys, uuid
import decky

sys.path.insert(0, str(Path(__file__).parent / "backend"))
from bridge import CoreBridge, CoreError
from protocol_validation import validate_id, MAX_INSTANCE_ID_BYTES
from plugin_settings import Settings, _no_links
from source_service import SourceService
from state_host import prepare_host_state
from tasks import TaskManager
from app_update import AppUpdate
from remote_server import RemoteServer

SCHEDULER_INTERVAL_SECONDS = 60
_LOG = logging.getLogger(__name__)
_UPDATE_METHODS = {
    'get_app_update_status', 'check_app_update', 'skip_app_update', 'claim_app_update_notice',
    'start_app_update', 'cancel_app_update', 'recover_app_update', 'prepare_app_update', 'restart_app_update_client',
}
_GATE_ALLOWED = _UPDATE_METHODS | {
    'get_capabilities', 'list_tasks', 'source_task_status', 'installation_revision',
    'get_remote_status', 'stop_remote', 'finish_app_update', 'task_status', 'cancel_task', 'cancel_source_task',
}
_READ_CALLS = {
    'scan', 'preview', 'project_instances', 'list_sources', 'list_transactions',
    'get_script_source', 'cache_status', 'game_cache_status', 'backup_status', 'get_settings',
}


async def _core_rpc(coro):
    try:
        return await coro
    except CoreError as error:
        raise RuntimeError(f"{error.code}: {error.detail}" if error.detail else error.code) from error


def _journal_exists():
    return (Path(decky.DECKY_USER_HOME) / '.cache/patchhub-decky-install/journal.json').exists()


class Plugin:
    async def _main(self):
        self._startup_ready = asyncio.Event()
        self._startup_error = None
        try:
            await self._initialize()
        except BaseException as error:
            self._startup_error = error
            raise
        finally:
            self._startup_ready.set()

    async def _initialize(self):
        root, home = Path(decky.DECKY_PLUGIN_DIR), Path(decky.DECKY_USER_HOME)
        state_dir = home / ".local/share/patchhub"
        self.app_update = AppUpdate(root, state_dir)
        self._app_update_gate = _journal_exists()
        self._app_update_checker = asyncio.create_task(self._app_update_loop())
        run_uid = run_gid = None
        if os.geteuid() == 0:
            import pwd
            account = pwd.getpwnam(home.name)
            if account.pw_uid == 0 or Path(account.pw_dir) != home:
                raise ValueError("unprivileged_user_required")
            run_uid, run_gid = account.pw_uid, account.pw_gid
        self.bridge = CoreBridge(root / "bin/patchhub-core", state_dir=state_dir,
                                 run_uid=run_uid, run_gid=run_gid, user_home=home)
        await self.bridge.preflight()
        prepare_host_state(state_dir, home, run_uid, run_gid)
        self.downloads = (home / "Downloads").resolve()
        self._installation_epoch = str(uuid.uuid4())
        self._installation_revision = 0
        self.tasks = TaskManager(state_dir=state_dir / "host-v3", on_install_terminal=self._installation_changed)
        self.settings = Settings(state_dir)
        self.sources = await SourceService(self.bridge, state_dir).initialize()
        self.remote = RemoteServer(self, root / "remote")
        self.remote.recover_uploads()
        self._scan_generation = 0
        self._cache_result = None
        self._scheduler = asyncio.create_task(self._scheduler_loop())
        self._startup_check = asyncio.create_task(self._startup_match_check())

    def _require_idle(self):
        if self.tasks.busy():
            raise RuntimeError("installer_busy")

    def _installation_changed(self):
        self._installation_revision += 1

    async def get_capabilities(self): return await self.bridge.call_sync("get_capabilities", {})
    async def get_remote_status(self): return self.remote.status()
    async def start_remote(self, address): return await self.remote.start(address)
    async def stop_remote(self): return await self.remote.stop()
    async def preview(self, instance_id, selection_id=None): return await self.bridge.preview(instance_id, selection_id)
    async def list_sources(self): return await self.sources.reload_snapshot()
    async def source_settings_revision(self): return self.sources.settings_revision
    async def update_source(self, source_id, force=False): return self.sources.start_update_source(source_id, force)
    async def match_games(self, instances=None, name_hints=None, force_details=False):
        return self.sources.start_match_games(instances, name_hints, force_details)
    async def rematch_game(self, instance_id=None, appid=None, name_hints=None):
        return self.sources.start_rematch_game(instance_id, appid, name_hints)
    async def source_task_status(self, task_id=None): return self.sources.task_status(task_id)
    async def cancel_source_task(self, task_id): return self.sources.cancel_task(task_id)
    async def check_app_update(self): return await self.app_update.check(manual=True)
    async def claim_app_update_notice(self): return self.app_update.claim_notice()
    async def skip_app_update(self, tag): return self.app_update.skip(tag)
    async def cancel_app_update(self): return self.app_update.cancel()
    async def recover_app_update(self): return self.app_update.start(recover=True)
    async def restart_app_update_client(self, client_context=None):
        return self.app_update.start(restart_only=True, client_context=client_context)
    async def get_settings(self): return {**self.settings.snapshot(), "cache": getattr(self, "_cache_result", None)}
    async def set_auto_cleanup(self, enabled):
        self.settings.set_auto_cleanup(enabled)
        return await self.get_settings()

    async def set_locale(self, locale):
        self.settings.set_locale(locale)
        return await self.get_settings()
    async def cache_status(self): return await self.bridge.cache_status()
    async def game_cache_status(self): return await self.bridge.game_cache_status()
    async def backup_status(self): return await self.bridge.backup_status()
    async def list_transactions(self): return await self.bridge.list_transactions()
    async def installation_revision(self): return {"epoch": self._installation_epoch, "revision": self._installation_revision}
    async def task_status(self, task_id): return self.tasks.status(task_id)
    async def list_tasks(self): return [task.snapshot() for task in self.tasks.tasks.values()]

    async def _read_report(self):
        report = await self.bridge.scan()
        self.sources.observe_revision(report.get("settings_revision"))
        self._scan_generation = getattr(self, "_scan_generation", 0) + 1
        report["generation"] = self._scan_generation
        return report

    def _start_pending_match(self, report):
        if getattr(self, '_app_update_gate', False):
            return None
        revision = report.get("settings_revision")
        if revision is not None and revision != self.sources.settings_revision:
            return None
        instances = report["pending_match_instances"]
        return self.sources.start_match_games(instances, force_details=False) if instances else None

    async def _startup_match_check(self):
        if getattr(self, '_app_update_gate', False):
            return
        try:
            self._start_pending_match(await self._read_report())
        except asyncio.CancelledError:
            raise
        except Exception as error:
            _LOG.warning("startup_match_check_failed: %s", type(error).__name__)

    async def scan(self):
        report = await self._read_report()
        self._start_pending_match(report)
        return report

    async def project_instances(self, instance_ids):
        if not isinstance(instance_ids, list):
            raise ValueError("invalid_request")
        for instance_id in instance_ids:
            validate_id(instance_id, MAX_INSTANCE_ID_BYTES)
        result = await self.bridge.call_sync("project_instances", {"instance_ids": list(instance_ids)})
        if type(result.get("settings_revision")) is int:
            self.sources.observe_revision(result["settings_revision"])
        return result

    async def set_source_enabled(self, source_id, enabled, *, refresh=True):
        self._require_idle()
        if type(enabled) is not bool:
            raise ValueError("invalid_request")
        return await self.sources.set_enabled(source_id, enabled, refresh=refresh)

    async def set_source_name(self, source_id, name, *, refresh=True):
        self._require_idle()
        return await self.sources.set_name(source_id, name, refresh=refresh)

    async def remove_source(self, source_id, *, refresh=True):
        self._require_idle()
        if not isinstance(source_id, str):
            raise ValueError("invalid_request")
        return await _core_rpc(self.sources.remove_source(source_id, refresh=refresh))

    async def get_script_source(self, source_id):
        return await _core_rpc(self.sources.get_script_source(source_id))

    async def get_script_source_prompt(self):
        return await _core_rpc(self.sources.get_script_source_prompt())

    async def import_script_source(self, code, source_id=None, api_version=1):
        self._require_idle()
        if not isinstance(code, str) or (source_id is not None and not isinstance(source_id, str)) or type(api_version) is not int:
            raise ValueError("invalid_request")
        return await _core_rpc(self.sources.import_script_source(code, source_id, api_version))

    async def set_game_source(self, appid, source_id, subscribed):
        self._require_idle()
        if type(subscribed) is not bool:
            raise ValueError("invalid_request")
        await self.sources.set_game_source(appid, source_id, subscribed)
        return {"appid": appid}

    async def set_source_update_interval(self, source_id, interval_hours):
        self._require_idle()
        return await self.sources.set_update_interval(source_id, interval_hours)

    async def _scheduler_loop(self):
        while True:
            try:
                await self._check_due_sources()
            except asyncio.CancelledError:
                raise
            except Exception as error:
                _LOG.warning("source_schedule_check_failed: %s", type(error).__name__)
            await asyncio.sleep(SCHEDULER_INTERVAL_SECONDS)

    async def _check_due_sources(self):
        if getattr(self, '_app_update_gate', False):
            return []
        snapshot = await self.sources.reload_snapshot()
        if getattr(self, '_app_update_gate', False) or snapshot["settings_revision"] != self.sources.settings_revision:
            return []
        started = []
        for item in snapshot["automatic_updates"]["periodic"]:
            source_id = item["source_id"]
            if not self.sources.has_active_source_task(source_id):
                self.sources.start_update_source(source_id, item["force"])
                started.append(source_id)
        return started

    async def _app_update_loop(self):
        while True:
            try:
                await self.get_app_update_status()
                await self.app_update.check()
            except Exception as error:
                _LOG.warning('app_update_check_failed: %s', error)
            await asyncio.sleep(3600)

    async def get_app_update_status(self):
        status = self.app_update.snapshot()
        execution = status.get('execution') or {}
        if execution.get('state') in ('completed', 'failed') and not _journal_exists():
            drain = getattr(self, '_app_update_drain', None)
            if drain is not None:
                outcome = (await asyncio.gather(drain, return_exceptions=True))[0]
                if isinstance(outcome, BaseException):
                    status = {**status, 'execution': {**execution, 'state': 'failed',
                        'error': f"{execution.get('error', '')}；取消收尾失败：{outcome}"}}
            self._resume_app_work()
        return status

    def _resume_app_work(self):
        self._app_update_gate = False
        scheduler = getattr(self, '_scheduler', None)
        if scheduler is not None and scheduler.done():
            self._scheduler = asyncio.create_task(self._scheduler_loop())

    def _begin_app_update(self):
        self._app_update_gate = True
        receiving = self.remote.abort_receive() if hasattr(self, 'remote') else None
        calls = dict(getattr(self, '_business_calls', {}))
        if receiving is not None:
            calls[receiving] = 'remote_receive'
        background = [t for name in ('_startup_check', '_scheduler') if (t := getattr(self, name, None)) is not None]
        for task, method in calls.items():
            if method in _READ_CALLS:
                task.cancel()
        for task in background:
            task.cancel()
        _LOG.info('app_update_cancel_started rpc=%s', list(calls.values()))
        self._app_update_drain = asyncio.create_task(self._drain_app_work(calls, background))

    async def _drain_app_work(self, calls, background):
        patch_tasks = [t for t in self.tasks.tasks.values() if t.snapshot()['state'] not in ('completed', 'failed', 'cancelled')]
        results = await asyncio.gather(self.tasks.shutdown(), self.sources.cancel_pending(),
                                       *calls, *background, return_exceptions=True)
        for result in results:
            if isinstance(result, BaseException) and not isinstance(result, asyncio.CancelledError) and str(result) != 'app_update_cancelled':
                raise RuntimeError(f'更新前取消收尾失败：{result}') from result
        for task in patch_tasks:
            value = task.snapshot()
            if value['state'] not in ('completed', 'cancelled') or ((value.get('result') or {}).get('recovery') or {}).get('required'):
                raise RuntimeError(f"补丁任务取消收尾失败：{value.get('error_detail') or value.get('error')}")
        if any(item['state'] == 'needs_recovery' for item in await self.bridge.recover()):
            raise RuntimeError('业务事务恢复尚未完成，不能替换插件')
        _LOG.info('app_update_cancel_completed')

    async def prepare_app_update(self):
        if not getattr(self, '_app_update_gate', False):
            self._begin_app_update()
        await asyncio.shield(self._app_update_drain)
        return {'ready': True}

    async def finish_app_update(self):
        if _journal_exists():
            raise RuntimeError('更新事务尚未完成')
        await self.bridge.recover()
        self._resume_app_work()
        return {'ready': True}

    async def start_app_update(self, tag, client_context=None):
        result = self.app_update.start(tag, client_context=client_context)
        self._begin_app_update()
        return result

    async def cleanup_game_cache(self):
        self._require_idle()
        tasks = getattr(getattr(self, "sources", None), "tasks", None) or {}
        if any(t.snapshot().get("state") in ("queued", "running") for t in tasks.values()):
            raise RuntimeError("source_task_running")
        return await self.bridge.cleanup_game_cache()

    async def cleanup_backups(self):
        self._require_idle()
        return await self.bridge.cleanup_backups()

    async def clear_cache(self):
        self._require_idle()
        self._cache_result = await self.bridge.cleanup_cache()
        return self._cache_result

    async def recover(self):
        self._require_idle()
        try:
            return await self.bridge.recover()
        finally:
            self._installation_changed()

    async def discard_plan(self, plan_id):
        self._require_idle()
        return await self.bridge.discard_plan(plan_id)

    async def start_patch_install_task(self, instance_id, selection_id=None, operation=None,
                                       request_id=None, manual_download=None):
        self.bridge.selection(instance_id, selection_id, manual_download)
        manual_download = dict(manual_download) if manual_download is not None else None
        if operation not in ("install", "reinstall", "overwrite"):
            raise ValueError("invalid_operation")
        request_id = str(uuid.uuid4()) if request_id is None else validate_id(request_id, 128, "invalid_request_id")
        cleanup_policy = "after_commit" if self.settings.auto_cleanup else "disabled"

        async def work(task):
            task.check()
            kw = {"manual_download": manual_download} if manual_download is not None else {}
            result = await self.bridge.install_patch(instance_id, selection_id, operation, request_id, cleanup_policy, **kw)
            if isinstance(result.get("cleanup"), dict):
                self._cache_result = result["cleanup"]
            return result

        return self.tasks.start("install", work, instance_id=instance_id, selection_id=selection_id,
                                operation=operation, request_id=request_id, manual_download=manual_download, owner="native")

    def _start_remote_install(self, instance_id, upload_id, archive_format, path):
        if getattr(self, '_app_update_gate', False):
            raise RuntimeError('plugin_update_in_progress')
        if getattr(self, '_closing', False):
            raise RuntimeError('app_closing')
        request_id = str(uuid.uuid4())

        async def work(task):
            return await self.bridge.install_patch(instance_id, operation="overwrite", request_id=request_id,
                                                   local_archive={"upload_id": upload_id, "format": archive_format})

        receipt = self.tasks.start("install", work, instance_id=instance_id, operation="overwrite",
                                   request_id=request_id, owner="remote")
        self.tasks.get(receipt["task_id"]).worker.add_done_callback(lambda _: path.unlink(missing_ok=True))
        return receipt

    async def start_install(self, instance_id, selection_id=None, operation=None, request_id=None, manual_download=None):
        return await self.start_patch_install_task(instance_id, selection_id, operation, request_id, manual_download)

    async def cancel_task(self, task_id):
        task = self.tasks.get(task_id)
        task.request_cancel()
        return task.snapshot()

    async def _unload(self):
        self._closing = True
        if hasattr(self, "remote"):
            await self.remote.stop()
        if (drain := getattr(self, '_app_update_drain', None)) is not None:
            await asyncio.gather(drain, return_exceptions=True)
        for name in ("_startup_check", "_scheduler", "_app_update_checker"):
            if (bg := getattr(self, name, None)) is not None:
                bg.cancel()
                await asyncio.gather(bg, return_exceptions=True)
        for attr, method in (("sources", "close"), ("tasks", "shutdown")):
            if hasattr(self, attr):
                await getattr(getattr(self, attr), method)()


def _await_startup(method):
    @wraps(method)
    async def ready(self, *args, **kwargs):
        if (event := getattr(self, "_startup_ready", None)) is not None:
            await event.wait()
            if self._startup_error is not None and method.__name__ not in _UPDATE_METHODS:
                raise RuntimeError("plugin_startup_failed") from self._startup_error
        if getattr(self, '_app_update_gate', False) and method.__name__ not in _GATE_ALLOWED:
            raise RuntimeError('plugin_update_in_progress')
        calls = self.__dict__.setdefault('_business_calls', {})
        task = asyncio.current_task()
        previous = calls.get(task)
        tracked = method.__name__ not in _GATE_ALLOWED
        if tracked:
            calls[task] = method.__name__
        try:
            return await method(self, *args, **kwargs)
        except asyncio.CancelledError:
            if getattr(self, '_app_update_gate', False):
                raise RuntimeError('app_update_cancelled') from None
            raise
        finally:
            if tracked:
                calls.pop(task, None) if previous is None else calls.__setitem__(task, previous)
    return ready


for _name, _method in list(vars(Plugin).items()):
    if not _name.startswith("_") and asyncio.iscoroutinefunction(_method):
        setattr(Plugin, _name, _await_startup(_method))
