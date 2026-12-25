# 多语言（i18n）支持设计方案

> 状态：设计待确认（`feature/i18n-support`）

## 1. 背景与现状

当前 PatchHub 的四个端（Core/CLI、Windows Flutter、Decky 插件、Remote Web 网页端）界面文案均为硬编码简体中文，尚无统一的多语言（i18n）机制。经全仓库盘点，现状如下：

| 模块 | 现状 |
| --- | --- |
| `crates/core` / `crates/cli` | 协议层 95%+ 的状态、错误与阻断原因已使用机器可读 `code`（`DomainError`、`ActionBlocker`、`InstallStage` 等）；仅 `crates/core/src/app_update.rs`（7 处）与 `crates/cli/src/remote.rs`（4 处，其余为测试夹具）残留硬编码中文错误文案。`crates/core/src/steam_metadata.rs` 已具备读取 Steam 界面语言的能力，可直接复用于默认语言检测。 |
| `packages/ui/src/index.ts` | 集中维护了 200+ 条状态码/错误码中文映射（`reason`、`workflowState`、`progressStageLabel`、`sourcePhaseLabel`、`installSummary`、`installationResult`、`SOURCE_INTERVAL_PRESETS` 等）。`scripts/test-flutter-presentation.mjs` 负责校验 TS 与 Flutter 的展示行为一致性。 |
| `apps/windows-flutter` | 已引入 `flutter_localizations`，但 `lib/app.dart` 硬编码 `locale: const Locale('zh', 'CN')`；27 个文件含硬编码中文，其中 `lib/presentation/library_presentation.dart` 与 `packages/ui` 平行维护了同一套状态码文案。 |
| `apps/decky` | 前端 15 个文件含硬编码中文并复用 `@patchhub/ui`；后端 `backend/plugin_settings.py` 已有原子化 `settings.json`（`schema_version: 4`），适合扩展语言偏好字段。 |
| `apps/remote-web` | 基于 Vue 3 + Naive UI（`NConfigProvider` 原生支持 `locale`/`dateLocale`），8 个源文件含硬编码中文。 |

---

## 2. 目标与非目标

### 2.1 目标
1. **首批支持 4 种界面语言**：简体中文（`zh-CN`）、繁体中文（`zh-TW`）、英文（`en`）、日文（`ja`），并支持 `auto`（跟随系统 / Steam 语言）。
2. **单一语言包真源（`packages/i18n`）**：覆盖 Core / Windows / Decky / Web 四端，通过自动化校验与代码生成门禁防止键缺失、占位符不一致与跨端漂移。
3. **运行时即时切换与偏好持久化**：Windows、Decky、Web 均支持在运行中切换语言并即时生效、重启后保留偏好。
4. **轻量无重型依赖**：不引入重型第三方 i18n 运行时依赖，不破坏 Core 单二进制分发与现有协议向后兼容。

### 2.2 非目标
- **游戏本地化名称保持现有行为**：`crates/core/src/steam_metadata.rs` 解析的游戏本地化名称继续**始终跟随 Steam 客户端语言**，不随 PatchHub 界面语言联动切换。
- **不自动机翻外部内容**：不对第三方订阅源网站原文、上游发布页正文或用户自定义 Lua 脚本名称做自动翻译。
- **不引入 ICU 复数/性别语法引擎**：仅保留简洁的 `{param}` 命名插值；确需区分单复数时使用独立键处理。

---

## 3. 总体架构与核心原则

1. **协议与错误码为唯一逻辑权威**：
   - Core 与协议层继续以稳定 `code`（及可选结构化参数）对外通信，禁止前端通过解析翻译文案做分支判断。
   - 清理 `crates/core/src/app_update.rs` 与 `crates/cli/src/remote.rs` 的硬编码中文错误文案，迁移为结构化 `code` + 可选参数。
2. **单一词典真源（`packages/i18n/`）**：
   - 目录结构：
     ```text
     packages/i18n/
       locales/
         zh-CN.json
         zh-TW.json
         en.json
         ja.json
     ```
   - 命名空间组织：
     - `codes`：跨端共享的状态码、错误码、阻断原因、安装阶段、来源更新阶段与周期标签。
     - `common`：通用操作词（确认、取消、重试、加载中、关闭等）。
     - `core`：Core/CLI 直接输出的本地化提示与错误文案。
     - `windows`：Windows Flutter 客户端专属文案。
     - `decky`：Decky 插件界面专属文案。
     - `web`：Remote Web 网页端专属文案。
3. **校验与生成脚本（`scripts/i18n.mjs`）**：
   - 接入根目录 `npm run test:contracts`，提供两个子命令：
     - `--check`：校验 `zh-CN`、`zh-TW`、`en`、`ja` 四份词典键集完全一致、无空字符串、`{var}` 占位符集合一致，且生成的 Dart 词典文件无漂移。
     - `--generate`：为 Flutter 生成强类型 Dart 词典文件（`apps/windows-flutter/lib/i18n/generated_strings.dart`），避免同时手写 JSON 与 ARB 两套词典导致漂移。

