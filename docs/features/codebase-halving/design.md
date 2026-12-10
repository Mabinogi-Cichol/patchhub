# 代码体量减半重构（Codebase Halving）设计文档

## 1. 目标与口径

在不破坏任何现有用户功能、跨端协议契约、构建/打包产物与核心测试保障的前提下，将仓库**全部纯代码行数削减约一半**，同时彻底清理已淘汰的历史迁移审计工具与过时 legacy 兼容逻辑。

- **统计口径（纯代码）**：`git ls-files` 中后缀为 `.rs`、`.dart`、`.py`、`.ts`、`.tsx`、`.js`、`.jsx`、`.lua`、`.cpp`、`.h`、`.c`、`.ps1`、`.sh`、`.css`、`.html` 的文本文件总行数（不含 `docs/` 下的 Markdown、`packages/contracts` 自动生成物、OpenCC 词典、锁文件）。
- **当前基线（2026-12-10，`main`）**：
  - 纯代码总计：**104,929 行**
    - 净生产代码：**~46,000 行**（~44%）
    - 测试代码（含 Rust 内联测试）：**~58,900 行**（~56%）
  - 关联历史夹具（非代码）：`scripts/fixtures/sf-reference-inputs.json`（7,753 行）
- **目标**：
  - 纯代码总行数降至 **≤ 52,500 行**（净减少 ≥ 52,500 行，即 ≥ 50%）。
  - 净生产代码在零功能缩水前提下精简 **~12,000–15,000 行**（移除过时 legacy 兼容、死代码与跨模块重复样板）。
  - 测试代码在保留核心行为与边界覆盖的前提下精简 **~34,000–38,000 行**（去重、表驱动化、移除过时路径测试）。

## 2. 红线与不变约束（“什么都别弄坏”）

1. **生产功能 100% 保留**：
   - Windows Flutter 客户端（游戏库、海报墙、来源管理、补丁安装/取消/回滚、下载缓存清理、自更新、Remote 局域网服务）。
   - Steam Deck Decky 插件（前端 UI、Python 后端桥接、自更新、Remote 服务、终端安装脚本）。
   - Rust Core / CLI / Installer Worker / Protocol（Steam 扫描、Lua 订阅源运行与导入、单一纯解压 ZIP/EXE 安装与事务恢复、状态投影）。
   - 5 个内置 Lua 订阅源及“清空内置后仅凭仓库 Lua 恢复”能力。
2. **契约与打包不破坏**：
   - 保持现有 `patchhub-protocol` 对外 RPC 方法、字段语义与双端兼容。
   - 仅当字段或工具确实移除时，同步更新受影响的生成物与测试，不破坏 Windows/Decky 打包与 CI 工作流。
3. **不删安全网，只去冗余**：
   - 禁止通过“直接删除有效测试”凑行数；每一处测试删减必须满足以下之一：
     - 对应的是已随本重构移除的过时/legacy 功能或工具；
     - 与其他单元测试/集成测试高度重叠，已通过表驱动或合并保留等价断言；
     - 纯样板/重复夹具代码被抽取为精简共用 helper。
4. **分阶段小步验证**：每阶段独立提交、独立跑完受影响模块的自动化验证，严禁跨阶段累积未验证改动。

## 3. 分阶段实施方案

### 阶段 0：建分支与基线锁定
- 从 `main` 创建 `feature/codebase-halving`。
- 运行并记录基线验证结果与精确行数统计脚本输出。

### 阶段 1：整套删除历史迁移审计工具与静态原型（预计删 ~3.5k 行纯代码 + ~7.8k 行夹具）
1. **删除 `sf9` / `sf95` 迁移审计套件**（已确认 `.github/workflows` 无引用）：
   - `scripts/sf95_audit.py`、`scripts/sf95_worker.py`
   - `scripts/sf9_behavior.py`、`scripts/sf9_graph.py`、`scripts/sf9_lua.py`、`scripts/sf9_metadata.py`
   - `scripts/freeze_sf_rust_fixtures.py`、`scripts/verify_sf_rust_samples.py`
   - `scripts/test_sf95_audit.py`、`scripts/test_sf95_worker.py`、`scripts/test_sf9_behavior.py`、`scripts/test_sf9_metadata.py`
   - `scripts/fixtures/sf-reference-inputs.json`（7,753 行）
   - 同步清理 `.github/ci/test_select_jobs.py` 和 `scripts/test_build_sbom.py` 中仅引用上述文件的路径样例。
2. **清理 `docs/features/` 下的静态 HTML 原型代码**（如 `ux-preview.html` 等约 1k 行，仅保留设计文档）。
3. **验证门禁**：`pytest scripts .github/ci` 全绿。

