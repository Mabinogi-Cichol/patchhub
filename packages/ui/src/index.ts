import { t } from "./i18n.ts";
export * from "./i18n.ts";

// Wire DTOs are generated from the Rust protocol/core types.
import type { ActionBlocker, InstallerOutcome, PatchMatch, InstanceProjection, ScanReport, SourceCandidate, SourceSummary } from "../../contracts/generated/protocol";
export type { ManualDownloadInput, SourceListSnapshot, TransactionRecord } from "../../contracts/generated/protocol";
export type { ActionBlockerCode, ActionBlocker, ActionAvailability, PatchActions, SourceCandidate, DiscoveryDiagnostic, GameDiscovery, GameInstall, DiscoveryResult, GameMatch, GameMatchStatus, MatchGamesResult, MatchProgressEvent, MatchUpdateEvent, ProjectInstancesResult, SetSourceIntervalResult, SourceMatch, SourceProgressEvent, SourceRole, SourceStatus, SourceUpdateEvent, SourceUpdateResult, Transaction, InstallerOutcome, CacheInventory, BackupInventory, BackupCleanupResult, CleanupResult, InstallStage, DomainError } from "../../contracts/generated/protocol";
export type { PatchMatch as Patch, InstanceProjection as Install, SourceSummary as SourceSubscription, GameSourceSummary as GameSourceSubscription, PreviewReport as Preview, ProposedChange as Change } from "../../contracts/generated/protocol";
type Patch = PatchMatch;
type Install = InstanceProjection;
// Only host scan lifecycle metadata is added to the generated projection.
export type ScanResult = ScanReport & { generation?: number; scan_progress?: { completed: number; total: number; running: boolean } };
export type DisplayPatch = { kind: "installable"; key: string; patch: Patch; choices: Patch[] } | { kind: "discovery"; key: string; candidate: SourceCandidate };

export function candidateMatched(candidate: SourceCandidate): boolean {
  return ["appid", "verified_alias", "official_title"].includes(candidate.match_basis ?? "");
}
export function displayPatches(row: Install): DisplayPatch[] {
  const discovery: DisplayPatch[] = (row.discovery?.candidates ?? [])
    .filter(candidate => !row.patches.some(patch => patch.candidate_id === candidate.candidate_id))
    .map(candidate => ({ kind: "discovery", key: candidate.candidate_id, candidate }));
  const patches = row.patches.filter(patch => patch.compatibility === "manual_selection_required" || patch.actions.overwrite.available
    || !row.patches.some(other => other.candidate_id === patch.candidate_id && other.compatibility === "manual_selection_required" && other.actions.overwrite.available)).sort((a, b) => {
    const variant = (p: Patch) => row.discovery?.candidates.find(c => c.candidate_id === p.candidate_id)?.variant;
    const rank = (p: Patch) => variant(p) === "base" ? 0 : variant(p) === "unknown" ? 1 : 2;
    return rank(a) - rank(b);
  });
  const groups = new Map<string, Patch[]>();
  const choicesForDisplay = patches.filter(p => p.compatibility !== "manual_selection_required" || !p.download_url
    || !patches.some(other => other.candidate_id === p.candidate_id && other.compatibility !== "manual_selection_required" && other.actions.overwrite.available && other.download_url === p.download_url));
  for (const patch of choicesForDisplay) {
    const key = patch.candidate_id ? `candidate:${patch.source_id ?? ""}:${patch.candidate_id}` : patch.selection_id ?? patch.release_id;
    const choices = groups.get(key) ?? []; choices.push(patch); groups.set(key, choices);
  }
  return [...Array.from(groups, ([key, choices]) => {
    const patch = choices[0];
    const title = row.discovery?.candidates.find(c => c.candidate_id === patch.candidate_id)?.patch_title;
    return { kind: "installable" as const, key, patch: title ? { ...patch, name: title } : patch, choices };
  }), ...discovery];
}
export function hasMatchedPatch(row: Install): boolean {
  return row.patches.length > 0 || !!row.discovery?.candidates.some(candidateMatched);
}

export function installSummary(row: Install, scanning = false): string {
  if (row.patch_installed) return t("codes.summary.installed");
  if (row.patches.some(p => p.actions.automatic.available)) return t("codes.summary.available");
  if (row.patches.length || row.discovery?.candidates.length) return t("codes.summary.source_found");
  if (scanning) return t("codes.summary.scanning");
  return t("codes.summary.empty");
}

