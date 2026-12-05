# Core 能力与安装状态同步进展

**状态：P1–P4 已实现，Windows 原生和 WLAN 安装关键路径通过。最终 Flutter 复验、Windows 重启和来源页面、Steam Deck 原生和局域网验收待完成。**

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

## 2026-12-02 · P1 Core 投影与协议

- 在 `620760f` 的干净功能分支开始施工。Core 从已有事务快照按实例索引当前提交，结合现有来源候选检测生成 `installation`。同秒提交无法区分、最新计划不可读或日志身份不完整时，投影给出诊断。安装时间和事务链接不要求再次读取归档文件。
- `projection_version` 提升到 4，信封保持 v5。已运行 `./scripts/cargo.ps1 run --offline --locked -p patchhub-contract-gen -- generate` 并同步 Flutter 内嵌 schema。
- `./scripts/cargo.ps1 test --offline --locked -p patchhub-core --test projection` 通过 19 项，覆盖同 AppID 多实例、手工选择身份、过期事务、最新记录损坏和同秒歧义。宿主、跨端和实机验收继续进行。

### P1 宿主与定向验证

- Windows AppModel 订阅统一安装终点，独立读取记录和目标实例，对话框等待同一次读取。Decky 宿主记录安装版本及任务归属，原生只接管原生任务，可见页面共用版本轮询。两端已安装筛选只消费投影的来源验证字段，另外提供本地安装及记录入口。
- `./scripts/cargo.ps1 test --offline --locked -p patchhub-protocol` 通过 5 项。CLI 单测 `local_archive_task_installs_and_projects_commit_without_candidate` 通过，已删除暂存归档后仍从全量与定向途径读回同一记录。使用实际 worker 运行 `local_archive_exe_installs_static_golden_members -- --ignored` 通过。
- `./scripts/cargo.ps1 clippy --offline --locked -p patchhub-core -p patchhub-cli -p patchhub-protocol -p patchhub-contract-gen --all-targets -- -D warnings` 通过。契约生成器 `check` 和 Windows 内嵌 schema 的哈希对比通过。共享展示夹具新增本地安装且无来源候选场景。
- Decky `npm test -w @patchhub/decky` 首轮通过 117 项。集成复核后，`node --experimental-strip-types --test tests/session.test.ts tests/game-manager.test.ts` 通过 45 项，`npm run typecheck -w @patchhub/decky` 通过。Python `test_tasks test_cache_cleanup` 通过 17 项。
- Windows 安装、Remote、补丁管理、桌面和安装同步定向测试首轮通过 38 项。集成复核增加未载入目标、单次刷新错误、记录定位和跨端展示夹具，六个定向测试文件共 54 项通过，六个相关文件的 Flutter analyze 通过。
- Windows WSL Ubuntu 可用。SteamOS Devkit Client 配对接口无监听，用户确认 Steam Deck 暂时无法连接。Deck 原生、局域网、页面重开和实体手柄验收待设备恢复后执行。
- Windows 真实 CLI 与 worker 的隔离双库样本通过。两个已安装实例共用 AppID，分别安装 ZIP64（解压 4,294,971,392 字节）和合成 EXE（成员 SHA-256 一致）。请求重放返回同一事务。删除暂存后，新的 CLI 进程全量和定向投影逐实例一致。

## 2026-12-02 · P2 来源状态与共享规则

- 在 P1 的定向自动化通过后开始 P2。设备连接不影响独立实现和自动化，P1 的实机项继续保留。
- `list_sources` 同时返回来源与同一设置快照的修订号。修订判断用到实例与流式匹配的来源索引修订。操作历史新增 Core 计算的可整理字段，复用生产恢复筛选谓词。流式候选和落盘候选统一使用 Core 角色顺序。
- Rust 协议 5 项通过。Core `source_matching` 26 项和 `projection` 19 项通过，另有配置快照同源测试通过。全量 CLI 首轮发现基线能力白名单少列已存在的 `steam_library_artwork`，更新该测试后重跑。
- 当前 Chrome 的 Remote 浏览器测试在移动宽度下任务入口焦点断言超时。生产 Web 构建和共享契约检查已运行。浏览器焦点继续核实，服务侧安装和原生联动另有验证路径。
- Windows 全量 Flutter analyze 通过。来源、缓存、恢复、Remote 和共享展示的八个定向测试文件共 62 项通过、1 项需空内置来源 Core 而跳过。新增设置保存补扫后再跑相关三个文件，22 项通过。
- Decky `npm test -w @patchhub/decky` 通过 124 项，typecheck 通过。缓存失败路径补检后，session/game-manager 通过 49 项。使用缓存的 aiohttp 依赖运行 Python Remote、安装和来源测试，HTTP 通过。投影测试替身缺少 P2 的修订接口，需更新并重跑。

