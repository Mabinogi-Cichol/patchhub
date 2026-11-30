import { t } from "@patchhub/ui";
import { createLanguageInitialization, initializeConsoleLanguage } from "./localization";
import { LanguageBoundary } from "./localization-view";
import type { UiLanguage } from "@patchhub/ui";
import { ScriptSourceEditor } from "./script-source-editor";
import { scriptSourceError } from "./script-source-error";
import type { AddSourceResult, ScriptSourceDocument, ScriptSourcePromptResult } from "../../../packages/contracts/generated/protocol";
import { callable, definePlugin, routerHook, toaster } from "@decky/api";
import { AppUpdatePanel, startAppUpdateNotifications, waitForAppUpdate } from './app-update';
import { Button, ButtonItem, DialogButton, DropdownItem, Field, Focusable, Navigation, PanelSection, PanelSectionRow, SidebarNavigation, TextField, ToggleField, showModal, useParams } from "@decky/ui";
import { FaGamepad } from "react-icons/fa";
import brandLogo from "../../../docs/images/branding/logo.png";
import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ComponentProps, type ReactNode } from "react";
import { downloadFileName, candidateMatched, displayPatches, filterInstalls, gameDisplayName, installSummary, patchState, reason, sourceCoverageText, sourceIntervalOptions, sourceLastAttemptText, sourceLastSuccessText, sourceNextDueText, workflowState, type Filter, type GameInstall, type Install, type Patch, type Preview, type ProjectInstancesResult, type ScanResult, type SourceCandidate, type SourceSubscription, type Transaction } from "@patchhub/ui";
import { getListPreferences, setListPreferences, subscribeListPreferences } from "./preferences";
import { gamePresentation, matchesGameQuery, transactionGameName } from "./steam";
import { GameArtwork } from "./game-artwork";
import { installationResult } from "@patchhub/ui";
import { installInput, manualDownloadInput, manualDownloadRequestKey, primaryActionBlockers, primaryInstallAction } from "./actions";
import { createManagerSession, feedbackFor, needsRecovery } from "./session";
import { sourceCardSummary, sourceTaskStatusText, sourceTaskTargets, sourceTaskTerminal, type SourceTaskApi, type SourceTaskSnapshot } from "./source-tasks";
import { decodeInstance, encodeInstance, settingsPage, settingsRoutes } from "./route";
import { backupSummary, backupClearNote, type BackupInventory, type BackupCleanupResult, autoCleanupNote, cacheClearNote, cacheSummary, gameCacheClearNote, type CacheInventory, type CacheStatus, type CleanupResult, type Settings } from "./cache";
import { tasks, taskIsTerminal, type TaskSnapshot } from "./tasks";
import { TaskProgressView, TaskResultView } from "./task-progress-view";
import { candidateConditions, candidateLanguage, candidateSource, safeSourceUrl } from "./discovery";

const scan = callable<[], ScanResult>("scan");
const setHostLanguage = callable<[UiLanguage], unknown>("set_ui_language");
const previewRpc = callable<[string, string], Preview>("preview");
const projectInstancesRpc = callable<[string[]], ProjectInstancesResult>("project_instances");
const listSourcesRpc = callable<[], SourceSubscription[]>("list_sources");
const setSourceUpdateIntervalRpc = callable<[string, number], { interval_hours: number }>("set_source_update_interval");
const updateSourceRpc = callable<[string, boolean], SourceTaskSnapshot>("update_source");
const matchGamesRpc = callable<[string[] | null, string[], boolean], SourceTaskSnapshot>("match_games");
const rematchGameRpc = callable<[string | null, number | null, string[]], SourceTaskSnapshot>("rematch_game");
const sourceTaskStatusRpc = callable<[], SourceTaskSnapshot[]>("source_task_status");
const cancelSourceTaskRpc = callable<[string], SourceTaskSnapshot>("cancel_source_task");
const sourceApi: SourceTaskApi = {
  listSources: async () => { await waitForAppUpdate(); return listSourcesRpc(); },
  updateSource: (sourceId, force = false) => updateSourceRpc(sourceId, force),
  matchGames: (instances, nameHints, forceDetails) => matchGamesRpc(instances, nameHints, forceDetails),
  rematchGame: (instance, appid, nameHints) => rematchGameRpc(instance, appid, nameHints),
  setInterval: (sourceId, intervalHours) => setSourceUpdateIntervalRpc(sourceId, intervalHours),
  projectInstances: instanceIds => projectInstancesRpc(instanceIds),
  taskStatus: () => sourceTaskStatusRpc(),
  cancelTask: taskId => cancelSourceTaskRpc(taskId),
};
const listTransactions = callable<[], Transaction[]>("list_transactions");
const recover = callable<[], Transaction[]>("recover");
const setSourceEnabled = callable<[string, boolean], SourceSubscription[]>("set_source_enabled");
const setSourceName = callable<[string, string], SourceSubscription[]>("set_source_name");
const setGameSource = callable<[number, string, boolean], { appid: number }>("set_game_source");
const removeSourceRpc = callable<[string], SourceSubscription[]>("remove_source");
const getScriptSource = callable<[string], ScriptSourceDocument>("get_script_source");
const getScriptSourcePrompt = callable<[], ScriptSourcePromptResult>("get_script_source_prompt");
const importScriptSource = callable<[string, string | null, number], AddSourceResult>("import_script_source");
const backupStatus = callable<[], BackupInventory>("backup_status");
const cleanupBackups = callable<[], BackupCleanupResult>("cleanup_backups");
const cacheStatus = callable<[], CacheInventory>("cache_status");
const clearCache = callable<[], CacheStatus>("clear_cache");
const gameCacheStatus = callable<[], CacheInventory>("game_cache_status");
const cleanupGameCache = callable<[], CacheStatus>("cleanup_game_cache");
const getSettings = callable<[], Settings>("get_settings");
const setAutoCleanup = callable<[boolean], Settings>("set_auto_cleanup");
type RemoteStatus = { enabled: boolean; addresses: string[]; url: string | null; access_key: string | null };
const getRemoteStatus = callable<[], RemoteStatus>("get_remote_status");
const startRemote = callable<[string], RemoteStatus>("start_remote");
const stopRemote = callable<[], RemoteStatus>("stop_remote");

async function readSnapshot() {
  await waitForAppUpdate();
  const report = await scan();
  let transactions = session.getSnapshot().transactions;
  try { transactions = await listTransactions(); }
  catch { /* Keep the last transaction snapshot during a transient read failure. */ }
  return { report, transactions };
}
const session = createManagerSession(readSnapshot, sourceApi);
const route = "/patchhub/:instance/:panel?";
const sourceRoute = "sources";
const panelKeys = ["patches", "records", "sources"] as const;
const filterOptions: { data: Filter; label: string }[] = [
  { data: "all", get label() { return t("全部", "All"); } }, { data: "matched", get label() { return t("有补丁", "Patches available"); } },
  { data: "installed", get label() { return t("已安装补丁", "Patch installed"); } }, { data: "attention", get label() { return t("需要处理", "Needs attention"); } },
];
let listScroll = 0;
let lastGame: string | null = null;
// Reuse a request identity when the start RPC reply is lost and the user retries.
const pendingRequestIds = new Map<string, string>();

