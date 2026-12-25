import { t, type CacheInventory, type CleanupResult, type LocalePreference } from "@patchhub/ui";
export type { CacheInventory, CleanupResult } from "@patchhub/ui";
export type CacheStatus = CleanupResult;
export type Settings = { schema_version: number; auto_cleanup: boolean; cache: CacheStatus | null; locale: LocalePreference };

// One binary-unit formatter shared by progress and cache rows.
export function formatSize(bytes: number) {
  if (!Number.isFinite(bytes)) return "—";
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let n = Math.max(0, bytes), i = 0;
  while (n >= 1024 && i < units.length - 1) { n /= 1024; i++; }
  return `${i ? n.toFixed(1) : Math.round(n)} ${units[i]}`;
}

export function cacheSummary(value: CacheInventory) {
  return `${formatSize(value.total_bytes)}${value.diagnostics.length ? t("decky.cache.partialSize") : ""}`;
}

export function cacheClearNote(result: CleanupResult, label = t("decky.cache.download")) {
  const removed = formatSize(result.removed_bytes);
  const failures = result.failures?.map(failure => failure.detail || failure.code).filter(Boolean) ?? [];
  const retry = failures.length ? t("decky.cache.retryDetail", { detail: failures.join(t("decky.shared.detailSeparator")) }) : t("decky.cache.retry");
  switch (result.status) {
    case "completed": return result.performed ? t("decky.cache.cleared", { size: removed, cache: label }) : t("decky.cache.nothing", { cache: label });
    case "partial": return t("decky.cache.partial", { size: removed, cache: label, retry });
    case "failed": return t("decky.cache.failed", { size: removed, retry });
    case "busy": return t("decky.cache.busy");
    case "not_requested": return t("decky.cache.skipped");
  }
}

export function gameCacheClearNote(result: CleanupResult) {
  return cacheClearNote(result, t("decky.cache.gameData"));
}

export function autoCleanupNote(enabled: boolean) {
  return enabled ? t("decky.cache.autoEnabled") : t("decky.cache.autoDisabled");
}

export type { BackupInventory, BackupCleanupResult } from "@patchhub/ui";
import type { BackupInventory, BackupCleanupResult } from "@patchhub/ui";
export function backupSummary(value: BackupInventory) {
  return t("decky.cache.backupSize", { count: value.files, size: formatSize(value.total_bytes), suffix: value.failures.length ? t("decky.cache.partialSize") : "" });
}
export function backupClearNote(value: BackupCleanupResult) {
  const deleted = t("decky.cache.backupDeleted", { count: value.removed_files, size: formatSize(value.removed_bytes) });
  const detail = value.failures.map(f => f.detail || f.code).join(t("decky.shared.detailSeparator"));
  if (value.status === "completed") return value.removed_files ? t("decky.cache.backupCompleted", { result: deleted }) : t("decky.cache.noBackups");
  if (value.removed_files === 0 && (value.status === "busy" || value.failures.some(f => f.code === "installer_busy"))) return t("decky.cache.installerBusy");
  return t("decky.cache.backupFailed", { deleted, status: value.status === "partial" ? t("decky.cache.partialFailure") : t("decky.cache.failure"), detail });
}