## 2026-12-02 · P3 Core 编排

- `ProjectionState::load_ro` 负责读取事务与来源快照。全量和定向使用同一快照中的匹配记录，CLI 收拢为宿主校验、依赖接线和编码。无状态目录仍保持只读。
- Core 调度来源索引发布后的增量回填。未改变的索引不扫库，变更后按订阅筛选、按 AppID 去重，并保留索引已发布、已回填游戏和回填错误。现有流式事件与错误终态继续表达各自的事实。
- `cargo test --offline --locked -p patchhub-core --test source_update published_index_only_backfills_subscribed_apps_and_preserves_partial_work` 通过。CLI 52 项单测通过，集成用例继续复验。

## 2026-12-02 · P4 施工前调度对照

- 用同一份 `packages/contracts/fixtures/automatic-source-scheduling.json` 在当前生产调度代码上验证触发时机，运行时行为尚未切换。
- Windows `flutter test test/automatic_scheduling_fixture_test.dart` 4 项通过。启动依现有顺序同时处理首次和到期，首次 force 为 true。
- Decky TS `session.test.ts` 的共享夹具 1 项通过，打开原生页面只启动首次任务。Python `test_shared_fixture_periodic_due_dedup_and_maintenance_gate` 1 项通过，周期只启动已到期的任务，force 为 false。两端过滤正在运行的同来源任务，Decky 的维护门控在读取前后均有效。

## 2026-12-03 · P4 实现与并发复核

- Core 输出首次和周期更新资格以及自动待匹配实例。Windows 启动时合并首次和到期并保留首次 force，Decky 前端只消费首次，Python 保留原频率消费周期。两端继续在宿主去重，Decky 保留维护门控。Python 跳过已被更新设置淘汰的周期结果。
- 独立复核复现旧全量读取覆盖新本地安装、候选事件丢掉核实安装的定向读取，以及已发布索引的部分匹配在 Decky 失败或取消后未补读。两端按读取顺序分别提交本地记录和候选。Decky 在所有终态重读已持久的部分结果，来源摘要不可读时仍尝试读取受影响游戏行。
- Core 调度夹具 4 项通过，投影 19 项、来源匹配 26 项、来源更新 19 项通过。CLI 单测 52 项、进程集成 6 项、协议 5 项通过。四包 all-targets Clippy 通过。Decky TS typecheck 和全部 128 项通过。
- Windows Release 构建通过。该包生成于安装读取竞态复核修复之前。新增回归后的全量 Flutter analyze 只剩测试夹具的五处花括号 lint，待修复后继续复跑并重建原生包。Linux Release Core/worker 已在 WSL 构建成功，临时产物未跨会话保留。当前 Linux 二进制的 Decky 真实桥接复验待继续。

## 2026-12-03 · Windows 实机的同机 WLAN 验收

- 使用隔离 AppData 和两个合成 Steam 库。原生窗口打开正确的游戏详情后，先经 Windows WLAN 地址上传 ZIP，再从实际 Chrome 的生产 Remote 网页上传静态提取 EXE。保持原生应用开启，两次均无需手动扫描。列表、详情和操作记录更新，主库与副库各自拿到正确事务，已安装来源补丁筛选仍是 0。
- ZIP 任务返回 `completed`，主库标记文件哈希一致，副库当时仍显示暂无补丁结果。Chrome 明确显示 EXE 安装完成，副库成员 SHA-256 与夹具一致，主库文件未改，上传暂存已清空。验证证据在 `.artifacts/core-capability-state-sync/windows-native/`。
- 访问端和 Windows 宿主在同一台机器，实际通过绑定的 WLAN 地址访问。另一台物理设备访问 Windows、Windows 完整重启和来源设置的原生联动仍待验证。用户按实体 Escape 停止了 Windows 窗口控制。本轮结束时保留窗口与服务的当前状态。Steam Deck 仍无法连接。

