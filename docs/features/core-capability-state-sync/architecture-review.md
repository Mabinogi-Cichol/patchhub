# PatchHub 全仓库架构调研与复盘

基线为 `9c3c445`。范围覆盖现有 Windows、Steam Deck 与 Remote 的生产能力、数据权威、进程与权限、构建和交付。调用链来自当前源码，迁移依据来自 Git 和各功能的设计、施工记录。运行证据只覆盖[已执行验证](progress.md)。Remote 上传个案的逐端追踪见[专项调研](research.md)。

## 结论

1. **Rust Core 已统一主要业务能力和持久事实。** 实例发现、来源候选、安装准入、文件写入、事务和缓存清理都有共享实现。现实缺口主要在业务投影的输出范围、同一写入被多个入口消费时的失效规则，以及部分仍在 CLI 中的业务编排。
2. **同一份 Core 数据经过两种宿主和三套会话。** Windows 原生与 Remote 同进程可以直接共享 AppModel。Decky 使用跨进程 RPC，原生页面要主动拉取 Python 宿主变化。网页可从自己的任务结果判断本次操作成功，原生视图仍需要读到 Core 的新状态。来源保存和安装分别暴露了这一点。
3. **主要风险是业务事实、任务结果与视图快照进度不同。** 任务终态被消费不代表投影刷新成功。旧的来源投影也能在脚本保存之后恢复已淘汰的候选。该来源竞态在 Decky 生产会话模块中用合成 RPC 回包复现。
4. **既有分层仍适用。** Core 负责业务规则和可重建状态，协议负责跨进程契约，宿主负责本机身份、任务生命周期和通知，客户端负责交互与呈现。安装和来源各自处理变化范围。Steam/Loader 重载、Windows UAC/退出、浏览器传输与图像组件继续使用平台接口。

## 生产能力与所有者

