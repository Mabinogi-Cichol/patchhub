import assert from "node:assert/strict";
import test from "node:test";
import { readFileSync } from "node:fs";
import { setLocale, type GameMatch, type Install, type ProjectInstancesResult, type ScanResult, type SourceSubscription, type SourceUpdateResult, type Transaction } from "@patchhub/ui";

test("retained scan feedback uses the current language", async () => {
  const session = createManagerSession(async () => { throw Error("upstream detail"); });
  setLocale("zh-CN");
  try {
    await session.refresh();
    assert.match(session.getSnapshot().error!, /刷新安装状态失败.*upstream detail/);
    setLocale("en");
    assert.match(session.getSnapshot().error!, /Could not refresh installation status.*upstream detail/);
  } finally {
    setLocale("zh-CN");
  }
});
import { createManagerSession, feedbackFor, needsRecovery } from "../src/session.ts";
import type { SourceTaskApi, SourceTaskSnapshot } from "../src/source-tasks.ts";
import { setListPreferences } from "../src/preferences.ts";

const report: ScanResult = { roots: [], platform: "steamos", installs: [], diagnostics: [] };
const game = (instance: string, appid = 1227890): Install => ({
  game: { instance_id: instance, appid, name: "Summer Memories", library_path: instance, install_path: `${instance}/game`, buildid: null, availability: "installed", kind: "game" },
  patch_installed: false, patches: [], match_status: "no_match",
});
const rowReport = (): ScanResult => ({ ...report, generation: 3, settings_revision: 4, installs: [game("a")] });
const match = (fields: Partial<GameMatch> = {}): GameMatch => ({
  appid: 1227890, instance_id: "a", status: "publisher_match",
  candidates: [{ candidate_id: "candidate-0123456789abcdef01234567", source_id: "patchmoe", source_page: "https://www.patch.moe/",
    game_title: "Summer Memories", patch_title: "补丁", variant: "base", patch_kind: "adult_content", version_identity: "v1",
    format_reported: "zip", format_observed: "zip", capability: "discover_only", match_basis: "appid",
    observed_at: "2026-10-11T00:00:00Z", cache_status: "fresh", fingerprint: "f" }],
  diagnostics: [], source_revisions: {}, ...fields,
});
const task = (fields: Partial<SourceTaskSnapshot> = {}): SourceTaskSnapshot => ({
  task_id: "task-1", kind: "rematch_game", key: "a", state: "running", instances: ["a"], appid: 1227890,
  progress: null, match_updates: [], result: null, error: null, ...fields,
});
const onOpenOf = (sources: SourceSubscription[]) => sources.filter(s => s.enabled && s.role === "publisher" && s.status === "not_refreshed").map(s => ({ source_id: s.id, force: true }));
const flush = () => new Promise(r => setImmediate(r));

function fakeApi(queue: SourceTaskSnapshot[][], overrides: Partial<SourceTaskApi> = {}) {
  const calls = { rematchGame: [] as unknown[][], updateSource: [] as unknown[][], cancelTask: [] as string[],
    projectInstances: [] as string[][], listSources: 0, setInterval: [] as unknown[][] };
  const api: SourceTaskApi = {
    listSources: async () => { calls.listSources++; return { settings_revision: 4, sources: [], automatic_updates: { on_open: [], periodic: [] } }; },
    settingsRevision: async () => 0,
    updateSource: async (...a) => { calls.updateSource.push(a); return task({ kind: "update_source", key: "patchmoe", instances: [], appid: null }); },
    matchGames: async () => task({ kind: "match_games", key: "match" }),
    rematchGame: async (...a) => { assert.notEqual(a[0] === null, a[1] === null); calls.rematchGame.push(a); return task(); },
    setInterval: async (...a) => { calls.setInterval.push(a); return {}; },
    projectInstances: async ids => { calls.projectInstances.push(ids); return { settings_revision: 9, instances: [] }; },
    taskStatus: async () => queue.shift() ?? [],
    cancelTask: async id => { calls.cancelTask.push(id); return task({ state: "cancelling" }); },
    ...overrides,
  };
  return { api, calls };
}

