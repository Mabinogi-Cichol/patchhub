# 仓库开发规则

> 下列功能开发规范仅适用于实际插件开发（功能、修复、测试及对应文档）；单独维护项目技能（skill）不要求建立 feature 文档。

## 功能开发工作流（核心）

1. **先文档后开发**：任何新功能必须先在 `docs/features/<feature-name>/`（kebab-case）建立 `design.md` 与 `progress.md` 并更新 [docs/features/README.md](docs/features/README.md) 索引；未实现前须在 `progress.md` 明确标注“待实现”。
2. **设计与施工严格分轮**：**禁止在同一轮对话中既编写/修改 `design.md` 又直接进入正式施工**。`design.md` 首次完成或后续修改后，必须停下交由用户确认，获得确认后再开始编码。
3. **施工中阶段性记录 `progress.md`**：每完成一个阶段（设计定稿、关键实现、测试/实机验证、方案调整）即刻更新 `progress.md`，**禁止全部开发完成后再统一补记**。
4. **文档分工与归位**：`design.md` 只写目标、方案、边界与验收标准；`progress.md` 按日期记录实际改动、验证命令与结果、待办与遗留问题（保留历史事实，不与设计混写）；专项修复计划（如 `fix-plan.md`）放在所属功能目录内。`docs/` 根目录仅放用户指南与隐私说明，发布记录放 `docs/releases/`。
5. **小修复例外**：不引入新功能、架构或流程调整的局部修复（文案、路径显示、局部 UI、测试夹具等）不单独建 `docs/features/` 目录或索引，在提交说明中记录问题、改动与验证即可；必要时更新所属功能的现有文档。

## 开发分支

- **小修复、局部规则与文档整理**直接在 `main` 完成；用户指定分支时以用户为准。
- **新功能**从 `main` 创建 `feature/<name>`；超出小修复范围的已合并功能独立缺陷创建 `fix/<name>`（后缀为小写英文连字符，与功能目录名一致）。
- **未合并功能**在开发、测试、验收中发现的问题、方案调整与文档补齐继续留在原功能分支，完成后再合并回 `main`；不因使用“修复”措辞或是否建文档而变更分支类型。

## 订阅源脚本与宿主职责

- Rust core、Windows、Decky 及辅助代码只提供通用能力（HTTP/浏览器传输、DOM/URL、权限、取消、Steam 元数据、候选汇总），禁止按站点、来源 ID、AppID 或 DLC AppID 硬编码来源行为。
- 每个订阅源由独立完整的 Lua 实现，负责站点流程、状态识别（含向用户报告需人工确认的状态）、解析匹配与个别游戏/DLC 例外。
- 内置来源与用户导入来源共用同一套 Lua 接口和能力，清空内置注册后仅凭仓库 Lua 与对应规则即可完整恢复行为。

## 本地验证与 CI

- 日常开发按改动范围做定向验证：运行受影响包单测；改 Rust 代码须通过 `cargo fmt --all -- --check` 及对应包 Clippy（`-D warnings`）；改契约、锁文件或生成物时核对产物。
- 发布前不强制跑全套本地 CI 矩阵，双平台完整构建与打包由 GitHub Actions 承担；排查 CI 失败仅重跑必要步骤。需本地全检时参考 [local-ci-validation.md](docs/features/patchhub-ci-fix/local-ci-validation.md)。
- 实际执行的验证命令与结果记入 `progress.md`（小修复记入提交说明）；仅文档改动不重跑无关构建。

### Windows 端验收优先级（默认禁用 Computer Use）

1. 核心与业务链路优先用 `cargo test` 及 `patchhub-core` CLI 子命令 / `serve` 管道验收。
2. Flutter 逻辑、宿主链路与 UI 行为优先用 `flutter test`（`apps/windows-flutter/test/`）及无头探针（`apps/windows-flutter/tool/`）验收。
3. 需要真实 Windows 窗口、WebView 或端到端界面交互验收时，使用 `flutter test integration_test/<file>.dart -d windows`（必要时补充对应 `integration_test` 用例）。
4. **禁止默认使用 Computer Use（截图/模拟键鼠）做 Windows 功能验收**；仅在涉及安装向导（NSIS/Setup）、系统级窗口/托盘行为或用户明确要求人工视角视觉核对且无法用 Flutter 测试覆盖时，先说明原因再使用。

### Decky 端验收优先级（默认 WSL 闭环，不要求开 Steam Deck）

1. 日常功能、重构与修复默认在 WSL 内完成全部验收：Linux `cargo test`、`patchhub-core` CLI、Decky 后端 `pytest apps/decky/backend`、前端 `npm run typecheck && npm test` 及打包校验 `scripts/test_package_artifacts.py`。
2. **禁止默认要求用户开机连接 Steam Deck**；仅在改动涉及 Decky Loader 加载/重载、游戏模式真实 UI 布局/手柄焦点、SteamOS 自更新重启或发布前终验，且获用户明确授权时，才调用 `decky-deploy-verify` 做真机验证；未做真机验收的项在 `progress.md` 中标注“WSL 已验证，待实机终验”即可。

## Git 提交

- 按功能拆分提交，文档变更与功能代码拆分提交；同一文件跨任务时按改动块暂存。
- 沿用本次 session 已完成且未再修改的验证记录，仅对新增改动或未通过项补检。
