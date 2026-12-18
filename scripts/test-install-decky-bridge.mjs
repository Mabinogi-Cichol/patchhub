import { readFileSync } from 'node:fs';
import { webcrypto } from 'node:crypto';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';

const bridge = readFileSync(new URL('./install-decky.py', import.meta.url), 'utf8').match(/BRIDGE = r"""([\s\S]*?)"""/)[1];
const name = 'PatchHub', tick = () => new Promise(r => setImmediate(r));

function environment() {
  const seen = [], forwarded = [], timers = new Set();
  const settings = { pluginOrder: ['alpha', name, 'beta'], frozenPlugins: [name], hiddenPlugins: [], disabled_plugins: [] };
  const backend = {
    runningCalls: new Map(), eventListeners: new Map(), ws: { readyState: 1 }, sequence: 0,
    addEventListener(e, l) { (this.eventListeners.get(e) ?? this.eventListeners.set(e, new Set()).get(e)).add(l); },
    removeEventListener(e, l) { this.eventListeners.get(e)?.delete(l); },
    emit(e, ...a) { for (const l of this.eventListeners.get(e) || []) l(...a); },
    call(route, ...args) {
      seen.push({ route, args }); const id = ++this.sequence;
      this.runningCalls.set(id, { message: { route, args } });
      return Promise.resolve().then(() => this.dispatch(route, ...args)).finally(() => this.runningCalls.delete(id));
    },
    async dispatch(route, ...args) {
      switch (route) {
        case 'updater/get_version_info': return { current: 'v3.2.9' };
        case 'loader/get_plugins': return [{ name, version: '0.2.0', disabled: false }];
        case 'utilities/get_user_info': return { path: '/home/deck' };
        case 'utilities/settings/get': return [...settings[args[0]]];
        case 'utilities/settings/set': settings[args[0]] = [...args[1]]; return;
        case 'loader/call_plugin_method': return args[1] === 'list_tasks' ? [] : { protocol_version: 5, methods: ['scan', 'get_capabilities'] };
        case 'utilities/install_plugin': this.emit('loader/add_plugin_install_prompt', name, args[2], 'request-actual', args[3], args[4]); return;
        case 'utilities/confirm_plugin_install': case 'utilities/cancel_plugin_install': case 'utilities/uninstall_plugin': return;
        case 'utilities/restart_webhelper': return true;
        default: throw new Error(route);
      }
    },
  };
  const handler = function addPluginInstallPrompt(...a) { forwarded.push(a); }.bind(null);
  backend.addEventListener('loader/add_plugin_install_prompt', handler);
  const loader = { plugins: [{ name, version: '0.2.0', titleView: {} }] };
  const window = { DeckyBackend: backend, DeckyPluginLoader: loader };
  const run = vm.runInNewContext(`(${bridge})`, {
    window, Map, Set, Promise, crypto: webcrypto,
    fetch: async () => ({ ok: true, arrayBuffer: async () => new Uint8Array([1, 2, 3]).buffer }),
    setTimeout: fn => { timers.add(fn); return fn; }, clearTimeout: fn => timers.delete(fn),
  });
  const install = { id: 'job-1', kind: 'install', version: '0.2.0', hash: 'a'.repeat(64), artifact: 'file:///tmp/test.zip', installType: 1, checkTasks: true };
  return { run, backend, loader, window, seen, forwarded, settings, handler, timers, install };
}

async function finished(e) {
  for (let i = 0; i < 20; i++) { await tick(); const r = await e.run('status', { id: e.install.id }); if (r.done) return r; }
  throw new Error('bridge did not settle');
}

test('install prompt confirmation, foreign forwarding, active task cancel and handler restore', async () => {
  const e1 = environment();
  await e1.run('launch', e1.install);
  assert.equal((await finished(e1)).ok, true);
  assert.deepEqual(e1.seen.find(x => x.route === 'utilities/confirm_plugin_install').args, ['request-actual']);
  assert.equal(e1.forwarded.length, 0); assert.equal(e1.timers.size, 0);
  assert.deepEqual([...e1.backend.eventListeners.get('loader/add_plugin_install_prompt')], [e1.handler]);

  const e2 = environment(), d2 = e2.backend.dispatch.bind(e2.backend);
  e2.backend.dispatch = async function (r, ...a) {
    if (r === 'utilities/install_plugin') {
      this.emit('loader/add_plugin_install_prompt', name, '0.2.0', 'bad-h', 'b'.repeat(64), 1);
      this.emit('loader/add_plugin_install_prompt', name, '0.1.0', 'bad-v', 'a'.repeat(64), 1); return;
    }
    return d2(r, ...a);
  };
  await e2.run('launch', e2.install); await tick();
  assert.equal(e2.forwarded.length, 2);
  for (const t of e2.timers) t();
  assert.equal((await finished(e2)).ok, false);
  assert.equal(e2.seen.filter(x => x.route === 'utilities/confirm_plugin_install').length, 0);

  const e3 = environment(), prev3 = e3.backend.call, d3 = e3.backend.dispatch.bind(e3.backend);
  e3.backend.dispatch = async (r, ...a) => r === 'loader/call_plugin_method' ? [{ state: 'running' }] : r === 'utilities/cancel_plugin_install' ? Promise.reject(new Error('cancel_failed')) : d3(r, ...a);
  await e3.run('launch', e3.install);
  assert.equal((await finished(e3)).ok, false);
  assert.equal(e3.backend.call, prev3);
  assert.deepEqual([...e3.backend.eventListeners.get('loader/add_plugin_install_prompt')], [e3.handler]);
});