---

## 4. 语言代码、检测优先级与回退链

### 4.1 支持值与规范化规则
- 支持的偏好值：`auto`、`zh-CN`、`zh-TW`、`en`、`ja`。
- 规范化映射（大小写不敏感，下划线统一转连字符）：
  - `zh-Hans` / `zh-CN` / `zh-SG` / `schinese` -> `zh-CN`
  - `zh-Hant` / `zh-TW` / `zh-HK` / `zh-MO` / `tchinese` -> `zh-TW`
  - `en` / `en-*` / `english` -> `en`
  - `ja` / `ja-*` / `japanese` -> `ja`
  - 其余未知值在规范化时回退为 `en`。

### 4.2 查找回退链
任意键查找严格遵循：

```text
target -> en -> zh-CN -> key
```

### 4.3 各端 `auto` 解析优先级
- **Core / CLI**：`PATCHHUB_LOCALE` / 请求显式参数 -> Steam 语言（复用 `steam_metadata.rs`）-> 系统 locale -> `en`。
- **Windows**：`WidgetsBinding.instance.platformDispatcher.locale` -> `en`。
- **Decky**：后端返回的 Steam 语言 -> `navigator.language` -> `en`。
- **Web**：宿主透出的当前 `locale` -> `navigator.language` -> `en`（用户手动在网页端切换后优先读取 `localStorage`）。

---

## 5. 四端详细设计

### 5.1 共享词典与 `@patchhub/ui`
- 在 `packages/ui` 提供轻量 i18n 运行时模块：
  - `setLocale(locale)`：设置当前生效语言（支持 `auto` 与 4 个 BCP-47 值）并通知订阅者。
  - `getLocale()`：返回当前生效语言代码。
  - `subscribeLocale(listener)`：供 React `useSyncExternalStore` 与 Vue 响应式层订阅。
  - `t(key, params?)`：按回退链查表并执行 `{param}` 占位符插值。
- 改造 `packages/ui/src/index.ts`：
  - 将 `reason`、`workflowState`、`progressStageLabel`、`installSummary`、`installationResult`、`sourcePhaseLabel`、`sourceCoverageText`、`sourceIntervalOptions` / `sourceIntervalLabel`、`sourceLastSuccessText` / `sourceLastAttemptText` / `sourceNextDueText` 改为调用 `t(...)`。
  - 保持现有函数签名向后兼容（`SOURCE_INTERVAL_PRESETS` 保留预设 `hours` 列表，标签改为动态读取）。
- 同步维护 `scripts/test-flutter-presentation.mjs` 与 `apps/windows-flutter/test/fixtures/presentation.json` 跨端展示契约校验。

### 5.2 Core 与 CLI（`crates/core`、`crates/cli`）
- 新增 `crates/core/src/i18n.rs`：
  - 通过编译期 `include_str!` 内嵌 `packages/i18n/locales/{zh-CN,zh-TW,en,ja}.json` 的 `codes` / `core` 子集（保持单二进制零外部文件依赖）。
  - 提供 locale 规范化、Steam 语言到 BCP-47 映射、`t(locale, key, params)` 插值与回退链。
- 清理硬编码中文：
  - `crates/core/src/app_update.rs`（7 处）：改为返回稳定错误码 + 可选参数，由 `i18n::t` 或客户端渲染。
  - `crates/cli/src/remote.rs`（4 处）：改为返回稳定 `DomainError` / `HttpErr` 错误码（如 `invalid_address`、`invalid_request`、`storage_error`），前端按 `codes` 词典显示。
- 游戏本地化名称（`steam_metadata.rs`）不随 PatchHub 界面语言改动，仅复用其现有 Steam 语言读取逻辑辅助 Core 的 `auto` 语言检测。

### 5.3 Web 端（`apps/remote-web`）
- 复用 `@patchhub/ui` 的 i18n 模块，增加轻量 Vue 响应式 composable（`useLocale`）驱动重渲染。
- 联动 Naive UI `<NConfigProvider :locale="..." :date-locale="...">`：
  - `zh-CN` -> `zhCN` / `dateZhCN`
  - `zh-TW` -> `zhTW` / `dateZhTW`
  - `en` -> `enUS` / `dateEnUS`
  - `ja` -> `jaJP` / `dateJaJP`
- Remote 服务端/API 在返回状态时透出宿主当前 `locale` 作为网页端初始默认值；网页端顶栏/侧栏提供语言切换器，手动切换后写入 `localStorage` 并即时生效。
- 全量替换 `apps/remote-web/src/` 下 8 个文件中的硬编码中文。

### 5.4 Decky 端（`apps/decky`）
- 后端 `apps/decky/backend/plugin_settings.py`：
  - 在 `settings.json` 中新增 `locale` 字段，默认值为 `"auto"`，校验白名单为 `{"auto", "zh-CN", "zh-TW", "en", "ja"}`。
  - 保持原子写入与向后兼容迁移（旧版 `settings.json` 缺少 `locale` 时平滑补全为 `"auto"`）。
