import { t } from "@patchhub/ui";
import type { CacheInventory, CleanupResult } from "@patchhub/ui";
export type { CacheInventory, CleanupResult } from "@patchhub/ui";
export type CacheStatus = CleanupResult;
export type Settings = { schema_version: number; auto_cleanup: boolean; cache: CacheStatus | null };

// One binary-unit formatter shared by progress and cache rows.
export function formatSize(bytes: number) {
  if (!Number.isFinite(bytes)) return "—";
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let n = Math.max(0, bytes), i = 0;
  while (n >= 1024 && i < units.length - 1) { n /= 1024; i++; }
  return `${i ? n.toFixed(1) : Math.round(n)} ${units[i]}`;
}

export function cacheSummary(value: CacheInventory) {
  return `${formatSize(value.total_bytes)}${value.diagnostics.length ? t("（部分路径无法统计）", " (some paths could not be measured)") : ""}`;
}

export function cacheClearNote(result: CleanupResult, label = t("下载缓存", "Download cache")) {
  const removed = formatSize(result.removed_bytes);
  const failures = result.failures?.map(failure => failure.detail || failure.code).filter(Boolean) ?? [];
  const retry = failures.length ? t("失败原因：{0}。可重试清理。", "Reason: {0}. You can retry cleanup.", failures.join(t("；", "; "))) : t("可重试清理。", "You can retry cleanup.");
  switch (result.status) {
    case "completed": return result.performed ? t("已清理 {0} {1}。", "Cleared {0} {1}.", removed, label) : t("当前没有可清理的{0}。", "Nothing to clear in {0}.", label);
    case "partial": return t("已清理 {0} {1}，但部分清理失败。{2}", "Cleared {0} {1}, but some cleanup failed.{2}", removed, label, retry);
    case "failed": return t("清理失败，已清理 {0}。{1}", "Cleanup failed after clearing {0}.{1}", removed, retry);
    case "busy": return t("缓存当前正被安装或恢复任务使用，请稍后重试。", "An installation or recovery task is using this cache. Try again later.");
    case "not_requested": return t("本次未执行缓存清理。", "No cache cleanup was performed.");
  }
}

export function gameCacheClearNote(result: CleanupResult) {
  return cacheClearNote(result, t("本地游戏数据缓存", "Local game data cache"));
}

export function autoCleanupNote(enabled: boolean) {
  return enabled ? t("已开启安装成功后自动清理下载缓存。", "Download cache will now be cleared automatically after a successful installation.") : t("已关闭自动清理，缓存将保留直至手动清理。", "Automatic cleanup is off. Cached files will remain until you clear them manually.");
}

export type { BackupInventory, BackupCleanupResult } from "@patchhub/ui";
import type { BackupInventory, BackupCleanupResult } from "@patchhub/ui";
export function backupSummary(value: BackupInventory) {
  return t("{0} 个文件 · {1}{2}", "{0} files · {1}{2}", value.files, formatSize(value.total_bytes), value.failures.length ? t("（部分路径无法统计）", " (some paths could not be measured)") : "");
}
export function backupClearNote(value: BackupCleanupResult) {
  const deleted = t("已删除 {0} 个备份文件，释放 {1}", "Deleted {0} backup files, freeing {1}", value.removed_files, formatSize(value.removed_bytes));
  const detail = value.failures.map(f => f.detail || f.code).join(t("；", "; "));
  if (value.status === "completed") return value.removed_files ? t("{0}。", "{0}.", deleted) : t("当前没有需要清理的安装备份。", "There are no installation backups to clear.");
  if (value.removed_files === 0 && (value.status === "busy" || value.failures.some(f => f.code === "installer_busy"))) return t("安装任务进行中，请结束后重试。", "An installation is running. Try again when it finishes.");
  return t("{0}；{1}：{2}。可重试清理。", "{0}; {1}: {2}. You can retry cleanup.", deleted, value.status === "partial" ? t("部分清理失败", "Some cleanup failed") : t("清理失败", "Cleanup failed"), detail);
}
