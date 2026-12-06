"""Relay Core source state and track cancellable source tasks for polling."""
import asyncio
import copy
import logging
import re
import time
import uuid
from pathlib import Path
from threading import Event
from source_browser import SourceBrowserSession

from protocol_validation import (MAX_INSTANCE_ID_BYTES, JS_MAX_INTEGER,
                                 validate_capabilities, validate_id)

TERMINAL = frozenset({"completed", "cancelled", "failed"})
CANCELLED_CODES = frozenset({"cancelled", "task_cancelled"})
NAME_HINT_LIMIT = 256
# Finished task snapshots are retained for UI polling and may carry full
# candidate lists; keep that history bounded over long-running plugin sessions.
RETAINED_FINISHED_TASKS = 64


def _name_hints(value):
    if value is None:
        return []
    if (not isinstance(value, list) or len(value) > 3
            or any(not isinstance(name, str) or not name.strip() or len(name) > NAME_HINT_LIMIT
                   for name in value)):
        raise ValueError("invalid_discovery_query")
    return list(value)


class SourceService:
    def __init__(self, bridge, state_dir):
        self.bridge = bridge
        self._state_root = Path(state_dir).absolute()
        self.state_dir = self._state_root / "sources"
        self.settings_revision = 0
        self._tasks = {}
        self._closed = False
        self._write_lock = asyncio.Lock()

    # -- lifecycle ---------------------------------------------------------
    async def initialize(self):
        caps = await self.bridge.call_sync("get_capabilities", {})
        validate_capabilities(caps)
        await self.reload_snapshot()
        return self

    async def close(self):
        await self.shutdown()

    async def shutdown(self):
        self._closed = True
        tasks = list(self._tasks.values())
        for task in tasks:
            if task["state"] not in TERMINAL:
                task["state"] = "cancelling"
                task["cancel"].set()
        await asyncio.gather(*(task["worker"] for task in tasks if task["worker"] is not None),
                             return_exceptions=True)

    async def cancel_pending(self):
        """Cancel current work without closing the reusable source service."""
        tasks = [task for task in self._tasks.values() if task['state'] not in TERMINAL]
        for task in tasks:
            self.cancel_task(task['task_id'])
        await asyncio.gather(*(task['worker'] for task in tasks if task['worker'] is not None))
        for task in tasks:
            if task['state'] == 'failed' or (task['state'] == 'cancelled' and task.get('error') not in CANCELLED_CODES):
                raise RuntimeError(f"来源任务取消收尾失败：{task.get('error_detail') or task.get('error')}")

    def observe_revision(self, revision):
        if type(revision) is int:
            self.settings_revision = max(self.settings_revision, revision)

    async def reload_snapshot(self):
        snapshot = await self.bridge.call_sync("list_sources", {})
        if not isinstance(snapshot, dict) or type(snapshot.get("settings_revision")) is not int or not isinstance(snapshot.get("sources"), list):
            raise ValueError("invalid_source_summaries")
        self.observe_revision(snapshot["settings_revision"])
        return snapshot

    # -- local writes (one-shot serve) ------------------------------------
    async def _call_sync(self, method, params, *, refresh=False):
        async with self._write_lock:
            result = await self.bridge.call_sync(method, params)
            self.observe_revision(result["settings_revision"])
            if refresh:
                return (await self.reload_snapshot())["sources"]
            return result

    async def set_enabled(self, source_id, enabled, *, refresh=True):
        return await self._call_sync("set_source_enabled",
                                     {"source_id": source_id, "enabled": bool(enabled)}, refresh=refresh)

    async def set_name(self, source_id, name, *, refresh=True):
        return await self._call_sync("set_source_name", {"source_id": source_id, "name": name}, refresh=refresh)

    async def remove_source(self, source_id, *, refresh=True):
        validate_id(source_id)
        return await self._call_sync("remove_source", {"source_id": source_id}, refresh=refresh)

    async def get_script_source(self, source_id):
        return await self.bridge.call_sync("get_script_source", {"source_id": source_id})

    async def get_script_source_prompt(self):
        return await self.bridge.call_sync("get_script_source_prompt", {})

    async def import_script_source(self, code, source_id=None, api_version=1):
        params = {"code": code, "api_version": api_version}
        if source_id is not None:
            params["source_id"] = source_id
        async with self._write_lock:
            result = await self.bridge.call_sync("import_script_source", params)
            self.observe_revision(result["settings_revision"])
            return result

    async def set_game_source(self, appid, source_id, subscribed):
        return await self._call_sync("set_game_source",
                                     {"appid": appid, "source_id": source_id,
                                      "subscribed": bool(subscribed)})

    async def set_update_interval(self, source_id, interval_hours):
        validate_id(source_id)
        if type(interval_hours) is not int or not 0 <= interval_hours <= JS_MAX_INTEGER:
            raise ValueError("invalid_interval")
        return await self._call_sync("set_source_update_interval",
                                     {"source_id": source_id, "interval_hours": interval_hours})

    # -- source task registry ---------------------------------------------
    def _snapshot(self, task):
        return {
            "task_id": task["task_id"], "kind": task["kind"], "key": task["key"],
            "state": task["state"], "instances": list(task["instances"]), "appid": task["appid"],
            "progress": copy.deepcopy(task["progress"]), "match_updates": copy.deepcopy(task["match_updates"]),
            "result": copy.deepcopy(task["result"]), "error": task["error"],
            "error_detail": task["error_detail"], "started_at": task["started_at"],
        }

    def _active(self, kind, key):
        for task in self._tasks.values():
            if task["kind"] == kind and task["key"] == key and task["state"] not in TERMINAL:
                return task
        return None

    def _prune(self):
        while len(self._tasks) > RETAINED_FINISHED_TASKS:
            oldest = next(iter(self._tasks.values()))
            if oldest["state"] not in TERMINAL:
                return
            del self._tasks[oldest["task_id"]]

    def _start(self, kind, key, method, params, instances, appid):
        existing = self._active(kind, key)
        if existing is not None:
            return self._snapshot(existing)
        if self._closed:
            raise RuntimeError("source_service_closed")
        task = {"task_id": str(uuid.uuid4()), "kind": kind, "key": key, "state": "running",
                "instances": list(instances), "appid": appid, "progress": None, "match_updates": [],
                "result": None, "error": None, "error_detail": None,
                "cancel": Event(), "started_at": int(time.time()), "worker": None}
        self._tasks[task["task_id"]] = task
        self._prune()
        task["worker"] = asyncio.create_task(self._run(task, method, params))
        return self._snapshot(task)

    def start_update_source(self, source_id, force=False):
        validate_id(source_id)
        if type(force) is not bool:
            raise ValueError("invalid_request")
        return self._start("update_source", source_id, "update_source",
                           {"source_id": source_id, "force": force}, [], None)

    def start_match_games(self, instances=None, name_hints=None,
                          force_details=False):
        selected = [] if instances is None else instances
        if not isinstance(selected, list):
            raise ValueError("invalid_request")
        for instance in selected:
            validate_id(instance, MAX_INSTANCE_ID_BYTES)
        hints = _name_hints(name_hints)
        if type(force_details) is not bool:
            raise ValueError("invalid_request")
        params = {}
        if selected:
            params["instances"] = list(selected)
        if hints:
            params["name_hints"] = hints
        if force_details:
            params["force_details"] = True
        return self._start("match_games", "match", "match_games", params, selected, None)

    def start_rematch_game(self, instance_id=None, appid=None, name_hints=None):
        if (instance_id is None) == (appid is None):
            raise ValueError("instance_required")
        if instance_id is not None:
            validate_id(instance_id, MAX_INSTANCE_ID_BYTES)
        if appid is not None and (type(appid) is not int or not 0 <= appid <= 0xFFFFFFFF):
            raise ValueError("invalid_request")
        hints = _name_hints(name_hints)
        params = {"instance_id": instance_id} if instance_id is not None else {"appid": appid}
        if hints:
            params["name_hints"] = hints
        key = instance_id if instance_id is not None else f"appid:{appid}"
        return self._start("rematch_game", key, "rematch_game", params,
                           [instance_id] if instance_id is not None else [], appid)

    def task_status(self, task_id=None):
        if task_id is None:
            return [self._snapshot(task) for task in self._tasks.values()]
        task = self._tasks.get(task_id)
        if task is None:
            raise ValueError("task_not_found")
        return self._snapshot(task)

    def cancel_task(self, task_id):
        task = self._tasks.get(task_id)
        if task is None:
            raise ValueError("task_not_found")
        if task["state"] not in TERMINAL:
            task["state"] = "cancelling"
            task["cancel"].set()
        return self._snapshot(task)

    def has_active_source_task(self, source_id):
        return any(task["kind"] == "update_source" and task["key"] == source_id
                   and task["state"] not in TERMINAL for task in self._tasks.values())

    # -- task execution ----------------------------------------------------
    def _on_event(self, task, event):
        if not isinstance(event, dict):
            return
        revision = event.get("settings_revision")
        self.observe_revision(revision)
        kind = event.get("event")
        if kind in ("source_progress", "match_progress"):
            task["progress"] = {
                "phase": event.get("phase"),
                "completed": event.get("completed"),
                "total": event.get("total"),
                "running": bool(event.get("running", True)),
                "source_id": event.get("source_id"),
                "settings_revision": revision,
            }
        elif kind == "match_update":
            task["match_updates"].append(event)

    async def _run(self, task, method, params):
        browser = SourceBrowserSession(task["cancel"]) if method in ("update_source", "match_games", "rematch_game") else None
        browser_options = {"browser_request": browser.request} if browser else {}
        try:
            result = await self.bridge._call(method, params,
                                             on_event=lambda event: self._on_event(task, event),
                                             cancel=task["cancel"], **browser_options)
            if not isinstance(result, dict):
                raise ValueError("invalid_core_response")
            self.observe_revision(result.get("settings_revision"))
            task["result"] = result
            task["state"] = "completed"
        except asyncio.CancelledError:
            task["state"] = "cancelled"
            task["error"] = "cancelled"
            raise
        except Exception as error:
            raw = getattr(error, "code", None) or str(error)
            code = raw if re.fullmatch(r"[a-z0-9_]{1,128}", raw) else "host_transport_failed"
            detail = getattr(error, "detail", None) or (str(error) if code != raw else None)
            task["state"] = "cancelled" if task["cancel"].is_set() or code in CANCELLED_CODES else "failed"
            task["error"] = code
            task["error_detail"] = detail
        finally:
            if browser is not None:
                try:
                    await browser.close()
                except Exception:
                    logging.getLogger(__name__).exception("source_browser_close_failed")