## 2026-12-03 · Windows 来源联动、退出与构建复验

- 恢复窗口控制后，在已打开的原生来源页通过实际 Remote 依次改名、设置 72 小时周期、启用、导入合成 Lua、停用、替换及删除该 Lua。设置修订从 6 递增到 13。原生实时显示改名、启停和新增卡片，替换后的源码可在原生编辑器读到，删除后卡片自动消失。证据为 `.artifacts/core-capability-state-sync/windows-native/remote-source-native-result.json` 和 `native-source-accessibility.json`。
- 正常关闭隔离 Windows 应用后，确认原进程退出、旧 WLAN 端口不再响应，且已清除测试会话密钥文件。用并发修复后的 Release 包重新启动同一隔离数据目录。捕获新窗口前再次收到实体 Escape 停止信号，应用重启后的记录展示仍待验收。
- 修复全量测试发现的两项夹具问题。普通扫描保留无本地提交语义，本地安装使用独立 wire 成功样本。Flutter 布局测试等待涉及文件 I/O 的真实初始化。首轮全量测试因夹具和实机 Remote 占用默认端口失败；关闭 Remote 后启动复跑。
- 用户已唤醒并选中 Steam Deck。Devkit 返回当前配对信息，先核验 SSH 主机、Loader 和活动任务再部署。

## 2026-12-03 · 全量复验与 Steam Deck 开发部署

- Windows Flutter `analyze` 通过，`test` 全量通过 363 项、跳过 4 项。`npm run test:contracts` 和 `./scripts/cargo.ps1 run --offline --locked -q -p patchhub-contract-gen -- check` 通过。`git diff --check` 通过，仅有自动换行提示。
- WSL 使用隔离的 Python 3.12、`PATCHHUB_TEST_CORE` 指向新构建的 Linux Release Core，运行真实 `test_bridge.BridgeIntegrationTests`、EXE RPC、Scan、来源、调度、`TaskTests`、`InstallationRevisionTests`、Remote 和安装流水线，共 72 项通过。旧假子进程夹具在 WSL 的取消测试中阻塞，本次 WSL 定向复验排除该夹具。Windows Python Decky 全套在此前通过 138 项、跳过 4 项。
- 已配对设备的 SSH 主机密钥与仓库本地信任记录一致。核对 Decky Loader v3.3.1 的当前重新安装入口，部署前原生 RPC 只有一个 PatchHub 实例且没有活动任务。使用 `npm run package:plugin -w apps/decky` 和 `python scripts/package-artifacts.py --platform decky` 打包，完成本机、设备暂存 ZIP 和正式目录的 31 个文件哈希校验，Core 和 worker 执行位正常。
- Steam 游戏模式重新加载后，真实 RPC 在旧数据上读出 32 个游戏行和 33 条历史记录，能力为 JSONL v5、投影 v4、来源调度 v1，安装及来源设置版本可读。设备实际服务的前端 bundle 与本轮构建 SHA-256 一致。已打开合成游戏在真实 Steam 大屏幕模式下的原生详情，确认安装前显示「暂无补丁结果」。跨设备 ZIP、EXE 和来源写入仍在验收。

## 2026-12-03 · 双向物理局域网、原生重开和持久状态

