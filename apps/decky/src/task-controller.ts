import type { InstallerOutcome, InstallStage, ManualDownloadInput } from "@patchhub/ui";
export type { ManualDownloadInput } from "@patchhub/ui";

export type TaskSnapshot = {
  task_id: string; kind: "install"; state: "running" | "cancelling" | "rolling_back" | "cancelled" | "completed" | "failed";
  stage: InstallStage | "starting"; substage?: "backing_up" | "writing" | "committing" | null;
  bytes_done: number; total_bytes: number | null; files_done: number; total_files: number | null;
  current_file: string | null; archive_bytes: number | null; elapsed_seconds: number; speed_bps: number; eta_seconds: number | null;
  result: InstallerOutcome | null; error: string | null; error_detail?: string | null;
  instance_id?: string; release_id?: string | null; selection_id?: string | null; owner?: "native" | "remote";
};
export type TaskApi = {
  install(instance: string, selection: string | null, operation: "install" | "reinstall" | "overwrite", requestId: string, manualDownload?: ManualDownloadInput | null): Promise<{ task_id: string }>;
  status(id: string): Promise<TaskSnapshot>; cancel(id: string): Promise<TaskSnapshot>; list(): Promise<TaskSnapshot[]>;
};
export const taskIsTerminal = (s: TaskSnapshot["state"]) => s === "cancelled" || s === "completed" || s === "failed";

export function createTaskController(api: TaskApi, pollMs = 750, retryMs = 1500) {
  let current: TaskSnapshot | null = null, timer: ReturnType<typeof setTimeout> | null = null;
  let generation = 0, starting = false, cancelling = false, disposed = false;
  const handled = new Set<string>(), delivered = new Set<string>(), listeners = new Set<() => void>();
  const publish = (v: TaskSnapshot | null) => { current = v; listeners.forEach(fn => fn()); };
  const stopTimer = () => { if (timer) clearTimeout(timer); timer = null; };
  const schedule = (fn: () => void, ms: number) => { stopTimer(); if (!disposed) timer = setTimeout(fn, ms); };

  async function poll(id: string, epoch: number) {
    if (epoch !== generation || disposed || cancelling) return;
    try {
      const v = await api.status(id);
      if (epoch !== generation || disposed || cancelling) return;
      publish(v);
      if (!taskIsTerminal(v.state)) schedule(() => void poll(id, epoch), pollMs);
    } catch { if (epoch === generation && !disposed && !cancelling) schedule(() => void poll(id, epoch), retryMs); }
  }

  async function requestCancel() {
    if (disposed) return;
    if (starting) { cancelling = true; return; }
    const v = current;
    if (!v || taskIsTerminal(v.state) || cancelling) return;
    cancelling = true; stopTimer();
    publish({ ...v, state: v.state === "rolling_back" ? "rolling_back" : "cancelling" });
    const id = v.task_id, epoch = generation;
    const attempt = async () => {
      if (epoch !== generation) return;
      try {
        const res = await api.cancel(id);
        if (epoch !== generation) return;
        publish(res); cancelling = false;
        if (!disposed && !taskIsTerminal(res.state)) schedule(() => void poll(id, epoch), pollMs);
      } catch { if (epoch === generation && !disposed) schedule(() => void attempt(), retryMs); }
    };
    void attempt();
  }

  async function begin(instance: string, release: string | null, selection: string | null, action: () => Promise<{ task_id: string }>) {
    if (starting || (current && !taskIsTerminal(current.state))) throw new Error("installer_busy");
    starting = true; cancelling = false; disposed = false; stopTimer(); publish(null);
    const epoch = ++generation;
    try {
      const v = await action();
      if (epoch !== generation || disposed) { await api.cancel(v.task_id).catch(() => {}); return v.task_id; }
      publish({ task_id: v.task_id, kind: "install", state: "running", stage: "starting", bytes_done: 0, total_bytes: null,
        files_done: 0, total_files: null, current_file: null, archive_bytes: null, elapsed_seconds: 0, speed_bps: 0, eta_seconds: null,
        result: null, error: null, instance_id: instance, release_id: release, selection_id: selection });
      starting = false;
      if (cancelling) { cancelling = false; void requestCancel(); } else void poll(v.task_id, epoch);
      return v.task_id;
    } finally { starting = false; }
  }

  async function resume() {
    if (starting || (!disposed && current && !taskIsTerminal(current.state))) return;
    disposed = false; cancelling = false;
    const epoch = generation, values = await api.list();
    if (epoch !== generation || disposed) return;
    const latest = values.filter(v => v.owner === "native" && !handled.has(v.task_id) && (!taskIsTerminal(v.state) || v.task_id === current?.task_id)).at(-1);
    if (!latest) return;
    publish(latest);
    if (!taskIsTerminal(latest.state)) { ++generation; void requestCancel(); }
  }

  return {
    getSnapshot: () => current,
    isBusy: () => starting || (!!current && !taskIsTerminal(current.state)),
    subscribe(fn: () => void) { listeners.add(fn); return () => { listeners.delete(fn); }; },
    startInstall: (inst: string, sel: string | null, op: "install" | "reinstall" | "overwrite", reqId: string, manual: ManualDownloadInput | null = null) =>
      begin(inst, null, sel, () => api.install(inst, sel, op, reqId, manual)),
    requestCancel, resume,
    claimTerminal(v: TaskSnapshot) {
      if (!taskIsTerminal(v.state) || current?.task_id !== v.task_id || current.state !== v.state) return false;
      const key = `${v.task_id}:${v.state}`;
      if (delivered.has(key)) return false;
      delivered.add(key); return true;
    },
    clear() { if (current && taskIsTerminal(current.state)) { handled.add(current.task_id); publish(null); } },
    dismount() {
      const v = current;
      if (starting) cancelling = true;
      if (v && !taskIsTerminal(v.state)) {
        publish({ ...v, state: v.state === "rolling_back" ? "rolling_back" : "cancelling" });
        void api.cancel(v.task_id).catch(() => {});
      }
      disposed = true; stopTimer(); generation++;
    },
  };
}
