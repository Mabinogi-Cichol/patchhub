import { sourceLoader } from "./source-loader.ts";
import assert from 'node:assert/strict';
import test from 'node:test';
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

const clickEvent = { currentTarget: { ownerDocument: { defaultView: { performance: { timeOrigin: 456 } } } } };
const tick = () => new Promise(r => setImmediate(r));

function mount() {
  const values: any[] = [], controls: any[] = [], timers = new Map(), cleanups: any[] = [], requests: any[] = [], modals: any[] = [], toasts: any[] = [], navigations: string[] = [];
  let hook = 0, first = true;
  const native: Record<string, any> = {
    showModal: (el: any) => { modals.push(el); return { Close() {} }; },
    Navigation: { Navigate(p: string) { navigations.push(p); }, CloseSideMenus() {} },
  };
  for (const name of ['DialogButton', 'Field', 'PanelSection', 'PanelSectionRow']) {
    native[name] = (props: any) => { controls.push({ name, props }); if (name === 'DialogButton') props.ref?.(clickEvent.currentTarget); return React.createElement('div', {}, props.children); };
  }
  const modules: Record<string, any> = {
    '@decky/api': { callable: (method: string) => (...args: any[]) => new Promise((resolve, reject) => requests.push({ method, args, resolve, reject })), toaster: { toast(v: any) { toasts.push(v); } } },
    '@decky/ui': native, './route': { settingsRoutes: { about: '/settings' } },
    './app-update-view': { updateExecuting: (e: any) => ['preparing', 'applying'].includes(e?.state), updateProgressLabel: (e: any) => `${e.percent ?? 0}% · 准备更新` },
    react: { ...React,
      useState(init: any) { const i = hook++; if (!(i in values)) values[i] = init; return [values[i], (v: any) => { values[i] = v; }]; },
      useRef(init: any) { const i = hook++; if (!(i in values)) values[i] = { current: init }; return values[i]; },
      useEffect(eff: any) { if (first) cleanups.push(eff()); },
    },
  };
  const schedule = (fn: any) => { const id = {}; timers.set(id, fn); return id; };
  const exports = sourceLoader(modules, { console, performance: { timeOrigin: 123 },
    setTimeout: schedule, clearTimeout: (id: any) => timers.delete(id), setInterval: schedule, clearInterval: (id: any) => timers.delete(id) })("app-update");
  return {
    render: () => { hook = 0; controls.length = 0; const h = renderToStaticMarkup(React.createElement(exports.AppUpdatePanel)); first = false; return h; },
    button: (label: string) => controls.find(c => c.name === 'DialogButton' && c.props.children?.props?.children === label)!.props,
    requests, timers, modals, toasts, navigations, exports, cleanup: () => cleanups.forEach(fn => fn?.()),
  };
}

test('inline update progress, notifications, context reload and retry', async () => {
  const u1 = mount(); u1.render();
  assert.equal(u1.button('检查更新').style.width, '100%');
  u1.requests.shift().resolve({ state: 'available', current: '0.4.0', tag: 'v0.5.0' }); await tick();
  assert.doesNotMatch(u1.render(), /发布时间|稍后|跳过|查看更新进度/);
  u1.button('更新至 v0.5.0').onClick(clickEvent); u1.button('更新至 v0.5.0').onClick(clickEvent);
  assert.equal(u1.requests.length, 1); assert.match(u1.render(), /0%/);
  const start = u1.requests.shift(); assert.deepEqual([start.method, start.args], ['start_app_update', ['v0.5.0', 456]]);
  start.resolve({ state: 'available', execution: { state: 'preparing', percent: 32 } }); await tick();
  assert.match(u1.render(), /32%/); assert.equal(u1.modals.length, 0);
  const [id1, t1] = [...u1.timers.entries()][0]; u1.timers.delete(id1); void t1();
  u1.requests.shift().reject(new Error('reload')); await tick();
  assert.match(u1.render(), /32%/); u1.cleanup(); assert.equal(u1.timers.size, 0);

  const u2 = mount(); const stop2 = u2.exports.startAppUpdateNotifications();
  u2.requests.shift().resolve({ state: 'available', tag: 'v0.6.0' }); await tick();
  u2.requests.shift().resolve({ state: 'available', tag: 'v0.6.0' }); await tick();
  assert.equal(u2.toasts[0].title, '发现新版 v0.6.0');
  u2.toasts[0].onClick(clickEvent); assert.deepEqual(u2.navigations, ['/settings']); stop2();

  const u3 = mount(); const stop3 = u3.exports.startAppUpdateNotifications();
  stop3(); u3.requests.shift().resolve({ state: 'available' }); await tick();
  assert.equal(u3.toasts.length, 0); assert.equal(u3.timers.size, 0);

  const u4 = mount(); u4.render();
  u4.requests.shift().resolve({ state: 'idle', execution: { state: 'completed', restart: 'requested', restart_context: 456 } }); await tick();
  assert.match(u4.render(), /正在重新加载界面/);
  const [id4, t4] = [...u4.timers.entries()][0]; u4.timers.delete(id4); void t4();
  u4.requests.shift().resolve({ state: 'idle', execution: { state: 'completed', restart: 'requested', restart_context: 123 } }); await tick();
  assert.doesNotMatch(u4.render(), /正在重新加载/); u4.cleanup();

  const u5 = mount(); u5.render();
  u5.requests.shift().resolve({ state: 'idle', execution: { state: 'completed', restart: 'failed', restart_error: 'fixture' } }); await tick();
  u5.render(); u5.button('重新加载界面').onClick(clickEvent);
  assert.deepEqual([u5.requests[0].method, u5.requests[0].args], ['restart_app_update_client', [456]]); u5.cleanup();
});