test("opening scheduling fixture, unrefreshed publishers, reopen and read failure", async t => {
  const fixture = JSON.parse(readFileSync(new URL("../../../packages/contracts/fixtures/automatic-source-scheduling.json", import.meta.url), "utf8"));
  const f1 = fakeApi([], {
    listSources: async () => ({ settings_revision: 4, sources: fixture.sources, automatic_updates: { on_open: [...fixture.decky_open, { source_id: "running", force: true }], periodic: fixture.periodic } }),
    taskStatus: async () => fixture.running.map((id: string) => task({ task_id: id, kind: "update_source", key: id })),
    updateSource: async (id, force) => { f1.calls.updateSource.push([id, force]); return task({ task_id: id, kind: "update_source", key: id }); },
  });
  const s1 = createManagerSession(async () => ({ report, transactions: [] }), f1.api);
  const stop1 = s1.startSourcePolling(); t.after(stop1); await flush();
  assert.deepEqual(f1.calls.updateSource.map(([source_id, force]) => ({ source_id, force })), fixture.decky_open);

  const src = (id: string, f: Partial<SourceSubscription> = {}) => ({ id, role: "publisher", enabled: true, status: "not_refreshed", interval_hours: 0, ...f } as SourceSubscription);
  const summaries = [src("builtin"), src("custom", { origin: "added" }), src("disabled", { enabled: false }), src("fallback", { role: "fallback_indexer" }), src("cached", { status: "cached" }), src("busy"), src("failed", { status: "source_refresh_failed" })];
  let reads = 0;
  const f2 = fakeApi([], {
    listSources: async () => { reads++; return { settings_revision: 4, sources: summaries, automatic_updates: { on_open: onOpenOf(summaries), periodic: [] } }; },
    taskStatus: async () => [task({ kind: "update_source", key: "busy" })],
    updateSource: async (...a) => { f2.calls.updateSource.push(a); return task({ task_id: a[0], kind: "update_source", key: a[0], state: "failed" }); },
  });
  const s2 = createManagerSession(async () => ({ report, transactions: [] }), f2.api);
  let stop2 = s2.startSourcePolling(); t.after(() => stop2());
  const stop2b = s2.startSourcePolling(); await flush();
  assert.deepEqual(f2.calls.updateSource, [["builtin", true], ["custom", true]]); assert.equal(reads, 1);
  await s2.pollSourceTasks(); assert.equal(f2.calls.updateSource.length, 2);
  stop2b(); stop2(); stop2 = s2.startSourcePolling(); await flush();
  assert.deepEqual(f2.calls.updateSource.slice(2), [["builtin", true], ["custom", true]]); assert.equal(reads, 2);
  stop2(); summaries[0].status = "source_refreshed"; summaries[1].status = "cached";
  stop2 = s2.startSourcePolling(); await flush(); assert.equal(f2.calls.updateSource.length, 4);

  const s3 = createManagerSession(async () => ({ report, transactions: [] }), fakeApi([], { listSources: async () => { throw Error("offline"); } }).api);
  const stop3 = s3.startSourcePolling(); t.after(stop3); await flush();
  assert.match(s3.getSnapshot().error!, /检查未更新订阅源失败.*offline/);
});

