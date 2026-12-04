# 模块复杂度精简方案

日期：2026-12-05。状态：待实现。施工记录：[progress.md](progress.md)。

## 1. 目标与范围

对当前仓库（基线 `d797be49`）各模块的过度复杂实现做分阶段精简，重点消除跨端重复基础设施、生产期冗余校验与早期 Python 迁移残留，同时保留所有业务能力与真实安全边界。

本方案覆盖 6 项精简目标，按依赖关系与风险由低到高拆分为 **P1–P6** 六个独立阶段；每阶段独立提交、独立验证。

## 2. 边界与保留项

- **明确保留**：`crates/installer-worker` 子进程安全隔离、`crates/installer-format` 归档解析边界、`installer/cache_lock.rs` 跨进程共享/独占锁、`sources/adapters/mod.rs` 单一 Lua 执行器、路径与符号链接防护、启动期 `get_capabilities` 版本握手。
- **不做过度替代**：不引入新的通用状态机、重试框架、配置层或跨语言代码生成器；同步清理被删除机制关联的打包清单、错误分支与专属测试，保留业务契约测试。

## 3. 分阶段施工清单

### P1：CLI 强类型分发与死代码清理
- **目标**：消除 `crates/cli/src/runtime.rs` 将已校验请求重新转 JSON 再拆包的冗余中转层。
- **改动范围**：`crates/cli/src/runtime.rs`、`crates/cli/src/main.rs`。
- **实施内容**：
  1. 删除扁平结构体 `Params` 与 `Params::from_wire`（`runtime.rs:16-104`），不再调用 `request.params.params_value()` 二次拆包。
  2. 将 `execute_controlled` 与 `execute_source_method` 改为直接 `match &request.params`（`patchhub_protocol::RequestParams` 强类型枚举），删除已被 `protocol` 层保证过的重复 `METHODS.contains` 与 `.ok_or_else(|| DomainError::code("*_required"))?` 检查。
  3. 删除已不在 `METHODS` 中的 `"apply"` 死分支（`runtime.rs:413`）。
  4. 删除无业务依据的 `params.roots.len() > 32` 门槛及对应 `too_many_roots` 分支与专属测试（`runtime.rs:404`）。
- **验收**：
  - `cargo fmt --all -- --check`
  - `cargo clippy -p patchhub-cli --all-targets -- -D warnings`
  - `cargo test -p patchhub-cli`

### P2：移除生产期手写 JSON Schema 运行时校验
- **目标**：停止在同版本打包的本地 IPC 通道上运行 Python/Dart 手写 JSON Schema 解释器，并不再随客户端分发 4,746 行 Schema 资产。
- **改动范围**：
  - `crates/protocol/src/lib.rs`、`crates/contract-gen/src/main.rs`、`packages/contracts/generated/protocol.py`。
  - `apps/decky/backend/{protocol_validation.py,bridge.py}`、`apps/decky/main.py`、Decky 后端相关契约测试及 `apps/decky/scripts/package-plugin.mjs`。
  - `apps/windows-flutter/lib/host/{protocol_models.dart,core_task.dart}`、`apps/windows-flutter/lib/main.dart`、`apps/windows-flutter/pubspec.yaml`、`apps/windows-flutter/assets/protocol-v5.schema.json`，以及 `apps/windows-flutter/{test,integration_test,tool}/` 中的资源加载调用方和相关契约测试。
  - `scripts/build-windows-flutter.ps1`、`scripts/package-artifacts.py`、`scripts/test_package_artifacts.py`、`.github/workflows/ci.yml`。
