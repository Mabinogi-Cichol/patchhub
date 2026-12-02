# Remote 安装后的原生状态专项调研

源码基线为 `9c3c445`。用户报告 Remote 安装后原生 App 的补丁状态未更新，报告未给出当时的平台、页面或上传包与订阅源的关系。以下记录该个案的源码机制与隔离验证。全仓库架构边界、来源一致性、历史复盘和后续优先级见[全面调研](architecture-review.md)，执行范围见[进展](progress.md)。

## 数据从哪里来

| 观察项 | 真值及键 | 当前读者 |
| --- | --- | --- |
| 目标文件确已写入 | 指定 `instance_id` 对应目录内的输出。直接提取记录实际文件摘要，文件随后可能被 Steam 或其它操作改变 | Core 提取和文件证据检查 |
| 本次调用是否成功 | `InstallerOutcome.disposition` 为 `completed`，对应 Core 事务 `committed`。写入前错误可直接返回协议错误 | 原生任务面板和 Remote 任务 API |
| 可重读的安装记录 | Core `installer/rust-v1/journal.sqlite` 中的事务、计划和目标摘要，按实例区分。日志写入可能失败而文件写入仍成功 | `list_transactions`、`TransactionSnapshot::load_ro`、原生操作记录 |
| 某个来源候选的状态 | 先有来源候选，再按同实例的 `selection_id` 或来源 `release_id` 寻找当前事务，按计划逐文件检查。覆盖按钮的可用性和文件检测是不同字段 | `InstanceProjection.patches[].detection/actions`、两端原生详情和筛选 |
| 能否找到补丁 | 匹配摘要按 AppID 存取。订阅源、DLC、候选选择和来源可用性来自另外的投影和任务 | `match_status`、`discovery`、`sources`、匹配任务 |
| 页面有没有刷新 | 当前页面使用的快照、宿主任务完成通知和重读结果 | Windows `AppModel`、Decky 常驻 `ManagerSession`、Remote Web 本页任务 |

依据见 [InstallerOutcome](../../../crates/core/src/installer/outcome.rs)、[直接安装及事务快照](../../../crates/core/src/install.rs)、[项目投影逻辑](../../../crates/core/src/projection.rs)、[匹配缓存](../../../crates/core/src/sources/matching.rs)及 [CLI `attach_match_discovery`](../../../crates/cli/src/runtime.rs)。

## 现有调用链

### Remote 网页和实例选择

1. Vue `useInstallation` 读取 `GET /api/games`，按 `game_id` 选中已安装游戏，将本地文件和格式发给 `POST /api/games/{game_id}/installations`。通过当前上传收据找回 `task_id`，轮询或取消该任务。浏览器知道文件与目标的提交信息，游戏列表契约只有不透明 ID、AppID、名称和必要时的库标签。[安装会话](../../../apps/remote-web/src/install/useInstallation.ts) · [Remote API](../../../apps/remote-web/src/remote-api.ts)
2. 两宿主的 `_listGames` / `_list_games` 直接从 CLI 扫描并过滤已安装行。Windows 用服务内递增 ID，Decky 用 UUID，存活会话内刷新时都按 `instance_id` 重用映射。同 AppID 有多个库时各有一个 `game_id`，并显示库标签。Core 的实例身份由 AppID、库路径和实际安装路径组成。上传将宿主保存的 `instance_id` 传给 Core，Core 再扫描当前实例。旧目录移走时原标识可失效，不能改用 AppID 命中另一库。[Windows Remote](../../../apps/windows-flutter/lib/host/remote_server.dart) · [Decky Remote](../../../apps/decky/backend/remote_server.py) · [Steam 实例](../../../crates/core/src/steam.rs) · [Core 目标解析](../../../crates/core/src/installer/service.rs)
3. 两宿主验证会话、上传格式及文件接收完整性，将 `.partial` 原子改名为受管 ZIP/EXE，然后提交 `local_archive={upload_id,format}`、`operation=overwrite`、`cleanup_policy=disabled`。该请求没有 `selection_id`、候选 ID 或来源元数据。关闭 Remote 会中止接收并清掉浏览器可访问的会话句柄，已经交接的任务由宿主继续管理。任务结束清理上传包。[Windows `_upload`、`stop`](../../../apps/windows-flutter/lib/host/remote_server.dart) · [Decky `_upload`、`stop`](../../../apps/decky/backend/remote_server.py) · [Decky `_start_remote_install`](../../../apps/decky/main.py)

