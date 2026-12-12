# 激进架构大一统与核心性能优化重构施工记录

状态：**阶段 2 已完成并提交，正在推进阶段 3（常驻 Daemon、Remote 下沉与双端宿主薄化）**。

## 待办阶段

- [x] 阶段 0：建分支 `feature/core-perf-unified-daemon`，建立扫描、批量匹配与 RPC 往返离线性能基准并记录基线数据
- [x] 阶段 1：核心热路径重写与 `sources/` / `appinfo` / `steam` / `projection` 深度瘦身（匹配 **38.05x**、扫描 **9.25x** 提速，净减 484 行）
- [x] 阶段 2：安装器架构大一统（吸收 `installer-worker` + `installer-format` 进 Core，净减 **1,545 行**）
- [ ] 阶段 3：常驻 Daemon + Remote Server 下沉进 Rust Core + `protocol`/`cli` 与双端宿主薄化（净减 ~8k–10k 行）
- [ ] 阶段 4：Windows Flutter UI / Model 收敛、前后性能基准对比、代码体量复算与双平台全量门禁验收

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
