import { sourceLoader } from "./source-loader.ts";
import assert from "node:assert/strict";
import test from "node:test";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";

function fixture(appStore: any, available = true) {
  const props: any[] = [], states: unknown[] = [], image = { current: { is_default_image: false } };
  let hook = 0;
  class NativeImage extends React.Component<any> {
    GetSourcesForAsset() {} OnImageLoaded() {}
    render() { props.push(this.props); return React.createElement("img", { alt: this.props.alt }); }
  }
  const exports = sourceLoader({ "@decky/ui": {
    findModuleExport: (p: (v: unknown) => boolean) => { assert.equal(p(() => null), false); assert.equal(p(NativeImage), true); return available ? NativeImage : undefined; },
    ErrorBoundary: ({ children }: any) => children,
  }, react: { ...React, useRef: () => image, useState: (init: unknown) => { const i = hook++; if (!(i in states)) states[i] = init; return [states[i], (n: unknown) => { states[i] = n; }]; } } }, { window: { appStore } })("game-artwork");
  return { props, image, render: (appid: number) => { hook = 0; return renderToStaticMarkup(React.createElement(exports.GameArtwork, { appid })); } };
}

test("GameArtwork native Hero rendering, missing fallbacks, and load/error states", () => {
  const overviews = new Map([1, 2].map(appid => [appid, { appid, display_name: `Game ${appid}` }]));
  const v = fixture({ GetAppOverviewByAppID: (id: number) => overviews.get(id) });
  for (const appid of [1, 2]) {
    const html = v.render(appid), p = v.props.at(-1);
    assert.equal(p.app, overviews.get(appid));
    assert.deepEqual([p.eAssetType, p.allowCustomization, p.neverShowTitle, p.alt, typeof p.onError], [1, false, true, "", "function"]);
    assert.match(html, /hidden=""/); assert.doesNotMatch(html, /button|tabindex|input/);
  }
  for (const store of [undefined, {}, { GetAppOverviewByAppID: () => null }, { GetAppOverviewByAppID: () => { throw new Error("Steam unavailable"); } }])
    assert.equal(fixture(store).render(1), "");
  assert.equal(fixture({ GetAppOverviewByAppID: () => ({ appid: 1 }) }, false).render(1), "");
  const store = { GetAppOverviewByAppID: () => ({ appid: 1 }) };
  const loaded = fixture(store); loaded.render(1); loaded.props.at(-1).onLoad();
  assert.doesNotMatch(loaded.render(1), /hidden=/); assert.match(loaded.render(1), /<img/);
  const failed = fixture(store); failed.render(1); failed.props.at(-1).onError(); assert.equal(failed.render(1), "");
  const generic = fixture(store); generic.render(1); generic.image.current.is_default_image = true; generic.props.at(-1).onLoad();
  assert.equal(generic.render(1), "");
});
