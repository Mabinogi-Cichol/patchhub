# 原生支持 `.7z` 补丁包施工记录

> 状态：**已实现**（阶段 1–4 全部完成，双端自动化与 WSL 打包校验通过；Steam Deck 真机待实机终验）

## 进展日志

### 2026-12-19
- 完成全仓库只读调研，梳理出以下受影响链路：
  - 格式识别与候选构建：`crates/core/src/sources/identity/text.rs`、`crates/core/src/sources/identity/candidates.rs`、`crates/core/src/sources/model.rs`、`crates/core/src/sources/adapters/script.rs`。
  - 下载、解压与安装编排：`crates/core/src/installer/acquire.rs`、`zip_recipe.rs`、`resolve.rs`、`service.rs`、`orchestrator.rs`、`crates/core/src/catalog.rs`、`crates/core/src/projection.rs`。
  - 协议与跨端实现：`crates/protocol/src/lib.rs`、`crates/contract-gen/src/main.rs`、`crates/cli/src/runtime.rs`、`crates/cli/src/remote.rs`、Windows Flutter 端、Decky 后端与前端、`packages/ui`、`apps/remote-web` 及 `docs/custom-subscription-sources.md`。
- 从 `main` 创建并切换到功能分支 `feature/7z-patch-support`。
- 编写设计文档 [design.md](design.md)，明确独立 `7z` 格式模型、向后兼容策略、基于 `sevenz-rust2` 的单遍固实流式解压方案、安全边界与验收标准。
- 更新功能总索引 [docs/features/README.md](../README.md)。
- 根据用户评审意见修订 [design.md](design.md)：确立 `archive_recipe.rs` 共享压缩包规划/写盘校验层与 `orchestrator.rs::extract_archive` 统一编排层，并补充后续新增压缩格式的扩展规范。

- 委托 `codex-worker`（模型 `gpt-6.2-sol`，`thread_id`: `01a28a3b-1b09-7532-b021-288b6b8d339a`）完成阶段 1–2 全部 Rust 工作区施工与契约生成：
  - 新增 `crates/core/src/installer/archive_recipe.rs`（共享压缩包规划、路径安全、包装目录剥离与流式写盘校验层）与 `crates/core/src/installer/sevenz_recipe.rs`（基于 `sevenz-rust2 0.23.0` 的 `for_each_entries` 单遍固实流式解码、加密/符号链接/anti-item/损坏包安全拒绝）。
  - 重构 `zip_recipe.rs` 复用 `archive_recipe.rs`，将 `orchestrator.rs::extract_zip` 泛化为 `extract_archive` + `OpenedArchive` 枚举。
  - 全链路接入 `.7z`：来源识别（`text.rs`）、候选惰性重判与文件名版本提取（`candidates.rs`、`model.rs`、`script.rs`）、`SupportLevel::Publisher7z`（`catalog.rs`）、6 字节魔数探测与内容寻址缓存（`acquire.rs`）、选择解析（`resolve.rs`、`service.rs`）、投影预览（`projection.rs`）、协议 v5 校验（`crates/protocol/`）、CLI 分发与 Remote 上传/清理（`crates/cli/`），并重新生成 `packages/contracts/`。
- 委托 `codex-worker`（模型 `gpt-6.1-terra`，`thread_id`: `01a28a4b-3235-7d43-949e-315a31db3fc4`）完成阶段 3 跨端 UI 与 Remote 网页同步：
  - Windows Flutter：更新 `protocol_models.dart`、`library_presentation.dart`（`publisher_7z` -> `7Z`）、`patch_management_page.dart`（提示文案含 `7Z`）及 `library_presentation_test.dart`、`wire_contract_test.dart`。
  - Decky 与共享 UI：更新 `protocol_validation.py`、`state_host.py`、`packages/ui/src/index.ts`（`publisher_7z` 标签与 5 项 7z 错误码中文映射）及 Python/TS 测试。
  - Remote 网页：更新 `remote-api.ts`、`PatchPanel.vue`、`useInstallation.ts` 支持 `.7z` 上传及 `browser.test.mjs`。
- 同步规范与用户文档：`docs/custom-subscription-sources.md`、`docs/client-guide.md`、`apps/decky/README.md`。

---

## 后续施工待办

- [x] **阶段 1（Core 识别与解压安装）**：引入 `sevenz-rust2` 依赖；拆分 `archive_recipe.rs` 共享压缩包层、重构 `zip_recipe.rs` 并统一 `orchestrator.rs::extract_archive`；实现 `.7z` 识别、候选构建与惰性重判、`acquire.rs` 6 字节魔数探测、`sevenz_recipe.rs` 单遍流式解压及安全校验、`resolve.rs`/`service.rs`/`projection.rs` 接入与单测。
- [x] **阶段 2（协议、契约、CLI 与 Remote）**：更新 `crates/protocol`、`crates/cli/src/runtime.rs`、`crates/cli/src/remote.rs` 与 `patchhub-contract-gen` 生成产物。
- [x] **阶段 3（跨端 UI 与文档同步）**：更新 Windows Flutter、Decky（Python/TS）、`packages/ui`、`apps/remote-web` 与 `docs/` 规范及用户文档。
- [x] **阶段 4（全链路验收）**：完成 Flutter 静态检查与测试、WSL 内 Decky/Remote 测试与打包检查（Steam Deck 真机待实机终验）。

---

## 验证记录

- **阶段 1–2 Rust 工作区验证**（通过 `scripts/cargo.ps1` 执行）：
  - `cargo run -p patchhub-contract-gen -- generate` & `cargo run -p patchhub-contract-gen -- check`：通过（零漂移）。
  - `cargo fmt --all -- --check`：通过。
  - `cargo clippy --workspace --all-targets -- -D warnings`：通过。
  - `cargo test --workspace`：164 passed, 0 failed（4 项既有联网测试按默认设置忽略），覆盖 ZIP 回归、7z 固实/非固实解压、加密与损坏拒绝、取消、发布者覆盖安装及 Remote HTTP 上传。
- **阶段 3–4 跨端与打包验证**：
  - Windows Flutter：`flutter analyze` 通过；`flutter test` 230 passed, 3 skipped。
  - Decky 后端（WSL）：`.tools/remote-test-linux/bin/python -m pytest apps/decky/backend -q` 40 passed, 1 skipped（首次并行跑有 1 项异步时限超时，低负载全量复跑通过）。
  - Decky 前端：`npm run typecheck && npm test` 通过（28 passed）。
  - Remote 网页：`npm run typecheck`、构建及 `npm test` 通过（浏览器测试首次焦点断言超时，复跑通过）。
  - 打包产物校验（WSL）：`PYTHONPATH=scripts python3 -m unittest scripts/test_package_artifacts.py` 通过（2 passed）。
  - Steam Deck 真机：**WSL 已验证，待实机终验**。
