import { sourceLoader } from "./source-loader.ts";
import { scriptSourceError } from "../src/script-source-error.ts";
import assert from "node:assert/strict";
import test from "node:test";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import * as ui from "@patchhub/ui";
import * as actions from "../src/actions.ts";
import * as discovery from "../src/discovery.ts";
import * as sourceTasks from "../src/source-tasks.ts";
import * as route from "../src/route.ts";
import { feedbackFor, needsRecovery } from "../src/session.ts";
import type { Install, Patch, SourceCandidate } from "@patchhub/ui";

const game = (): Install => ({ game: { instance_id: "game", appid: 1, name: "测试游戏", library_path: "/library", install_path: "/library/game", buildid: "123", availability: "installed", kind: "game" }, patch_installed: false, patches: [], match_status: "no_match", discovery: { status: "failed", candidates: [], diagnostics: [{ code: "source_refresh_failed", detail: "query-secret", source_id: null }] } });
const candidate = { source_id: "publisher", candidate_id: "candidate-1", patch_title: "来源补丁", source_page: "https://example.test/source", match_basis: "appid", warnings: ["language_unknown"], format_reported: "unknown", format_observed: "unknown" } as SourceCandidate;
const avail = { available: true, blockers: [] }, unavail = { available: false, blockers: [] };
const patch = (fields: Partial<Patch> = {}): Patch => ({ release_id: "release", name: "补丁", source_page: "https://example.test/source", support_level: "managed_zip", compatibility: "verified_metadata", blockers: [], actions: { automatic: avail, overwrite: avail, reinstall: unavail, primary: { input: "automatic", operation: "overwrite", label: "install" } }, ...fields });
const tick = () => new Promise<void>(r => setImmediate(r));