- Windows Chrome 通过 WLAN 向 Steam Deck 的合成实例上传 ZIP 和 EXE，网页均报安装完成。两种文件在目标目录的 SHA-256 与夹具一致。真实 Steam 大屏幕详情保持打开，无需手动扫描即可显示本地完成及操作记录入口。操作记录中的早期安装随后按 Core 事务状态显示为已替代。
- 另用大 ZIP 在 Decky 详情打开时开始安装。离开详情前与到达 Steam 库首页后，真实任务均仍在运行。重新打开 QAM 后任务提交，QAM 列表显示本地完成。经 Loader 再次重载，安装纪元改变，旧 Remote 端口关闭，已提交事务仍由全量和定向投影一致读出，原生详情重开后标记恢复。
- Steam Deck 是反向验收的独立客户机。通过生产 Windows Remote 向同 AppID 的合成主库上传新 ZIP，Core 返回 `committed`。Windows 磁盘核对主库文件哈希正确，副库没有该标记。重启后的 Windows 原生列表、原生详情和操作记录读出主库安装及被替代状态，副库的重启前 EXE 仍指向原事务。关闭隔离 Windows 应用后确认进程和 Remote 退出，临时密钥已移除。
- Windows 对 Decky Remote 写入合成 Lua 时保持原生来源页打开，设置修订从 39 升到 47。逐次从真实游戏模式页面核对导入、改名、停用、改为 3 天、启用、替换后的站点路径和删除后的卡片消失。测试后生产来源的名称、启停和周期与基线一致。
- 负向 WLAN 实测中，坏 ZIP 返回 `local_archive_invalid`。中断传输未启动 Core，但 Linux 上 aiohttp 抛出的 `ConnectionResetError` 被误映射为存储错误。现将该错误归为 `upload_incomplete`，新增真实 loopback 断流回归。继续复验新包的断流、过期目标和暂存清理。

## 2026-12-03 · 四阶段最终验收

| 阶段 | 验收结果与证据 |
| --- | --- |
| P1 安装状态闭环 | Windows 和 Steam Deck 原生联动及双向物理 WLAN 通过。最终 Decky 包在真机复验坏 ZIP、连接中断和选择后目标实例移除，依次得到 `local_archive_invalid`、`upload_incomplete`、`instance_not_found`。断流没有启动 Core，暂存目录为空。Core 隔离样本验证同一 ZIP 和 EXE 字节分别由原生来源路径及 Remote 本地路径安装。来源安装可由文件证明，重复上传的同字节内容仍以本地事务展示。双库、ZIP64、请求重放、取消和写入/历史读取失败由 CLI、Core 和客户端回归覆盖。 |
| P2 来源和缓存状态及共享规则 | Windows 和 Decky 的原生来源页均在打开时接受 Remote 写入。Core 的匹配对照夹具确认取消订阅后晚到结果隐藏旧候选，磁盘历史保持原字节。Flutter 和 Decky 回归验证旧设置及来源修订拒收、终态补读、缓存清理的独立反馈及后续扫描、筛选和实例保留。Core 自动化验证候选角色优先级和事务可整理资格。 |
| P3 Core 业务编排 | 定向与全量读一致，无状态目录保持不创建。未变索引的夹具确保不读取 Steam 游戏输入。变化索引只回填订阅且已安装的 AppID，同 AppID 去重。索引发布后取消和失败保留已发布事实、已处理实例和错误终态，两端宿主使用现有任务入口消费。 |
| P4 来源自动调度资格 | 改造前后使用同一份共享夹具，Windows 启动同时处理首次和到期，Decky QAM 打开只处理首次，Python 周期处理到期。Core 和宿主回归覆盖禁用角色、失败重排、周期为 0、维护门控、去重、待匹配实例、无索引及手动操作。 |

- Windows 原生权限下 `./scripts/cargo.ps1 test --offline --locked -p patchhub-core` 通过 539 项，10 项按配置忽略。另以 `SF_WORKER_TEST_BIN` 指向 Windows Release worker，单独运行 `--test installer_service script_source_update_to_isolated_zip_and_exe_install -- --ignored` 通过。四包 `cargo clippy --all-targets -- -D warnings` 和 `cargo fmt --all -- --check` 通过。
- 扩展 P3 回填夹具，在首个 AppID 写入后损坏第二个 AppID 的独立缓存文件。用 `./scripts/cargo.ps1 test --offline --locked -p patchhub-core --test source_update` 重跑 19 项通过，确认失败终态保留发布索引及第一个 AppID 的匹配。该用例的 Clippy 复查通过。
- 用 Python 3.12 和真实 Linux Release Core 运行 `python3.12 -m unittest discover -v -p "test_*.py"`，最终 143 项通过，覆盖旧假进程夹具和新增断流。新增断流在 Windows loopback 同样通过。Decky TypeScript 128 项、Flutter 363 项、协议与生成物检查沿用前述通过记录。
- 最终 Decky 开发包 SHA-256 为 `46225fb6664fc22d35a3d3964a82e59347ffdc5faf8d3d264e3c705b38427418`，与上一个实机包的唯一文件差异为 `backend/remote_server.py`。最终包在 Loader 安装后核对 31 个文件。双端临时 Remote 会话均关闭并移除临时密钥，Deck 合成 Steam 条目、游戏目录和设备暂存已清理，Loader 仍运行。本地证据保留于 `.artifacts/core-capability-state-sync/`。