test('busy lock, settings restore, probe versions, runtime verify, guard and reload_ui', async () => {
  const e1 = environment(), d1 = e1.backend.dispatch.bind(e1.backend); let res1;
  e1.backend.dispatch = async (r, ...a) => r === 'utilities/confirm_plugin_install' ? new Promise(r => { res1 = r; }) : d1(r, ...a);
  await e1.run('launch', e1.install); await tick();
  assert.equal((await e1.run('status', { id: 'job-1' })).busy, true);
  await assert.rejects(e1.run('launch', { ...e1.install, id: 'rb' }), /busy/);
  await assert.rejects(e1.run('forget', { id: 'job-1' }), /busy/);
  await assert.rejects(e1.backend.call('loader/call_plugin_method', name, 'start_install'), /update_in_progress/);
  res1(); assert.equal((await finished(e1)).ok, true);

  const e2 = environment();
  e2.settings.pluginOrder = ['new', 'alpha', 'beta']; e2.settings.hiddenPlugins = ['another']; e2.settings.frozenPlugins = ['new'];
  await e2.run('launch', { id: 'job-1', kind: 'settings', settings: { pluginOrder: ['alpha', name, 'beta'], hiddenPlugins: [name], frozenPlugins: [], disabled_plugins: [] } });
  assert.equal((await finished(e2)).ok, true);
  assert.deepEqual(e2.settings.pluginOrder, ['new', 'alpha', name, 'beta']);
  assert.deepEqual(e2.settings.hiddenPlugins, ['another', name]);

  const e3 = environment(), d3 = e3.backend.dispatch.bind(e3.backend);
  e3.backend.dispatch = async (r, ...a) => r === 'updater/get_version_info' ? { current: 'v3.3.1' } : d3(r, ...a);
  assert.equal((await e3.run('probe', {})).plugins.length, 1);
  e3.backend.dispatch = async (r, ...a) => r === 'updater/get_version_info' ? { current: 'v4.0.0' } : d3(r, ...a);
  await assert.rejects(e3.run('probe', {}), /unsupported_loader_version/);
  e3.backend.ws.readyState = 3; await assert.rejects(e3.run('probe', {}), /unsupported_loader_adapter/);

  const e4 = environment(), hash = Buffer.from(await webcrypto.subtle.digest('SHA-256', new Uint8Array([1, 2, 3]))).toString('hex');
  assert.equal(await e4.run('runtime', { present: true, version: '0.2.0', disabled: false, bundle: hash }), true);
  assert.equal(await e4.run('runtime', { present: true, version: '0.2.0', disabled: false, bundle: null }), true);
  const d4 = e4.backend.dispatch.bind(e4.backend);
  e4.backend.dispatch = async (r, ...a) => r === 'loader/call_plugin_method' && a[1] === 'get_capabilities' ? { protocol_version: 6, methods: ['scan'] } : d4(r, ...a);
  assert.equal(await e4.run('runtime', { present: true, version: '0.2.0', disabled: false, bundle: hash }), true);
  e4.backend.dispatch = async (r, ...a) => r === 'loader/call_plugin_method' && a[1] === 'get_capabilities' ? { protocol_version: 0, methods: [] } : d4(r, ...a);
  await assert.rejects(e4.run('runtime', { present: true, version: '0.2.0', disabled: false, bundle: hash }), /runtime_rpc_failed/);
  e4.backend.dispatch = d4;
  await assert.rejects(e4.run('runtime', { present: true, version: '0.2.0', disabled: false, bundle: '0'.repeat(64) }), /http_hash/);

  const e5 = environment(), prev5 = e5.backend.call;
  e5.backend.runningCalls.set(100, { message: { route: 'loader/call_plugin_method', args: [name, 'claim_app_update_notice'] } });
  await e5.run('acquire', { id: 'tx' }); await e5.run('launch', e5.install); assert.equal((await finished(e5)).ok, true);
  await e5.backend.call('loader/call_plugin_method', name, 'claim_app_update_notice');
  await assert.rejects(e5.backend.call('loader/call_plugin_method', name, 'start_install'), /update_in_progress/);
  await e5.run('forget', { id: 'job-1' }); await e5.run('release', { id: 'tx' });
  assert.equal(e5.backend.call, prev5); assert.equal(e5.window.__patchhubTerminalGuard, undefined);

  assert.equal(await e5.run('reload_ui', {}), true);
  e5.backend.runningCalls.set(101, { message: { route: 'loader/call_plugin_method', args: [name, 'start_install'] } });
  await assert.rejects(e5.run('acquire', { id: 'tx2' }), /pending_plugin_write/);
});
