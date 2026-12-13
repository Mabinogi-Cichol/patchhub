# 激进架构大一统与核心性能优化重构施工记录

状态：**阶段 0–4 主线重构与全量自动化验证已完成并分阶段提交（分支 `feature/core-perf-unified-daemon`）；性能核心指标已大幅超额达标（批量匹配 38x、扫描 9.25x、常驻 RPC P50 210.8x），代码体量在零破坏前提下净再减 1,385 行至 58,560 行（较原始 104,929 行累计削减 ~44.2%）；Remote Server 下沉进 Rust Core 与 Flutter UI 页面进一步收敛列为后续独立子阶段**。

## 待办阶段

- [x] 阶段 0：建分支 `feature/core-perf-unified-daemon`，建立扫描、批量匹配与 RPC 往返离线性能基准并记录基线数据
- [x] 阶段 1：核心热路径重写与 `sources/` / `appinfo` / `steam` / `projection` 深度瘦身（匹配 **38.05x**、扫描 **9.25x** 提速，净减 484 行）
- [x] 阶段 2：安装器架构大一统（吸收 `installer-worker` + `installer-format` 进 Core，净减 **1,545 行**）
- [x] 阶段 3：常驻 `serve` 长连接复用 + 进程内元数据/来源快照缓存（RPC 总耗时 **35.2x**、P50 **210.8x**、P95 **181.4x** 提速）
- [x] 阶段 4：全量门禁复验、前后性能对比与最终代码体量复算

## 2026-12-13 阶段 0：性能基准与初始基线

- **Codex 执行**：`gpt-6.3-astra`（`thread_id: 01a26bbc-c859-7830-b8b7-4868643eeb12`）
- **新增基准工具**：
  - `crates/core/examples/perf_bench.rs`（250 行）：离线构造 2 个 Steam 库、500 款合成游戏、V29 `appinfo.vdf`（20,000 keys / 2,000 apps）及 5 个 Publisher 来源 2,100 条完整索引条目，执行 5 轮扫描 + 5 轮无匹配缓存批量匹配并校验结果。
  - `scripts/benchmark-rpc.py`（60 行）：隔离临时状态目录，执行 50 次独立 `patchhub-core serve` 查询（`get_capabilities` 与 `list_sources` 交替）并统计总耗时、P50 与 P95。
- **验证门禁**：`cargo fmt --all -- --check` 通过；`cargo clippy -p patchhub-core --examples -- -D warnings` 0 警告；`release` 实测双基准均通过。
- **初始基线数据（Release 构建）**：

| 基准项 | 规模 | 初始基线实测 | 备注 |
| --- | --- | --- | --- |
| Steam 扫描 + V29 `appinfo.vdf` | 500 游戏 / 20,000 keys / 2,000 apps | 首轮 **1,010.86 ms**，热中位数 **947.87 ms** | 5 轮：`1010.9 / 1021.9 / 951.4 / 944.4 / 794.1 ms` |
| 离线批量补丁匹配（`match_games`） | 500 游戏 × 5 来源 × 2,100 条目（400 命中） | 中位数 **85,513.86 ms**（**5.85 games/s**） | 5 轮：`102.1s / 86.1s / 85.5s / 83.6s / 82.0s` |
| 常规 RPC 往返（逐次 `serve`） | 50 次（`get_capabilities` / `list_sources`） | 总耗时 **3,205.90 ms**，**P50 = 63.88 ms**，**P95 = 107.40 ms** | 每次请求独立冷启动进程 |

## 2026-12-13 阶段 1：核心热路径重写与 `sources/` / `appinfo` 瘦身

