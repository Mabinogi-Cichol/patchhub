"""Device half of decky-debug-update.py; run only inside its private staging directory."""
import argparse, functools, http.server, importlib.util, json, secrets, shutil, sys, threading, time, zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location('installer', ROOT / 'install-decky.py')
m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m)
PLUGIN, WORKER = m.loader_root() / 'plugins/patchhub', Path.home() / '.cache/patchhub-app-update-debug'


def save(name, value): (ROOT / name).write_text(json.dumps(value, ensure_ascii=False, indent=2), encoding='utf-8')
def rpc(loader, method): return loader.cdp.evaluate("DeckyBackend.call('loader/call_plugin_method','PatchHub'," + json.dumps(method) + ")")


def baseline(loader):
    tasks, sources = rpc(loader, 'list_tasks'), rpc(loader, 'source_task_status')
    m.require(all(t['state'] in m.TERMINAL for t in tasks + sources), 'Active tasks; stop debug deployment')
    m.require(not (Path.home() / '.cache/patchhub-decky-install/journal.json').exists(), 'Product update requires recovery')
    return {'started_at': time.time(), 'probe': loader.call('probe'), 'tasks': tasks, 'sources': sources,
            'transactions': rpc(loader, 'list_transactions'), 'boot': Path('/proc/sys/kernel/random/boot_id').read_text().strip(),
            'steam_pid': m.subprocess.check_output(['pgrep', '-x', 'steam'], text=True).strip()}


def install(loader, archive):
    baseline(loader)
    pkg = {**m.validate_package(archive), 'sha256': m.digest(archive)}
    state = m.State(ROOT, {'jobs': [], 'settings': loader.call('probe')['settings']})
    loader.mutate(state, kind='install', name=m.NAME, artifact=archive.as_uri(), version=pkg['version'], hash=pkg['sha256'], installType=1, checkTasks=True)
    m.Installer(ROOT, PLUGIN, loader).restore_settings(state); m.verify_files(PLUGIN, pkg['files']); loader.verify(ROOT, pkg)
    (ROOT / 'journal.json').unlink()
    return pkg


def serve():
    for name, exp in m.json_read(ROOT / 'inputs.json').items():
        m.require(name in ('current.zip', 'target.zip') and m.digest(ROOT / name) == exp, 'Uploaded ZIP SHA-256 mismatch')
    session = secrets.token_hex(12)
    class Handler(http.server.SimpleHTTPRequestHandler):
        def copyfile(self, src, out):
            while block := src.read(64 * 1024): out.write(block); out.flush(); time.sleep(.05)
        def log_message(self, fmt, *a): print(fmt % a, file=sys.stderr, flush=True)
    srv = http.server.ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(Handler, directory=str(ROOT / 'http')))
    base = f'http://127.0.0.1:{srv.server_port}/{session}'; web = ROOT / 'http' / session; web.mkdir(parents=True)
    for kind in ('current', 'target'):
        with zipfile.ZipFile(ROOT / f'{kind}.zip') as orig, zipfile.ZipFile(ROOT / f'{kind}-debug.zip', 'w') as dbg:
            m.require('patchhub/debug-update-source.json' not in orig.namelist(), 'Input must be a clean package')
            for info in orig.infolist(): dbg.writestr(info, orig.read(info))
            info = zipfile.ZipInfo('patchhub/debug-update-source.json'); info.create_system = 3; info.external_attr = 0o100644 << 16
            dbg.writestr(info, json.dumps({'base_url': base}))
    target = ROOT / 'target-debug.zip'; pkg = m.validate_package(target); tag = 'v' + pkg['version']
    dl = web / 'download' / tag; dl.mkdir(parents=True)
    shutil.copyfile(target, dl / m.ASSET); (dl / 'SHA256SUMS.txt').write_text(f'{m.digest(target)}  {m.ASSET}\n')
    rel = {'id': session, 'tag_name': tag, 'draft': False, 'prerelease': False, 'body': 'Local debug update: real HTTP / production installer',
           'assets': [{'id': i, 'name': n, 'size': (dl / n).stat().st_size, 'digest': 'sha256:' + m.digest(dl / n),
                       'browser_download_url': f'{base}/download/{tag}/{n}'} for i, n in enumerate((m.ASSET, 'SHA256SUMS.txt'))]}
    (web / 'latest').write_text(json.dumps(rel)); (web / 'tags').mkdir(); (web / 'tags' / tag).write_text(json.dumps(rel))
    save('source.json', {'base_url': base, 'release': rel, 'manifest': pkg})
    print(json.dumps({'ready': True, 'base_url': base, 'tag': tag}), flush=True)
    threading.Thread(target=lambda: (sys.stdin.read(), srv.shutdown()), daemon=True).start()
    try: srv.serve_forever()
    finally: srv.server_close()


