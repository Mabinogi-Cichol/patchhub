import { Button, DropdownItem, Focusable, PanelSection, TextField, ToggleField } from "@decky/ui";
import { sourceCoverageText, sourceIntervalOptions, sourceLastAttemptText, sourceLastSuccessText, sourceNextDueText, type ScanResult, type SourceSubscription } from "@patchhub/ui";
import { useEffect, useState } from "react";
import { sourceCardSummary, sourceTaskStatusText, sourceTaskTerminal, type SourceTaskSnapshot } from "./source-tasks";

import { Action, InfoRow, Row, Status, setSourceEnabled, setSourceName } from "./ui_shared";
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
        <span className="patch-source-heading-state">{source.enabled ? "已启用" : "已停用"}</span>
        {summary && <span className={`patch-source-heading-task${summary.warning ? " patch-warning" : ""}`}>{summary.text}</span>}
      </Button>
      {publisher && <Button className="patch-source-refresh" aria-label={`更新 ${source.name}`} disabled={busy || updating}
        onClick={() => onUpdateSource(source.id, false)}><span aria-hidden="true">↻</span></Button>}
    </Focusable>
    {expanded && <div id={contentId} className="patch-source-body" role="group" aria-label={source.name}>
      <Row><TextField label="来源名称" value={name} disabled={busy} onChange={e => setName(e.target.value)} /></Row>
      <Row><Action disabled={busy || !name.trim() || name.trim() === source.name}
        onClick={() => changeSources(() => setSourceName(source.id, name), false)}>保存名称</Action></Row>
      {source.script && <>
        {builtin
          ? <>
            <Row><Status>内置来源随版本更新，脚本只读。</Status></Row>
            <Row><Action disabled={busy} onClick={() => onEditScript(source.id, true)}>查看脚本</Action></Row>
          </>
          : <>
            <Row><Action disabled={busy} onClick={() => onEditScript(source.id)}>编辑脚本</Action></Row>
            {confirming
              ? <Row>
                <Status>删除后该来源不再参与更新和匹配；本机缓存文件保留但不再生效。</Status>
                <Action disabled={busy} onClick={() => { setConfirming(false); onRemoveSource(source.id); }}>确认删除</Action>
                <Action disabled={busy} onClick={() => setConfirming(false)}>取消</Action>
              </Row>
              : <Row><Action disabled={busy} onClick={() => setConfirming(true)}>删除来源</Action></Row>}
          </>}
      </>}
      <InfoRow label="站点" below>{source.pages.join(" · ")}</InfoRow>
      <InfoRow label="访问域名" below>{source.page_hosts?.length ? source.page_hosts.join(" · ") : "无"}</InfoRow>
      <InfoRow label="下载域名" below>{source.download_hosts?.length ? source.download_hosts.join(" · ") : "无"}</InfoRow>
      {publisher && <>
        <InfoRow label="索引条目">{source.entry_count} 条 · 修订 {source.revision}</InfoRow>
        <InfoRow label="索引覆盖">{sourceCoverageText(source)}</InfoRow>
        <InfoRow label="最近成功">{sourceLastSuccessText(source)}</InfoRow>
        <InfoRow label="自动更新">{sourceNextDueText(source)}</InfoRow>
      </>}
      <InfoRow label="最近尝试">{sourceLastAttemptText(source)}</InfoRow>
      <Row><ToggleField label={`启用 ${source.name}`} checked={source.enabled} disabled={busy}
        onChange={enabled => changeSources(() => setSourceEnabled(source.id, enabled))} /></Row>
      {publisher ? <>
        <Row><DropdownItem label="自动更新间隔" layout="below" rgOptions={sourceIntervalOptions()}
          selectedOption={source.interval_hours} onChange={option => onInterval(source.id, option.data)} /></Row>
        {task && !sourceTaskTerminal(task.state)
          ? <Row><Status>{sourceTaskStatusText(task)}</Status><Action onClick={() => onCancelTask(task.task_id)}>取消更新</Action></Row>
          : <Row><Action disabled={busy} onClick={() => onUpdateSource(source.id, false)}>手动更新</Action></Row>}
      </> : <Row><Status>补查源：仅对单个游戏查询，不参与定时更新，也没有更新间隔。</Status></Row>}
    </div>}
  </div>;
}

export function SourcesPage({ report, busy, tasks, expandedSources, onToggleSource, changeSources, onUpdateSource, onCancelTask, onInterval, onMatchGames, onEditScript, onRemoveSource }: {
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
    <Status>全局设置，对所有游戏生效。索引源按间隔抓取目录并建立本地索引；补查源（包括 HGamer 与脚本来源）按游戏实时查询，不参与索引定时更新。</Status>
    <PanelSection title="匹配游戏"><Row><Action disabled={busy} onClick={onMatchGames}>匹配全部游戏</Action></Row>
      <Row><Status>来源更新后使用已更新的索引增量匹配当前游戏库；单个游戏可在游戏详情重新匹配。</Status></Row></PanelSection>
    {!!tasks.length && <PanelSection title="来源任务">{tasks.map(task => <Row key={task.task_id}>
      <Status>{sourceTaskStatusText(task)}</Status><Action onClick={() => onCancelTask(task.task_id)}>取消</Action>
    </Row>)}</PanelSection>}
    <PanelSection title="索引源">
      {!!publishers.length && <Row><Action disabled={busy || !pendingPublisherIds.length}
        onClick={() => pendingPublisherIds.forEach(id => onUpdateSource(id, false))}>全部更新</Action></Row>}
      {publishers.map(source => <SourceCard key={source.id} source={source} busy={busy}
        expanded={expandedSources[source.id] === true} onToggle={() => onToggleSource(source.id)} task={taskFor(source.id)}
        changeSources={changeSources} onUpdateSource={onUpdateSource} onCancelTask={onCancelTask} onInterval={onInterval} onEditScript={onEditScript} onRemoveSource={onRemoveSource} />)}
      {!publishers.length && <Row><Status>尚未配置索引源。</Status></Row>}
    </PanelSection>
    <PanelSection title="补查源">
      {fallbacks.map(source => <SourceCard key={source.id} source={source} busy={busy}
        expanded={expandedSources[source.id] === true} onToggle={() => onToggleSource(source.id)}
        changeSources={changeSources} onUpdateSource={onUpdateSource} onCancelTask={onCancelTask} onInterval={onInterval} onEditScript={onEditScript} onRemoveSource={onRemoveSource} />)}
      {!fallbacks.length && <Row><Status>尚未配置补查源。</Status></Row>}
    </PanelSection>
    <PanelSection title="脚本来源"><Row><Action disabled={busy} onClick={() => onEditScript()}>导入脚本来源</Action></Row></PanelSection>
  </div>;
}
