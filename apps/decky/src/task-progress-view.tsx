import { t } from "@patchhub/ui";
import { Focusable, ModalRoot, ProgressBar } from "@decky/ui";
import { useLayoutEffect, useRef, type ReactNode } from "react";
import { reason, installationResult, progressStageLabel } from "@patchhub/ui";
import { formatSize } from "./cache";
import { type TaskSnapshot } from "./task-controller";
import { taskProgressPercent } from "./task-progress";
import { GameArtwork } from "./game-artwork";

function duration(seconds: number) { return t("{0} 分 {1} 秒", "{0} min {1} sec", Math.floor(seconds / 60), Math.floor(seconds % 60)); }

const styles = `
  .DialogContent.patch-task-modal { box-sizing:border-box; width:min(640px,calc(100vw - 96px)); max-width:100%; min-height:0; max-height:calc(100vh - 144px); padding:16px 20px; }
  .patch-task-shell { box-sizing:border-box; display:flex; flex-direction:column; min-height:0; max-height:min(520px,calc(100vh - 184px)); overflow:hidden; }
  .patch-task-header { flex:none; }
  .patch-task-header h2 { margin:0 0 6px; font-size:22px; }
  .patch-task-header { padding-bottom:8px; }
  .patch-task-body { flex:1 1 auto; min-height:0; overflow-y:auto; overscroll-behavior:contain; padding-right:6px; }
  .patch-task-artwork .patch-game-artwork { height:80px; margin:0 0 10px; }
  .patch-task-artwork .patch-game-artwork-image, .patch-task-artwork .patch-game-artwork-content { width:100%; height:100%; object-fit:cover; }
  .patch-task-shell p { margin:6px 0; line-height:1.35; overflow-wrap:anywhere; }
  .patch-task-stage { margin:0 0 8px; }
  .patch-task-metrics { display:grid; grid-template-columns:repeat(2,minmax(0,1fr)); gap:4px 16px; margin:12px 0; }
  .patch-task-metrics span { min-width:0; overflow-wrap:anywhere; }
  .patch-task-warning { color:#ffb28d; }
  @media (max-width:600px) {
    .DialogContent.patch-task-modal { width:calc(100vw - 24px); padding:12px 14px; }
    .patch-task-metrics { grid-template-columns:minmax(0,1fr); }
  }
`;

function TaskPanel({ title, onClose, cancelDescription, children }: {
  title: string; onClose: () => void; cancelDescription: string; children: ReactNode;
}) {
  const focus = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => { focus.current?.focus(); }, []);
  return <ModalRoot className="patch-task-modal" onCancel={onClose} closeModal={onClose}
    onEscKeypress={onClose} bDisableBackgroundDismiss bHideCloseIcon>
    <style>{styles}</style>
    <Focusable className="patch-task-shell" ref={focus} tabIndex={-1} preferredFocus noFocusRing
      onCancelActionDescription={cancelDescription}
      onCancel={event => { event.stopPropagation(); onClose(); }}>
      <header className="patch-task-header"><h2>{title}</h2></header>
      <div className="patch-task-body">{children}</div>
    </Focusable>
  </ModalRoot>;
}

export function TaskResultView({ task, onClose }: { task: TaskSnapshot; onClose: () => void }) {
  const recovery = task.result?.state === "needs_recovery" || task.result?.recovery?.required === true || task.error === "task_interrupted";
  const failure = task.result?.cause?.code ?? task.result?.recovery?.code;
  const incomplete = failure === "install_incomplete" || failure === "cancelled_incomplete";
  const message = task.result ? installationResult(task.result) : recovery ? t("解压已中断，已写入文件不会自动恢复，可重新安装补丁。", "Extraction was interrupted. Files already written are not restored automatically. You can reinstall the patch.") : task.state === "completed" ? t("文件已解压到目标目录。", "Files were extracted to the destination.")
    : task.state === "cancelled" ? t("已安全取消。", "Canceled safely.") : t("安装失败。", "Installation failed.");
  const error = incomplete ? undefined : task.result?.recovery?.code ?? task.error ?? task.result?.error;
  return <TaskPanel title={t("安装结果", "Installation result")} onClose={onClose} cancelDescription={t("关闭", "Close")}>
    <p>{message}</p>
    {error && <p className="patch-task-warning">{reason(error)}{task.result?.recovery?.detail ?? task.error_detail ? ` · ${task.result?.recovery?.detail ?? task.error_detail}` : ""}</p>}
  </TaskPanel>;
}

export function TaskProgressView({ task, appid, game, patch, onClose }: {
  task: TaskSnapshot | null; appid: number; game: string; patch: string; onClose: () => void;
}) {
  const stage = task?.state === "cancelling" ? t("正在取消", "Canceling") : task?.state === "rolling_back" ? t("正在恢复原文件", "Restoring original files") : progressStageLabel(task?.stage ?? "starting", task?.substage);
  const progress = taskProgressPercent(task);
  return <TaskPanel title={t("安装补丁", "Install patch")} onClose={onClose} cancelDescription={t("关闭并取消安装", "Close and cancel installation")}>
    <div className="patch-task-artwork"><GameArtwork appid={appid} /></div>
    <p>{game} · {patch}</p>
    <p className="patch-task-stage">{t("当前阶段：", "Current stage: ")}{stage}{progress != null ? ` · ${Math.round(progress)}%` : ""}</p>
    <ProgressBar indeterminate={progress == null} nProgress={progress ?? 0} />
    <div className="patch-task-metrics">
      <span>{t("已处理：", "Processed: ")}{formatSize(task?.bytes_done ?? 0)}{progress != null ? ` / ${formatSize(task!.total_bytes!)}` : t(" / 总量未知", " / total unknown")}</span>
      <span>{t("文件：", "Files: ")}{task?.files_done ?? 0}{task?.total_files != null ? ` / ${task.total_files}` : ""}</span>
      {task?.stage === "downloading" && <span>{t("下载速度：", "Download speed: ")}{formatSize(task.speed_bps)}/s</span>}
      {task?.archive_bytes != null && <span>{t("安装包大小：", "Archive size: ")}{formatSize(task.archive_bytes)}</span>}
      <span>{t("已用：", "Elapsed: ")}{duration(task?.elapsed_seconds ?? 0)}</span>
      {task?.stage === "downloading" && <span>{t("预计剩余：", "Time remaining: ")}{task.eta_seconds == null ? t("估算中", "Estimating") : duration(task.eta_seconds)}</span>}
    </div>
    {task?.current_file && <p>{t("当前文件：", "Current file: ")}{task.current_file}</p>}
    <p>{t("关闭将取消安装；取消后请查看安装结果。", "Closing this window cancels installation. Check the installation result afterward.")}</p>
  </TaskPanel>;
}
