"""Shared generated fixtures for host transport tests; never packaged."""
import copy
import json
import re
from pathlib import Path

from protocol_validation import (generated, PROTOCOL_VERSION, METHODS, CONTROLLED_METHODS,
    JS_MAX_INTEGER, validate_id, validate_capabilities)

# Full payload validation stays in repository-only contract tests.
RESULT_TYPES = {
    'backup_status': '#/$defs/BackupInventory',
    'cache_status': '#/$defs/CacheInventory',
    'cleanup_backups': '#/$defs/BackupCleanupResult',
    'cleanup_cache': '#/$defs/CleanupResult',
    'cleanup_game_cache': '#/$defs/CleanupResult',
    'discard_plan': '#/$defs/Transaction',
    'game_cache_status': '#/$defs/CacheInventory',
    'get_capabilities': '#/$defs/Capabilities',
    'get_script_source': '#/$defs/ScriptSourceDocument',
    'get_script_source_prompt': '#/$defs/ScriptSourcePromptResult',
    'import_script_source': '#/$defs/AddSourceResult',
    'install_patch': '#/$defs/InstallerOutcome',
    'list_game_sources': '#/$defs/GameSources',
    'list_sources': '#/$defs/SourceListSnapshot',
    'source_update_targets': '#/$defs/SourceUpdateTargetsResult',
    'list_transactions': '#/$defs/TransactionRecords',
    'match_games': '#/$defs/MatchGamesResult',
    'preview': '#/$defs/PreviewReport',
    'project_instances': '#/$defs/ProjectInstancesResult',
    'recover': '#/$defs/Transactions',
    'rematch_game': '#/$defs/MatchGamesResult',
    'remove_source': '#/$defs/SourceRemovedResult',
    'scan': '#/$defs/ScanReport',
    'set_game_source': '#/$defs/GameSourceResult',
    'set_source_enabled': '#/$defs/SourceEnabledResult',
    'set_source_name': '#/$defs/SourceNameResult',
    'set_source_update_interval': '#/$defs/SetSourceIntervalResult',
    'steam_library_artwork': '#/$defs/SteamLibraryArtworkResult',
    'update_source': '#/$defs/SourceUpdateResult',
}
SCHEMA = json.loads((Path(__file__).resolve().parents[3] / "packages/contracts/generated/v5.schema.json").read_text(encoding="utf-8"))

CASES = json.loads((Path(__file__).resolve().parents[3] / "packages/contracts/fixtures/v5/cases.json").read_text(encoding="utf-8"))

def response(method, request_id="fixture", updates=None):
    row = copy.deepcopy(next(case["response"] for case in CASES["responses"] if case["name"] == method + "-success"))
    row["request_id"] = request_id
    if updates is not None:
        row["result"].update(updates)
    return row


def event(name, request_id="fixture", **updates):
    row = copy.deepcopy(next(case["event"] for case in CASES["events"] if case["name"] == name))
    row.update(request_id=request_id, **updates)
    return row


def outcome(state="committed", error=None, **updates):
    row = response("install_patch")["result"]
    row.update(state=state, error=error, **updates)
    if state == "committed":
        row.update(disposition="completed", cause=None, recovery=None)
    elif state == "needs_recovery":
        row.update(disposition="failed", cause={"kind": "domain_failure", "code": error or "restore_conflict", "detail": None},
                   recovery={"required": True, "code": error or "restore_conflict", "detail": None})
    else:
        # Legacy `lease_expired`/`installer_lease_expired` rows recover as user
        # cancellation (the short-term lease is deleted).
        cancelled = error in ("cancelled", "task_cancelled", "lease_expired", "installer_lease_expired")
        row.update(disposition="cancelled" if cancelled else "failed", recovery=None,
                   cause={"kind": "user_cancelled" if cancelled else "domain_failure", "code": error or "file_changed", "detail": None})
    return row