test("script save invalidation, scan reuse, single-flight, failure retry and needsRecovery", async () => {
  const row = { ...game("a"), discovery: match(), patches: [{ source_id: "patchmoe", release_id: "old-dynamic" }, { release_id: "signed" }] as Install["patches"] };
  const initial = { ...rowReport(), installs: [row] };
  let fail = false;
  const s1 = createManagerSession(async () => ({ report: initial, transactions: [] }), fakeApi([], {
    projectInstances: async () => { if (fail) throw Error("projection failed"); return { settings_revision: 10, instances: [{ ...game("a"), discovery: { status: "pending", candidates: [], diagnostics: [] } }] }; },
  }).api);
  await s1.ensureSnapshot();
  s1.commitScriptSource([], 10);
  assert.deepEqual(s1.getSnapshot().report!.installs[0].patches.map(p => p.release_id), ["signed"]);
  await s1.projectRows(["a"]);
  assert.equal(s1.getSnapshot().report!.installs[0].discovery!.candidates.length, 0);
  assert.throws(() => s1.acceptSnapshot({ report: initial, transactions: [] }), /stale_source_settings/);
  s1.commitScriptSource([], 11); fail = true;
  await assert.rejects(s1.projectRows(["a"]), /projection failed/);
  assert.equal(s1.getSnapshot().report!.settings_revision, 11);

  let scans = 0, finish!: (v: { report: ScanResult; transactions: Transaction[] }) => void;
  const s2 = createManagerSession(() => (++scans === 1 ? new Promise(r => { finish = r; }) : Promise.resolve({ report, transactions: [] })));
  const first = s2.ensureSnapshot();
  let cur = s2.getSnapshot(); const u1 = s2.subscribe(() => { cur = s2.getSnapshot(); }); u1();
  let rem = s2.getSnapshot(); const u2 = s2.subscribe(() => { rem = s2.getSnapshot(); });
  await s2.ensureSnapshot(); await s2.refresh();
  let muts = 0; await s2.work("install", async () => { muts++; }, () => {});
  assert.equal(scans, 1); assert.equal(muts, 0); assert.equal(rem.busy, "正在扫描…");
  finish({ report, transactions: [] }); await first;
  assert.equal(rem.report, report); assert.equal(cur.report, null);
  for (const filter of ["all", "installed", "attention", "matched"] as const) { setListPreferences({ filter, query: "g" }); await s2.ensureSnapshot(); }
  assert.equal(scans, 1); await s2.refresh(); assert.equal(scans, 2); u2();

  let fScans = 0;
  const s3 = createManagerSession(async () => { if (++fScans === 1) throw new Error("library_unavailable"); return { report, transactions: [] }; });
  await s3.ensureSnapshot(); assert.match(s3.getSnapshot().error!, /Steam 库不可访问/);
  await s3.ensureSnapshot(); assert.equal(fScans, 1);
  await s3.refresh(); assert.equal(s3.getSnapshot().error, null);

  assert.equal(needsRecovery({ state: "applying", direct: false, can_finalize_interrupted_direct: false } as any), false);
  for (const st of ["backing_up", "backed_up", "applying", "rolling_back", "uninstalling", "needs_recovery"])
    assert.equal(needsRecovery({ state: st, direct: true, can_finalize_interrupted_direct: true } as any), true);
  for (const st of ["planned", "committed", "rolled_back", "uninstalled", "failed"])
    assert.equal(needsRecovery({ state: st, direct: true, can_finalize_interrupted_direct: false } as any), false);
});

