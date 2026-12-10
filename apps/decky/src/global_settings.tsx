import { toaster } from "@decky/api";
import { Button, DropdownItem, Focusable, PanelSection, ToggleField } from "@decky/ui";
import type { SourceSubscription } from "@patchhub/ui";
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import type { ScriptSourceDocument } from "../../../packages/contracts/generated/protocol";
import { AppUpdatePanel } from './app-update';
import { autoCleanupNote, backupClearNote, backupSummary, cacheClearNote, cacheSummary, gameCacheClearNote, type BackupInventory, type CacheInventory, type Settings } from "./cache";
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
    cacheStatus().then(v => live && setCache(v)).catch(() => live && setCacheError("读取下载缓存占用失败。"));
    gameCacheStatus().then(v => live && setGameCache(v)).catch(() => live && setGameCacheError("读取本地游戏数据缓存占用失败。"));
    backupStatus().then(v => live && setBackups(v)).catch(() => live && setBackupError("读取安装备份占用失败。"));
    return () => { live = false; };
  }, []);

  const toggle = (enabled: boolean) => void session.work(enabled ? "正在开启自动清理…" : "正在关闭自动清理…",
    () => setAutoCleanup(enabled), v => { setSettings(v); session.update({ note: autoCleanupNote(v.auto_cleanup) }); });
  function runCleanup<R, I>(label: string, cleanFn: () => Promise<R>, statusFn: () => Promise<I>,
    setInv: (v: I | null) => void, setErr: (e: string) => void, errMsg: string, noteFn: (r: R) => string, after?: () => void) {
    let ok = false;
    void session.work(label, async () => {
      const res = await cleanFn();
      ok = true;
      try { setInv(await statusFn()); setErr(""); } catch { setInv(null); setErr(errMsg); }
      return res;
    }, v => session.update({ note: noteFn(v) })).then(() => { if (ok) after?.(); });
  }

  return <div className="patch-page">
    <div>{busy && <Status>{busy}</Status>}{error && <Status warning>{error}</Status>}{state.sourceReadError && <Status warning>{state.sourceReadError}</Status>}{note && <Status>{note}</Status>}</div>
    <Status>全局设置，对所有游戏生效。</Status>
    <PanelSection title="下载缓存">
      {settings ? <>
        <Row><ToggleField label="安装成功后自动删除下载缓存" checked={settings.auto_cleanup} disabled={!!busy} onChange={toggle} /></Row>
        <InfoRow label="当前占用">{cache ? cacheSummary(cache) : cacheError || "正在统计下载缓存…"}</InfoRow>
        <Row><Status>{settings.auto_cleanup ? "安装成功后删除本次下载的补丁包。" : "缓存将保留直至手动清理。"}</Status></Row>
        {cache?.diagnostics.map((f, i) => <Row key={i}><Status warning>{f.detail || f.code}</Status></Row>)}
        <Row><Action disabled={!!busy} onClick={() => runCleanup("正在清理下载缓存…", clearCache, cacheStatus, setCache, setCacheError, "清理已返回，但刷新下载缓存占用失败，请重开页面查看。", cacheClearNote)}>清理下载缓存</Action></Row>
      </> : <Row><Status warning={failed}>{failed ? "读取缓存设置失败。" : "正在读取缓存设置…"}</Status></Row>}
    </PanelSection>
    <PanelSection title="本地游戏数据缓存">
      <InfoRow label="当前占用">{gameCache ? cacheSummary(gameCache) : gameCacheError || "正在统计本地游戏数据缓存…"}</InfoRow>
      <Row><Status>清理本地缓存的订阅源索引、游戏详情、匹配结果和更新状态记录；清理后需要重新刷新订阅源或匹配游戏。游戏文件、已安装补丁、订阅配置及自定义导入脚本会保留。</Status></Row>
      {sourceBusy && <Row><Status warning>有订阅源更新或游戏匹配任务正在进行，请任务结束后重试。</Status></Row>}
      {gameCache?.diagnostics.map((f, i) => <Row key={i}><Status warning>{f.detail || f.code}</Status></Row>)}
      <Row><Action disabled={!!busy || sourceBusy} onClick={() => runCleanup("正在清理本地游戏数据缓存…", cleanupGameCache, gameCacheStatus, setGameCache, setGameCacheError, "清理已返回，但刷新本地游戏数据缓存占用失败，请重开页面查看。", gameCacheClearNote, () => void session.refreshAfterCacheCleanup())}>清理游戏缓存</Action></Row>
    </PanelSection>
    <PanelSection title="安装备份">
      <InfoRow label="当前占用">{backups ? backupSummary(backups) : backupError || "正在统计安装备份…"}</InfoRow>
      <Row><Status>删除所有安装备份，包括中断任务留下的备份；清理后无法用这些备份恢复原文件。</Status></Row>
      {backups?.failures.map((f, i) => <Row key={i}><Status warning>{f.detail || f.code}</Status></Row>)}
      <Row><Action disabled={!!busy} onClick={() => runCleanup("正在清理全部安装备份…", cleanupBackups, backupStatus, setBackups, setBackupError, "清理已返回，但刷新备份占用失败，请重开页面查看。", backupClearNote)}>清理全部安装备份</Action></Row>
    </PanelSection>
  </div>;
}

