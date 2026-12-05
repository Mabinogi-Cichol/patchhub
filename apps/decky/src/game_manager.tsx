import { DropdownItem, Navigation, PanelSection, SidebarNavigation, TextField, ToggleField } from "@decky/ui";
import { candidateMatched, displayPatches, downloadFileName, gameDisplayName, installSummary, installationResult, reason, workflowState, type GameInstall, type Install, type Preview, type SourceCandidate } from "@patchhub/ui";
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type ComponentProps } from "react";
import { installInput, manualDownloadInput, manualDownloadRequestKey, primaryActionBlockers, primaryInstallAction } from "./actions";
import { cacheClearNote } from "./cache";
import { candidateConditions, candidateLanguage, candidateSource } from "./discovery";
import { GameArtwork } from "./game-artwork";
import { feedbackFor, needsRecovery } from "./session";
import { sourceTaskTargets, sourceTaskTerminal } from "./source-tasks";
import { gamePresentation, transactionGameName } from "./steam";
import { tasks, type TaskSnapshot } from "./tasks";

import { hideTask, showTask } from "./task_modal";
import { Action, InfoRow, PatchDetails, QueryProgress, Row, Status, openSource, panelKeys, pendingRequestIds, previewRpc, recover, session, setGameSource, sourceInfo } from "./ui_shared";
function CandidateDetails({ candidate, game }: { candidate: SourceCandidate; game?: GameInstall }) {
  const format = candidate.format_observed && candidate.format_observed !== "unknown" ? candidate.format_observed : candidate.format_reported && candidate.format_reported !== "unknown" ? candidate.format_reported : "待确认";
  const conflict = !!candidate.format_reported && candidate.format_reported !== "unknown" && !!candidate.format_observed && candidate.format_observed !== "unknown" && candidate.format_reported !== candidate.format_observed;
  return <>
    <InfoRow label="补丁">{candidate.patch_title}</InfoRow>
    <InfoRow label="来源">{candidateSource(candidate)}</InfoRow>
    <InfoRow label="补丁语言">{candidateLanguage(candidate)}</InfoRow>
    <InfoRow label="补丁版本">{candidate.version_raw || "版本待确认"}</InfoRow>
    <InfoRow label="适用条件" below>{candidateConditions(candidate, game)}</InfoRow>
    <InfoRow label="文件格式">{format}{conflict ? `（页面标示 ${candidate.format_reported}，上游为 ${candidate.format_observed}）` : ""}</InfoRow>
    {!!candidate.version_evidence?.length && candidate.warnings?.includes("version_conflict") && <InfoRow label="页面版本描述" below>{candidate.version_evidence.filter(value => typeof value === "string").join("、")}</InfoRow>}
    <Row><Action onClick={() => openSource(candidate.source_page)}>{candidate.source_id === "hgamer" ? "打开补丁详情 ↗" : "打开补丁来源页 ↗"}</Action></Row>
    {candidate.upstream_page && candidate.upstream_page !== candidate.source_page && <Row><Action onClick={() => openSource(candidate.upstream_page!)}>打开上游发布页 ↗</Action></Row>}
  </>;
}
export function GameManager({ item, seg, panel }: { item: Install; seg: string; panel?: string }) {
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
    const restoreTask = () => {
      if (document.hidden) return;
      void tasks.resume().then(() => {
        const task = tasks.getSnapshot();
        if (!mounted.current || document.hidden || !task || task.instance_id !== item.game.instance_id) return;
        const name = item.patches.find(p => p.selection_id ? p.selection_id === task.selection_id : p.release_id === task.release_id)?.name ?? task.selection_id ?? task.release_id ?? "补丁";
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
    void session.work("正在更新此游戏的订阅源…", async () => {
      await setGameSource(item.game.appid, sourceId, subscribed);
      session.invalidateDiscovery(sourceId, item.game.appid);
      await session.refreshSourceSettings();
    }, () => {
      session.setFeedback({ note: "此游戏的订阅源已更新。" }, item.game.instance_id);
    }, item.game.instance_id);
  }
  function finishTask(task: TaskSnapshot) {
    const instance = task.instance_id ?? item.game.instance_id;
    if (task.result?.state === "needs_recovery" || task.result?.recovery?.required) {
      const diagnostic = task.result?.recovery?.code ?? task.result?.error ?? task.error ?? "needs_recovery";
      session.setFeedback({ error: `安装仍需恢复：${reason(diagnostic)}${task.result?.recovery?.detail ? ` · ${task.result.recovery.detail}` : ""}` }, instance);
    } else if (task.state === "completed") {
      const tx = task.result;
      const cleanup = task.result?.cleanup;
      const message = [tx ? installationResult(tx) : "文件已解压到目标目录，正在刷新状态。",
        cleanup ? cacheClearNote(cleanup) : ""].filter(Boolean).join(" ");
      session.setFeedback({ note: message }, instance);
    } else if (task.state === "failed") {
      const error = task.result
        ? installationResult(task.result)
        : `${reason(task.error ?? "任务失败，请检查操作记录。")}${task.error_detail ? ` · ${task.error_detail}` : ""}`;
      session.setFeedback({ error }, instance);
    } else if (task.state === "cancelled") {
      session.setFeedback({ note: task.result ? installationResult(task.result) : "任务已取消。" }, instance);
    }
    void session.checkInstallation();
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
    catch (error) { session.setFeedback({ error: `复制失败：${String(error)}` }, item.game.instance_id); }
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
    void session.work("正在检查文件变更…", () => previewRpc(item.game.instance_id, patch.selection_id!), setPreview, item.game.instance_id);
  }
  const gameTask = Object.values(sourceTasks).find(task => !sourceTaskTerminal(task.state)
    && sourceTaskTargets(task, item.game.instance_id, item.game.appid));
  const matchStatus = item.discovery?.status;
  function rematch() {
    const hints = [item.game.localized_name, item.game.name, game].map(value => value?.trim() ?? "").filter(Boolean);
    void session.rematchGame(item.game.instance_id, item.game.appid, [...new Set(hints)].slice(0, 3));
  }
  const common = <>{busy && <Status>{busy}</Status>}{error && <Status warning>{error}</Status>}{state.installationReadError && <Status warning>{state.installationReadError}</Status>}{state.sourceReadError && <Status warning>{state.sourceReadError}</Status>}{note && <Status>{note}</Status>}
    </>;
  const selection = entries.length > 1 ? <Row><DropdownItem label="选择补丁" layout="below"
    rgOptions={entries.map(entry => ({ data: entry.key, label: entry.kind === "installable" ? entry.patch.name : `${entry.candidate.patch_title} · ${entry.candidate.version_raw || "版本待确认"} · ${candidateLanguage(entry.candidate)} · ${candidateSource(entry.candidate)}` }))}
    selectedOption={selectedKey} onChange={option => chooseRelease(option.data)} /></Row> : null;
  const patchCandidate = item.discovery?.candidates.find(value => value.candidate_id === patch?.candidate_id);
  const patches = <div className="patch-page" ref={activePanel === "patches" ? contentRef : undefined} onScroll={e => panelScroll.current.patches = e.currentTarget.scrollTop}>
    {common}
    <PanelSection>
      <Row><GameArtwork key={item.game.instance_id} appid={item.game.appid} /></Row>
      <Row><Status>{installSummary(item, !!gameTask)}</Status></Row>
      {owned.some(needsRecovery) && <Row><Status warning>有未完成的操作需要处理。</Status><Action onClick={() => navigatePanel("records")}>查看操作记录</Action></Row>}
    </PanelSection>
    {selection && <PanelSection>{selection}</PanelSection>}
    {candidate ? <>
      <PanelSection title="安装补丁">
        <Row><Status>未找到下载链接</Status></Row>
        <Row><Action onClick={() => setManualLinkExpanded(value => !value)}>手动输入下载链接{manualLinkExpanded ? " ▴" : " ▾"}</Action></Row>
        {manualLinkExpanded && <>
          <Row><TextField label="ZIP / EXE 下载直链" value={manualUrl} onChange={e => setManualUrl(e.target.value)} /></Row>
          <Row><Status>请输入可直接下载 ZIP / EXE 文件的 HTTP 或 HTTPS 链接；不支持网盘分享页和提取码。安装时请关闭游戏并暂停 Steam 更新。</Status></Row>
          <Row><Action disabled={!manualDownloadInput(candidate, manualUrl) || !!busy || tasks.isBusy()} onClick={() => void beginManualInstall()}>下载安装补丁</Action></Row>
        </>}
      </PanelSection></> : !patch ? <PanelSection><Row>{item.patch_installed && <Status>暂无可用来源</Status>}<Action onClick={() => navigatePanel("sources")}>游戏订阅</Action></Row></PanelSection> : <>
      {selected?.kind === "installable" && selected.choices.length > 1 && <PanelSection title="下载文件与镜像"><Row><DropdownItem label="选择下载项" layout="below" selectedOption={patch.selection_id ?? patch.release_id} rgOptions={selected.choices.map(p => ({ data: p.selection_id ?? p.release_id, label: `${p.download_label || "来源下载"} · ${p.download_url ? downloadFileName(p.download_url) : p.name}` }))} onChange={option => { setSelectedDownload(option.data); setPreview(null); }} /></Row></PanelSection>}
      <PanelSection title={installed ? "覆盖安装" : "安装补丁"}>
        <Row><Status>安装时请关闭游戏并暂停 Steam 更新。</Status></Row>
        {actionBlockers.map((blocker, i) => <Row key={`action-${blocker.code}-${i}`}><Status warning>{reason(blocker.code)}{blocker.detail ? ` · ${blocker.detail}` : ""}</Status></Row>)}
        {previewAvailable && <>
          <Row><Action disabled={!!busy || tasks.isBusy()} onClick={viewPreview}>查看文件变更（只读）</Action></Row>
          {preview && <Row><Status>{preview.changes.length ? preview.changes.map(change => `${change.action}：${change.path}`).join("；") : preview.blockers.length ? preview.blockers.map(reason).join("；") : "暂无文件变更。"}</Status></Row>}
        </>}
        <Row><Action disabled={!primaryAvailable || !!busy || tasks.isBusy()} onClick={() => void beginInstall()}>{primaryAction.label === "overwrite" ? "覆盖安装补丁" : "安装补丁"}</Action></Row>
        {!patch.download_url && !primaryAvailable && <Row><Status>未找到下载链接</Status></Row>}
      </PanelSection>
    </>}
    {entries.length > 0 && <PatchDetails key={item.game.instance_id}>
      {candidate ? <CandidateDetails candidate={candidate} game={item.game} /> : patch && <>
        <InfoRow label="补丁">{patch.name}</InfoRow>
        <InfoRow label="匹配源">{sourceInfo(patch, report?.sources)}</InfoRow>
        <InfoRow label="兼容性">{workflowState(patch.compatibility)}</InfoRow>
        <InfoRow label="安装方式">{workflowState(patch.support_level)}</InfoRow>
        {(patch.support_level === "publisher_exe" || patch.compatibility === "manual_selection_required") && patchCandidate && <>
          <InfoRow label="补丁语言">{candidateLanguage(patchCandidate)}</InfoRow>
          <InfoRow label="补丁版本">{patchCandidate.version_raw || "请核对来源说明"}</InfoRow>
          <InfoRow label="适用条件" below>{candidateConditions(patchCandidate, item.game)}</InfoRow>
        </>}
        {patch.download_url && <>
          <InfoRow label="下载文件" below>{downloadFileName(patch.download_url)}</InfoRow>
          {patch.download_label && <InfoRow label="下载项">{patch.download_label}</InfoRow>}
          <InfoRow label="下载地址" below>{patch.download_url}</InfoRow>
        </>}
        <Row><Action onClick={() => openSource(patch.source_page)}>打开来源网页 ↗</Action></Row>
      </>}
    </PatchDetails>}
    <PanelSection title="查找补丁">
      {gameTask && <Row><QueryProgress task={gameTask} /><Action onClick={() => void session.cancelSourceTask(gameTask.task_id)}>取消查询</Action></Row>}
      <Row><Action disabled={!!busy || !!gameTask} onClick={rematch}>重新查询</Action></Row>
    </PanelSection>
    <PanelSection title="游戏信息">
      <InfoRow label="AppID">{item.game.appid}</InfoRow>
      <InfoRow label="Build">{item.game.buildid ?? "未知"}</InfoRow>
      <Row><Action onClick={() => setPathsExpanded(value => !value)}>安装路径与游戏库{pathsExpanded ? " ▴" : " ▾"}</Action></Row>
      {pathsExpanded && <>
        <InfoRow label="安装路径" below>{item.game.install_path}</InfoRow>
        <Row><Action onClick={() => void copyPath(item.game.install_path)}>复制安装路径</Action></Row>
        <InfoRow label="游戏库" below>{item.game.library_path}</InfoRow>
        <Row><Action onClick={() => void copyPath(item.game.library_path)}>复制游戏库路径</Action></Row>
      </>}
    </PanelSection>
  </div>;
  const records = <div className="patch-page" ref={activePanel === "records" ? contentRef : undefined} onScroll={e => panelScroll.current.records = e.currentTarget.scrollTop}>
    {common}
    {unfinished.length > 0 && <PanelSection title="未完成的操作"><Row><Status warning>以下解压记录已中断；整理记录不会恢复或删除游戏文件，历史记录保持只读。</Status></Row>
      {unfinished.map(tx => <Row key={tx.transaction_id}><Status>{transactionGameName(report?.installs ?? [], tx.instance_id)} · {workflowState(tx.state)}</Status></Row>)}
      <Row><Action disabled={!!busy} onClick={() => void session.work("正在整理中断记录…", async () => {
        try { return await recover(); } finally { void session.checkInstallation(); }
      }, () => {
        session.setFeedback({ note: "中断记录已整理，请检查结果；已写入文件保持原样。" }, item.game.instance_id);
      }, item.game.instance_id)}>整理中断记录</Action></Row>
    </PanelSection>}
    <PanelSection title="当前游戏记录">{owned.length ? owned.map(tx => <Row key={tx.transaction_id}><Status>{tx.selection_id ?? tx.release_id ?? tx.content_id ?? tx.transaction_id} · {workflowState(tx.state)}{tx.direct ? "" : " · 历史记录（只读）"}{tx.error ? ` · ${reason(tx.error)}` : ""}</Status>
      </Row>)
      : <Row><Status>没有本工具的操作记录。</Status></Row>}</PanelSection>
  </div>;
  const sources = <div className="patch-page" ref={activePanel === "sources" ? contentRef : undefined} onScroll={e => { panelScroll.current.sources = e.currentTarget.scrollTop; }}>
    {common}
    <Status>选择用于此游戏的订阅源。关闭后不再从该源匹配补丁；选择按游戏编号保存。</Status>
    {matchStatus === "fallback_match" && <Row><Status>索引源未命中，补丁由 HGamer 补查得到。</Status></Row>}
    {matchStatus === "no_match" && <Row><Status>已启用来源中未找到补丁。</Status></Row>}
    {item.sources?.length ? item.sources.map(source => <PanelSection key={source.id} title={report?.sources?.find(current => current.id === source.id)?.name ?? source.name}>
      <Row><ToggleField label="用于此游戏" checked={source.subscribed} disabled={!!busy}
        onChange={subscribed => changeGameSource(source.id, subscribed)} /></Row>
      <InfoRow label="游戏匹配">{source.matched || item.discovery?.candidates.some(candidate => candidate.source_id === source.id && candidateMatched(candidate))
        ? "已找到此游戏的补丁"
        : source.role === "fallback_indexer" ? "本次未在此来源找到候选" : "未在此来源找到候选"}</InfoRow>
      {source.role === "fallback_indexer" && <Row><Status>补查源：仅在重新匹配时按游戏查询，不参与自动更新。</Status></Row>}
      {!source.enabled && <Row><Status warning>此源已在全局设置中停用，当前不会参与匹配。</Status></Row>}
      <Row><Action onClick={() => openSource(source.pages[0])}>打开来源网页 ↗</Action></Row>
    </PanelSection>) : <PanelSection><Row><Status>尚未配置订阅源，请从主面板的全局设置添加。</Status></Row></PanelSection>}
  </div>;
  const navPages: ComponentProps<typeof SidebarNavigation>["pages"] = [
    { identifier: `${base}/patches`, route: `${base}/patches`, title: "补丁管理", hideTitle: true, visible: true, content: patches },
    { identifier: `${base}/records`, route: `${base}/records`, title: "操作记录", hideTitle: true, visible: true, content: records },
    "separator", { identifier: `${base}/sources`, route: `${base}/sources`, title: "游戏订阅", hideTitle: true, visible: true, content: sources },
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