## 2026-12-04 · 补丁状态简化方案

- 在 `d797be4` 上静态核对当前事务索引、目标文件摘要、候选检测，以及 Windows 和 Decky 的状态展示与刷新。新增[补丁状态简化方案](patch-status-fix-plan.md)，待用户确认、待实现。
- 文档验证覆盖相对链接、代码围栏、Mermaid 图类型、表格和空白。大包读盘开销、协议更新与双端实机结果待施工验证。
- 按用户澄清修订方案。安装成功后以已有事务更新游戏缓存，普通扫描也从事务恢复标记。删除原方案中对目标文件重新计算摘要的步骤。方案待确认、待实现。
- 用户确认安装状态直接按游戏缓存判断。方案已补充对应的读取、更新和验收条件，代码待实现。

## 2026-12-04 · 补丁状态简化施工启动

- 从 `main` 的 `d797be4` 创建 `fix/patch-status-simplification`，保留原有未提交方案与进度。以已确认方案为施工依据，Core 和协议由主会话负责，Windows 与 Decky 在各自目录实施。

### Core 与协议

- Core 从事务快照取同一实例的当前有效提交，经既有计划归属检查生成 `patch_installed`。普通投影删除文件摘要和候选 `detection`，覆盖文案沿用事务身份。磁盘事务保持原格式。
- 协议投影升为 5，更新 JSON Schema、TypeScript、Python、Windows 资源和跨端夹具。CLI 进程测试发现了单独以旧候选形状校验 `scan` 的分支，已移除该检查；真实手动直链测试新增事务前后的状态断言。
- Core 投影 19 项通过。installer service 默认 5 项通过，另使用 Windows Release worker 单独复跑源安装和本地 ZIP／EXE 用例通过。测试覆盖外部文件变化、失去来源、同 AppID 多库、无候选本地事务及失败、取消、回滚或卸载终态。

### 客户端与定向验证

- Windows 列表、详情与已安装筛选读取同一游戏缓存字段。Decky 列表和详情使用 `installSummary`，已安装筛选读取同一缓存字段。来源结果单独合并，较旧扫描按既有顺序判定能否覆盖安装标记。双端消费 `packages/contracts/fixtures/patch-status.json`。
- Windows `flutter analyze` 通过，72 项定向测试通过，其后来源回归文件 7 项通过。Decky `npm run test -w apps/decky` 129 项，`npm run typecheck -w apps/decky` 及 `npm run test:contracts` 通过。
- 使用 Release Core，经合成 Lua 来源的手动直链分别安装同结构的 1 MiB 和 128 MiB 单文件 ZIP。以 Windows `GetProcessIoCounters` 在独立进程重复三次，两个样本的 `scan` 均读取 26,081 字节，`project_instances` 均读取 26,416 字节。安装后删除暂存 ZIP，目标文件和操作记录均核对。证据为 `.artifacts/patch-status-simplification/projection-read-io.json`。
- Devkit 的本机选择接口拒绝连接，对上次确认设备的严格 SSH 连接超时。Steam Deck 生产包的设备部署与原生交互待设备在线后验证。

### 集成复验与实机状态

