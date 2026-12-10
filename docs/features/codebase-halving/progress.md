# 代码体量减半重构（Codebase Halving）施工记录

状态：**二轮冲刺完成并全平台终验全绿**（分支 `feature/codebase-halving`；当前标准 `rustfmt` 下纯代码已净减 **-41,801 行 / -39.8%**，距 50% 线还差 10,628 行；Codex 额度于 2026-12-11 02:46 重置）

## 二轮冲刺后精确行数对比（2026-12-10，已通过 `cargo fmt --all -- --check`）

- 仓库纯代码总行数：**104,929 → 63,128 行（净减 -41,801 行，降幅 39.8%）**
- 另已删除非代码历史夹具：`scripts/fixtures/sf-reference-inputs.json`（**-7,753 行**）
- 距 ≤ 52,500 行（50%）剩余缺口：**10,628 行**

| 模块 | 原始基线 | 首轮后（fmt 后） | 二轮后（fmt 后） | 累计净变化 | 当前验证状态 |
| --- | ---: | ---: | ---: | ---: | --- |
| `crates/core` | 53,676 | 40,274 | 33,034 | -20,642 | `fmt` / `clippy -D warnings` / `cargo test --workspace` 全绿 |
| `crates/cli` | 4,424 | 2,872 | 2,809 | -1,615 | 14 单测 + 3 跨进程冒烟全绿 |
| `crates/protocol` | 2,893 | 2,745 | 2,542 | -351 | 6 项协议与跨语言语料测试全绿 |
| `crates/installer-worker` | 1,285 | 1,285 | 1,265 | -20 | 14 项单元与集成测试全绿 |
| `crates/installer-format` | 938 | 938 | 898 | -40 | 6 项容器测试全绿 |
| `apps/windows-flutter` | 20,171 | 11,195 | 10,931 | -9,240 | `flutter analyze` 0 错 0 警，`flutter test` 234 通过 / 3 跳过，原生视觉 1/1 通过 |
| `apps/decky` | 10,636 | 6,682 | 6,595 | -4,041 | WSL 后端 `unittest` 42/42 OK（1 skipped）；前端 `typecheck` + `npm test` 27/27 通过 |
| `scripts` | 7,061 | 2,339 | 2,337 | -4,724 | WSL `unittest` 15/15 OK（5 skipped） |
| `apps/remote-web` | 1,612 | 1,612 | 1,460 | -152 | `vite build` 成功 |
| `docs/features`（HTML 原型） | 1,050 | 74 | 74 | -976 | 已清理 3 个静态 HTML 原型及 README 死链 |
| 其余模块（`packages` / `.github/ci` / `contract-gen` / `install.sh`） | 1,183 | 1,183 | 1,183 | 0 | `.github/ci` 9/9 通过 |

## 2026-12-10 二轮冲刺与 Codex 调度记录

- **Rust 集成测试专项（Codex `gpt-6.2-sol`，`thread_id: 01a26033-d3d5-7e83-a7b9-66b462beafbd`）**：将 `crates/core/tests/` 在标准 `rustfmt` 格式下压缩至 4,000 行以内（再净减 ~6,000 行），末尾汇总前遇 `usageLimitExceeded`；主线随后修补了 `builtin_scripts.rs:34` 一处合法内置脚本传入，全套集成测试 100% 通过。
- **Rust 生产与内联测试专项（Codex `gpt-6.2-sol`，`thread_id: 01a26033-e594-78d0-bcef-5f1304caeb90`）**：继续精简 `crates/core/src/`、`crates/cli/`、`crates/protocol/`、`crates/installer-*` 合计再净减 ~1,600 行，通过 `fmt`/`clippy --lib --bins`/`test --lib` 后遇 `usageLimitExceeded`。
- **Windows Flutter 二轮（Codex `gpt-6.2-sol`，`thread_id: 01a26033-fa0c-78f1-9ace-6ccc7ff46a75`，`STATUS: completed`）**：再净减 278 行（移除可由 Core CLI 替代的探针、收敛窗口与 Core 请求样板），`flutter analyze`、`flutter test`（234/234）与 `modern_visual_test.dart`（1/1）全部通过。
- **Decky + Scripts + Remote-Web 二轮（Codex `gpt-6.2-sol`，`thread_id: 01a26034-0fcf-7231-b60b-f24217c18151`）**：精简 `apps/decky/`、`apps/remote-web/`（再净减 ~240 行）并在独立复核阶段遇 `usageLimitExceeded`。

## 全平台终验结果（2026-12-10 二轮冲刺后实测，0 越界、0 失败）

1. **越界核查**：`UNEXPECTED_BOUNDARY_HITS = 0`（`.lua` 订阅源、`packages/`、`crates/core/tests/fixtures/`、`Cargo.toml`/`Cargo.lock` 均未触碰）。
2. `pwsh -NoProfile -File scripts/cargo.ps1 fmt --all -- --check` — **通过**
3. `pwsh -NoProfile -File scripts/cargo.ps1 clippy --workspace --all-targets -- -D warnings` — **0 错误 0 警告**
4. `pwsh -NoProfile -File scripts/cargo.ps1 test --workspace` — **全工作区通过（0 失败）**
5. `flutter analyze` & `flutter test` & `modern_visual_test.dart -d windows` — **0 错 0 警，234 通过 / 3 跳过，原生视觉 1/1 通过**
6. `wsl.exe -e .tools/remote-test-linux/bin/python -m unittest discover -s apps/decky/backend -p "test_*.py"` — **42/42 OK（1 skipped）**
7. `wsl.exe -e .tools/remote-test-linux/bin/python -m unittest discover -s scripts -p "test_*.py"` — **15/15 OK（5 skipped）**
8. `apps/decky`: `npm.cmd run typecheck && npm.cmd test` — **27/27 通过**
9. `apps/remote-web`: `npm.cmd run build` — **Vite 生产构建通过（691ms）**
10. `.github/ci`: `python -m unittest discover -s .github/ci -p "test_*.py"` — **9/9 通过**

## 后续可选动作
- 当前分支已实现 **-41,801 行纯代码（-39.8%）+ -7,753 行历史夹具** 且全平台 100% 全绿，可直接按模块拆分为本地 Git 提交；
- 若坚持触达标准 `rustfmt` 下的 50% 硬红线（再减 ~10.6k 行），可在 Codex 额度重置（2026-12-11 02:46）后或由当前 AI 继续深挖生产模块与重复 UI/测试。
- Steam Deck 真机终验未执行（WSL 已验证，待实机终验）。
