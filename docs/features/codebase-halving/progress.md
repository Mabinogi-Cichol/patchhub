# 代码体量减半重构（Codebase Halving）施工记录

状态：**本轮五批累计再净减 149 行，总计净减 41,768 行，减半未达标（安全去重空间已见底）**。2026-12-12 核对分支 `feature/codebase-halving`，各批代码与进度文档均已按规范拆分提交，工作树干净。

## 2026-12-12 体量复算

| 口径 | 1badc0da | 005f756d | 本轮后 | 净减 | 减幅 | 距 52,500 行 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 历史含生成物 | 104,929 | 63,645 | 63,310 | 41,619 | 39.66% | 10,810 |
| 设计排除契约生成物 | 104,597 | 63,313 | 62,978 | 41,619 | 39.79% | 10,478 |

同时满足总量、降幅、净减三项目标，还差 **10,881 行**。本轮 Core 32,798（−236）、CLI 2,771（−38）、Protocol 2,535（−7）、Worker 1,227（−38）、Windows 11,412（−9）、Decky 6,619（−3）、scripts 2,333（−4），其余不变。未将非代码夹具计入减幅。

- 重复排查独立于行数统计。对同一批文件逐行去除首尾空白，取连续 6 行且合计至少 80 字符的片段。出现多次的相同片段按文件与行号去重，覆盖 2,141 行，含原件及生成物。改为连续 10 行覆盖 1,238 行。此检查只能定位文本重复，不能证明语义重复的上限。
- 复核剩余相似片段时，来源摘要和匹配记录有不同的序列化字段，CLI 普通请求与任务通道关闭 stdin 的时机不同，下载和缓存操作的失败映射、文件锁及取消边界不同。不能直接合并这些分支。现有证据不足以支持在保留契约、安全检查和等价断言下再删 10,881 行。

## 2026-12-12 交接复核

按设计后缀逐文件统计，基线用 `git ls-tree -r --name-only 1badc0da` 与 `git show`，工作树用 `git ls-files`，按 bytes.splitlines() 计行。

- 历史含生成物口径 104,929 → 63,645，净减 41,284（39.34%），距 52,500 行差 11,145 行。
- 设计排除生成物口径两端各扣 332 行，104,597 → 63,313，净减相同（39.47%）。同时满足净减 52,500 时，含生成物须降至 52,429 行。
- 下表验证列和 12 月 10 日记录均为历史结果。原记录未证明 WSL Rust、WSL 前端和 pytest 全部通过，本轮另记。

| 模块 | 原始基线 | 首轮后（fmt 后） | 二轮后（fmt 后） | 累计净变化 | 二轮历史验证 |
| --- | ---: | ---: | ---: | ---: | --- |
| `crates/core` | 53,676 | 40,274 | 33,034 | -20,642 | `fmt` / `clippy -D warnings` / `cargo test --workspace` 全绿 |
| `crates/cli` | 4,424 | 2,872 | 2,809 | -1,615 | 14 单测 + 3 跨进程冒烟全绿 |
| `crates/protocol` | 2,893 | 2,745 | 2,542 | -351 | 6 项协议与跨语言语料测试全绿 |
| `crates/installer-worker` | 1,285 | 1,285 | 1,265 | -20 | 14 项单元与集成测试全绿 |
| `crates/installer-format` | 938 | 938 | 898 | -40 | 6 项容器测试全绿 |
| `apps/windows-flutter` | 20,171 | 11,195 | 11,421 | -8,750 | `flutter analyze` 0 错 0 警，`flutter test` 234 通过 / 3 跳过，原生视觉 1/1 通过 |
| `apps/decky` | 10,636 | 6,682 | 6,622 | -4,014 | WSL 后端 `unittest` 42 项（1 skipped）；前端 `typecheck` + `npm test` 27/27 通过 |
| `scripts` | 7,061 | 2,339 | 2,337 | -4,724 | WSL `unittest` 15 项（5 skipped） |
| `apps/remote-web` | 1,612 | 1,612 | 1,460 | -152 | `vite build` 成功 |
| `docs/features`（HTML 原型） | 1,050 | 74 | 74 | -976 | 已清理 3 个静态 HTML 原型及 README 死链 |
| 其余模块（`packages` / `.github/ci` / `contract-gen` / `install.sh`） | 1,183 | 1,183 | 1,183 | 0 | `.github/ci` 9/9 通过 |

## 2026-12-10 二轮冲刺与 Codex 调度记录

