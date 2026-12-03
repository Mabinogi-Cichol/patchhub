import { reason, type Install, type MatchGamesResult, type ProjectInstancesResult, type ScanResult, type SourceSubscription, type SourceUpdateResult, type TransactionRecord } from "@patchhub/ui";
import type { SourceTaskApi, SourceTaskSnapshot } from "./source-tasks";

// Decky has no push channel. `project_instances` replaces the rows a finished
// source task touched; match updates are merged while the task runs.
export type RowDiscovery = NonNullable<Install["discovery"]>;

type Snapshot = { report: ScanResult; transactions: TransactionRecord[] };
type SessionState = {
  report: ScanResult | null;
  transactions: TransactionRecord[];
  busy: string | null;
  busySince: number | null;
  error: string | null;
  note: string | null;
  installationReadError: string | null;
  sourceReadError: string | null;
  errorInstance: string | null;
  noteInstance: string | null;
  sourceTasks: Record<string, SourceTaskSnapshot>;
  expandedSources: Record<string, boolean>;
};

const ACTIVE_POLL_MS = 1000;
const IDLE_POLL_MS = 3000;

// Local copies keep this module's runtime imports free of extension-pinned
// paths; the shared exported forms live in source-tasks.ts.
const sourceTaskTerminal = (state: SourceTaskSnapshot["state"]): boolean => ["completed", "cancelled", "failed"].includes(state);
// update_source re-matches affected games and streams match_update as well.
const sourceTaskMatches = (task: SourceTaskSnapshot) => Object.values(task.matches);

type Diagnostics = Array<{ code: string; detail?: string | null; source_id?: string | null }>;

function discovery(status: string, candidates: RowDiscovery["candidates"], diagnostics: Diagnostics): RowDiscovery {
  return {
    status,
    candidates,
    diagnostics: diagnostics.map(entry => ({ code: entry.code, detail: entry.detail ?? null, source_id: entry.source_id ?? null })),
  };
}
function olderRevisions(row: Install, incoming?: RowDiscovery["source_revisions"]): boolean {
  const current = row.discovery?.source_revisions ?? {};
  return Object.entries(incoming ?? {}).some(([id, revision]) => revision != null && revision < (current[id] ?? 0));
}
function mergeSourceSummaries(previous: SourceSubscription[] | null | undefined, next: SourceSubscription[] | null | undefined) {
  if (!previous || !next) return next;
  const byId = new Map(previous.map(source => [source.id, source]));
  const merged = next.map(source => {
    const old = byId.get(source.id);
    return old && old.revision > source.revision ? old : source;
  });
  return merged.some((source, index) => source !== next[index]) ? merged : next;
}

// Failed queries retain their real status/diagnostics while keeping the last
// usable result on screen. A successful empty result still clears old matches.
function retainQueryResults(previous: Install | undefined, next: Install): Install {
  if (!previous || !next.discovery || !["pending", "incomplete", "failed"].includes(next.discovery.status)) return next;
  const activeSources = next.sources == null ? null
    : new Set(next.sources.filter(source => source.enabled && source.subscribed).map(source => source.id));
  const permitted = (sourceId: string | null | undefined) => activeSources == null || !!sourceId && activeSources.has(sourceId);
  const candidates = new Map((previous.discovery?.candidates ?? []).filter(candidate => permitted(candidate.source_id)).map(candidate => [candidate.candidate_id, candidate]));
  for (const candidate of next.discovery.candidates) candidates.set(candidate.candidate_id, candidate);
  return { ...next, patches: next.patches.length ? next.patches : previous.patches.filter(patch => permitted(patch.source_id)).map(patch => ({ ...patch, detection: { ...patch.detection, status: "unknown" } })),
    discovery: { ...next.discovery, candidates: [...candidates.values()] } };
}

function invalidateRowDiscovery(row: Install, sourceId?: string): Install {
  const candidates = sourceId
    ? (row.discovery?.candidates ?? []).filter(candidate => candidate.source_id !== sourceId) : [];
  const patches = row.patches.filter(patch => sourceId ? patch.source_id !== sourceId : patch.source_id == null);
  return {
    ...row, patches, discovery: discovery("pending", candidates, []),
    installation: {
      ...row.installation,
      source_patch_verified: row.installation.source_patch_verified && patches.some(patch =>
        patch.detection.status === "installed_managed" || patch.detection.status === "installed_external"),
    },
  };
}

