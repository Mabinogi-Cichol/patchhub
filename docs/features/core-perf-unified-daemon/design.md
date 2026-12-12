# 激进架构大一统与核心性能优化重构设计文档

## 1. 目标与激进瘦身总账本

仓库在 `feature/codebase-halving` 后纯代码为 **~59,945 行**（生产 **39,208 行** + 测试 **20,737 行**；含历史全部扩展名口径 **63,161 行**）。普通局部去重空间已见底，本方案通过**激进的架构大一统重构**，同时实现两个硬目标：

1. **代码体量再激进削减 ~40%–48%（~60k → ~31k–36k 行，净再减 ~23,000–29,000 行）**：较最初 104,929 行累计削减 **~66%–70%**。
2. **本地核心热路径性能提升 10x–50x**：覆盖批量补丁匹配、Steam 扫描与 `appinfo.vdf` 解析、客户端常驻 RPC 往返，以及进程内零帧拷贝解压。

### 逐模块削减账本

| 架构杠杆 | 当前体量 | 架构重构动作 | 预计净减 | 性能收益 |
| --- | ---: | --- | ---: | --- |
| **1. 安装器大一统**（`install.rs` + `installer/` + `installer-worker` + `installer-format`） | 11,491 | 取消独立 `patchhub-worker` 子进程与二进制帧协议，吸收进 `crates/core` 进程内受限执行；20 个碎模块收敛为 5–6 个高内聚模块 | **-4,500 ~ -5,500** | 消除跨进程帧序列化/拷贝，解压吞吐 **2x–5x** |
| **2. 常驻 Daemon + Remote 下沉**（`decky/backend` + `windows-flutter/lib/host` + 对应测试） | ~7,200 | `patchhub-core` 内置常驻长连接服务与唯一一份 Rust Remote HTTP Server；Decky Python 后端薄化为 <800 行纯代理；Flutter 宿主层薄化 | **-5,000 ~ -6,500** | 消除每次 RPC 冷启进程，延迟 **20x–100x** |
| **3. 订阅源引擎重写**（`crates/core/src/sources/`） | 11,283 | 预编译内存倒排索引 + 批量并行匹配 + 合并 `canonical`/`validate`/`identity` 重复层 + 收敛 `registry`/`store`/`index` 与重叠内联测试 | **-5,500 ~ -6,500** | 500 游戏离线批量匹配 **20x–50x** |
| **4. 协议与 CLI 收敛**（`crates/protocol` + `crates/cli`） | 5,176 | 宏/泛型统一 RPC 分派与序列化样板；将 2,134 行手写 JSON 单测收敛为精简表驱动 + 端到端测试 | **-3,000 ~ -3,500** | 减少协议中间层分配与编解码开销 |
| **5. 扫描/投影/测试层收敛**（`appinfo.rs` + `steam.rs` + `projection.rs` + `detection.rs` + `core/tests`） | ~6,200 | `appinfo.vdf` 块读零拷贝切片重写；`appmanifest` 并行读取；进程内元数据缓存；合并集成测试重复夹具 | **-2,500 ~ -3,500** | 冷扫描 **5x–15x** / 热扫描 **20x–50x** |
| **6. Windows Flutter UI/Model 收敛**（`apps/windows-flutter/lib` + `test` 剩余部分） | ~8,800 | 合并页面重复状态卡片/列表/对话框组件与 `app_model` 冗余状态，压缩重复 UI 渲染测试 | **-2,500 ~ -3,500** | 减少重建与状态同步开销 |
| **合计** | **~59,945** | **目标压至 ~31,000 – 36,000 行** | **-23,000 ~ -29,000** | **核心链路 10x–50x 提速** |

## 2. 红线与不变约束（“不弄坏任何东西”）

1. **用户功能 100% 完整保留**：
   - Windows Flutter 客户端（游戏库、海报墙、来源管理、补丁安装/取消/回滚、下载缓存与备份清理、自更新、Remote 局域网服务）。
   - Steam Deck Decky 插件（原生 UI、非特权用户隔离运行、自更新、Remote 局域网服务、终端安装脚本）。
   - Remote Web（`apps/remote-web` 对外 `/api/*` 契约、Host 校验、6 位 PIN/Bearer 鉴权、CSP nonce 注入、>4 GiB ZIP64 上传与孤儿清理 100% 兼容）。
   - 5 个内置 Lua 订阅源及“清空内置后仅凭仓库 Lua 恢复”能力；Rust Core 不硬编码任何站点/来源 ID/AppID 行为。
   - ZIP/EXE 单一纯解压安装语义、路径逃逸防护、共享锁与游戏锁、事务日志与中断自动恢复 100% 保留。