- **Rust 集成测试专项（Codex `gpt-6.2-sol`，`thread_id: 01a26033-d3d5-7e83-a7b9-66b462beafbd`）**：将 `crates/core/tests/` 在标准 `rustfmt` 格式下压缩至 4,000 行以内（再净减 ~6,000 行），末尾汇总前遇 `usageLimitExceeded`；主线随后修补了 `builtin_scripts.rs:34` 一处合法内置脚本传入，全套集成测试 100% 通过。
- **Rust 生产与内联测试专项（Codex `gpt-6.2-sol`，`thread_id: 01a26033-e594-78d0-bcef-5f1304caeb90`）**：继续精简 `crates/core/src/`、`crates/cli/`、`crates/protocol/`、`crates/installer-*` 合计再净减 ~1,600 行，通过 `fmt`/`clippy --lib --bins`/`test --lib` 后遇 `usageLimitExceeded`。
- **Windows Flutter 二轮（Codex `gpt-6.2-sol`，`thread_id: 01a26033-fa0c-78f1-9ace-6ccc7ff46a75`，`STATUS: completed`）**：再净减 278 行（移除可由 Core CLI 替代的探针、收敛窗口与 Core 请求样板），`flutter analyze`、`flutter test`（234 通过，3 跳过）与 `modern_visual_test.dart`（1/1）全部通过。
- **Decky + Scripts + Remote-Web 二轮（Codex `gpt-6.2-sol`，`thread_id: 01a26034-0fcf-7231-b60b-f24217c18151`）**：精简 `apps/decky/`、`apps/remote-web/`（再净减 ~240 行）并在独立复核阶段遇 `usageLimitExceeded`。

## 历史验证结果（2026-12-10 二轮冲刺后实测，0 越界、0 失败）

1. **越界核查**：`UNEXPECTED_BOUNDARY_HITS = 0`（`.lua` 订阅源、`packages/`、`crates/core/tests/fixtures/`、`Cargo.toml`/`Cargo.lock` 均未触碰）。
2. `pwsh -NoProfile -File scripts/cargo.ps1 fmt --all -- --check` — **通过**
3. `pwsh -NoProfile -File scripts/cargo.ps1 clippy --workspace --all-targets -- -D warnings` — **0 错误 0 警告**
4. `pwsh -NoProfile -File scripts/cargo.ps1 test --workspace` — **全工作区通过（0 失败）**
5. `flutter analyze` & `flutter test` & `modern_visual_test.dart -d windows` — **0 错 0 警，234 通过 / 3 跳过，原生视觉 1/1 通过**
6. `wsl.exe -e .tools/remote-test-linux/bin/python -m unittest discover -s apps/decky/backend -p "test_*.py"` — **42 项（1 skipped）**
7. `wsl.exe -e .tools/remote-test-linux/bin/python -m unittest discover -s scripts -p "test_*.py"` — **15 项（5 skipped）**
8. `apps/decky`: `npm.cmd run typecheck && npm.cmd test` — **27/27 通过**
9. `apps/remote-web`: `npm.cmd run build` — **Vite 生产构建通过（691ms）**
10. `.github/ci`: `python -m unittest discover -s .github/ci -p "test_*.py"` — **9/9 通过**

## 2026-12-12 施工与验证

### Rust 第一阶段

