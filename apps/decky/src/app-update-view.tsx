import { t } from "@patchhub/ui";
export type UpdateExecution = { state: string; stage?: string; error?: string; percent?: number;
  version?: string; restart?: string; restart_error?: string; restart_context?: number };
export const updateExecuting = (execution?: UpdateExecution | null) => ['preparing', 'applying'].includes(execution?.state ?? '');

export function updateProgressLabel(execution: UpdateExecution): string {
  const labels: Record<string, string> = {
    cancelling: t("正在取消任务并收尾", "Canceling tasks and finishing cleanup"), downloading: t("下载中", "Downloading"), validating: t("校验中", "Checking download"), preparing: t("准备安装", "Preparing installation"), backing_up: t("备份中", "Backing up"),
    installing: t("安装中", "Installing"), verifying: t("验证中", "Verifying installation"), recovering: t("恢复中", "Restoring"), cleanup: t("清理中", "Cleaning up"), restarting: t("正在重新加载界面", "Reloading the interface"),
  };
  return `${Math.floor(execution.percent ?? 0)}% · ${labels[execution.stage ?? ''] ?? t("准备更新", "Preparing update")}`;
}
