#!/usr/bin/env python3
"""One command: Devkit upload, loopback source, real Decky UI update and cleanup."""
import argparse, hashlib, json, shlex, socket, subprocess, sys, time, urllib.request, uuid, zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CEF = ROOT / '.agents/skills/decky-deploy-verify/scripts/cef.mjs'


def get(url):
    with urllib.request.urlopen(url, timeout=10) as resp: return json.load(resp)


def package_version(path):
    with zipfile.ZipFile(path) as arc: return json.loads(arc.read('patchhub/package.json'))['version']


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--current-package', type=Path, required=True); p.add_argument('--target-package', type=Path, required=True)
    p.add_argument('--known-hosts', type=Path, required=True); p.add_argument('--devkit-port', type=int, default=32010)
    p.add_argument('--cef-forward-port', type=int, default=18081)
    args = p.parse_args()
    current, target = package_version(args.current_package), package_version(args.target_package)
    sys.path.insert(0, str(ROOT / 'apps/decky/backend'))
    from app_update import newer
    if not newer(target, current): raise ValueError('Target package must be newer than current package')
    device = get(f'http://127.0.0.1:{args.devkit_port}/selected_devkit')
    key = get(f'http://127.0.0.1:{args.devkit_port}/ssh_key_path')['key_path']
    dest = device['login'] + '@' + device['address']
    ssh_args = ['-i', key, '-o', 'BatchMode=yes', '-o', 'StrictHostKeyChecking=yes', '-o', 'UserKnownHostsFile=' + str(args.known_hosts.resolve())]
    session = f"debug-update-{time.strftime('%Y%m%d-%H%M%S')}-{uuid.uuid4().hex[:8]}"
    output = ROOT / '.artifacts' / session; output.mkdir(parents=True)
    ssh = lambda cmd, **kw: subprocess.run(['ssh', *ssh_args, dest, cmd], check=True, **kw)
    home = ssh('printf %s "$HOME"', capture_output=True, text=True).stdout
    stage = home + '/patchhub-validation/' + session
    remote = 'python3 ' + shlex.quote(stage + '/decky_debug_update_device.py')
    service = tunnel = boot = None
    cleaned = staged = False
    events, endpoint = [], f'http://127.0.0.1:{args.cef_forward_port}'
    save = lambda name, val: (output / name).write_text(json.dumps(val, ensure_ascii=False, indent=2), encoding='utf-8')

    def cef(title, expr=None, screenshot=None):
        cmd = ['node', str(CEF), '--endpoint', endpoint, '--target', title]
        if expr: (output / 'expression.js').write_text(expr, encoding='utf-8'); cmd += ['--expression-file', str(output / 'expression.js')]
        if screenshot: cmd += ['--screenshot', str(output / screenshot)]
        return json.loads(subprocess.run(cmd, check=True, capture_output=True, text=True, encoding='utf-8').stdout).get('evaluation', {}).get('result', {}).get('value')

    try:
        ssh('mkdir -p ' + shlex.quote(stage)); staged = True
        (output / 'inputs.json').write_text(json.dumps({k + '.zip': hashlib.sha256(path.read_bytes()).hexdigest() for k, path in [('current', args.current_package), ('target', args.target_package)]}))
        for src, name in [(output / 'inputs.json', 'inputs.json'), (args.current_package, 'current.zip'), (args.target_package, 'target.zip'),
                          (ROOT / 'scripts/install-decky.py', 'install-decky.py'), (ROOT / 'scripts/decky_debug_update_device.py', 'decky_debug_update_device.py')]:
            subprocess.run(['scp', *ssh_args, str(src.resolve()), f'{dest}:{stage}/{name}'], check=True)
        save('session.json', {'device': {k: device.get(k) for k in ('name', 'address', 'login')}, 'current': current, 'target': target, 'stage': stage})
        with (output / 'http.log').open('w') as log:
            service = subprocess.Popen(['ssh', *ssh_args, dest, remote + ' serve'], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log, text=True)
            save('server.json', json.loads(service.stdout.readline()))
            tunnel = subprocess.Popen(['ssh', *ssh_args, '-N', '-o', 'ExitOnForwardFailure=yes', '-L', f'127.0.0.1:{args.cef_forward_port}:127.0.0.1:8080', dest], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)
            while True:
                if tunnel.poll() is not None: raise RuntimeError('CEF SSH tunnel exited')
                try:
                    with socket.create_connection(('127.0.0.1', args.cef_forward_port), timeout=1): break
                except ConnectionRefusedError: time.sleep(.2)
            get(endpoint + '/json/list')
            boot = subprocess.Popen(['ssh', *ssh_args, dest, remote + ' bootstrap'], stdout=(output / 'bootstrap.log').open('w'), stderr=subprocess.STDOUT)
            notice = None
            while boot.poll() is None or notice is None:
                if boot.poll() not in (None, 0): raise RuntimeError('Bootstrap failed; see bootstrap.log')
                for tab in get(endpoint + '/json/list'):
                    if tab['title'] == 'SharedJSContext': continue
                    if probe := cef(tab['title'], f"(()=>{{const t={json.dumps('发现新版 v' + target)};const e=[...document.querySelectorAll('*')].find(e=>e.childElementCount===0&&e.textContent.includes(t));return e?{{text:e.textContent,html:e.parentElement.outerHTML}}:null}})()"):
                        notice = {'title': tab['title'], **probe}; cef(tab['title'], screenshot='native-tips.png'); save('notice.json', notice); break
                if notice and boot.poll() == 0: break
                time.sleep(.2)
            cef(notice['title'], f"(()=>{{const e=[...document.querySelectorAll('*')].find(e=>e.childElementCount===0&&e.textContent.includes({json.dumps('发现新版 v' + target)}));if(!e)throw Error('Native notice disappeared');e.click();return true}})()")
            main_title = next(t['title'] for t in get(endpoint + '/json/list') if 'browserType=4' in t.get('url', ''))
            while not (row := cef(main_title, f"(()=>{{const b=[...document.querySelectorAll('button')].find(b=>b.innerText.includes({json.dumps('更新至 v' + target)}));if(!b)return null;b.scrollIntoView({{block:'center'}});return {{text:b.innerText,timeOrigin:performance.timeOrigin}}}})()")):
                time.sleep(.2)
            save('before-click.json', row); cef(main_title, screenshot='update-ready.png')
            active = cef('SharedJSContext', "(()=>{const b=DeckyBackend;const calls=()=>[...b.runningCalls.values()].filter(r=>r.message?.route==='loader/call_plugin_method'&&r.message.args?.[0]==='PatchHub').map(r=>r.message.args[1]);const before=calls();if(!before.includes('scan'))window.__patchhubDebugScan=b.call('loader/call_plugin_method','PatchHub','scan').then(()=>({completed:true}),e=>({error:String(e)}));return {before,after:calls()}})()")
            save('inflight-before-click.json', active)
            if 'scan' not in active['after']: raise RuntimeError('The device test did not establish an in-flight scan')
            cef(main_title, f"(()=>{{const b=[...document.querySelectorAll('button')].find(b=>b.innerText.includes({json.dumps('更新至 v' + target)}));if(!b||b.disabled)throw Error('Update button unavailable');b.click();return true}})()")
            worker, last = home + '/.cache/patchhub-app-update-debug/result.json', None
            while True:
                state = json.loads(ssh(f'if test -f {shlex.quote(worker)}; then cat {shlex.quote(worker)}; else printf null; fi', capture_output=True, text=True).stdout)
                if not state:
                    label = cef(main_title, "(()=>{const b=[...document.querySelectorAll('button')].find(b=>b.getAttribute('aria-label')?.includes('Steam 客户端'));return b?.innerText})()")
                    if label and label.startswith('更新至'):
                        tips = [t for t in get(endpoint + '/json/list') if t['title'].startswith('notificationtoasts')]
                        save('start-error.json', {'label': label, 'tips': [cef(t['title'], 'document.body.innerText') for t in tips]})
                        raise RuntimeError('Update RPC did not start a worker; see start-error.json')
                    time.sleep(.2); continue
                if state != last:
                    events.append(state); save('progress.json', events); print(json.dumps(state, ensure_ascii=False), flush=True); last = state
                    if state.get('stage') == 'downloading' and 0 < state.get('percent', 0) < 80: cef(main_title, screenshot='http-progress.png')
                if state.get('state') == 'failed': raise RuntimeError('Product updater failed: ' + str(state))
                if state.get('state') == 'completed':
                    if state.get('restart') != 'requested': raise RuntimeError('Steam restart was not requested: ' + str(state))
                    break
                time.sleep(.3)
            before = json.loads(ssh('cat ' + shlex.quote(stage + '/baseline.json'), capture_output=True, text=True).stdout)
            while True:
                if ssh("pgrep -x steam || true", capture_output=True, text=True).stdout.strip() != before['steam_pid']:
                    try:
                        get(endpoint + '/json/list')
                        if cef('SharedJSContext', "(()=>{const p=DeckyPluginLoader?.plugins.filter(p=>p.name==='PatchHub');return {versions:p?.map(p=>p.version)}})()")['versions'] == [target]: break
                    except (OSError, subprocess.CalledProcessError, KeyError): pass
                time.sleep(.5)
            ssh(remote + ' inspect')
            cef('SharedJSContext', "(()=>{DFL.Navigation.Navigate('/patchhub/sources/cache');DFL.Navigation.CloseSideMenus();return true})()")
            main_title = next(t['title'] for t in get(endpoint + '/json/list') if 'browserType=4' in t.get('url', ''))
            while True:
                loaded = cef(main_title, "(()=>({text:document.body.innerText,timeOrigin:performance.timeOrigin}))()")
                if '当前版本 ' + target in loaded['text'] and '正在扫描…' not in loaded['text']:
                    if loaded['timeOrigin'] == row['timeOrigin']: raise RuntimeError('Steam page context did not restart')
                    save('new-frontend.json', loaded)
                    cef(main_title, f"(()=>{{const e=[...document.querySelectorAll('*')].find(e=>e.childElementCount===0&&e.textContent==={json.dumps('当前版本 ' + target)});if(!e)throw Error('New version row missing');e.scrollIntoView({{block:'center'}});return true}})()")
                    cef(main_title, screenshot='new-version.png'); break
                time.sleep(.2)
            if not any(e.get('stage') == 'downloading' and 0 < e.get('percent', 0) < 80 for e in events):
                raise RuntimeError('No intermediate real HTTP percentage observed')
    finally:
        if boot is not None and boot.poll() is None: boot.wait()
        try:
            if boot is not None: ssh(remote + ' clean')
            cleaned = True
        finally:
            if service: service.stdin.close(); service.wait()
            if tunnel: tunnel.terminate(); tunnel.wait()
            if staged: subprocess.run(['scp', *ssh_args, '-r', f'{dest}:{stage}/.', str(output)], check=True)
            if cleaned and staged:
                ssh('python3 -c ' + shlex.quote(f"from pathlib import Path;import shutil;p=Path({stage!r});assert p.resolve().parent==Path.home()/'patchhub-validation' and p.name=={session!r};shutil.rmtree(p);assert not p.exists()"))
            save('cleanup.json', {'remote_staging_removed': cleaned, 'service_stopped': service is None or service.poll() is not None, 'physical_controller': 'not tested'})
    after, before = json.loads((output / 'after.json').read_text(encoding='utf-8')), json.loads((output / 'baseline.json').read_text(encoding='utf-8'))
    if after['boot'] != before['boot'] or after['steam_pid'] == before['steam_pid']: raise RuntimeError('Expected Steam-only restart was not proved')
    print('Complete debug UI update passed. Evidence: ' + str(output))


if __name__ == '__main__': main()