function openManager(instance: string) {
  Navigation.Navigate(`/patchhub/${encodeInstance(instance)}`);
  Navigation.CloseSideMenus();
}
function openSources() {
  Navigation.Navigate(settingsRoutes.sources);
  Navigation.CloseSideMenus();
}
function Action({ children, ...props }: ComponentProps<typeof ButtonItem>) {
  return <ButtonItem {...props} layout="below" bottomSeparator="none">{children}</ButtonItem>;
}
function Status({ children, warning = false }: { children: ReactNode; warning?: boolean }) {
  return <p className={warning ? "patch-warning" : undefined}>{children}</p>;
}
function QueryProgress({ task }: { task: SourceTaskSnapshot }) {
  return <p className="patch-query" role="status">{task.state === "running" && <span className="patch-query-spinner" aria-hidden="true" />}{sourceTaskStatusText(task)}</p>;
}
function Row({ children }: { children: ReactNode }) { return <PanelSectionRow>{children}</PanelSectionRow>; }
// Native left-label / right-value row. Long values opt into a stacked layout.
function InfoRow({ label, children, below = false }: { label: ReactNode; children: ReactNode; below?: boolean }) {
  return <PanelSectionRow><Field label={label} childrenLayout={below ? "below" : "inline"} spacingBetweenLabelAndChild="none"><span className="patch-kv-value">{children}</span></Field></PanelSectionRow>;
}
function PatchDetails({ children }: { children: ReactNode }) {
  const [expanded, setExpanded] = useState(false);
  const contentId = useId();
  return <PanelSection>
    <Row><DialogButton style={{ width: "100%" }} aria-expanded={expanded} aria-controls={contentId}
      onClick={() => setExpanded(value => !value)}>{t("补丁详情", "Patch details")} <span aria-hidden="true">{expanded ? "▾" : "▸"}</span></DialogButton></Row>
    <div id={contentId}>{expanded && children}</div>
  </PanelSection>;
}
function sourceInfo(patch: Patch, sources: SourceSubscription[] | null = []) {
  const subscription = sources?.find(source => source.id === patch.source_id);
  return subscription?.name || t("匹配源未知", "Unknown matching source");
}
function openSource(url: string) {
  if (!safeSourceUrl(url)) { session.update({ error: t("来源地址不是可用的公开 HTTPS 网页，已阻止打开。", "This source URL is not a valid public HTTPS page. Opening it was blocked.") }); return; }
  Navigation.NavigateToExternalWeb(url);
}
function record(tx: Transaction) {
  const old = session.getSnapshot().transactions;
  session.update({ transactions: [tx, ...old.filter(item => item.transaction_id !== tx.transaction_id)] });
}
function refreshAfterMutation(note?: string, error?: string, instance: string | null = null) {
  void session.refresh().then(() => { if (note || error) session.setFeedback({ ...(note ? { note } : {}), ...(error ? { error } : {}) }, instance); });
}
const css = `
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

function matchSummary(item: Install): string {
  const matching = Object.values(session.getSnapshot().sourceTasks).some(task =>
    task.state === "running" && sourceTaskTargets(task, item.game.instance_id, item.game.appid));
  return installSummary(item, matching);
}
function CandidateDetails({ candidate, game }: { candidate: SourceCandidate; game?: GameInstall }) {
  const format = candidate.format_observed && candidate.format_observed !== "unknown" ? candidate.format_observed : candidate.format_reported && candidate.format_reported !== "unknown" ? candidate.format_reported : t("待确认", "Unconfirmed");
  const conflict = !!candidate.format_reported && candidate.format_reported !== "unknown" && !!candidate.format_observed && candidate.format_observed !== "unknown" && candidate.format_reported !== candidate.format_observed;
  return <>
    <InfoRow label={t("补丁", "Patch")}>{candidate.patch_title}</InfoRow>
    <InfoRow label={t("来源", "Source")}>{candidateSource(candidate)}</InfoRow>
    <InfoRow label={t("补丁语言", "Patch language")}>{candidateLanguage(candidate)}</InfoRow>
    <InfoRow label={t("补丁版本", "Patch version")}>{candidate.version_raw || t("版本待确认", "Version unconfirmed")}</InfoRow>
    <InfoRow label={t("适用条件", "Requirements")} below>{candidateConditions(candidate, game)}</InfoRow>
    <InfoRow label={t("文件格式", "File format")}>{format}{conflict ? t("（页面标示 {0}，上游为 {1}）", " (page lists {0}; upstream: {1})", candidate.format_reported, candidate.format_observed) : ""}</InfoRow>
    {!!candidate.version_evidence?.length && candidate.warnings?.includes("version_conflict") && <InfoRow label={t("页面版本描述", "Version description from source")} below>{candidate.version_evidence.filter(value => typeof value === "string").join(t("、", ", "))}</InfoRow>}
    <Row><Action onClick={() => openSource(candidate.source_page)}>{candidate.source_id === "hgamer" ? t("打开补丁详情 ↗", "Open patch details ↗") : t("打开补丁来源页 ↗", "Open patch source ↗")}</Action></Row>
    {candidate.upstream_page && candidate.upstream_page !== candidate.source_page && <Row><Action onClick={() => openSource(candidate.upstream_page!)}>{t("打开上游发布页 ↗", "Open upstream release ↗")}</Action></Row>}
  </>;
}
function GameButton({ item }: { item: Install }) {
  const { name, icon } = gamePresentation(item.game.appid, gameDisplayName(item.game));
  const [badIcon, setBadIcon] = useState(false);
  const nameRef = useRef<HTMLSpanElement>(null);
  const [travel, setTravel] = useState(0);
  useLayoutEffect(() => {
    const element = nameRef.current;
    if (!element) return;
    const measure = () => setTravel(Math.max(0, element.scrollWidth - element.clientWidth));
    measure(); const observer = new ResizeObserver(measure); observer.observe(element); return () => observer.disconnect();
  }, [name]);
  const state = matchSummary(item);
  return <div className="patch-game" data-instance={item.game.instance_id}><Action onClick={() => { lastGame = item.game.instance_id; openManager(item.game.instance_id); }}>
    <span className="patch-game-row" aria-label={t("{0}，{1}", "{0}, {1}", name, state)}>
      {icon && !badIcon ? <img className="patch-game-icon" src={icon} alt="" onError={() => setBadIcon(true)} />
        : <span className="patch-game-icon patch-game-fallback"><FaGamepad aria-hidden="true" /></span>}
      <span className="patch-game-text"><span className="patch-game-name" data-overflow={travel > 0} ref={nameRef}
        style={{ "--travel": `${travel}px`, "--duration": `${Math.max(4, travel / 30 + 2)}s` } as React.CSSProperties}><span aria-hidden="true">{name}</span></span>
        <span className="patch-game-status">{state}</span></span>
    </span></Action></div>;
}

function QuickAccess() {
  const state = useSyncExternalStore(session.subscribe, session.getSnapshot);
  const { report, busy, sourceTasks } = state;
  const { error, note } = feedbackFor(state);
  const { filter, query } = useSyncExternalStore(subscribeListPreferences, getListPreferences);
  const listRef = useRef<HTMLDivElement>(null);
  const running = Object.values(sourceTasks).filter(task => !sourceTaskTerminal(task.state));
  useEffect(() => {
    void session.ensureSnapshot();
    void tasks.resume().catch(() => {});
    return session.startSourcePolling();
  }, []);
  useLayoutEffect(() => { if (listRef.current) listRef.current.scrollTop = listScroll; }, [report, filter, query]);
  const shown = useMemo(() => filterInstalls(report?.installs ?? [], filter, "").filter(item => {
    return matchesGameQuery(item, query);
  }), [report, filter, query]);
  useLayoutEffect(() => {
    if (!lastGame || !listRef.current) return;
    const row = Array.from(listRef.current.querySelectorAll<HTMLElement>("[data-instance]")).find(node => node.dataset.instance === lastGame);
    row?.querySelector("button")?.focus();
    if (row) lastGame = null;
  }, [shown]);
  return <div className="patch-qam"><style>{css}</style>
    <div className="patch-qam-controls"><PanelSection title="PatchHub">
      <Row><TextField label={t("搜索游戏名称或编号", "Search by game name or ID")} value={query} onChange={e => setListPreferences({ query: e.target.value })} /></Row>
      <Row><DropdownItem label={t("筛选", "Filter")} layout="below" rgOptions={filterOptions} selectedOption={filter} onChange={option => setListPreferences({ filter: option.data })} /></Row>
      {busy && <Row><Status>{busy}</Status></Row>}{error && <Row><Status warning>{error}</Status></Row>}
      {running.map(task => <Row key={task.task_id}><QueryProgress task={task} /><Action onClick={() => void session.cancelSourceTask(task.task_id)}>{t("取消", "Cancel")}</Action></Row>)}
      {note && <Row><Status>{note}</Status></Row>}
    </PanelSection></div>
    <div className="patch-qam-list" ref={listRef} onScroll={e => { listScroll = e.currentTarget.scrollTop; }}>
      <PanelSection title={t("游戏列表 · {0}", "Games · {0}", shown.length)}>
        {shown.map(item => <Row key={item.game.instance_id}><GameButton item={item} /></Row>)}
        {report && report.installs.length > 0 && !shown.length && <Row><Status>{t("没有符合条件的游戏。", "No games match your filters.")}</Status><Action onClick={() => setListPreferences({ filter: "all", query: "" })}>{t("清除筛选", "Clear filters")}</Action></Row>}
        {report && !report.installs.length && <Row><Status>{t("未找到 Steam 游戏。请检查游戏库或 SD 卡。", "No Steam games found. Check your library or SD card.")}</Status></Row>}
        {report?.diagnostics.filter(d => d.code !== "library_unavailable" && !/^(source_|discovery_|invalid_source_)/.test(d.code)).map((d, i) => <Row key={i}><Status warning>{reason(d.code)}{d.path ? ` · ${d.path}` : ""}</Status></Row>)}
      </PanelSection>
    </div>
    <div className="patch-qam-controls"><PanelSection>
      <Row><Action onClick={openSources}>{t("全局设置 ›", "Settings ›")}</Action></Row>
      <Row><Action onClick={() => void session.refresh()} disabled={!!busy}>{t("重新扫描", "Rescan")}</Action></Row>
    </PanelSection></div>
  </div>;
}

function TaskModal({ appid, game, patch, onTerminal, onExit }: { appid: number; game: string; patch: string; onTerminal: (task: TaskSnapshot) => void; onExit: () => void }) {
  useEffect(() => onExit, [onExit]);
  const task = useSyncExternalStore(tasks.subscribe, tasks.getSnapshot);
  useEffect(() => {
    if (task && tasks.claimTerminal(task)) onTerminal(task);
  }, [task, onTerminal]);
  const cancelOrClose = () => {
    if (!task || !taskIsTerminal(task.state)) { void tasks.requestCancel(); return; }
    hideTask(); tasks.clear();
  };
  return task && taskIsTerminal(task.state)
    ? <TaskResultView task={task} onClose={cancelOrClose} />
    : <TaskProgressView task={task} appid={appid} game={game} patch={patch} onClose={cancelOrClose} />;
}
let modal: ReturnType<typeof showModal> | null = null;
let modalOwner: object | null = null;
function hideTask() {
  const previous = modal;
  modalOwner = null; modal = null;
  previous?.Close();
}
function showTask(appid: number, game: string, patch: string, onTerminal: (task: TaskSnapshot) => void) {
  if (modal) return;
  const owner = {};
  modalOwner = owner;
  modal = showModal(<TaskModal appid={appid} game={game} patch={patch} onTerminal={onTerminal} onExit={() => {
    // Programmatic replacement must not let an old modal cancel a new task.
    if (modalOwner !== owner) return;
    modalOwner = null; modal = null; tasks.dismount();
  }} />, undefined, { strTitle: t("补丁安装", "Patch installation"), bHideMainWindowForPopouts: false });
}

function GameManager({ item, seg, panel }: { item: Install; seg: string; panel?: string }) {
  const state = useSyncExternalStore(session.subscribe, session.getSnapshot);
  const { report, transactions, busy, sourceTasks } = state;
  const { error, note } = feedbackFor(state, item.game.instance_id);
  // The decky SidebarNavigation is route-driven: it renders the page whose
  // `route` matches the URL and switches by replacing the URL. Keep one
  // sub-route per panel so selection and content follow the URL.
  const activePanel = panel && (panelKeys as readonly string[]).includes(panel) ? panel : "patches";
  const base = `/patchhub/${seg}`;
  const navigate = useRef<((route: string) => void) | null>(null);
  const entries = displayPatches(item);
  const [selectedDownload, setSelectedDownload] = useState("");
  const [selectedKey, setSelectedKey] = useState(entries[0]?.key ?? "");
  const [preview, setPreview] = useState<Preview | null>(null);
  const [manualUrl, setManualUrl] = useState("");
  const [manualLinkExpanded, setManualLinkExpanded] = useState(false);
  const [pathsExpanded, setPathsExpanded] = useState(false);
  const panelScroll = useRef<Record<string, number>>({});
  const contentRef = useRef<HTMLDivElement>(null);
  const mounted = useRef(true);
  const game = gamePresentation(item.game.appid, gameDisplayName(item.game)).name;
  const selected = entries.find(entry => entry.key === selectedKey);
  const patch = selected?.kind === "installable" ? selected.choices.find(p => (p.selection_id ?? p.release_id) === selectedDownload) ?? selected.patch : undefined;
  const candidate = selected?.kind === "discovery" ? selected.candidate : undefined;
  const identity = patch?.selection_id ?? patch?.release_id ?? "";
  // EXE members become available after download; no pre-download file preview.
  const previewAvailable = !!patch && !patch.selection_id?.startsWith("exe-selection-");
  useEffect(() => { setPreview(null); setManualUrl(""); setManualLinkExpanded(false); }, [item.game.instance_id, selectedKey, identity]);
  const primaryAction = primaryInstallAction(patch);
  const primaryAvailable = primaryAction.available;
  const actionBlockers = primaryActionBlockers(patch);
  const owned = transactions.filter(t => t.instance_id === item.game.instance_id).reverse();
  const installed = primaryAction.label === "overwrite";
  const unfinished = transactions.filter(needsRecovery);
  useEffect(() => {
    if (!entries.some(entry => entry.key === selectedKey)) {
      setSelectedKey(entries[0]?.key ?? "");
    }
  }, [item.patches, item.discovery, selectedKey]);
  useEffect(() => {
    mounted.current = true;
    void session.ensureSnapshot();
    const restoreTask = () => {
      if (document.hidden) return;
      void tasks.resume().then(() => {
        const task = tasks.getSnapshot();
        if (!mounted.current || document.hidden || !task || task.instance_id !== item.game.instance_id) return;
        const name = item.patches.find(p => p.selection_id ? p.selection_id === task.selection_id : p.release_id === task.release_id)?.name ?? task.selection_id ?? task.release_id ?? t("补丁", "Patch");
        showTask(item.game.appid, game, name, finishTask);
      }).catch(() => {});
    };
    const leave = () => { tasks.dismount(); hideTask(); };
    const visibility = () => { if (document.hidden) leave(); else restoreTask(); };
    restoreTask();
    document.addEventListener("visibilitychange", visibility);
    window.addEventListener("pagehide", leave);
    return () => {
      mounted.current = false;
      document.removeEventListener("visibilitychange", visibility);
      window.removeEventListener("pagehide", leave);
      leave();
    };
  }, []);
  useLayoutEffect(() => { if (contentRef.current) contentRef.current.scrollTop = panelScroll.current[activePanel] ?? 0; }, [activePanel]);
  function navigatePanel(next: string) {
    if (next === activePanel) return;
    const target = `${base}/${next}`;
    // The sidebar exposes its own switcher, which replaces the URL instead of
    // growing browser history; fall back to a normal navigation before it
    // registers on the first render.
    if (navigate.current) navigate.current(target); else Navigation.Navigate(target);
  }
  function chooseRelease(next: string) { setSelectedKey(next); setSelectedDownload(""); setPreview(null); }
  function changeGameSource(sourceId: string, subscribed: boolean) {
    void session.work(t("正在更新此游戏的订阅源…", "Updating sources for this game…"), async () => {
      await setGameSource(item.game.appid, sourceId, subscribed);
      session.invalidateDiscovery(sourceId, item.game.appid);
      await session.refreshSources();
    }, () => {
      session.setFeedback({ note: t("此游戏的订阅源已更新。", "Sources for this game have been updated.") }, item.game.instance_id);
    }, item.game.instance_id);
  }
  function finishTask(task: TaskSnapshot) {
    const instance = task.instance_id ?? item.game.instance_id;
    if (task.result?.state === "needs_recovery" || task.result?.recovery?.required) {
      if (task.result?.transaction_id) record(task.result);
      const diagnostic = task.result?.recovery?.code ?? task.result?.error ?? task.error ?? "needs_recovery";
      refreshAfterMutation(undefined, t("安装仍需恢复：{0}{1}", "Installation still needs recovery: {0}{1}", reason(diagnostic), task.result?.recovery?.detail ? ` · ${task.result.recovery.detail}` : ""), instance);
    } else if (task.state === "completed") {
      const tx = task.result;
      if (tx?.transaction_id) record(tx);
      const cleanup = task.result?.cleanup;
      const message = [tx ? installationResult(tx) : t("文件已解压到目标目录，正在刷新状态。", "Files were extracted to the destination. Refreshing status."),
        cleanup ? cacheClearNote(cleanup) : ""].filter(Boolean).join(" ");
      refreshAfterMutation(message, undefined, instance);
    } else if (task.state === "failed") {
      const error = task.result
        ? installationResult(task.result)
        : `${reason(task.error ?? t("任务失败，请检查操作记录。", "Task failed. Check the activity history."))}${task.error_detail ? ` · ${task.error_detail}` : ""}`;
      session.setFeedback({ error }, instance);
      refreshAfterMutation(undefined, error, instance);
    } else if (task.state === "cancelled") {
      refreshAfterMutation(t("任务已安全取消。", "Task canceled safely."), undefined, instance);
    }
  }
  async function beginInstall() {
    const input = installInput(patch);
    if (input === null || !patch || busy || tasks.isBusy()) return;
    try {
      const operation = primaryAction.operation;
      const key = `${item.game.instance_id}\0${identity}\0${operation}\0${input}`;
      const requestId = pendingRequestIds.get(key) ?? crypto.randomUUID();
      pendingRequestIds.set(key, requestId);
      hideTask();
      const pending = tasks.startInstall(item.game.instance_id, patch.selection_id!, operation, requestId);
      showTask(item.game.appid, game, patch.name, finishTask);
      await pending;
      pendingRequestIds.delete(key);
    }
    catch (e) { hideTask(); session.setFeedback({ error: reason(String(e)) }, item.game.instance_id); }
  }
  async function copyPath(path: string) {
    try { await navigator.clipboard.writeText(path); }
    catch (error) { session.setFeedback({ error: t("复制失败：{0}", "Could not copy: {0}", String(error)) }, item.game.instance_id); }
  }
  async function beginManualInstall() {
    const input = manualDownloadInput(candidate, manualUrl);
    if (!input || !candidate || busy || tasks.isBusy()) return;
    const key = manualDownloadRequestKey(item.game.instance_id, input);
    const requestId = pendingRequestIds.get(key) ?? crypto.randomUUID();
    pendingRequestIds.set(key, requestId);
    try {
      hideTask();
      const pending = tasks.startInstall(item.game.instance_id, null, "overwrite", requestId, input);
      showTask(item.game.appid, game, candidate.patch_title, finishTask);
      await pending;
      pendingRequestIds.delete(key);
    } catch (error) { hideTask(); session.setFeedback({ error: reason(String(error)) }, item.game.instance_id); }
  }
  function viewPreview() {
    if (!patch || busy) return;
    setPreview(null);
    void session.work(t("正在检查文件变更…", "Checking file changes…"), () => previewRpc(item.game.instance_id, patch.selection_id!), setPreview, item.game.instance_id);
  }
  const gameTask = Object.values(sourceTasks).find(task => !sourceTaskTerminal(task.state)
    && sourceTaskTargets(task, item.game.instance_id, item.game.appid));
  const matchStatus = item.discovery?.status;
  function rematch() {
    const hints = [item.game.localized_name, item.game.name, game].map(value => value?.trim() ?? "").filter(Boolean);
    void session.rematchGame(item.game.instance_id, item.game.appid, [...new Set(hints)].slice(0, 3));
  }
  const common = <>{busy && <Status>{busy}</Status>}{error && <Status warning>{error}</Status>}{note && <Status>{note}</Status>}
    </>;
  const selection = entries.length > 1 ? <Row><DropdownItem label={t("选择补丁", "Choose a patch")} layout="below"
    rgOptions={entries.map(entry => ({ data: entry.key, label: entry.kind === "installable" ? entry.patch.name : `${entry.candidate.patch_title} · ${entry.candidate.version_raw || t("版本待确认", "Version unconfirmed")} · ${candidateLanguage(entry.candidate)} · ${candidateSource(entry.candidate)}` }))}
    selectedOption={selectedKey} onChange={option => chooseRelease(option.data)} /></Row> : null;
  const patchCandidate = item.discovery?.candidates.find(value => value.candidate_id === patch?.candidate_id);
  const patches = <div className="patch-page" ref={activePanel === "patches" ? contentRef : undefined} onScroll={e => panelScroll.current.patches = e.currentTarget.scrollTop}>
    {common}
    <PanelSection>
      <Row><GameArtwork key={item.game.instance_id} appid={item.game.appid} /></Row>
      {owned.some(needsRecovery) && <Row><Status warning>{t("有未完成的操作需要处理。", "An unfinished operation needs your attention.")}</Status><Action onClick={() => navigatePanel("records")}>{t("查看操作记录", "View activity history")}</Action></Row>}
    </PanelSection>
    {selection && <PanelSection>{selection}</PanelSection>}
    {candidate ? <>
      <PanelSection title={t("安装补丁", "Install patch")}>
        <Row><Status>{t("未找到下载链接", "No download link found")}</Status></Row>
        <Row><Action onClick={() => setManualLinkExpanded(value => !value)}>{t("手动输入下载链接", "Enter a download link")}{manualLinkExpanded ? " ▴" : " ▾"}</Action></Row>
        {manualLinkExpanded && <>
          <Row><TextField label={t("ZIP / EXE 下载直链", "Direct ZIP / EXE download link")} value={manualUrl} onChange={e => setManualUrl(e.target.value)} /></Row>
          <Row><Status>{t("请输入可直接下载 ZIP / EXE 文件的 HTTP 或 HTTPS 链接；不支持网盘分享页和提取码。安装时请关闭游戏并暂停 Steam 更新。", "Enter an HTTP or HTTPS link that downloads a ZIP or EXE file directly. File-sharing pages and access codes are not supported. Close the game and pause Steam updates before installing.")}</Status></Row>
          <Row><Action disabled={!manualDownloadInput(candidate, manualUrl) || !!busy || tasks.isBusy()} onClick={() => void beginManualInstall()}>{t("下载安装补丁", "Download and install patch")}</Action></Row>
        </>}
      </PanelSection></> : !patch ? <PanelSection><Row><Status>{t("暂无补丁结果", "No patch results yet")}</Status><Action onClick={() => navigatePanel("sources")}>{t("游戏订阅", "Game sources")}</Action></Row></PanelSection> : <>
      {selected?.kind === "installable" && selected.choices.length > 1 && <PanelSection title={t("下载文件与镜像", "Downloads and mirrors")}><Row><DropdownItem label={t("选择下载项", "Choose a download")} layout="below" selectedOption={patch.selection_id ?? patch.release_id} rgOptions={selected.choices.map(p => ({ data: p.selection_id ?? p.release_id, label: `${p.download_label || t("来源下载", "Source download")} · ${p.download_url ? downloadFileName(p.download_url) : p.name}` }))} onChange={option => { setSelectedDownload(option.data); setPreview(null); }} /></Row></PanelSection>}
      <PanelSection title={installed ? t("覆盖安装", "Overwrite installation") : t("安装补丁", "Install patch")}>
        <Row><Status>{t("安装时请关闭游戏并暂停 Steam 更新。", "Close the game and pause Steam updates before installing.")}</Status></Row>
        {actionBlockers.map((blocker, i) => <Row key={`action-${blocker.code}-${i}`}><Status warning>{reason(blocker.code)}{blocker.detail ? ` · ${blocker.detail}` : ""}</Status></Row>)}
        {previewAvailable && <>
          <Row><Action disabled={!!busy || tasks.isBusy()} onClick={viewPreview}>{t("查看文件变更（只读）", "View file changes (read-only)")}</Action></Row>
          {preview && <Row><Status>{preview.changes.length ? preview.changes.map(change => t("{0}：{1}", "{0}: {1}", change.action, change.path)).join(t("；", "; ")) : preview.blockers.length ? preview.blockers.map(reason).join(t("；", "; ")) : t("暂无文件变更。", "No file changes yet.")}</Status></Row>}
        </>}
        <Row><Action disabled={!primaryAvailable || !!busy || tasks.isBusy()} onClick={() => void beginInstall()}>{primaryAction.label === "overwrite" ? t("覆盖安装补丁", "Reinstall patch with overwrite") : t("安装补丁", "Install patch")}</Action></Row>
        {!patch.download_url && !primaryAvailable && <Row><Status>{t("未找到下载链接", "No download link found")}</Status></Row>}
      </PanelSection>
    </>}
    {entries.length > 0 && <PatchDetails key={item.game.instance_id}>
      {candidate ? <CandidateDetails candidate={candidate} game={item.game} /> : patch && <>
        <InfoRow label={t("补丁", "Patch")}>{patch.name}</InfoRow>
        <InfoRow label={t("匹配源", "Matching source")}>{sourceInfo(patch, report?.sources)}</InfoRow>
        <InfoRow label={t("当前状态", "Current status")}>{patchState(patch.detection.status)}</InfoRow>
        <InfoRow label={t("兼容性", "Compatibility")}>{workflowState(patch.compatibility)}</InfoRow>
        <InfoRow label={t("安装方式", "Installation method")}>{workflowState(patch.support_level)}</InfoRow>
        {(patch.support_level === "publisher_exe" || patch.compatibility === "manual_selection_required") && patchCandidate && <>
          <InfoRow label={t("补丁语言", "Patch language")}>{candidateLanguage(patchCandidate)}</InfoRow>
          <InfoRow label={t("补丁版本", "Patch version")}>{patchCandidate.version_raw || t("请核对来源说明", "Check the source instructions")}</InfoRow>
          <InfoRow label={t("适用条件", "Requirements")} below>{candidateConditions(patchCandidate, item.game)}</InfoRow>
        </>}
        {patch.download_url && <>
          <InfoRow label={t("下载文件", "Download file")} below>{downloadFileName(patch.download_url)}</InfoRow>
          {patch.download_label && <InfoRow label={t("下载项", "Download option")}>{patch.download_label}</InfoRow>}
          <InfoRow label={t("下载地址", "Download URL")} below>{patch.download_url}</InfoRow>
        </>}
        <Row><Action onClick={() => openSource(patch.source_page)}>{t("打开来源网页 ↗", "Open source website ↗")}</Action></Row>
      </>}
    </PatchDetails>}
    <PanelSection title={t("查找补丁", "Find patches")}>
      {gameTask && <Row><QueryProgress task={gameTask} /><Action onClick={() => void session.cancelSourceTask(gameTask.task_id)}>{t("取消查询", "Cancel search")}</Action></Row>}
      <Row><Action disabled={!!busy || !!gameTask} onClick={rematch}>{t("重新查询", "Search again")}</Action></Row>
    </PanelSection>
    <PanelSection title={t("游戏信息", "Game information")}>
      <InfoRow label="AppID">{item.game.appid}</InfoRow>
      <InfoRow label="Build">{item.game.buildid ?? t("未知", "Unknown")}</InfoRow>
      <Row><Action onClick={() => setPathsExpanded(value => !value)}>{t("安装路径与游戏库", "Installation and library paths")}{pathsExpanded ? " ▴" : " ▾"}</Action></Row>
      {pathsExpanded && <>
        <InfoRow label={t("安装路径", "Installation path")} below>{item.game.install_path}</InfoRow>
        <Row><Action onClick={() => void copyPath(item.game.install_path)}>{t("复制安装路径", "Copy installation path")}</Action></Row>
        <InfoRow label={t("游戏库", "Library")} below>{item.game.library_path}</InfoRow>
        <Row><Action onClick={() => void copyPath(item.game.library_path)}>{t("复制游戏库路径", "Copy library path")}</Action></Row>
      </>}
    </PanelSection>
  </div>;
  const records = <div className="patch-page" ref={activePanel === "records" ? contentRef : undefined} onScroll={e => panelScroll.current.records = e.currentTarget.scrollTop}>
    {common}
    {unfinished.length > 0 && <PanelSection title={t("未完成的操作", "Unfinished operations")}><Row><Status warning>{t("以下解压记录已中断；整理记录不会恢复或删除游戏文件，历史记录保持只读。", "These extraction records were interrupted. Resolving the records will not restore or delete game files. History remains read-only.")}</Status></Row>
      {unfinished.map(tx => <Row key={tx.transaction_id}><Status>{transactionGameName(report?.installs ?? [], tx.instance_id)} · {workflowState(tx.state)}</Status></Row>)}
      <Row><Action disabled={!!busy} onClick={() => void session.work(t("正在整理中断记录…", "Resolving interrupted records…"), recover, values => {
        values.forEach(record); refreshAfterMutation(t("中断记录已整理，请检查结果；已写入文件保持原样。", "Interrupted records have been resolved. Check the results; files already written are unchanged."), undefined, item.game.instance_id);
      }, item.game.instance_id)}>{t("整理中断记录", "Resolve interrupted records")}</Action></Row>
    </PanelSection>}
    <PanelSection title={t("当前游戏记录", "This game's history")}>{owned.length ? owned.map(tx => <Row key={tx.transaction_id}><Status>{tx.selection_id ?? tx.release_id ?? tx.content_id ?? tx.transaction_id} · {workflowState(tx.state)}{tx.direct ? "" : t(" · 历史记录（只读）", " · Archived history (read-only)")}{tx.error ? ` · ${reason(tx.error)}` : ""}</Status>
      </Row>)
      : <Row><Status>{t("没有本工具的操作记录。", "PatchHub has no activity history for this game.")}</Status></Row>}</PanelSection>
  </div>;
  const sources = <div className="patch-page" ref={activePanel === "sources" ? contentRef : undefined} onScroll={e => { panelScroll.current.sources = e.currentTarget.scrollTop; }}>
    {common}
    <Status>{t("选择用于此游戏的订阅源。关闭后不再从该源匹配补丁；选择按游戏编号保存。", "Choose the sources to use for this game. Disabled sources will not be searched for patches. Your choices are saved by game ID.")}</Status>
    {matchStatus === "fallback_match" && <Row><Status>{t("索引源未命中，补丁由 HGamer 补查得到。", "No indexed source matched. HGamer found this patch through an on-demand search.")}</Status></Row>}
    {matchStatus === "no_match" && <Row><Status>{t("已启用来源中未找到补丁。", "No patches found in the enabled sources.")}</Status></Row>}
    {item.sources?.length ? item.sources.map(source => <PanelSection key={source.id} title={report?.sources?.find(current => current.id === source.id)?.name ?? source.name}>
      <Row><ToggleField label={t("用于此游戏", "Use for this game")} checked={source.subscribed} disabled={!!busy}
        onChange={subscribed => changeGameSource(source.id, subscribed)} /></Row>
      <InfoRow label={t("游戏匹配", "Game match")}>{source.matched || item.discovery?.candidates.some(candidate => candidate.source_id === source.id && candidateMatched(candidate))
        ? t("已找到此游戏的补丁", "A patch was found for this game")
        : source.role === "fallback_indexer" ? t("本次未在此来源找到候选", "No candidate found in this source during this search") : t("未在此来源找到候选", "No candidate found in this source")}</InfoRow>
      {source.role === "fallback_indexer" && <Row><Status>{t("补查源：仅在重新匹配时按游戏查询，不参与自动更新。", "On-demand source: searched for individual games when matching again; excluded from automatic updates.")}</Status></Row>}
      {!source.enabled && <Row><Status warning>{t("此源已在全局设置中停用，当前不会参与匹配。", "This source is disabled in Settings and will not be searched.")}</Status></Row>}
      <Row><Action onClick={() => openSource(source.pages[0])}>{t("打开来源网页 ↗", "Open source website ↗")}</Action></Row>
    </PanelSection>) : <PanelSection><Row><Status>{t("尚未配置订阅源，请从主面板的全局设置添加。", "No sources configured. Add one in Settings from the main panel.")}</Status></Row></PanelSection>}
  </div>;
  const navPages: ComponentProps<typeof SidebarNavigation>["pages"] = [
    { identifier: `${base}/patches`, route: `${base}/patches`, title: t("补丁管理", "Patch management"), hideTitle: true, visible: true, content: patches },
    { identifier: `${base}/records`, route: `${base}/records`, title: t("操作记录", "Activity history"), hideTitle: true, visible: true, content: records },
    "separator", { identifier: `${base}/sources`, route: `${base}/sources`, title: t("游戏订阅", "Game sources"), hideTitle: true, visible: true, content: sources },
  ];
  // The decky SidebarNavigation resolves the visible page from page.route
  // against the URL and switches by replacing the URL. `fnSetNavigateToPage`
  // receives the internal switcher, so panel jumps reuse it instead of pushing
  // history, and `disableRouteReporting` leaves Steam's own router untouched.
  // `showTitle` renders the non-focusable two-line header at the top of the
  // page list (native PagedSettings only renders `title` when it is true).
  const navigation = { title: <div className="patch-nav-header"><span className="patch-nav-tool">PatchHub</span><span className="patch-nav-game" title={game}>{game}</span></div>, showTitle: true, page: `${base}/${activePanel}`, pages: navPages,
    fnSetNavigateToPage: (setter: (route: string) => void) => { navigate.current = setter; },
    disableRouteReporting: true } as unknown as ComponentProps<typeof SidebarNavigation>;
  return <SidebarNavigation {...navigation} />;
}

function SourceCard({ source, busy, expanded, onToggle, task, changeSources, onUpdateSource, onCancelTask, onInterval, onEditScript, onRemoveSource }: {
  source: SourceSubscription; busy: boolean; expanded: boolean; onToggle: () => void; task?: SourceTaskSnapshot;
  changeSources: (action: () => Promise<SourceSubscription[]>, affectsMatching?: boolean) => void;
  onUpdateSource: (sourceId: string, force: boolean) => void;
  onCancelTask: (taskId: string) => void;
  onInterval: (sourceId: string, hours: number) => void;
  onEditScript: (sourceId?: string, readOnly?: boolean) => void;
  onRemoveSource: (sourceId: string) => void;
}) {
  const publisher = source.role !== "fallback_indexer";
  const builtin = source.origin === "builtin";
  const [name, setName] = useState(source.name);
  const [confirming, setConfirming] = useState(false);
  useEffect(() => setName(source.name), [source.name]);
  const summary = sourceCardSummary(source, task);
  const contentId = `patch-source-${encodeURIComponent(source.id)}`;
  const updating = !!(task && !sourceTaskTerminal(task.state));
  return <div className="patch-source-card">
    <Focusable className="patch-source-header">
      <Button className="patch-source-heading" aria-expanded={expanded} aria-controls={contentId} onClick={onToggle}>
        <span className="patch-source-heading-main"><span className="patch-source-heading-name">{source.name}</span>
          <span className="patch-source-heading-arrow" aria-hidden="true">{expanded ? "▾" : "▸"}</span></span>
        <span className="patch-source-heading-state">{source.enabled ? t("已启用", "Enabled") : t("已停用", "Disabled")}</span>
        {summary && <span className={`patch-source-heading-task${summary.warning ? " patch-warning" : ""}`}>{summary.text}</span>}
      </Button>
      {publisher && <Button className="patch-source-refresh" aria-label={t("更新 {0}", "Update {0}", source.name)} disabled={busy || updating}
        onClick={() => onUpdateSource(source.id, false)}><span aria-hidden="true">↻</span></Button>}
    </Focusable>
    {expanded && <div id={contentId} className="patch-source-body" role="group" aria-label={source.name}>
      <Row><TextField label={t("来源名称", "Source name")} value={name} disabled={busy} onChange={e => setName(e.target.value)} /></Row>
      <Row><Action disabled={busy || !name.trim() || name.trim() === source.name}
        onClick={() => changeSources(() => setSourceName(source.id, name), false)}>{t("保存名称", "Save name")}</Action></Row>
      {source.script && <>
        {builtin
          ? <>
            <Row><Status>{t("内置来源随版本更新，脚本只读。", "Built-in sources are updated with the app. Their scripts are read-only.")}</Status></Row>
            <Row><Action disabled={busy} onClick={() => onEditScript(source.id, true)}>{t("查看脚本", "View script")}</Action></Row>
          </>
          : <>
            <Row><Action disabled={busy} onClick={() => onEditScript(source.id)}>{t("编辑脚本", "Edit script")}</Action></Row>
            {confirming
              ? <Row>
                <Status>{t("删除后该来源不再参与更新和匹配；本机缓存文件保留但不再生效。", "Deleting this source removes it from updates and matching. Its local cache files will remain but will no longer be used.")}</Status>
                <Action disabled={busy} onClick={() => { setConfirming(false); onRemoveSource(source.id); }}>{t("确认删除", "Confirm deletion")}</Action>
                <Action disabled={busy} onClick={() => setConfirming(false)}>{t("取消", "Cancel")}</Action>
              </Row>
              : <Row><Action disabled={busy} onClick={() => setConfirming(true)}>{t("删除来源", "Delete source")}</Action></Row>}
          </>}
      </>}
      <InfoRow label={t("站点", "Website")} below>{source.pages.join(" · ")}</InfoRow>
      <InfoRow label={t("访问域名", "Allowed request domains")} below>{source.page_hosts?.length ? source.page_hosts.join(" · ") : t("无", "None")}</InfoRow>
      <InfoRow label={t("下载域名", "Allowed download domains")} below>{source.download_hosts?.length ? source.download_hosts.join(" · ") : t("无", "None")}</InfoRow>
      {publisher && <>
        <InfoRow label={t("索引条目", "Index entries")}>{source.entry_count} {t("条 · 修订", "entries · Revision")} {source.revision}</InfoRow>
        <InfoRow label={t("索引覆盖", "Index coverage")}>{sourceCoverageText(source)}</InfoRow>
        <InfoRow label={t("最近成功", "Last successful update")}>{sourceLastSuccessText(source)}</InfoRow>
        <InfoRow label={t("自动更新", "Automatic updates")}>{sourceNextDueText(source)}</InfoRow>
      </>}
      <InfoRow label={t("最近尝试", "Last attempt")}>{sourceLastAttemptText(source)}</InfoRow>
      <Row><ToggleField label={t("启用 {0}", "Enable {0}", source.name)} checked={source.enabled} disabled={busy}
        onChange={enabled => changeSources(() => setSourceEnabled(source.id, enabled))} /></Row>
      {publisher ? <>
        <Row><DropdownItem label={t("自动更新间隔", "Automatic update interval")} layout="below" rgOptions={sourceIntervalOptions()}
          selectedOption={source.interval_hours} onChange={option => onInterval(source.id, option.data)} /></Row>
        {task && !sourceTaskTerminal(task.state)
          ? <Row><Status>{sourceTaskStatusText(task)}</Status><Action onClick={() => onCancelTask(task.task_id)}>{t("取消更新", "Cancel update")}</Action></Row>
          : <Row><Action disabled={busy} onClick={() => onUpdateSource(source.id, false)}>{t("手动更新", "Update now")}</Action></Row>}
      </> : <Row><Status>{t("补查源：仅对单个游戏查询，不参与定时更新，也没有更新间隔。", "On-demand sources are searched for individual games. They do not use scheduled updates or an update interval.")}</Status></Row>}
    </div>}
  </div>;
}

function SourcesPage({ report, busy, tasks, expandedSources, onToggleSource, changeSources, onUpdateSource, onCancelTask, onInterval, onMatchGames, onEditScript, onRemoveSource }: {
  expandedSources: Record<string, boolean>; onToggleSource: (sourceId: string) => void;
  report: ScanResult | null; busy: boolean; tasks: SourceTaskSnapshot[];
  changeSources: (action: () => Promise<SourceSubscription[]>, affectsMatching?: boolean) => void;
  onUpdateSource: (sourceId: string, force: boolean) => void;
  onCancelTask: (taskId: string) => void;
  onInterval: (sourceId: string, hours: number) => void;
  onMatchGames: () => void;
  onEditScript: (sourceId?: string, readOnly?: boolean) => void;
  onRemoveSource: (sourceId: string) => void;
}) {
  const sources = report?.sources ?? [];
  const publishers = sources.filter(source => source.role !== "fallback_indexer");
  const fallbacks = sources.filter(source => source.role === "fallback_indexer");
  const taskFor = (sourceId: string) => tasks.find(task => task.kind === "update_source" && task.key === sourceId);
  const pendingPublisherIds = publishers.filter(source => source.enabled && !taskFor(source.id)).map(source => source.id);
  return <div className="patch-page">
    <Status>{t("全局设置，对所有游戏生效。索引源按间隔抓取目录并建立本地索引；补查源（包括 HGamer 与脚本来源）按游戏实时查询，不参与索引定时更新。", "These settings apply to every game. Indexed sources periodically fetch catalogs to build a local index. On-demand sources, including HGamer and script sources, search for individual games as needed and are excluded from scheduled index updates.")}</Status>
    <PanelSection title={t("匹配游戏", "Match games")}><Row><Action disabled={busy} onClick={onMatchGames}>{t("匹配全部游戏", "Match all games")}</Action></Row>
      <Row><Status>{t("来源更新后使用已更新的索引增量匹配当前游戏库；单个游戏可在游戏详情重新匹配。", "After updating a source, its refreshed index is used to update matches for your current library. You can also match one game again from its details page.")}</Status></Row></PanelSection>
    {!!tasks.length && <PanelSection title={t("来源任务", "Source tasks")}>{tasks.map(task => <Row key={task.task_id}>
      <Status>{sourceTaskStatusText(task)}</Status><Action onClick={() => onCancelTask(task.task_id)}>{t("取消", "Cancel")}</Action>
    </Row>)}</PanelSection>}
    <PanelSection title={t("索引源", "Indexed sources")}>
      {!!publishers.length && <Row><Action disabled={busy || !pendingPublisherIds.length}
        onClick={() => pendingPublisherIds.forEach(id => onUpdateSource(id, false))}>{t("全部更新", "Update all")}</Action></Row>}
      {publishers.map(source => <SourceCard key={source.id} source={source} busy={busy}
        expanded={expandedSources[source.id] === true} onToggle={() => onToggleSource(source.id)} task={taskFor(source.id)}
        changeSources={changeSources} onUpdateSource={onUpdateSource} onCancelTask={onCancelTask} onInterval={onInterval} onEditScript={onEditScript} onRemoveSource={onRemoveSource} />)}
      {!publishers.length && <Row><Status>{t("尚未配置索引源。", "No indexed sources configured.")}</Status></Row>}
    </PanelSection>
    <PanelSection title={t("补查源", "On-demand sources")}>
      {fallbacks.map(source => <SourceCard key={source.id} source={source} busy={busy}
        expanded={expandedSources[source.id] === true} onToggle={() => onToggleSource(source.id)}
        changeSources={changeSources} onUpdateSource={onUpdateSource} onCancelTask={onCancelTask} onInterval={onInterval} onEditScript={onEditScript} onRemoveSource={onRemoveSource} />)}
      {!fallbacks.length && <Row><Status>{t("尚未配置补查源。", "No on-demand sources configured.")}</Status></Row>}
    </PanelSection>
    <PanelSection title={t("脚本来源", "Script sources")}><Row><Action disabled={busy} onClick={() => onEditScript()}>{t("导入脚本来源", "Import script source")}</Action></Row></PanelSection>
  </div>;
}

function GlobalCache() {
  const state = useSyncExternalStore(session.subscribe, session.getSnapshot);
  const { busy } = state;
  const { error, note } = feedbackFor(state);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [cache, setCache] = useState<CacheInventory | null>(null);
  const [cacheError, setCacheError] = useState("");
  const [gameCache, setGameCache] = useState<CacheInventory | null>(null);
  const [gameCacheError, setGameCacheError] = useState("");
  const [backups, setBackups] = useState<BackupInventory | null>(null);
  const [backupError, setBackupError] = useState("");
  const [failed, setFailed] = useState(false);
  const sourceBusy = Object.values(state.sourceTasks).some(task => !sourceTaskTerminal(task.state));
  useEffect(() => {
    let live = true;
    getSettings().then(value => { if (live) setSettings(value); }).catch(() => { if (live) setFailed(true); });
    cacheStatus().then(value => { if (live) setCache(value); }).catch(() => { if (live) setCacheError(t("读取下载缓存占用失败。", "Could not read download cache usage.")); });
    gameCacheStatus().then(value => { if (live) setGameCache(value); }).catch(() => { if (live) setGameCacheError(t("读取本地游戏数据缓存占用失败。", "Could not read local game data cache usage.")); });
    backupStatus().then(value => { if (live) setBackups(value); }).catch(() => { if (live) setBackupError(t("读取安装备份占用失败。", "Could not read installation backup usage.")); });
    return () => { live = false; };
  }, []);
  const toggle = (enabled: boolean) => void session.work(enabled ? t("正在开启自动清理…", "Enabling automatic cleanup…") : t("正在关闭自动清理…", "Disabling automatic cleanup…"),
    () => setAutoCleanup(enabled),
    value => { setSettings(value); session.update({ note: autoCleanupNote(value.auto_cleanup) }); });
  const clean = () => {
    void session.work(t("正在清理下载缓存…", "Clearing download cache…"), async () => {
      const result = await clearCache();
      try { setCache(await cacheStatus()); setCacheError(""); }
      catch { setCache(null); setCacheError(t("清理已返回，但刷新下载缓存占用失败，请重开页面查看。", "Cleanup returned, but download cache usage could not refresh. Reopen this page to check it.")); }
      return result;
    }, value => {
        session.update({ note: cacheClearNote(value) });
      });
  };
  const cleanGameCache = () => {
    void session.work(t("正在清理本地游戏数据缓存…", "Clearing local game data cache…"), async () => {
      const result = await cleanupGameCache();
      try { setGameCache(await gameCacheStatus()); setGameCacheError(""); }
      catch { setGameCache(null); setGameCacheError(t("清理已返回，但刷新本地游戏数据缓存占用失败，请重开页面查看。", "Cleanup returned, but local game data cache usage could not refresh. Reopen this page to check it.")); }
      try { await session.refreshSources(); } catch { /* 刷新失败不覆盖清理结果 */ }
      try { await session.refresh(); } catch { /* 刷新失败不覆盖清理结果 */ }
      return result;
    }, value => {
      session.update({ note: gameCacheClearNote(value) });
    });
  };
  const cleanBackups = () => void session.work(t("正在清理全部安装备份…", "Clearing all installation backups…"), async () => {
    const result = await cleanupBackups();
    try { setBackups(await backupStatus()); setBackupError(""); }
    catch { setBackups(null); setBackupError(t("清理已返回，但刷新备份占用失败，请重开页面查看。", "Cleanup returned, but backup usage could not refresh. Reopen this page to check it.")); }
    return result;
  }, value => session.update({ note: backupClearNote(value) }));
  return <div className="patch-page">
    <div>{busy && <Status>{busy}</Status>}{error && <Status warning>{error}</Status>}{note && <Status>{note}</Status>}</div>
    <Status>{t("全局设置，对所有游戏生效。", "These settings apply to every game.")}</Status>
    <PanelSection title={t("下载缓存", "Download cache")}>
      {settings ? <>
        <Row><ToggleField label={t("安装成功后自动删除下载缓存", "Clear download cache after successful installation")} checked={settings.auto_cleanup} disabled={!!busy} onChange={toggle} /></Row>
        <InfoRow label={t("当前占用", "Current usage")}>{cache ? cacheSummary(cache) : cacheError || t("正在统计下载缓存…", "Measuring download cache…")}</InfoRow>
        <Row><Status>{settings.auto_cleanup ? t("安装成功后删除本次下载的补丁包。", "The downloaded patch archive will be deleted after a successful installation.") : t("缓存将保留直至手动清理。", "Cached files will remain until you clear them manually.")}</Status></Row>
        {cache?.diagnostics.map((failure, index) => <Row key={index}><Status warning>{failure.detail || failure.code}</Status></Row>)}
        <Row><Action disabled={!!busy} onClick={clean}>{t("清理下载缓存", "Clear download cache")}</Action></Row>
      </> : <Row><Status warning={failed}>{failed ? t("读取缓存设置失败。", "Could not load cache settings.") : t("正在读取缓存设置…", "Loading cache settings…")}</Status></Row>}
    </PanelSection>
    <PanelSection title={t("本地游戏数据缓存", "Local game data cache")}>
      <InfoRow label={t("当前占用", "Current usage")}>{gameCache ? cacheSummary(gameCache) : gameCacheError || t("正在统计本地游戏数据缓存…", "Measuring local game data cache…")}</InfoRow>
      <Row><Status>{t("清理本地缓存的订阅源索引、游戏详情、匹配结果和更新状态记录；清理后需要重新刷新订阅源或匹配游戏。游戏文件、已安装补丁、订阅配置及自定义导入脚本会保留。", "Clear cached source indexes, game details, matches and update status records. You will need to refresh sources or match games again. Game files, installed patches, source settings and imported scripts will be kept.")}</Status></Row>
      {sourceBusy && <Row><Status warning>{t("有订阅源更新或游戏匹配任务正在进行，请任务结束后重试。", "A source update or game matching task is running. Try again when it finishes.")}</Status></Row>}
      {gameCache?.diagnostics.map((failure, index) => <Row key={index}><Status warning>{failure.detail || failure.code}</Status></Row>)}
      <Row><Action disabled={!!busy || sourceBusy} onClick={cleanGameCache}>{t("清理游戏缓存", "Clear game cache")}</Action></Row>
    </PanelSection>
    <PanelSection title={t("安装备份", "Installation backups")}>
      <InfoRow label={t("当前占用", "Current usage")}>{backups ? backupSummary(backups) : backupError || t("正在统计安装备份…", "Measuring installation backups…")}</InfoRow>
      <Row><Status>{t("删除所有安装备份，包括中断任务留下的备份；清理后无法用这些备份恢复原文件。", "Delete all installation backups, including those left by interrupted tasks. You will no longer be able to restore original files from these backups.")}</Status></Row>
      {backups?.failures.map((failure, index) => <Row key={index}><Status warning>{failure.detail || failure.code}</Status></Row>)}
      <Row><Action disabled={!!busy} onClick={cleanBackups}>{t("清理全部安装备份", "Clear all installation backups")}</Action></Row>
    </PanelSection>
  </div>;
}

function GlobalAbout() {
  return <div className="patch-page">
    <Status>{t("全局设置，对所有游戏生效。", "These settings apply to every game.")}</Status>
    <AppUpdatePanel />
  </div>;
}

function GlobalRemote() {
  const [status, setStatus] = useState<RemoteStatus | null>(null);
  const [address, setAddress] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const url = status?.url;
  const key = status?.access_key;
  const live = useRef(true);
  const read = async () => {
    setBusy(true);
    setError("");
    try {
      const value = await getRemoteStatus();
      if (!live.current) return;
      setStatus(value);
      setAddress(previous => value.enabled && value.url ? new URL(value.url).hostname
        : value.addresses.includes(previous) ? previous : value.addresses[0] ?? "");
    } catch (failure) {
      if (live.current) setError(t("读取 Remote 状态失败：{0}", "Could not load Remote status: {0}", String(failure)));
    } finally { if (live.current) setBusy(false); }
  };
  useEffect(() => {
    live.current = true;
    void read();
    return () => { live.current = false; };
  }, []);
  async function toggle(enabled: boolean) {
    setBusy(true);
    setError("");
    try {
      const value = await (enabled ? startRemote(address) : stopRemote());
      if (live.current) setStatus(value);
    } catch (failure) {
      if (live.current) setError(t("Remote {0}失败：{1}", "Remote {0} failed: {1}", enabled ? t("启动", "Start") : t("关闭", "Close"), String(failure)));
    } finally { if (live.current) setBusy(false); }
  }
  function openRemote(url: string) {
    setError("");
    try {
      SteamClient.System.OpenInSystemBrowser(url);
    } catch (failure) {
      setError(t("无法打开 Remote 网页：{0}", "Could not open the Remote webpage: {0}", String(failure)));
    }
  }
  async function copyKey(key: string) {
    setError("");
    try {
      await navigator.clipboard.writeText(key);
      toaster.toast({ title: "PatchHub Remote", body: t("已复制密钥", "Access key copied") });
    } catch (failure) {
      if (live.current) setError(t("复制密钥失败：{0}", "Could not copy access key: {0}", String(failure)));
    }
  }
  return <div className="patch-page">
    <Status>{t("在可信局域网中的电脑或手机打开访问地址，输入访问密钥即可管理这台设备的全局来源。HTTP 连接以明文传输。", "Open this address on a computer or phone on your trusted local network, then enter the access key to manage this device's global sources. The HTTP connection is unencrypted.")}</Status>
    {error && <Status warning>{error}</Status>}
    <PanelSection title="Remote">
      <Row><Action disabled={busy} onClick={read}>{t("刷新状态与网络地址", "Refresh status and network addresses")}</Action></Row>
      {status && <>
        {!!status.addresses.length && <Row><DropdownItem label={t("局域网 IPv4 地址", "Local network IPv4 address")} layout="below"
          disabled={busy || status.enabled} rgOptions={status.addresses.map(value => ({ data: value, label: value }))}
          selectedOption={address} onChange={option => setAddress(option.data)} /></Row>}
        {!status.addresses.length && <Row><Status>{t("未找到可用的局域网 IPv4 地址。", "No usable local network IPv4 address found.")}</Status></Row>}
        <Row><ToggleField label={t("启用 Remote", "Enable Remote")} checked={status.enabled}
          disabled={busy || (!status.enabled && !address)} onChange={enabled => void toggle(enabled)} /></Row>
        {status.enabled && url && key && <>
          <section className="patch-remote-connection" aria-label={t("Remote 连接信息", "Remote connection details")}>
            <dl>
              <dt>{t("访问地址", "Access URL")}</dt><dd className="patch-kv-value">{url}</dd>
              <dt>{t("本次访问密钥", "Current access key")}</dt><dd className="patch-remote-pin">{key}</dd>
            </dl>
            <Focusable className="patch-actions" flow-children="right">
              <Button disabled={busy} onClick={() => openRemote(url)}>{t("打开网页", "Open webpage")}</Button>
              <Button disabled={busy} onClick={() => copyKey(key)}>{t("复制密钥", "Copy access key")}</Button>
            </Focusable>
          </section>
          <Row><Status>{t("关闭设置页后仍可访问；停用或插件卸载后停止监听，再次启用将更换密钥。", "Remote stays accessible after you close Settings. Disabling it or unloading the plugin stops the server. Enabling it again creates a new key.")}</Status></Row>
        </>}
      </>}
    </PanelSection>
  </div>;
}

function Manager() {
  const { instance, panel } = useParams<{ instance: string; panel?: string }>();
  const { report } = useSyncExternalStore(session.subscribe, session.getSnapshot);
  useEffect(() => {
    void session.ensureSnapshot();
    return session.startSourcePolling();
  }, []);
  const target = instance === sourceRoute ? instance : decodeInstance(instance ?? "");
  const item = report?.installs.find(i => i.game.instance_id === target);
  return <Focusable className="patch-full" onCancel={() => Navigation.NavigateBack()}><style>{css}</style>
    {instance === sourceRoute ? <SidebarNavigation showTitle disableRouteReporting title={<div className="patch-nav-header"><span className="patch-nav-tool">PatchHub</span><span className="patch-nav-game">{t("全局设置", "Settings")}</span></div>} page={settingsPage(panel)} pages={[
      { identifier: settingsRoutes.sources, route: settingsRoutes.sources, title: t("全局来源", "Global sources"), hideTitle: true, visible: true, content: <GlobalSources /> },
      "separator",
      { identifier: settingsRoutes.cache, route: settingsRoutes.cache, title: t("缓存管理", "Cache management"), hideTitle: true, visible: true, content: <GlobalCache /> },
      { identifier: settingsRoutes.remote, route: settingsRoutes.remote, title: "Remote", hideTitle: true, visible: true, content: <GlobalRemote /> },
      { identifier: settingsRoutes.about, route: settingsRoutes.about, title: t("关于", "About"), hideTitle: true, visible: true, content: <GlobalAbout /> },
    ]} />
      : item ? <GameManager key={instance} item={item} seg={instance!} panel={panel} />
        : <div className="patch-page"><h2>PatchHub</h2><Status>{report ? t("游戏已不在当前扫描结果中。", "This game is no longer in the current scan results.") : t("正在加载游戏列表…", "Loading games…")}</Status><Action onClick={() => Navigation.NavigateBack()}>{t("返回游戏列表", "Back to games")}</Action></div>}
  </Focusable>;
}
function GlobalSources() {
  const state = useSyncExternalStore(session.subscribe, session.getSnapshot);
  const { report, busy, sourceTasks } = state;
  const { error, note } = feedbackFor(state);
  const [editor, setEditor] = useState<{ document?: ScriptSourceDocument; readOnly?: boolean } | null>(null);
  const editorSection = useRef<HTMLDivElement>(null);
  useEffect(() => {
    void session.refreshSources().catch(failure => session.setFeedback({ error: t("刷新来源失败：{0}", "Could not refresh sources: {0}", String(failure)), note: null }));
  }, []);
  useLayoutEffect(() => {
    if (editor) editorSection.current?.scrollIntoView({ block: "start" });
  }, [editor]);
  async function editScript(sourceId?: string, readOnly = false) {
    if (session.getSnapshot().busy) return;
    if (!sourceId) { setEditor({}); return; }
    session.update({ busy: t("正在读取脚本…", "Loading script…"), busySince: Date.now() });
    try { setEditor({ document: await getScriptSource(sourceId), readOnly }); }
    catch (failure) { session.setFeedback({ error: t("读取脚本失败：{0}", "Could not load script: {0}", scriptSourceError(failure)), note: null }); }
    finally { session.update({ busy: null, busySince: null }); }
  }
  async function saveScript(code: string, sourceId: string | null, apiVersion: number) {
    if (session.getSnapshot().busy) throw Error(t("其他操作正在进行，请稍后保存", "Another operation is running. Try saving again later."));
    session.update({ busy: t("正在保存脚本…", "Saving script…"), busySince: Date.now() });
    try {
      const result = await importScriptSource(code, sourceId, apiVersion);
      session.commitScriptSource(session.getSnapshot().report?.sources ?? [], result.settings_revision);
      const initialUpdate = sourceId === null && result.rule.role === "publisher" && result.rule.enabled;
      let refreshError: string | null = null;
      try {
        session.commitSources(await listSourcesRpc());
        await session.projectRows(session.getSnapshot().report?.installs.map(row => row.game.instance_id) ?? []);
      } catch (failure) { refreshError = t("脚本已保存，但刷新来源或游戏状态失败：{0}", "The script was saved, but source or game status could not refresh: {0}", scriptSourceError(failure)); }
      if (initialUpdate) {
        await session.updateSource(result.rule.id, true);
      }
      session.setFeedback(refreshError
        ? { error: refreshError, note: null }
        : { note: initialUpdate ? t("脚本已导入，正在进行初次订阅更新。", "Script imported. Running the first source update.") : t("脚本已保存，尚未执行。请更新来源或重新匹配游戏。", "Script saved but not run yet. Update the source or match the game again."), error: null });
    } finally { session.update({ busy: null, busySince: null }); }
  }
  const tasks = Object.values(sourceTasks).filter(task => !sourceTaskTerminal(task.state));
  const changeSources = (action: () => Promise<SourceSubscription[]>, affectsMatching = true) => void session.work(t("正在更新补丁源…", "Updating patch source…"), async () => {
    const sources = await action();
    session.commitSources(sources);
    if (affectsMatching) session.invalidateDiscovery();
    return sources;
  }, () => {});
  return <><div>{busy && <Status>{busy}</Status>}{error && <Status warning>{error}</Status>}{note && <Status>{note}</Status>}</div>
    <Row><Action disabled={!!busy} onClick={() => void session.work(t("正在刷新来源…", "Refreshing sources…"), () => session.refreshSources(), () => {})}>{t("刷新来源", "Refresh sources")}</Action></Row>
    {editor && <div ref={editorSection}><ScriptSourceEditor document={editor.document} readOnly={editor.readOnly}
      onLoadPrompt={editor.document || editor.readOnly ? undefined : async () => (await getScriptSourcePrompt()).prompt}
      onSave={saveScript} onClose={() => setEditor(null)} /></div>}
    <SourcesPage report={report} busy={!!busy || !!editor} tasks={tasks} expandedSources={state.expandedSources} onToggleSource={session.toggleSourceExpanded} changeSources={changeSources}
      onUpdateSource={(sourceId, force) => void session.updateSource(sourceId, force)}
      onCancelTask={taskId => void session.cancelSourceTask(taskId)}
      onInterval={(sourceId, hours) => void session.setSourceInterval(sourceId, hours)}
      onMatchGames={() => void session.matchGames(null)} onEditScript={(sourceId, readOnly) => void editScript(sourceId, readOnly)}
      onRemoveSource={sourceId => changeSources(() => removeSourceRpc(sourceId))} />
  </>;
}

export default definePlugin(() => {
  let disposed = false;
  let notificationsStarted = false;
  let stopUpdateNotifications = () => {};
  const initialize = () => initializeConsoleLanguage(setHostLanguage).then(language => {
    if (!disposed && !notificationsStarted) {
      notificationsStarted = true;
      stopUpdateNotifications = startAppUpdateNotifications();
    }
    return language;
  });
  const initialization = createLanguageInitialization(initialize);
  const LocalizedView = ({ children }: { children: ReactNode }) => <LanguageBoundary initial={initialization.current} retry={initialization.retry}>{children}</LanguageBoundary>;
  routerHook.addRoute(route, () => <LocalizedView><Manager /></LocalizedView>);
  return { name: "PatchHub", titleView: <div>PatchHub</div>, content: <LocalizedView><QuickAccess /></LocalizedView>, icon: <img src={brandLogo} alt="" width={24} height={24} style={{ objectFit: "contain" }} />,
    onDismount() { disposed = true; stopUpdateNotifications(); tasks.dismount(); hideTask(); routerHook.removeRoute(route); },
  };
});
