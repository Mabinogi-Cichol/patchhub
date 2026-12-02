# Core 能力与安装状态同步进展

**状态：设计已确认，P1–P4 生产实现与验收待完成。**

- [全仓库架构调研与迁移复盘](architecture-review.md)
- [Remote 安装专项调研](research.md)
- [设计](design.md)

## 2026-12-02 · 调研基线与复现

- 核对根目录 `AGENTS.md` 和目标目录适用规则。基线 `main` 为 `9c3c445`（`merge: 合并 Remote 网页 Vue 重构`），工作区起始干净。已从该基线创建 `feature/core-capability-state-sync`。
- 追踪 Windows Flutter、Decky、Remote Web、CLI v5、Core 投影与安装日志，定位本地包投影缺口及 Decky 原生会话的刷新缺口。
- 使用真实 Windows CLI 与临时的双 Steam 库、合成 AppID 和 ZIP，验证任务返回 `completed`，日志为 `committed`，同 AppID 的另一库文件未改动。移除暂存 ZIP 后，在新 CLI 进程中再次读取日志、定向投影与全量扫描，目标行始终为 `no_match`、0 个可安装补丁、`discovery=pending`。
- 用临时 RPC 快照调用实际 Decky `createManagerSession`、`createTaskController`。同会话第二次打开没有重读，手动刷新读回新记录。未知已完成任务不进前台，运行中的 Remote 形状快照被 `resume` 误接管并请求取消。验证未连接宿主设备。

## 2026-12-02 · 定向验证

| 范围 | 命令与结果 |
| --- | --- |
| 本地安装与 CLI | `cargo test --offline -p patchhub-core -p patchhub-cli local_archive`，4 通过、2 个带外部输入的测试默认跳过。再指定仓库已有的 `target/debug/patchhub-worker.exe` 为 `PATCHHUB_TEST_WORKER`，运行 `cargo test --offline -p patchhub-core --lib local_archive_exe_installs_static_golden_members -- --ignored`，合成 EXE 通过。要求用户归档路径的生产探针维持跳过 |
| Core 投影与历史异常 | `cargo test --offline -p patchhub-core --test projection`，18 通过。分别以 `cargo test --offline -p patchhub-core --lib` 执行 `production_recovery_keeps_legacy_backups_and_latest_direct_files_read_only` 和 `unavailable_history_does_not_stop_remaining_members_or_change_success`，各 1 通过 |
| Windows 宿主和原生流程 | 在 `apps/windows-flutter` 运行 `flutter --no-version-check test --no-pub test/remote_server_test.dart test/installation_flow_test.dart test/recovery_flow_test.dart`，24 通过。HTTP、安装及恢复测试使用夹具，未拉起原生窗口 |
| Decky TS | `node --experimental-strip-types --test apps/decky/tests/session.test.ts apps/decky/tests/install.test.ts`，32 通过，覆盖重挂载缓存、定向刷新和终态文案 |
| Decky Python | 系统 Python 起初缺 `aiohttp`。切换到仓库缓存依赖的纯 Python 路径，从 `apps/decky/backend` 执行 `python -m unittest -v test_remote_server test_install_pipeline`，18 通过、1 个 Linux 网卡探测跳过。HTTP 使用 Windows 回环，Core 边界为替身 |
| 定向隔离复现 | Python 临时脚本调用刚从当前源码构建的 `target/debug/patchhub-core.exe serve` 与 `serve-task`，通过。另以 `node --experimental-strip-types --input-type=module` 运行上述两个 TS 控制器探针，通过。脚本通过 stdin 执行，产生的测试库和上传使用临时目录 |

## 2026-12-02 · 设计复核

- 用 `overengineering-review` 按当前生产基线检查成功、取消、恢复、重开与并发读取。第一阶段用现有持久事务提供本地完成记录，避免为展示状态重新散列上传包或逐文件验证。当前文件检测和来源归属继续各自使用已有证据。
- 选用 Windows 现有模型刷新和 Decky 单一内存版本。Decky 会话可见时读版本，变化后复用现有快照读取，新状态无需额外存储、事件总线或跨端任务框架。安装所有权只补到已有 Decky 任务元数据。
- 第二阶段使用现有投影入口与恢复规则下沉，优先移除已有重复规则。来源调度在对照测试明确差异后推进。来源失败时的会话缓存继续由客户端持有。
- `git diff --check` 与 Markdown 本地链接、锚点、代码围栏和图类型检查通过。Git 检查确认差异仅包含本功能三份文档与索引。Mermaid 图通过结构检查。
- 实机页面、真实 Steam 库、局域网设备联动与真实订阅源均待验收。设计待用户确认，生产实现待实现。

## 2026-12-02 · 扩展为全仓库调研与复盘