### Windows Flutter

| 入口 | 任务与状态读取 | 界面影响 |
| --- | --- | --- |
| Remote 上传 | `RemoteServer._upload` 调同一个 `AppTasks.startInstall`。CoreTask 按 v5 接收事件和终态。完成后 Remote 回调先清暂存，再调 `AppModel.loadTransactions` 和该行的 `project` | 目标行已在内存且读成功时，原生已收到更新通知。记录读取失败会跳过后续投影并记调试日志，目标行尚未载入时也不会执行定向投影。投影即使成功也没有本地安装状态字段 |
| 原生安装 | `PatchManagementPage` 采用 Core 提供的候选、`actions` 和选择 ID，或提交来源候选及手工直链，再进 `AppTasks.startInstall`。对话框 `afterTask` 等待终态，随后 `AppModel.refresh` | 全量扫描后再读记录和来源。已知候选按 Core 检测更新。对话框已销毁、应用关停或扫描已经进行中时，原生路径没有独立的安装刷新保障 |
| 手动扫描、从退出反馈返回或完整重开 | `AppModel.refresh`、`AppLifecycle.returnToApp`（退出流程的返回钩子）、`AppModel.initialize` | 成功读回 Core 记录，候选状态仍取决于重新投影。仅重新扫或重新打开不能给本地包补上候选归属 |

位置见 [Remote `_upload`](../../../apps/windows-flutter/lib/host/remote_server.dart)、[`AppTasks`](../../../apps/windows-flutter/lib/host/source_tasks.dart)、[任务通道](../../../apps/windows-flutter/lib/host/core_task.dart)、[原生安装入口](../../../apps/windows-flutter/lib/pages/patch_management_page.dart)、[安装对话框](../../../apps/windows-flutter/lib/pages/install_dialog.dart)、[AppModel](../../../apps/windows-flutter/lib/models/app_model.dart)和[返回钩子](../../../apps/windows-flutter/lib/main.dart)。[`rowStatus`、`filterGames`](../../../apps/windows-flutter/lib/presentation/library_presentation.dart)仅在候选检测出现 `installed_managed` 或 `installed_external` 时把游戏显示为已安装，独立的操作记录不参与。

### Steam Deck / Decky

| 入口 | 任务与状态读取 | 界面影响 |
| --- | --- | --- |
| Remote 上传 | `Plugin._start_remote_install` 把 `local_archive` 交给同一个 `TaskManager.start("install", …)`，Bridge 调 CLI。终态按 Core `disposition` 转入任务快照，并尝试保存 `tasks.json`。Remote 完成回调只移除暂存包 | Remote 能轮询终态，原生会话没有订阅这个任务完成，也没有收到刷新信号。宿主任务历史可重连，Core 操作记录仍由 `list_transactions` 独立读取 |
| 原生安装 | `beginInstall` / `beginManualInstall` 经 Decky RPC 启动，前台控制器按任务 ID 轮询。页面 `finishTask` 更新当前反馈和部分内存记录，再调用 `session.refresh` | `readSnapshot` 调 `scan` 后读 `list_transactions`。任务终态正常送达前台时会刷新，忙碌期间 `session.refresh` 可直接返回 |
| QAM 收起再开、路由重进、手动扫描、插件重载 | QAM 和详情挂载调 `ensureSnapshot`。同一个 JS 会话只做首次扫描，之后继续用缓存，来源轮询只读来源任务。手动“重新扫描”走 `refresh`。完整插件前端会话重建会重新扫 | 同会话重开可以继续显示旧记录。重新扫描或新会话读到已落盘记录，但补丁卡和已安装筛选仍只认候选检测 |

