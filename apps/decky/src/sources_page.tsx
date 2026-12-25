import { Button, DropdownItem, Focusable, PanelSection, TextField, ToggleField } from "@decky/ui";
import { t, sourceCoverageText, sourceIntervalOptions, sourceLastAttemptText, sourceLastSuccessText, sourceNextDueText, type ScanResult, type SourceSubscription } from "@patchhub/ui";
import { useEffect, useState } from "react";
import { sourceCardSummary, sourceTaskStatusText, sourceTaskTerminal, type SourceTaskSnapshot } from "./source-tasks";
import { Action, InfoRow, Row, Status, setSourceEnabled, setSourceName } from "./ui_shared";

type SourceHandlers = {
  busy: boolean; changeSources: (action: () => Promise<SourceSubscription[]>, affectsMatching?: boolean) => void;
  onUpdateSource: (id: string, force: boolean) => void; onCancelTask: (id: string) => void;
  onInterval: (id: string, h: number) => void; onEditScript: (id?: string, ro?: boolean) => void; onRemoveSource: (id: string) => void;
};

function SourceCard({ source, busy, expanded, onToggle, task, changeSources, onUpdateSource, onCancelTask, onInterval, onEditScript, onRemoveSource }: SourceHandlers & {
  source: SourceSubscription; expanded: boolean; onToggle: () => void; task?: SourceTaskSnapshot;
}) {
  const publisher = source.role !== "fallback_indexer", builtin = source.origin === "builtin";
  const [name, setName] = useState(source.name);
  const [confirming, setConfirming] = useState(false);
  useEffect(() => setName(source.name), [source.name]);
  const summary = sourceCardSummary(source, task), contentId = `patch-source-${encodeURIComponent(source.id)}`;
  const updating = !!(task && !sourceTaskTerminal(task.state));
  return <div className="patch-source-card">
    <Focusable className="patch-source-header">
      <Button className="patch-source-heading" aria-expanded={expanded} aria-controls={contentId} onClick={onToggle}>
        <span className="patch-source-heading-main"><span className="patch-source-heading-name">{source.name}</span><span className="patch-source-heading-arrow" aria-hidden="true">{expanded ? "▾" : "▸"}</span></span>
        <span className="patch-source-heading-state">{source.enabled ? t("decky.sources.enabled") : t("decky.sources.disabled")}</span>
        {summary && <span className={`patch-source-heading-task${summary.warning ? " patch-warning" : ""}`}>{summary.text}</span>}
      </Button>
      {publisher && <Button className="patch-source-refresh" aria-label={t("decky.sources.update", { name: source.name })} disabled={busy || updating} onClick={() => onUpdateSource(source.id, false)}><span aria-hidden="true">↻</span></Button>}
    </Focusable>
    {expanded && <div id={contentId} className="patch-source-body" role="group" aria-label={source.name}>
      <Row><TextField label={t("decky.sources.name")} value={name} disabled={busy} onChange={e => setName(e.target.value)} /></Row>
      <Row><Action disabled={busy || !name.trim() || name.trim() === source.name} onClick={() => changeSources(() => setSourceName(source.id, name), false)}>{t("decky.sources.saveName")}</Action></Row>
      {source.script && (builtin
        ? <><Row><Status>{t("decky.sources.bundled")}</Status></Row><Row><Action disabled={busy} onClick={() => onEditScript(source.id, true)}>{t("decky.sources.viewScript")}</Action></Row></>
        : <><Row><Action disabled={busy} onClick={() => onEditScript(source.id)}>{t("decky.sources.editScript")}</Action></Row>
          {confirming
            ? <Row><Status>{t("decky.sources.removeHint")}</Status>
              <Action disabled={busy} onClick={() => { setConfirming(false); onRemoveSource(source.id); }}>{t("decky.sources.confirmRemove")}</Action>
              <Action disabled={busy} onClick={() => setConfirming(false)}>{t("decky.sources.cancel")}</Action></Row>
            : <Row><Action disabled={busy} onClick={() => setConfirming(true)}>{t("decky.sources.remove")}</Action></Row>}</>)}
      <InfoRow label={t("decky.sources.website")} below>{source.pages.join(" · ")}</InfoRow>
      <InfoRow label={t("decky.sources.pageDomains")} below>{source.page_hosts?.length ? source.page_hosts.join(" · ") : t("decky.sources.none")}</InfoRow>
      <InfoRow label={t("decky.sources.downloadDomains")} below>{source.download_hosts?.length ? source.download_hosts.join(" · ") : t("decky.sources.none")}</InfoRow>
      {publisher && <><InfoRow label={t("decky.sources.entries")}>{t("decky.sources.revision", { count: source.entry_count, revision: source.revision })}</InfoRow><InfoRow label={t("decky.sources.coverage")}>{sourceCoverageText(source)}</InfoRow><InfoRow label={t("decky.sources.lastSuccess")}>{sourceLastSuccessText(source)}</InfoRow><InfoRow label={t("decky.sources.autoUpdate")}>{sourceNextDueText(source)}</InfoRow></>}
      <InfoRow label={t("decky.sources.lastAttempt")}>{sourceLastAttemptText(source)}</InfoRow>
      <Row><ToggleField label={t("decky.sources.enable", { name: source.name })} checked={source.enabled} disabled={busy} onChange={en => changeSources(() => setSourceEnabled(source.id, en))} /></Row>
      {publisher ? <>
        <Row><DropdownItem label={t("decky.sources.interval")} layout="below" rgOptions={sourceIntervalOptions()} selectedOption={source.interval_hours} onChange={o => onInterval(source.id, o.data)} /></Row>
        {updating ? <Row><Status>{sourceTaskStatusText(task!)}</Status><Action onClick={() => onCancelTask(task!.task_id)}>{t("decky.sources.cancelUpdate")}</Action></Row>
          : <Row><Action disabled={busy} onClick={() => onUpdateSource(source.id, false)}>{t("decky.sources.manualUpdate")}</Action></Row>}
      </> : <Row><Status>{t("decky.sources.fallbackHint")}</Status></Row>}
    </div>}
  </div>;
}

