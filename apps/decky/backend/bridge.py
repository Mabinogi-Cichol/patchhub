"""Fixed-method Decky to Rust JSON-lines bridge. UI cannot select a binary or host paths."""
import asyncio, inspect, json, logging, os, uuid
from contextlib import nullcontext
from pathlib import Path
from threading import Event
from weakref import WeakValueDictionary
from tasks import current_task
from protocol_validation import (
    PROTOCOL_VERSION, METHODS, CONTROLLED_METHODS, MAX_INSTANCE_ID_BYTES,
    validate_id, validate_request, validate_response, validate_event, JS_MAX_INTEGER,
)

TERMINAL_DRAIN_SECONDS = 1.0
TERMINAL_DRAIN_BYTES = 8 * 1024 * 1024
TERMINAL_DRAIN_CHUNK_BYTES = 64 * 1024
PROGRESS_FIELDS = {"stage", "substage", "bytes_done", "total_bytes", "files_done", "total_files", "current_file", "archive_bytes"}
SOURCE_TASK_METHODS = CONTROLLED_METHODS - frozenset({"install_patch"})
_SKIP_PREFLIGHT = {"get_capabilities", "scan", "preview", "list_transactions", "list_sources", "list_game_sources", "project_instances"}
_FORBIDDEN_PARAMS = {"host", "roots", "state_dir", "platform", "request_id"}
_LOG = logging.getLogger(__name__)
_journal_read_locks = WeakValueDictionary()


def _unique_object(pairs):
    value = {}
    for key, item in pairs:
        if key in value:
            raise ValueError("duplicate_field")
        value[key] = item
    return value


class CoreError(RuntimeError):
    def __init__(self, code, detail=None):
        super().__init__(code)
        self.code = code
        self.detail = detail