| 能力 | Core、CLI 或生产资产 | Windows | Steam Deck | Remote Web |
| --- | --- | --- | --- | --- |
| 运行时启动和身份 | CLI v5 能力握手与宿主路径验证，Core 校验平台和可信实例。worker 独立启动和探测 | runner 单实例，进程内 `CoreClient` 注入 state dir，窗口退出等待 Core/worker。来源浏览器使用 WebView | Loader 启动 Python，`state_host` 准备真实 Deck 用户目录，`CoreBridge` 按平台身份启动 CLI，Steam CEF 提供浏览器能力 | HTTP 会话仅访问对应宿主的白名单操作 |
| Steam 游戏、名称和 DLC | `steam::scan` + `appinfo` / `steam_metadata` 扫库、解析本地化名称、游戏与 DLC、可用性及实例身份 | 原生列出全库及诊断，使用实例定位详情 | 原生 QAM/全屏消费相同扫描和投影，可给匹配附 Steam UI 名称线索 | 显示已安装实例，通过 `game_id` 选择目标。同 AppID 的重复实例分别显示 |
| 封面和原生艺术作品 | `steam_library_artwork` / `library_posters` 读取本地 poster，按 AppID 组织。传给 Remote 的为浏览器可用结果 | `SteamArtworkStore` 在原生缓存和使用较完整图像数据；Remote 走 Core poster API | 原生 `game-artwork.tsx` 使用 Steam 客户端 Hero；Remote 走 Core poster API | 浏览器按 AppID 请求授权会话中已扫描的封面，图像缺失可保持无图 |
| 来源定义、导入与开关 | Core 验证 Lua 元数据、API、脚本身份和来源规则。存储规则、启用、改名、周期和游戏订阅。脚本维护站点行为 | AppModel 串行设置写入，原生编辑器和 Remote 共用入口，随后重读摘要及游戏行 | SourceService 串行来源设置，再按 RPC 入口选择是否同步重读。前端保留编辑和展示状态 | 走同一宿主 API，保存结果与后续来源读取分开，承担脚本编辑与错误呈现 |
| 来源获取、更新周期与状态 | 记录索引版本、最近尝试、详情与来源状态。CLI 在索引变化后编排受影响游戏重匹配。Core 根据设置给出下次到期时间 | AppModel 打开时与 timer 选择任务，原生和 Remote 共享任务句柄与事件 | Python 做周期检查及任务管理，TS 在打开时处理未刷新源，原生轮询快照。Dev/发行浏览器传输由宿主接线 | 手动更新某源或启用的 publisher，轮询收到的任务，显示最近状态和进度 |
| 匹配、候选、下载与预览 | AppID 匹配，Core 解析候选和镜像，生成选择 ID、操作和阻断原因。下载/解包独立于候选发现 | 显示候选/诊断、组合视图、原生选择和手工直链 | 同样使用 `PatchActions`，TS 的共享 UI 主要服务 Decky | 来源页管理全局源。当前本地上传入口不选取订阅源候选 |
| 补丁执行与取消 | Core 按实例重新验证并写入，ZIP 直接读取，EXE worker 静态列举和读取。请求、游戏、日志和缓存有不同层级的锁 | 原生/Remote 共用 AppTasks，CoreTask 管 JSONL 进度、取消和终态 | 共用 TaskManager 安装槽，前台 TS 与后台 web 各自观察凭据 | 接收本地文件，关联上传收据、任务、取消与结果 |
| 日志、检测、恢复 | `TransactionSnapshot` 与文件证据供投影，`list_transactions` 供记录。生产恢复整理中断的 direct 事务，旧式回滚不由当前恢复入口触发 | 按实例显示核心记录和恢复结果，独立做何时显示整理入口 | 记录读取缓存在常驻会话，同样有本地「是否可整理」判定 | 只展示该会话任务的结果，关闭会话后使用本机历史查看 |
| 下载缓存、匹配缓存与备份 | `CacheService`、来源 store 和 `BackupService` 掌管三个不同范围，读清单和实际清理结果分开。自动清理从传入策略判定 | CacheModel 与设置页调用受限命令，游戏缓存清理后刷新库。自动清理设置由客户端持久化 | Cache RPC 按忙碌状态保护写入，保留 Core 部分清理结果。一部分安装回执提供安装后清理结果 | 无这些平台维护入口 |
| 应用自更新和本机维护 | 核心安装包中的 v5 能力用于更新后启动检查。交付脚本生成版本、清单及摘要。应用替换由平台执行 | 原生 AppUpdate 比较 Release 后准备更新，退出收尾后由 PowerShell 助手替换、探测和恢复 | Python 检测、维护 gate、分离 worker 与 Loader/Steam 重启，终端与 GUI 复用安装引擎 | 宿主关闭或替换时其 LAN 服务随之结束 |
| LAN 安全与暂存 | 只接受宿主确定的 state dir 与上传 ID，重新校验归档和实例。CLI 领域错误反馈给宿主 | `remote_server.dart` 验证访问码、会话、Host/Origin 和上传边界，主进程管理回执与暂存 | `remote_server.py` 承担对应 HTTP 边界，暂存文件符合 Deck 用户权限及所有权策略 | 浏览器处理路由、选择、网络失败、任务编号和 UI 状态 |
| 协议、产物和验证 | `crates/protocol` 定义 wire，`contract-gen` 生成约束、TS/Python、Flutter 使用的 schema 和夹具。Cargo 管应用版本 | Flutter 发布包捆绑 CLI、worker 和 Web dist，NSIS/便携 ZIP 各有入口 | 插件 ZIP 捆绑 Linux CLI/worker、协议与 Web dist，运行时清单校验文件 | 在两个应用包中使用同一套 Vue 源码产物，HTTP 契约由现有两宿主实现与测试验证 |

Core 入口与文件见 [Steam](../../../crates/core/src/steam.rs) · [元数据](../../../crates/core/src/steam_metadata.rs) · [封面](../../../crates/core/src/steam_artwork.rs) · [投影](../../../crates/core/src/projection.rs) · [安装服务](../../../crates/core/src/installer/service.rs) · [CLI dispatch](../../../crates/cli/src/main.rs) · [CLI runtime](../../../crates/cli/src/runtime.rs) · [协议生成器](../../../crates/contract-gen/src/main.rs)。

宿主与界面见 [Windows runner](../../../apps/windows-flutter/windows/runner/main.cpp) · [Windows 应用入口](../../../apps/windows-flutter/lib/main.dart) · [AppModel](../../../apps/windows-flutter/lib/models/app_model.dart) · [Windows WebView](../../../apps/windows-flutter/lib/host/source_browser.dart) · [Windows Artwork](../../../apps/windows-flutter/lib/host/steam_artwork.dart) · [Decky RPC](../../../apps/decky/main.py) · [Decky Bridge](../../../apps/decky/backend/bridge.py) · [Decky CEF](../../../apps/decky/backend/source_browser.py) · [Decky Artwork](../../../apps/decky/src/game-artwork.tsx) · [Remote UI](../../../apps/remote-web/src/App.vue)。