- **实施内容**：
  1. `crates/protocol/src/lib.rs` 的 `matches_schema` 与 `packages/contracts/generated/v5.schema.json` 仅保留用于 CI 与契约测试。
  2. **Decky Python 端**：删除 `protocol_validation.py` 中的 `_valid` / `_bytes_valid` 递归 Schema 解释器，保留轻量信封校验（`protocol_version`、`request_id`、`ok`/`error`）、`validate_id` 与启动期 `validate_capabilities`。从契约生成器的 Python 输出移除 `SCHEMA` 与 `RESULT_TYPES`，运行 `patchhub-contract-gen generate` 更新 `protocol.py`。Decky 正式包继续使用该纯常量模块，移除独立的 `v5.schema.json`。
  3. **Windows Flutter 端**：删除 `protocol_models.dart` 中的 `WireProtocol.matches` / `bounds` 及硬编码 `results` 映射表，改为无 Schema 依赖的轻量信封校验，保留 `validateCapabilities`。`core_task.dart` 复用错误信封校验，区分合法终态错误回执与损坏消息。删除旧 `assets/protocol-v5.schema.json` 文件，清理 `pubspec.yaml`、打包脚本和 CI 中的资源路径，同步移除应用、单测、集成测试及无头探针中的旧资源加载。
  4. **打包与测试同步**：更新双端打包清单和对应夹具，核对生产包中已移除 Schema 资源。Python 契约测试与 Flutter `wire_contract_test.dart` 等专属契约回归直接读取仓库 `packages/contracts/generated/v5.schema.json`。
- **验收**：
  - `cargo run -p patchhub-contract-gen -- generate` 与 `cargo run -p patchhub-contract-gen -- check`
  - `cargo test -p patchhub-protocol`
  - `pytest apps/decky/backend`
  - `flutter test`（含 `wire_contract_test.dart`）
  - `python scripts/test_package_artifacts.py`

### P3：`crates/core/src/installer` 编排收敛与测试归位
- **目标**：消除 ZIP 与 EXE 安装编排的对称样板代码，并将 `install.rs` 内联测试归位。
- **改动范围**：`crates/core/src/install.rs`、`crates/core/src/installer/{orchestrator.rs,exe_orchestrator.rs,resolve.rs,exe_resolve.rs}`、`crates/core/tests/`。
- **实施内容**：
  1. 将 `crates/core/src/install.rs` 中 3,060 行内联测试迁移至 `crates/core/tests/`。
  2. 抽出 `orchestrator.rs` 与 `exe_orchestrator.rs` 共用的外层流程骨架（`claim_request` → `request_binding` → `begin_extraction_request` → 取消边界检查 → 归档获取 → 终态记录），仅按 ZIP / EXE 分派解析与解压步骤；同步合并 `resolve.rs` 与 `exe_resolve.rs` 中的重复辅助逻辑。
- **验收**：
  - `cargo fmt --all -- --check`
  - `cargo clippy -p patchhub-core --all-targets -- -D warnings`
  - `cargo test -p patchhub-core`

### P4：`crates/core/src/sources` 去冗余与目录清理原语统一
- **目标**：清理历史 Python 直译代码、退场 v1 迁移、统一三套目录清理逻辑并拆清超大单文件。
- **改动范围**：`Cargo.toml`、`crates/core/src/sources/{validate.rs,canonical.rs,store.rs,http.rs,matching.rs,identity.rs}`、`crates/core/src/installer/{cache.rs,backup.rs}`、`crates/core/src/sources/adapters/script/tests.rs`。
- **实施内容**：
  1. **目录清理原语统一**：抽出共享的底层安全目录遍历/删除原语（显式栈后序删除、符号链接防护、字节统计与 OS 错误映射），替换 `installer/cache.rs`（`Walk`）、`installer/backup.rs`（`Scan`）与 `sources/store.rs`（`GameCacheWalk`）三份重复实现；各调用方仅保留自身的范围约束与锁策略。
  2. **URL 解析收敛**：用已依赖的 `url = "2.5"` 替换 `sources/validate.rs:19-173` 的手写 `SplitUrl` 与 `sources/canonical.rs:127-212` 的 `urlunsplit`，保持现有 URL 校验与归一化单测语义一致。
  3. **v1 迁移彻底退场**：删除 `sources/store.rs` 中的 `migrate_legacy`、`migrate_indexes`、`migrate_matches`、`LegacySourceRule`、`LegacySettingsFile`、相关迁移诊断及专属迁移测试；保留当前 schema 版本检查（非当前版本显式报 `invalid_source_schema`）。
  4. **Cookie 与表单编码收敛**：为 `reqwest` 启用 `cookies` 特性并用 `.form(...)` / `url::form_urlencoded`，删除 `sources/http.rs:96-323` 的手写 `CookieJar` 与 `encode_form`；将 `http.rs` 及 `adapters/script/tests.rs:421` 的 Cookie 回归改为本地环回 `TcpListener` 走 `ReqwestFetcher` 验证。
  5. **大文件按职责拆清**：将 `identity.rs`（1,450 行）拆为文本归一化/解析与候选构建两个子文件；将 `matching.rs`（1,824 行）按索引匹配、Detail 解析与 Fallback 决策拆分子模块，不引入新抽象层。
