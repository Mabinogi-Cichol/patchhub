import { DropdownItem, Navigation, PanelSection, SidebarNavigation, TextField, ToggleField } from "@decky/ui";
import { t, candidateMatched, displayPatches, downloadFileName, gameDisplayName, installSummary, installationResult, reason, workflowState, type GameInstall, type Install, type Preview, type SourceCandidate } from "@patchhub/ui";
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
  const fmt = candidate.format_observed && candidate.format_observed !== "unknown" ? candidate.format_observed : candidate.format_reported && candidate.format_reported !== "unknown" ? candidate.format_reported : t("decky.game.unknownFormat");
  const conflict = !!candidate.format_reported && candidate.format_reported !== "unknown" && !!candidate.format_observed && candidate.format_observed !== "unknown" && candidate.format_reported !== candidate.format_observed;
  return <>
    <InfoRow label={t("decky.game.patch")}>{candidate.patch_title}</InfoRow>
    <InfoRow label={t("decky.game.source")}>{candidateSource(candidate)}</InfoRow>
    <InfoRow label={t("decky.game.patchLanguage")}>{candidateLanguage(candidate)}</InfoRow>
    <InfoRow label={t("decky.game.patchVersion")}>{candidate.version_raw || t("decky.game.versionUnknown")}</InfoRow>
    <InfoRow label={t("decky.game.requirements")} below>{candidateConditions(candidate, game)}</InfoRow>
    <InfoRow label={t("decky.game.fileFormat")}>{fmt}{conflict ? t("decky.game.formatConflict", { reported: candidate.format_reported, observed: candidate.format_observed }) : ""}</InfoRow>
    {!!candidate.version_evidence?.length && candidate.warnings?.includes("version_conflict") && <InfoRow label={t("decky.game.versionEvidence")} below>{candidate.version_evidence.filter(v => typeof v === "string").join(t("decky.shared.listSeparator"))}</InfoRow>}
    <Row><Action onClick={() => openSource(candidate.source_page)}>{candidate.source_id === "hgamer" ? t("decky.game.openDetails") : t("decky.game.openSource")}</Action></Row>
    {candidate.upstream_page && candidate.upstream_page !== candidate.source_page && <Row><Action onClick={() => openSource(candidate.upstream_page!)}>{t("decky.game.openUpstream")}</Action></Row>}
  </>;
}

