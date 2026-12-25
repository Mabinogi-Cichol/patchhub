import { sourceLoader } from "./source-loader.ts";
import assert from "node:assert/strict";
import test from "node:test";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { installationResult, progressStageLabel, t } from "@patchhub/ui";
import type { TaskSnapshot } from "../src/task-controller.ts";

const controls: Record<string, any>[] = [];
const native = {
  ModalRoot: (p: any) => { controls.push(p); return React.createElement("section", {}, p.children); },
  Focusable: (p: any) => React.createElement("div", { "data-close-hint": p.onCancelActionDescription }, p.children),
  ProgressBar: () => React.createElement("progress"),
};

const exports = sourceLoader({
  "@decky/ui": native,
  "@patchhub/ui": { reason: (c: string) => `原因：${c}`, installationResult, progressStageLabel, t },
  "./cache": { formatSize: (b: number) => `${b} B` },
  "./task-progress": { taskProgressPercent: (t: TaskSnapshot | null) => t ? 50 : null },
  "./game-artwork": { GameArtwork: ({ appid }: { appid: number }) => appid === 1 ? React.createElement("img", { "data-game-artwork": appid, alt: "" }) : null },
})("task-progress-view");

const task = (state: TaskSnapshot["state"]): TaskSnapshot => ({
  task_id: "one", kind: "install", state, stage: "applying", substage: "writing", bytes_done: 5, total_bytes: 10,
  files_done: 1, total_files: 2, current_file: "data.bin", archive_bytes: 10, elapsed_seconds: 1, speed_bps: 0, eta_seconds: null, result: null, error: null,
});

test("progress modal close hints, artwork, stages and substages", () => {
  controls.length = 0; let closed = 0;
  const html = renderToStaticMarkup(React.createElement(exports.TaskProgressView, { task: task("running"), appid: 1, game: "游戏", patch: "补丁", onClose: () => { closed++; } }));
  assert.match(html, /data-close-hint="关闭并取消安装".*<progress/s);
  assert.doesNotMatch(html, /<button|关闭进度窗口/);
  const modal = controls.at(-1)!;
  assert.equal(modal.bDisableBackgroundDismiss, true); assert.equal(modal.bHideCloseIcon, true);
  modal.onCancel(); modal.closeModal(); modal.onEscKeypress(); assert.equal(closed, 3);
  for (const val of [null, task("running"), task("cancelling")]) {
    const h = renderToStaticMarkup(React.createElement(exports.TaskProgressView, { task: val, appid: 1, game: "游戏", patch: "补丁", onClose() {} }));
    assert.ok(h.indexOf('data-game-artwork="1"') < h.indexOf("游戏 · 补丁"));
  }
  const noArt = renderToStaticMarkup(React.createElement(exports.TaskProgressView, { task: task("running"), appid: 2, game: "无图", patch: "补丁", onClose() {} }));
  assert.doesNotMatch(noArt, /<img/); assert.match(noArt, /关闭将取消安装/);
  for (const stage of ["connecting", "downloading", "validating", "reading_archive", "extracting", "planning", "applying", "rolling_back", "cleanup"])
    assert.match(renderToStaticMarkup(React.createElement(exports.TaskProgressView, { task: { ...task("running"), stage, substage: null }, appid: 1, game: "游戏", patch: "补丁", onClose() {} })), new RegExp(progressStageLabel(stage)));
  for (const substage of ["backing_up", "writing", "committing"])
    assert.match(renderToStaticMarkup(React.createElement(exports.TaskProgressView, { task: { ...task("running"), substage }, appid: 1, game: "游戏", patch: "补丁", onClose() {} })), new RegExp(progressStageLabel("applying", substage)));
});

test("terminal results, recovery override and interrupted work", () => {
  for (const [state, msg] of [["completed", "文件已解压到目标目录"], ["cancelled", "已安全取消"], ["failed", "安装失败"]] as const) {
    const h = renderToStaticMarkup(React.createElement(exports.TaskResultView, { task: task(state), onClose() {} }));
    assert.match(h, new RegExp(msg)); assert.match(h, /data-close-hint="关闭"/);
    assert.doesNotMatch(h, /<button|<progress|<img|data.bin/);
  }
  for (const state of ["failed", "cancelled"] as const) {
    const val = { ...task(state), result: { transaction_id: "tx", instance_id: "game", release_id: "patch", state: "needs_recovery", disposition: "failed" as const, recovery: { required: true, code: "recovery_conflict", detail: "game file changed" }, error: "recovery_conflict" } };
    const h = renderToStaticMarkup(React.createElement(exports.TaskResultView, { task: val, onClose() {} }));
    assert.match(h, /历史安装未完成|解压已中断/); assert.match(h, /game file changed|recovery_conflict/); assert.doesNotMatch(h, /已安全取消/);
  }
  assert.match(renderToStaticMarkup(React.createElement(exports.TaskResultView, { task: { ...task("failed"), error: "task_interrupted" }, onClose() {} })), /解压已中断/);
});
