import { t, type LocalePreference, type SourceSubscription } from "@patchhub/ui";
import { toaster } from "@decky/api";
import { Button, DropdownItem, Focusable, PanelSection, ToggleField } from "@decky/ui";
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import type { ScriptSourceDocument } from "../../../packages/contracts/generated/protocol";
import { AppUpdatePanel } from './app-update';
import { autoCleanupNote, backupClearNote, backupSummary, cacheClearNote, cacheSummary, gameCacheClearNote, type BackupInventory, type CacheInventory, type Settings } from "./cache";
import { useI18n } from "./i18n";
import { ScriptSourceEditor } from "./script-source-editor";
import { scriptSourceError } from "./script-source-error";
import { feedbackFor } from "./session";
import { sourceTaskTerminal } from "./source-tasks";
import { SourcesPage } from "./sources_page";
import { Action, InfoRow, RemoteStatus, Row, Status, backupStatus, cacheStatus, cleanupBackups, cleanupGameCache, clearCache, gameCacheStatus, getRemoteStatus, getScriptSource, getScriptSourcePrompt, getSettings, importScriptSource, removeSourceRpc, session, setAutoCleanup, startRemote, stopRemote } from "./ui_shared";

export function GlobalCache() {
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
  const sourceBusy = Object.values(state.sourceTasks).some(t => !sourceTaskTerminal(t.state));

  useEffect(() => {
    let live = true;
    getSettings().then(v => live && setSettings(v)).catch(() => live && setFailed(true));
    cacheStatus().then(v => live && setCache(v)).catch(() => live && setCacheError("decky.settings.downloadSizeFailed"));
    gameCacheStatus().then(v => live && setGameCache(v)).catch(() => live && setGameCacheError("decky.settings.gameSizeFailed"));
    backupStatus().then(v => live && setBackups(v)).catch(() => live && setBackupError("decky.settings.backupSizeFailed"));
    return () => { live = false; };
  }, []);

  const toggle = (enabled: boolean) => void session.work(() => t(enabled ? "decky.settings.enablingCleanup" : "decky.settings.disablingCleanup"),
    () => setAutoCleanup(enabled), v => { setSettings(v); session.update({ note: () => autoCleanupNote(v.auto_cleanup) }); });
  function runCleanup<R, I>(label: string, cleanFn: () => Promise<R>, statusFn: () => Promise<I>,
    setInv: (v: I | null) => void, setErr: (e: string) => void, errMsg: string, noteFn: (r: R) => string, after?: () => void) {
    let ok = false;
    void session.work(() => t(label), async () => {
      const res = await cleanFn();
      ok = true;
      try { setInv(await statusFn()); setErr(""); } catch { setInv(null); setErr(errMsg); }
      return res;
    }, v => session.update({ note: () => noteFn(v) })).then(() => { if (ok) after?.(); });
  }

  return <div className="patch-page">
    <div>{busy && <Status>{busy}</Status>}{error && <Status warning>{error}</Status>}{state.sourceReadError && <Status warning>{state.sourceReadError}</Status>}{note && <Status>{note}</Status>}</div>
    <Status>{t("decky.settings.globalHint")}</Status>
    <PanelSection title={t("decky.settings.downloadCache")}>
      {settings ? <>
        <Row><ToggleField label={t("decky.settings.autoCleanup")} checked={settings.auto_cleanup} disabled={!!busy} onChange={toggle} /></Row>
        <InfoRow label={t("decky.settings.usage")}>{cache ? cacheSummary(cache) : t(cacheError || "decky.settings.readingDownloadSize")}</InfoRow>
        <Row><Status>{settings.auto_cleanup ? t("decky.settings.autoCleanupHint") : t("decky.settings.manualCleanupHint")}</Status></Row>
        {cache?.diagnostics.map((f, i) => <Row key={i}><Status warning>{f.detail || f.code}</Status></Row>)}
        <Row><Action disabled={!!busy} onClick={() => runCleanup("decky.settings.clearingDownload", clearCache, cacheStatus, setCache, setCacheError, "decky.settings.downloadRefreshFailed", cacheClearNote)}>{t("decky.settings.clearDownload")}</Action></Row>
      </> : <Row><Status warning={failed}>{failed ? t("decky.settings.readFailed") : t("decky.settings.reading")}</Status></Row>}
    </PanelSection>
    <PanelSection title={t("decky.settings.gameCache")}>
      <InfoRow label={t("decky.settings.usage")}>{gameCache ? cacheSummary(gameCache) : t(gameCacheError || "decky.settings.readingGameSize")}</InfoRow>
      <Row><Status>{t("decky.settings.gameCacheHint")}</Status></Row>
      {sourceBusy && <Row><Status warning>{t("decky.settings.sourceBusy")}</Status></Row>}
      {gameCache?.diagnostics.map((f, i) => <Row key={i}><Status warning>{f.detail || f.code}</Status></Row>)}
      <Row><Action disabled={!!busy || sourceBusy} onClick={() => runCleanup("decky.settings.clearingGame", cleanupGameCache, gameCacheStatus, setGameCache, setGameCacheError, "decky.settings.gameRefreshFailed", gameCacheClearNote, () => void session.refreshAfterCacheCleanup())}>{t("decky.settings.clearGame")}</Action></Row>
    </PanelSection>
    <PanelSection title={t("decky.settings.backups")}>
      <InfoRow label={t("decky.settings.usage")}>{backups ? backupSummary(backups) : t(backupError || "decky.settings.readingBackupSize")}</InfoRow>
      <Row><Status>{t("decky.settings.backupHint")}</Status></Row>
      {backups?.failures.map((f, i) => <Row key={i}><Status warning>{f.detail || f.code}</Status></Row>)}
      <Row><Action disabled={!!busy} onClick={() => runCleanup("decky.settings.clearingBackups", cleanupBackups, backupStatus, setBackups, setBackupError, "decky.settings.backupRefreshFailed", backupClearNote)}>{t("decky.settings.clearBackups")}</Action></Row>
    </PanelSection>
  </div>;
}