def main():
    p = argparse.ArgumentParser(description=__doc__); p.add_argument('action', choices=['serve', 'bootstrap', 'inspect', 'clean'])
    action = p.parse_args().action
    m.require(ROOT.parent == Path.home() / 'patchhub-validation' and ROOT.name.startswith('debug-update-'), 'Invalid staging directory')
    if action == 'serve': serve(); return
    loader = m.Loader()
    try:
        if action == 'bootstrap':
            save('baseline.json', baseline(loader))
            m.require((rpc(loader, 'get_app_update_status').get('execution') or {}).get('state') not in ('preparing', 'applying'), 'Previous debug update is active')
            if WORKER.exists(): m.no_links(WORKER); shutil.copytree(WORKER, ROOT / 'previous-debug', dirs_exist_ok=True); shutil.rmtree(WORKER)
            (Path.home() / '.local/share/patchhub/host-v3/app-update-debug.json').unlink(missing_ok=True)
            save('bootstrap.json', install(loader, ROOT / 'current-debug.zip'))
        elif action == 'inspect':
            save('after.json', {**baseline(loader), 'status': rpc(loader, 'get_app_update_status'), 'scan': rpc(loader, 'scan')})
            since = str(int(m.json_read(ROOT / 'baseline.json')['started_at']))
            j = m.subprocess.check_output(['journalctl', '-u', 'plugin_loader', '--since', '@' + since, '--no-pager'], text=True)
            lines = [l for l in j.splitlines() if 'app_update_cancel' in l or 'Installing PatchHub' in l]
            (ROOT / 'cancellation.log').write_text('\n'.join(lines) + '\n', encoding='utf-8')
            m.require(any('app_update_cancel_started' in l and "'scan'" in l for l in lines), 'No real in-flight scan was cancelled')
            end = next(i for i, l in enumerate(lines) if 'app_update_cancel_completed' in l)
            target = m.validate_package(ROOT / 'target.zip')['version']
            m.require(any('Installing PatchHub' in l and 'Version: ' + target in l for l in lines[end + 1:]), 'Loader installed before business cancellation completed')
        else:
            m.require((rpc(loader, 'get_app_update_status').get('execution') or {}).get('state') not in ('preparing', 'applying'), 'Debug worker is still active; preserve staging')
            ver = m.json_read(PLUGIN / 'package.json')['version']
            m.require(ver in {m.validate_package(ROOT / n)['version'] for n in ('current.zip', 'target.zip')}, 'Unexpected running version; preserve staging')
            save('clean-install.json', install(loader, ROOT / 'current.zip'))
            m.require(not (PLUGIN / 'debug-update-source.json').exists(), 'Debug marker survived cleanup')
            (Path.home() / '.local/share/patchhub/host-v3/app-update-debug.json').unlink(missing_ok=True)
            if WORKER.exists():
                m.no_links(WORKER); m.require(WORKER.parent == Path.home() / '.cache' and WORKER.name == 'patchhub-app-update-debug', 'Invalid debug cache')
                shutil.copytree(WORKER, ROOT / 'worker-evidence', dirs_exist_ok=True); shutil.rmtree(WORKER)
            save('clean.json', {'marker_removed': True, 'debug_cache_removed': True, 'probe': loader.call('probe')})
    finally: loader.cdp.close()


if __name__ == '__main__': main()