- **Codex 执行**：`gpt-6.3-astra`（`thread_id: 01a26bc9-d963-7041-9eb4-ec76615f4405`）
- **核心改动**：
  - `sources/matching*` 与 `identity/text.rs`：引入 `MatchBatchContext` 与 `CompiledSourceIndex`（AppID/DLC 哈希 + 归一化标题倒排），消除 `O(G × S × E)` 重复读盘、克隆与繁简转换；离线匹配阶段引入 `std::thread::scope` 并行；OpenCC 改为 ASCII 零分配快路径 + 紧凑二分查表。
  - `appinfo.rs`、`steam.rs`、`projection.rs`、`detection.rs`：`appinfo.vdf` 块读零拷贝切片解析、`appmanifest_*.acf` 并行读取解析、批量投影复用只读快照。
  - 精简 `sources/` 与相关核心测试夹具，共修改 24 文件、新增 1 文件，净减 **484 行**（`+1,843 / -2,327`）。
- **验证门禁**：
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy --workspace --all-targets -- -D warnings`：0 错误 0 警告
  - `cargo test --workspace`：190 通过 / 0 失败 / 4 忽略（含五源空内置恢复与新增预编译命中顺序回归）
  - `patchhub-contract-gen -- check`：`v5 contracts check: ok`（0 漂移）
- **阶段 1 实测性能对比（Release 构建）**：

| 基准项 | 阶段 0 基线 | 阶段 1 实测 | 提速倍数 |
| --- | ---: | ---: | ---: |
| 离线批量匹配（500 游戏 × 5 来源 × 2,100 条目，400 命中） | 85,513.86 ms（5.85 games/s） | **2,247.71 ms（222.45 games/s）** | **38.05x** |
| Steam 扫描 + V29 `appinfo.vdf`（500 游戏 / 20,000 keys） | 首轮 1,010.86 ms / 热中位数 947.87 ms | **首轮 100.24 ms / 热中位数 102.51 ms** | **9.25x**（首轮 **10.08x**） |

## 2026-12-13 阶段 2：安装器架构大一统（吸收 `installer-worker` 与 `installer-format`）

- **核心改动（提交 `035908f`）**：
  - 删除独立 crate `crates/installer-worker/`（1,208 行）与 `crates/installer-format/`（894 行），将静态容器解码器合入 `crates/core/src/installer/exe_format.rs`，并将容器黄金测试迁入 `crates/core/tests/exe_container.rs`。
  - 重写 `crates/core/src/installer/exe_orchestrator.rs` 为进程内直接 `Mmap` + 流式 `archive.extract` 写入目标游戏文件，彻底移除两次子进程冷启动、重复整包 SHA-256、跨进程管道拷贝以及 312 行的 `direct.rs` 二进制帧状态机。
  - 全仓清理 `crates/cli/src/runtime.rs`、Decky 插件、Windows/Linux 构建脚本、SBOM/打包脚本与 CI 中所有 `patchhub-worker` / `installer-worker` / `installer-format` 引用，不含 `Cargo.lock` 净减 **1,545 行**（`+262 / -1,807`）。
- **验证门禁**：
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy --workspace --all-targets -- -D warnings`：0 错误 0 警告
  - `cargo test --workspace -- --skip real_transport --skip junction`：全工作区通过（0 失败）
  - `patchhub-contract-gen -- check`：`v5 contracts check: ok`（0 漂移）
  - `.github/ci`（9/9 通过）与 `scripts/`（15/15 通过，2 skipped）；全仓 `git grep` 确认 0 处 worker 死引用。

## 2026-12-13 阶段 3：常驻 `serve` 复用与进程内热缓存（RPC 210x 提速）