### 阶段 2：移除过时 Legacy 代码并精简 Rust Core / CLI / Protocol（预计删 ~30k–34k 行）
1. **移除安装器过时 legacy 路径与专属测试**：
   - 移除 `crates/core/src/lib.rs` 挂载的 `crates/core/tests/install/legacy.rs`（1,995 行）。
   - 清理 `crates/core/src/install.rs`（2,997 行）中已过时的 legacy plan/backup 准备入口、废弃字段（如 legacy plan TTL/diagnostic 路径）以及仅供 legacy 测试使用的 `#[cfg(test)]` 函数与夹具，只保留生产单一纯解压及现行 journal/recovery 闭环。
   - 清理 `crates/core/src/installer/orchestrator.rs`（2,338 行）中的 legacy prepare 夹具及 1,724 行内联测试中的重复场景，精简为聚焦生产事务状态机的测试集。
2. **Rust Core / CLI 测试表驱动化与去重**：
   - 重构 `crates/core/tests/source_matching.rs`（2,567 行）、`source_acceptance.rs`（2,199 行）、`source_update.rs`（1,182 行）、`projection.rs`（1,000 行）及 `crates/cli/src/runtime.rs`（2,319 行内联测试）：提取共用夹具工厂，将大量复制粘贴的场景断言转为表驱动用例，合并单元与集成层的重复覆盖。
   - 精简 `installer/service.rs`、`acquire.rs`、`cache.rs`、`sources/http.rs`、`registry.rs`、`store.rs`、`appinfo.rs` 中的冗长内联测试与重复辅助函数。
3. **Rust 生产代码去冗收敛**：
   - 收敛 `crates/protocol/src/lib.rs`（1,794 行）与 `crates/protocol/src/fixtures.rs`（836 行）中的重复转换与测试夹具样板（不破坏对外协议契约）。
   - 收敛 `crates/core/src/sources/`（`matching.rs`、`identity/`、`http.rs`、`registry.rs`、`store.rs`、`adapters/script.rs`）与 `crates/core/src/installer/` 中的重复错误包装、路径校验与样板代码。
4. **验证门禁**：
   - `cargo fmt --all -- --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`（Windows + WSL Linux）

### 阶段 3：Windows Flutter、Decky 与 Scripts 生产与测试瘦身（预计删 ~16k–19k 行）
1. **Windows Flutter（`apps/windows-flutter`，当前 ~20.1k 行 → 目标 ~10k–11k 行）**：
   - **测试层（9.6k → ~4k）**：抽取共用测试 harness / fixture builder，合并 `library_page_test.dart` 等大文件中的重复渲染与交互断言。
   - **生产层（10.5k → ~6.5k–7k）**：合并 `library_page.dart`、`patch_management_page.dart`、`source_pages.dart` 中的重复卡片/列表/对话框样板；精简 `app_model.dart`、`remote_server.dart`、`app_update.dart` 中的重复序列化与分支样板。
2. **Decky 插件（`apps/decky`，当前 ~10.6k 行 → 目标 ~5.5k–6k 行）**：
   - **后端测试（~3.2k → ~1.5k）**：抽离共用 mock bridge / fake core，消除 `test_bridge.py`、`test_remote_server.py`、`test_source_service.py`、`test_source_tasks.py` 中的重复夹具。
   - **生产层（`backend/` + `src/`）**：精简 `bridge.py`、`remote_server.py`、`source_service.py`、`session.ts` 中的重复转发与状态样板。
3. **维护脚本（`scripts/` 剩余部分）**：
   - 精简 `scripts/install-decky.py`（1,009 行）及 `scripts/test_install_decky.py`（754 行）等剩余脚本中的重复样板。
4. **验证门禁**：
   - Windows：`flutter analyze` + `flutter test`
   - Decky（WSL 闭环）：`pytest apps/decky/backend` + `npm run typecheck && npm test` + `python3 scripts/test_package_artifacts.py`
   - Scripts：`pytest scripts`

### 阶段 4：全量验收与行数核对
- 重新统计仓库纯代码行数，确认降至 **≤ 52,500 行**（净减 ≥ 50%）。
- 按 `AGENTS.md` 规范执行全套定向与跨端回归检查（Rust Windows/WSL、Flutter、Decky WSL 闭环、打包产物核验）。
- 更新 `progress.md` 与 `docs/features/README.md`，按阶段整理清晰提交历史。

## 4. 验收标准

1. **体量达标**：仓库纯代码总行数从 104,929 行降至 **≤ 52,500 行**（删减比例 ≥ 50%）。
2. **零功能破坏**：
   - Rust 工作区 `fmt`、`clippy -D warnings`、`cargo test`（Windows 与 WSL Linux）全部通过。
   - Windows Flutter `flutter analyze` 与 `flutter test` 全部通过。
   - Decky 后端 `pytest`、前端 `npm run typecheck && npm test` 及 `scripts/test_package_artifacts.py` 在 WSL 下全部通过。
   - `scripts` 与 `.github/ci` Python 测试全部通过。
3. **无残留死引用**：`sf9*` / `sf95*` / 已删除 legacy 入口在代码、脚本与 CI 配置中无残留死引用。