test("rematch, update_source, match_games, cancel, interval and query retention", async t => {
  const log = t.mock.method(console, "error", () => {});
  const initial = { ...rowReport(), installs: [game("a"), game("a-dlc", 1227890), game("b", 500)] };
  const projected = { ...game("a"), patches: [{ release_id: "source-patchmoe-1227890" } as Install["patches"][number]], discovery: { status: "publisher_match", candidates: match().candidates, diagnostics: [] } };
  const f1 = fakeApi([[task({ match_updates: [{ appid: 1227890, instance_id: "a", status: "publisher_match", candidates: match().candidates, diagnostics: [] }] })],
    [task({ state: "completed", result: { settings_revision: 4, source_revisions: {}, results: [match(), match({ instance_id: "a-dlc" })] } })], []], {
    projectInstances: async ids => { f1.calls.projectInstances.push(ids); return { settings_revision: 4, instances: [projected] }; },
  });
  const s1 = createManagerSession(async () => ({ report: initial, transactions: [] }), f1.api);
  await s1.refresh();
  assert.equal(await s1.rematchGame("a", 1227890, ["Summer Memories"]), "task-1");
  await s1.pollSourceTasks();
  assert.equal(s1.getSnapshot().report!.installs[1].discovery!.status, "publisher_match");
  assert.equal(s1.getSnapshot().report!.installs[2].discovery, undefined);
  await s1.pollSourceTasks(); await s1.pollSourceTasks();
  assert.deepEqual(f1.calls.projectInstances, [["a", "a-dlc"]]);
  assert.equal(s1.getSnapshot().report!.installs[0].patches[0].release_id, "source-patchmoe-1227890");

  const summaries = [{ id: "patchmoe", name: "patch.moe", enabled: true, interval_hours: 6 }] as unknown as SourceSubscription[];
  const updRes: SourceUpdateResult = { source_id: "patchmoe", settings_revision: 9, status: { checked_at: 20, cached_at: 20, entry_count: 2, code: "source_refreshed" }, revision: 2, complete: true, affected_appids: [1] };
  const runUpd = task({ task_id: "update", kind: "update_source", key: "patchmoe", instances: [], appid: null });
  const f2 = fakeApi([[runUpd], [{ ...runUpd, state: "completed", result: updRes }], []], {
    listSources: async () => { f2.calls.listSources++; return { settings_revision: 4, sources: summaries, automatic_updates: { on_open: [], periodic: [] } }; },
    projectInstances: async ids => { f2.calls.projectInstances.push(ids); return { settings_revision: 9, instances: [game("a", 1)] }; },
  });
  let scans2 = 0;
  const s2 = createManagerSession(async () => { scans2++; return { report: { ...rowReport(), installs: [game("a", 1), game("b", 2)] }, transactions: [] }; }, f2.api);
  await s2.refresh(); await s2.updateSource("patchmoe"); await s2.pollSourceTasks(); await s2.pollSourceTasks();
  assert.deepEqual(f2.calls.projectInstances, [["a"]]); assert.equal(s2.getSnapshot().report!.sources, summaries);
  await s2.setSourceInterval("patchmoe", 24);
  assert.deepEqual(f2.calls.setInterval, [["patchmoe", 24]]); assert.equal(scans2, 1);

  const orig = { ...game("a"), patches: [{ release_id: "prev" }] as Install["patches"], discovery: { status: "publisher_match", candidates: match().candidates, diagnostics: [] } };
  const failM = match({ status: "failed", candidates: [], diagnostics: [{ code: "source_refresh_failed", detail: "offline", source_id: null }] });
  const f3 = fakeApi([[task({ state: "failed", error: "source_refresh_failed", error_detail: "offline" })], [task({ task_id: "t2", match_updates: [{ ...failM }] })],
    [task({ task_id: "t2", state: "completed", result: { settings_revision: 4, source_revisions: {}, results: [failM] } })],
    [task({ task_id: "t3", kind: "match_games", key: "match", instances: [], appid: null, match_updates: [{ appid: 1227890, instance_id: null, status: "no_match", candidates: [], diagnostics: [] }] })],
    [task({ task_id: "t4" })], [task({ task_id: "t4", state: "cancelled" })]], {
    projectInstances: async () => ({ settings_revision: 4, instances: [{ ...game("a"), discovery: { status: "failed", candidates: [], diagnostics: failM.diagnostics } }] }),
  });
  const s3 = createManagerSession(async () => ({ report: { ...rowReport(), installs: [orig] }, transactions: [] }), f3.api);
  await s3.refresh(); await s3.pollSourceTasks();
  assert.equal(feedbackFor(s3.getSnapshot(), "a").error, null);
  assert.match(log.mock.calls.map(c => c.arguments.join(" ")).join("\n"), /source_refresh_failed.*offline/);
  await s3.pollSourceTasks(); await s3.pollSourceTasks();
  assert.equal(s3.getSnapshot().report!.installs[0].patches[0].release_id, "prev");
  await s3.pollSourceTasks();
  assert.deepEqual(s3.getSnapshot().report!.installs[0].discovery!.candidates, []);
  await s3.pollSourceTasks(); await s3.cancelSourceTask("t4");
  assert.equal(s3.getSnapshot().sourceTasks["task-1"].state, "cancelling");
  await s3.pollSourceTasks(); assert.deepEqual(s3.getSnapshot().sourceTasks, {});

  const srcs = [{ id: "patchmoe", enabled: true, subscribed: true }, { id: "retained", enabled: true, subscribed: true }] as Install["sources"];
  const prev = { ...game("a"), sources: srcs, patches: [{ release_id: "old", source_id: "patchmoe" }, { release_id: "keep", source_id: "retained" }] as Install["patches"],
    discovery: { status: "publisher_match", candidates: [match().candidates[0], { ...match().candidates[0], candidate_id: "c2", source_id: "retained" }], diagnostics: [] } };
  for (const chg of [{ enabled: false, subscribed: true }, { enabled: true, subscribed: false }]) {
    const sc = createManagerSession(async () => ({ report, transactions: [] }));
    sc.acceptSnapshot({ report: { ...rowReport(), installs: [prev] }, transactions: [] });
    sc.acceptSnapshot({ report: { ...rowReport(), installs: [{ ...game("a"), sources: [{ ...srcs![0], ...chg }, srcs![1]], discovery: { status: "incomplete", candidates: [], diagnostics: [] } }] }, transactions: [] });
    assert.deepEqual(sc.getSnapshot().report!.installs[0].patches.map(p => p.release_id), ["keep"]);
  }
});

