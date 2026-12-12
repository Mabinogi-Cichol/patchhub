# 激进架构大一统与核心性能优化重构施工记录

状态：**待实现**（激进版设计文档已更新，等待用户确认后建分支 `feature/core-perf-unified-daemon` 并进入阶段 0 基准采集与施工）。

## 待办阶段

- [ ] 阶段 0：建分支 `feature/core-perf-unified-daemon`，建立扫描、批量匹配与 RPC 往返离线性能基准并记录基线数据
- [ ] 阶段 1：核心热路径重写与 `sources/` / `appinfo` / `steam` / `projection` 深度瘦身（目标 10x–50x 提速，净减 ~8k–10k 行）
- [ ] 阶段 2：安装器架构大一统（吸收 `installer-worker` + `installer-format` 进 Core，20+ 碎模块收敛为 6 模块，净减 ~4.5k–5.5k 行）
- [ ] 阶段 3：常驻 Daemon + Remote Server 下沉进 Rust Core + `protocol`/`cli` 与双端宿主薄化（净减 ~8k–10k 行）
- [ ] 阶段 4：Windows Flutter UI / Model 收敛、前后性能基准对比、代码体量复算与双平台全量门禁验收
