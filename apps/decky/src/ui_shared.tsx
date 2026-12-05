import { callable } from "@decky/api";
import { ButtonItem, DialogButton, Field, Navigation, PanelSection, PanelSectionRow } from "@decky/ui";
import type { SourceListSnapshot, TransactionRecord } from "@patchhub/ui";
import { type Filter, type Patch, type Preview, type ProjectInstancesResult, type ScanResult, type SourceSubscription, type Transaction } from "@patchhub/ui";
import { useEffect, useId, useState, type ComponentProps, type ReactNode } from "react";
import type { AddSourceResult, ScriptSourceDocument, ScriptSourcePromptResult } from "../../../packages/contracts/generated/protocol";
import { waitForAppUpdate } from './app-update';
import { type BackupCleanupResult, type BackupInventory, type CacheInventory, type CacheStatus, type Settings } from "./cache";
import { safeSourceUrl } from "./discovery";
import { encodeInstance, settingsRoutes } from "./route";
import { createManagerSession } from "./session";
import { sourceTaskStatusText, type SourceTaskApi, type SourceTaskSnapshot } from "./source-tasks";

const scan = callable<[], ScanResult>("scan");
export const previewRpc = callable<[string, string], Preview>("preview");
const projectInstancesRpc = callable<[string[]], ProjectInstancesResult>("project_instances");
const listSourcesRpc = callable<[], SourceListSnapshot>("list_sources");
const sourceSettingsRevision = callable<[], number>("source_settings_revision");
const setSourceUpdateIntervalRpc = callable<[string, number], { interval_hours: number }>("set_source_update_interval");
const updateSourceRpc = callable<[string, boolean], SourceTaskSnapshot>("update_source");
const matchGamesRpc = callable<[string[] | null, string[], boolean], SourceTaskSnapshot>("match_games");
const rematchGameRpc = callable<[string | null, number | null, string[]], SourceTaskSnapshot>("rematch_game");
const sourceTaskStatusRpc = callable<[], SourceTaskSnapshot[]>("source_task_status");
const cancelSourceTaskRpc = callable<[string], SourceTaskSnapshot>("cancel_source_task");
const sourceApi: SourceTaskApi = {
  listSources: async () => { await waitForAppUpdate(); return listSourcesRpc(); },
  settingsRevision: sourceSettingsRevision,
  updateSource: (sourceId, force = false) => updateSourceRpc(sourceId, force),
  matchGames: (instances, nameHints, forceDetails) => matchGamesRpc(instances, nameHints, forceDetails),
  rematchGame: (instance, appid, nameHints) => rematchGameRpc(instance, appid, nameHints),
  setInterval: (sourceId, intervalHours) => setSourceUpdateIntervalRpc(sourceId, intervalHours),
  projectInstances: instanceIds => projectInstancesRpc(instanceIds),
  taskStatus: () => sourceTaskStatusRpc(),
  cancelTask: taskId => cancelSourceTaskRpc(taskId),
};
const listTransactions = callable<[], TransactionRecord[]>("list_transactions");
const installationRevision = callable<[], { epoch: string; revision: number }>("installation_revision");
export const recover = callable<[], Transaction[]>("recover");
export const setSourceEnabled = callable<[string, boolean], SourceSubscription[]>("set_source_enabled");
export const setSourceName = callable<[string, string], SourceSubscription[]>("set_source_name");
export const setGameSource = callable<[number, string, boolean], { appid: number }>("set_game_source");
export const removeSourceRpc = callable<[string], SourceSubscription[]>("remove_source");
export const getScriptSource = callable<[string], ScriptSourceDocument>("get_script_source");
export const getScriptSourcePrompt = callable<[], ScriptSourcePromptResult>("get_script_source_prompt");
export const importScriptSource = callable<[string, string | null, number], AddSourceResult>("import_script_source");
export const backupStatus = callable<[], BackupInventory>("backup_status");
export const cleanupBackups = callable<[], BackupCleanupResult>("cleanup_backups");
export const cacheStatus = callable<[], CacheInventory>("cache_status");
export const clearCache = callable<[], CacheStatus>("clear_cache");
export const gameCacheStatus = callable<[], CacheInventory>("game_cache_status");
export const cleanupGameCache = callable<[], CacheStatus>("cleanup_game_cache");
export const getSettings = callable<[], Settings>("get_settings");
export const setAutoCleanup = callable<[boolean], Settings>("set_auto_cleanup");
export type RemoteStatus = { enabled: boolean; addresses: string[]; url: string | null; access_key: string | null };
export const getRemoteStatus = callable<[], RemoteStatus>("get_remote_status");
export const startRemote = callable<[string], RemoteStatus>("start_remote");
export const stopRemote = callable<[], RemoteStatus>("stop_remote");