test("scoped feedback, source cards expansion, installation polling and revision races", async t => {
  t.mock.method(console, "error", () => {});
  const s1 = createManagerSession(async () => ({ report, transactions: [] }));
  await s1.ensureSnapshot(); s1.setFeedback({ note: "完成" }, "night");
  assert.equal(feedbackFor(s1.getSnapshot(), "night").note, "完成");
  assert.equal(feedbackFor(s1.getSnapshot(), "cult").note, null);
  await s1.work("preview", async () => { throw new Error("game_not_ready"); }, () => {}, "night");
  assert.ok(feedbackFor(s1.getSnapshot(), "night").error); assert.equal(feedbackFor(s1.getSnapshot(), "cult").error, null);
  await s1.work("scan", async () => { throw new Error("library_unavailable"); }, () => {});
  assert.equal(feedbackFor(s1.getSnapshot(), "cult").error, s1.getSnapshot().error);

  const f2 = fakeApi([[task({ kind: "update_source", key: "patchmoe", instances: [], appid: null })],
    [task({ task_id: "t2", kind: "update_source", key: "patchmoe", instances: [], state: "failed", error_detail: "503" })]]);
  const s2 = createManagerSession(async () => ({ report, transactions: [] }), f2.api);
  s2.acceptSnapshot({ report, transactions: [] });
  s2.toggleSourceExpanded("patchmoe"); s2.toggleSourceExpanded("hgamer");
  await s2.updateSource("patchmoe"); s2.toggleSourceExpanded("patchmoe");
  await s2.pollSourceTasks();
  assert.equal(s2.getSnapshot().expandedSources.patchmoe, false);
  assert.equal(s2.getSnapshot().expandedSources.hgamer, true);
  assert.equal(f2.calls.cancelTask.length, 0);
  await s2.pollSourceTasks(); assert.equal(s2.getSnapshot().error, null);

  let rev = 0, reads = 0, rel!: (v: { report: ScanResult; transactions: Transaction[] }) => void;
  const p1 = new Promise<{ report: ScanResult; transactions: Transaction[] }>(r => { rel = r; });
  const s3 = createManagerSession(async () => (++reads === 1 ? p1 : { report: { ...rowReport(), generation: reads }, transactions: [] }), undefined, async () => ({ epoch: "host", revision: rev }));
  const stop = s3.startInstallationPolling(); await new Promise(r => setTimeout(r, 0));
  rev++; rel({ report: rowReport(), transactions: [] }); await new Promise(r => setTimeout(r, 20));
  assert.equal(reads, 2); assert.equal(s3.getSnapshot().report?.generation, 2); stop();

  let failRev = true;
  const s4 = createManagerSession(async () => ({ report: rowReport(), transactions: [] }), undefined,
    async () => { if (failRev) throw new Error("offline"); return { epoch: "host", revision: 0 }; });
  s4.setFeedback({ note: "完成" }, "a");
  const stop4 = s4.startInstallationPolling(); await new Promise(r => setTimeout(r, 0));
  assert.match(s4.getSnapshot().installationReadError!, /offline/);
  assert.equal(feedbackFor(s4.getSnapshot(), "a").note, "完成");
  failRev = false; await s4.checkInstallation(); assert.equal(s4.getSnapshot().installationReadError, null); stop4();

  let sRev = 4, sReads = 0, rReads = 0, staleRel!: (v: ProjectInstancesResult) => void;
  const staleP = new Promise<ProjectInstancesResult>(r => { staleRel = r; });
  const oldRow = { ...game("a"), patch_installed: true, patches: [{ release_id: "old", source_id: "patchmoe" }] as Install["patches"] };
  const s5 = createManagerSession(async () => ({ report: { ...rowReport(), installs: [oldRow] }, transactions: [] }), fakeApi([], {
    settingsRevision: async () => sRev,
    listSources: async () => { if (++sReads === 1) throw Error("offline"); return { settings_revision: 5, sources: [], automatic_updates: { on_open: [], periodic: [] } }; },
    projectInstances: async () => (++rReads === 1 ? staleP : rReads === 2 ? Promise.reject(Error("rows offline")) : { settings_revision: 5, instances: [game("a")] }),
  }).api);
  await s5.refresh(); const oldRead = s5.projectRows(["a"]); sRev = 5; await s5.pollSourceTasks();
  assert.match(s5.getSnapshot().sourceReadError!, /offline/);
  staleRel({ settings_revision: 4, instances: [oldRow] }); await assert.rejects(oldRead, /stale_source_settings/);
  await s5.pollSourceTasks(); assert.equal(s5.getSnapshot().sourceReadError, null);
  assert.equal(s5.getSnapshot().report!.installs[0].patch_installed, true);

  let cReads = 0, cRel!: (v: { report: ScanResult; transactions: any[] }) => void;
  const cP = new Promise<{ report: ScanResult; transactions: any[] }>(r => { cRel = r; });
  const s6 = createManagerSession(async () => (++cReads === 1 ? cP : { report: { ...rowReport(), generation: 9 }, transactions: [] }));
  const r6 = s6.refresh(); s6.setFeedback({ note: "清理完成" }); const cl6 = s6.refreshAfterCacheCleanup();
  cRel({ report: rowReport(), transactions: [] }); await Promise.all([r6, cl6]);
  assert.equal(cReads, 2); assert.equal(s6.getSnapshot().note, "清理完成");

  let rel7!: (v: { report: ScanResult; transactions: [] }) => void, r7 = 0;
  const p7 = new Promise<{ report: ScanResult; transactions: [] }>(r => { rel7 = r; });
  const s7 = createManagerSession(async () => (++r7 === 1 ? { report: rowReport(), transactions: [] } : p7),
    fakeApi([[task({ match_updates: [{ ...match({ source_revisions: { publisher: 2 } }), settings_revision: 4 }] })]]).api);
  await s7.refresh(); const pend7 = s7.refresh(); await s7.pollSourceTasks();
  rel7({ report: { ...rowReport(), installs: [{ ...game("a"), patch_installed: true, discovery: match({ source_revisions: { publisher: 1 } }) }] }, transactions: [] });
  await pend7;
  assert.equal(s7.getSnapshot().report!.installs[0].discovery!.source_revisions!.publisher, 2);
  assert.equal(s7.getSnapshot().report!.installs[0].patch_installed, true);

  for (const state of ["failed", "cancelled"] as const) {
    const part = task({ kind: "update_source", state, match_updates: [{ ...match(), settings_revision: 4 }] });
    const fp = fakeApi([[part], [part]], { projectInstances: async ids => { fp.calls.projectInstances.push(ids); return { settings_revision: 4, instances: [game("a")] }; } });
    const sp = createManagerSession(async () => ({ report: rowReport(), transactions: [] }), fp.api);
    await sp.refresh(); await sp.pollSourceTasks(); await sp.pollSourceTasks();
    assert.equal(fp.calls.listSources, 1); assert.deepEqual(fp.calls.projectInstances, [["a"]]);
  }
});
