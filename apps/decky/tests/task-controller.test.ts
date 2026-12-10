import assert from "node:assert/strict";
import test from "node:test";
import { createTaskController, type TaskApi, type TaskSnapshot } from "../src/task-controller.ts";

const snapshot = (state: TaskSnapshot["state"] = "running"): TaskSnapshot => ({
  task_id: "task-1", kind: "install", state, stage: "downloading", bytes_done: 5, total_bytes: 10,
  files_done: 0, total_files: null, current_file: null, archive_bytes: null, elapsed_seconds: 1,
  speed_bps: 5, eta_seconds: 1, result: null, error: null, instance_id: "game", release_id: "patch", owner: "native",
});
const deferred = <T>() => { let resolve!: (v: T) => void; return { promise: new Promise<T>(r => { resolve = r; }), resolve }; };
const api = (overrides: Partial<TaskApi> = {}): TaskApi => ({
  install: async () => ({ task_id: "task-1" }), status: async () => snapshot(),
  cancel: async () => snapshot("cancelled"), list: async () => [], ...overrides,
});
const tick = (ms = 15) => new Promise(r => setTimeout(r, ms));

test("foreign/historical tasks ignored; single-flight startup cancel and dismount", async () => {
  let cancelled = 0, polled = 0;
  const c1 = createTaskController(api({
    list: async () => [{ ...snapshot(), owner: undefined }, { ...snapshot(), task_id: "r", owner: "remote" }, snapshot("completed")],
    cancel: async () => { cancelled++; return snapshot("cancelled"); },
    status: async () => { polled++; return snapshot(); },
  }), 5, 5);
  await c1.resume(); c1.dismount();
  assert.equal(c1.getSnapshot(), null); assert.equal(cancelled, 0); assert.equal(polled, 0);

  for (const mode of ["dismount", "cancel"] as const) {
    const start = deferred<{ task_id: string }>();
    let c = 0, p = 0;
    const ctrl = createTaskController(api({ install: () => start.promise, cancel: async () => { c++; return snapshot("cancelled"); }, status: async () => { p++; return snapshot(); } }), 5, 5);
    const first = ctrl.startInstall("game", "zip-selection-1", "install", "req-1");
    await assert.rejects(ctrl.startInstall("game", "zip-selection-1", "install", "req-2"), /installer_busy/);
    if (mode === "dismount") ctrl.dismount(); else await ctrl.requestCancel();
    start.resolve({ task_id: "task-1" }); await first; await tick();
    assert.equal(c, 1); assert.equal(p, 0);
    assert.equal(ctrl.getSnapshot()?.state ?? null, mode === "dismount" ? null : "cancelled");
  }
});

test("cancel retry, rollback observation, orphan reconnect and dismount late reply", async () => {
  let polled = 0, cancelled = 0;
  const c1 = createTaskController(api({ status: async () => { polled++; return snapshot(); }, cancel: async () => { cancelled++; throw new Error("offline"); } }), 50, 5);
  await c1.startInstall("game", "zip-selection-1", "install", "req-1"); await tick();
  await c1.requestCancel(); await tick(35);
  assert.equal(polled, 1); assert.ok(cancelled >= 2); assert.equal(c1.getSnapshot()?.state, "cancelling"); c1.dismount();

  const pend = deferred<TaskSnapshot>(); let c2n = 0;
  const c2 = createTaskController(api({ status: () => pend.promise, cancel: async () => { c2n++; return snapshot("cancelled"); } }), 5, 5);
  await c2.startInstall("game", "zip-selection-1", "install", "req-1"); c2.dismount();
  pend.resolve(snapshot("completed")); await tick();
  assert.equal(c2n, 1); assert.equal(c2.getSnapshot()?.state, "cancelling");

  let p3 = 0;
  const c3 = createTaskController(api({ status: async () => snapshot(++p3 >= 2 ? "cancelled" : "running"), cancel: async () => snapshot("rolling_back") }), 5, 5);
  await c3.startInstall("game", "zip-selection-1", "install", "req-1"); await tick();
  await c3.requestCancel(); await tick(25);
  assert.equal(c3.getSnapshot()?.state, "cancelled"); c3.dismount();

  let c4n = 0;
  const c4 = createTaskController(api({ list: async () => [snapshot()], cancel: async () => { c4n++; return snapshot("rolling_back"); }, status: async () => snapshot("cancelled") }), 5, 5);
  await c4.resume(); await tick();
  assert.equal(c4n, 1); assert.equal(c4.getSnapshot()?.state, "cancelled"); c4.dismount();
});

test("operations, manual URL, terminal claim dedup and clear", async () => {
  const calls: unknown[][] = [];
  const ctrl = createTaskController(api({ install: async (...a) => { calls.push(a); return { task_id: "task-1" }; }, status: async () => snapshot("completed"), list: async () => [snapshot("completed")] }));
  for (const [sel, op, req] of [["exe-selection-1", "install", "r1"], ["zip-selection-2", "reinstall", "r2"], ["exe-selection-2", "overwrite", "r3"]] as const) {
    await ctrl.startInstall("game", sel, op, req); await tick(); ctrl.clear();
  }
  const manual = { source_id: "publisher", candidate_id: "c1", url: "https://example.test/d?id=1" };
  await ctrl.startInstall("game", null, "overwrite", "r4", manual); await tick();
  assert.deepEqual(calls[0], ["game", "exe-selection-1", "install", "r1", null]);
  assert.deepEqual(calls[3], ["game", null, "overwrite", "r4", manual]);
  assert.equal(ctrl.claimTerminal(ctrl.getSnapshot()!), true);
  assert.equal(ctrl.claimTerminal(ctrl.getSnapshot()!), false);
  assert.equal(ctrl.claimTerminal({ ...snapshot("completed"), task_id: "other" }), false);
  assert.equal(ctrl.claimTerminal(snapshot("running")), false);
  await ctrl.requestCancel(); ctrl.clear(); await ctrl.resume();
  assert.equal(ctrl.getSnapshot(), null);
});
