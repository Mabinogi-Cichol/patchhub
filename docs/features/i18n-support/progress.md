# 多语言（i18n）支持施工记录

> 状态：**进行中**（`feature/i18n-support`，阶段 1 已完成并提交，正在推进阶段 2）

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

---

## 后续施工待办

- [x] **阶段 1（共享词典与 `@patchhub/ui`）**：建立 `packages/i18n/locales/{zh-CN,zh-TW,en,ja}.json` 与 `scripts/i18n.mjs`（`--check` / `--generate`），接入 `npm run test:contracts`；改造 `packages/ui` i18n 运行时与映射函数；更新 `test-flutter-presentation.mjs`。
- [ ] **阶段 2（Core / CLI）**：实现 `crates/core/src/i18n.rs` 与 Steam 语言映射；清理 `app_update.rs` 与 `cli/src/remote.rs` 硬编码中文。
- [ ] **阶段 3（Web 端）**：`apps/remote-web` 接入共享 i18n 与 Naive UI 语言包；支持宿主默认 `locale` 与 `localStorage` 持久化；新增语言切换控件；替换 8 个文件文案。
- [ ] **阶段 4（Decky 端）**：`plugin_settings.py` 增加 `locale` 读写与 RPC；前端响应式接入与全局设置页选择器；替换 15 个文件文案。
- [ ] **阶段 5（Windows 端）**：`apps/windows-flutter` 接入生成 Dart 词典与 `PatchHubApp` 动态 `locale` + 持久化；设置页新增语言选择器；替换 27 个文件文案并消除状态码漂移。
- [ ] **阶段 6（验收与文档收尾）**：完成跨端契约复核、长文案布局防溢出检查、更新本文档与功能索引。

---

## 验证记录

- **阶段 1 验证**：
  - `node scripts/i18n.mjs --check`：通过（4 locales, 302 strings）。
  - `npm run test:contracts`：通过（含 UI 契约、Flutter 展示夹具一致性与 Remote Web `vue-tsc`）。
  - `npm test -w apps/decky`：通过；`npm run typecheck -w apps/decky` 与 `npm run typecheck -w apps/remote-web` 均通过。
  - `dart analyze apps/windows-flutter/lib/i18n/generated_strings.dart`：通过。
  - `git diff --check`：通过。
