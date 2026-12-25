import { t } from "@patchhub/ui";
export type UpdateExecution = { state: string; stage?: string; error?: string; percent?: number;
  version?: string; restart?: string; restart_error?: string; restart_context?: number };
export const updateExecuting = (execution?: UpdateExecution | null) => ['preparing', 'applying'].includes(execution?.state ?? '');

export function updateProgressLabel(execution: UpdateExecution): string {
  const labels: Record<string, string> = {
    cancelling: t("decky.updateProgress.cancelling"), downloading: t("decky.updateProgress.downloading"), validating: t("decky.updateProgress.validating"), preparing: t("decky.updateProgress.preparing"), backing_up: t("decky.updateProgress.backingUp"),
    installing: t("decky.updateProgress.installing"), verifying: t("decky.updateProgress.verifying"), recovering: t("decky.updateProgress.recovering"), cleanup: t("decky.updateProgress.cleanup"), restarting: t("decky.updateProgress.restarting"),
  };
  return `${Math.floor(execution.percent ?? 0)}% · ${labels[execution.stage ?? ''] ?? t("decky.updateProgress.pending")}`;
}
