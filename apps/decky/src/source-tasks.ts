import { t, sourcePhaseLabel, sourceRefreshFailed } from "@patchhub/ui";
import type { MatchGamesResult, MatchUpdateEvent, ProjectInstancesResult, SourceListSnapshot, SourceSubscription, SourceUpdateResult } from "@patchhub/ui";

export type SourceTaskKind = "update_source" | "match_games" | "rematch_game";
export type SourceTaskState = "running" | "cancelling" | "completed" | "failed" | "cancelled";
export type SourceTaskProgress = { phase: string | null; completed: number | null; total: number | null; running: boolean; source_id?: string | null; settings_revision?: number | null };
export type SourceTaskMatch = { appid: number; instance_id: string | null; status: string; candidates: MatchUpdateEvent["candidates"]; diagnostics: MatchUpdateEvent["diagnostics"]; settings_revision?: number | null; source_revisions?: Record<string, number> };
export type SourceTaskSnapshot = { task_id: string; kind: SourceTaskKind; key: string; state: SourceTaskState; instances: string[]; appid: number | null; progress: SourceTaskProgress | null; match_updates: SourceTaskMatch[]; result: SourceUpdateResult | MatchGamesResult | null; error: string | null; error_detail?: string | null; started_at?: number };
export type SourceTaskApi = {
  listSources(): Promise<SourceListSnapshot>; settingsRevision(): Promise<number>;
  updateSource(sourceId: string, force?: boolean): Promise<SourceTaskSnapshot>;
  matchGames(instances: string[] | null, nameHints: string[], forceDetails: boolean): Promise<SourceTaskSnapshot>;
  rematchGame(instance: string | null, appid: number | null, nameHints: string[]): Promise<SourceTaskSnapshot>;
  setInterval(sourceId: string, intervalHours: number): Promise<unknown>;
  projectInstances(instanceIds: string[]): Promise<ProjectInstancesResult>;
  taskStatus(): Promise<SourceTaskSnapshot[]>; cancelTask(taskId: string): Promise<SourceTaskSnapshot>;
};

export const sourceTaskTerminal = (s: SourceTaskState) => s === "completed" || s === "cancelled" || s === "failed";
export const sourceTaskPercent = (t: SourceTaskSnapshot) =>
  !t.progress || t.progress.total == null || t.progress.total <= 0 || t.progress.completed == null ? null : Math.min(100, Math.max(0, t.progress.completed / t.progress.total * 100));
export const sourceTaskLabel = (task: SourceTaskSnapshot) =>
  task.kind === "update_source" ? t("decky.sourceTask.update", { source: task.key }) : task.kind === "match_games" ? t("decky.sourceTask.match") : t("decky.sourceTask.rematch");
export function sourceTaskStatusText(task: SourceTaskSnapshot): string {
  const pct = sourceTaskPercent(task);
  const phase = task.progress?.phase ? sourcePhaseLabel(task.progress.phase) : t("decky.sourceTask.preparing");
  const counts = task.progress?.total != null ? ` ${task.progress.completed ?? 0}/${task.progress.total}` : "";
  return `${sourceTaskLabel(task)} · ${phase}${counts}${pct != null ? ` · ${Math.round(pct)}%` : ""}`;
}
export function sourceTaskTargets(task: SourceTaskSnapshot, instanceId: string, appid: number): boolean {
  if (task.match_updates.some(m => m.appid === appid)) return true;
  if (task.kind === "update_source") return false;
  if (task.kind === "match_games" && !task.instances.length && task.appid == null) return true;
  return task.instances.includes(instanceId) || (task.appid != null && task.appid === appid);
}
export function sourceCardSummary(source: Pick<SourceSubscription, "role" | "status">, task?: SourceTaskSnapshot): { text: string; warning: boolean } | null {
  if (task && !sourceTaskTerminal(task.state)) return { text: task.state === "cancelling" ? t("decky.sourceTask.cancelling") : sourceTaskStatusText(task), warning: false };
  if (sourceRefreshFailed(source.status)) return { text: source.role === "fallback_indexer" ? t("decky.sourceTask.fallbackFailed") : t("decky.sourceTask.updateFailed"), warning: true };
  return null;
}