位置见 [Decky 宿主入口](../../../apps/decky/main.py)、[任务快照](../../../apps/decky/backend/tasks.py)、[CLI Bridge](../../../apps/decky/backend/bridge.py)、[原生页面](../../../apps/decky/src/index.tsx)、[ManagerSession](../../../apps/decky/src/session.ts)、[原生任务控制器](../../../apps/decky/src/task-controller.ts)及[TS 筛选](../../../packages/ui/src/index.ts)。

额外的生命周期缺口在 `createTaskController.resume`。它会忽略未知的已终态任务，但从 `list_tasks` 选中任何仍在跑的安装就按失去前台的任务请求取消。Remote 和原生快照缺少启动来源。进入补丁详情时，如果列表里正好只有运行中的 Remote 安装，Remote 任务可能收到原生取消。合成 RPC 快照调用真实 TS 控制器已触发这个行为，未在实体 Deck 验证。

### CLI、Core 安装及投影

1. `serve-task` 校验 v5 目标分支、注入取消和进度。CLI `install_patch` 将来源选择、手工直链和本地归档转为 `InstallTarget`，选择 HTTPS/EXE worker 依赖。Core `installer::service::install` 重新验证宿主、扫描实例，并以受管路径取得上传包。ZIP 直接提取，EXE 用 worker 枚举成员并静态提取。两路都进入 `begin_direct_at` 和 `commit_direct_at` / `fail_direct_at`。[CLI 入口](../../../crates/cli/src/main.rs) · [CLI 运行时](../../../crates/cli/src/runtime.rs) · [Core 安装服务](../../../crates/core/src/installer/service.rs) · [ZIP](../../../crates/core/src/installer/orchestrator.rs) · [EXE](../../../crates/core/src/installer/exe_orchestrator.rs)
2. 来源安装保留选择或发布身份。原生页提供候选和手工下载 URL 时，Core 生成 `manual-download-…` 手工选择并保存，能否驱动某张候选卡仍取决于投影是否有可对应的选择或发布身份。Remote 本地包传给两种提取器的 `selection` 均为 `None`。ZIP 记 `zip-content-<sha256>` 和映射内容身份，EXE 记 `exe-content-<sha256>`。这些身份描述归档和安装历史。即使用户上传与某来源下载字节相同的文件，当前来源选择解析通常没有可信的归档摘要可供比较，`LocalArchive` 路线也未做关联。宿主没有证据可据此给现有候选改状态。[手工选择](../../../crates/core/src/installer/manual_selection.rs) · [来源 ZIP 解析](../../../crates/core/src/installer/resolve.rs) · [来源 EXE 解析](../../../crates/core/src/installer/exe_resolve.rs)
3. `commit_direct_at` 保存目标摘要和事务，并尝试将同实例先前 `committed` 记录标为 `superseded`。CLI `scan` / `project_instances` 都读 `TransactionSnapshot`，但 `project_instance_impl` 只在遍历来源候选时调用 `receipt_evidence` / `dynamic_detection`。前者可用同实例同候选的持久记录开放覆盖动作，后者要求可读取的对应计划并检查当前文件。没有任何候选时，实例投影没有读取结果可呈现本地补丁。已有候选时，独立的本地内容 ID 也进不了对应候选检测。[事务读写](../../../crates/core/src/install.rs) · [CLI 投影汇合](../../../crates/cli/src/runtime.rs) · [Core 候选检测](../../../crates/core/src/projection.rs)
4. `attach_match_discovery` 最后按 AppID 附加落盘摘要，缺记录投影为 `pending`。来源匹配可为两个库实例提供相同候选。当其中一个实例安装成功，另一个实例的文件、安装记录和候选检测均不能继承这次写入。Windows 和 Decky 在来源失败或数据不完整时还可能保留旧候选卡，故安装状态要独立覆盖，不能随来源兜底复制。[匹配投影](../../../crates/cli/src/runtime.rs) · [Windows `_queryResult`](../../../apps/windows-flutter/lib/models/app_model.dart) · [Decky `retainQueryResults`](../../../apps/decky/src/session.ts)

## 失败、取消和并发