## 状态、键与刷新责任

| 数据或状态 | 权威和键 | 读取和失效 |
| --- | --- | --- |
| Steam 安装实例及游戏事实 | 当前可信 Steam 库的 manifest、目录和 appinfo，`instance_id` 包含 AppID、库和安装路径 | 扫描/定向投影重读 Steam，安装服务在目标执行前重新扫描 |
| 来源设置与脚本 | Core `sources/rust-v1` 内的 settings、Lua 脚本和解析指纹，按 `source_id` / Settings 版本 | 脚本变更时旧解析证据应失效。宿主设置回执先于后续列表和行刷新 |
| 来源索引、详情与匹配 | Core store。索引按来源和发布版本、详情按来源和条目键、匹配按 AppID。设置写入短锁，抓取期间不持设置锁 | 源发布状态、匹配事件、只读投影分别来自 Core。客户端需要接受当前版本的结果。由 `affected_appids` 将来源变更映射到受影响的实例行 |
| 安装执行、记录和现时检测 | `InstallerOutcome` 提供本次调用终态，`installer/rust-v1/journal.sqlite` 有实例、事务及可能的选择/内容身份；现时文件证据独立校验 | 原生或 Remote 消费任务结果，原生从日志与投影重建。完整写入时历史仍可能写失败 |
| 宿主任务、设置和自更新执行 | Windows 任务主要为进程内句柄；Decky `host-v3/tasks.json` 是短期回执。自动清理偏好、自更新会话和平台进程有独立状态 | 已完成任务按各宿主的生命周期读取和裁剪。切回页面与重建进程应回到 Core 读模型。用户的筛选、展开、弹窗、页面任务节奏仍由 UI 管理 |
| 缓存或备份占用 | Core 对可清理范围的只读清单及清理结果 | 由用户入口或安装成功后的策略触发。匹配缓存、归档下载缓存、历史和备份分别具有独立删除语义 |
| HTTP 会话和上传 | Remote 宿主保存 `game_id → instance_id`、短期任务访问和暂存 | 页面轮询任务且可找回当前上传收据。关闭 Remote 释放会话。进入共享安装槽的任务由宿主收尾 |

源码见 [来源持久层](../../../crates/core/src/sources/store.rs) · [索引更新](../../../crates/core/src/sources/update.rs) · [匹配与详情](../../../crates/core/src/sources/matching.rs) · [Core 源快照](../../../crates/core/src/sources/snapshot.rs) · [事务](../../../crates/core/src/install.rs) · [缓存](../../../crates/core/src/installer/cache.rs) · [备份](../../../crates/core/src/installer/backup.rs) · [Decky 任务快照](../../../apps/decky/backend/tasks.py)。

两个容易混淆的实例情形需要单列：

- 同 AppID 的不同库合法共享来源匹配和图像。候选是否适用于某实例，以及该实例实际写入了哪些内容，分别依赖实例元数据和安装证据。批量匹配在 `matching::dedupe_games` 以 AppID 保留第一个 `GameQuery`。查询可能携带实例相关的名称与 DLC 线索，因此两个库提供不同线索时，匹配候选是否受输入顺序影响有源码可疑点，待用差异夹具确认。应先验证共享匹配的查询输入是否需要收敛，已确认的独立安装语义不变。[CLI 查询构造](../../../crates/cli/src/runtime.rs) · [Core 匹配](../../../crates/core/src/sources/matching.rs)
- Windows 原生实际用到 Core 本地化名称和 Steam 根语言，同时使用自身展示所需的图像路径与缓存。Decky 的 Hero 是 Steam 原生视图资源。现有 Remote 只需要 poster。三者共用 AppID 及一致的语言/实例来源，图像布局、格式和查找差异有相应平台消费者契约。待有一致性缺陷或可测收益时再单独处理 Windows 的重复候选查找。[Windows Artwork](../../../apps/windows-flutter/lib/host/steam_artwork.dart) · [Decky Artwork](../../../apps/decky/src/game-artwork.tsx) · [Core Poster](../../../crates/core/src/steam_artwork.rs)

## 跨边界发现与优先级

