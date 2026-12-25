import { t, reason, type Install, type MatchGamesResult, type ProjectInstancesResult, type ScanResult, type SourceSubscription, type SourceUpdateResult, type TransactionRecord } from "@patchhub/ui";
import type { SourceTaskApi, SourceTaskSnapshot } from "./source-tasks";

export type RowDiscovery = NonNullable<Install["discovery"]>;
type Snapshot = { report: ScanResult; transactions: TransactionRecord[] };
type Diagnostics = Array<{ code: string; detail?: string | null; source_id?: string | null }>;
type Message = string | (() => string) | null;
type SessionState = {
  report: ScanResult | null; transactions: TransactionRecord[]; busy: Message; busySince: number | null;
  error: Message; note: Message; installationReadError: Message; sourceReadError: Message;
  errorInstance: string | null; noteInstance: string | null;
  sourceTasks: Record<string, SourceTaskSnapshot>; expandedSources: Record<string, boolean>;
};
const renderMessage = (message: Message) => typeof message === "function" ? message() : message;

function sessionSnapshot(state: SessionState) {
  return {
    ...state,
    // Translate retained task messages when read, including after a language change.
    get busy() { return renderMessage(state.busy); },
    get error() { return renderMessage(state.error); },
    get note() { return renderMessage(state.note); },
    get installationReadError() { return renderMessage(state.installationReadError); },
    get sourceReadError() { return renderMessage(state.sourceReadError); },
  };
}

const ACTIVE_POLL_MS = 1000, IDLE_POLL_MS = 3000;
const sourceTaskTerminal = (s: SourceTaskSnapshot["state"]) => s === "completed" || s === "cancelled" || s === "failed";
const discovery = (status: string, candidates: RowDiscovery["candidates"], diagnostics: Diagnostics): RowDiscovery => ({
  status, candidates, diagnostics: diagnostics.map(e => ({ code: e.code, detail: e.detail ?? null, source_id: e.source_id ?? null })),
});
const olderRevisions = (row: Install, incoming?: RowDiscovery["source_revisions"]) =>
  Object.entries(incoming ?? {}).some(([id, rev]) => rev != null && rev < (row.discovery?.source_revisions?.[id] ?? 0));

function mergeSourceSummaries(previous: SourceSubscription[] | null | undefined, next: SourceSubscription[] | null | undefined) {
  if (!previous || !next) return next;
  const byId = new Map(previous.map(s => [s.id, s]));
  const merged = next.map(s => { const old = byId.get(s.id); return old && old.revision > s.revision ? old : s; });
  return merged.some((s, i) => s !== next[i]) ? merged : next;
}

function retainQueryResults(previous: Install | undefined, next: Install): Install {
  if (!previous || !next.discovery || !["pending", "incomplete", "failed"].includes(next.discovery.status)) return next;
  const active = next.sources == null ? null : new Set(next.sources.filter(s => s.enabled && s.subscribed).map(s => s.id));
  const permitted = (id: string | null | undefined) => active == null || (!!id && active.has(id));
  const candidates = new Map((previous.discovery?.candidates ?? []).filter(c => permitted(c.source_id)).map(c => [c.candidate_id, c]));
  for (const c of next.discovery.candidates) candidates.set(c.candidate_id, c);
  return { ...next, patches: next.patches.length ? next.patches : previous.patches.filter(p => permitted(p.source_id)),
    discovery: { ...next.discovery, candidates: [...candidates.values()] } };
}

function invalidateRowDiscovery(row: Install, sourceId?: string): Install {
  const candidates = sourceId ? (row.discovery?.candidates ?? []).filter(c => c.source_id !== sourceId) : [];
  const patches = row.patches.filter(p => sourceId ? p.source_id !== sourceId : p.source_id == null);
  return { ...row, patches, discovery: discovery("pending", candidates, []) };
}