async function readSnapshot() {
  await waitForAppUpdate();
  const report = await scan();
  const transactions = await listTransactions();
  return { report, transactions };
}
export const session = createManagerSession(readSnapshot, sourceApi, installationRevision);
export function useInstallationPolling() {
  useEffect(() => {
    let stop: (() => void) | null = null;
    const visibility = () => {
      if (document.hidden) { stop?.(); stop = null; }
      else if (!stop) stop = session.startInstallationPolling();
    };
    visibility();
    document.addEventListener("visibilitychange", visibility);
    return () => { document.removeEventListener("visibilitychange", visibility); stop?.(); };
  }, []);
}
export const route = "/patchhub/:instance/:panel?";
export const sourceRoute = "sources";
export const panelKeys = ["patches", "records", "sources"] as const;
export const filterOptions: { data: Filter; label: string }[] = [
  { data: "all", label: "全部" }, { data: "matched", label: "有补丁" },
  { data: "installed", label: "已安装补丁" }, { data: "attention", label: "需要处理" },
];
// Reuse a request identity when the start RPC reply is lost and the user retries.
export const pendingRequestIds = new Map<string, string>();

export function openManager(instance: string) {
  Navigation.Navigate(`/patchhub/${encodeInstance(instance)}`);
  Navigation.CloseSideMenus();
}
export function openSources() {
  Navigation.Navigate(settingsRoutes.sources);
  Navigation.CloseSideMenus();
}
export function Action({ children, ...props }: ComponentProps<typeof ButtonItem>) {
  return <ButtonItem {...props} layout="below" bottomSeparator="none">{children}</ButtonItem>;
}
export function Status({ children, warning = false }: { children: ReactNode; warning?: boolean }) {
  return <p className={warning ? "patch-warning" : undefined}>{children}</p>;
}
export function QueryProgress({ task }: { task: SourceTaskSnapshot }) {
  return <p className="patch-query" role="status">{task.state === "running" && <span className="patch-query-spinner" aria-hidden="true" />}{sourceTaskStatusText(task)}</p>;
}
export function Row({ children }: { children: ReactNode }) { return <PanelSectionRow>{children}</PanelSectionRow>; }
// Native left-label / right-value row. Long values opt into a stacked layout.
export function InfoRow({ label, children, below = false }: { label: ReactNode; children: ReactNode; below?: boolean }) {
  return <PanelSectionRow><Field label={label} childrenLayout={below ? "below" : "inline"} spacingBetweenLabelAndChild="none"><span className="patch-kv-value">{children}</span></Field></PanelSectionRow>;
}
export function PatchDetails({ children }: { children: ReactNode }) {
  const [expanded, setExpanded] = useState(false);
  const contentId = useId();
  return <PanelSection>
    <Row><DialogButton style={{ width: "100%" }} aria-expanded={expanded} aria-controls={contentId}
      onClick={() => setExpanded(value => !value)}>补丁详情 <span aria-hidden="true">{expanded ? "▾" : "▸"}</span></DialogButton></Row>
    <div id={contentId}>{expanded && children}</div>
  </PanelSection>;
}
export function sourceInfo(patch: Patch, sources: SourceSubscription[] | null = []) {
  const subscription = sources?.find(source => source.id === patch.source_id);
  return subscription?.name || "匹配源未知";
}
export function openSource(url: string) {
  if (!safeSourceUrl(url)) { session.update({ error: "来源地址不是可用的公开 HTTPS 网页，已阻止打开。" }); return; }
  Navigation.NavigateToExternalWeb(url);
}
export const css = `
  .patch-qam { display:flex; flex-direction:column; min-height:0; height:100%; }
  .patch-qam-list { min-height:0; flex:1; overflow-y:auto; }
  .patch-qam-controls { flex:none; }
  .patch-qam .patch-game button { min-width:0; width:100%; }
  .patch-game-row { display:flex; align-items:center; gap:10px; width:100%; height:50px; min-width:0; text-align:left; }
  .patch-game-icon { width:36px; height:36px; flex:none; object-fit:cover; border-radius:4px; }
  .patch-game-fallback { display:flex; align-items:center; justify-content:center; background:#263647; }
  .patch-game-text { min-width:0; flex:1; overflow:hidden; }
  .patch-game-name { display:block; overflow:hidden; white-space:nowrap; text-overflow:ellipsis; font-weight:600; }
  .patch-game:hover .patch-game-name[data-overflow="true"],
  .patch-game:focus-within .patch-game-name[data-overflow="true"],
  .patch-game .gpfocus .patch-game-name[data-overflow="true"] { text-overflow:clip; }
  .patch-game:hover .patch-game-name[data-overflow="true"] span,
  .patch-game:focus-within .patch-game-name[data-overflow="true"] span,
  .patch-game .gpfocus .patch-game-name[data-overflow="true"] span { display:inline-block; animation:patch-marquee var(--duration) linear .8s infinite alternate; }
  @keyframes patch-marquee { 0%,12% {transform:translateX(0)} 88%,100% {transform:translateX(calc(-1 * var(--travel)))} }
  .patch-game-status { display:block; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; font-size:12px; opacity:.76; }
  .patch-full { height:100%; min-height:0; }
  .patch-page { box-sizing:border-box; height:100%; min-height:0; overflow-y:auto; overflow-x:hidden; padding:0 24px 48px; }
  .patch-page h2 { margin:14px 0 6px; font-size:20px; overflow-wrap:anywhere; }
  .patch-query { display:flex; align-items:center; gap:8px; }
  .patch-query-spinner { width:14px; height:14px; flex:none; border:2px solid #687a8c; border-top-color:#fff; border-radius:50%; animation:patch-spin .8s linear infinite; }
  @keyframes patch-spin { to { transform:rotate(360deg); } }
  .patch-page p { line-height:1.4; overflow-wrap:anywhere; }
  .patch-page .patch-warning { color:#ffb28d; }
  .patch-page button { max-width:100%; }
  .patch-nav-header { display:flex; flex-direction:column; min-width:0; }
  .patch-nav-tool { font-size:13px; font-weight:600; opacity:.85; }
  .patch-nav-game { display:block; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-size:12px; opacity:.7; }
  .patch-actions { display:flex; gap:10px; margin-top:8px; }
  .patch-actions > * { flex:1 1 0; min-width:0; }
  .patch-patch-name { font-weight:600; }
  .patch-patch-source { font-size:12px; opacity:.8; overflow-wrap:anywhere; }
  .patch-kv-value { overflow-wrap:anywhere; }
  .patch-remote-connection { margin-top:12px; padding:16px; border:1px solid #627387; border-radius:8px; background:#202c39; }
  .patch-remote-connection dl { margin:0 0 14px; }
  .patch-remote-connection dt { font-weight:600; }
  .patch-remote-connection dd { margin:4px 0 12px; }
  .patch-remote-pin { color:#a7d8ff; font-size:28px; font-weight:700; font-variant-numeric:tabular-nums; letter-spacing:.14em; }
  .patch-remote-connection .patch-actions button { min-height:44px; padding:8px; border-radius:6px; background:#365b7c; color:#fff; box-shadow:none; }
  .patch-remote-connection .patch-actions button:first-child { background:#1763a3; }
  .patch-remote-connection .patch-actions button:hover:not(:disabled),
  .patch-remote-connection .patch-actions button:focus-visible,
  .patch-remote-connection .patch-actions button.gpfocus { background:#2470ae; outline:2px solid #fff; outline-offset:2px; }
  .patch-remote-connection .patch-actions button:disabled { opacity:.5; }
  .patch-game-artwork { height:clamp(120px,20vh,180px); margin:16px 0; }
  .patch-game-artwork-image, .patch-game-artwork-content { width:100%; height:100%; object-fit:cover; }
  .patch-source-card { margin:0 0 16px; border:1px solid #627387; border-radius:8px; background:#202c39; min-width:0; }
  .patch-source-header { display:flex; align-items:stretch; min-width:0; }
  .patch-source-card .patch-source-heading { box-sizing:border-box; flex:1; min-width:0; height:auto; margin:0; padding:14px 16px; border-radius:7px; border:0; background:#2b3b4d; color:#f3f6f8; box-shadow:none; font-size:16px; line-height:1.35; text-align:left; white-space:normal; }
  .patch-source-card .patch-source-refresh { box-sizing:border-box; flex:none; width:48px; height:auto; margin:0; padding:0; border-radius:0 7px 7px 0; border:0; border-left:1px solid #627387; background:#2b3b4d; color:#f3f6f8; box-shadow:none; display:flex; align-items:center; justify-content:center; }
  .patch-source-card .patch-source-refresh:hover:not(:disabled) { background:#344a60; }
  .patch-source-card .patch-source-refresh:disabled { opacity:.45; }
  .patch-source-card .patch-source-heading:hover { background:#344a60; }
  .patch-source-card .patch-source-heading:focus-visible, .patch-source-card .patch-source-heading.gpfocus, .patch-source-card .patch-source-refresh:focus-visible, .patch-source-card .patch-source-refresh.gpfocus { background:#3b536b; outline:3px solid #fff; outline-offset:2px; }
  .patch-source-heading-main { display:flex; align-items:center; gap:12px; min-width:0; }
  .patch-source-heading-name { flex:1; min-width:0; font-weight:700; overflow-wrap:anywhere; }
  .patch-source-heading-arrow { flex:none; }
  .patch-source-heading-state, .patch-source-heading-task { display:block; margin-top:6px; font-size:13px; line-height:1.4; overflow-wrap:anywhere; }
  .patch-source-heading-state { opacity:.8; }
  .patch-source-body { padding:4px 12px 12px; border-top:1px solid #627387; min-width:0; }

  @media (max-width:600px) { .patch-page { padding:0 12px 40px; } }
`;
