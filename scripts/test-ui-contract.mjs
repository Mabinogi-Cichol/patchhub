import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { build } from "esbuild";
import { fileURLToPath } from "node:url";
async function load(path) {
  const result = await build({ entryPoints: [fileURLToPath(new URL(path, import.meta.url))], bundle: true, write: false, platform: "node", format: "esm" });
  return import(`data:text/javascript;base64,${Buffer.from(result.outputFiles[0].text).toString("base64")}`);
}
const ui = await load("../packages/ui/src/index.ts");
const protocol = await load("../packages/contracts/generated/protocol.ts");
const cases = JSON.parse(await readFile(new URL("../packages/contracts/fixtures/v5/cases.json", import.meta.url), "utf8"));
const success = method => cases.responses.find(c => c.name === `${method}-success`).response.result;
assert.deepEqual(success("get_capabilities").methods, [...protocol.METHODS]);
for (const id of ["", "a".repeat(129), "\u0001", "界".repeat(43)]) assert.equal(protocol.validId(id, protocol.MAX_REQUEST_ID_BYTES), false);
assert.equal(protocol.validId("界".repeat(42), protocol.MAX_REQUEST_ID_BYTES), true);
assert.equal(ui.reason("unknown_future_code"), "unknown_future_code");
assert.equal(ui.getLocale(), "zh-CN");
assert.equal(ui.getLocalePreference(), "zh-CN");
assert.deepEqual(ui.SUPPORTED_LOCALES, ["zh-CN", "zh-TW", "en", "ja"]);
for (const [alias, locale] of [
  ["SCHINESE", "zh-CN"], ["zh_Hans", "zh-CN"], ["zh-SG", "zh-CN"],
  ["tchinese", "zh-TW"], ["zh-Hant", "zh-TW"], ["zh_HK", "zh-TW"], ["zh-MO", "zh-TW"],
  ["english", "en"], ["en_GB", "en"], ["fr-FR", "en"], ["ja_JP", "ja"], ["japanese", "ja"],
]) assert.equal(ui.normalizeLocale(alias), locale);
assert.equal(ui.reason("Error: discovery_http_429"), "来源网页返回 HTTP 429，请稍后重试。");
assert.equal(ui.progressStageLabel("applying", "unknown_substage"), "applying");
assert.equal(ui.sourcePhaseLabel("unknown_phase"), "准备中");
const localeChanges = [];
const unsubscribe = ui.subscribeLocale(() => localeChanges.push([ui.getLocalePreference(), ui.getLocale()]));
ui.setLocale("en");
ui.setLocale("en");
assert.equal(ui.reason("Error: discovery_http_429"), "The source page returned HTTP 429. Try again later.");
assert.equal(ui.workflowState("committed"), "Installation complete");
assert.equal(ui.t("core.remote.invalid_field", { k: "$value{other}" }), "Invalid field: $value{other}");
assert.equal(ui.t("core.remote.invalid_field", {}), "Invalid field: {k}");
assert.equal(ui.t("missing.{k}", { k: "value" }), "missing.{k}");
assert.equal(ui.SOURCE_INTERVAL_PRESETS[1].label, "6 hours");
assert.equal(ui.sourceIntervalLabel(1), "1 hour");
assert.equal(ui.sourceNextDueText({}), "Automatic updates are off");
assert.equal(ui.sourceNextDueText({ interval_hours: 24 }), "Every 24 hours, awaiting first successful update");
ui.setLocale("auto", "zh_Hant");
assert.equal(ui.sourceIntervalOptions()[1].label, "6 小時");
ui.setLocale("ja");
assert.equal(ui.progressStageLabel("applying"), "ファイルに書き込み中");
unsubscribe();
ui.setLocale("zh-CN");
assert.deepEqual(localeChanges, [["en", "en"], ["auto", "zh-TW"], ["ja", "ja"]]);
const patch = success("scan").installs[0].patches[0];
assert.equal(ui.primaryInstallAction(patch).available, true);
const blocked = structuredClone(patch);
blocked.actions.automatic = { available: false, blockers: [{ code: "game_not_ready" }] };
blocked.actions.primary.input = "unavailable";
assert.equal(ui.primaryInstallAction(blocked).available, false);
assert.equal(ui.installInput(blocked), null);
const committed = success("install_patch");
committed.cleanup = {status:"partial",performed:true,removed_bytes:0,failures:[{code:"cleanup_failed",detail:"disk"}]};
assert.equal(ui.installationResult(committed), "安装完成");
for (const c of cases.events.filter(c => !c.error && c.event.event === "install_progress")) {
  assert.equal(typeof ui.progressStageLabel(c.event.stage, c.event.substage), "string");
  if (c.event.total_bytes === null) assert.equal(ui.progressPercent(c.event.bytes_done, c.event.total_bytes), null);
}
for (const url of ["http://example.com", "https://user@example.com", "https://127.0.0.1", "https://foo.local", "https://example.com:444", "https://localhost./", "https://foo.localhost./", "https://foo.local./", "https://example.com./"]) assert.equal(ui.safeSourceUrl(url), false);
assert.equal(ui.safeSourceUrl("https://example.com/source"), true);
for (const code of ["fresh", "source_refreshed", "source_not_modified"]) assert.equal(ui.sourceRefreshSucceeded(code), true);
console.log("Shared v5 generated DTO, UTF-8 bounds, action refusal, terminal, progress and URL fixtures passed");