2. **协议与打包联动同步**：
   - 保留 `patchhub-protocol` v5 对外业务方法语义兼容（原有 `serve` 单次管道模式保留，新增常驻长连接与 `remote_*` 控制方法）。
   - 取消 `patchhub-worker` 独立二进制后，同步更新 `Cargo.toml` workspace、打包脚本（`scripts/package-artifacts.py`、`build-*.ps1`、`build-linux.sh`）、SBOM、安装脚本与 CI 配置，确保双端安装包与自更新链路零残留死引用。
3. **测试安全网不裸删**：
   - 每一处测试削减必须满足：对应已取消的跨进程/重复宿主层，或通过表驱动/共享夹具保留等价核心断言；核心业务、安全边界（路径逃逸、锁互斥、PIN 鉴权、中断恢复、5 源空内置恢复）保持高覆盖。

## 3. 分阶段实施方案

### 阶段 0：建立离线性能基准与基线锁死
- 从 `main` 创建分支 `feature/core-perf-unified-daemon`。
- 建立三条离线可复现基准并记录基线数据到 `progress.md`：
  1. **扫描基准**：500 游戏库 + 合成 `appinfo.vdf`（数万 key / 数千 app）。
  2. **批量匹配基准**：500 游戏 × 5 来源 × 2,000+ 索引条目（含中英繁简与 DLC）。
  3. **RPC 往返基准**：连续 50 次常规查询调用。

### 阶段 1：核心热路径重写与 `sources/` / `appinfo` 瘦身（目标提速 10x–50x，净减 ~8,000–10,000 行）
1. **批量匹配引擎重写（`crates/core/src/sources/`）**：
   - 引入 `MatchBatchContext` 与 `CompiledSourceIndex`（`by_appid` 哈希表 + 归一化标题/别名倒排索引），每个来源索引单次加载、单次编译，消除循环内重复读盘、重复 `SourceDetail::clone()` 与重复文本归一化。
   - 离线匹配阶段使用 `std::thread::scope` 并行执行，保持输出顺序、取消标志与进度语义一致。
   - `identity/text.rs` 的 OpenCC 改为紧凑排序数组查表 + 纯 ASCII 零分配快路径。
   - 合并 `canonical.rs` / `validate.rs` / `identity/` 重复逻辑，合并 `registry.rs` / `store.rs` / `index.rs` 冗余封装，并清理与 `crates/core/tests/` 重叠的 `sources/` 内联测试。
2. **扫描与 `appinfo.vdf` 重写（`appinfo.rs`, `steam.rs`, `projection.rs`, `detection.rs`）**：
   - `appinfo.rs` 改用块读 + 零拷贝切片切分 key table（消除数百万次单字节 `read_exact`），大幅缩短解析器代码。
   - `steam::scan` 使用 `std::thread::scope` 并行读取解析 `appmanifest_*.acf`，确定性排序输出。
   - `projection.rs` 批量投影一次性加载公共快照，消除重复读盘与冗余包装。

### 阶段 2：安装器架构大一统（取消独立 Worker 子进程，净减 ~4,500–5,500 行）
1. **吸收 `installer-worker` 与 `installer-format` 进 `crates/core`**：
   - 移除独立的 `crates/installer-worker` 可执行文件、跨进程二进制帧协议与 `WorkerRuntime` 进程管理代码。
   - 将受限 ZIP/EXE 纯解压引擎（保留全部路径安全、边界限制、SHA-256 校验与 ZIP64 支持）直接内嵌到 `crates/core/src/installer/`，进程内零拷贝直连解压与进度回调。
