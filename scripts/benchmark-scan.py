"""Measure manifest-only discovery in an isolated synthetic two-library fixture."""
import json, os, statistics, subprocess, sys, tempfile, time
from pathlib import Path

q = lambda v: json.dumps(str(v), ensure_ascii=False)

def main():
    binary = Path(sys.argv[1]).resolve(strict=True)
    parent = Path(sys.argv[2] if len(sys.argv) > 2 else '.local').resolve(strict=True)
    count = 500
    with tempfile.TemporaryDirectory(prefix='steam-scan-benchmark-', dir=parent) as d:
        fixture = Path(d).resolve()
        if fixture.parent != parent: raise ValueError('Fixture must remain inside requested parent')
        libs = [fixture / 'Steam 测试库', fixture / '另一个 Steam 库']
        for lib in libs: (lib / 'steamapps/common').mkdir(parents=True)
        (libs[0] / 'steamapps/libraryfolders.vdf').write_text(
            '"libraryfolders" { ' + ' '.join(f'"{i}" {{ "path" {q(lib)} }}' for i, lib in enumerate(libs)) + ' }', encoding='utf-8')
        for i in range(count):
            appid, lib, name = 1000000 + i, libs[i % 2], f'基准游戏 {i:04d}'
            (lib / 'steamapps/common' / name).mkdir()
            (lib / f'steamapps/appmanifest_{appid}.acf').write_text(
                f'"AppState" {{ "appid" "{appid}" "name" {q(name)} "installdir" {q(name)} "buildid" "1" "StateFlags" "4" }}', encoding='utf-8')
        req = {'protocol_version': 5, 'request_id': 'benchmark', 'method': 'scan',
               'params': {'host': {'roots': [str(libs[0])], 'state_dir': None, 'platform': 'windows' if os.name == 'nt' else 'steamos'}}}
        durations = []
        for _ in range(6):
            t0 = time.perf_counter()
            proc = subprocess.run([str(binary), 'serve'], input=json.dumps(req).encode() + b'\n', capture_output=True, check=True, timeout=120)
            durations.append(time.perf_counter() - t0)
            resp = json.loads(proc.stdout)
            assert resp['protocol_version'] == 5 and resp['request_id'] == 'benchmark' and resp['ok'], resp
            res = resp['result']
            assert not res['diagnostics'] and sorted(r['game']['appid'] for r in res['installs']) == list(range(1000000, 1000000 + count))
            assert len({r['game']['library_path'] for r in res['installs']}) == 2
        print(json.dumps({'protocol_version': 5, 'manifests': count, 'libraries': 2, 'matched_patches': 0, 'platform': sys.platform,
                          'first_run_seconds': durations[0], 'warm_median_seconds': statistics.median(durations[1:]),
                          'warm_max_seconds': max(durations[1:]), 'runs_seconds': durations, 'cold_cache_measured': False}, indent=2))

if __name__ == '__main__': main()