export type Filter = "all" | "matched" | "installed" | "attention";

export function gameDisplayName(game: Install["game"]): string {
  return game.localized_name?.trim() || game.name;
}

export function needsAttention(row: Install): boolean {
  return row.game.availability !== "installed" || row.patches.some(p => p.blockers.length > 0);
}

export function filterInstalls(rows: Install[], filter: Filter, query: string): Install[] {
  const search = query.trim().toLocaleLowerCase();
  return rows.filter(row => {
    if (search && !`${row.game.name} ${row.game.localized_name ?? ""} ${row.game.appid}`.toLocaleLowerCase().includes(search)) return false;
    if (filter === "matched") return hasMatchedPatch(row);
    if (filter === "installed") return row.patch_installed;
    if (filter === "attention") return needsAttention(row);
    return true;
  });
}

export function reason(code: string): string {
  // Display-only normalization of host exception labels; never used as protocol authority.
  const normalized = code.replace(/^(Error|RuntimeError|ValueError):\s*/, "");
  if (normalized.startsWith("exe_lua_call_unsupported:")) return t("codes.reason_pattern.exe_lua_call_unsupported");
  if (normalized.startsWith("exe_lua_control_flow_unsupported:")) return t("codes.reason_pattern.exe_lua_control_flow_unsupported");
  if (/^discovery_http_\d{3}$/.test(normalized)) return t("codes.reason_pattern.discovery_http_status", { status: normalized.slice(-3) });
  const key = `codes.reason.${normalized}`;
  const label = t(key);
  return label === key ? normalized : label;
}

export function workflowState(value: string): string {
  const key = `codes.workflow.${value}`;
  const label = t(key);
  return label === key ? value : label;
}

/** Input choice uses authoritative dynamic-selection snapshot facts. */
export function primaryInstallAction(patch: Patch | null | undefined) {
  const primary = patch?.actions.primary;
  const input = primary?.input === "automatic" ? "automatic" : "unavailable";
  const available = !!patch && input === "automatic" && patch.actions.automatic.available;
  return { operation: primary?.operation ?? "overwrite", label: primary?.label ?? "install", input, available };
}
export function installInput(patch: Patch | null | undefined): string | null {
  return patch?.actions.primary.input === "automatic" && patch.actions.automatic.available ? "" : null;
}
export function actionBlockers(patch: Patch | null | undefined): ActionBlocker[] {
  if (!patch) return [];
  const input = patch.actions.primary.input;
  const selected = input === "automatic" ? patch.actions.automatic.blockers : patch.actions.overwrite.blockers;
  const seen = new Set<string>();
  return selected.filter(blocker => { const key = `${blocker.code}\0${blocker.detail ?? ""}`;
    if (seen.has(key)) return false; seen.add(key); return true; });
}
export function progressPercent(done: number, total: number | null | undefined): number | null {
  if (total == null || !Number.isFinite(total) || total <= 0 || !Number.isFinite(done)) return null;
  return Math.min(100, Math.max(0, done / total * 100));
}
export function progressStageLabel(stage: string, substage?: string | null): string {
  const key = `codes.progress.${substage ?? stage}`;
  const label = t(key);
  return label === key ? stage : label;
}
export function safeSourceUrl(value: string): boolean {
  try { const url = new URL(value);
    if (url.protocol !== "https:" || url.username || url.password || (url.port && url.port !== "443")) return false;
    const host = url.hostname.toLowerCase();
    if (host.endsWith(".")) return false;
    return host.includes(".") && host !== "localhost" && !host.endsWith(".localhost") && !host.endsWith(".local") && !host.includes(":") && !/^\d+\.\d+\.\d+\.\d+$/.test(host);
  } catch { return false; }
}
export function sourceRefreshFailed(status: string | null | undefined): boolean {
  return ["failed", "source_refresh_failed", "source_offline_cached"].includes(status ?? "") || /^discovery_http_\d{3}$/.test(status ?? "");
}
export function sourceQueryComplete(status: string | null | undefined): boolean {
  return ["complete", "empty", "cache_complete", "publisher_match", "fallback_match", "no_match"].includes(status ?? "");
}
/** New invocation outcomes use core disposition; historical transaction display is separate. */
export function installationResult(outcome: InstallerOutcome, overwrite = false): string {
  if (outcome.disposition === "completed") {
    const message = t(outcome.direct ? "codes.installation.direct" : overwrite ? "codes.installation.overwrite" : "codes.installation.completed");
    return outcome.error ? t("codes.installation.completed_with_notice", { message, error: outcome.error }) : message;
  }
  if (outcome.recovery?.required) return t("codes.installation.historical_recovery");
  if (outcome.disposition === "cancelled") return outcome.cause?.code === "cancelled_incomplete" ? reason("cancelled_incomplete") : t("codes.installation.cancelled");
  const failure = outcome.cause?.code ?? outcome.recovery?.code ?? "installation_failed";
  const detail = outcome.cause?.detail ?? outcome.recovery?.detail;
  // Direct EXE installs leave already-written files in place on failure or
  // cancellation; the warning itself is the complete message.
  if (failure === "install_incomplete" || failure === "cancelled_incomplete") {
    return reason(failure);
  }
  return detail
    ? t("codes.installation.failed_with_detail", { reason: reason(failure), detail })
    : t("codes.installation.failed", { reason: reason(failure) });
}

