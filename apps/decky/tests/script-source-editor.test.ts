import { sourceLoader } from "./source-loader.ts";
import { scriptSourceError } from "../src/script-source-error.ts";
import assert from "node:assert/strict";
import test from "node:test";
import { readFileSync } from "node:fs";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";

const bundledCode = readFileSync(new URL("../../../crates/core/resources/source-scripts/kagura-en.lua", import.meta.url), "utf8");
const document = {
  source_id: "kagura-en", name: "Kagura Games 海外", api_version: 1, sha256: "a".repeat(64), code: bundledCode,
  rule: { id: "kagura-en", adapter: "lua", enabled: true, role: "publisher", official_title_match: false, priority: 20,
    pages: ["https://www.kaguragames.com/patch/"], page_hosts: ["www.kaguragames.com"], download_hosts: ["kaguraserver.com", "kaguragamespatch.com"] },
};

function mount(doc?: any, readOnly?: boolean, onLoadPrompt?: () => Promise<string>) {
  const values: any[] = [], controls: any[] = [], writes: any[][] = [], copies: string[] = [];
  let hook = 0, closed = false, reject: unknown = false;
  const native: Record<string, any> = {};
  for (const name of ["ButtonItem", "Focusable", "PanelSection", "PanelSectionRow"]) {
    native[name] = (props: any) => { controls.push({ name, props }); return React.createElement(name === "ButtonItem" ? "button" : "div", { disabled: props.disabled }, props.children); };
  }
  const modules: Record<string, any> = {
    "./script-source-error": { scriptSourceError }, "@decky/ui": native,
    react: { ...React, useState(init: any) { const i = hook++; if (!(i in values)) values[i] = typeof init === "function" ? init() : init; return [values[i], (v: any) => { values[i] = typeof v === "function" ? v(values[i]) : v; }]; }, useRef: (current: any) => ({ current }) },
  };
  const exports = sourceLoader(modules, { navigator: { clipboard: { writeText: async (t: string) => { copies.push(t); } } } })("script-source-editor");
  const render = () => { hook = 0; controls.length = 0; return renderToStaticMarkup(React.createElement(exports.ScriptSourceEditor, {
    document: doc, readOnly, onLoadPrompt, onClose: () => { closed = true; },
    onSave: async (...a: any[]) => { writes.push(a); if (reject) throw typeof reject === "boolean" ? Error("script_source_syntax_error: source/custom.lua:8: 完整诊断") : reject; },
  })); };
  const button = (label: string) => controls.find(c => c.name === "ButtonItem" && c.props.children === label).props;
  const hasButton = (label: string) => controls.some(c => c.name === "ButtonItem" && c.props.children === label);
  const input = (label: string) => controls.filter(c => c.name === "Focusable").map(c => React.Children.toArray(c.props.children.props.children).find((ch: any) => ch.type === "textarea") as any).find(el => el.props["aria-label"] === label).props;
  return { render, button, hasButton, input, writes, copies, closed: () => closed, reject: (v: unknown) => { reject = v; } };
}

test("create, edit, read-only and Decky Python exception draft preservation", async () => {
  const prompt = "https://raw.githubusercontent.com/Mabinogi-Cichol/patchhub/main/docs/custom-subscription-sources.md";
  const ed1 = mount(undefined, false, async () => prompt);
  assert.doesNotMatch(ed1.render(), /来源 ID（必填）|规则名称（必填）|安装布局/);
  await ed1.button("复制 AI 提示词").onClick();
  assert.equal(ed1.copies[0], prompt); assert.match(ed1.render(), /AI 提示词已复制/);
  const bigCode = `-- ${"中文".repeat(20000)}\n${bundledCode}`;
  ed1.input("Lua 源码").onChange({ target: { value: bigCode } }); ed1.render(); ed1.reject(true);
  await ed1.button("保存并导入").onClick();
  assert.match(ed1.render(), /source\/custom.lua:8: 完整诊断/);
  assert.equal(ed1.input("Lua 源码").value, bigCode); assert.equal(ed1.closed(), false);
  assert.deepEqual(ed1.writes[0], [bigCode, null, 1]);
  const detail = "script_source_syntax_error: source/custom.lua:1: unexpected symbol near <eof>\nException: text inside a Lua diagnostic";
  const pyErr = { name: "Python Exception", pythonTraceback: `Traceback:\n  File loader.py, line 1\nException: ${detail}\n`, toString: () => "Python Exception" };
  ed1.reject(pyErr); await ed1.button("保存并导入").onClick();
  assert.match(ed1.render(), /text inside a Lua diagnostic/);
  assert.equal(scriptSourceError(pyErr), detail);
  assert.equal(scriptSourceError(Error("clipboard denied")), "Error: clipboard denied");
  ed1.reject(false); await ed1.button("保存并导入").onClick(); assert.equal(ed1.closed(), true);

  const ed2 = mount(document, false, async () => "unused");
  const html2 = ed2.render();
  assert.doesNotMatch(html2, new RegExp(document.sha256)); assert.equal(ed2.hasButton("复制 AI 提示词"), false);
  assert.match(html2, /来源 ID：kagura-en.*显示名称：Kagura Games 海外.*允许访问域名：www\.kaguragames\.com.*允许下载域名：kaguraserver\.com · kaguragamespatch\.com/s);
  await ed2.button("保存并替换 kagura-en").onClick();
  assert.deepEqual(ed2.writes[0], [bundledCode, "kagura-en", 1]); assert.equal(ed2.closed(), true);

  const ed3 = mount(document, true, async () => "unused");
  assert.doesNotMatch(ed3.render(), /保存并替换|复制 AI 提示词/);
  assert.equal(ed3.input("Lua 源码").disabled, true);
  await ed3.button("复制 Lua 源码").onClick();
  assert.equal(ed3.copies[0], bundledCode); assert.equal(ed3.writes.length, 0);
});
