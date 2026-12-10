import assert from "node:assert/strict";
import test from "node:test";
import { candidateMatched, displayPatches, filterInstalls, installSummary, needsAttention, sourceCoverageText, sourceIntervalLabel, sourceIntervalOptions, sourceLastAttemptText, sourceNextDueText, sourcePhaseLabel, type Install, type SourceCandidate } from "@patchhub/ui";
import { candidateConditions, candidateSource, safeSourceUrl } from "../src/discovery.ts";

const candidate = (f: Partial<SourceCandidate> = {}): SourceCandidate => ({ candidate_id: "candidate-1", source_id: "kagura-cn", game_appid: 1227890, game_title: "Summer Memories", patch_title: "夏日狂想曲补丁", source_page: "https://kagurafan.com/patch/", capability: "discover_only", match_basis: "appid", ...f });
const row = (candidates: SourceCandidate[] = []): Install => ({ game: { instance_id: "library-a", appid: 1227890, name: "Summer Memories", library_path: "/a", install_path: "/a/game", buildid: null, availability: "installed", kind: "game" }, match_status: "no_match", patch_installed: false, patches: [], discovery: { status: "complete", candidates, diagnostics: [] } });
const emptyActions = { automatic: { available: false, blockers: [] }, reinstall: { available: false, blockers: [] }, overwrite: { available: false, blockers: [] }, primary: { operation: "overwrite" as const, label: "install" as const, input: "unavailable" as const } };

test("discovery filter, display union, DLC conditions and mirror grouping", () => {
  const verified = row([candidate()]), clue = row([candidate({ match_basis: "title" })]);
  assert.deepEqual(filterInstalls([verified, clue], "matched", ""), [verified]);
  assert.equal(candidateMatched(clue.discovery!.candidates[0]), false);
  assert.equal(needsAttention(verified), false);
  verified.patches = [{ release_id: "old", name: "Old", source_page: "https://example.com", support_level: "discover_only", actions: emptyActions, compatibility: "unknown", blockers: ["test"] }];
  assert.equal(needsAttention(verified), true);

  const g = row([candidate({ candidate_id: "index", source_id: "hgamer" }), candidate({ candidate_id: "official" })]);
  g.patches = [{ release_id: "source-patchmoe-1227890", name: "Installable", source_page: "https://example.com", support_level: "publisher_zip", actions: emptyActions, compatibility: "unknown", blockers: [] }];
  assert.deepEqual(displayPatches(g).map(e => [e.kind, e.key]), [["installable", "source-patchmoe-1227890"], ["discovery", "index"], ["discovery", "official"]]);
  assert.match(candidateSource(g.discovery!.candidates[0]), /HGamer.*补查源/);

  const base = row().game;
  assert.match(candidateConditions(candidate({ variant: "dlc", requires_dlc: [1390150] })), /1390150.*待确认/);
  assert.match(candidateConditions(candidate({ variant: "base", excludes_dlc: [1390150] })), /未使用 DLC 1390150/);
  assert.equal(candidateConditions(candidate({ variant: "dlc", requires_dlc: [1390150] }), { ...base, related_dlc: [{ appid: 1390150, name: "夏日狂想曲+" }], installed_dlc: [1390150] }), "扩展 / DLC · 需要 DLC 夏日狂想曲+ (1390150)（已安装）");
  assert.equal(candidateConditions(candidate({ variant: "dlc", requires_dlc: [1390150] }), { ...base, related_dlc: [{ appid: 1390150, name: "夏日狂想曲+" }], installed_dlc: [] }), "扩展 / DLC · 需要 DLC 夏日狂想曲+ (1390150)（未检测到安装）");

  const gExe = row([candidate({ candidate_id: "official" }), candidate({ candidate_id: "other", source_id: "hgamer" })]);
  gExe.patches = [{ release_id: "exe-1", candidate_id: "official", name: "Installable", source_page: "https://example.com", support_level: "publisher_exe", actions: emptyActions, compatibility: "check_required", blockers: [] }];
  assert.deepEqual(displayPatches(gExe).map(e => [e.kind, e.key]), [["installable", "candidate::official"], ["discovery", "other"]]);

  const gMirror = row([candidate({ candidate_id: "base", variant: "base" }), candidate({ candidate_id: "dlc", variant: "dlc" })]);
  const av = { available: true, blockers: [] };
  const mp = (id: string, cid: string, url: string) => ({ release_id: "source-kagura-cn-1227890", selection_id: id, candidate_id: cid, source_id: "kagura-cn", name: "Mirror", source_page: "https://kagurafan.com/patch/", support_level: "publisher_exe", compatibility: "manual_selection_required", download_url: url, actions: { automatic: av, overwrite: av, reinstall: { available: false, blockers: [] }, primary: { operation: "overwrite", label: "install", input: "automatic" } }, blockers: [] });
  gMirror.patches = [mp("exe-1", "base", "https://kaguraserver.com/a.exe"), mp("exe-2", "base", "https://kaguragamespatch.com/a.exe"), mp("exe-dlc", "dlc", "https://kaguraserver.com/d.exe")] as Install["patches"];
  const entries = displayPatches(gMirror);
  assert.equal(entries.length, 2);
  assert.equal(entries[0].kind === "installable" && entries[0].choices.length, 2);
});

test("safeSourceUrl, neutral query states and schedule helpers", () => {
  for (const url of ["https://kagurafan.com/patch/", "https://hgamer.tw/zh-CN/patches/game"]) assert.equal(safeSourceUrl(url), true);
  for (const url of ["http://example.com", "https://localhost/", "https://127.0.0.1/", "https://10.0.0.1/", "https://[::1]/", "https://example.local/", "https://u:p@example.com/", "javascript:alert(1)", "https://example.com:8443/"]) assert.equal(safeSourceUrl(url), false, url);
  for (const status of ["pending", "publisher_match", "fallback_match", "no_match", "incomplete", "failed"]) {
    const g = row(); g.discovery!.status = status;
    assert.equal(installSummary(g), "暂无补丁结果"); assert.equal(installSummary(g, true), "正在匹配补丁");
  }
  assert.equal(installSummary(row([candidate({ match_basis: "title" })])), "找到补丁来源");
  assert.deepEqual([sourceIntervalLabel(0), sourceIntervalLabel(6), sourceIntervalLabel(72), sourceIntervalLabel(336)], ["关闭", "6 小时", "3 天", "14 天"]);
  assert.deepEqual(sourceIntervalOptions().map(o => o.data), [0, 6, 12, 24, 72, 168, 336]);
  assert.equal(sourceCoverageText({ complete: true, status: "source_refreshed" }), "索引覆盖完整");
  assert.match(sourceNextDueText({ interval_hours: 24, next_due_at: 100 }, Date.parse("2026-10-11T00:00:00Z")), /已到更新周期/);
  assert.match(sourceLastAttemptText({ checked_at: 100, status: "source_refreshed" }), /已实时查询/);
  assert.match(sourcePhaseLabel("details"), /补丁详情/);
});