- `65bd11d` 合并五处 Win32 句柄查询，`560c9ce` 共用 Worker 帧解析和样本，`b91fe1d` 简化 CLI 分派，`1d9611e` 合并协议测试数据构造。净减 156 行。
- Windows（经 scripts/cargo.ps1）和 WSL（仓库 linux-cargo、target/linux）均通过 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`。修正测试 include_str 相对路径后重跑。Windows 沙箱创建 junction 失败，沙箱外复跑通过，增量缓存有硬链接转复制提示。
- `cargo run -p patchhub-contract-gen -- check` 检出 protocol.ts 和 v5.schema.json 漂移，语料未漂移。追溯基线发现来源模型被删的文档注释参与契约生成。

### 契约、Flutter 和跨端测试

- 仅恢复 `sources/model.rs` 中进入生成物的 26 行原始文档注释。Windows 同组 Rust 检查和生成器 check 通过，WSL Rust 三项通过。
- Flutter 三个设置页共用列表标题、间距和存储键构造，保留各自间距差异。`flutter analyze --no-pub` 无问题，`flutter test --no-pub --reporter expanded` 234 通过、3 跳过。
- Decky 共用进程替身、合并相同 setUp 的测试类。打包拒绝用例复用变更表并检查无残留 ZIP，SBOM 测试名去除过时编号。Windows `npm.cmd run build:remote` 与 `npm.cmd run test:contracts`（含 Remote 类型检查）通过。

### 跨端验证与安装器第二阶段

- WSL 在仓库测试虚拟环境补装 pytest、在 .tools 使用 Linux Node 22.23.4。指定 PATCHHUB_TEST_CORE=target/linux/debug/patchhub-core（绝对路径）后，`python -m pytest -q -rs apps/decky/backend` 42 通过（230 子测试）；`apps/decky` 下 `npm run typecheck && npm test` 通过 27 项。提交 `d0c0449`。
- WSL `python -m pytest -q -rs scripts .github/ci` 19 通过、5 个 Windows 专项跳过。直接执行 `python scripts/test_package_artifacts.py` 不收集用例，另用 pytest 确认 2 项和 16 子测试通过。Windows `uv run --with pytest python -m pytest -q -rs scripts .github/ci` 18 通过、2 个 POSIX 项跳过、4 个 git init 失败，切换到随 Codex 提供的 Git 2.56 后重跑 .github/ci，9 项通过。提交 `179ed5c`。
- WSL 契约 check 通过。安装器复用 DomainError 并保留 ZipTaskError、ResolveError 导出名；中断恢复仅处理 can_finalize_interrupted_direct 指定的五种状态，移除互斥的二次筛选和从未调用的回调。保留共享缓存锁、游戏锁与丢弃计划校验。

### 最终验证与边界

- `23accf3` 安装器生产代码调整后双平台 Rust 三项和契约 check 通过。原有 Rust 错误名现在指向同一类型，依赖不同类型身份或 Debug 名称的外部 Rust 调用方未验证。WSL 另跑 `pytest apps/decky/backend/test_bridge.py -k real_core_script_and_scan` 通过。
- `9ea0bf1` 合并 ZIP 传输、覆盖安装、本地归档和脚本分页详情测试夹具，净减 72 行。复跑 Windows 与 WSL 的 fmt、Clippy 及工作区测试均通过，汇总分别为 189、191 项通过，各忽略 4 项联网测试。Windows 再跑契约 check 通过。同交接相比，受影响文件的 Rust、Python 和 Flutter 测试声明数均未减少。
- `git archive` 复算基线、交接和代码提交与工作树统计一致。`git diff --check` 通过。对 .github、scripts、crates、apps 做 git grep，未发现 sf9/sf95 审计工具、prepare_with_operation、prepare_legacy、recover_checked_at、install/legacy.rs 等死引用。未改设计、Lua、契约生成物、锁文件和 Core 历史夹具。
- Flutter 缺少 PATCHHUB_EMPTY_CORE 和 PATCHHUB_UPDATE_FIXTURE，跳过 2 项空内置来源和 1 项原生更新夹具测试。本轮未做 Windows 原生窗口、真实站点下载、Steam Deck 真机验收和发布产物构建。未合并、推送或发布。

## 2026-12-12 续推（Codex 第 1 批：Core 订阅源测试夹具去重）

- 只读盘点（`gpt-6.2-sol`，`thread_id: 01a26a12-8b75-7160-a7ab-c60511e6ba50`）评估在不触碰功能、契约与等价断言红线的前提下，全仓剩余可安全削减约 1,100–1,900 行（务实下沿约 6.1 万行）。
- 第 1 批实现（`gpt-6.2-sol`，`thread_id: 01a26a4d-89d3-7960-a3b9-48daded1dc21`）修改 `crates/core` 订阅源测试相关 9 个文件（`test_fixtures.rs`、`http.rs`、`registry.rs`、`store.rs`、`validate.rs`、`adapters/script/tests.rs` 及 `tests/{projection,source_matching,source_update}.rs`），复用 HTTP/回环/索引/规则夹具并将部分等价变体表驱动化，净减 **71 行**（+250 / −321），未改动任何生产代码与对外接口。
- 复算纯代码总行数：历史含生成物口径 **63,239 行**，设计排除契约生成物口径 **62,907 行**（累计净减 **41,690 行**，降幅 **39.86%**）。
- 验证：`pwsh -NoProfile -File scripts/cargo.ps1 fmt --all -- --check`、`clippy -p patchhub-core --all-targets -- -D warnings` 与 `test -p patchhub-core`（143 项通过，0 失败，4 项联网测试按原标记忽略）全部通过；`git diff --check` 通过。已提交（代码 `ce47e88`、文档 `dd77b63`）。

## 2026-12-12 续推（Codex 第 2 批：Core 生产链路去重）

- 实现（`gpt-6.2-sol`，`thread_id: 01a26a58-e112-7f12-8b93-ff2633716a10`，中途因容量满载断流，由主线补齐格式化与 3 处编译收尾）：改动 `crates/core/src/{lib,projection,sources/{matching,store},installer/{store,orchestrator,service,resolve,exe_resolve}}.rs` 共 9 个文件，抽取共享原子落盘原语、合并 ZIP/EXE 选择解析与 `GameInstall -> GameQuery` 复用并收敛重匹配逻辑，`rustfmt` 后净减 **57 行**（+475 / −532）。
- 复算纯代码总行数：历史含生成物口径 **63,182 行**，设计排除契约生成物口径 **62,850 行**（累计净减 **41,747 行**，降幅 **39.91%**）。
- 验证：`pwsh -NoProfile -File scripts/cargo.ps1 fmt --all -- --check`、`clippy --workspace --all-targets -- -D warnings`、`test --workspace` 全绿，`patchhub-contract-gen -- check` 返回 `v5 contracts check: ok`（0 漂移）；`git diff --check` 通过。已提交（代码 `5107e1d`、文档 `2018f67`）。

## 2026-12-12 续推（Codex 第 3 批：安装器与 Protocol 测试夹具去重）

- 实现（`gpt-6.1-terra`，`thread_id: 01a26a86-a96d-7dd1-bccc-feb25066ca59`）：改动 `crates/core/src/installer/acquire.rs`（复用重定向测试请求夹具）与 `crates/protocol/tests/fixtures.rs`（合并响应和事件语料校验循环），`rustfmt` 后净减 **14 行**（+18 / −32），未触碰生产代码与契约生成物。
- 复算纯代码总行数：历史含生成物口径 **63,168 行**，设计排除契约生成物口径 **62,836 行**（累计净减 **41,761 行**，降幅 **39.93%**）。
- 验证：`fmt --all -- --check`、`clippy --workspace --all-targets -- -D warnings`、`test --workspace` 全绿，`patchhub-contract-gen -- check` 0 漂移；`git diff --check` 通过。已提交（代码 `999b209`、文档 `c5fb8bd`）。

## 2026-12-12 续推（Codex 第 4 批：Flutter 测试夹具去重）

- 实现（`gpt-6.1-terra`，`thread_id: 01a26a8c-cc54-7162-a04e-7e1519c26516`）：改动 `apps/windows-flutter/test/{support/test_harness,source_revision_test,installation_state_test}.dart` 共 3 个文件，收敛来源修订与安装状态测试的投影响应构造，净减 **2 行**（+9 / −11），未改动生产代码与任务时序。
- 复算纯代码总行数：历史含生成物口径 **63,166 行**，设计排除契约生成物口径 **62,834 行**（累计净减 **41,763 行**，降幅 **39.93%**）。
- 验证：`flutter analyze --no-pub` 0 issues，`flutter test --no-pub` 234 通过 / 3 跳过 / 0 失败；`git diff --check` 通过。已提交（代码 `4f6d77a`、文档 `d696516`）。

## 2026-12-12 续推（Codex 第 5 批：Decky 转发与夹具去重 & 最终复算）

- 实现（`gpt-6.1-terra`，`thread_id: 01a26a91-54be-7cc3-87a8-0eb6df28cc37`）：改动 `apps/decky/backend/{remote_server,protocol_test_support,test_source_tasks}.py` 共 3 个文件，复用 Remote 来源写入转发与受控桥接测试夹具，净减 **5 行**（+13 / −18），保留名称校验、`refresh=False` 与浏览器回调断言。
- 验证：Decky 前端 `npm.cmd run typecheck && npm.cmd test` **27/27 通过**；WSL 后端在 `PATCHHUB_TEST_CORE` 指向真实 Core 下运行 `pytest`，**42 项（230 子测试）全部通过**；`git diff --check` 通过。
- 最终全仓体量复算（5 批合计再净减 **149 行**）：
  - 历史含生成物口径：**104,929 → 63,161 行**（净减 **41,768 行**，降幅 **39.81%**）；
  - 设计排除契约生成物口径：**104,597 → 62,829 行**（净减 **41,768 行**，降幅 **39.93%**，距 52,500 净减目标尚差 **10,732 行**）；
  - 分模块：`crates/core` 32,659、`apps/windows-flutter` 11,410、`apps/decky` 6,614、`crates/cli` 2,771、`crates/protocol` 2,532、`scripts` 2,333、`apps/remote-web` 1,460、`crates/installer-worker` 1,227、`crates/installer-format` 898、`docs/features` 74、其余 1,183。
- 结论：在严守零功能缩水、零契约漂移（`v5 contracts check: ok`）与不削弱测试安全网的前提下，五批跨模块去重后安全冗余已基本见底。未合并、推送或发布。
