import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { runInNewContext } from "node:vm";
import ts from "typescript";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import * as ui from "@patchhub/ui";

afterEach(() => ui.setUiLanguage("zh"));
const require = createRequire(import.meta.url);
const output = ts.transpileModule(readFileSync(new URL("../src/localization-view.tsx", import.meta.url), "utf8"), {
  compilerOptions: { jsx: ts.JsxEmit.ReactJSX, module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText;
const tick = () => new Promise(resolve => setImmediate(resolve));

function mount(initial: Promise<ui.UiLanguage>, retry: () => Promise<ui.UiLanguage>) {
  const values: any[] = [];
  let hook = 0, first = true, childRenders = 0, button: any, cleanup: (() => void) | undefined;
  const modules: Record<string, any> = {
    "@patchhub/ui": ui,
    "@decky/ui": {
      PanelSection: ({ children }: any) => React.createElement("section", {}, children),
      PanelSectionRow: ({ children }: any) => React.createElement("div", {}, children),
      DialogButton: (props: any) => { button = props; return React.createElement("button", {}, props.children); },
    },
    react: { ...React,
      useState(value: any) { const index = hook++; if (!(index in values)) values[index] = value; return [values[index], (next: any) => { values[index] = next; }]; },
      useRef(value: any) { const index = hook++; if (!(index in values)) values[index] = { current: value }; return values[index]; },
      useEffect(effect: () => () => void) { if (first) cleanup = effect(); },
    },
  };
  const exports: Record<string, any> = {};
  runInNewContext(output, { exports, require: (name: string) => modules[name] ?? require(name) });
  function BusinessView() { childRenders++; return React.createElement("p", {}, "business"); }
  const render = () => { hook = 0; const html = renderToStaticMarkup(React.createElement(exports.LanguageBoundary, { initial, retry }, React.createElement(BusinessView))); first = false; return html; };
  return { render, children: () => childRenders, retry: () => button.onClick(), cleanup: () => cleanup?.() };
}

test("business view does not mount before locale delivery completes", async () => {
  let resolve!: (value: ui.UiLanguage) => void;
  const pending = new Promise<ui.UiLanguage>(done => { resolve = done; });
  const view = mount(pending, () => pending);
  assert.equal(view.render(), ""); assert.equal(view.children(), 0);
  resolve("en"); await tick();
  assert.match(view.render(), /business/); assert.equal(view.children(), 1);
  view.cleanup();
});

test("delivery failure offers a localized retry and keeps business calls gated", async () => {
  ui.setUiLanguage("en");
  const view = mount(Promise.reject(Error("offline")), async () => "en");
  view.render(); await tick();
  assert.match(view.render(), /Could not synchronize|Retry/);
  assert.equal(view.children(), 0);
  view.retry(); await tick();
  assert.match(view.render(), /business/);
  view.cleanup();
});

test("Chinese initialization errors use Chinese copy", async () => {
  ui.setUiLanguage("zh");
  const view = mount(Promise.reject(Error("offline")), async () => "zh");
  view.render(); await tick();
  assert.match(view.render(), /无法与插件同步界面语言|重试/);
  assert.equal(view.children(), 0);
  view.cleanup();
});