class CoreBridge:
    def __init__(self, binary: Path, state_dir: Path | None = None,
                 run_uid: int | None = None, run_gid: int | None = None, user_home: Path | None = None):
        self.binary = binary.resolve(strict=True)
        self.state_dir = state_dir.resolve() if state_dir else None
        self.process_identity = {"user": run_uid, "group": run_gid, "extra_groups": []} if run_uid is not None else {}
        self._terminal_observers = set()
        self._preflight_done = False
        self._preflight_lock = asyncio.Lock()
        self._serve_proc = None
        self._serve_lock = asyncio.Lock()
        self.process_env = os.environ.copy()
        if (run_uid == 0 or (run_uid is not None and (type(run_uid) is not int or run_uid < 1 or type(run_gid) is not int or run_gid < 1))
                or (hasattr(os, "geteuid") and os.geteuid() == 0 and run_uid is None)):
            raise ValueError("unprivileged_user_required")
        if user_home is not None:
            home = str(user_home)
            self.process_env.update(HOME=home, USER=user_home.name, LOGNAME=user_home.name,
                                    XDG_CONFIG_HOME=str(user_home / ".config"),
                                    XDG_DATA_HOME=str(user_home / ".local/share"),
                                    XDG_CACHE_HOME=str(user_home / ".cache"))
            if run_uid is not None:
                runtime = Path("/run/user") / str(run_uid)
                if runtime.is_dir() and runtime.stat().st_uid == run_uid:
                    self.process_env["XDG_RUNTIME_DIR"] = str(runtime)
                else:
                    self.process_env.pop("XDG_RUNTIME_DIR", None)

    async def preflight(self):
        async with self._preflight_lock:
            if not self._preflight_done:
                await self._call("get_capabilities", {})
                self._preflight_done = True
        return True

    @staticmethod
    def selection(instance_id, selection_id=None, manual_download=None):
        if sum(v is not None for v in (selection_id, manual_download)) > 1:
            raise ValueError("invalid_request")
        if selection_id is None and manual_download is None:
            raise ValueError("selection_required")
        params = {"instance_id": validate_id(instance_id, MAX_INSTANCE_ID_BYTES)}
        if manual_download is not None:
            if not isinstance(manual_download, dict) or set(manual_download) != {"source_id", "candidate_id", "url"}:
                raise ValueError("invalid_request")
            validate_id(manual_download["source_id"])
            validate_id(manual_download["candidate_id"])
            if not isinstance(manual_download["url"], str) or not manual_download["url"]:
                raise ValueError("invalid_download_url")
            return {**params, "manual_download": dict(manual_download)}
        return {**params, "selection_id": validate_id(selection_id)}

    async def preview(self, instance_id, selection_id=None):
        return await self._call("preview", self.selection(instance_id, selection_id))

    async def install_patch(self, instance_id, selection_id=None, operation=None, request_id=None,
                            cleanup_policy="disabled", manual_download=None, local_archive=None):
        if local_archive is not None:
            if selection_id is not None or manual_download is not None:
                raise ValueError("invalid_request")
            params = {"instance_id": validate_id(instance_id, MAX_INSTANCE_ID_BYTES), "local_archive": local_archive}
        else:
            params = self.selection(instance_id, selection_id, manual_download)
        if operation not in ("install", "reinstall", "overwrite"):
            raise ValueError("invalid_operation")
        if cleanup_policy not in ("disabled", "after_commit"):
            raise ValueError("invalid_cleanup_policy")
        params.update(operation=operation, cleanup_policy=cleanup_policy)
        return await self._call("install_patch", params, request_id=request_id)

    async def discard_plan(self, plan_id): return await self._call("discard_plan", {"plan_id": validate_id(plan_id)})
    async def scan(self): return await self._call("scan", {})
    async def list_transactions(self): return await self._call("list_transactions", {})
    async def recover(self): return await self._call("recover", {})
    async def cache_status(self): return await self._call("cache_status", {})
    async def game_cache_status(self): return await self._call("game_cache_status", {})
    async def backup_status(self): return await self._call("backup_status", {})
    async def cleanup_backups(self): return await self._call("cleanup_backups", {})
    async def cleanup_cache(self): return await self._call("cleanup_cache", {})
    async def cleanup_game_cache(self): return await self._call("cleanup_game_cache", {})
    async def call_sync(self, method: str, params: dict): return await self._call(method, params, controlled=False)

    @staticmethod
    def _source_event(row, last_sequence):
        seq = row["sequence"]
        if seq < 0 or seq > JS_MAX_INTEGER or (last_sequence == -1 and seq != 0) or seq > last_sequence + 1:
            raise RuntimeError("contract_mismatch")
        return seq

    async def _call(self, method: str, params: dict, on_event=None, cancel=None,
                    controlled: bool | None = None, request_id=None, browser_request=None):
        lock = nullcontext()
        if method in {"scan", "list_transactions"} and self.state_dir is not None:
            key = (asyncio.get_running_loop(), self.state_dir)
            lock = _journal_read_locks.get(key) or _journal_read_locks.setdefault(key, asyncio.Lock())
        async with lock:
            return await self._exchange_call(method, params, on_event, cancel, controlled, request_id, browser_request)

    async def _drain_terminal(self, process):
        drained = 0

        async def observe(byte_limit=None):
            nonlocal drained
            while byte_limit is None or drained < byte_limit:
                size = (TERMINAL_DRAIN_CHUNK_BYTES if byte_limit is None
                        else min(TERMINAL_DRAIN_CHUNK_BYTES, byte_limit - drained))
                if not (chunk := await process.stdout.read(size)):
                    await process.wait()
                    if process.returncode != 0:
                        _LOG.warning("core_exit_after_terminal: %s", process.returncode)
                    return True
                drained += len(chunk)
                await asyncio.sleep(0)
            return False

        reason = None
        try:
            observed = await asyncio.wait_for(observe(TERMINAL_DRAIN_BYTES), TERMINAL_DRAIN_SECONDS)
            if not observed:
                reason = "byte_limit"
        except asyncio.TimeoutError:
            observed, reason = False, "timeout"
        except Exception as exc:
            observed, reason = False, "read_failed"
            _LOG.warning("core_drain_after_terminal_failed: %s", type(exc).__name__)
        if drained:
            _LOG.warning("core_output_after_terminal: %s bytes", drained)
        if not observed:
            _LOG.warning("core_observation_after_terminal_deferred: %s", reason)
            async def bg():
                prev = drained
                try:
                    await observe()
                except Exception as exc:
                    _LOG.warning("core_observation_after_terminal_failed: %s", type(exc).__name__)
                    try:
                        await process.wait()
                    except Exception as err:
                        _LOG.warning("core_exit_observation_after_terminal_failed: %s", type(err).__name__)
                finally:
                    if drained != prev:
                        _LOG.warning("core_output_after_terminal: %s bytes", drained)
            observer = asyncio.create_task(bg())
            self._terminal_observers.add(observer)
            observer.add_done_callback(self._terminal_observers.discard)

    async def close_serve(self):
        proc, self._serve_proc = self._serve_proc, None
        if proc is not None and proc.returncode is None:
            try:
                proc.stdin.close()
                await asyncio.wait_for(proc.wait(), timeout=1.0)
            except Exception:
                proc.kill()
                await proc.wait()

    async def _exchange_persistent_serve(self, method, request_id, payload):
        async with self._serve_lock:
            for attempt in range(2):
                reused = self._serve_proc is not None and self._serve_proc.returncode is None
                proc = self._serve_proc if reused else await asyncio.create_subprocess_exec(
                    str(self.binary), "serve", stdin=asyncio.subprocess.PIPE,
                    stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.DEVNULL,
                    limit=float("inf"), env=self.process_env, **self.process_identity)
                self._serve_proc = proc
                try:
                    proc.stdin.write(payload)
                    await proc.stdin.drain()
                    line = await proc.stdout.readline()
                except Exception:
                    await self.close_serve()
                    if reused and attempt == 0:
                        continue
                    raise RuntimeError("core_process_failed")
                if not line:
                    await proc.wait()
                    self._serve_proc = None
                    if reused and attempt == 0:
                        continue
                    raise RuntimeError("core_process_failed" if proc.returncode != 0 else "contract_mismatch")
                if not line.endswith(b"\n"):
                    await self.close_serve()
                    raise RuntimeError("contract_mismatch")
                try:
                    row = json.loads(line, object_pairs_hook=_unique_object,
                                     parse_constant=lambda v: (_ for _ in ()).throw(ValueError(v)))
                except (UnicodeDecodeError, ValueError) as exc:
                    await self.close_serve()
                    raise RuntimeError("contract_mismatch") from exc
                if not isinstance(row, dict) or "event" in row or "browser_request" in row:
                    await self.close_serve()
                    raise RuntimeError("contract_mismatch")
                try:
                    validate_response(row, method, request_id)
                except Exception:
                    await self.close_serve()
                    raise
                if not row["ok"]:
                    raise CoreError(row["error"]["code"], row["error"].get("detail"))
                return row["result"]

    async def _exchange_call(self, method, params, on_event, cancel, controlled, request_id, browser_request):
        if method not in METHODS:
            raise ValueError("unsupported_method")
        request_id = str(uuid.uuid4()) if request_id is None else validate_id(request_id, 128, "invalid_request_id")
        if set(params) & _FORBIDDEN_PARAMS:
            raise ValueError("host_parameter_forbidden")
        host = {"roots": [], "platform": "steamos", "state_dir": str(self.state_dir) if self.state_dir else None}
        request = {"protocol_version": PROTOCOL_VERSION, "request_id": request_id, "method": method, "params": {"host": host, **params}}
        is_ctrl = method in CONTROLLED_METHODS if controlled is None else controlled
        validate_request(request, is_ctrl)
        payload = json.dumps(request, ensure_ascii=False).encode("utf-8") + b"\n"
        if method not in _SKIP_PREFLIGHT:
            await self.preflight()
        if not is_ctrl and on_event is None and cancel is None and browser_request is None:
            return await self._exchange_persistent_serve(method, request_id, payload)
        task = current_task.get()
        cancel = cancel or (task.cancel if task else Event())
        process = await asyncio.create_subprocess_exec(
            str(self.binary), "serve-task" if is_ctrl else "serve", stdin=asyncio.subprocess.PIPE,
            stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.DEVNULL,
            limit=float("inf"), env=self.process_env, **self.process_identity)
        request_sent, terminal_received = asyncio.Event(), asyncio.Event()

        async def signal_cancel():
            await request_sent.wait()
            while process.returncode is None and not terminal_received.is_set():
                if cancel.is_set():
                    try:
                        process.stdin.write(b"cancel\n")
                        await process.stdin.drain()
                    except (BrokenPipeError, ConnectionResetError):
                        pass
                    return
                await asyncio.sleep(.1)

        async def exchange():
            process.stdin.write(payload)
            await process.stdin.drain()
            request_sent.set()
            if not is_ctrl:
                process.stdin.close()
            last_seq = -1
            while line := await process.stdout.readline():
                if not line.endswith(b"\n"):
                    raise RuntimeError("contract_mismatch")
                try:
                    row = json.loads(line, object_pairs_hook=_unique_object,
                                     parse_constant=lambda v: (_ for _ in ()).throw(ValueError(v)))
                except (UnicodeDecodeError, ValueError) as exc:
                    raise RuntimeError("contract_mismatch") from exc
                if not isinstance(row, dict):
                    raise RuntimeError("contract_mismatch")
                if "browser_request" in row:
                    if not is_ctrl or method not in SOURCE_TASK_METHODS or browser_request is None:
                        raise RuntimeError("contract_mismatch")
                    try:
                        reply = {"browser_response": await browser_request(row["browser_request"])}
                    except Exception as error:
                        reply = {"browser_error": getattr(error, "code", None) or str(error)}
                    if not cancel.is_set():
                        process.stdin.write((json.dumps(reply) + "\n").encode())
                        await process.stdin.drain()
                    continue
                if "event" in row:
                    if not is_ctrl:
                        raise RuntimeError("contract_mismatch")
                    validate_event(row, request_id)
                    seq = self._source_event(row, last_seq)
                    if seq <= last_seq:
                        continue
                    last_seq = seq
                    if row["event"] == "install_progress":
                        if method != "install_patch" or row.get("instance_id") != params.get("instance_id") or row.get("selection_id") != params.get("selection_id"):
                            raise RuntimeError("contract_mismatch")
                        if task:
                            task.update(**{k: v for k, v in row.items() if k in PROGRESS_FIELDS})
                    elif method not in SOURCE_TASK_METHODS:
                        raise RuntimeError("contract_mismatch")
                    if on_event is not None and inspect.isawaitable(emitted := on_event(row)):
                        await emitted
                else:
                    validate_response(row, method, request_id)
                    terminal_received.set()
                    try:
                        process.stdin.close()
                    except Exception as exc:
                        _LOG.warning("core_stdin_close_after_terminal_failed: %s", type(exc).__name__)
                    await self._drain_terminal(process)
                    if not row["ok"]:
                        raise CoreError(row["error"]["code"], row["error"].get("detail"))
                    return row["result"]
            await process.wait()
            raise RuntimeError("core_process_failed" if process.returncode != 0 else "contract_mismatch")

        guard = asyncio.create_task(signal_cancel()) if is_ctrl else None
        running = asyncio.create_task(exchange())
        try:
            return await asyncio.shield(running)
        except asyncio.CancelledError:
            cancel.set()
            if is_ctrl:
                return await running
            raise
        finally:
            if process.returncode is None and not terminal_received.is_set():
                if is_ctrl:
                    cancel.set()
                    if not running.done():
                        await asyncio.gather(running, return_exceptions=True)
                    else:
                        process.stdin.close()
                        while await process.stdout.read(65536):
                            pass
                    await process.wait()
                else:
                    process.kill()
                    await process.wait()
                    running.cancel()
            if guard:
                guard.cancel()
                await asyncio.gather(guard, return_exceptions=True)
            if process.stdin and not terminal_received.is_set():
                process.stdin.close()