- 使用三个只读子 Agent 按 Core/协议、平台生命周期、迁移与交付收集独立证据。后两路在给出部分发现后受运行用量限制中断，主 Agent 补查相应的当前宿主源码、Git 历史、历史验收记录与实际 CI 路径。
- 新增 `architecture-review.md`。盘点 12 条面向用户或生产运行的能力、数据权威和身份键，对照 8 个历史阶段。将范围划为 P1 安装状态、P2 来源一致性及重复规则、P3 Core 业务编排。WebView/CEF、UAC/Loader、应用更新执行、LAN 安全、平台图像和缓存交互等已有边界继续保留。
- 在真实 Decky `createManagerSession` 上以合成 RPC 回包复现两处基线行为。脚本保存将设置修订推进到 3，迟到的修订 2 投影恢复原候选并回退视图修订。完成任务的第一次来源摘要读取失败后，再轮询同一终态仍只有一次摘要调用，也没有请求受影响行投影。两次探针通过 stdin 运行，未使用真实来源。
- 用同一 Decky 模块复现游戏缓存清理入口的状态时序。闭包在 `session.work` 内调用 `session.refresh` 时未读快照。该工作结束后再调用，读计数才从 1 变为 2。实际页面调用位置已核对，探针未创建或删除真实游戏缓存。
- 针对扩大的设计使用 `overengineering-review` 复核。设置版本用于约束来源结果，安装版本留在 Decky 宿主。任务结束与读取追上分别表示。优先复用既有轮询、真正需要的版本及 Core 字段。投影与发布回填移动分阶段提交，依据现有调用链和可观测场景验收。

### 扩大后的本地检查

| 范围 | 命令与结果 |
| --- | --- |
| Core Steam、来源、缓存与终态 | `cargo test --offline --locked --no-fail-fast -p patchhub-core`，选取 `--test steam_scan`、`steam_artwork`、`localized_game_names`、`script_source_import`、`source_snapshot`、`source_matching`、`source_data_v2`、`cache`、`outcome` 九个集成套件。合计 85 项通过。默认沙箱拒绝 5 个临时 junction 夹具创建，隔离重跑这 5 项均通过 |
| 契约与交付路径 | `cargo run --offline --locked -p patchhub-contract-gen -- check`、`npm run test:contracts`、`python scripts/project_version.py --check` 通过。`python -m unittest discover -s .github/ci -p 'test_*.py' -v` 9 项通过 |
| Windows Flutter | `flutter --no-version-check test --no-pub test/wire_contract_test.dart test/source_model_test.dart test/steam_artwork_test.dart test/app_lifecycle_test.dart test/app_update_test.dart test/settings_page_test.dart`，170 通过、1 失败。失败用例单跑也在首次点击「查看全部游戏」失败，尚未进入缓存清理。临时副本先用 `tester.runAsync(model.initialize)` 等待含 Remote 暂存检查的 AppModel 初始化，单项通过。临时副本已删除，仓库原用例仍保留 |
| Decky TS | `node --experimental-strip-types --test apps/decky/tests/{cache,app-update,game-artwork,task-controller,source-cards}.test.ts` 所列五个文件，实测 32 通过 |
| Decky Python | 从 `apps/decky/backend` 用缓存纯 Python 依赖执行 `python -m unittest -v test_scheduler test_source_service test_task_history test_app_update test_app_update_process test_cache_cleanup test_backup_cleanup test_state_host test_scan_projection`，57 通过、3 个平台权限/进程环境条件跳过 |
| Remote Vue | 用现有 Chrome 执行 `npm -w @patchhub/remote-web run test`，生产构建及 1 项桌面/手机尺寸的模拟 HTTP 端到端测试通过 |

本轮证据来自当前源码、历史记录、隔离测试以及生产会话模块的合成输入。双端实体设备、操作真实订阅源、生产发布与新的同步方案验收尚未执行。生产实现待设计确认。

## 2026-12-02 · 逐阶段明确施工范围与验收

- 将五项职责问题与目标所有者逐项对应到设计阶段。P1 安装状态、P2 来源/缓存状态及共享规则、P3 Core 编排、P4 调度资格各自列出改动范围和可观察的验收用例。P4 单独确认，并保留 Windows 与 Decky 现有的打开/定时差异。
- 本次仅整理方案和调研索引，生产实现仍待设计确认。

## 2026-12-02 · 确认施工与验收目标

- 用户确认先提交设计与调研文档，再在新会话开始施工，并将 P1–P4 全部完成和验收设为持续目标。P4 施工前先核对两端原有调度语义。
- 文档提交交接时，四个阶段均尚未开始生产实现或实施后验收。基线检查及隔离复现沿用上文。后续逐阶段记录改动、验证结果和实机证据。