def _valid(value, rule):
    if rule is True:
        return True
    if rule is False:
        return False
    if "$ref" in rule:
        node = SCHEMA
        for part in rule["$ref"].removeprefix("#/").split("/"):
            node = node[part.replace("~1", "/").replace("~0", "~")]
        return _valid(value, node)
    if "const" in rule and (type(value) is not type(rule["const"]) or value != rule["const"]):
        return False
    if "enum" in rule and not any(type(value) is type(item) and value == item for item in rule["enum"]):
        return False
    if "anyOf" in rule and not any(_valid(value, item) for item in rule["anyOf"]):
        return False
    if "oneOf" in rule and sum(_valid(value, item) for item in rule["oneOf"]) != 1:
        return False
    if "allOf" in rule and not all(_valid(value, item) for item in rule["allOf"]):
        return False
    if "not" in rule and _valid(value, rule["not"]):
        return False
    kind = rule.get("type")
    kinds = kind if isinstance(kind, list) else [kind] if kind else []
    matches = {"object": type(value) is dict, "array": type(value) is list,
               "string": type(value) is str, "integer": type(value) is int,
               "number": type(value) in (int, float), "boolean": type(value) is bool,
               "null": value is None}
    if kinds and not any(matches.get(item, False) for item in kinds):
        return False
    if type(value) is dict:
        properties = rule.get("properties", {})
        if any(key not in value for key in rule.get("required", [])):
            return False
        extra = rule.get("additionalProperties", True)
        for key, item in value.items():
            if key in properties:
                if not _valid(item, properties[key]):
                    return False
            elif extra is False or isinstance(extra, dict) and not _valid(item, extra):
                return False
    if type(value) is list:
        if len(value) < rule.get("minItems", 0) or len(value) > rule.get("maxItems", float("inf")):
            return False
        if "items" in rule and not all(_valid(item, rule["items"]) for item in value):
            return False
        if rule.get("uniqueItems") and len({json.dumps(item, sort_keys=True) for item in value}) != len(value):
            return False
    if type(value) in (int, float):
        numeric_format = rule.get("format", "")
        numeric_kind = re.fullmatch(r"(u?)int(8|16|32|64)", numeric_format)
        if numeric_kind:
            unsigned, width = numeric_kind.groups()
            bits = int(width)
            lower = 0 if unsigned else -(1 << (bits - 1))
            upper = (1 << bits) - 1 if unsigned else (1 << (bits - 1)) - 1
            if not lower <= value <= upper:
                return False
        if not -JS_MAX_INTEGER <= value <= JS_MAX_INTEGER:
            return False
        if value < rule.get("minimum", float("-inf")) or value > rule.get("maximum", float("inf")):
            return False
        if "exclusiveMinimum" in rule and value <= rule["exclusiveMinimum"]:
            return False
        if "exclusiveMaximum" in rule and value >= rule["exclusiveMaximum"]:
            return False
    if type(value) is str:
        try:
            encoded = value.encode("utf-8")
        except UnicodeEncodeError:
            return False
        if len(value) < rule.get("minLength", 0) or len(value) > rule.get("maxLength", float("inf")):
            return False
        if "pattern" in rule:
            pattern = rule["pattern"]
            # Python `$` also matches before a final newline; an error code
            # must match its entire vocabulary, as in Rust's ASCII check.
            match = re.fullmatch if pattern == "^[a-z0-9_]+$" else re.search
            if not match(pattern, value):
                return False
        if "x-max-utf8-bytes" in rule and len(encoded) > rule["x-max-utf8-bytes"]:
            return False
    return True


def _bytes_valid(value):
    if type(value) is float or type(value) is int and abs(value) > JS_MAX_INTEGER:
        return False
    if isinstance(value, dict):
        for key, item in value.items():
            if item is not None and key in {"request_id", "instance_id", "release_id", "selection_id", "plan_id", "source_id", "candidate_id", "content_id", "transaction_id"}:
                try:
                    validate_id(item, generated.MAX_REQUEST_ID_BYTES if key == "request_id" else generated.MAX_INSTANCE_ID_BYTES if key == "instance_id" else generated.MAX_ID_BYTES)
                except ValueError:
                    return False
            if key in {"instance_ids", "instances"} and isinstance(item, list):
                # Batched projections and matches carry instance ids as values;
                # the JSON schema only constrains their item type.
                for entry in item:
                    if isinstance(entry, str):
                        try:
                            validate_id(entry, generated.MAX_INSTANCE_ID_BYTES)
                        except ValueError:
                            return False
            if not _bytes_valid(item):
                return False
    elif isinstance(value, list):
        return all(_bytes_valid(item) for item in value)
    return True


def validate_named(value, name, code="contract_mismatch"):
    name = name.rsplit("/", 1)[-1]
    definitions = SCHEMA.get("$defs", SCHEMA.get("definitions", {}))
    if name not in definitions or not _valid(value, definitions[name]) or not _bytes_valid(value):
        raise RuntimeError(code)
    return value


def validate_request(request, task_channel=None):
    if request.get("protocol_version") != PROTOCOL_VERSION or type(request.get("protocol_version")) is not int:
        raise ValueError("unsupported_protocol")
    if request.get("method") not in METHODS:
        raise ValueError("unsupported_method")
    validate_id(request.get("request_id"), generated.MAX_REQUEST_ID_BYTES, "invalid_request_id")
    if task_channel is False and request["method"] in CONTROLLED_METHODS:
        raise ValueError("task_required")
    validate_named(request, "Request", "invalid_request")


def validate_response(row, method, request_id):
    if row.get("protocol_version") != PROTOCOL_VERSION:
        raise RuntimeError("unsupported_protocol")
    if row.get("request_id") != request_id:
        raise RuntimeError("contract_mismatch")
    if method == "get_capabilities" and row.get("ok") is True:
        if set(row) != {"protocol_version", "request_id", "ok", "result"}:
            raise RuntimeError("contract_mismatch")
        validate_capabilities(row.get("result"))
    validate_named(row, "Response")
    if row["ok"]:
        validate_named(row["result"], RESULT_TYPES[method])


def validate_event(row, request_id=None):
    if row.get("protocol_version") != PROTOCOL_VERSION:
        raise RuntimeError("unsupported_protocol")
    if request_id is not None and row.get("request_id") != request_id:
        raise RuntimeError("contract_mismatch")
    validate_named(row, "Event")
    if row.get("substage") is not None and row.get("stage") != "applying":
        raise RuntimeError("contract_mismatch")