- 暴露 `set_locale`（并在 `get_settings` / `settings` 快照中返回 `locale`）RPC 方法。
- 前端通过 `useSyncExternalStore` 订阅 `@patchhub/ui` i18n 状态，实现全界面即时切换；在全局设置页新增语言下拉选择器。
- 全量替换 `apps/decky/src/` 下 15 个文件中的硬编码中文。

### 5.5 Windows 端（`apps/windows-flutter`）
- `lib/app.dart` 中 `PatchHubApp` 新增 `locale` / `setLocale` 状态，将 `supportedLocales` 扩展为：
  - `Locale('zh', 'CN')`
  - `Locale('zh', 'TW')`
  - `Locale('en')`
  - `Locale('ja')`
  并联动 `GlobalMaterialLocalizations.delegates`。
- 在本地设置文件持久化语言偏好（支持 `auto` 与 4 种语言），启动时读取并应用；设置页新增「语言」下拉选择器（复用现有锚定式下拉组件）。
- 接入 `scripts/i18n.mjs --generate` 生成的强类型 Dart 词典（`apps/windows-flutter/lib/i18n/generated_strings.dart`），并封装轻量 `AppI18n` helper。
- 全量替换 `apps/windows-flutter/lib/` 下 27 个文件中的硬编码中文，消除 `lib/presentation/library_presentation.dart` 与 `packages/ui` 的状态码文案漂移。

---

## 6. 分阶段实施计划

| 阶段 | 范围 | 主要交付 |
| --- | --- | --- |
| **阶段 1** | 共享词典与 `@patchhub/ui` | 建立 `packages/i18n/locales/{zh-CN,zh-TW,en,ja}.json` 与 `scripts/i18n.mjs`（`--check` / `--generate`），接入 `npm run test:contracts`；改造 `packages/ui` i18n 运行时与映射函数；更新 `test-flutter-presentation.mjs` |
| **阶段 2** | Core / CLI | 实现 `crates/core/src/i18n.rs` 与 Steam 语言映射；清理 `app_update.rs` 与 `cli/src/remote.rs` 硬编码中文 |
| **阶段 3** | Web 端（`remote-web`） | 接入共享 i18n 与 Naive UI 语言包；透出宿主默认 `locale` 与 `localStorage` 持久化；新增语言切换控件；替换 8 个文件文案 |
| **阶段 4** | Decky 端（`apps/decky`） | `plugin_settings.py` 增加 `locale` 读写与 RPC；前端响应式接入与全局设置页选择器；替换 15 个文件文案 |
| **阶段 5** | Windows 端（`windows-flutter`） | 接入生成 Dart 词典与 `PatchHubApp` 动态 `locale` + 持久化；设置页新增语言选择器；替换 27 个文件文案并消除状态码漂移 |
| **阶段 6** | 验收与文档收尾 | 跨端契约复核、长文案布局防溢出检查、更新 `progress.md` 与索引 |

---

## 7. 风险与边界

1. **长文案布局溢出**：英文与日文文案通常比中文更长，易在按钮、侧栏导航、标签页与 Steam Deck 窄屏 QAM 中出现截断或溢出。施工时须针对 `en` / `ja` 做窄屏与桌面端布局回归。
2. **既有测试对中文文案的硬编码断言**：四端单元测试与 Playwright 浏览器测试中存在直接匹配中文字符串的断言，迁移时需同步更新或在测试中显式固定测试语言（如 `zh-CN`）并补充多语言切换断言。
3. **协议向后兼容**：Core/CLI 清理硬编码中文时仅收敛错误文本来源，不删除或重命名既有协议字段与 `code`，确保旧版本客户端与脚本不受影响。
4. **日文/繁中字体回退**：Windows 主题 `fontFamilyFallback` 与 Web/Decky CSS 需确认可正常渲染简中、繁中、日文字符。

---

## 8. 验收标准

- **共享词典与契约**：`npm run test:contracts` 通过（四语言键集全等、无空值、占位符一致、生成 Dart 词典无漂移、TS/Flutter 展示契约一致）。
- **Core / CLI**：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 通过；`app_update.rs` 与 `cli/src/remote.rs` 生产代码中无残留硬编码中文错误文案。
- **Web 端**：`npm run typecheck -w apps/remote-web` 及 `npm test -w apps/remote-web` 通过，Playwright 覆盖四语言切换、Naive UI 本地化与 `localStorage` 持久化。
- **Decky 端（WSL）**：`pytest apps/decky/backend`、`npm run typecheck && npm test`（`apps/decky`）及 `PYTHONPATH=scripts python3 -m unittest scripts/test_package_artifacts.py` 通过；覆盖 `settings.json` 的 `locale` 持久化与旧版迁移。Steam Deck 真机按仓库规范标注“WSL 已验证，待实机终验”。
- **Windows 端**：`flutter analyze` 与 `flutter test` 通过；覆盖动态 `locale` 切换、偏好持久化、`auto` 回退与英文/日文长文案布局防溢出测试。