export function GlobalAbout() {
  const { preference, t, setLanguage } = useI18n();
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const languages: { data: LocalePreference; label: string }[] = [
    { data: "auto", label: t("decky.language.auto") },
    { data: "zh-CN", label: t("decky.language.zh-CN") },
    { data: "zh-TW", label: t("decky.language.zh-TW") },
    { data: "en", label: t("decky.language.en") },
    { data: "ja", label: t("decky.language.ja") },
  ];
  async function changeLanguage(next: LocalePreference) {
    setSaving(true);
    setError(null);
    try { await setLanguage(next); }
    catch (failure) { setError(String(failure)); }
    finally { setSaving(false); }
  }
  return <div className="patch-page">
    <Status>{t("decky.settings.globalHint")}</Status>
    <PanelSection>
      <Row><DropdownItem label={t("decky.language.label")} layout="below" rgOptions={languages} selectedOption={preference}
        disabled={saving} onChange={option => void changeLanguage(option.data)} /></Row>
      {error !== null && <Row><Status warning>{t("decky.language.saveFailed", { detail: error })}</Status></Row>}
    </PanelSection>
    <AppUpdatePanel />
  </div>;
}

export function GlobalRemote() {
  const [status, setStatus] = useState<RemoteStatus | null>(null);
  const [address, setAddress] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const live = useRef(true);
  async function changeRemote(enabled?: boolean) {
    setBusy(true);
    setError("");
    const action = enabled === undefined ? t("decky.settings.readRemote") : enabled ? t("decky.settings.startRemote") : t("decky.settings.stopRemote");
    try {
      const v = await (enabled === undefined ? getRemoteStatus() : enabled ? startRemote(address) : stopRemote());
      if (!live.current) return;
      setStatus(v);
      if (enabled === undefined)
        setAddress(prev => v.enabled && v.url ? new URL(v.url).hostname : v.addresses.includes(prev) ? prev : v.addresses[0] ?? "");
    } catch (f) {
      if (live.current) setError(t("decky.settings.remoteFailed", { action, detail: String(f) }));
    } finally {
      if (live.current) setBusy(false);
    }
  }
  useEffect(() => { live.current = true; void changeRemote(); return () => { live.current = false; }; }, []);
  const openRemote = (u: string) => { setError(""); try { SteamClient.System.OpenInSystemBrowser(u); } catch (f) { setError(t("decky.settings.openRemoteFailed", { detail: String(f) })); } };
  const copyKey = async (k: string) => {
    setError("");
    try { await navigator.clipboard.writeText(k); toaster.toast({ title: "PatchHub Remote", body: t("decky.settings.keyCopied") }); }
    catch (f) { if (live.current) setError(t("decky.settings.copyKeyFailed", { detail: String(f) })); }
  };
  return <div className="patch-page">
    <Status>{t("decky.settings.remoteHint")}</Status>
    {error && <Status warning>{error}</Status>}
    <PanelSection title="Remote">
      <Row><Action disabled={busy} onClick={() => changeRemote()}>{t("decky.settings.refreshRemote")}</Action></Row>
      {status && <>
        {status.addresses.length ? <Row><DropdownItem label={t("decky.settings.lanAddress")} layout="below" disabled={busy || status.enabled} rgOptions={status.addresses.map(v => ({ data: v, label: v }))} selectedOption={address} onChange={o => setAddress(o.data)} /></Row> : <Row><Status>{t("decky.settings.noLanAddress")}</Status></Row>}
        <Row><ToggleField label={t("decky.settings.enableRemote")} checked={status.enabled} disabled={busy || (!status.enabled && !address)} onChange={e => void changeRemote(e)} /></Row>
        {status.enabled && status.url && status.access_key && <>
          <section className="patch-remote-connection" aria-label={t("decky.settings.remoteConnection")}>
            <dl><dt>{t("decky.settings.accessUrl")}</dt><dd className="patch-kv-value">{status.url}</dd><dt>{t("decky.settings.accessKey")}</dt><dd className="patch-remote-pin">{status.access_key}</dd></dl>
            <Focusable className="patch-actions" flow-children="right">
              <Button disabled={busy} onClick={() => openRemote(status.url!)}>{t("decky.settings.openPage")}</Button>
              <Button disabled={busy} onClick={() => copyKey(status.access_key!)}>{t("decky.settings.copyKey")}</Button>
            </Focusable>
          </section>
          <Row><Status>{t("decky.settings.remoteLifecycle")}</Status></Row>
        </>}
      </>}
    </PanelSection>
  </div>;
}