- **验收**：
  - `cargo fmt --all -- --check`
  - `cargo clippy -p patchhub-core --all-targets -- -D warnings`
  - `cargo test -p patchhub-core`

### P5：双宿主重复基础设施收敛（`app_update` 下沉 + `remote_server` 瘦身）
- **目标**：消除 Python 与 Dart 宿主层重复实现的版本更新检查逻辑与远程服务业务编排。
- **改动范围**：`crates/core`、`crates/protocol`、`crates/cli`、`apps/decky/backend/{app_update.py,remote_server.py}`、`apps/windows-flutter/lib/host/{app_update.dart,remote_server.dart}`。
- **实施内容**：
  1. **`app_update` 核心下沉**：在 `crates/core` 实现 SemVer 比较、GitHub Release 拉取、限流退避与按平台筛选目标资产，通过 `patchhub-core` 暴露查询接口；Python（`app_update.py`）与 Dart（`app_update.dart`）删除各自的 SemVer 解析与 GitHub API 客户端，仅保留平台下载落盘、校验与安装重启。
  2. **`remote_server` 业务剥离**：将 `POST /api/updates` 中两端重复编写的“筛选 `enabled && role == "publisher"` 且未在运行中的来源”逻辑收敛至 `patchhub-core`；两端 `remote_server` 仅保留 HTTP 鉴权、Origin/Host 校验、路由转发、上传中转与静态资源服务。
- **验收**：
  - `cargo test -p patchhub-core -p patchhub-protocol -p patchhub-cli`
  - `pytest apps/decky/backend/test_app_update*.py apps/decky/backend/test_remote_server.py`
  - `flutter test test/app_update_chain_native_test.dart test/remote_native_test.dart`

### P6：Decky 状态同步瘦身与巨型前端单文件拆分
- **目标**：消除 Decky 前后端双层快照合并，改善前端大文件可维护性。
- **改动范围**：`apps/decky/backend/source_service.py`、`apps/decky/src/{index.tsx,session.ts}`、`apps/windows-flutter/lib/pages/{library_page.dart,patch_management_page.dart}`。
- **实施内容**：
  1. **Decky 后端瘦身**：让 `source_service.py` 仅负责异步任务注册、去重、取消与事件转发，移除内部对 `sources` / `matches` 快照的二次合并缓存，统一由前端 `session.ts` 按 `settings_revision` 维护视图状态。
  2. **前端大文件拆分**：将 `apps/decky/src/index.tsx`（964 行）拆分为 `QuickAccess`、`GameManager`、`SourcesPage`、`GlobalSettings`、`TaskModal`；将 Flutter `library_page.dart`（1,058 行）与 `patch_management_page.dart`（739 行）按列表、详情工具栏与操作面板拆分为独立 Widget 文件。
- **验收**：
  - Decky 前端 `npm test` 与 `npm run build`
  - Decky 后端 `pytest apps/decky/backend`
  - Flutter `flutter analyze` 与 `flutter test`

## 4. 风险与回滚策略

- 每个阶段（P1–P6）在对应开发分支按阶段提交，文档变更与代码变更分开提交。
- 涉及双端打包的 **P2** 与涉及协议新增方法的 **P5** 完成后，需跑一次完整打包校验（`scripts/test_package_artifacts.py`）确认 Windows 与 Decky 产物清单一致；其余阶段仅做受影响包的定向验证。
