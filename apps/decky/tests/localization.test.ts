import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import { getUiLanguage, reason, setUiLanguage, sourceIntervalLabel, t } from "@patchhub/ui";
import { consoleLanguage, createLanguageInitialization, detectConsoleLanguage, initializeConsoleLanguage } from "../src/localization.ts";

afterEach(() => setUiLanguage("zh"));

test("Chinese Steam names and locale tags select Chinese; everything else selects English", () => {
  for (const value of ["schinese", "tchinese", "chinese", "simplifiedchinese", "traditionalchinese", "zh", "zh-CN", "zh-TW", "zh-HK", "zh-Hans", "zh-Hant-TW", "ZH_cn", "sc_schinese", "sc-tchinese"])
    assert.equal(consoleLanguage(value), "zh", value);
  for (const value of ["english", "en-US", "german", "de-DE", "japanese", "ja", "fr", "unknown", "", undefined, null, 42])
    assert.equal(consoleLanguage(value), "en", String(value));
});

test("Steam language takes precedence over browser and other localization preferences", async () => {
  assert.equal(await detectConsoleLanguage({ SteamClient: { Settings: { GetCurrentLanguage: async () => "english" } }, LocalizationManager: { m_rgLocalesToUse: ["zh-CN"] }, navigator: { language: "zh-CN" } }), "en");
  assert.equal(await detectConsoleLanguage({ SteamClient: { Settings: { GetCurrentLanguage: async () => "schinese" } }, navigator: { language: "en-US" } }), "zh");
  assert.equal(await detectConsoleLanguage({ SteamClient: { Settings: { GetCurrentLanguage: () => "unrecognized-language" } }, navigator: { language: "zh-CN" } }), "en");
  assert.equal(await detectConsoleLanguage({ LocalizationManager: { m_rgLocalesToUse: ["en-US", "zh-CN"] }, navigator: { language: "zh-CN" } }), "en");
});

test("unavailable or throwing Steam API uses bounded fallbacks and unknown selects English", async () => {
  assert.equal(await detectConsoleLanguage({}), "en");
  assert.equal(await detectConsoleLanguage({ SteamClient: { Settings: { GetCurrentLanguage() { throw Error("unavailable"); } } }, window: { LocalizationManager: { m_rgLocalesToUse: ["sc-tchinese"] } } }), "zh");
  assert.equal(await detectConsoleLanguage({ navigator: { language: "ja-JP" } }), "en");
  assert.equal(await detectConsoleLanguage({ navigator: { language: "zh-CN" } }), "en");
  assert.equal(await detectConsoleLanguage({ SteamClient: { Settings: { GetCurrentLanguage: () => new Promise(() => {}) } }, navigator: { language: "en-US" } }, 5), "en");
});

test("initialization delivers the selected locale before it becomes ready", async () => {
  let finish!: () => void;
  const delivered: string[] = [];
  let ready = false;
  const pending = initializeConsoleLanguage(language => {
    delivered.push(language);
    return new Promise<void>(resolve => { finish = resolve; });
  }, { SteamClient: { Settings: { GetCurrentLanguage: async () => "tchinese" } } }).then(() => { ready = true; });
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(delivered, ["zh"]);
  assert.equal(getUiLanguage(), "zh");
  assert.equal(ready, false);
  finish(); await pending;
  assert.equal(ready, true);
});

test("failed or stalled backend locale delivery does not silently start business UI", async () => {
  await assert.rejects(initializeConsoleLanguage(async () => { throw Error("offline"); }, {}), /offline/);
  await assert.rejects(initializeConsoleLanguage(() => new Promise(() => {}), {}, 5, 5), /ui_language_timeout/);
  assert.equal(getUiLanguage(), "en");
});

test("a successful retry is shared with subsequently mounted views", async () => {
  let attempts = 0;
  const session = createLanguageInitialization(async () => {
    if (++attempts === 1) throw Error("offline");
    return "en";
  });
  const original = session.current;
  await assert.rejects(original, /offline/);
  const retried = session.retry();
  assert.notEqual(session.current, original);
  assert.equal(session.current, retried);
  assert.equal(await session.current, "en");
  assert.equal(await session.current, "en");
  assert.equal(attempts, 2);
});

test("built-in copy switches languages while dynamic names and placeholders stay opaque", () => {
  const external = "中文游戏 · custom {0} / source-name";
  setUiLanguage("zh");
  assert.equal(t("正在更新 {0}", "Updating {0}", external), "正在更新 " + external);
  assert.equal(sourceIntervalLabel(0), "关闭");
  assert.equal(sourceIntervalLabel(6), "6 小时");
  setUiLanguage("en");
  assert.equal(t("正在更新 {0}", "Updating {0}", external), "Updating " + external);
  assert.equal(sourceIntervalLabel(0), "Off");
  assert.equal(sourceIntervalLabel(6), "6 hours");
  assert.equal(reason(external), external);
});