export function GlobalSources() {
  const state = useSyncExternalStore(session.subscribe, session.getSnapshot);
  const { report, busy, sourceTasks } = state;
  const { error, note } = feedbackFor(state);
  const [editor, setEditor] = useState<{ document?: ScriptSourceDocument; readOnly?: boolean } | null>(null);
  const editorSection = useRef<HTMLDivElement>(null);
  useEffect(() => { void session.refreshSourceSettings(); }, []);
  useLayoutEffect(() => { if (editor) editorSection.current?.scrollIntoView({ block: "start" }); }, [editor]);

  async function editScript(sourceId?: string, readOnly = false) {
    if (session.getSnapshot().busy) return;
    if (!sourceId) { setEditor({}); return; }
    session.update({ busy: () => t("decky.settings.readingScript"), busySince: Date.now() });
    try { setEditor({ document: await getScriptSource(sourceId), readOnly }); }
    catch (f) { session.setFeedback({ error: () => t("decky.settings.scriptReadFailed", { detail: scriptSourceError(f) }), note: null }); }
    finally { session.update({ busy: null, busySince: null }); }
  }
  async function saveScript(code: string, sourceId: string | null, apiVersion: number) {
    if (session.getSnapshot().busy) throw Error(t("decky.settings.saveBusy"));
    session.update({ busy: () => t("decky.settings.savingScript"), busySince: Date.now() });
    try {
      const result = await importScriptSource(code, sourceId, apiVersion);
      session.commitScriptSource(session.getSnapshot().report?.sources ?? [], result.settings_revision);
      const initialUpdate = sourceId === null && result.rule.role === "publisher" && result.rule.enabled;
      let refreshError: (() => string) | null = null;
      try {
        await session.refreshSources();
        await session.projectRows(session.getSnapshot().report?.installs.map(r => r.game.instance_id) ?? []);
      } catch (f) { refreshError = () => t("decky.settings.scriptRefreshFailed", { detail: scriptSourceError(f) }); }
      if (initialUpdate) await session.updateSource(result.rule.id, true);
      session.setFeedback(refreshError ? { error: refreshError, note: null }
        : { note: () => t(initialUpdate ? "decky.settings.scriptImported" : "decky.settings.scriptSaved"), error: null });
    } finally { session.update({ busy: null, busySince: null }); }
  }
  const tasks = Object.values(sourceTasks).filter(t => !sourceTaskTerminal(t.state));
  const changeSources = (action: () => Promise<SourceSubscription[]>, affectsMatching = true) => void session.work(() => t("decky.settings.updatingSources"), async () => {
    const sources = await action();
    if (affectsMatching) session.invalidateDiscovery();
    await session.refreshSourceSettings();
    return sources;
  }, () => {});

  return <><div>{busy && <Status>{busy}</Status>}{error && <Status warning>{error}</Status>}{state.sourceReadError && <Status warning>{state.sourceReadError}</Status>}{note && <Status>{note}</Status>}</div>
    <Row><Action disabled={!!busy} onClick={() => void session.work(() => t("decky.settings.refreshingSources"), () => session.refreshSourceSettings(), () => {})}>{t("decky.settings.refreshSources")}</Action></Row>
    {editor && <div ref={editorSection}><ScriptSourceEditor document={editor.document} readOnly={editor.readOnly}
      onLoadPrompt={editor.document || editor.readOnly ? undefined : async () => (await getScriptSourcePrompt()).prompt}
      onSave={saveScript} onClose={() => setEditor(null)} /></div>}
    <SourcesPage report={report} busy={!!busy || !!editor} tasks={tasks} expandedSources={state.expandedSources} onToggleSource={session.toggleSourceExpanded} changeSources={changeSources}
      onUpdateSource={(id, force) => void session.updateSource(id, force)} onCancelTask={id => void session.cancelSourceTask(id)}
      onInterval={(id, h) => void session.setSourceInterval(id, h)} onMatchGames={() => void session.matchGames(null)}
      onEditScript={(id, ro) => void editScript(id, ro)} onRemoveSource={id => changeSources(() => removeSourceRpc(id))} />
  </>;
}