export const GlobalAbout = () => <div className="patch-page"><Status>全局设置，对所有游戏生效。</Status><AppUpdatePanel /></div>;

export function GlobalRemote() {
  const [status, setStatus] = useState<RemoteStatus | null>(null);
  const [address, setAddress] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const live = useRef(true);
  async function changeRemote(enabled?: boolean) {
    setBusy(true);
    setError("");
    const action = enabled === undefined ? "读取 Remote 状态" : enabled ? "Remote 启动" : "Remote 关闭";
    try {
      const v = await (enabled === undefined ? getRemoteStatus() : enabled ? startRemote(address) : stopRemote());
      if (!live.current) return;
      setStatus(v);
      if (enabled === undefined)
        setAddress(prev => v.enabled && v.url ? new URL(v.url).hostname : v.addresses.includes(prev) ? prev : v.addresses[0] ?? "");
    } catch (f) {
      if (live.current) setError(`${action}失败：${String(f)}`);
    } finally {
      if (live.current) setBusy(false);
    }
  }
  useEffect(() => { live.current = true; void changeRemote(); return () => { live.current = false; }; }, []);
  const openRemote = (u: string) => { setError(""); try { SteamClient.System.OpenInSystemBrowser(u); } catch (f) { setError(`无法打开 Remote 网页：${String(f)}`); } };
  const copyKey = async (k: string) => {
    setError("");
    try { await navigator.clipboard.writeText(k); toaster.toast({ title: "PatchHub Remote", body: "已复制密钥" }); }
    catch (f) { if (live.current) setError(`复制密钥失败：${String(f)}`); }
  };
  return <div className="patch-page">
    <Status>在可信局域网中的电脑或手机打开访问地址，输入访问密钥即可管理这台设备的全局来源。HTTP 连接以明文传输。</Status>
    {error && <Status warning>{error}</Status>}
    <PanelSection title="Remote">
      <Row><Action disabled={busy} onClick={() => changeRemote()}>刷新状态与网络地址</Action></Row>
      {status && <>
        {status.addresses.length ? <Row><DropdownItem label="局域网 IPv4 地址" layout="below" disabled={busy || status.enabled} rgOptions={status.addresses.map(v => ({ data: v, label: v }))} selectedOption={address} onChange={o => setAddress(o.data)} /></Row> : <Row><Status>未找到可用的局域网 IPv4 地址。</Status></Row>}
        <Row><ToggleField label="启用 Remote" checked={status.enabled} disabled={busy || (!status.enabled && !address)} onChange={e => void changeRemote(e)} /></Row>
        {status.enabled && status.url && status.access_key && <>
          <section className="patch-remote-connection" aria-label="Remote 连接信息">
            <dl><dt>访问地址</dt><dd className="patch-kv-value">{status.url}</dd><dt>本次访问密钥</dt><dd className="patch-remote-pin">{status.access_key}</dd></dl>
            <Focusable className="patch-actions" flow-children="right">
              <Button disabled={busy} onClick={() => openRemote(status.url!)}>打开网页</Button>
              <Button disabled={busy} onClick={() => copyKey(status.access_key!)}>复制密钥</Button>
            </Focusable>
          </section>
          <Row><Status>关闭设置页后仍可访问；停用或插件卸载后停止监听，再次启用将更换密钥。</Status></Row>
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
    session.update({ busy: "正在读取脚本…", busySince: Date.now() });
    try { setEditor({ document: await getScriptSource(sourceId), readOnly }); }
    catch (f) { session.setFeedback({ error: `读取脚本失败：${scriptSourceError(f)}`, note: null }); }
    finally { session.update({ busy: null, busySince: null }); }
  }
  async function saveScript(code: string, sourceId: string | null, apiVersion: number) {
    if (session.getSnapshot().busy) throw Error("其他操作正在进行，请稍后保存");
    session.update({ busy: "正在保存脚本…", busySince: Date.now() });
    try {
      const result = await importScriptSource(code, sourceId, apiVersion);
      session.commitScriptSource(session.getSnapshot().report?.sources ?? [], result.settings_revision);
      const initialUpdate = sourceId === null && result.rule.role === "publisher" && result.rule.enabled;
      let refreshError: string | null = null;
      try {
        await session.refreshSources();
        await session.projectRows(session.getSnapshot().report?.installs.map(r => r.game.instance_id) ?? []);
      } catch (f) { refreshError = `脚本已保存，但刷新来源或游戏状态失败：${scriptSourceError(f)}`; }
      if (initialUpdate) await session.updateSource(result.rule.id, true);
      session.setFeedback(refreshError ? { error: refreshError, note: null }
        : { note: initialUpdate ? "脚本已导入，正在进行初次订阅更新。" : "脚本已保存，尚未执行。请更新来源或重新匹配游戏。", error: null });
    } finally { session.update({ busy: null, busySince: null }); }
  }
  const tasks = Object.values(sourceTasks).filter(t => !sourceTaskTerminal(t.state));
  const changeSources = (action: () => Promise<SourceSubscription[]>, affectsMatching = true) => void session.work("正在更新补丁源…", async () => {
    const sources = await action();
    if (affectsMatching) session.invalidateDiscovery();
    await session.refreshSourceSettings();
    return sources;
  }, () => {});

  return <><div>{busy && <Status>{busy}</Status>}{error && <Status warning>{error}</Status>}{state.sourceReadError && <Status warning>{state.sourceReadError}</Status>}{note && <Status>{note}</Status>}</div>
    <Row><Action disabled={!!busy} onClick={() => void session.work("正在刷新来源…", () => session.refreshSourceSettings(), () => {})}>刷新来源</Action></Row>
    {editor && <div ref={editorSection}><ScriptSourceEditor document={editor.document} readOnly={editor.readOnly}
      onLoadPrompt={editor.document || editor.readOnly ? undefined : async () => (await getScriptSourcePrompt()).prompt}
      onSave={saveScript} onClose={() => setEditor(null)} /></div>}
    <SourcesPage report={report} busy={!!busy || !!editor} tasks={tasks} expandedSources={state.expandedSources} onToggleSource={session.toggleSourceExpanded} changeSources={changeSources}
      onUpdateSource={(id, force) => void session.updateSource(id, force)} onCancelTask={id => void session.cancelSourceTask(id)}
      onInterval={(id, h) => void session.setSourceInterval(id, h)} onMatchGames={() => void session.matchGames(null)}
      onEditScript={(id, ro) => void editScript(id, ro)} onRemoveSource={id => changeSources(() => removeSourceRpc(id))} />
  </>;
}