2. **收敛 `install.rs` + `installer/` 20 个碎模块**：
   - 合并 `install.rs`、`requests.rs`、`outcome.rs`、`resolve.rs`、`exe_resolve.rs`、`direct.rs`、`zip_recipe.rs`、`orchestrator.rs`、`service.rs`、`backup.rs`、`store.rs`、`cache.rs`、`cache_lock.rs`、`acquire.rs` 等 20+ 文件为 6 个高内聚模块：`model.rs`、`acquire.rs`（下载与缓存/锁）、`extract.rs`（ZIP/EXE 统一纯解压）、`tx.rs`（事务写入/回滚/中断恢复）、`service.rs`（统一入口）、`tests.rs`（精简表驱动测试）。
3. **打包与 CI 联动清理**：
   - 移除 `Cargo.toml`、构建脚本、`scripts/package-artifacts.py`、`apps/decky/backend/bridge.py`、Windows 安装脚本与测试中对 `patchhub-worker` 二进制的构建与打包引用。

### 阶段 3：统一常驻 Daemon + Remote Server 下沉 + 双端宿主薄化（净减 ~8,000–10,000 行）
1. **`patchhub-core` 常驻长连接模式 + `crates/protocol` / `crates/cli` 收敛**：
   - 新增常驻双工 JSON-Lines 会话模式（支持并发只读、受控写互斥、按 `request_id` 取消、进程内缓存 `capabilities` / `appinfo` / `CompiledSourceIndex`）；保留原 `serve` 单次模式兼容。
   - 用统一宏与泛型分派重构 `crates/protocol` 与 `crates/cli/src/runtime.rs`，将 2,134 行冗长 CLI 测试收敛为精简表驱动与跨进程冒烟套件。
2. **Remote HTTP Server 整体下沉进 Rust Core**：
   - 在 Rust Core/CLI 中实现唯一一份轻量嵌入式 HTTP Remote Server（严格复刻 Host 校验、6 位 PIN/Bearer 恒定时间鉴权、CSP nonce 注入、>4 GiB 流式上传落盘与孤儿清理、`/api/*` 同进程直调 Core），通过 `remote_status` / `remote_start` / `remote_stop` 控制。
3. **双端宿主彻底薄化**：
   - **Decky（`apps/decky/backend/`）**：`bridge.py` 复用单一常驻 `patchhub-core` 进程（保留非特权 UID/GID 隔离）；删除独立 `remote_server.py`（收敛为薄转发）、精简 `source_service.py` / `protocol_validation.py` 及对应重复 mock 测试，后端总行数压至 **<800 行**。
   - **Windows Flutter（`apps/windows-flutter/lib/host/`）**：合并 `core_client.dart` + `core_task.dart` 为常驻连接客户端（消除每次调用前的重复 `get_capabilities` 冷启动）；`remote_server.dart` 压至 <60 行薄状态壳；删除重复的 `wire_schema.dart` 与重复 Remote HTTP 协议测试。

### 阶段 4：Windows Flutter UI / Model 收敛与全量验收（净减 ~2,500–3,500 行）
1. **Flutter 页面与模型收敛**：抽取 `library_page.dart`、`patch_management_page.dart`、`source_pages.dart`、`install_dialog.dart`、`library_overview.dart` 的共享组件与布局原语，精简 `app_model.dart` 与重复渲染测试。
2. **全量验证与前后对比**：
   - 运行阶段 0 的三条基准测试，对比输出实测提速倍数并记入 `progress.md`。
   - 复算全仓纯代码行数（含分模块明细）。
   - 执行全量自动化门禁：
     - Windows + WSL Linux：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`patchhub-contract-gen -- check`
     - Windows Flutter：`flutter analyze`、`flutter test`
     - Decky（WSL 闭环）：`pytest apps/decky/backend`、`npm run typecheck && npm test`、`python3 scripts/test_package_artifacts.py`
     - Remote Web：`npm run build:remote`、`npm run test:contracts`
     - Scripts & CI：`pytest scripts .github/ci`

## 4. 验收标准

1. **体量目标**：全仓纯代码从 ~59,945 行压降至 **~31,000 – 36,000 行**（本轮净再减 **23,000–29,000 行**，较初始 104,929 行累计减幅 **~66%–70%**）。
2. **性能目标**：同口径基准实测——离线批量匹配提速 **≥20x**、常驻热扫描提速 **≥20x**（冷扫描 **≥5x**）、常规 RPC 往返延迟降低 **≥20x**。
3. **零破坏目标**：上述全部双平台自动化测试、契约检查、打包产物核验 100% 通过，全仓无 `patchhub-worker` 或旧宿主接口残留死引用。
