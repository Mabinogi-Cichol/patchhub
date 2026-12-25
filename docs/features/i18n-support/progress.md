# 多语言（i18n）支持施工记录

> 状态：**已实现**（`feature/i18n-support`，阶段 1～6 全部完成并分阶段提交；Windows / Steam Deck 实机界面待实机终验）

## 进展日志

### 2026-12-25
- 完成四端文案与多语言现状只读调研：
  - `crates/core` / `crates/cli`：协议层 95%+ 已采用稳定 `code`，仅 `crates/core/src/app_update.rs`（7 处）与 `crates/cli/src/remote.rs`（4 处，其余为测试夹具）残留硬编码中文；`crates/core/src/steam_metadata.rs` 已具备读取 Steam 界面语言的能力。
  - `packages/ui/src/index.ts`：集中维护 200+ 条状态码/错误码中文映射，并与 `scripts/test-flutter-presentation.mjs` 联动。
  - `apps/windows-flutter`：已引入 `flutter_localizations`，但 `lib/app.dart` 硬编码 `zh-CN`；27 个文件含硬编码中文，且 `library_presentation.dart` 与 `packages/ui` 存在平行状态码表。
  - `apps/decky`：前端 15 个文件含硬编码中文并复用 `@patchhub/ui`；后端 `backend/plugin_settings.py` 使用原子化 `settings.json`（`schema_version: 4`）。
  - `apps/remote-web`：Vue 3 + Naive UI（`NConfigProvider` 原生支持 `locale`/`dateLocale`），8 个源文件含硬编码中文。
- 确认三项关键决策：
  1. 首批支持 4 种语言：简体中文（`zh-CN`）、繁体中文（`zh-TW`）、英文（`en`）、日文（`ja`）。
  2. 游戏本地化名称保持跟随 Steam 客户端语言，不随 PatchHub 界面语言联动切换。
  3. 先切分支并落盘设计文档，待确认后再进入正式施工。
- 从 `main` 创建并切换到 `feature/i18n-support` 分支。
- 编写设计文档 [design.md](design.md)，并更新功能总索引 [docs/features/README.md](../README.md)。
- **阶段 1 完成**（提交 `5f88e9f`，Codex `gpt-6.2-sol`，`thread_id`: `01a2ac1c-898e-7ef3-b22c-7e67fe047884`）：
  - 新建 `packages/i18n/locales/{zh-CN,zh-TW,en,ja}.json`（各 302 条文案，完整填充 `codes`/`common`/`core` 命名空间，`windows`/`decky`/`web` 预留空对象）。
  - 新建 `scripts/i18n.mjs`（`--check` 校验键集、空串、占位符与生成文件零漂移；`--generate` 确定性生成 `apps/windows-flutter/lib/i18n/generated_strings.dart`）。
  - 新建 `packages/ui/src/i18n.ts` 并改造 `packages/ui/src/index.ts` 将共享展示文案迁移至 `t(...)`（默认 `zh-CN`，保持签名向后兼容）。
  - 更新 `package.json` 将词典校验接入 `npm run test:contracts`，并更新 `scripts/test-ui-contract.mjs`、`scripts/test-flutter-presentation.mjs` 及 `apps/{decky,remote-web}/tsconfig.json`。
  - 质检与补装 `apps/remote-web` 既有锁定依赖（`npm ci -w apps/remote-web`）后，全量验收通过。
- **阶段 2 完成**（提交 `e1fe4d0`，Codex `gpt-6.2-sol`，`thread_id`: `01a2ac3f-e084-7020-9184-d976d376b053`）：
  - 新建 `crates/core/src/i18n.rs`：编译期 `include_str!` 内嵌并缓存四语言 `codes`/`core` 词典，实现 `Locale` 规范化（含 Steam 语言映射）、`resolve_locale` 优先级与 `t` 插值回退，并附单元测试。
  - 更新 `crates/core/src/lib.rs` 导出 `pub mod i18n`。
  - 迁移 `crates/core/src/app_update.rs`（7 处）与 `crates/cli/src/remote.rs`（5 处）生产代码中的硬编码中文错误文案为 `i18n::t`，保留既有错误码、HTTP 状态码与 JSON 字段。
  - 本地拉齐 `.tools/cargo` 锁定依赖（`cargo fetch --locked`）后，离线完成 Clippy 与工作区全量测试。