function mount(item: Install, task?: sourceTasks.SourceTaskSnapshot) {
  const values: unknown[] = [], controls: Array<{ name: string; props: any }> = [];
  const installs: unknown[][] = [], sourceWrites: unknown[][] = [], scriptWrites: unknown[][] = [], projections: string[][] = [], copies: string[] = [], opened: string[] = [], methods: string[] = [], removals: unknown[][] = [], sourceUpdates: unknown[][] = [];
  let hook = 0, pending = Promise.resolve();
  const state: any = { report: { installs: [item], sources: [], diagnostics: [] }, transactions: [], busy: null, sourceTasks: task ? { [task.task_id]: task } : {}, error: null, note: null, errorInstance: null, noteInstance: null };
  const native: Record<string, any> = {
    SidebarNavigation: (p: any) => { controls.push({ name: "SidebarNavigation", props: p }); return p.pages.find((pg: any) => pg.route === p.page)?.content; },
    showModal: () => ({ Close() {} }), useParams: () => ({ instance: "sources", panel: state.settingsPanel }), Navigation: {},
  };
  for (const name of ["Button", "ButtonItem", "DialogButton", "Field", "Focusable", "PanelSection", "PanelSectionRow", "DropdownItem", "TextField", "ToggleField"]) {
    native[name] = (props: any) => {
      controls.push({ name, props });
      if (name === "Button" || name === "ButtonItem" || name === "DialogButton") return React.createElement("button", { disabled: props.disabled }, props.children);
      if (name === "TextField") return React.createElement("input", { "aria-label": props.label, value: props.value, readOnly: true });
      return React.createElement("div", { "data-control": name, "data-label": props.label }, props.label, props.children);
    };
  }
  const mockSession = {
    getSnapshot: () => state, subscribe() {}, setFeedback(v: any) { Object.assign(state, v); }, update(v: any) { Object.assign(state, v); },
    async projectRows(ids: string[]) { projections.push(ids); }, commitSources(s: unknown[]) { state.report.sources = s; },
    commitScriptSource(s: unknown[], rev: number) { state.report.sources = s; state.report.settings_revision = rev; },
    async refreshSources() { if (state.rejectRefresh) throw Error("列表读取失败"); state.report.sources = state.savedSources ?? state.report.sources; },
    async refreshSourceSettings() { if (!state.rejectRefresh) state.report.sources = state.savedSources ?? state.report.sources; },
    async updateSource(id: string, force = false) { sourceUpdates.push([id, force]); return `update-${id}`; },
    invalidateDiscovery() { state.report.installs.forEach((r: any) => { r.discovery = { status: "pending", candidates: [] }; }); },
    work(_l: string, action: () => Promise<any>, ok: (v: any) => void) { return pending = (async () => { try { await ok(await action()); } catch (e) { state.error = String(e); } })(); },
  };
  const modules: Record<string, any> = {
    "./script-source-error": { scriptSourceError }, "@decky/ui": native, "@patchhub/ui": ui, "react-icons/fa": { FaGamepad: () => null },
    "@decky/api": { callable: (method: string) => async (...args: unknown[]) => {
      methods.push(method);
      if (method === "get_remote_status") return state.remoteStatus;
      if (method === "get_settings") return { locale: state.locale ?? "auto" };
      if (method === "set_locale") {
        if (state.rejectLocale) throw Error("locale write failed");
        return { locale: state.locale = args[0] };
      }
      if (method === "list_sources") { if (state.rejectRefresh) throw Error("列表读取失败"); return state.savedSources ?? []; }
      if (method === "get_script_source_prompt") return { prompt: "https://raw.githubusercontent.com/Mabinogi-Cichol/patchhub/main/docs/custom-subscription-sources.md" };
      if (method === "get_script_source") { if (state.rejectRead) throw Error("读取被拒绝"); return state.script; }
      if (method === "import_script_source") {
        scriptWrites.push(args); if (state.rejectScript) throw Error("script_source_syntax_error: 保留诊断");
        const [code, sourceId, apiVersion] = args as [string, string | null, number];
        const id = sourceId ?? "example-com";
        const rule = { id, adapter: "lua", enabled: true, role: state.scriptRole ?? "publisher", official_title_match: false, priority: 100, pages: ["https://example.com/"], page_hosts: ["example.com"], download_hosts: ["dl.example.com"] };
        state.script = { source_id: id, name: "脚本来源", rule, api_version: apiVersion, code, sha256: "a".repeat(64) };
        state.savedSources = [{ ...rule, name: "脚本来源", origin: "added", status: "not_refreshed", entry_count: 0, revision: 0, complete: false, interval_hours: 0, next_due_at: null, cached_at: null, checked_at: null, script: { api_version: apiVersion, sha256: state.script.sha256 } }];
        return { rule, name: "脚本来源", settings_revision: 3 };
      }
      if (method === "remove_source") { removals.push(args); return state.savedSources = (state.report.sources ?? []).filter((s: any) => s.id !== args[0]); }
      if (method === "set_source_name") {
        sourceWrites.push(args); if (state.rejectName) throw Error("保存被拒绝");
        return state.savedSources = state.report.sources.map((s: any) => s.id === args[0] ? { ...s, name: (args[1] as string).trim() } : s);
      }
    }, definePlugin: () => {}, routerHook: {}, toaster: { toast() {} } },
    "react": { ...React, useState(init: unknown) { const i = hook++; if (!(i in values)) values[i] = init; return [values[i], (n: unknown) => { values[i] = typeof n === "function" ? n(values[i]) : n; }]; }, useRef: (current: unknown) => ({ current }), useEffect() {}, useLayoutEffect() {}, useSyncExternalStore: (_s: unknown, snap: () => unknown) => snap() },
    "./session": { createManagerSession: () => mockSession, feedbackFor, needsRecovery }, "./actions": actions, "./discovery": discovery, "./source-tasks": sourceTasks, "./route": route,
    "./steam": { gamePresentation: (_a: number, name: string) => ({ name }), transactionGameName: () => "游戏", matchesGameQuery: () => true },
    "./game-artwork": { GameArtwork: (props: any) => { controls.push({ name: "GameArtwork", props }); return null; } },
    "./tasks": { tasks: { isBusy: () => false, startInstall: async (...a: unknown[]) => { installs.push(a); } } },
    "./preferences": { getListPreferences: () => ({ filter: "all", query: "" }) }, "./app-update": { AppUpdatePanel: () => null }, "./cache": {}, "./task-progress-view": {},
    "./script-source-editor": { ScriptSourceEditor: (props: any) => { controls.push({ name: "ScriptSourceEditor", props }); return null; } },
  };
  const load = sourceLoader({ ...modules, "../../../docs/images/branding/logo.png": "logo" }, {
    crypto: { randomUUID: () => "request-1" }, URL, console,
    navigator: { language: "ja-JP", clipboard: { writeText: async (t: string) => { copies.push(t); } } },
    SteamClient: { System: { OpenInSystemBrowser: (u: string) => { opened.push(u); } } },
  }, { index: "\nexport { Manager };" });
  const { Manager } = load("index"), { GameManager } = load("game_manager"), { QuickAccess } = load("quick_access"), { GlobalSources } = load("global_settings");
  const run = (el: React.ReactElement) => { hook = 0; controls.length = 0; return renderToStaticMarkup(el); };
  return {
    render: (panel?: string) => run(React.createElement(GameManager, { item, seg: "game", panel })),
    renderList: () => run(React.createElement(QuickAccess)), renderSources: () => run(React.createElement(GlobalSources)),
    renderSettings: () => run(React.createElement(Manager)), controls, initLocale: load("i18n").initLocale,
    button: (label: string) => controls.find(c => ["ButtonItem", "Button"].includes(c.name) && React.Children.toArray(c.props.children).join("") === label)!.props,
    installs, state, sourceWrites, scriptWrites, projections, copies, opened, methods, removals, sourceUpdates, settle: () => pending,
  };
}