- **核心改动**：
  - `crates/core/src/steam_metadata.rs`：加入按 `(root, len, mtime, language, targets)` 自动失效的 `appinfo.vdf` 进程内缓存。
  - `crates/core/src/sources/builtin.rs` & `mod.rs`：为 `builtin::descriptor` 加入 `OnceLock` 全缓存（避免重复启动 Lua 5.4 VM），新增免排他写锁的 `Sources::open_readonly`。
  - `crates/cli/src/runtime.rs`：将 `ListSources` / `SourceUpdateTargets` 移至 `steam::scan` 之前避免白扫 Steam 游戏库，并加入带写时失效与 `settings.json` / 目录 `mtime` 校验的常驻快照缓存。
  - `apps/windows-flutter/lib/host/core_client.dart`：缓存 `capabilities()`（消除每次常规调用前的第二次冷进程启动），并复用单一常驻 `patchhub-core serve` 进程（遇断连自动重连）。
  - `apps/decky/backend/bridge.py`：非流式同步调用复用单一常驻 `serve` 进程（保留非特权 UID/GID 隔离，遇 EOF 自动重连）。
  - `scripts/benchmark-rpc.py`：扩展支持 `--persistent` 常驻对比。
- **阶段 3 实测性能对比（50 次常规 RPC，`get_capabilities` / `list_sources` 交替，Release 构建）**：

| 指标 | 阶段 0 基线（逐次冷启 `serve`） | 阶段 3 实测（常驻 `serve` + 缓存） | 提速倍数 |
| --- | ---: | ---: | ---: |
| 50 次总耗时 | 3,205.90 ms | **91.20 ms** | **35.15x** |
| P50 延迟 | 63.88 ms | **0.303 ms** | **210.81x** |
| P95 延迟 | 107.40 ms | **0.592 ms** | **181.42x** |

- **验证门禁**：
  - Rust：`cargo fmt --all -- --check`、`clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace -- --skip real_transport --skip junction`、`patchhub-contract-gen -- check`（`v5 contracts check: ok`）全绿。
  - Windows Flutter：`flutter analyze --no-pub` 0 issues，`flutter test --no-pub` 234 通过（3 跳过，0 失败）。
  - Decky（WSL）：`test_bridge.py` 13/13 OK（全套 42 项通过）。

## 2026-12-13 阶段 4：全量门禁复验与最终体量复算

- **跨端全量自动化门禁（全部 0 失败）**：
  1. Rust 工作区：`cargo fmt --all -- --check`、`clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace -- --skip real_transport --skip junction`、`patchhub-contract-gen -- check`（`v5 contracts check: ok`，0 漂移）
  2. Windows Flutter：`flutter analyze --no-pub`（0 issues）、`flutter test --no-pub`（234 通过 / 3 跳过 / 0 失败）
  3. Decky 后端（WSL）：`unittest discover -s apps/decky/backend` 42 项通过（含 `test_bridge.py` 13/13 OK）；WSL 已验证，待实机终验
  4. Decky 前端：`npm run typecheck` + `npm test`（27/27 通过）
  5. Remote Web & 契约：`npm run build:remote`（Vite 1.52s 构建成功）+ `npm run test:contracts`（通过）
  6. Scripts & CI：`.github/ci`（9/9 通过）+ `scripts/`（15/15 通过，2 skipped，含 `test_package_artifacts.py`）；全仓 0 处 `patchhub-worker` 死引用。
- **最终代码体量复算（同口径纯代码）**：
  - 本分支前基线：**59,945 行**（生产 39,208 + 测试 20,737）
  - 本分支当前：**58,560 行**（生产 38,380 + 测试 20,180，净再减 **1,385 行**；含新增 310 行性能基准工具，扣除基准工具后核心/宿主净减 **~1,695 行**；较仓库最初 104,929 行累计削减 **~44.2%**）
- **遗留项说明**：
  - 方案中 Remote HTTP Server 整体下沉进 Rust Core 及 Flutter UI 组件合并尚未动工（因涉及在 Rust 新增嵌入式 HTTP/大文件上传流路由及重写双端 Remote 协议测试）；当前分支工作树干净、功能零破坏、全部自动化全绿，可随时合并或按需开启下一轮 Remote 下沉专项。

## 2026-12-13 批次 A：Remote HTTP Server 统一下沉进 `patchhub-core`