export function feedbackFor(state: Pick<SessionState, "error" | "note" | "errorInstance" | "noteInstance">, instance: string | null = null) {
  return {
    error: state.errorInstance === null || state.errorInstance === instance ? state.error : null,
    note: state.noteInstance === null || state.noteInstance === instance ? state.note : null,
  };
}

// Steam menus and route changes can remount the UI. Keep the last scan and
// in-flight operation in the plugin session, rather than in a mounted panel.
export function createManagerSession(readSnapshot: () => Promise<Snapshot>, sourceApi?: SourceTaskApi,
  readInstallationRevision?: () => Promise<{ epoch: string; revision: number }>) {
  let state: SessionState = { report: null, transactions: [], busy: null, busySince: null,
    error: null, note: null, installationReadError: null, sourceReadError: null, errorInstance: null, noteInstance: null, sourceTasks: {}, expandedSources: {} };
  let attemptedInitialScan = false;
  let pollTimer: ReturnType<typeof setTimeout> | null = null;
  let pollSubscribers = 0;
  let installationSubscribers = 0;
  let installationTimer: ReturnType<typeof setTimeout> | null = null;
  let installationPoll: Promise<void> | null = null;
  let installationRecheck = false;
  let visibilityGeneration = 0;
  let seenInstallation: { epoch: string; revision: number } | null = null;
  let snapshotFlight: Promise<void> | null = null;
  let observedSettings = 0;
  let readSequence = 0;
  let sourcesSequence = 0;
  const rowSequence = new Map<string, number>();
  const localArchiveSequence = new Map<string, number>();
  let pendingSources = false;
  const pendingRows = new Set<string>();
  let pendingSourceRead: Promise<void> | null = null;
  const handledSourceTasks = new Set<string>();
  const seenMatches = new Map<string, Map<number, string>>();
  const listeners = new Set<() => void>();
  const update = (value: Partial<SessionState>) => {
    // Unscoped feedback remains global. Scoped async completions carry their
    // original instance even if the user has navigated to another game.
    if ("error" in value && !("errorInstance" in value)) value = { ...value, errorInstance: null };
    if ("note" in value && !("noteInstance" in value)) value = { ...value, noteInstance: null };
    state = { ...state, ...value };
    listeners.forEach(listener => listener());
  };
  function setFeedback(value: { error?: string | null; note?: string | null }, instance: string | null = null) {
    update({ ...value, ...("error" in value ? { errorInstance: instance } : {}), ...("note" in value ? { noteInstance: instance } : {}) });
  }
  async function work<T>(label: string, action: () => Promise<T>, onSuccess: (value: T) => void | Promise<void>, instance: string | null = null) {
    if (state.busy) return;
    update({ busy: label, busySince: Date.now(), error: null, note: null });
    try { await onSuccess(await action()); }
    catch (error) { setFeedback({ error: reason(String(error)) }, instance); }
    finally { update({ busy: null, busySince: null }); }
  }
  function mergeProjection(previous: Install | undefined, incoming: Install, sequence: number) {
    const id = incoming.game.instance_id;
    const sourceStale = previous && (sequence < (rowSequence.get(id) ?? 0)
      || olderRevisions(previous, incoming.discovery?.source_revisions));
    const freshArchive = sequence >= (localArchiveSequence.get(id) ?? 0);
    if (freshArchive) localArchiveSequence.set(id, sequence);
    if (!sourceStale) rowSequence.set(id, sequence);
    const result = sourceStale ? previous : retainQueryResults(previous, incoming);
    const local_archive = freshArchive ? incoming.installation.local_archive : previous?.installation.local_archive ?? null;
    return result.installation.local_archive === local_archive ? result
      : { ...result, installation: { ...result.installation, local_archive } };
  }
  function acceptSnapshot(snapshot: Snapshot, sequence = ++readSequence) {
    if ((snapshot.report.settings_revision ?? 0) < observedSettings) throw new Error("stale_source_settings");
    observedSettings = Math.max(observedSettings, snapshot.report.settings_revision ?? 0);
    const previous = new Map(state.report?.installs.map(row => [row.game.instance_id, row]) ?? []);
    const installs = snapshot.report.installs.map(row => mergeProjection(previous.get(row.game.instance_id), row, sequence));
    const sources = state.report && sourcesSequence > sequence ? state.report.sources
      : mergeSourceSummaries(state.report?.settings_revision === snapshot.report.settings_revision ? state.report?.sources : null, snapshot.report.sources);
    sourcesSequence = Math.max(sourcesSequence, sequence);
    update(installs.some((row, index) => row !== snapshot.report.installs[index]) || sources !== snapshot.report.sources
      ? { ...snapshot, report: { ...snapshot.report, installs, sources } } : snapshot);
  }
  function refresh() {
    if (snapshotFlight || state.busy) return Promise.resolve();
    update({ busy: "正在扫描…", busySince: Date.now(), error: null, note: null });
    const sequence = ++readSequence;
    snapshotFlight = (async () => {
      try { acceptSnapshot(await readSnapshot(), sequence); }
      catch (error) { setFeedback({ error: `刷新安装状态失败：${reason(String(error))}` }); }
    })().finally(() => { snapshotFlight = null; update({ busy: null, busySince: null }); });
    return snapshotFlight;
  }
  async function checkInstallation() {
    if (!readInstallationRevision) return;
    if (installationPoll) { installationRecheck = true; return installationPoll; }
    const visible = visibilityGeneration;
    installationPoll = (async () => {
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
          // A read that started before the observed revision cannot satisfy it.
          if (snapshotFlight) await snapshotFlight;
          if (!installationSubscribers || visible !== visibilityGeneration) return;
          const sequence = ++readSequence;
          snapshotFlight = (async () => {
            const snapshot = await readSnapshot();
            if (installationSubscribers && visible === visibilityGeneration) acceptSnapshot(snapshot, sequence);
          })().finally(() => { snapshotFlight = null; });
          await snapshotFlight;
          if (!installationSubscribers || visible !== visibilityGeneration) return;
          seenInstallation = version;
          if (state.installationReadError) update({ installationReadError: null });
        }
      } catch (error) {
        if (installationSubscribers && visible === visibilityGeneration) update({ installationReadError: `刷新安装状态失败：${reason(String(error))}` });
      }
    })().finally(() => { installationPoll = null; });
    return installationPoll;
  }
  function startInstallationPolling() {
    if (!readInstallationRevision) return () => {};
    installationSubscribers++;
    if (installationSubscribers === 1) visibilityGeneration++;
    const visible = visibilityGeneration;
    const tick = async () => {
      if (installationPoll) await installationPoll;
      if (!installationSubscribers || visible !== visibilityGeneration) return;
      await checkInstallation();
      if (installationSubscribers && visible === visibilityGeneration) installationTimer = setTimeout(() => { installationTimer = null; void tick(); }, IDLE_POLL_MS);
    };
    if (installationSubscribers === 1) void tick();
    return () => {
      installationSubscribers--;
      if (!installationSubscribers) visibilityGeneration++;
      if (!installationSubscribers && installationTimer) { clearTimeout(installationTimer); installationTimer = null; }
    };
  }
  function commitSources(snapshot: { settings_revision: number; sources: SourceSubscription[] }, sequence = ++readSequence) {
    if (snapshot.settings_revision < observedSettings || sequence < sourcesSequence) return false;
    if (snapshot.settings_revision > observedSettings) {
      advanceSettings(snapshot.settings_revision);
      pendingSources = false;
    }
    const sources = mergeSourceSummaries(state.report?.settings_revision === snapshot.settings_revision ? state.report.sources : null, snapshot.sources)!;
    observedSettings = snapshot.settings_revision;
    sourcesSequence = sequence;
    if (state.report) update({ report: { ...state.report, settings_revision: snapshot.settings_revision, sources } });
    return true;
  }
  function commitScriptSource(sources: SourceSubscription[], settingsRevision: number) {
    if (!state.report) return;
    observedSettings = Math.max(observedSettings, settingsRevision);
    pendingSources = true;
    for (const row of state.report.installs) pendingRows.add(row.game.instance_id);
    // A script save changes parser identity / the aggregate fallback set.
    // Remove old source results before projection so pending/failed reads
    // cannot restore them through retainQueryResults.
    update({ report: { ...state.report, sources, settings_revision: settingsRevision,
      installs: state.report.installs.map(row => invalidateRowDiscovery(row)),
    } });
  }
  function mergeInstances(instances: Install[], sequence: number) {
    if (!state.report || !instances.length) return false;
    const byInstance = new Map(instances.map(instance => [instance.game.instance_id, instance]));
    let staleSources = false;
    update({ report: { ...state.report, installs: state.report.installs.map(row => {
      const next = byInstance.get(row.game.instance_id);
      if (!next) return row;
      if (olderRevisions(row, next.discovery?.source_revisions)) staleSources = true;
      return mergeProjection(row, next, sequence);
    }) } });
    return staleSources;
  }
  function mergeMatch(appid: number, status: string, candidates: RowDiscovery["candidates"], diagnostics: Diagnostics, revision?: number | null, sourceRevisions?: Record<string, number>, sequence = ++readSequence) {
    if (!state.report) return;
    if (revision != null && revision < observedSettings) return;
    if (revision != null && revision > observedSettings) advanceSettings(revision);
    update({ report: { ...state.report, installs: state.report.installs.map(row => {
      if (row.game.appid !== appid || sequence < (rowSequence.get(row.game.instance_id) ?? 0) || olderRevisions(row, sourceRevisions)) return row;
      rowSequence.set(row.game.instance_id, sequence);
      return retainQueryResults(row, { ...row, discovery: { ...discovery(status, candidates, diagnostics), ...(sourceRevisions ? { source_revisions: sourceRevisions } : {}) } });
    }) } });
  }
  async function refreshSources() {
    if (!sourceApi) return;
    const sequence = ++readSequence;
    if (!commitSources(await sourceApi.listSources(), sequence)) throw new Error("stale_source_settings");
  }
  async function projectRows(instanceIds: string[]) {
    if (!sourceApi || !state.report) return;
    const known = new Set(state.report.installs.map(row => row.game.instance_id));
    const ids = [...new Set(instanceIds)].filter(instance => known.has(instance));
    if (!ids.length) return;
    const sequence = ++readSequence;
    const result: ProjectInstancesResult = await sourceApi.projectInstances(ids);
    if (result.settings_revision == null || result.settings_revision < observedSettings) throw new Error("stale_source_settings");
    if (result.settings_revision > observedSettings) advanceSettings(result.settings_revision);
    observedSettings = Math.max(observedSettings, result.settings_revision);
    if (mergeInstances(result.instances, sequence)) throw new Error("stale_source_settings");
    if (typeof result.settings_revision === "number" && state.report && result.settings_revision !== state.report.settings_revision) {
      update({ report: { ...state.report, settings_revision: result.settings_revision } });
    }
  }
  function finishSourceTask(task: SourceTaskSnapshot) {
    if (task.state === "failed") {
      console.error("PatchHub source task failed", task.task_id, task.error, task.error_detail);
    }
    const affected = new Set(sourceTaskMatches(task).map(match => match.appid));
    if (task.kind === "update_source") {
      const result = task.result as SourceUpdateResult | null;
      pendingSources = true;
      for (const appid of result?.affected_appids ?? []) affected.add(appid);
    } else if (task.state === "completed") {
      const result = task.result as MatchGamesResult | null;
      for (const match of result?.results ?? []) {
        mergeMatch(match.appid, match.status, match.candidates, match.diagnostics, result?.settings_revision, match.source_revisions);
        affected.add(match.appid);
      }
    }
    for (const row of state.report?.installs ?? []) {
      if (affected.has(row.game.appid)) pendingRows.add(row.game.instance_id);
    }
  }
  function mergeTaskMatches(task: SourceTaskSnapshot) {
    const seen = seenMatches.get(task.task_id) ?? new Map<number, string>();
    for (const match of sourceTaskMatches(task)) {
      const fingerprint = JSON.stringify(match);
      if (seen.get(match.appid) === fingerprint) continue;
      seen.set(match.appid, fingerprint);
      mergeMatch(match.appid, match.status, match.candidates, match.diagnostics, match.settings_revision, match.source_revisions);
    }
    if (seen.size) seenMatches.set(task.task_id, seen);
  }
  async function retrySourceReads() {
    if (!sourceApi || pendingSourceRead) return pendingSourceRead;
    pendingSourceRead = (async () => {
      let failure: unknown;
      if (pendingSources) {
        pendingSources = false;
        try { await refreshSources(); }
        catch (error) { pendingSources = true; failure = error; }
      }
      if (pendingRows.size) {
        const ids = [...pendingRows];
        ids.forEach(id => pendingRows.delete(id));
        try { await projectRows(ids); }
        catch (error) { ids.forEach(id => pendingRows.add(id)); failure ??= error; }
      }
      const sourceReadError = failure == null ? null : `刷新来源状态失败：${reason(String(failure))}`;
      if (state.sourceReadError !== sourceReadError) update({ sourceReadError });
    })().finally(() => { pendingSourceRead = null; });
    return pendingSourceRead;
  }
  async function refreshSourceSettings() {
    if (!sourceApi) return;
    try {
      const revision = await sourceApi.settingsRevision();
      if (revision > observedSettings) advanceSettings(revision);
      pendingSources = true;
      await retrySourceReads();
    } catch (error) { update({ sourceReadError: `刷新来源状态失败：${reason(String(error))}` }); }
  }
  async function refreshAfterCacheCleanup() {
    if (snapshotFlight) await snapshotFlight;
    const sequence = ++readSequence;
    snapshotFlight = (async () => {
      try { acceptSnapshot(await readSnapshot(), sequence); }
      catch (error) { update({ sourceReadError: `刷新游戏状态失败：${reason(String(error))}` }); }
    })().finally(() => { snapshotFlight = null; });
    await snapshotFlight;
  }
  async function acceptSourceTasks(values: SourceTaskSnapshot[]) {
    const running: Record<string, SourceTaskSnapshot> = {};
    const finished: SourceTaskSnapshot[] = [];
    for (const value of values) {
      if (sourceTaskTerminal(value.state)) {
        if (!handledSourceTasks.has(value.task_id)) finished.push(value);
      } else {
        running[value.task_id] = value;
        mergeTaskMatches(value);
      }
    }
    update({ sourceTasks: running });
    for (const task of finished) {
      handledSourceTasks.add(task.task_id);
      mergeTaskMatches(task);
      finishSourceTask(task);
      seenMatches.delete(task.task_id);
    }
  }
  function schedulePoll() {
    if (!sourceApi || pollTimer || pollSubscribers === 0) return;
    const active = Object.values(state.sourceTasks).some(task => !sourceTaskTerminal(task.state));
    pollTimer = setTimeout(() => { pollTimer = null; void pollSourceTasks(); }, active ? ACTIVE_POLL_MS : IDLE_POLL_MS);
  }
  async function pollSourceTasks() {
    if (!sourceApi) return;
    try {
      const revision = await sourceApi.settingsRevision();
      if (revision > observedSettings) advanceSettings(revision);
      const value = await sourceApi.taskStatus();
      await acceptSourceTasks(Array.isArray(value) ? value : [value]);
      await retrySourceReads();
    } catch (error) {
      update({ sourceReadError: `刷新来源状态失败：${reason(String(error))}` });
      // A transient host read failure must not cancel the backend task; the
      // next poll reports its actual state.
    }
    schedulePoll();
  }
  function startSourcePolling() {
    if (!sourceApi) return () => {};
    pollSubscribers += 1;
    if (pollSubscribers === 1) void checkUnrefreshedSources();
    return () => {
      pollSubscribers = Math.max(0, pollSubscribers - 1);
      if (pollSubscribers === 0 && pollTimer) { clearTimeout(pollTimer); pollTimer = null; }
    };
  }
  async function checkUnrefreshedSources() {
    if (!sourceApi) return;
    try {
      // Read active backend tasks first: reopening the UI must reuse an update
      // that is still running. This check runs on opening, never on each poll.
      await pollSourceTasks();
      const snapshot = await sourceApi.listSources();
      if (!commitSources(snapshot)) return;
      for (const source of snapshot.automatic_updates.on_open) {
        if (Object.values(state.sourceTasks).some(task => task.kind === "update_source"
          && task.key === source.source_id && !sourceTaskTerminal(task.state))) continue;
        await updateSource(source.source_id, source.force);
      }
    } catch (error) {
      setFeedback({ error: `检查未更新订阅源失败：${reason(String(error))}` });
    }
  }
  async function beginSourceTask(scope: string | null, action: () => Promise<SourceTaskSnapshot>) {
    if (!sourceApi) return null;
    setFeedback({ error: null, note: null }, scope);
    try {
      const task = await action();
      update({ sourceTasks: { ...state.sourceTasks, [task.task_id]: task } });
      schedulePoll();
      return task.task_id;
    } catch (error) {
      console.error("PatchHub source task start failed", error);
      return null;
    }
  }
  async function updateSource(sourceId: string, force = false) {
    return beginSourceTask(null, () => sourceApi!.updateSource(sourceId, force));
  }
  async function matchGames(instances: string[] | null, nameHints: string[] = [], forceDetails = false) {
    return beginSourceTask(null, () => sourceApi!.matchGames(instances, nameHints, forceDetails));
  }
  async function rematchGame(instance: string, _appid: number, nameHints: string[] = []) {
    return beginSourceTask(instance, () => sourceApi!.rematchGame(instance, null, nameHints));
  }
  async function cancelSourceTask(taskId: string) {
    if (!sourceApi) return;
    try {
      const task = await sourceApi.cancelTask(taskId);
      update({ sourceTasks: { ...state.sourceTasks, [task.task_id]: task } });
      schedulePoll();
    } catch (error) {
      console.error("PatchHub source task cancellation failed", error);
    }
  }
  async function setSourceInterval(sourceId: string, intervalHours: number) {
    if (!sourceApi) return;
    try {
      await sourceApi.setInterval(sourceId, intervalHours);
      await refreshSourceSettings();
    } catch (error) {
      setFeedback({ error: reason(String(error)) });
    }
  }
  function invalidateDiscovery(sourceId?: string, appid?: number) {
    if (!state.report) return;
    update({ report: { ...state.report, installs: state.report.installs.map(row => {
      if (appid != null && row.game.appid !== appid) return row;
      return invalidateRowDiscovery(row, sourceId);
    }) } });
  }
  function advanceSettings(revision: number) {
    observedSettings = revision;
    invalidateDiscovery();
    pendingSources = true;
    for (const row of state.report?.installs ?? []) pendingRows.add(row.game.instance_id);
  }
  return {
    getSnapshot: () => state,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    update,
    toggleSourceExpanded(sourceId: string) {
      update({ expandedSources: { ...state.expandedSources, [sourceId]: !state.expandedSources[sourceId] } });
    },
    setFeedback,
    acceptSnapshot,
    work,
    refresh,
    invalidateDiscovery,
    commitSources,
    commitScriptSource,
    projectRows,
    updateSource,
    matchGames,
    rematchGame,
    cancelSourceTask,
    setSourceInterval,
    refreshSources,
    refreshSourceSettings,
    refreshAfterCacheCleanup,
    pollSourceTasks,
    startSourcePolling,
    startInstallationPolling,
    checkInstallation,
    ensureSnapshot() {
      if (readInstallationRevision) return checkInstallation();
      if (attemptedInitialScan || state.report || state.busy) return;
      attemptedInitialScan = true;
      return refresh();
    },
  };
}

// Match the journal states that the core can repair. A prepared plan has not
// changed files and a committed transaction is an ordinary installed patch.
export function needsRecovery(transaction: TransactionRecord): boolean {
  return transaction.can_finalize_interrupted_direct;
}