test("language preference is loaded, persisted and reflected across settings and the game list", async () => {
  const page = mount(game());
  const changes: string[][] = [];
  const stop = ui.subscribeLocale(() => changes.push([ui.getLocalePreference(), ui.getLocale()]));
  try {
    page.state.settingsPanel = "about";
    await page.initLocale();
    const language = () => page.controls.find(c => c.name === "DropdownItem")!.props;
    assert.match(page.renderSettings(), /システム|言語/);
    assert.equal(language().selectedOption, "auto");
    assert.deepEqual(Array.from(language().rgOptions, (o: any) => o.data), ["auto", "zh-CN", "zh-TW", "en", "ja"]);
    const change = async (data: string) => { language().onChange({ data }); await tick(); page.renderSettings(); };
    await change("en");
    assert.equal(language().label, "Language");
    assert.equal(language().selectedOption, "en");
    assert.equal(page.state.locale, "en");
    assert.match(page.renderList(), /Search by game name or AppID/);
    const filter = page.controls.find(c => c.props.label === "Filter")!.props;
    assert.equal(filter.rgOptions[0].label, "All");

    page.renderSettings();
    await change("zh-TW");
    assert.equal(language().label, "語言");
    page.state.rejectLocale = true;
    await change("zh-CN");
    assert.equal(language().selectedOption, "zh-TW");
    assert.match(page.renderSettings(), /locale write failed/);
    delete page.state.rejectLocale;
    await change("auto");
    assert.equal(language().selectedOption, "auto");
    assert.equal(ui.getLocale(), "ja");
    assert.deepEqual(changes, [["auto", "ja"], ["en", "en"], ["zh-TW", "zh-TW"], ["auto", "ja"]]);
  } finally {
    stop();
    ui.setLocale("zh-CN");
  }
});

test("artwork, native sidebar pages, default layout, query animation and Remote", async () => {
  const page = mount(game());
  const html = page.render();
  assert.equal(page.controls.find(c => c.name === "GameArtwork")?.props.appid, 1);
  assert.match(html, /AppID.*1.*Build.*123/); assert.match(html, /暂无补丁结果/);
  assert.doesNotMatch(html, /query-secret|查询失败|覆盖不完整/);
  page.button("安装路径与游戏库 ▾").onClick();
  assert.match(page.render(), /\/library\/game.*复制安装路径/);
  for (const p of ["records", "sources"]) { page.render(p); assert.equal(page.controls.some(c => c.name === "GameArtwork"), false); }
  const gNav = (page.render(), page.controls.find(c => c.name === "SidebarNavigation")!.props);
  assert.deepEqual(Array.from(gNav.pages.filter((p: any) => typeof p === "object"), (p: any) => [p.title, p.hideTitle]), [["补丁管理", true], ["操作记录", true], ["游戏订阅", true]]);
  page.renderSettings();
  const sNav = page.controls.find(c => c.name === "SidebarNavigation")!.props;
  assert.deepEqual(Array.from(sNav.pages.filter((p: any) => typeof p === "object"), (p: any) => [p.title, p.hideTitle]), [["全局来源", true], ["缓存管理", true], ["Remote", true], ["关于", true]]);

  page.state.settingsPanel = "remote";
  page.state.remoteStatus = { enabled: true, addresses: ["192.168.1.10"], url: "http://192.168.1.10:45678", access_key: "012345" };
  assert.doesNotMatch(page.renderSettings(), /打开网页|复制密钥/);
  await page.button("刷新状态与网络地址").onClick(); page.renderSettings();
  page.button("打开网页").onClick(); await page.button("复制密钥").onClick();
  assert.deepEqual([page.opened, page.copies], [[page.state.remoteStatus.url], ["012345"]]);

  const qTask: sourceTasks.SourceTaskSnapshot = { task_id: "q", kind: "rematch_game", key: "game", instances: ["game"], appid: 1, state: "running", progress: null, match_updates: [], result: null, error: null };
  const p2 = mount(game(), qTask);
  assert.match(p2.render(), /class="patch-query-spinner"/);
  p2.state.sourceTasks = { q: { ...qTask, state: "failed", error: "source_refresh_failed", error_detail: "query-secret" } };
  assert.doesNotMatch(p2.render(), /class="patch-query-spinner"/);
  assert.doesNotMatch(p2.renderSources(), /来源任务|query-secret/);
  p2.state.report.diagnostics = [{ code: "source_refresh_failed", message: "query-secret" }, { code: "game_write_failed", path: "/game" }];
  const listHtml = p2.renderList();
  assert.doesNotMatch(listHtml, /query-secret/); assert.match(listHtml, /写入游戏文件失败/);
});