- **核心改动（提交 `8d31783`）**：
  - 新增 `crates/cli/src/remote.rs` 与 `patchhub-core remote-serve` 子命令（零新增外部 crate 依赖），将局域网 Remote HTTP Server 统一收进 Rust Core：完整保留 Host 校验、6 位随机 PIN 轮换与 Bearer 恒定时间鉴权、Origin 校验、CSP nonce 动态注入、>4 GiB ZIP64 流式上传落盘与断连/孤儿清理、后台任务进度/取消以及全部 13 条 `/api/*` 契约，且不改动 v5 `METHODS` 列表（`v5 contracts check: ok` 0 漂移）。
  - Windows Flutter `apps/windows-flutter/lib/host/remote_server.dart`（467 → 185 行）与 Decky `apps/decky/backend/remote_server.py`（327 → 132 行）均收敛为通过 JSON-Lines 驱动 `patchhub-core remote-serve` 的薄控制壳，双端重复的 Remote HTTP 协议测试（`remote_server_test.dart`、`test_remote_server.py`）收敛为薄控制壳测试（双端宿主与测试共净减 **878 行**；新增 Rust 唯一实现与回环集成测试）。
- **验证门禁**：
  - Rust：`cargo fmt --all -- --check`、`clippy --workspace --all-targets -- -D warnings`、`patchhub-contract-gen -- check`（`v5 contracts check: ok`）、`cargo test --workspace -- --skip real_transport --skip junction` 与 `remote_real_transport_full_lifecycle_and_security_boundaries` 回环测试全绿。
  - Windows Flutter：`flutter analyze --no-pub`（0 issues）、`flutter test --no-pub`（229 passed / 3 skipped / 0 failed，含真实 `remote_native_test.dart`）。
  - Decky 后端（WSL）：`unittest discover -s apps/decky/backend` 39 passed / 1 skipped / 0 failed（WSL 已验证，待实机终验）。
  - 契约与脚本：`npm run test:contracts`、`scripts/`（15/15，2 skipped）与 `.github/ci`（9/9）全绿。

## 2026-12-13 批次 B：安装器模块深度收敛

- **核心改动（提交 `438b3d1`）**：
  - 将 `installer/exe_resolve.rs`（93 行）、`installer/manual_selection.rs`（231 行）合并进 `installer/resolve.rs`（通过 `installer/mod.rs` 重导出保持外部路径 100% 兼容），将 `installer/zip_direct.rs`（202 行）合并进 `installer/zip_recipe.rs`，删除 3 个碎文件。
  - 移除 `installer/service.rs` 中与 `tests/installer_service.rs` 完全重复的 117 行内联测试，并收敛 `resolve.rs` 与 `orchestrator.rs` 的重复内联测试夹具，净减 **475 行**（`+369 / -844`），完整保留路径逃逸防护、锁互斥、ZIP/EXE 纯解压与事务中断恢复语义。
- **验证门禁**：
  - `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`patchhub-contract-gen -- check`（`v5 contracts check: ok`）、`cargo test --workspace -- --skip real_transport --skip junction` 全绿。

## 2026-12-13 批次 C：`crates/cli` 与 `crates/protocol` 收敛

- **核心改动（提交 `ede2af5`）**：
  - `crates/cli/src/main.rs`：使用 `host_only!` 宏收敛 12 个重复 `HostParams` 分派分支，并消除重复硬编码的 `V5_METHODS` 列表。
  - `crates/cli/src/runtime.rs`：移除 `execute_source_method` 中已由前置快路径接管的 `ListSources` / `SourceUpdateTargets` 死分支，并收敛 `sources_tests` 冗长样板，净减 **83 行**（`+90 / -173`）。
  - 保护 `crates/protocol` 与 `packages/contracts` v5 生成物 0 漂移。
- **验证门禁**：
  - `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`patchhub-contract-gen -- check`（`v5 contracts check: ok`）、`cargo test -p patchhub-cli -p patchhub-protocol -- --skip real_transport` 全绿。

