"""Shared generated fixtures and host test helpers; never packaged."""
import asyncio, copy, importlib.util, inspect, json, re, sys, tempfile, types
from functools import cache
from pathlib import Path
from protocol_validation import (generated, PROTOCOL_VERSION, JS_MAX_INTEGER, validate_id,
                                 validate_capabilities, validate_request as validate_request_envelope)

RESULT_TYPES = {
    'backup_status': '#/$defs/BackupInventory', 'cache_status': '#/$defs/CacheInventory',
    'cleanup_backups': '#/$defs/BackupCleanupResult', 'cleanup_cache': '#/$defs/CleanupResult',
    'cleanup_game_cache': '#/$defs/CleanupResult', 'discard_plan': '#/$defs/Transaction',
    'game_cache_status': '#/$defs/CacheInventory', 'get_capabilities': '#/$defs/Capabilities',
    'get_script_source': '#/$defs/ScriptSourceDocument', 'get_script_source_prompt': '#/$defs/ScriptSourcePromptResult',
    'import_script_source': '#/$defs/AddSourceResult', 'install_patch': '#/$defs/InstallerOutcome',
    'list_game_sources': '#/$defs/GameSources', 'list_sources': '#/$defs/SourceListSnapshot',
    'source_update_targets': '#/$defs/SourceUpdateTargetsResult', 'list_transactions': '#/$defs/TransactionRecords',
    'match_games': '#/$defs/MatchGamesResult', 'preview': '#/$defs/PreviewReport',
    'project_instances': '#/$defs/ProjectInstancesResult', 'recover': '#/$defs/Transactions',
    'rematch_game': '#/$defs/MatchGamesResult', 'remove_source': '#/$defs/SourceRemovedResult',
    'scan': '#/$defs/ScanReport', 'set_game_source': '#/$defs/GameSourceResult',
    'set_source_enabled': '#/$defs/SourceEnabledResult', 'set_source_name': '#/$defs/SourceNameResult',
    'set_source_update_interval': '#/$defs/SetSourceIntervalResult',
    'steam_library_artwork': '#/$defs/SteamLibraryArtworkResult', 'update_source': '#/$defs/SourceUpdateResult',
}
_ROOT = Path(__file__).resolve().parents[3]
SCHEMA = json.loads((_ROOT / "packages/contracts/generated/v5.schema.json").read_text(encoding="utf-8"))
CASES = json.loads((_ROOT / "packages/contracts/fixtures/v5/cases.json").read_text(encoding="utf-8"))
@cache
def load_plugin_module():
    sys.modules.setdefault("decky", types.ModuleType("decky"))
    spec = importlib.util.spec_from_file_location("decky_test_plugin", Path(__file__).parents[1] / "main.py")
    plugin = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(plugin)
    return plugin


def make_bridge(test, *, with_state=False, preflight=True):
    test.temp = tempfile.TemporaryDirectory()
    test.addCleanup(test.temp.cleanup)
    root = Path(test.temp.name)
    binary = root / "binary"
    binary.touch()
    bridge = load_plugin_module().CoreBridge(binary, state_dir=root / "state" if with_state else None)
    bridge._preflight_done = preflight
    return bridge


def make_plugin(*, auto_cleanup=True, state_dir=None, **bridge):
    module = load_plugin_module()
    plugin = module.Plugin()
    plugin.tasks = module.TaskManager(state_dir=state_dir)
    plugin.settings = types.SimpleNamespace(auto_cleanup=auto_cleanup)
    plugin.bridge = types.SimpleNamespace(selection=module.CoreBridge.selection, **bridge)
    return plugin


def response(method, request_id="fixture", updates=None):
    row = copy.deepcopy(next(c["response"] for c in CASES["responses"] if c["name"] == method + "-success"))
    row["request_id"] = request_id
    if updates is not None:
        row["result"].update(updates)
    return row


def event(name, request_id="fixture", **updates):
    row = copy.deepcopy(next(c["event"] for c in CASES["events"] if c["name"] == name))
    row.update(request_id=request_id, **updates)
    return row


def outcome(state="committed", error=None, **updates):
    row = response("install_patch")["result"]
    row.update(state=state, error=error, **updates)
    if state == "committed":
        row.update(disposition="completed", cause=None, recovery=None)
    elif state == "needs_recovery":
        err = error or "restore_conflict"
        row.update(disposition="failed", cause={"kind": "domain_failure", "code": err, "detail": None},
                   recovery={"required": True, "code": err, "detail": None})
    else:
        cancelled = error in ("cancelled", "task_cancelled", "lease_expired", "installer_lease_expired")
        row.update(disposition="cancelled" if cancelled else "failed", recovery=None,
                   cause={"kind": "user_cancelled" if cancelled else "domain_failure", "code": error or "file_changed", "detail": None})
    return row