test("sources page: script import/edit/read-only/delete/rename and game subscription names", async () => {
  const page = mount(game()); page.renderSources();
  page.button("导入脚本来源").onClick(); page.renderSources();
  const editor = () => page.controls.find(c => c.name === "ScriptSourceEditor")!.props;
  assert.match(await editor().onLoadPrompt(), /docs\/custom-subscription-sources\.md/);
  await editor().onSave("return {}", null, 1); editor().onClose();
  page.state.expandedSources = { "example-com": true };
  assert.match(page.renderSources(), /访问域名.*example\.com/);
  assert.deepEqual(page.sourceUpdates, [["example-com", true]]);
  page.button("编辑脚本").onClick(); await tick(); page.renderSources();
  page.state.rejectScript = true;
  await assert.rejects(editor().onSave("return {", "example-com", 1), /script_source_syntax_error/);
  page.state.rejectScript = false; page.state.rejectRefresh = true;
  await editor().onSave("return { saved = true }", "example-com", 1);
  assert.match(feedbackFor(page.state).error!, /脚本已保存，但刷新来源或游戏状态失败/);
  editor().onClose(); page.renderSources();

  const pFb = mount(game()); pFb.state.scriptRole = "fallback_indexer"; pFb.renderSources();
  pFb.button("导入脚本来源").onClick(); pFb.renderSources();
  await pFb.controls.find(c => c.name === "ScriptSourceEditor")!.props.onSave("return {}", null, 1);
  assert.deepEqual(pFb.sourceUpdates, []);

  const pDel = mount(game()); const script = { api_version: 1, sha256: "a".repeat(64) };
  pDel.state.report.sources = [
    { id: "patchmoe", name: "Shiravune", enabled: true, role: "publisher", official_title_match: true, origin: "builtin", pages: [], page_hosts: [], download_hosts: [], interval_hours: 0, entry_count: 0, revision: 0, script },
    { id: "mine", name: "我的脚本", enabled: true, role: "publisher", official_title_match: false, origin: "added", pages: [], page_hosts: [], download_hosts: [], interval_hours: 0, entry_count: 0, revision: 0, script },
  ];
  pDel.state.script = { source_id: "patchmoe", name: "Shiravune", rule: { id: "patchmoe", adapter: "lua", pages: [], page_hosts: [], download_hosts: [] }, api_version: 1, code: "return {}", sha256: script.sha256 };
  pDel.state.expandedSources = { patchmoe: true };
  assert.match(pDel.renderSources(), /内置来源随版本更新/);
  pDel.button("查看脚本").onClick(); await tick(); pDel.renderSources();
  assert.equal(pDel.controls.find(c => c.name === "ScriptSourceEditor")!.props.readOnly, true);
  pDel.controls.find(c => c.name === "ScriptSourceEditor")!.props.onClose();
  pDel.state.expandedSources = { mine: true }; pDel.renderSources();
  pDel.button("删除来源").onClick(); pDel.renderSources();
  pDel.button("确认删除").onClick(); await pDel.settle();
  assert.deepEqual(Array.from(pDel.removals[0]), ["mine"]);

  const pRen = mount(game());
  pRen.state.report.sources = [{ id: "patchmoe", name: "Shiravune", enabled: true, role: "publisher", pages: [], interval_hours: 0, entry_count: 0, revision: 0 }];
  pRen.state.expandedSources = { patchmoe: true }; pRen.renderSources();
  const input = () => pRen.controls.find(c => c.name === "TextField" && c.props.label === "来源名称")!.props;
  input().onChange({ target: { value: "  我的发行商  " } }); pRen.renderSources();
  pRen.button("保存名称").onClick(); await pRen.settle();
  assert.deepEqual(Array.from(pRen.sourceWrites[0]), ["patchmoe", "  我的发行商  "]);
  pRen.state.rejectName = true; input().onChange({ target: { value: "保留草稿" } }); pRen.renderSources();
  pRen.button("保存名称").onClick(); await pRen.settle();
  assert.equal(input().value, "保留草稿");

  const subItem = game();
  subItem.sources = [{ id: "patchmoe", name: "Old", enabled: true, subscribed: true, matched: false, role: "publisher", pages: [] }] as Install["sources"];
  const pSub = mount(subItem); pSub.state.report.sources = [{ id: "patchmoe", name: "新名" }];
  pSub.render("sources");
  assert.ok(pSub.controls.some(c => c.name === "PanelSection" && c.props.title === "新名"));
});

