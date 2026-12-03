import assert from "node:assert/strict";
import test from "node:test";
import { readFileSync } from "node:fs";
import { installInput, manualDownloadInput, manualDownloadRequestKey, primaryActionBlockers, primaryInstallAction } from "../src/actions.ts";
import { installationResult, installSummary, filterInstalls, type Install, type InstallerOutcome, type ActionBlockerCode, type Patch, type PatchActions, type SourceCandidate, type Transaction } from "@patchhub/ui";

const availability = (available: boolean, blockers: { code: ActionBlockerCode; detail?: string }[] = []) => ({ available, blockers });
const actions = (values: Partial<PatchActions> = {}): PatchActions => ({
  automatic: availability(false), reinstall: availability(false), overwrite: availability(false),
  primary: { operation: "overwrite", label: "install", input: "unavailable" }, ...values,
});
const patch = (fields: Partial<Patch> = {}): Patch => ({
  release_id: "r", name: "p", source_page: "https://example.test", support_level: "publisher_zip", actions: actions(),
  compatibility: "verified_metadata", blockers: [], ...fields,
});

test("install summary consumes required backend actions", () => {
  const row = (patches: Patch[]) => ({ game: { instance_id: "g", appid: 1, name: "g", library_path: "", install_path: "", buildid: "1", availability: "installed", kind: "steam" }, match_status: "matched", patch_installed: false, patches });
  const guidance = patch({ support_level: "discover_only" });
  const available = patch({ actions: actions({ automatic: availability(true), primary: { operation: "overwrite", label: "install", input: "automatic" } }) });
  assert.equal(installSummary(row([guidance])), "找到补丁来源");
  assert.equal(installSummary(row([guidance, available])), "有可用补丁");
  assert.equal(installSummary(row([{ ...available, compatibility: "manual_selection_required" }])), "有可用补丁");
  assert.equal(installSummary({ ...row([available]), patch_installed: true }), "已安装补丁");
});

test("shared patch status fixture controls summary and installed filter", () => {
  const cases = JSON.parse(readFileSync(new URL("../../../packages/contracts/fixtures/patch-status.json", import.meta.url), "utf8")) as Array<{
    name: string; patch_installed: boolean; has_action: boolean; has_source: boolean; status: string; installed_count: number;
  }>;
  for (const entry of cases) {
    const row = {
      game: { instance_id: entry.name, appid: 1, name: entry.name, library_path: "", install_path: "", availability: "installed", kind: "game" },
      match_status: "no_match", patch_installed: entry.patch_installed,
      patches: entry.has_action ? [patch({ actions: actions({ automatic: availability(true) }) })] : [],
      discovery: { status: "complete", candidates: entry.has_source && !entry.has_action ? [{}] : [], diagnostics: [] },
    } as Install;
    assert.equal(installSummary(row), entry.status, entry.name);
    assert.equal(filterInstalls([row], "installed", "").length, entry.installed_count, entry.name);
  }
});

test("automatic primary input requires the core action", () => {
  const value = patch({ actions: actions({
    automatic: availability(true), primary: { operation: "overwrite", label: "install", input: "automatic" },
  }) });
  assert.deepEqual(primaryInstallAction(value), { operation: "overwrite", label: "install", input: "automatic", available: true });
  assert.equal(installInput(value), "");
});

test("unavailable automatic download keeps the primary action disabled", () => {
  const value = patch({ actions: actions({
    automatic: availability(false, [{ code: "zip_download_unavailable" }]), primary: { operation: "overwrite", label: "install", input: "unavailable" },
  }) });
  assert.equal(primaryInstallAction(value).available, false);
  assert.equal(installInput(value), null);
});

test("unavailable external overwrite keeps its label but remains disabled", () => {
  const value = patch({ actions: actions({
    overwrite: availability(true), primary: { operation: "overwrite", label: "overwrite", input: "unavailable" },
  }) });
  assert.deepEqual(primaryInstallAction(value), { operation: "overwrite", label: "overwrite", input: "unavailable", available: false });
  assert.equal(installInput(value), null);
  assert.equal(installInput(null), null);
});

test("manual downloads bind the candidate and complete URL without requiring a filename extension", () => {
  const candidate = { source_id: "publisher", candidate_id: "candidate-1" } as SourceCandidate;
  for (const url of ["https://downloads.example.test/file.zip", "https://other.example.test/file.exe", "https://example.test/download?id=1", "http://example.test/download"]) {
    const input = manualDownloadInput(candidate, ` ${url} `)!;
    assert.deepEqual(input, { source_id: candidate.source_id, candidate_id: candidate.candidate_id, url });
    assert.notEqual(manualDownloadRequestKey("game", input), manualDownloadRequestKey("other", input));
    assert.notEqual(manualDownloadRequestKey("game", input), manualDownloadRequestKey("game", { ...input, url: `${url}#changed` }));
    assert.notEqual(manualDownloadRequestKey("game", input), manualDownloadRequestKey("game", { ...input, candidate_id: "candidate-2" }));
  }
  for (const input of ["", "   ", "not a URL", "file:///tmp/p.zip", "javascript:alert(1)"]) assert.equal(manualDownloadInput(candidate, input), null);
  assert.equal(manualDownloadInput(undefined, "https://example.test/download"), null);
});

test("blocker display follows the selected path and omits unrelated reinstall advice", () => {
  const value = patch({ actions: actions({
    automatic: availability(true), reinstall: availability(false, [{ code: "reinstall_unowned_or_incomplete" }]),
    overwrite: availability(false, [{ code: "needs_recovery" }]),
    primary: { operation: "overwrite", label: "install", input: "automatic" },
  }) });
  assert.deepEqual(primaryActionBlockers(value), []);
  const unavailable = { ...value, actions: { ...value.actions, primary: { operation: "overwrite" as const, label: "overwrite" as const, input: "unavailable" as const } } };
  assert.deepEqual(primaryActionBlockers(unavailable), [{ code: "needs_recovery" }]);
});
test("installation RPC result consumes core disposition and recovery", () => {
  const outcome = (disposition: "completed" | "cancelled" | "failed", recovery = false) => ({
    disposition, cause: { code: "file_changed" }, recovery: recovery ? { required: true } : null,
  } as InstallerOutcome);
  assert.match(installationResult(outcome("completed")), /安装完成/);
  assert.match(installationResult(outcome("cancelled")), /安全取消/);
  assert.match(installationResult(outcome("failed")), /安装未完成.*游戏文件已变化/);
  assert.match(installationResult(outcome("failed", true)), /历史安装未完成/);
  assert.match(
    installationResult({ disposition: "failed", cause: { code: "install_incomplete" } } as InstallerOutcome),
    /安装未完成，已写入的文件未恢复/,
  );
  assert.match(
    installationResult({ disposition: "failed", cause: { code: "cancelled_incomplete" } } as InstallerOutcome),
    /安装已取消，但已写入的文件未恢复/,
  );
});


test("completed direct extraction preserves auxiliary warnings", () => {
  const result = installationResult({ disposition: "completed", direct: true, error: "history_save_failed: read-only" } as InstallerOutcome);
  assert.match(result, /文件已解压到目标目录/);
  assert.match(result, /提示.*history_save_failed/);
});

test("direct cancellation reports partial writes even with auxiliary warnings", () => {
  const result = installationResult({ disposition: "cancelled", direct: true, cause: { code: "cancelled_incomplete" }, error: "cancelled_incomplete; history_save_failed" } as InstallerOutcome);
  assert.match(result, /已写入的文件未恢复/);
  assert.doesNotMatch(result, /安全取消/);
});