export function GameManager({ item, seg, panel }: { item: Install; seg: string; panel?: string }) {
  const state = useSyncExternalStore(session.subscribe, session.getSnapshot);
  const { report, transactions, busy, sourceTasks } = state;
  const { error, note } = feedbackFor(state, item.game.instance_id);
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
  const selected = entries.find(e => e.key === selectedKey);
  const patch = selected?.kind === "installable" ? selected.choices.find(p => (p.selection_id ?? p.release_id) === selectedDownload) ?? selected.patch : undefined;
  const candidate = selected?.kind === "discovery" ? selected.candidate : undefined;
  const identity = patch?.selection_id ?? patch?.release_id ?? "";
  const previewAvailable = !!patch && !patch.selection_id?.startsWith("exe-selection-");
  const primaryAction = primaryInstallAction(patch);
  const actionBlockers = primaryActionBlockers(patch);
  const owned = transactions.filter(t => t.instance_id === item.game.instance_id).reverse();
  const unfinished = transactions.filter(needsRecovery);

  useEffect(() => { setPreview(null); setManualUrl(""); setManualLinkExpanded(false); }, [item.game.instance_id, selectedKey, identity]);
  useEffect(() => { if (!entries.some(e => e.key === selectedKey)) setSelectedKey(entries[0]?.key ?? ""); }, [item.patches, item.discovery, selectedKey]);
  useEffect(() => {
    mounted.current = true;
    const restoreTask = () => {
      if (document.hidden) return;
      void tasks.resume().then(() => {
        const task = tasks.getSnapshot();
        if (!mounted.current || document.hidden || !task || task.instance_id !== item.game.instance_id) return;
        const name = item.patches.find(p => p.selection_id ? p.selection_id === task.selection_id : p.release_id === task.release_id)?.name ?? task.selection_id ?? task.release_id ?? t("decky.game.patch");
        showTask(item.game.appid, game, name, finishTask);
      }).catch(() => {});
    };
    const leave = () => { tasks.dismount(); hideTask(); };
    const vis = () => { if (document.hidden) leave(); else restoreTask(); };
    restoreTask();
    document.addEventListener("visibilitychange", vis);
    window.addEventListener("pagehide", leave);
    return () => { mounted.current = false; document.removeEventListener("visibilitychange", vis); window.removeEventListener("pagehide", leave); leave(); };
  }, []);
  useLayoutEffect(() => { if (contentRef.current) contentRef.current.scrollTop = panelScroll.current[activePanel] ?? 0; }, [activePanel]);

  const navigatePanel = (next: string) => {
    if (next === activePanel) return;
    const target = `${base}/${next}`;
    if (navigate.current) navigate.current(target); else Navigation.Navigate(target);
  };
  const changeGameSource = (sourceId: string, subscribed: boolean) => void session.work(() => t("decky.game.updatingSources"), async () => {
    await setGameSource(item.game.appid, sourceId, subscribed);
    session.invalidateDiscovery(sourceId, item.game.appid);
    await session.refreshSourceSettings();
  }, () => session.setFeedback({ note: () => t("decky.game.sourcesUpdated") }, item.game.instance_id), item.game.instance_id);

  function finishTask(task: TaskSnapshot) {
    const inst = task.instance_id ?? item.game.instance_id;
    if (task.result?.state === "needs_recovery" || task.result?.recovery?.required) {
      const diag = task.result?.recovery?.code ?? task.result?.error ?? task.error ?? "needs_recovery";
      session.setFeedback({ error: () => t("decky.game.recoveryRequired", { reason: reason(diag), detail: task.result?.recovery?.detail ? ` · ${task.result.recovery.detail}` : "" }) }, inst);
    } else if (task.state === "completed") {
      const msg = () => [task.result ? installationResult(task.result) : t("decky.game.extractedRefreshing"), task.result?.cleanup ? cacheClearNote(task.result.cleanup) : ""].filter(Boolean).join(" ");
      session.setFeedback({ note: msg }, inst);
    } else if (task.state === "failed") {
      session.setFeedback({ error: () => task.result ? installationResult(task.result) : `${reason(task.error ?? t("decky.game.taskFailed"))}${task.error_detail ? ` · ${task.error_detail}` : ""}` }, inst);
    } else if (task.state === "cancelled") {
      session.setFeedback({ note: () => task.result ? installationResult(task.result) : t("decky.game.taskCancelled") }, inst);
    }
    void session.checkInstallation();
  }

  async function launchInstall(key: string, label: string, start: (reqId: string) => Promise<unknown>) {
    const reqId = pendingRequestIds.get(key) ?? crypto.randomUUID();
    pendingRequestIds.set(key, reqId);
    try {
      hideTask();
      const pending = start(reqId);
      showTask(item.game.appid, game, label, finishTask);
      await pending;
      pendingRequestIds.delete(key);
    } catch (e) { hideTask(); session.setFeedback({ error: () => reason(String(e)) }, item.game.instance_id); }
  }
  const beginInstall = () => {
    const input = installInput(patch);
    if (input === null || !patch || busy || tasks.isBusy()) return;
    return launchInstall(`${item.game.instance_id}\0${identity}\0${primaryAction.operation}\0${input}`, patch.name,
      reqId => tasks.startInstall(item.game.instance_id, patch.selection_id!, primaryAction.operation, reqId));
  };
  const beginManualInstall = () => {
    const input = manualDownloadInput(candidate, manualUrl);
    if (!input || !candidate || busy || tasks.isBusy()) return;
    return launchInstall(manualDownloadRequestKey(item.game.instance_id, input), candidate.patch_title,
      reqId => tasks.startInstall(item.game.instance_id, null, "overwrite", reqId, input));
  };
  const copyPath = async (path: string) => {
    try { await navigator.clipboard.writeText(path); }
    catch (e) { session.setFeedback({ error: () => t("decky.game.copyFailed", { detail: String(e) }) }, item.game.instance_id); }
  };
  const viewPreview = () => {
    if (!patch || busy) return;
    setPreview(null);
    void session.work(() => t("decky.game.checkingChanges"), () => previewRpc(item.game.instance_id, patch.selection_id!), setPreview, item.game.instance_id);
  };
  const gameTask = Object.values(sourceTasks).find(t => !sourceTaskTerminal(t.state) && sourceTaskTargets(t, item.game.instance_id, item.game.appid));
  const rematch = () => {
    const hints = [item.game.localized_name, item.game.name, game].map(v => v?.trim() ?? "").filter(Boolean);
    void session.rematchGame(item.game.instance_id, item.game.appid, [...new Set(hints)].slice(0, 3));
  };
  const common = <>{busy && <Status>{busy}</Status>}{error && <Status warning>{error}</Status>}{state.installationReadError && <Status warning>{state.installationReadError}</Status>}{state.sourceReadError && <Status warning>{state.sourceReadError}</Status>}{note && <Status>{note}</Status>}</>;
  const selection = entries.length > 1 ? <Row><DropdownItem label={t("decky.game.selectPatch")} layout="below"
    rgOptions={entries.map(e => ({ data: e.key, label: e.kind === "installable" ? e.patch.name : `${e.candidate.patch_title} · ${e.candidate.version_raw || t("decky.game.versionUnknown")} · ${candidateLanguage(e.candidate)} · ${candidateSource(e.candidate)}` }))}
    selectedOption={selectedKey} onChange={o => { setSelectedKey(o.data); setSelectedDownload(""); setPreview(null); }} /></Row> : null;
  const patchCandidate = item.discovery?.candidates.find(v => v.candidate_id === patch?.candidate_id);
  const pageBox = (name: string, body: React.ReactNode) => (
    <div className="patch-page" ref={activePanel === name ? contentRef : undefined} onScroll={e => { panelScroll.current[name] = e.currentTarget.scrollTop; }}>{common}{body}</div>
  );

  const patches = pageBox("patches", <>
    <PanelSection>
      <Row><GameArtwork key={item.game.instance_id} appid={item.game.appid} /></Row>
      <Row><Status>{installSummary(item, !!gameTask)}</Status></Row>
      {owned.some(needsRecovery) && <Row><Status warning>{t("decky.game.unfinished")}</Status><Action onClick={() => navigatePanel("records")}>{t("decky.game.viewRecords")}</Action></Row>}
    </PanelSection>
    {selection && <PanelSection>{selection}</PanelSection>}
    {candidate ? <PanelSection title={t("decky.game.installPatch")}>
      <Row><Status>{t("decky.game.noDownload")}</Status></Row>
      <Row><Action onClick={() => setManualLinkExpanded(v => !v)}>{t("decky.game.manualDownload")}{manualLinkExpanded ? " ▴" : " ▾"}</Action></Row>
      {manualLinkExpanded && <>
        <Row><TextField label={t("decky.game.directLink")} value={manualUrl} onChange={e => setManualUrl(e.target.value)} /></Row>
        <Row><Status>{t("decky.game.manualDownloadHint")}</Status></Row>
        <Row><Action disabled={!manualDownloadInput(candidate, manualUrl) || !!busy || tasks.isBusy()} onClick={() => void beginManualInstall()}>{t("decky.game.downloadAndInstall")}</Action></Row>
      </>}
    </PanelSection> : !patch ? <PanelSection><Row>{item.patch_installed && <Status>{t("decky.game.noSources")}</Status>}<Action onClick={() => navigatePanel("sources")}>{t("decky.game.subscriptions")}</Action></Row></PanelSection> : <>
      {selected?.kind === "installable" && selected.choices.length > 1 && <PanelSection title={t("decky.game.mirrors")}><Row><DropdownItem label={t("decky.game.selectDownload")} layout="below" selectedOption={patch.selection_id ?? patch.release_id} rgOptions={selected.choices.map(p => ({ data: p.selection_id ?? p.release_id, label: `${p.download_label || t("decky.game.sourceDownload")} · ${p.download_url ? downloadFileName(p.download_url) : p.name}` }))} onChange={o => { setSelectedDownload(o.data); setPreview(null); }} /></Row></PanelSection>}
      <PanelSection title={primaryAction.label === "overwrite" ? t("decky.game.overwrite") : t("decky.game.installPatch")}>
        <Row><Status>{t("decky.game.installHint")}</Status></Row>
        {actionBlockers.map((b, i) => <Row key={`action-${b.code}-${i}`}><Status warning>{reason(b.code)}{b.detail ? ` · ${b.detail}` : ""}</Status></Row>)}
        {previewAvailable && <>
          <Row><Action disabled={!!busy || tasks.isBusy()} onClick={viewPreview}>{t("decky.game.viewChanges")}</Action></Row>
          {preview && <Row><Status>{preview.changes.length ? preview.changes.map(c => t("decky.game.fileChange", { action: c.action, path: c.path })).join(t("decky.shared.detailSeparator")) : preview.blockers.length ? preview.blockers.map(reason).join(t("decky.shared.detailSeparator")) : t("decky.game.noChanges")}</Status></Row>}
        </>}
        <Row><Action disabled={!primaryAction.available || !!busy || tasks.isBusy()} onClick={() => void beginInstall()}>{primaryAction.label === "overwrite" ? t("decky.game.overwritePatch") : t("decky.game.installPatch")}</Action></Row>
        {!patch.download_url && !primaryAction.available && <Row><Status>{t("decky.game.noDownload")}</Status></Row>}
      </PanelSection>
    </>}
    {entries.length > 0 && <PatchDetails key={item.game.instance_id}>
      {candidate ? <CandidateDetails candidate={candidate} game={item.game} /> : patch && <>
        <InfoRow label={t("decky.game.patch")}>{patch.name}</InfoRow>
        <InfoRow label={t("decky.game.matchedSource")}>{sourceInfo(patch, report?.sources)}</InfoRow>
        <InfoRow label={t("decky.game.compatibility")}>{workflowState(patch.compatibility)}</InfoRow>
        <InfoRow label={t("decky.game.installMethod")}>{workflowState(patch.support_level)}</InfoRow>
        {(patch.support_level === "publisher_exe" || patch.compatibility === "manual_selection_required") && patchCandidate && <>
          <InfoRow label={t("decky.game.patchLanguage")}>{candidateLanguage(patchCandidate)}</InfoRow>
          <InfoRow label={t("decky.game.patchVersion")}>{patchCandidate.version_raw || t("decky.game.checkSourceInstructions")}</InfoRow>
          <InfoRow label={t("decky.game.requirements")} below>{candidateConditions(patchCandidate, item.game)}</InfoRow>
        </>}
        {patch.download_url && <>
          <InfoRow label={t("decky.game.downloadFile")} below>{downloadFileName(patch.download_url)}</InfoRow>
          {patch.download_label && <InfoRow label={t("decky.game.downloadOption")}>{patch.download_label}</InfoRow>}
          <InfoRow label={t("decky.game.downloadAddress")} below>{patch.download_url}</InfoRow>
        </>}
        <Row><Action onClick={() => openSource(patch.source_page)}>{t("decky.game.openSourceWebsite")}</Action></Row>
      </>}
    </PatchDetails>}
    <PanelSection title={t("decky.game.findPatch")}>
      {gameTask && <Row><QueryProgress task={gameTask} /><Action onClick={() => void session.cancelSourceTask(gameTask.task_id)}>{t("decky.game.cancelSearch")}</Action></Row>}
      <Row><Action disabled={!!busy || !!gameTask} onClick={rematch}>{t("decky.game.searchAgain")}</Action></Row>
    </PanelSection>
    <PanelSection title={t("decky.game.gameInfo")}>
      <InfoRow label="AppID">{item.game.appid}</InfoRow>
      <InfoRow label="Build">{item.game.buildid ?? t("decky.game.unknown")}</InfoRow>
      <Row><Action onClick={() => setPathsExpanded(v => !v)}>{t("decky.game.paths")}{pathsExpanded ? " ▴" : " ▾"}</Action></Row>
      {pathsExpanded && <>
        <InfoRow label={t("decky.game.installPath")} below>{item.game.install_path}</InfoRow>
        <Row><Action onClick={() => void copyPath(item.game.install_path)}>{t("decky.game.copyInstallPath")}</Action></Row>
        <InfoRow label={t("decky.game.library")} below>{item.game.library_path}</InfoRow>
        <Row><Action onClick={() => void copyPath(item.game.library_path)}>{t("decky.game.copyLibraryPath")}</Action></Row>
      </>}
    </PanelSection>
  </>);

  const records = pageBox("records", <>
    {unfinished.length > 0 && <PanelSection title={t("decky.game.unfinishedOperations")}>
      <Row><Status warning>{t("decky.game.interruptedHint")}</Status></Row>
      {unfinished.map(tx => <Row key={tx.transaction_id}><Status>{transactionGameName(report?.installs ?? [], tx.instance_id)} · {workflowState(tx.state)}</Status></Row>)}
      <Row><Action disabled={!!busy} onClick={() => void session.work(() => t("decky.game.finalizing"), async () => {
        try { return await recover(); } finally { void session.checkInstallation(); }
      }, () => session.setFeedback({ note: () => t("decky.game.finalized") }, item.game.instance_id), item.game.instance_id)}>{t("decky.game.finalize")}</Action></Row>
    </PanelSection>}
    <PanelSection title={t("decky.game.currentRecords")}>{owned.length ? owned.map(tx => <Row key={tx.transaction_id}><Status>{tx.selection_id ?? tx.release_id ?? tx.content_id ?? tx.transaction_id} · {workflowState(tx.state)}{tx.direct ? "" : t("decky.game.historySuffix")}{tx.error ? ` · ${reason(tx.error)}` : ""}</Status></Row>) : <Row><Status>{t("decky.game.noRecords")}</Status></Row>}</PanelSection>
  </>);

  const sources = pageBox("sources", <>
    <Status>{t("decky.game.subscriptionHint")}</Status>
    {item.discovery?.status === "fallback_match" && <Row><Status>{t("decky.game.fallbackHit")}</Status></Row>}
    {item.discovery?.status === "no_match" && <Row><Status>{t("decky.game.noMatch")}</Status></Row>}
    {item.sources?.length ? item.sources.map(src => <PanelSection key={src.id} title={report?.sources?.find(c => c.id === src.id)?.name ?? src.name}>
      <Row><ToggleField label={t("decky.game.useForGame")} checked={src.subscribed} disabled={!!busy} onChange={s => changeGameSource(src.id, s)} /></Row>
      <InfoRow label={t("decky.game.matching")}>{src.matched || item.discovery?.candidates.some(c => c.source_id === src.id && candidateMatched(c)) ? t("decky.game.matched") : src.role === "fallback_indexer" ? t("decky.game.noCandidateNow") : t("decky.game.noCandidate")}</InfoRow>
      {src.role === "fallback_indexer" && <Row><Status>{t("decky.game.fallbackHint")}</Status></Row>}
      {!src.enabled && <Row><Status warning>{t("decky.game.disabledGlobally")}</Status></Row>}
      <Row><Action onClick={() => openSource(src.pages[0])}>{t("decky.game.openSourceWebsite")}</Action></Row>
    </PanelSection>) : <PanelSection><Row><Status>{t("decky.game.noSubscriptions")}</Status></Row></PanelSection>}
  </>);

  const navPages: ComponentProps<typeof SidebarNavigation>["pages"] = [
    { identifier: `${base}/patches`, route: `${base}/patches`, title: t("decky.game.patchManagement"), hideTitle: true, visible: true, content: patches },
    { identifier: `${base}/records`, route: `${base}/records`, title: t("decky.game.activityLog"), hideTitle: true, visible: true, content: records },
    "separator", { identifier: `${base}/sources`, route: `${base}/sources`, title: t("decky.game.subscriptions"), hideTitle: true, visible: true, content: sources },
  ];
  const navigation = {
    title: <div className="patch-nav-header"><span className="patch-nav-tool">PatchHub</span><span className="patch-nav-game" title={game}>{game}</span></div>,
    showTitle: true, page: `${base}/${activePanel}`, pages: navPages,
    fnSetNavigateToPage: (setter: (r: string) => void) => { navigate.current = setter; }, disableRouteReporting: true,
  } as unknown as ComponentProps<typeof SidebarNavigation>;
  return <SidebarNavigation {...navigation} />;
}
