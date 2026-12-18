import assert from "node:assert/strict";
import test from "node:test";
import { readFileSync } from "node:fs";
import { installInput, manualDownloadInput, manualDownloadRequestKey, primaryActionBlockers, primaryInstallAction } from "../src/actions.ts";
import { installationResult, installSummary, filterInstalls, reason, type Install, type InstallerOutcome, type ActionBlockerCode, type Patch, type PatchActions, type SourceCandidate } from "@patchhub/ui";

const av = (available: boolean, blockers: { code: ActionBlockerCode; detail?: string }[] = []) => ({ available, blockers });
const actions = (v: Partial<PatchActions> = {}): PatchActions => ({ automatic: av(false), reinstall: av(false), overwrite: av(false), primary: { operation: "overwrite", label: "install", input: "unavailable" }, ...v });
const patch = (f: Partial<Patch> = {}): Patch => ({ release_id: "r", name: "p", source_page: "https://example.test", support_level: "publisher_zip", actions: actions(), compatibility: "verified_metadata", blockers: [], ...f });

test("install summary, shared status fixture and primary actions", () => {
  const mkRow = (patches: Patch[]) => ({ game: { instance_id: "g", appid: 1, name: "g", library_path: "", install_path: "", buildid: "1", availability: "installed", kind: "steam" }, match_status: "matched", patch_installed: false, patches });
  const auto = patch({ actions: actions({ automatic: av(true), primary: { operation: "overwrite", label: "install", input: "automatic" } }) });
  assert.equal(installSummary(mkRow([patch({ support_level: "discover_only" })])), "找到补丁来源");
  assert.equal(installSummary(mkRow([auto])), "有可用补丁");
  assert.equal(installSummary({ ...mkRow([auto]), patch_installed: true }), "已安装补丁");

  const cases = JSON.parse(readFileSync(new URL("../../../packages/contracts/fixtures/patch-status.json", import.meta.url), "utf8")) as any[];
  for (const c of cases) {
    const row = { game: { instance_id: c.name, appid: 1, name: c.name, library_path: "", install_path: "", availability: "installed", kind: "game" },
      match_status: "no_match", patch_installed: c.patch_installed, patches: c.has_action ? [patch({ actions: actions({ automatic: av(true) }) })] : [],
      discovery: { status: "complete", candidates: c.has_source && !c.has_action ? [{}] : [], diagnostics: [] } } as Install;
    assert.equal(installSummary(row), c.status, c.name);
    assert.equal(filterInstalls([row], "installed", "").length, c.installed_count, c.name);
  }

  assert.equal(installInput(auto), "");
  assert.equal(installInput(patch({ actions: actions({ automatic: av(false, [{ code: "zip_download_unavailable" }]) }) })), null);
  const unavailOv = patch({ actions: actions({ overwrite: av(true), primary: { operation: "overwrite", label: "overwrite", input: "unavailable" } }) });
  assert.deepEqual(primaryInstallAction(unavailOv), { operation: "overwrite", label: "overwrite", input: "unavailable", available: false });
  assert.equal(installInput(null), null);

  const cand = { source_id: "publisher", candidate_id: "c1" } as SourceCandidate;
  for (const url of ["https://downloads.example.test/file.zip", "https://example.test/download?id=1", "http://example.test/download"]) {
    const inp = manualDownloadInput(cand, ` ${url} `)!;
    assert.deepEqual(inp, { source_id: "publisher", candidate_id: "c1", url });
    assert.notEqual(manualDownloadRequestKey("game", inp), manualDownloadRequestKey("other", inp));
  }
  for (const bad of ["", "not a URL", "file:///tmp/p.zip", "javascript:alert(1)"]) assert.equal(manualDownloadInput(cand, bad), null);

  const blk = patch({ actions: actions({ automatic: av(true), overwrite: av(false, [{ code: "needs_recovery" }]), primary: { operation: "overwrite", label: "install", input: "automatic" } }) });
  assert.deepEqual(primaryActionBlockers(blk), []);
  assert.deepEqual(primaryActionBlockers({ ...blk, actions: { ...blk.actions, primary: { operation: "overwrite", label: "overwrite", input: "unavailable" } } }), [{ code: "needs_recovery" }]);
});

test("installationResult disposition, recovery and direct extraction warnings", () => {
  const out = (disposition: "completed" | "cancelled" | "failed", recovery = false) => ({ disposition, cause: { code: "file_changed" }, recovery: recovery ? { required: true } : null } as InstallerOutcome);
  assert.match(installationResult(out("completed")), /安装完成/);
  assert.match(installationResult(out("cancelled")), /安全取消/);
  assert.match(installationResult(out("failed")), /安装未完成.*游戏文件已变化/);
  assert.match(installationResult(out("failed", true)), /历史安装未完成/);
  assert.match(installationResult({ disposition: "failed", cause: { code: "install_incomplete" } } as InstallerOutcome), /安装未完成，已写入的文件未恢复/);
  assert.match(installationResult({ disposition: "failed", cause: { code: "cancelled_incomplete" } } as InstallerOutcome), /安装已取消，但已写入的文件未恢复/);
  assert.match(installationResult({ disposition: "completed", direct: true, error: "history_save_failed: ro" } as InstallerOutcome), /文件已解压到目标目录.*提示.*history_save_failed/);
  const dirCancel = installationResult({ disposition: "cancelled", direct: true, cause: { code: "cancelled_incomplete" }, error: "cancelled_incomplete; history_save_failed" } as InstallerOutcome);
  assert.match(dirCancel, /已写入的文件未恢复/); assert.doesNotMatch(dirCancel, /安全取消/);
});

test("7z installation errors have Chinese messages", () => {
  for (const code of ["invalid_7z", "sevenz_encrypted_unsupported", "sevenz_link_or_special_file", "sevenz_member_size_mismatch", "download_not_7z"]) {
    assert.match(reason(code), /7Z/);
  }
});
