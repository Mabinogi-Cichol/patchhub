import { t } from "@patchhub/ui";
import { showModal } from "@decky/ui";
import { useEffect, useSyncExternalStore } from "react";
import { TaskProgressView, TaskResultView } from "./task-progress-view";
import { useI18n } from "./i18n";
import { taskIsTerminal, tasks, type TaskSnapshot } from "./tasks";

function TaskModal({ appid, game, patch, onTerminal, onExit }: { appid: number; game: string; patch: string; onTerminal: (task: TaskSnapshot) => void; onExit: () => void }) {
  useI18n();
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
export function hideTask() {
  const previous = modal;
  modalOwner = null; modal = null;
  previous?.Close();
}
export function showTask(appid: number, game: string, patch: string, onTerminal: (task: TaskSnapshot) => void) {
  if (modal) return;
  const owner = {};
  modalOwner = owner;
  modal = showModal(<TaskModal appid={appid} game={game} patch={patch} onTerminal={onTerminal} onExit={() => {
    // Programmatic replacement must not let an old modal cancel a new task.
    if (modalOwner !== owner) return;
    modalOwner = null; modal = null; tasks.dismount();
  }} />, undefined, { strTitle: t("decky.taskModal.title"), bHideMainWindowForPopouts: false });
}
