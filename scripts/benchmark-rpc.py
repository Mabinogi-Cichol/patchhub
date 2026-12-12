"""Measure one fresh patchhub-core serve process per offline query."""
import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
import uuid
from pathlib import Path


def main():
    binary = Path(sys.argv[1]).resolve(strict=True)
    methods = ("get_capabilities", "list_sources")
    samples = []
    root = Path(tempfile.gettempdir()) / f"patchhub-rpc-{uuid.uuid4()}"
    root.mkdir()
    try:
        (root / "steam").mkdir()
        host = {
            "roots": [str(root / "steam")],
            "state_dir": str(root / "state"),
            "platform": "windows" if os.name == "nt" else "steamos",
        }
        for i in range(50):
            request = {
                "protocol_version": 5,
                "request_id": f"bench-{i}",
                "method": methods[i % 2],
                "params": {"host": host},
            }
            line = json.dumps(request).encode() + b"\n"
            start = time.perf_counter_ns()
            output = subprocess.check_output(
                [binary, "serve"], input=line, cwd=root, timeout=60
            )
            samples.append((time.perf_counter_ns() - start) / 1e6)
            reply = json.loads(output)
            if (
                reply["protocol_version"] != request["protocol_version"]
                or reply["request_id"] != request["request_id"]
                or not reply["ok"]
            ):
                raise ValueError(reply)
    finally:
        shutil.rmtree(root)

    print(json.dumps({
        "processes": len(samples),
        "methods": methods,
        "total_ms": round(sum(samples), 3),
        "p50_ms": round(statistics.median(samples), 3),
        "p95_ms": round(statistics.quantiles(samples, n=100, method="inclusive")[94], 3),
    }, indent=2))


if __name__ == "__main__":
    main()
