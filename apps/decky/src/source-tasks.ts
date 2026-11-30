import { t } from "@patchhub/ui";
import { sourcePhaseLabel, sourceRefreshFailed } from "@patchhub/ui";
import type { MatchGamesResult, MatchUpdateEvent, ProjectInstancesResult, SourceSubscription, SourceUpdateResult } from "@patchhub/ui";

// Host snapshots for the three v5 source task methods (update_source /
// match_games / rematch_game). Decky has no push channel; the frontend polls
// `source_task_status` and merges these snapshots into the scan rows.
export type SourceTaskKind = "update_source" | "match_games" | "rematch_game";
export type SourceTaskState = "running" | "cancelling" | "completed" | "failed" | "cancelled";

export type SourceTaskProgress = {
  phase: string | null;
  completed: number | null;
  total: number | null;
  running: boolean;
  source_id?: string | null;
  settings_revision?: number | null;
};

export type SourceTaskMatch = {
  appid: number;
  instance_id: string | null;
  status: string;
  candidates: MatchUpdateEvent["candidates"];
  diagnostics: MatchUpdateEvent["diagnostics"];
  settings_revision?: number | null;
};

export type SourceTaskSnapshot = {
  task_id: string;
  kind: SourceTaskKind;
  key: string;
  state: SourceTaskState;
  instances: string[];
  appid: number | null;
  progress: SourceTaskProgress | null;
  matches: Record<string, SourceTaskMatch>;
  result: SourceUpdateResult | MatchGamesResult | null;
  error: string | null;
  error_detail?: string | null;
  started_at?: number;
};

export type SourceTaskApi = {
  listSources(): Promise<SourceSubscription[]>;
  updateSource(sourceId: string, force?: boolean): Promise<SourceTaskSnapshot>;
  matchGames(instances: string[] | null, nameHints: string[], forceDetails: boolean): Promise<SourceTaskSnapshot>;
  rematchGame(instance: string | null, appid: number | null, nameHints: string[]): Promise<SourceTaskSnapshot>;
  setInterval(sourceId: string, intervalHours: number): Promise<unknown>;
  projectInstances(instanceIds: string[]): Promise<ProjectInstancesResult>;
  taskStatus(): Promise<SourceTaskSnapshot[]>;
  cancelTask(taskId: string): Promise<SourceTaskSnapshot>;
};

export const sourceTaskTerminal = (state: SourceTaskState): boolean => ["completed", "cancelled", "failed"].includes(state);

export function sourceTaskPercent(task: SourceTaskSnapshot): number | null {
  const progress = task.progress;
  if (!progress || progress.total == null || progress.total <= 0 || progress.completed == null) return null;
  return Math.min(100, Math.max(0, progress.completed / progress.total * 100));
}

export function sourceTaskLabel(task: SourceTaskSnapshot): string {
  if (task.kind === "update_source") return t("更新来源 {0}", "Update source {0}", task.key);
  if (task.kind === "match_games") return t("匹配游戏补丁", "Match game patches");
  return t("重新匹配此游戏", "Match this game again");
}

export function sourceTaskStatusText(task: SourceTaskSnapshot): string {
  const percent = sourceTaskPercent(task);
  const phase = task.progress?.phase ? sourcePhaseLabel(task.progress.phase) : t("准备中", "Preparing");
  const counts = task.progress?.total != null
    ? ` ${task.progress.completed ?? 0}/${task.progress.total}` : "";
  return `${sourceTaskLabel(task)} · ${phase}${counts}${percent != null ? ` · ${Math.round(percent)}%` : ""}`;
}


/** Whether a match task targets the given instance/AppID row. */
export function sourceTaskTargets(task: SourceTaskSnapshot, instanceId: string, appid: number): boolean {
  if (Object.values(task.matches).some(match => match.appid === appid)) return true;
  if (task.kind === "update_source") return false;
  if (task.kind === "match_games" && !task.instances.length && task.appid == null) return true;
  if (task.instances.includes(instanceId)) return true;
  return task.appid != null && task.appid === appid;
}

/** Summary stays visible when a source card's controls are collapsed. */
export function sourceCardSummary(source: Pick<SourceSubscription, "role" | "status">, task?: SourceTaskSnapshot): { text: string; warning: boolean } | null {
  if (task && !sourceTaskTerminal(task.state)) {
    return { text: task.state === "cancelling" ? t("正在取消更新…", "Canceling update…") : sourceTaskStatusText(task), warning: false };
  }
  if (sourceRefreshFailed(source.status)) {
    return { text: source.role === "fallback_indexer" ? t("最近补查失败", "Last on-demand search failed") : t("最近更新失败", "Last update failed"), warning: true };
  }
  return null;
}
