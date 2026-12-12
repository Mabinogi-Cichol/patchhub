"""Measure offline RPC latency: one fresh serve process per call vs persistent serve."""
import argparse, json, os, shutil, statistics, subprocess, tempfile, time, uuid
from pathlib import Path


def _verify(request, reply):
    if (reply["protocol_version"] != request["protocol_version"]
            or reply["request_id"] != request["request_id"] or not reply["ok"]):
        raise ValueError(reply)


def _run(binary, root, host, persistent):
    methods = ("get_capabilities", "list_sources")
    samples = []
    proc = None
    if persistent:
        proc = subprocess.Popen([binary, "serve"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, cwd=root)
    try:
        for i in range(50):
            req = {"protocol_version": 5, "request_id": f"bench-{i}", "method": methods[i % 2], "params": {"host": host}}
            line = json.dumps(req).encode() + b"\n"
            start = time.perf_counter_ns()
            if proc is not None:
                proc.stdin.write(line); proc.stdin.flush()
                out = proc.stdout.readline()
            else:
                out = subprocess.check_output([binary, "serve"], input=line, cwd=root, timeout=60)
            samples.append((time.perf_counter_ns() - start) / 1e6)
            _verify(req, json.loads(out))
    finally:
        if proc is not None:
            proc.stdin.close(); proc.wait(timeout=10)
    return {
        "mode": "persistent" if persistent else "cold",
        "requests": len(samples),
        "methods": methods,
        "total_ms": round(sum(samples), 3),
        "p50_ms": round(statistics.median(samples), 3),
        "p95_ms": round(statistics.quantiles(samples, n=100, method="inclusive")[94], 3),
    }


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary")
    p.add_argument("--persistent", action="store_true")
    args = p.parse_args()
    binary = Path(args.binary).resolve(strict=True)
    root = Path(tempfile.gettempdir()) / f"patchhub-rpc-{uuid.uuid4()}"
    root.mkdir()
    try:
        (root / "steam").mkdir()
        host = {"roots": [str(root / "steam")], "state_dir": str(root / "state"),
                "platform": "windows" if os.name == "nt" else "steamos"}
        print(json.dumps(_run(binary, root, host, args.persistent), indent=2))
    finally:
        shutil.rmtree(root)


if __name__ == "__main__":
    main()