export function feedbackFor(state: Pick<SessionState, "error" | "note" | "errorInstance" | "noteInstance">, instance: string | null = null) {
  return {
    error: state.errorInstance === null || state.errorInstance === instance ? renderMessage(state.error) : null,
    note: state.noteInstance === null || state.noteInstance === instance ? renderMessage(state.note) : null,
  };
}

export function createManagerSession(readSnapshot: () => Promise<Snapshot>, sourceApi?: SourceTaskApi,
  readInstallationRevision?: () => Promise<{ epoch: string; revision: number }>) {
  let state: SessionState = { report: null, transactions: [], busy: null, busySince: null, error: null, note: null,
    installationReadError: null, sourceReadError: null, errorInstance: null, noteInstance: null, sourceTasks: {}, expandedSources: {} };
  let snapshot = sessionSnapshot(state);
  let attemptedInitialScan = false, pollSubscribers = 0, installationSubscribers = 0, installationRecheck = false;
  let visibilityGeneration = 0, observedSettings = 0, readSequence = 0, sourcesSequence = 0, pendingSources = false;
  let pollTimer: ReturnType<typeof setTimeout> | null = null, installationTimer: ReturnType<typeof setTimeout> | null = null;
  let installationPoll: Promise<void> | null = null, snapshotFlight: Promise<void> | null = null, pendingSourceRead: Promise<void> | null = null;
  let seenInstallation: { epoch: string; revision: number } | null = null;
  const rowSequence = new Map<string, number>(), installationSequence = new Map<string, number>();
  const pendingRows = new Set<string>(), handledSourceTasks = new Set<string>(), seenMatches = new Map<string, number>(), listeners = new Set<() => void>();

  const update = (value: Partial<SessionState>) => {
    if ("error" in value && !("errorInstance" in value)) value = { ...value, errorInstance: null };
    if ("note" in value && !("noteInstance" in value)) value = { ...value, noteInstance: null };
    state = { ...state, ...value };
    snapshot = sessionSnapshot(state);
    listeners.forEach(fn => fn());
  };
  const setFeedback = (value: { error?: Message; note?: Message }, instance: string | null = null) =>
    update({ ...value, ...("error" in value ? { errorInstance: instance } : {}), ...("note" in value ? { noteInstance: instance } : {}) });

  async function work<T>(label: NonNullable<Message>, action: () => Promise<T>, onSuccess: (v: T) => void | Promise<void>, instance: string | null = null) {
    if (state.busy) return;
    update({ busy: label, busySince: Date.now(), error: null, note: null });
    try { await onSuccess(await action()); }
    catch (error) { setFeedback({ error: () => reason(String(error)) }, instance); }
    finally { update({ busy: null, busySince: null }); }
  }

  function mergeProjection(prev: Install | undefined, inc: Install, seq: number, updateInstall = true) {
    const id = inc.game.instance_id;
    const stale = prev && (seq < (rowSequence.get(id) ?? 0) || olderRevisions(prev, inc.discovery?.source_revisions));
    const freshInst = !prev || (updateInstall && seq >= (installationSequence.get(id) ?? 0));
    if (freshInst) installationSequence.set(id, seq);
    if (!stale) rowSequence.set(id, seq);
    const res = stale ? prev : retainQueryResults(prev, inc);
    const patch_installed = prev && !freshInst ? prev.patch_installed : inc.patch_installed;
    return res.patch_installed === patch_installed ? res : { ...res, patch_installed };
  }

  function acceptSnapshot(snapshot: Snapshot, sequence = ++readSequence) {
    if ((snapshot.report.settings_revision ?? 0) < observedSettings) throw new Error("stale_source_settings");
    observedSettings = Math.max(observedSettings, snapshot.report.settings_revision ?? 0);
    const prev = new Map(state.report?.installs.map(r => [r.game.instance_id, r]) ?? []);
    const installs = snapshot.report.installs.map(r => mergeProjection(prev.get(r.game.instance_id), r, sequence));
    const sources = state.report && sourcesSequence > sequence ? state.report.sources
      : mergeSourceSummaries(state.report?.settings_revision === snapshot.report.settings_revision ? state.report?.sources : null, snapshot.report.sources);
    sourcesSequence = Math.max(sourcesSequence, sequence);
    update(installs.some((r, i) => r !== snapshot.report.installs[i]) || sources !== snapshot.report.sources
      ? { ...snapshot, report: { ...snapshot.report, installs, sources } } : snapshot);
  }

  function refresh() {
    if (snapshotFlight || state.busy) return Promise.resolve();
    update({ busy: () => t("decky.session.scanning"), busySince: Date.now(), error: null, note: null });
    const seq = ++readSequence;
    return snapshotFlight = (async () => {
      try { acceptSnapshot(await readSnapshot(), seq); }
      catch (error) { setFeedback({ error: () => t("decky.session.installRefreshFailed", { detail: reason(String(error)) }) }); }
    })().finally(() => { snapshotFlight = null; update({ busy: null, busySince: null }); });
  }

  async function checkInstallation() {
    if (!readInstallationRevision) return;
    if (installationPoll) { installationRecheck = true; return installationPoll; }
    const visible = visibilityGeneration;
    return installationPoll = (async () => {
      try {
        while (installationSubscribers && visible === visibilityGeneration) {
          installationRecheck = false;
          const version = await readInstallationRevision();
          if (!installationSubscribers || visible !== visibilityGeneration) return;
          if (seenInstallation?.epoch === version.epoch && seenInstallation.revision === version.revision && state.report) {
            if (state.installationReadError) update({ installationReadError: null });
            if (installationRecheck) continue;
            return;
          }
          if (snapshotFlight) await snapshotFlight;
          if (!installationSubscribers || visible !== visibilityGeneration) return;
          const seq = ++readSequence;
          snapshotFlight = (async () => {
            const snap = await readSnapshot();
            if (installationSubscribers && visible === visibilityGeneration) acceptSnapshot(snap, seq);
          })().finally(() => { snapshotFlight = null; });
          await snapshotFlight;
          if (!installationSubscribers || visible !== visibilityGeneration) return;
          seenInstallation = version;
          if (state.installationReadError) update({ installationReadError: null });
        }
      } catch (error) {
        if (installationSubscribers && visible === visibilityGeneration) update({ installationReadError: () => t("decky.session.installRefreshFailed", { detail: reason(String(error)) }) });
      }
    })().finally(() => { installationPoll = null; });
  }

  function startInstallationPolling() {
    if (!readInstallationRevision) return () => {};
    if (++installationSubscribers === 1) visibilityGeneration++;
    const visible = visibilityGeneration;
    const tick = async () => {
      if (installationPoll) await installationPoll;
      if (!installationSubscribers || visible !== visibilityGeneration) return;
      await checkInstallation();
      if (installationSubscribers && visible === visibilityGeneration) installationTimer = setTimeout(() => { installationTimer = null; void tick(); }, IDLE_POLL_MS);
    };
    if (installationSubscribers === 1) void tick();
    return () => {
      if (!--installationSubscribers) {
        visibilityGeneration++;
        if (installationTimer) { clearTimeout(installationTimer); installationTimer = null; }
      }
    };
  }

  function advanceSettings(revision: number) {
    observedSettings = revision;
    invalidateDiscovery();
    pendingSources = true;
    for (const row of state.report?.installs ?? []) pendingRows.add(row.game.instance_id);
  }

  function commitSources(snapshot: { settings_revision: number; sources: SourceSubscription[] }, seq = ++readSequence) {
    if (snapshot.settings_revision < observedSettings || seq < sourcesSequence) return false;
    if (snapshot.settings_revision > observedSettings) { advanceSettings(snapshot.settings_revision); pendingSources = false; }
    const sources = mergeSourceSummaries(state.report?.settings_revision === snapshot.settings_revision ? state.report.sources : null, snapshot.sources)!;
    observedSettings = snapshot.settings_revision; sourcesSequence = seq;
    if (state.report) update({ report: { ...state.report, settings_revision: snapshot.settings_revision, sources } });
    return true;
  }

  function commitScriptSource(sources: SourceSubscription[], settingsRevision: number) {
    if (!state.report) return;
    observedSettings = Math.max(observedSettings, settingsRevision);
    pendingSources = true;
    for (const row of state.report.installs) pendingRows.add(row.game.instance_id);
    update({ report: { ...state.report, sources, settings_revision: settingsRevision, installs: state.report.installs.map(r => invalidateRowDiscovery(r)) } });
  }

  function mergeInstances(instances: Install[], seq: number) {
    if (!state.report || !instances.length) return false;
    const byId = new Map(instances.map(i => [i.game.instance_id, i]));
    let stale = false;
    update({ report: { ...state.report, installs: state.report.installs.map(row => {
      const next = byId.get(row.game.instance_id);
      if (!next) return row;
      if (olderRevisions(row, next.discovery?.source_revisions)) stale = true;
      return mergeProjection(row, next, seq, false);
    }) } });
    return stale;
  }

  function mergeMatch(appid: number, status: string, candidates: RowDiscovery["candidates"], diagnostics: Diagnostics,
    revision?: number | null, sourceRevisions?: Record<string, number>, seq = ++readSequence) {
    if (!state.report || (revision != null && revision < observedSettings)) return;
    if (revision != null && revision > observedSettings) advanceSettings(revision);
    update({ report: { ...state.report, installs: state.report.installs.map(row => {
      if (row.game.appid !== appid || seq < (rowSequence.get(row.game.instance_id) ?? 0) || olderRevisions(row, sourceRevisions)) return row;
      rowSequence.set(row.game.instance_id, seq);
      return retainQueryResults(row, { ...row, discovery: { ...discovery(status, candidates, diagnostics), ...(sourceRevisions ? { source_revisions: sourceRevisions } : {}) } });
    }) } });
  }

  async function refreshSources() {
    if (!sourceApi) return;
    const seq = ++readSequence;
    if (!commitSources(await sourceApi.listSources(), seq)) throw new Error("stale_source_settings");
  }

  async function projectRows(instanceIds: string[]) {
    if (!sourceApi || !state.report) return;
    const known = new Set(state.report.installs.map(r => r.game.instance_id));
    const ids = [...new Set(instanceIds)].filter(id => known.has(id));
    if (!ids.length) return;
    const seq = ++readSequence;
    const result: ProjectInstancesResult = await sourceApi.projectInstances(ids);
    if (result.settings_revision == null || result.settings_revision < observedSettings) throw new Error("stale_source_settings");
    if (result.settings_revision > observedSettings) advanceSettings(result.settings_revision);
    observedSettings = Math.max(observedSettings, result.settings_revision);
    if (mergeInstances(result.instances, seq)) throw new Error("stale_source_settings");
    if (typeof result.settings_revision === "number" && state.report && result.settings_revision !== state.report.settings_revision) {
      update({ report: { ...state.report, settings_revision: result.settings_revision } });
    }
  }

  function finishSourceTask(task: SourceTaskSnapshot) {
    if (task.state === "failed") console.error("PatchHub source task failed", task.task_id, task.error, task.error_detail);
    const affected = new Set(task.match_updates.map(m => m.appid));
    if (task.kind === "update_source") {
      pendingSources = true;
      for (const appid of (task.result as SourceUpdateResult | null)?.affected_appids ?? []) affected.add(appid);
    } else if (task.state === "completed") {
      const res = task.result as MatchGamesResult | null;
      for (const m of res?.results ?? []) {
        mergeMatch(m.appid, m.status, m.candidates, m.diagnostics, res?.settings_revision, m.source_revisions);
        affected.add(m.appid);
      }
    }
    for (const row of state.report?.installs ?? []) if (affected.has(row.game.appid)) pendingRows.add(row.game.instance_id);
  }

  function mergeTaskMatches(task: SourceTaskSnapshot) {
    const seen = seenMatches.get(task.task_id) ?? 0;
    if (seen >= task.match_updates.length) return;
    for (const m of task.match_updates.slice(seen)) mergeMatch(m.appid, m.status, m.candidates, m.diagnostics, m.settings_revision, m.source_revisions);
    seenMatches.set(task.task_id, task.match_updates.length);
  }

  async function retrySourceReads() {
    if (!sourceApi || pendingSourceRead) return pendingSourceRead;
    return pendingSourceRead = (async () => {
      let failure: unknown;
      if (pendingSources) {
        pendingSources = false;
        try { await refreshSources(); } catch (e) { pendingSources = true; failure = e; }
      }
      if (pendingRows.size) {
        const ids = [...pendingRows];
        ids.forEach(id => pendingRows.delete(id));
        try { await projectRows(ids); } catch (e) { ids.forEach(id => pendingRows.add(id)); failure ??= e; }
      }
      const sourceReadError = failure == null ? null : () => t("decky.session.sourceRefreshFailed", { detail: reason(String(failure)) });
      if (snapshot.sourceReadError !== renderMessage(sourceReadError)) update({ sourceReadError });
    })().finally(() => { pendingSourceRead = null; });
  }

  async function refreshSourceSettings() {
    if (!sourceApi) return;
    try {
      const rev = await sourceApi.settingsRevision();
      if (rev > observedSettings) advanceSettings(rev);
      pendingSources = true;
      await retrySourceReads();
    } catch (e) { update({ sourceReadError: () => t("decky.session.sourceRefreshFailed", { detail: reason(String(e)) }) }); }
  }

  async function refreshAfterCacheCleanup() {
    if (snapshotFlight) await snapshotFlight;
    const seq = ++readSequence;
    snapshotFlight = (async () => {
      try { acceptSnapshot(await readSnapshot(), seq); }
      catch (e) { update({ sourceReadError: () => t("decky.session.gameRefreshFailed", { detail: reason(String(e)) }) }); }
    })().finally(() => { snapshotFlight = null; });
    await snapshotFlight;
  }

  async function acceptSourceTasks(values: SourceTaskSnapshot[]) {
    const running: Record<string, SourceTaskSnapshot> = {}, finished: SourceTaskSnapshot[] = [];
    for (const v of values) {
      if (sourceTaskTerminal(v.state)) { if (!handledSourceTasks.has(v.task_id)) finished.push(v); }
      else { running[v.task_id] = v; mergeTaskMatches(v); }
    }
    update({ sourceTasks: running });
    for (const task of finished) {
      handledSourceTasks.add(task.task_id); mergeTaskMatches(task); finishSourceTask(task); seenMatches.delete(task.task_id);
    }
  }

  function schedulePoll() {
    if (!sourceApi || pollTimer || pollSubscribers === 0) return;
    const active = Object.values(state.sourceTasks).some(t => !sourceTaskTerminal(t.state));
    pollTimer = setTimeout(() => { pollTimer = null; void pollSourceTasks(); }, active ? ACTIVE_POLL_MS : IDLE_POLL_MS);
  }

  async function pollSourceTasks() {
    if (!sourceApi) return;
    try {
      const rev = await sourceApi.settingsRevision();
      if (rev > observedSettings) advanceSettings(rev);
      const val = await sourceApi.taskStatus();
      await acceptSourceTasks(Array.isArray(val) ? val : [val]);
      await retrySourceReads();
    } catch (e) { update({ sourceReadError: () => t("decky.session.sourceRefreshFailed", { detail: reason(String(e)) }) }); }
    schedulePoll();
  }

  function startSourcePolling() {
    if (!sourceApi) return () => {};
    if (++pollSubscribers === 1) void checkUnrefreshedSources();
    return () => {
      pollSubscribers = Math.max(0, pollSubscribers - 1);
      if (pollSubscribers === 0 && pollTimer) { clearTimeout(pollTimer); pollTimer = null; }
    };
  }

  async function checkUnrefreshedSources() {
    if (!sourceApi) return;
    try {
      await pollSourceTasks();
      const snap = await sourceApi.listSources();
      if (!commitSources(snap)) return;
      for (const s of snap.automatic_updates.on_open) {
        if (!Object.values(state.sourceTasks).some(t => t.kind === "update_source" && t.key === s.source_id && !sourceTaskTerminal(t.state))) {
          await updateSource(s.source_id, s.force);
        }
      }
    } catch (e) { setFeedback({ error: () => t("decky.session.staleCheckFailed", { detail: reason(String(e)) }) }); }
  }

  async function beginSourceTask(scope: string | null, action: () => Promise<SourceTaskSnapshot>) {
    if (!sourceApi) return null;
    setFeedback({ error: null, note: null }, scope);
    try {
      return rememberSourceTask(await action());
    } catch (e) { console.error("PatchHub source task start failed", e); return null; }
  }

  const updateSource = (id: string, force = false) => beginSourceTask(null, () => sourceApi!.updateSource(id, force));
  const matchGames = (instances: string[] | null, hints: string[] = [], forceDetails = false) =>
    beginSourceTask(null, () => sourceApi!.matchGames(instances, hints, forceDetails));
  const rematchGame = (instance: string, _appid: number, hints: string[] = []) =>
    beginSourceTask(instance, () => sourceApi!.rematchGame(instance, null, hints));

  function rememberSourceTask(task: SourceTaskSnapshot) {
    update({ sourceTasks: { ...state.sourceTasks, [task.task_id]: task } });
    schedulePoll();
    return task.task_id;
  }

  async function cancelSourceTask(taskId: string) {
    if (!sourceApi) return;
    try { rememberSourceTask(await sourceApi.cancelTask(taskId)); }
    catch (e) { console.error("PatchHub source task cancellation failed", e); }
  }

  async function setSourceInterval(sourceId: string, intervalHours: number) {
    if (!sourceApi) return;
    try { await sourceApi.setInterval(sourceId, intervalHours); await refreshSourceSettings(); }
    catch (e) { setFeedback({ error: () => reason(String(e)) }); }
  }

  function invalidateDiscovery(sourceId?: string, appid?: number) {
    if (!state.report) return;
    update({ report: { ...state.report, installs: state.report.installs.map(r => (appid != null && r.game.appid !== appid) ? r : invalidateRowDiscovery(r, sourceId)) } });
  }

  return {
    getSnapshot: () => snapshot,
    subscribe(fn: () => void) { listeners.add(fn); return () => { listeners.delete(fn); }; },
    update,
    toggleSourceExpanded: (id: string) => update({ expandedSources: { ...state.expandedSources, [id]: !state.expandedSources[id] } }),
    setFeedback, acceptSnapshot, work, refresh, invalidateDiscovery, commitSources, commitScriptSource, projectRows,
    updateSource, matchGames, rematchGame, cancelSourceTask, setSourceInterval, refreshSources, refreshSourceSettings,
    refreshAfterCacheCleanup, pollSourceTasks, startSourcePolling, startInstallationPolling, checkInstallation,
    ensureSnapshot() {
      if (readInstallationRevision) return checkInstallation();
      if (attemptedInitialScan || state.report || state.busy) return;
      attemptedInitialScan = true;
      return refresh();
    },
  };
}

export const needsRecovery = (tx: TransactionRecord): boolean => tx.can_finalize_interrupted_direct;