- **阶段 3 完成**（提交 `0f236be`，Codex `gpt-6.2-sol`，`thread_id`: `01a2ac4c-ca6c-70f3-b60c-d10f0f80d8bd`）：
  - 新建 `apps/remote-web/src/i18n.ts`，复用 `@patchhub/ui` i18n，实现 Vue 响应式 `useI18n()`、Naive UI 四语言 `locale`/`dateLocale` 映射、`localStorage` 持久化与可选宿主语言优先级。
  - 在 `packages/i18n/locales/{zh-CN,zh-TW,en,ja}.json` 新增 225 条 `web` 命名空间文案，并同步生成 `generated_strings.dart`。
  - 全量替换 `apps/remote-web/src/` 下 8 个文件（`App.vue`、`remote-api.ts`、`InstallView.vue`、`PatchPanel.vue`、`useInstallation.ts`、`ScriptEditor.vue`、`SourcesView.vue`、`useSources.ts`）的硬编码中文，在登录页与主导航提供语言切换控件。
  - 扩展 `apps/remote-web/test/browser.test.mjs` 覆盖四语切换、宿主语言、跟随系统与刷新持久化。
- **阶段 4 完成**（提交 `45e86db`，Codex `gpt-6.2-sol`，`thread_id`: `01a2ac58-abd9-7c71-a33c-b7adce13f076`）：
  - 后端 `apps/decky/backend/plugin_settings.py` 增加 `locale` 字段原子持久化与旧版 `settings.json` 自动补全 `"auto"`，`apps/decky/main.py` 暴露 `set_locale` RPC，`test_settings.py` 补充单测。
  - 新建 `apps/decky/src/i18n.ts`（`useSyncExternalStore` 订阅共享 i18n，`auto` 按浏览器语言解析），在全局设置 → 关于页新增语言下拉选择器。
  - 在 `packages/i18n/locales/{zh-CN,zh-TW,en,ja}.json` 新增 343 条 `decky` 命名空间文案并同步生成 `generated_strings.dart`。
  - 全量替换 `apps/decky/src/` 下 15 个文件中的硬编码中文，更新 `apps/decky/tests/` 覆盖语言读取、切换、失败保留与反馈联动。
- **阶段 5 完成**（提交 `2bb59ec`，Codex `gpt-6.2-sol`，`thread_id`: `01a2ac67-1e50-70d1-be3b-b6827d1067ae`）：
  - 新建 `apps/windows-flutter/lib/i18n/app_i18n.dart`（四语言规范化、`auto` 解析、`%APPDATA%/PatchHub/preferences.json` 原子持久化与词典查表）。
  - 改造 `lib/app.dart`、`lib/main.dart`（动态 `locale`、`supportedLocales` 扩展至四语言、繁中/日文字体回退）并在 `lib/pages/settings_page.dart`（设置 → 关于）新增语言选择器。
  - 在 `packages/i18n/locales/{zh-CN,zh-TW,en,ja}.json` 补齐 `windows` 命名空间，同步生成 `apps/windows-flutter/lib/i18n/generated_strings.dart`。
  - 全量替换 `apps/windows-flutter/lib/` 下 27 个文件中的硬编码中文，`library_presentation.dart` 39 个状态码切至共享 `codes.*`（7 个缺键放 `windows.status`）。
  - 新建 `apps/windows-flutter/test/i18n_test.dart`（7 项，含 `en`/`ja` 在 `850 × 560` 窗口下无溢出校验）并更新 18 个受影响测试。
- **阶段 6 收尾完成**：完成跨端契约复核、工作区清洁核对与文档索引更新。

---

## 后续施工待办