| 优先级和证据 | 当前行为与影响 | 建议收敛 |
| --- | --- | --- |
| **P1 · 安装状态与所有权**，真实隔离 CLI + TS 合成快照 | 本地写入与日志存在，Core 游戏行没有本地安装字段。Decky 打开的页面缺失重读，原生任务归属不明时可以走取消。Windows 已有回调，但事务读取失败会跳过游戏投影 | 按[首阶段设计](design.md#第一阶段-api-与数据契约)实现实例级完成证据、共享终态重读与 Decky 原生任务归属 |
| **P2 · 旧来源投影可越过保存**，合成回包已复现 Decky TS，其他路径为静态风险 | `projectRows` 先 `mergeInstances` 后把不同的 `settings_revision` 写入快照。脚本保存清掉旧候选后，较晚到达的旧投影会把版本和候选写回。Decky Python `_on_event/_finish_result` 与 Windows `AppModel.project/startSource` 也直接接收版本。设置修订无法表达同一配置下的所有索引刷新 | 优先在合并业务内容前检查设置修订，按请求与受影响区域约束同版本回包与任务事件。继续呈现任务进度，避免从错序回包恢复可执行的旧候选。用两端并发夹具分别验证 |
| **P2 · 来源写入与感知间有断点**，Decky 部分路径静态，终态读失败已合成复现 | Remote 四种普通来源设置写入以 `refresh=False` 交接，Core 与 Python 有设置版本，当前已打开的 Native TS 轮询只接收到任务，没有设置提交消息。来源任务被标为已消费后若读摘要失败，后续轮询同一任务不会再读，受影响实例甚至未开始投影。Windows 普通设置共享 AppModel，但任务读失败仍多为调试日志 | 让设置提交结果成为来源读取失效的依据，在现有来源刷新边界读取对应版本。任务已消费与读模型已追上分别判断，持有尚未完成的重读，允许后续有效触发收敛 |
| **P2 · 游戏缓存清理后库读取被忙碌判定跳过**，合成 Decky 会话已复现，Windows 为静态风险 | Decky `GlobalCache.cleanGameCache` 在 `session.work` 内调用 `session.refresh`，刷新看到本次清理持有的 `busy` 直接返回。缓存占用和来源摘要可以更新，游戏行未重读。Windows `CacheModel` 的回调在整库扫描已经进行时也会直接返回，旧扫描可能随后提交 | Decky 先完成清理再触发库读，失败反馈仍单列。Windows 若已在扫描，复用待重读标记。覆盖缓存状态、游戏行和当前选择的一致性 |
| **P2 · 领域规则在 UI 重复**，源码证据 | Dart/TS 都按 `hgamer` 排序/过滤，但 Core `summary_from_record` 已管 publisher 和补查归并。两原生也各自写了 direct 记录整理的状态规则。重复逻辑随新来源角色、保留缓存或恢复改变会漂移 | 让 Core 匹配输出负责角色顺序，让同一个 Core 谓词负责可整理记录，界面继续负责分组、翻译、确认和交互 |
| **P3 · 共享应用服务编排还在 CLI**，源码证据 | `execute_controlled` 组装来源/事务快照并挂持久匹配。`update_source_impl` 比较索引版本、选订阅游戏、回填匹配并算 `affected_appids`。索引可以先发布，后续匹配错误会使整次 CLI 调用以错误终止，终态不会产生完整的受影响列表 | 先移动已有纯读取组合，再把来源发布后的受影响范围及回填归到 Core，验证索引已写但回填失败的事实可分别观察。宿主保留当前扫描接线、生命周期调度与传输 |
| **P4 · 自动更新和待匹配资格重复**，源码证据 | Windows `dueSources`、Decky `due_source_ids` 与 `checkUnrefreshedSources` 分别判断来源角色、启用和首次/到期资格。两端也各自筛选待匹配的已安装实例 | [P4](design.md#p4-来源自动调度资格) 明确两端的触发语义与验收后，由 Core 给出资格，宿主保留何时调度及并发去重 |
| **随契约修改 · 活跃协议文档漂移**，源码与文档对照 | 桌面和 Decky 正式握手仍使用 v5，实际协议有 28 个方法，`projection=3` / `actions=2` / `outcome=1` / `request_validation=3`。协议 README 仍同时写 21 个方法和两组版本号，历史交接文档也存在已转移职责。生成检查无法发现手写文档冲突 | 随 P1 投影契约修改修正文档，并引用已有生成的 method 与版本清单作为枚举。历史阶段保留原记录，用索引标明当前所有者 |

重点路径 [Decky session](../../../apps/decky/src/session.ts) · [Decky 缓存入口](../../../apps/decky/src/index.tsx) · [Decky 来源写入](../../../apps/decky/backend/source_service.py) · [Decky Remote 来源 API](../../../apps/decky/backend/remote_server.py) · [Windows AppModel](../../../apps/windows-flutter/lib/models/app_model.dart) · [Dart 展示](../../../apps/windows-flutter/lib/presentation/library_presentation.dart) · [TS 展示](../../../packages/ui/src/index.ts) · [CLI 编排](../../../crates/cli/src/runtime.rs) · [实际协议](../../../crates/protocol/src/lib.rs) · [协议 README](../../../packages/contracts/README.md)。

## 历史复盘

| 阶段 | 当时的取舍与实证 | 当前兑现与遗留 |
| --- | --- | --- |
| Rust 安装器与领域收敛，`e77d0a8`、`19ffc8a`、`9b5c4f8` | 将安装、投影、缓存和可用动作收进 Rust，双端消费同一协议。P6 记录当时双端最终包及测试 | Core 仍是安装和动作规则所有者。宿主的生命周期和 UI 更新读模型继续存在。历史只覆盖当时入口。后来新增的 Remote 上传应纳入跨入口验收。[收敛设计](../rust-core-consolidation/design.md) · [收敛施工](../rust-core-consolidation/progress.md) |
| 来源缓存、增量匹配与 v5 | 按来源版本发布索引，匹配按 AppID，文件操作按实例。通过保留最近可用数据处理网络失败。曾验收 Core、部分真实站点与 Deck 冒烟 | 当前 store、匹配和 wire 延续该语义。消费端围绕失败和保存仍各自应用旧数据策略，晚到的旧结果可重新显示。原功能记录明确了 Windows 与完整设备矩阵的原有边界。[来源设计](../source-cache-matching-refactor/design.md) · [来源施工](../source-cache-matching-refactor/progress.md) |
| 静态目录退役，`e75ca87` | 公共产品入口统一通过动态来源；旧事务及恢复材料保留，以免影响既有状态。此前验证了隔离 Windows 包及 CLI 端到端 | 现有候选生成来自来源状态，不能依赖一个可供 Remote 上传反查的静态补丁总表。旧 release ID 和事务保留用于读取/兼容。[退役设计](../remove-static-catalog/design.md) · [验收记录](../remove-static-catalog/progress.md) |
| 双平台自更新及应用生命周期 | Windows 独立 PowerShell 助手等实际进程退出。Decky GUI 重用 terminal installer/Loader 引擎，取消业务与重载有平台门槛 | 两端仍共享版本/Release 样例与发布规则。执行、回滚和原生生命周期继续各自掌管。不能复用补丁安装的恢复语义解释应用本体的回滚。[自更新设计](../client-self-update/design.md) · [Decky 更新施工](../decky-debug-update/progress.md) |
| 单一 ZIP / EXE 纯提取，`2138e78` | 选定目录直接写入 EXE/ZIP。部分写入保留，日志保存失败不改判文件写入。统一路径带来的行为变更经过生产提取样本核对 | 现在 native 与 Remote 都走相同提取服务，部署与真实游戏内生效仍以各次验收范围为准。把「任务成功」「记录写成」和「现在文件还一致」放进不同字段才符合这次取舍。[纯解压计划](../generic-exe-installation/archive-extraction-plan.md) · [施工记录](../generic-exe-installation/progress.md) |
| 来源 Index/Detail 和单文件 Lua，`04788db`、`d7a8df7` | 统一索引、详情与 Lua Step，自描述 Lua 通过同一宿主 API 恢复内置/导入来源。支持 Steam 本体和 DLC 元数据参与匹配 | 脚本身份和索引是分开的版本事实。保存脚本后丢弃旧候选的 UI 逻辑已有，仍需在返回边界拒绝旧版本，以兑现这条规则。[统一来源模型](../unified-source-index-detail/design.md) · [Lua 导入施工](../simplified-script-source-import/progress.md) |
| Remote 来源和上传，`e7abacd`、`4df0be3` | 复用宿主域操作、LAN 会话与安装槽。双向物理局域网验收 ZIP/EXE/ZIP64，并核对文件摘要、事务和暂存 | 上传历史验证了写入与回执。Windows 用生产 Flutter 验收进程，未验证原生窗口。Deck 原生验证覆盖 Remote 设置和 RPC。已开启的原生库/详情自动收敛，应作为独立验收项。来源设置保存也需要覆盖「Remote 写、原生读」的逆向验证。[Remote 来源施工](../remote-source-management/progress.md) · [上传施工](../remote-patch-installation/progress.md) |
| CI 精简与 Remote Vue，`e9a09f4`、`9c3c445` | 按依赖筛选 CI，标签跑双端构建。Vue 共用页面产物和 HTTP 契约，覆盖浏览器交互并新增本地 Steam 封面接口 | 运行时行为有契约和打包检查。新加入的协同状态变化需单列宿主 + 原生消费者验证。Web 构建或页面自动化只证明对应验证层。[CI 验证口径](../patchhub-ci-fix/local-ci-validation.md) · [Vue 施工](../remote-web-vue/progress.md) |

### 验收经验

- **新增入口按写端到读端验收。** 除当前任务回执，逐项验证两个原生原有页面、同会话重开、进程重启和不同 Steam 库实例。联网来源至少覆盖普通设置提交、脚本替换和后台索引发布三条不同写入路径。
- **合并读取要覆盖时序。** 夹具应能指定旧投影最后回包、终态后第一次重读失败、连续写入以及缓存无效。记录每一步观察到的是业务状态、任务结果还是界面反馈。
- **交付证据分层。** Core/协议验证检查事实与形状，宿主测试检查权限/进程/桥接，页面检查检查数据到视图的传播，平台和真实样本单独验收。已发布版本、CI 通过、DLL/worker 或网页资源随包的证明可继续作为交付层证据。
- **当前 CI 的侧重点是构建和协议。** Windows CI 使用 `-ProtocolTestsOnly`，Decky Python 线上步骤执行生成契约和真实 Core 扫描/错误 RPC。完整原生页面、任务时序和跨入口交互需按改动本地定向执行。Windows 设置页基线夹具在初次游戏库导航失败，单项重跑相同。临时副本显式等待异步初始化后，整条缓存导航验证通过。具体命令见[进展](progress.md)。[当前工作流](../../../.github/workflows/ci.yml) · [Windows 构建脚本](../../../scripts/build-windows-flutter.ps1) · [设置页夹具](../../../apps/windows-flutter/test/settings_page_test.dart)

## 明确保留的边界

- **应用本身的更新继续独立。** 两端共用版本约束和 Release 样例，平台各自保护进程、注册信息、Loader 和重启。需要更新的 Core 可能已经无法启动，应用更新入口必须能在这样的环境成立。[Windows 更新](../../../apps/windows-flutter/lib/host/app_update.dart) · [Decky 更新](../../../apps/decky/backend/app_update.py) · [Windows 助手](../../../scripts/windows-update.ps1) · [Decky 安装器](../../../scripts/install-decky.py)
- **下载缓存、来源数据和旧备份仍分别维护。** 它们有不同的安全边界、删除后的业务影响和锁。阶段一只修安装事实读取，阶段二实测读取与清理交错。Core 继续报告清理范围与结果，宿主继续选择清理策略及展示重读。[缓存服务](../../../crates/core/src/installer/cache.rs) · [备份服务](../../../crates/core/src/installer/backup.rs) · [Windows CacheModel](../../../apps/windows-flutter/lib/models/cache_model.dart)
- **浏览器与 LAN 仍是宿主能力。** Core 输入包含可信状态路径和受限上传 ID。WebView 与 CEF 承担实际浏览器请求、目标窗口和关闭，LAN 认证及任务可见性由 HTTP 宿主控制。现有本地上传目录耦合先保留，变动必须同时验证路径、所有权、暂存清理和安全的重放语义。[Core 本地归档](../../../crates/core/src/installer/service.rs) · [Windows Remote](../../../apps/windows-flutter/lib/host/remote_server.dart) · [Decky Remote](../../../apps/decky/backend/remote_server.py)
- **构建与交付仍由仓库脚本和 CI 执行。** 当前版本来自 Cargo workspace。源和协议路径触发双方客户端验证，标签触发完整构建和 Core/worker 同包。同步方案的 CI 需测试生成物和消费者，再测两端同版本安装包。现阶段仅核对本地路径选择和版本一致性。[CI](../../../.github/workflows/ci.yml) · [选 job](../../../.github/ci/select_jobs.py) · [版本](../../../scripts/project_version.py) · [打包](../../../scripts/package-artifacts.py)

阶段与接口见[设计](design.md)，执行结果和仍待验证的假设见[进展](progress.md)。
