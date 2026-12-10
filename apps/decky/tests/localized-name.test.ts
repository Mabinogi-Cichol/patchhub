import assert from "node:assert/strict";
import test from "node:test";
import { filterInstalls, gameDisplayName, type Install } from "@patchhub/ui";
import { gamePresentation, matchesGameQuery, transactionGameName } from "../src/steam.ts";

const oldInstall = (): Install => JSON.parse(JSON.stringify({
  game: { instance_id: "library:2303800", appid: 2303800, name: "My Life as a Cult Leader", library_path: "/steam", install_path: "/steam/game", buildid: null, availability: "installed", kind: "game" },
  patch_installed: false, match_status: "no_match", patches: [],
}));

function withAppStore(store: object | undefined, check: () => void) {
  const orig = Object.getOwnPropertyDescriptor(globalThis, "window");
  try { Object.defineProperty(globalThis, "window", { configurable: true, value: store ? { appStore: store } : {} }); check(); }
  finally { if (orig) Object.defineProperty(globalThis, "window", orig); else Reflect.deleteProperty(globalThis, "window"); }
}

test("localized display name, shared search, and Decky Steam priority", () => {
  const item = oldInstall();
  assert.equal("localized_name" in item.game, false);
  assert.equal(gameDisplayName(item.game), "My Life as a Cult Leader");
  item.game.localized_name = "   "; assert.equal(gameDisplayName(item.game), "My Life as a Cult Leader");
  item.game.localized_name = " Default name "; item.game.name_language = null; assert.equal(gameDisplayName(item.game), "Default name");
  item.game.localized_name = " 妃神会秘史 ";
  for (const q of ["my life", "妃神会", "2303800"]) assert.deepEqual(filterInstalls([item], "all", q), [item]);
  assert.deepEqual(filterInstalls([item], "all", "missing"), []);
  withAppStore({ GetAppOverviewByAppID: () => ({ display_name: "Steam 名称" }), GetIconURLForApp: () => "" }, () => {
    assert.equal(gamePresentation(item.game.appid, gameDisplayName(item.game)).name, "Steam 名称");
    for (const q of ["Steam 名称", "My Life", "2303800"]) assert.equal(matchesGameQuery(item, q), true);
    assert.equal(transactionGameName([item], item.game.instance_id), "Steam 名称");
  });
  for (const store of [{ GetAppOverviewByAppID: () => null }, { GetAppOverviewByAppID: () => ({ display_name: "   " }), GetIconURLForApp: () => "" }, { GetAppOverviewByAppID: () => { throw new Error("unavailable"); } }]) {
    withAppStore(store, () => {
      assert.equal(gamePresentation(item.game.appid, gameDisplayName(item.game)).name, "妃神会秘史");
      assert.equal(transactionGameName([item], item.game.instance_id), "妃神会秘史");
    });
  }
  withAppStore({ GetAppOverviewByAppID: () => null }, () => {
    assert.equal(matchesGameQuery(item, "妃神会"), true);
    assert.equal(transactionGameName([item], "missing"), "missing");
  });
  item.game.localized_name = null;
  withAppStore(undefined, () => {
    assert.equal(gamePresentation(item.game.appid, gameDisplayName(item.game)).name, item.game.name);
    assert.equal(transactionGameName([item], item.game.instance_id), item.game.name);
  });
});
