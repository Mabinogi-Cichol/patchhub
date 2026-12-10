import assert from "node:assert/strict";
import test from "node:test";
import { getListPreferences, setListPreferences, subscribeListPreferences } from "../src/preferences.ts";
import { gamePresentation } from "../src/steam.ts";

test("list preferences subscription and Steam game presentation fallbacks", () => {
  setListPreferences({ filter: "all", query: "夜勤" });
  let oldNotifications = 0;
  subscribeListPreferences(() => oldNotifications++)();
  let nextPanel = getListPreferences();
  const unsub = subscribeListPreferences(() => { nextPanel = getListPreferences(); });
  setListPreferences({ filter: "matched" });
  assert.equal(oldNotifications, 0);
  assert.deepEqual(nextPanel, { filter: "matched", query: "夜勤" });
  for (const filter of ["installed", "attention", "all"] as const) {
    setListPreferences({ filter }); assert.deepEqual(nextPanel, { filter, query: "夜勤" });
  }
  unsub();
  const orig = Object.getOwnPropertyDescriptor(globalThis, "window");
  try {
    Object.defineProperty(globalThis, "window", { configurable: true, value: { appStore: { GetAppOverviewByAppID: () => ({ display_name: "夜勤病栋" }), GetIconURLForApp: () => "https://example.test/icon.jpg" } } });
    assert.deepEqual(gamePresentation(3239270, "Night Shift"), { name: "夜勤病栋", icon: "https://example.test/icon.jpg" });
    window.appStore.GetIconURLForApp = () => { throw new Error("icon unavailable"); };
    assert.deepEqual(gamePresentation(3239270, "Night Shift"), { name: "夜勤病栋" });
    window.appStore.GetAppOverviewByAppID = () => null;
    assert.deepEqual(gamePresentation(3239270, "Night Shift"), { name: "Night Shift" });
    Object.defineProperty(globalThis, "window", { configurable: true, value: {} });
    assert.deepEqual(gamePresentation(3239270, "Night Shift"), { name: "Night Shift" });
  } finally {
    if (orig) Object.defineProperty(globalThis, "window", orig); else Reflect.deleteProperty(globalThis, "window");
  }
});