def _valid(value, rule):
    if isinstance(rule, bool):
        return rule
    if "$ref" in rule:
        node = SCHEMA
        for part in rule["$ref"].removeprefix("#/").split("/"):
            node = node[part.replace("~1", "/").replace("~0", "~")]
        return _valid(value, node)
    if "const" in rule and (type(value) is not type(rule["const"]) or value != rule["const"]):
        return False
    if "enum" in rule and not any(type(value) is type(i) and value == i for i in rule["enum"]):
        return False
    if "anyOf" in rule and not any(_valid(value, i) for i in rule["anyOf"]):
        return False
    if "oneOf" in rule and sum(_valid(value, i) for i in rule["oneOf"]) != 1:
        return False
    if "allOf" in rule and not all(_valid(value, i) for i in rule["allOf"]):
        return False
    if "not" in rule and _valid(value, rule["not"]):
        return False
    kind = rule.get("type")
    kinds = kind if isinstance(kind, list) else ([kind] if kind else [])
    matches = {"object": type(value) is dict, "array": type(value) is list, "string": type(value) is str,
               "integer": type(value) is int, "number": type(value) in (int, float), "boolean": type(value) is bool, "null": value is None}
    if kinds and not any(matches.get(i, False) for i in kinds):
        return False
    if type(value) is dict:
        props, extra = rule.get("properties", {}), rule.get("additionalProperties", True)
        if any(k not in value for k in rule.get("required", [])):
            return False
        for k, v in value.items():
            if k in props:
                if not _valid(v, props[k]): return False
            elif extra is False or (isinstance(extra, dict) and not _valid(v, extra)):
                return False
    if type(value) is list:
        if not rule.get("minItems", 0) <= len(value) <= rule.get("maxItems", float("inf")): return False
        if "items" in rule and not all(_valid(i, rule["items"]) for i in value): return False
        if rule.get("uniqueItems") and len({json.dumps(i, sort_keys=True) for i in value}) != len(value): return False
    if type(value) in (int, float):
        if m := re.fullmatch(r"(u?)int(8|16|32|64)", rule.get("format", "")):
            bits = int(m.group(2))
            lo, hi = (0, (1 << bits) - 1) if m.group(1) else (-(1 << (bits - 1)), (1 << (bits - 1)) - 1)
            if not lo <= value <= hi: return False
        if not -JS_MAX_INTEGER <= value <= JS_MAX_INTEGER or not rule.get("minimum", float("-inf")) <= value <= rule.get("maximum", float("inf")):
            return False
        if ("exclusiveMinimum" in rule and value <= rule["exclusiveMinimum"]) or ("exclusiveMaximum" in rule and value >= rule["exclusiveMaximum"]):
            return False
    if type(value) is str:
        try: encoded = value.encode("utf-8")
        except UnicodeEncodeError: return False
        if not rule.get("minLength", 0) <= len(value) <= rule.get("maxLength", float("inf")): return False
        if "pattern" in rule and not (re.fullmatch if rule["pattern"] == "^[a-z0-9_]+$" else re.search)(rule["pattern"], value):
            return False
        if "x-max-utf8-bytes" in rule and len(encoded) > rule["x-max-utf8-bytes"]: return False
    return True


def _bytes_valid(value):
    if type(value) is float or (type(value) is int and abs(value) > JS_MAX_INTEGER):
        return False
    if isinstance(value, dict):
        for k, v in value.items():
            if v is not None and k in {"request_id", "instance_id", "release_id", "selection_id", "plan_id", "source_id", "candidate_id", "content_id", "transaction_id"}:
                try: validate_id(v, generated.MAX_REQUEST_ID_BYTES if k == "request_id" else generated.MAX_INSTANCE_ID_BYTES if k == "instance_id" else generated.MAX_ID_BYTES)
                except ValueError: return False
            if k in {"instance_ids", "instances"} and isinstance(v, list):
                for entry in v:
                    if isinstance(entry, str):
                        try: validate_id(entry, generated.MAX_INSTANCE_ID_BYTES)
                        except ValueError: return False
            if not _bytes_valid(v): return False
    elif isinstance(value, list):
        return all(_bytes_valid(i) for i in value)
    return True


def validate_named(value, name, code="contract_mismatch"):
    defs = SCHEMA.get("$defs", SCHEMA.get("definitions", {}))
    name = name.rsplit("/", 1)[-1]
    if name not in defs or not _valid(value, defs[name]) or not _bytes_valid(value):
        raise RuntimeError(code)
    return value


def validate_request(request, task_channel=None):
    validate_request_envelope(request, task_channel)
    validate_named(request, "Request", "invalid_request")


