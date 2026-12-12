# 激进架构大一统与核心性能优化重构施工记录

状态：**阶段 0 已完成并锁定基线，准备进入阶段 1（核心热路径重写与 `sources/` / `appinfo` 瘦身）**。

## 待办阶段

- [x] 阶段 0：建分支 `feature/core-perf-unified-daemon`，建立扫描、批量匹配与 RPC 往返离线性能基准并记录基线数据
- [ ] 阶段 1：核心热路径重写与 `sources/` / `appinfo` / `steam` / `projection` 深度瘦身（目标 10x–50x 提速，净减 ~8k–10k 行）
- [ ] 阶段 2：安装器架构大一统（吸收 `installer-worker` + `installer-format` 进 Core，20+ 碎模块收敛为 6 模块，净减 ~4.5k–5.5k 行）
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
