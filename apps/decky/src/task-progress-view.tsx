import { Focusable, ModalRoot, ProgressBar } from "@decky/ui";
import { useLayoutEffect, useRef, type ReactNode } from "react";
import { t, reason, installationResult, progressStageLabel } from "@patchhub/ui";
import { formatSize } from "./cache";
import type { TaskSnapshot } from "./task-controller";
import { taskProgressPercent } from "./task-progress";
import { GameArtwork } from "./game-artwork";

const duration = (s: number) => t("decky.taskProgress.duration", { minutes: Math.floor(s / 60), seconds: Math.floor(s % 60) });
const styles = `.DialogContent.patch-task-modal{box-sizing:border-box;width:min(640px,calc(100vw - 96px));max-width:100%;min-height:0;max-height:calc(100vh - 144px);padding:16px 20px}.patch-task-shell{box-sizing:border-box;display:flex;flex-direction:column;min-height:0;max-height:min(520px,calc(100vh - 184px));overflow:hidden}.patch-task-header{flex:none;padding-bottom:8px}.patch-task-header h2{margin:0 0 6px;font-size:22px}.patch-task-body{flex:1 1 auto;min-height:0;overflow-y:auto;overscroll-behavior:contain;padding-right:6px}.patch-task-artwork .patch-game-artwork{height:80px;margin:0 0 10px}.patch-task-artwork .patch-game-artwork-image,.patch-task-artwork .patch-game-artwork-content{width:100%;height:100%;object-fit:cover}.patch-task-shell p{margin:6px 0;line-height:1.35;overflow-wrap:anywhere}.patch-task-stage{margin:0 0 8px}.patch-task-metrics{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:4px 16px;margin:12px 0}.patch-task-metrics span{min-width:0;overflow-wrap:anywhere}.patch-task-warning{color:#ffb28d}@media (max-width:600px){.DialogContent.patch-task-modal{width:calc(100vw - 24px);padding:12px 14px}.patch-task-metrics{grid-template-columns:minmax(0,1fr)}}`;

function TaskPanel({ title, onClose, cancelDescription, children }: { title: string; onClose: () => void; cancelDescription: string; children: ReactNode }) {
  const focus = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => { focus.current?.focus(); }, []);
  return <ModalRoot className="patch-task-modal" onCancel={onClose} closeModal={onClose} onEscKeypress={onClose} bDisableBackgroundDismiss bHideCloseIcon>
    <style>{styles}</style>
    <Focusable className="patch-task-shell" ref={focus} tabIndex={-1} preferredFocus noFocusRing onCancelActionDescription={cancelDescription} onCancel={e => { e.stopPropagation(); onClose(); }}>
      <header className="patch-task-header"><h2>{title}</h2></header>
      <div className="patch-task-body">{children}</div>
    </Focusable>
  </ModalRoot>;
}

export function TaskResultView({ task, onClose }: { task: TaskSnapshot; onClose: () => void }) {
  const recovery = task.result?.state === "needs_recovery" || task.result?.recovery?.required === true || task.error === "task_interrupted";
  const failure = task.result?.cause?.code ?? task.result?.recovery?.code;
  const incomplete = failure === "install_incomplete" || failure === "cancelled_incomplete";
  const message = task.result ? installationResult(task.result) : recovery ? t("decky.taskProgress.interrupted") : task.state === "completed" ? t("decky.taskProgress.extracted") : task.state === "cancelled" ? t("decky.taskProgress.cancelled") : t("decky.taskProgress.failed");
  const error = incomplete ? undefined : task.result?.recovery?.code ?? task.error ?? task.result?.error;
  const detail = task.result?.recovery?.detail ?? task.error_detail;
  return <TaskPanel title={t("decky.taskProgress.result")} onClose={onClose} cancelDescription={t("decky.taskProgress.close")}>
    <p>{message}</p>
    {error && <p className="patch-task-warning">{reason(error)}{detail ? ` · ${detail}` : ""}</p>}
  </TaskPanel>;
}

export function TaskProgressView({ task, appid, game, patch, onClose }: { task: TaskSnapshot | null; appid: number; game: string; patch: string; onClose: () => void }) {
  const stage = task?.state === "cancelling" ? t("decky.taskProgress.cancelling") : task?.state === "rolling_back" ? t("decky.taskProgress.rollingBack") : progressStageLabel(task?.stage ?? "starting", task?.substage);
  const progress = taskProgressPercent(task);
  return <TaskPanel title={t("decky.taskProgress.installing")} onClose={onClose} cancelDescription={t("decky.taskProgress.closeAndCancel")}>
    <div className="patch-task-artwork"><GameArtwork appid={appid} /></div>
    <p>{game} · {patch}</p>
    <p className="patch-task-stage">{t("decky.taskProgress.stage")}{stage}{progress != null ? ` · ${Math.round(progress)}%` : ""}</p>
    <ProgressBar indeterminate={progress == null} nProgress={progress ?? 0} />
    <div className="patch-task-metrics">
      <span>{t("decky.taskProgress.processed")}{formatSize(task?.bytes_done ?? 0)}{progress != null ? ` / ${formatSize(task!.total_bytes!)}` : t("decky.taskProgress.unknownTotal")}</span>
      <span>{t("decky.taskProgress.files")}{task?.files_done ?? 0}{task?.total_files != null ? ` / ${task.total_files}` : ""}</span>
      {task?.stage === "downloading" && <span>{t("decky.taskProgress.speed")}{formatSize(task.speed_bps)}/s</span>}
      {task?.archive_bytes != null && <span>{t("decky.taskProgress.archiveSize")}{formatSize(task.archive_bytes)}</span>}
      <span>{t("decky.taskProgress.elapsed")}{duration(task?.elapsed_seconds ?? 0)}</span>
      {task?.stage === "downloading" && <span>{t("decky.taskProgress.remaining")}{task.eta_seconds == null ? t("decky.taskProgress.estimating") : duration(task.eta_seconds)}</span>}
    </div>
    {task?.current_file && <p>{t("decky.taskProgress.currentFile")}{task.current_file}</p>}
    <p>{t("decky.taskProgress.closeHint")}</p>
  </TaskPanel>;
}