| 范围 | 当前结果 |
| --- | --- |
| Rust | `cargo test --offline --locked -p patchhub-core --no-fail-fast` 通过 539 项、按配置忽略 10 项。CLI 52 项单测和 6 项进程测试、协议 5 项通过。四包 `cargo clippy --all-targets -- -D warnings`、`cargo fmt --all -- --check`、生成物检查与 `git diff --check` 通过。 |
| Windows | 在本机权限下 `flutter analyze --no-pub` 通过，`flutter test --no-pub --reporter expanded` 371 项通过、4 项跳过。详情有候选和无候选均使用「更多游戏信息」。Release 从隔离输出目录构建并核对程序与协议资源。新进程被 Windows runner 的 `Local\PatchHub.SingleInstance` 转交到已运行的旧窗口，原生交互与重启验收待从旧应用释放单实例锁后执行。 |
| Decky | 最终 TS 129 项、类型检查通过。Python 在 Windows 使用真实 Core 运行 143 项、跳过 4 项；WSL 使用新构建的 Linux Release Core 运行 143 项，通过。重新打包并核对 31 个文件、两份 ELF 执行位和协议资源。候选 ZIP SHA-256 为 `8102b8a8424473e2047166995c09f44d25c50266b8dbfab45bc2d55ea0ece17a`。Steam Deck Loader、真机 RPC 和游戏模式交互待验收。 |

- 本地功能提交 `ed66baa`。实机验收仍在进行中。证据和构建候选保存在 `.artifacts/patch-status-simplification/`。

### 已打包宿主的 Remote 回环复验

- Windows 使用实际 `RemoteServer`、`AppModel` 和验收包里的 Release Core、worker 运行 `.artifacts/patch-status-simplification/windows_remote_host_test.dart`。保持模型存活，通过真实 HTTP 先向副库上传坏 ZIP，再向主库上传 ZIP、向副库上传 EXE。坏包返回 `local_archive_invalid`，安装标记和筛选计数依次为 0、1、2。两库 AppID 相同，均无来源候选。安装结束后已有模型自动更新，重建模型时恢复两条 `committed` 事务和两项标记，暂存目录为空。证据为 `windows-remote-host-result.json`。
- WSL 从已核对 SHA-256 的 Decky 候选 ZIP 加载真实 Python 宿主并运行包内 Linux Core、worker。通过 `.artifacts/patch-status-simplification/decky_remote_host_probe.py` 复验同样的三次上传。全量扫描和定向投影的标记一致，安装版本从 0 依次增至 1、2、3。重新加载宿主时安装纪元更新，两项标记和事务恢复，暂存目录为空。证据为 `decky-remote-host-result.json`。
- 上述两项覆盖真实上传、宿主、进程和事务链路。Windows 窗口交互和 Steam Deck Loader、游戏模式仍需分别验收。
- 三轮均确认原生验收受环境阻塞。最后一轮复核中，Windows 旧窗口仍持有单实例锁，Devkit 未监听，已有配对的严格 SSH 连接超时。持续目标标为受阻，等待旧窗口释放与 Steam Deck 重新联机后恢复原生验收。

### 恢复目标后的原生环境复核

- Windows 旧窗口已退出。使用隔离 AppData 和双合成 Steam 库启动新版 Release，核对新进程路径和可见窗口属于本轮候选包。Computer Use 返回 `Computer Use was not approved to use PatchHub`，列表、详情、筛选、操作记录和窗口重开仍待在授权后操作。候选窗口保持打开。
- 启动本机已安装的 SteamOS Devkit Client，确认本机选择接口已响应，当前设备选择为空。对先前配对的设备，TCP 已能建立，但 SSH 在收到服务端握手信息之前断开。Steam Deck 的部署和游戏模式验收等待当前设备选中且 SSH 身份通过校验。

## 2026-12-06 Windows 补丁详情布局修正

- 安装状态统一时移除了 Windows 详情右栏，超出用户要求。恢复「补丁状态」和「游戏信息」面板及原有宽窄布局。状态卡复用列表和详情标题的 `rowStatus`，卡片内的安装与覆盖提示和底部按钮读取同一候选的操作。AppID、Build 回到面板，安装路径和库位置仍可在下方展开及复制。
- `flutter analyze --no-pub`、Dart 格式检查及 62 项定向 Flutter 测试通过，覆盖亮暗主题、缩放、窄窗口、安装与覆盖提示、阻断状态及路径展开。
- 沙箱内全量测试中，子进程退出码用例收到 Windows 状态码 `0xC0000008`。使用本机权限单独复测通过，随后 `flutter test --no-pub --reporter expanded` 全量 379 项通过、4 项跳过。
