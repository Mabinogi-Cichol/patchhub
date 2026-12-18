"""Local IPC envelopes and startup compatibility checks."""
import importlib.util, re, unicodedata
from pathlib import Path

try:
    import protocol as generated
except ModuleNotFoundError:
    spec = importlib.util.spec_from_file_location("patchhub_protocol", Path(__file__).resolve().parents[3] / "packages/contracts/generated/protocol.py")
    generated = importlib.util.module_from_spec(spec); spec.loader.exec_module(generated)

PROTOCOL_VERSION = generated.PROTOCOL_VERSION
METHODS, CONTROLLED_METHODS = frozenset(generated.METHODS), frozenset(generated.CONTROLLED_METHODS)
SOURCE_EVENTS, INSTALL_STAGES = frozenset(generated.SOURCE_EVENTS), frozenset(generated.INSTALL_STAGES)
MAX_INSTANCE_ID_BYTES, JS_MAX_INTEGER = generated.MAX_INSTANCE_ID_BYTES, generated.MAX_SAFE_INTEGER


def validate_id(value, limit=generated.MAX_ID_BYTES, code="invalid_id"):
    if not isinstance(value, str) or not value or any(unicodedata.category(c) == "Cc" for c in value):
        raise ValueError(code)
    try:
        if len(value.encode("utf-8")) > limit: raise ValueError(code)
    except UnicodeEncodeError as exc:
        raise ValueError(code) from exc
    return value


def validate_request(request, task_channel=None):
    if request.get("protocol_version") != PROTOCOL_VERSION or type(request.get("protocol_version")) is not int:
        raise ValueError("unsupported_protocol")
    if request.get("method") not in METHODS: raise ValueError("unsupported_method")
    validate_id(request.get("request_id"), generated.MAX_REQUEST_ID_BYTES, "invalid_request_id")
    if task_channel is False and request["method"] in CONTROLLED_METHODS: raise ValueError("task_required")


def validate_response(row, method, request_id):
    if type(row.get("protocol_version")) is not int or row["protocol_version"] != PROTOCOL_VERSION:
        raise RuntimeError("unsupported_protocol")
    if row.get("request_id") != request_id: raise RuntimeError("contract_mismatch")
    if row.get("ok") is True:
        if set(row) != {"protocol_version", "request_id", "ok", "result"}: raise RuntimeError("contract_mismatch")
        if method == "get_capabilities": validate_capabilities(row["result"])
    elif row.get("ok") is False:
        err = row.get("error")
        if (set(row) != {"protocol_version", "request_id", "ok", "error"} or not isinstance(err, dict)
                or set(err) - {"code", "detail"} or not isinstance(err.get("code"), str)
                or not re.fullmatch(r"[a-z0-9_]+", err["code"])
                or (err.get("detail") is not None and not isinstance(err["detail"], str))):
            raise RuntimeError("contract_mismatch")
    else:
        raise RuntimeError("contract_mismatch")


def validate_event(row, request_id=None):
    if type(row.get("protocol_version")) is not int or row["protocol_version"] != PROTOCOL_VERSION:
        raise RuntimeError("unsupported_protocol")
    if (request_id is not None and row.get("request_id") != request_id) or row.get("event") not in SOURCE_EVENTS | {"install_progress"} or type(row.get("sequence")) is not int:
        raise RuntimeError("contract_mismatch")
    if row.get("event") == "install_progress" and (row.get("stage") not in INSTALL_STAGES or (row.get("substage") is not None and row["stage"] != "applying")):
        raise RuntimeError("contract_mismatch")


def validate_capabilities(caps):
    if not isinstance(caps, dict) or type(caps.get("protocol_version")) is not int or caps["protocol_version"] != PROTOCOL_VERSION:
        raise ValueError("unsupported_protocol")
    if (type(caps.get("methods")) is not list or caps["methods"] != list(generated.METHODS)
            or caps.get("contracts") != generated.CONTRACTS or any(type(v) is not int for v in caps["contracts"].values())):
        raise ValueError("capability_mismatch")
    inst, srcs = caps.get("installer"), caps.get("sources")
    if isinstance(srcs, dict) and "script_api_version" not in srcs: raise ValueError("capability_mismatch")
    if (not isinstance(inst, dict) or not isinstance(srcs, dict)
            or any(type(inst.get(k)) is not int or inst[k] != v for k, v in generated.INSTALLER_VERSIONS.items())
            or any(type(srcs.get(k)) is not int or srcs[k] != v for k, v in generated.SOURCE_VERSIONS.items())):
        raise ValueError("installer_schema_unsupported")
    links = inst.get("links")
    if (srcs.get("methods") != list(generated.SOURCE_METHODS) or inst.get("formats") != {"zip": "supported", "7z": "supported", "exe": "supported"}
            or inst.get("strategies") != ["publisher_zip", "publisher_7z", "publisher_exe"] or not isinstance(links, dict)):
        raise ValueError("capability_mismatch")
    for fmt in ("zip", "7z", "exe"):
        lk = links.get(fmt)
        if not isinstance(lk, dict) or type(lk.get("available")) is not bool or not isinstance(lk.get("blockers"), list) or lk["available"] != (not lk["blockers"]):
            raise ValueError("capability_mismatch")
