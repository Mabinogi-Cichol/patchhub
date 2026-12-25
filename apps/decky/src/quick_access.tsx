import { DropdownItem, PanelSection, TextField } from "@decky/ui";
import { t, filterInstalls, gameDisplayName, installSummary, reason, type Install } from "@patchhub/ui";
import { useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { FaGamepad } from "react-icons/fa";
import { useI18n } from "./i18n";
import { getListPreferences, setListPreferences, subscribeListPreferences } from "./preferences";
import { feedbackFor } from "./session";
import { sourceTaskTargets, sourceTaskTerminal } from "./source-tasks";
import { gamePresentation, matchesGameQuery } from "./steam";
import { tasks } from "./tasks";
import { Action, QueryProgress, Row, Status, css, filterOptions, openManager, openSources, session, useInstallationPolling } from "./ui_shared";

let listScroll = 0, lastGame: string | null = null;
const matchSummary = (item: Install) => installSummary(item, Object.values(session.getSnapshot().sourceTasks).some(t => t.state === "running" && sourceTaskTargets(t, item.game.instance_id, item.game.appid)));

function GameButton({ item }: { item: Install }) {
  const { name, icon } = gamePresentation(item.game.appid, gameDisplayName(item.game));
  const [badIcon, setBadIcon] = useState(false);
  const nameRef = useRef<HTMLSpanElement>(null);
  const [travel, setTravel] = useState(0);
  useLayoutEffect(() => {
    const el = nameRef.current;
    if (!el) return;
    const measure = () => setTravel(Math.max(0, el.scrollWidth - el.clientWidth));
    measure(); const obs = new ResizeObserver(measure); obs.observe(el); return () => obs.disconnect();
  }, [name]);
  const state = matchSummary(item);
  return <div className="patch-game" data-instance={item.game.instance_id}><Action onClick={() => { lastGame = item.game.instance_id; openManager(item.game.instance_id); }}>
    <span className="patch-game-row" aria-label={t("decky.quickAccess.gameLabel", { name, status: state })}>
      {icon && !badIcon ? <img className="patch-game-icon" src={icon} alt="" onError={() => setBadIcon(true)} /> : <span className="patch-game-icon patch-game-fallback"><FaGamepad aria-hidden="true" /></span>}
      <span className="patch-game-text"><span className="patch-game-name" data-overflow={travel > 0} ref={nameRef} style={{ "--travel": `${travel}px`, "--duration": `${Math.max(4, travel / 30 + 2)}s` } as React.CSSProperties}><span aria-hidden="true">{name}</span></span>
        <span className="patch-game-status">{state}</span></span>
    </span></Action></div>;
}

export function QuickAccess() {
  const { t } = useI18n();
  useInstallationPolling();
  const state = useSyncExternalStore(session.subscribe, session.getSnapshot);
  const { report, busy, sourceTasks } = state;
  const { error, note } = feedbackFor(state);
  const { filter, query } = useSyncExternalStore(subscribeListPreferences, getListPreferences);
  const listRef = useRef<HTMLDivElement>(null);
  const running = Object.values(sourceTasks).filter(t => !sourceTaskTerminal(t.state));
  useEffect(() => { void tasks.resume().catch(() => {}); return session.startSourcePolling(); }, []);
  useLayoutEffect(() => { if (listRef.current) listRef.current.scrollTop = listScroll; }, [report, filter, query]);
  const shown = useMemo(() => filterInstalls(report?.installs ?? [], filter, "").filter(i => matchesGameQuery(i, query)), [report, filter, query]);
  useLayoutEffect(() => {
    if (!lastGame || !listRef.current) return;
    const row = Array.from(listRef.current.querySelectorAll<HTMLElement>("[data-instance]")).find(n => n.dataset.instance === lastGame);
    row?.querySelector("button")?.focus();
    if (row) lastGame = null;
  }, [shown]);
  return <div className="patch-qam"><style>{css}</style>
    <div className="patch-qam-controls"><PanelSection title="PatchHub">
      <Row><TextField label={t("decky.quickAccess.search")} value={query} onChange={e => setListPreferences({ query: e.target.value })} /></Row>
      <Row><DropdownItem label={t("decky.quickAccess.filter")} layout="below" rgOptions={filterOptions()} selectedOption={filter} onChange={o => setListPreferences({ filter: o.data })} /></Row>
      {busy && <Row><Status>{busy}</Status></Row>}{error && <Row><Status warning>{error}</Status></Row>}
      {state.installationReadError && <Row><Status warning>{state.installationReadError}</Status></Row>}{state.sourceReadError && <Row><Status warning>{state.sourceReadError}</Status></Row>}
      {running.map(task => <Row key={task.task_id}><QueryProgress task={task} /><Action onClick={() => void session.cancelSourceTask(task.task_id)}>{t("decky.quickAccess.cancel")}</Action></Row>)}
      {note && <Row><Status>{note}</Status></Row>}
    </PanelSection></div>
    <div className="patch-qam-list" ref={listRef} onScroll={e => { listScroll = e.currentTarget.scrollTop; }}>
      <PanelSection title={t("decky.quickAccess.gameList", { count: shown.length })}>
        {shown.map(item => <Row key={item.game.instance_id}><GameButton item={item} /></Row>)}
        {report && report.installs.length > 0 && !shown.length && <Row><Status>{t("decky.quickAccess.noMatches")}</Status><Action onClick={() => setListPreferences({ filter: "all", query: "" })}>{t("decky.quickAccess.clearFilters")}</Action></Row>}
        {report && !report.installs.length && <Row><Status>{t("decky.quickAccess.noGames")}</Status></Row>}
        {report?.diagnostics.filter(d => d.code !== "library_unavailable" && !/^(source_|discovery_|invalid_source_)/.test(d.code)).map((d, i) => <Row key={i}><Status warning>{reason(d.code)}{d.path ? ` · ${d.path}` : ""}</Status></Row>)}
      </PanelSection>
    </div>
    <div className="patch-qam-controls"><PanelSection>
      <Row><Action onClick={openSources}>{t("decky.quickAccess.settings")}</Action></Row>
      <Row><Action onClick={() => void session.refresh()} disabled={!!busy}>{t("decky.quickAccess.rescan")}</Action></Row>
    </PanelSection></div>
  </div>;
}