export function sourceRefreshSucceeded(status: string | null | undefined): boolean {
  return ["fresh", "source_refreshed", "source_not_modified"].includes(status ?? "");
}

/** Display an untrusted URL filename without letting malformed escapes break rendering. */
export function downloadFileName(value: string): string {
  try {
    const raw = new URL(value).pathname.split("/").pop() || value;
    try { return decodeURIComponent(raw); } catch { return raw; }
  } catch { return value; }
}

// -- v5 game match / source schedule display (shared by both host UIs) ------

export function sourceCoverageComplete(source: Pick<SourceSummary, "complete"> | null | undefined): boolean {
  return source?.complete === true;
}

export function sourceCoverageText(source: Pick<SourceSummary, "complete" | "status"> | null | undefined): string {
  if (!source) return t("codes.coverage.unknown");
  if (source.complete) return t("codes.coverage.complete");
  return t("codes.coverage.incomplete");
}

export const SOURCE_INTERVAL_PRESETS: { hours: number; label: string }[] = [
  { hours: 0, get label() { return t("codes.interval.disabled"); } },
  { hours: 6, get label() { return t("codes.interval.hours", { hours: 6 }); } },
  { hours: 12, get label() { return t("codes.interval.hours", { hours: 12 }); } },
  { hours: 24, get label() { return t("codes.interval.hours", { hours: 24 }); } },
  { hours: 72, get label() { return t("codes.interval.days", { days: 3 }); } },
  { hours: 168, get label() { return t("codes.interval.days", { days: 7 }); } },
  { hours: 336, get label() { return t("codes.interval.days", { days: 14 }); } },
];

export function sourceIntervalOptions(): { data: number; label: string }[] {
  return SOURCE_INTERVAL_PRESETS.map(({ hours, label }) => ({ data: hours, label }));
}

export function sourceIntervalLabel(hours: number | null | undefined): string {
  const value = hours ?? 0;
  return SOURCE_INTERVAL_PRESETS.find(preset => preset.hours === value)?.label ?? t(value === 1 ? "codes.interval.hour" : "codes.interval.hours", { hours: value });
}

export function formatUnixSeconds(value: number | null | undefined): string {
  return value == null ? "—" : new Date(value * 1000).toLocaleString();
}

export function sourceLastSuccessText(source: { cached_at?: number | null }): string {
  return source.cached_at == null ? t("codes.schedule.no_success") : formatUnixSeconds(source.cached_at);
}

export function sourceLastAttemptText(source: { checked_at?: number | null; status?: string | null }): string {
  if (source.checked_at == null) return t("codes.schedule.no_attempt");
  return t("codes.schedule.last_attempt", { time: formatUnixSeconds(source.checked_at), status: reason(source.status ?? "") });
}

export function sourceNextDueText(
  source: { interval_hours?: number | null; next_due_at?: number | null },
  now = Date.now(),
): string {
  const hours = source.interval_hours ?? 0;
  if (!hours) return t("codes.schedule.disabled");
  const interval = sourceIntervalLabel(hours);
  if (source.next_due_at == null) return t("codes.schedule.waiting", { interval });
  return source.next_due_at * 1000 <= now
    ? t("codes.schedule.due", { interval })
    : t("codes.schedule.next", { interval, time: formatUnixSeconds(source.next_due_at) });
}

/** Task phase for `source_progress` and `match_progress` events. */
export function sourcePhaseLabel(phase: string | null | undefined): string {
  const key = `codes.phase.${phase ?? ""}`;
  const label = t(key);
  return label === key ? t("codes.phase.preparing") : label;
}