- 上传未完成、格式不合法、实例无效、提取前失败或取消可能没有 Core 事务。进入直接写入后取消可返回 `cancelled_incomplete`，失败可返回 `install_incomplete`，已写文件保留。任务快照的 `cancelled` 仅概括调用终态。Decky `finishTask` 当前把该终态一律写成“任务已安全取消”，而共享 `installationResult` 已能读取 `cause.code` 给出不完整说明。
- 新 ZIP/EXE 均为无原始备份的直接提取，生产 `recover` 只将中断的 direct 事务整理为失败并跳过正在写入的游戏，保留已有文件。历史 `rolled_back` / `needs_recovery` 记录仍可能出现。测试与受限旧事务恢复路径可处理回滚，现有生产恢复不重放旧备份。两个原生页面都复制了“哪条 direct 历史可整理”的状态列表。
- 上传槽与宿主安装槽承担不同工作，两个宿主在交接前再次检查忙碌。Windows 的 `AppTasks` 和 Decky 的 `TaskManager` 分别约束同宿主原生与 Remote 安装。Core 再以请求绑定和跨进程请求锁去重、以目标游戏锁保护写入、以 journal 锁保护记录、以 cache 锁协调清理。来源刷新、读取和另一安装的生命周期仍可交叠。读快照先于提交完成，以及异步读取回包次序颠倒，都可能使 UI 短暂读到旧数据。请求重放并不等于又写了一次文件。
- `DirectPlan::save_history` 及请求流水记录保留 warning，避免写历史失败中断直接提取。在日志不可用时可能只有实时任务的成功结果。此时无持久化依据能保证重开还看得到，空记录也不证明文件没写过。

依据见 [ZIP/EXE 终态](../../../crates/core/src/installer/orchestrator.rs)、[事务及恢复](../../../crates/core/src/install.rs)、[服务恢复](../../../crates/core/src/installer/service.rs)、[请求锁](../../../crates/core/src/installer/requests.rs)、[Windows 恢复页](../../../apps/windows-flutter/lib/pages/records_page.dart)、[Decky 前台反馈](../../../apps/decky/src/index.tsx)、[共享安装文案](../../../packages/ui/src/index.ts)。

## 职责与提取候选

| 当前模块及依赖 | 实际职责 |
| --- | --- |
| Core Rust → Steam 文件、来源 Lua/存储、installer worker | 扫库和实例身份、订阅与匹配、候选可用操作、安装与恢复、文件及事务证据。Lua 保留站点流程、阻塞识别与例外，Core 为其提供通用能力 |
| CLI → Core + protocol | 进程边界、v5 JSON-lines、参数与派发、验证宿主根、worker/browser/cancel 接线。当前还在每次读取时组装来源/事务快照，并补挂按 AppID 的 discovery |
| Windows App 与 Remote 宿主 → Flutter 模型/CLI | Windows 路径、进程、权限、浏览器能力、任务槽、局域网认证与暂存；原生 UI 另管理筛选、选中项、反馈和缓存 |
| Decky Python 宿主 → Bridge/CLI；Decky TS → RPC/共享 TS UI | Python 切换 Deck 用户身份、任务与重连历史、服务生命周期、Lua 浏览器传输、LAN HTTP。TS 管前台控制器、会话快照、游戏详情、QAM 和交互文案 |
| Remote Web → 两宿主的 Remote HTTP | 上传文件、选游戏、展示回执和进度、配置来源。Web 只驱动宿主接口，安装目标和业务标识由宿主和 Core 解析 |

来源操作中，Windows Remote 与原生共用 `AppModel` 的来源入口和 `AppTasks`。Decky Remote 与原生共用 `SourceService` 的来源 RPC 和任务快照，部分 Remote 写操作先返回写入结果，后续刷新失败有独立反馈。Core 计算索引发布、尝试状态、配置版本与 `affected_appids`，并落盘匹配。Windows 用任务事件刷新来源及受影响行，Decky 用来源 RPC 轮询和局部投影做相同更新。Vue 按 Web 会话管理进度及错误。这里已有两个原生 App 接收同一业务事实的先例，安装目前缺的是独立的实例事实及读取触发。[Windows AppModel](../../../apps/windows-flutter/lib/models/app_model.dart) · [Decky SourceService](../../../apps/decky/backend/source_service.py) · [Decky 原生会话](../../../apps/decky/src/session.ts) · [Remote 来源页](../../../apps/remote-web/src/sources/useSources.ts)

