"""Source snapshots, local source settings writes and cancellable source tasks.

All network work belongs to the Rust core. This adapter only forwards v5 source
methods, keeps a display snapshot of `SourceSummary`, and tracks one background
task per source/match key so the frontend can poll progress without a scan.
"""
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
        self._summaries = []
        self._read_sequence = 0
        self._summaries_sequence = 0
        self._summaries_revision = 0
        self._tasks = {}
        self._closed = False
        self._write_lock = asyncio.Lock()

    # -- lifecycle ---------------------------------------------------------
    async def initialize(self):
        caps = await self.bridge.call_sync("get_capabilities", {})
        validate_capabilities(caps)
        self._apply_snapshot(await self.bridge.call_sync("list_sources", {}))
        return self

    def next_read_sequence(self):
        self._read_sequence += 1
        return self._read_sequence

    def prime(self, scan_report, sequence=None):
        """Refresh the display snapshot from one Rust `scan` result (no network)."""
        if not isinstance(scan_report, dict):
            raise ValueError("invalid_scan_report")
        if scan_report.get("sources") is not None and not isinstance(scan_report["sources"], list):
            raise ValueError("invalid_source_summaries")
        revision = scan_report.get("settings_revision")
        if type(revision) is int and scan_report.get("sources") is not None:
            self._apply_snapshot({"settings_revision": revision, "sources": scan_report["sources"]}, sequence)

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

    # -- snapshot bookkeeping ---------------------------------------------
    def _apply_summaries(self, summaries):
        if not isinstance(summaries, list):
            raise ValueError("invalid_source_summaries")
        self._summaries = [dict(item) for item in summaries]

    def observe_revision(self, revision):
        if type(revision) is int:
            self.settings_revision = max(self.settings_revision, revision)

    def _apply_snapshot(self, snapshot, sequence=None):
        if not isinstance(snapshot, dict) or type(snapshot.get("settings_revision")) is not int or not isinstance(snapshot.get("sources"), list):
            raise ValueError("invalid_source_summaries")
        revision = snapshot["settings_revision"]
        if sequence is None:
            sequence = self.next_read_sequence()
        if revision >= self.settings_revision and sequence >= self._summaries_sequence:
            current = {item["id"]: item for item in self._summaries} if revision == self._summaries_revision else {}
            summaries = [current[item["id"]] if item["id"] in current and item.get("revision", 0) < current[item["id"]].get("revision", 0) else item for item in snapshot["sources"]]
            self._apply_summaries(summaries)
            self._summaries_sequence = sequence
            self._summaries_revision = revision
        self.observe_revision(revision)

    def _apply_source_status(self, source_id, status, revision=None, complete=None):
        if not isinstance(status, dict):
            return
        for summary in self._summaries:
            if summary.get("id") != source_id:
                continue
            if type(revision) is int and revision < summary.get("revision", 0):
                return
            if "code" in status:
                summary["status"] = status["code"]
            for field in ("checked_at", "cached_at", "entry_count"):
                if field in status:
                    summary[field] = status[field]
            if type(revision) is int:
                summary["revision"] = revision
            if type(complete) is bool:
                summary["complete"] = complete
            return

    def list_sources(self):
        return [copy.deepcopy(item) for item in self._summaries]

    async def reload_sources(self):
        await self.reload_snapshot()
        return self.list_sources()

    async def reload_snapshot(self):
        sequence = self.next_read_sequence()
        snapshot = await self.bridge.call_sync("list_sources", {})
        self._apply_snapshot(snapshot, sequence)
        return snapshot

    # -- local writes (one-shot serve) ------------------------------------
    async def _call_sync(self, method, params, *, refresh=True):
        async with self._write_lock:
            result = await self.bridge.call_sync(method, params)
            self.observe_revision(result["settings_revision"])
            if refresh:
                await self.reload_sources()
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

    async def set_update_interval(self, source_id, interval_hours, *, refresh=True):
        validate_id(source_id)
        if type(interval_hours) is not int or not 0 <= interval_hours <= JS_MAX_INTEGER:
            raise ValueError("invalid_interval")
        return await self._call_sync("set_source_update_interval",
                                     {"source_id": source_id, "interval_hours": interval_hours}, refresh=refresh)

    # -- source task registry ---------------------------------------------
    def _snapshot(self, task):
        return {
            "task_id": task["task_id"], "kind": task["kind"], "key": task["key"],
            "state": task["state"], "instances": list(task["instances"]), "appid": task["appid"],
            "progress": copy.deepcopy(task["progress"]), "matches": copy.deepcopy(task["matches"]),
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
                "instances": list(instances), "appid": appid, "progress": None, "matches": {},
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
        stale = type(revision) is int and revision < self.settings_revision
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
        elif kind == "source_update" and not stale:
            self._apply_source_status(event.get("source_id"), event.get("status"))
        elif kind == "match_update":
            appid = event.get("appid")
            if type(appid) is int:
                task["matches"][str(appid)] = {
                    "appid": appid,
                    "instance_id": event.get("instance_id"),
                    "status": event.get("status"),
                    "candidates": event.get("candidates", []),
                    "diagnostics": event.get("diagnostics", []),
                    "settings_revision": revision,
                    "source_revisions": event.get("source_revisions", {}),
                }

    def _finish_result(self, task, method, result):
        if not isinstance(result, dict):
            raise ValueError("invalid_core_response")
        revision = result.get("settings_revision")
        stale = type(revision) is int and revision < self.settings_revision
        self.observe_revision(revision)
        if method == "update_source" and not stale:
            self._apply_source_status(result.get("source_id"), result.get("status"),
                                      result.get("revision"), result.get("complete"))
        task["result"] = result
        task["state"] = "completed"

    async def _run(self, task, method, params):
        browser = SourceBrowserSession(task["cancel"]) if method == "update_source" else None
        browser_options = {"browser_request": browser.request} if browser else {}
        try:
            result = await self.bridge._call(method, params,
                                             on_event=lambda event: self._on_event(task, event),
                                             cancel=task["cancel"], **browser_options)
            self._finish_result(task, method, result)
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