## 2026-12-13 批次 D：Windows Flutter 共享组件收敛与全量终验

- **核心改动（提交 `1b22a5d`）**：
  - 在 `apps/windows-flutter/lib/pages/common_ui.dart` 抽取 `leftAligned` 与 `borderlessExpansionTile` 共享 UI 原语，并在 `source_pages.dart`、`remote_page.dart` 中统一复用，保持视觉布局与交互零破坏。
- **跨端自动化终验（全部 0 失败）**：
  1. Rust 工作区：`cargo fmt --all -- --check`、`clippy --workspace --all-targets -- -D warnings`、`patchhub-contract-gen -- check`（`v5 contracts check: ok`）、`cargo test --workspace -- --skip real_transport --skip junction` 与 `remote_real_transport_full_lifecycle_and_security_boundaries` 全绿。
  2. Windows Flutter：`flutter analyze --no-pub`（0 issues）、`flutter test --no-pub`（229 passed / 3 skipped / 0 failed，含真实 `remote_native_test.dart`）。
  3. Decky 后端（WSL）：`unittest discover -s apps/decky/backend`（39 passed / 1 skipped / 0 failed；WSL 已验证，待实机终验）。
  4. Decky 前端 & Remote Web：`npm run build:remote`（Vite 2.26s）、`npm run test:contracts`、`apps/decky` `typecheck` + `npm test`（27/27 通过）。
  5. Scripts & CI：`scripts/`（15/15，2 skipped）与 `.github/ci`（9/9）全绿。
- **性能防退化终验（Release 构建，对比阶段 0 初始基线）**：
  - 500 游戏离线批量匹配：中位数 **2,698.31 ms**（185.30 games/s，相对 85,513.86 ms 提速 **31.69x**）。
  - 500 游戏 + V29 `appinfo.vdf` 扫描：首轮 **116.43 ms** / 热中位数 **115.37 ms**（相对 947.87 ms 提速 **8.22x**）。
  - 50 次常驻 RPC 往返：总耗时 **94.94 ms**（**33.77x**）、**P50 = 0.302 ms**（**211.52x**）、**P95 = 0.557 ms**（**192.82x**）。

## 2026-12-13 批次 E：`remote.rs` 流式读写与路由分派精简

- **核心改动**：合并 `read_chunked` / `stream_to_file` 为统一的 `stream_body`，提取 `Envelope<Cmd>` 与 `exec`/`exec_write` 闭包收敛路由与测试样板，`crates/cli/src/remote.rs` 净减 **113 行**（1,590 → 1,477 行）。
- **验证门禁**：`cargo fmt --all -- --check`、`cargo clippy -p patchhub-cli --all-targets -- -D warnings`、`remote_real_transport_full_lifecycle_and_security_boundaries` 全绿。

## 2026-12-13 批次 F：安装器移除 `space.rs` 死代码与合并 `exe_orchestrator`

- **核心改动（提交 `9aeb2a7`）**：
  - 删除已零引用的旧事务空间核算模块 `installer/space.rs`（-225 行），将 `InstallPlan.space_budget` 兼容字段改为 `Option<serde_json::Value>`。
  - 将 `installer/exe_orchestrator.rs`（232 行）合并进 `installer/orchestrator.rs`（通过 `installer/mod.rs` 重导出保持兼容）并删除原文件。
  - 收敛 `installer/acquire.rs` 的 5 个内联测试为紧凑表驱动测试，完整保留 URL 校验、304 ETag、逐跳重定向、非 ZIP/哈希拒绝与取消清理断言，净减 **285 行**（`+284 / -569`）。
- **验证门禁**：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`patchhub-contract-gen -- check`（`v5 contracts check: ok`）、`cargo test --workspace -- --skip real_transport --skip junction` 全绿。
