"""Local IPC envelopes and startup compatibility checks."""
import importlib.util
from pathlib import Path
import re
import unicodedata

# Release packaging places the exact generated pure-data module beside us.
# Repository tests load that same artifact directly, never run the generator.
try:
    import protocol as generated
except ModuleNotFoundError:
    location = Path(__file__).resolve().parents[3] / "packages/contracts/generated/protocol.py"
    spec = importlib.util.spec_from_file_location("patchhub_protocol", location)
    generated = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(generated)

PROTOCOL_VERSION = generated.PROTOCOL_VERSION
METHODS = frozenset(generated.METHODS)
CONTROLLED_METHODS = frozenset(generated.CONTROLLED_METHODS)
SOURCE_EVENTS = frozenset(generated.SOURCE_EVENTS)
INSTALL_STAGES = frozenset(generated.INSTALL_STAGES)
MAX_INSTANCE_ID_BYTES = generated.MAX_INSTANCE_ID_BYTES
JS_MAX_INTEGER = generated.MAX_SAFE_INTEGER


def validate_id(value, limit=generated.MAX_ID_BYTES, code="invalid_id"):
    if (not isinstance(value, str) or not value
            or any(unicodedata.category(char) == "Cc" for char in value)):
        raise ValueError(code)
    try:
        if len(value.encode("utf-8")) > limit:
            raise ValueError(code)
    except UnicodeEncodeError as exc:
        raise ValueError(code) from exc
    return value


def validate_request(request, task_channel=None):
    if request.get("protocol_version") != PROTOCOL_VERSION or type(request.get("protocol_version")) is not int:
        raise ValueError("unsupported_protocol")
    if request.get("method") not in METHODS:
        raise ValueError("unsupported_method")
    validate_id(request.get("request_id"), generated.MAX_REQUEST_ID_BYTES, "invalid_request_id")
    if task_channel is False and request["method"] in CONTROLLED_METHODS:
        raise ValueError("task_required")


def validate_response(row, method, request_id):
    if type(row.get("protocol_version")) is not int or row["protocol_version"] != PROTOCOL_VERSION:
        raise RuntimeError("unsupported_protocol")
    if row.get("request_id") != request_id:
        raise RuntimeError("contract_mismatch")
    if row.get("ok") is True:
        if set(row) != {"protocol_version", "request_id", "ok", "result"}:
            raise RuntimeError("contract_mismatch")
        if method == "get_capabilities":
            validate_capabilities(row["result"])
    elif row.get("ok") is False:
        if set(row) != {"protocol_version", "request_id", "ok", "error"}:
            raise RuntimeError("contract_mismatch")
        error = row["error"]
        if (not isinstance(error, dict) or set(error) - {"code", "detail"}
                or not isinstance(error.get("code"), str) or not re.fullmatch(r"[a-z0-9_]+", error["code"])
                or error.get("detail") is not None and not isinstance(error["detail"], str)):
            raise RuntimeError("contract_mismatch")
    else:
        raise RuntimeError("contract_mismatch")


def validate_event(row, request_id=None):
    if type(row.get("protocol_version")) is not int or row["protocol_version"] != PROTOCOL_VERSION:
        raise RuntimeError("unsupported_protocol")
    if request_id is not None and row.get("request_id") != request_id:
        raise RuntimeError("contract_mismatch")
    if row.get("event") not in SOURCE_EVENTS | {"install_progress"} or type(row.get("sequence")) is not int:
        raise RuntimeError("contract_mismatch")
    if row.get("event") == "install_progress":
        if row.get("stage") not in INSTALL_STAGES or row.get("substage") is not None and row["stage"] != "applying":
            raise RuntimeError("contract_mismatch")


def validate_capabilities(caps):
    if not isinstance(caps, dict) or type(caps.get("protocol_version")) is not int or caps["protocol_version"] != PROTOCOL_VERSION:
        raise ValueError("unsupported_protocol")
    if (type(caps.get("methods")) is not list or len(caps["methods"]) != len(METHODS)
            or caps["methods"] != list(generated.METHODS) or caps.get("contracts") != generated.CONTRACTS
            or any(type(value) is not int for value in caps["contracts"].values())):
        raise ValueError("capability_mismatch")
    installer, sources = caps.get("installer"), caps.get("sources")
    if isinstance(sources, dict) and "script_api_version" not in sources:
        raise ValueError("capability_mismatch")
    if (not isinstance(installer, dict) or not isinstance(sources, dict)
            or any(type(installer.get(key)) is not int or installer[key] != expected for key, expected in generated.INSTALLER_VERSIONS.items())
            or any(type(sources.get(key)) is not int or sources[key] != expected for key, expected in generated.SOURCE_VERSIONS.items())):
        raise ValueError("installer_schema_unsupported")
    if sources.get("methods") != list(generated.SOURCE_METHODS):
        raise ValueError("capability_mismatch")
    if (installer.get("formats") != {"zip": "supported", "exe": "supported"}
            or installer.get("strategies") != ["publisher_zip", "publisher_exe"]):
        raise ValueError("capability_mismatch")
    links = installer.get("links")
    if not isinstance(links, dict):
        raise ValueError("capability_mismatch")
    for format in ("zip", "exe"):
        link = links.get(format)
        if (not isinstance(link, dict) or type(link.get("available")) is not bool
                or not isinstance(link.get("blockers"), list)
                or link["available"] != (not link["blockers"])):
            raise ValueError("capability_mismatch")