export function SourcesPage(props: SourceHandlers & { expandedSources: Record<string, boolean>; onToggleSource: (id: string) => void; report: ScanResult | null; tasks: SourceTaskSnapshot[]; onMatchGames: () => void }) {
  const { report, busy, tasks, expandedSources, onToggleSource, onUpdateSource, onCancelTask, onMatchGames, onEditScript } = props;
  const sources = report?.sources ?? [];
  const publishers = sources.filter(s => s.role !== "fallback_indexer"), fallbacks = sources.filter(s => s.role === "fallback_indexer");
  const taskFor = (id: string) => tasks.find(t => t.kind === "update_source" && t.key === id);
  const pendingIds = publishers.filter(s => s.enabled && !taskFor(s.id)).map(s => s.id);
  const renderCard = (s: SourceSubscription, withTask: boolean) => (
    <SourceCard key={s.id} {...props} source={s} expanded={expandedSources[s.id] === true} onToggle={() => onToggleSource(s.id)} task={withTask ? taskFor(s.id) : undefined} />
  );
  return <div className="patch-page">
    <Status>{t("decky.sources.globalHint")}</Status>
    <PanelSection title={t("decky.sources.matching")}><Row><Action disabled={busy} onClick={onMatchGames}>{t("decky.sources.matchAll")}</Action></Row><Row><Status>{t("decky.sources.matchHint")}</Status></Row></PanelSection>
    {!!tasks.length && <PanelSection title={t("decky.sources.tasks")}>{tasks.map(task => <Row key={task.task_id}><Status>{sourceTaskStatusText(task)}</Status><Action onClick={() => onCancelTask(task.task_id)}>{t("decky.sources.cancel")}</Action></Row>)}</PanelSection>}
    <PanelSection title={t("decky.sources.index")}>
      {!!publishers.length && <Row><Action disabled={busy || !pendingIds.length} onClick={() => pendingIds.forEach(id => onUpdateSource(id, false))}>{t("decky.sources.updateAll")}</Action></Row>}
      {publishers.length ? publishers.map(s => renderCard(s, true)) : <Row><Status>{t("decky.sources.noIndex")}</Status></Row>}
    </PanelSection>
    <PanelSection title={t("decky.sources.fallback")}>{fallbacks.length ? fallbacks.map(s => renderCard(s, false)) : <Row><Status>{t("decky.sources.noFallback")}</Status></Row>}</PanelSection>
    <PanelSection title={t("decky.sources.scripts")}><Row><Action disabled={busy} onClick={() => onEditScript()}>{t("decky.sources.importScript")}</Action></Row></PanelSection>
  </div>;
}