test("patch selectors, manual URL, details fold, EXE preview guard and unavailable download", async () => {
  const item1 = game();
  item1.patches = [patch({ actions: { automatic: unavail, overwrite: avail, reinstall: unavail, primary: { input: "unavailable", operation: "overwrite", label: "install" } } })];
  const p1 = mount(item1);
  assert.match(p1.render(), /未找到下载链接/); assert.equal(p1.button("安装补丁").disabled, true);

  const item2 = game(); item2.discovery!.candidates = [candidate, { ...candidate, candidate_id: "candidate-2", patch_title: "另一个补丁" }];
  const p2 = mount(item2);
  assert.doesNotMatch(p2.render(), /打开补丁来源页/);
  p2.controls.find(c => c.name === "DialogButton")!.props.onClick();
  assert.match(p2.render(), /打开补丁来源页/);
  p2.button("手动输入下载链接 ▾").onClick(); p2.render();
  p2.controls.find(c => c.name === "TextField")!.props.onChange({ target: { value: "https://downloads.example.test/download?id=1" } });
  p2.render(); await p2.button("下载安装补丁").onClick();
  assert.deepEqual(Array.from(p2.installs[0].slice(0, 4)), ["game", null, "overwrite", "request-1"]);

  const item3 = game();
  item3.discovery!.candidates = [{ ...candidate, version_raw: "3", requires_dlc: [42] }];
  item3.patches = [
    patch({ release_id: "first", candidate_id: "candidate-1", selection_id: "exe-selection-one-1", support_level: "publisher_exe", download_url: "https://a.example.test/p.exe" }),
    patch({ release_id: "first", candidate_id: "candidate-1", selection_id: "zip-selection-two-1", support_level: "publisher_zip", download_url: "https://b.example.test/p.zip" }),
    patch({ release_id: "first", candidate_id: "candidate-1", selection_id: "7z-selection-three-1", support_level: "publisher_7z", download_url: "https://c.example.test/p.7z" }),
    patch({ release_id: "signed" }),
  ];
  const p3 = mount(item3);
  const collapsed = p3.render();
  assert.doesNotMatch(collapsed, /查看文件变更|a\.example\.test/);
  p3.controls.find(c => c.name === "DialogButton" && c.props["aria-controls"])!.props.onClick();
  assert.match(p3.render(), /需要 DLC 42.*a\.example\.test\/p\.exe/);
  const mirrors = p3.controls.find(c => c.name === "DropdownItem" && c.props.label === "选择下载项")!.props;
  mirrors.onChange({ data: "zip-selection-two-1" }); p3.render();
  p3.button("查看文件变更（只读）").onClick(); await p3.settle();
  assert.equal(p3.methods.filter(m => m === "preview").length, 1);
  mirrors.onChange({ data: "7z-selection-three-1" });
  assert.match(p3.render(), /7Z · 默认解压至游戏根目录/);
  p3.button("查看文件变更（只读）").onClick(); await p3.settle();
  assert.equal(p3.methods.filter(m => m === "preview").length, 2);
});
