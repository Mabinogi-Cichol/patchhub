import assert from "node:assert/strict";
import test from "node:test";
import { backupSummary, backupClearNote, autoCleanupNote, cacheClearNote, cacheSummary, formatSize, gameCacheClearNote } from "../src/cache.ts";

test("formatSize, cache/backup summaries and cleanup notes", () => {
  for (const [n, s] of [[0, "0 B"], [512, "512 B"], [1024, "1.0 KiB"], [1024 * 1024 * 1.5, "1.5 MiB"], [Number.NaN, "—"], [-5, "0 B"]] as const)
    assert.equal(formatSize(n), s);
  assert.equal(cacheSummary({ entries: 0, total_bytes: 0, diagnostics: [] }), "0 B");
  assert.equal(cacheSummary({ entries: 2, total_bytes: 1536, diagnostics: [] }), "1.5 KiB");
  assert.match(cacheSummary({ entries: 1, total_bytes: 1024, diagnostics: [{ code: "permission_denied" }] }), /1.0 KiB.*部分路径无法统计/);
  const r = (status: "not_requested" | "completed" | "partial" | "failed" | "busy", removed_bytes = 0) =>
    ({ status, performed: status === "completed" || status === "partial", removed_bytes, failures: [] });
  assert.match(cacheClearNote(r("completed")), /已清理 0 B/);
  assert.match(cacheClearNote(r("completed", 1536)), /1\.5 KiB/);
  assert.match(cacheClearNote(r("not_requested")), /未执行/);
  assert.match(cacheClearNote(r("busy")), /稍后重试/);
  assert.match(cacheClearNote({ ...r("partial", 1536), failures: [{ code: "disk_unavailable", detail: "磁盘不可用" }] }), /1\.5 KiB.*磁盘不可用.*重试/);
  assert.match(cacheClearNote(r("failed", 512)), /清理失败.*512 B.*重试/);
  assert.match(gameCacheClearNote(r("completed", 2048)), /2\.0 KiB 本地游戏数据缓存/);
  assert.equal(gameCacheClearNote({ status: "completed", performed: false, removed_bytes: 0, failures: [] }), "当前没有可清理的本地游戏数据缓存。");
  assert.match(autoCleanupNote(true), /已开启/); assert.match(autoCleanupNote(false), /已关闭/);
  assert.equal(backupSummary({ files: 2, total_bytes: 1536, failures: [] }), "2 个文件 · 1.5 KiB");
  assert.match(backupSummary({ files: 0, total_bytes: 0, failures: [{ code: "cleanup_failed" }] }), /部分路径无法统计/);
  assert.match(backupClearNote({ status: "completed", removed_files: 0, removed_bytes: 0, failures: [] }), /没有需要清理/);
  assert.match(backupClearNote({ status: "partial", removed_files: 1, removed_bytes: 1024, failures: [{ code: "cleanup_failed", detail: "拒绝访问" }] }), /1 个.*1.0 KiB.*部分清理失败.*拒绝访问.*重试/);
  assert.match(backupClearNote({ status: "failed", removed_files: 0, removed_bytes: 0, failures: [{ code: "installer_busy" }] }), /安装任务进行中/);
  assert.match(backupClearNote({ status: "partial", removed_files: 1, removed_bytes: 1024, failures: [{ code: "installer_busy" }] }), /1 个.*1.0 KiB.*部分清理失败/);
});