def validate_response(row, method, request_id):
    if row.get("protocol_version") != PROTOCOL_VERSION: raise RuntimeError("unsupported_protocol")
    if row.get("request_id") != request_id: raise RuntimeError("contract_mismatch")
    if method == "get_capabilities" and row.get("ok") is True:
        if set(row) != {"protocol_version", "request_id", "ok", "result"}: raise RuntimeError("contract_mismatch")
        validate_capabilities(row.get("result"))
    validate_named(row, "Response")
    if row["ok"]: validate_named(row["result"], RESULT_TYPES[method])


def validate_event(row, request_id=None):
    if row.get("protocol_version") != PROTOCOL_VERSION: raise RuntimeError("unsupported_protocol")
    if request_id is not None and row.get("request_id") != request_id: raise RuntimeError("contract_mismatch")
    validate_named(row, "Event")
    if row.get("substage") is not None and row.get("stage") != "applying": raise RuntimeError("contract_mismatch")


class FakeProcess:
    def __init__(self, factory):
        self._factory, self.returncode, self.payload, self._lines = factory, None, b"", None
        self.stdin = self.stdout = self
    def write(self, data): self.payload += data
    async def drain(self): pass
    def close(self): pass
    def kill(self): self.returncode = 0
    async def wait(self): self.returncode = 0
    async def read(self, size=65536):
        if not self._lines:
            self.returncode = 0
            return b""
        rem = b"".join(self._lines)
        self._lines = [rem[size:]] if len(rem) > size else []
        return rem[:size]
    async def readline(self):
        if self._lines is None:
            req = json.loads(self.payload.split(b"\n", 1)[0])
            events, resp = self._factory(req["request_id"], req)
            self._lines = [json.dumps(x, ensure_ascii=False).encode() + b"\n" for x in (*events, resp)]
        if self._lines: return self._lines.pop(0)
        self.returncode = 0
        return b""


class ControlledPeer:
    def __init__(self, restoring=False, auto_progress=False):
        self.returncode, self.stdout, self.stdin = None, asyncio.StreamReader(), self
        self.request, self.lines, self.restoring, self.auto_progress = None, [], restoring, auto_progress
        self.cancelled, self.finished = asyncio.Event(), asyncio.Event()
    def write(self, data):
        self.lines.append(data)
        if self.request is None:
            self.request = json.loads(data)
            if self.auto_progress:
                self.emit(event("install_progress", self.request["request_id"], instance_id="instance",
                    selection_id=self.request["params"]["selection_id"], sequence=0, stage="applying", substage=None,
                    bytes_done=12, total_bytes=24, files_done=0, total_files=1, archive_bytes=48, current_file=None))
                if not self.restoring:
                    self.finish({"state": "committed"})
        elif data == b"cancel\n":
            self.cancelled.set()
            if self.auto_progress:
                self.emit(event("install_progress", self.request["request_id"], instance_id="instance",
                    selection_id=self.request["params"]["selection_id"], sequence=1, stage="rolling_back", substage=None,
                    bytes_done=0, total_bytes=None, files_done=0, total_files=None, current_file=None, archive_bytes=48))
    async def drain(self): await asyncio.sleep(0)
    def close(self): pass
    def emit(self, value): self.stdout.feed_data(json.dumps(value).encode() + b"\n")
    async def wait(self):
        await self.finished.wait()
        return self.returncode
    def finish(self, result):
        if isinstance(result, str):
            result = {"state": result, "error": "task_cancelled" if result == "rolled_back" else None}
        self.emit(response("install_patch", self.request["request_id"], outcome(**result)))
        self.stdout.feed_eof()
        self.returncode = 0
        self.finished.set()


class FakeBridge:
    def __init__(self):
        self.sync_calls, self.stream_calls = [], []
        self.sync_results, self.stream_results, self.stream_events = {}, {}, {}
        self.gate, self.revision, self.browser_request = None, 0, None
    async def call_sync(self, method, params, timeout=None):
        self.sync_calls.append((method, params))
        res = self.sync_results.get(method)
        val = copy.deepcopy(res(params) if callable(res) else res)
        if method == "list_sources" and isinstance(val, list):
            return {"settings_revision": self.revision, "sources": val}
        if isinstance(val, dict) and type(val.get("settings_revision")) is int:
            self.revision = max(self.revision, val["settings_revision"])
        return val
    async def _call(self, method, params, on_event=None, cancel=None, timeout=None, controlled=None, browser_request=None):
        from bridge import CoreError
        self.browser_request = browser_request
        self.stream_calls.append((method, params))
        while self.gate is not None and not self.gate.is_set():
            if cancel is not None and cancel.is_set(): raise CoreError("task_cancelled")
            await asyncio.sleep(0)
        if cancel is not None and cancel.is_set(): raise CoreError("task_cancelled")
        for ev in self.stream_events.get(method, []):
            if on_event is not None and inspect.isawaitable(emitted := on_event(ev)): await emitted
        res = self.stream_results.get(method)
        return copy.deepcopy(res(params) if callable(res) else res)