| 建议与证据 | 输入 → 输出 | 收益及保留差异 |
| --- | --- | --- |
| 第一阶段，实例安装证据。Core `project_instance_impl`、`latest_plan`、`dynamic_detection` 对照两端已安装筛选 | 同实例的只读事务和现有候选检测 → 本地完成记录和来源文件验证摘要 | 直接使用 Core 的持久化证据。两端消费同一字段，文案和控件仍各自实现 |
| 第一阶段，宿主刷新所有权。Windows 分散在 `RemoteServer._upload`、`InstallDialog.afterTask`；Decky 的 `_start_remote_install`、`TaskManager._run`、`finishTask` 与 `resume` | 安装/恢复已终止，已知受影响实例或读取失败 → 局部重读提示及会话刷新 | 除去安装状态与页面是否挂载、是否由浏览器启动的耦合。宿主的进程、任务句柄、Native/Remote 所有权各自保留 |
| 第二阶段，只读投影组合。CLI `execute_controlled` / `attach_match_discovery` 调 `TransactionSnapshot::load_ro`、`SourceSnapshot::load` 和 `match_summary_at` | 已验证的 Steam 报告、状态目录、时点、能力和取消 → 完成全量/定向投影 | Core 的库入口和 CLI 读到同一个合成业务视图。CLI 仍处理 wire 校验、出入参、进程、宿主根路径与能力探针。Preview 保留获取和校验的不同流程 |
| 第二阶段，历史可整理及结果。两端 `needsRecovery` 平行维护状态名单，而服务已经实施 `recover_checked_at` | 事务和操作终态 → Core 给出记录是否可整理和当前调用是否写入不完整 | 按同一规则显示按钮、摘要和结果。权限确认、忙碌禁用、交互提示留宿主/界面。生产整理与早期回滚语义保持各自边界 |
| 第二阶段，按来源角色发布候选。Dart `displayEntries` 与 TS `displayPatches` 都按 `hgamer` 过滤/排序，Core `summary_from_record` 已按 publisher 确认结果和 fallback 记录生成候选 | 匹配记录 → 可信 publisher 候选，或 publisher 线索加补查结果 | 验证竞态及失败时保留旧候选的路径后，删除重复的站点 ID 规则。候选分组、镜像菜单和本地化标签仍由客户端管理 |
| 后续，增量匹配与自动来源刷新。Windows `AppModel.refresh/dueSources`、Decky `_pending_match_instances/_start_pending_match`、Python `due_source_ids` 与 TS `checkUnrefreshedSources` | Core 现有报告与时钟、启动或周期触发 → 可调度实例/来源、是否 force | 消除启用 publisher、首次/到期和待匹配判定漂移。Decky 的后端定时与 UI 打开触发、Windows 进程内调度、运行中去重及浏览器传输继续由宿主管理。Remote 的手动“更新全部”保留用户触发语义 |
| 暂缓，来源读取失败时的候选保留、任务宿主和 Remote HTTP | Dart `_queryResult` / TS `retainQueryResults`，两套任务注册与鉴权/上传 | 候选保留涉及各端会话历史和交互，尚无依据引入新 Core 会话缓存。两套任务注册的传输和权限不同，Wire 契约已经共享。LAN 投影去掉候选探测属于独立性能工作，当前无测量瓶颈 |

来源边界依据见 [Core 来源摘要](../../../crates/core/src/sources/registry.rs)、[Core 到期时间](../../../crates/core/src/sources/schedule.rs)、[CLI 来源任务](../../../crates/cli/src/runtime.rs)、[Decky 来源服务](../../../apps/decky/backend/source_service.py)、[Windows 来源调度](../../../apps/windows-flutter/lib/models/app_model.dart)与 [Remote 来源页](../../../apps/remote-web/src/sources/useSources.ts)。
