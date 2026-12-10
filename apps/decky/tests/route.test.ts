import test from "node:test";
import assert from "node:assert/strict";
import { decodeInstance, encodeInstance, settingsPage, settingsRoutes } from "../src/route.ts";

test("instance encoding round trip, legacy fallback, and non-shadowing settings routes", () => {
  for (const v of ["3239270|/home/deck/.local/share/Steam|/home/deck/.local/share/Steam/steamapps/common/Night Shift Nurses", "游戏一|/media/deck/sd/steamapps/common/游戏名称", "42|/home/deck/.local/share/Steam|/x", "1|/a/b|/c d"]) {
    const enc = encodeInstance(v);
    assert.match(enc, /^[A-Za-z0-9_-]+$/); assert.ok(!enc.includes("/") && !enc.includes("%"));
    assert.equal(decodeInstance(enc), v);
  }
  assert.equal(decodeInstance("3239270%7C%2Fhome"), "3239270%7C%2Fhome");
  const paths = Object.values(settingsRoutes);
  for (const cur of paths) assert.deepEqual(paths.filter(r => cur === r || cur.startsWith(`${r}/`)), [cur]);
  assert.deepEqual([settingsPage("subscriptions"), settingsPage("cache"), settingsPage("remote"), settingsPage("about"), settingsPage()],
    [settingsRoutes.sources, settingsRoutes.cache, settingsRoutes.remote, settingsRoutes.about, settingsRoutes.sources]);
});