- [x] **阶段 1（共享词典与 `@patchhub/ui`）**：建立 `packages/i18n/locales/{zh-CN,zh-TW,en,ja}.json` 与 `scripts/i18n.mjs`（`--check` / `--generate`），接入 `npm run test:contracts`；改造 `packages/ui` i18n 运行时与映射函数；更新 `test-flutter-presentation.mjs`。
- [x] **阶段 2（Core / CLI）**：实现 `crates/core/src/i18n.rs` 与 Steam 语言映射；清理 `app_update.rs` 与 `cli/src/remote.rs` 硬编码中文。
- [x] **阶段 3（Web 端）**：`apps/remote-web` 接入共享 i18n 与 Naive UI 语言包；支持宿主默认 `locale` 与 `localStorage` 持久化；新增语言切换控件；替换 8 个文件文案。
- [x] **阶段 4（Decky 端）**：`plugin_settings.py` 增加 `locale` 读写与 RPC；前端响应式接入与全局设置页选择器；替换 15 个文件文案。
- [x] **阶段 5（Windows 端）**：`apps/windows-flutter` 接入生成 Dart 词典与 `PatchHubApp` 动态 `locale` + 持久化；设置页新增语言选择器；替换 27 个文件文案并消除状态码漂移。
- [x] **阶段 6（验收与文档收尾）**：完成跨端契约复核、长文案布局防溢出检查、更新本文档与功能索引。

---

## 验证记录

- **阶段 1 验证**：
  - `node scripts/i18n.mjs --check`：通过（4 locales, 302 strings）。
  - `npm run test:contracts`：通过（含 UI 契约、Flutter 展示夹具一致性与 Remote Web `vue-tsc`）。
  - `npm test -w apps/decky`：通过；`npm run typecheck -w apps/decky` 与 `npm run typecheck -w apps/remote-web` 均通过。
  - `dart analyze apps/windows-flutter/lib/i18n/generated_strings.dart`：通过。
  - `git diff --check`：通过。
- **阶段 2 验证**：
  - `node scripts/i18n.mjs --check`：通过（4 locales, 302 strings）。
  - `pwsh -NoProfile -File scripts/cargo.ps1 fmt --all -- --check`：通过。
  - `pwsh -NoProfile -File scripts/cargo.ps1 clippy --offline --workspace --all-targets -- -D warnings`：通过。
  - `pwsh -NoProfile -File scripts/cargo.ps1 test --offline --workspace`：通过。
- **阶段 3 验证**：
  - `node scripts/i18n.mjs --generate` 与 `node scripts/i18n.mjs --check`：通过。
  - `npm run typecheck -w apps/remote-web`：通过。
  - `npm test -w apps/remote-web`（`PATCHHUB_CHROMIUM` 指定本机 Edge）：通过（生产构建成功，浏览器测试 1 项通过）。
- **阶段 4 验证**：
  - `node scripts/i18n.mjs --check`、`npm run typecheck -w apps/decky`、`npm test -w apps/decky`（30 项）、`npm run build -w apps/decky`：全部通过。
  - Windows `python -m unittest discover -s apps/decky/backend -p test_settings.py`（2 项）与 `scripts/test_package_artifacts.py`（2 项）：全部通过。
  - 注：当前 WSL 环境无 `.tools/remote-test-linux`、无 `pytest`、默认 Python 3.10 缺 `tomllib` 且默认以 root 运行触发 `state_owner_mismatch`；Steam Deck 真机待实机终验。
- **阶段 5 验证**：
  - `node scripts/i18n.mjs --check`、`npm run test:contracts`：全部通过。
  - `flutter analyze --no-pub`：通过（零问题）。
  - `flutter test --no-pub test/i18n_test.dart`：7 项通过。
  - `flutter test --no-pub`：Codex 沙盒内 235 通过 / 3 跳过 / 2 失败；非沙盒补跑 `test/remote_native_test.dart` 与 `test/script_source_native_test.dart` 全部通过（2 passed, 0 failed），合计 **237 通过 / 3 跳过 / 0 失败**。
  - Windows 原生窗口与 Steam Deck 真机界面视觉：**待实机终验**。
