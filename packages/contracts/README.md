# v5 共享数据契约

本文件是**跨端共享协议参考**（core / Windows 宿主 / Decky 桥接共用），冻结 `protocol_version = 5` 的传输、方法白名单、事件与终态形状。**仅支持 v5**：旧版本或未来版本 的请求一律以 `unsupported_protocol` 拒绝，不设兼容路由。

权威契约见 [P1 契约](../../docs/features/source-cache-matching-refactor/p1-contract.md) 与 [P4 宿主落点](../../docs/features/source-cache-matching-refactor/p4-host-map.md)，唯一 wire 类型与校验位于 `crates/protocol`。`crates/contract-gen` 由 Rust 类型确定性生成 [JSON Schema](generated/v5.schema.json)、[TypeScript](generated/protocol.ts) 与 [Python 纯数据](generated/protocol.py)，双端共用 [夹具](fixtures/v5/cases.json)。

生成：`cargo run --locked -p patchhub-contract-gen -- generate`；检查：`cargo run --locked -p patchhub-contract-gen -- check`。生成器不打入插件，core 不依赖 wire 协议。

当前使用 v5 信封，契约版本为 `projection_version=4`、`actions_version=2`、`outcome_version=1`、`request_validation_version=3`。`scan` 和 `project_instances` 的实例都带有 `installation`。`source_patch_verified` 表示本次投影发现了已验证的来源候选。`local_archive` 为 `null` 或同一 Steam 库实例当前可确认的本地提交，包含 `transaction_id` 和 Unix 秒单位的 `completed_at`。本地提交记录描述完成写入的时间，当前文件状态由候选检测提供。

`list_sources` 返回同一次读取的 `settings_revision`、`sources` 与 `automatic_updates`。宿主用 `on_open` 和 `periodic` 选择当前触发时机，并按自身任务状态去重。`scan.pending_match_instances` 给出可以自动匹配的已安装实例。实例 `discovery` 和流式 `match_update` 可以提供 `source_revisions`，供客户端判断候选是否比已应用结果旧。`list_transactions` 的记录带 `can_finalize_interrupted_direct`，使用与生产 `recover` 相同的 Core 谓词。

`scan.steam_languages` 按规范化 Steam 根路径返回界面语言，供游戏图片与名称共享语言依据；它不依赖某款游戏是否具有本地化名称。补丁匹配不再接受语言偏好，安装不再读取或比较 appmanifest 语言，补丁来源语言元数据和内容身份继续保留。

## 传输与信封

- stdin/stdout **单行 JSON-lines**，一行一个对象；单行错误不终止后续请求。包含行末一个 LF，不设固定整行大小上限。
- 请求：`{protocol_version, request_id, method, params}`，`deny_unknown_fields`；`request_id` 1–128 字节、非空、无控制字符；Steam instance_id 保留完整路径身份，单独上限 16 KiB，其余业务 ID 256 字节。
- 响应成功：`{protocol_version, request_id, ok:true, result}`；失败：`{protocol_version, request_id, ok:false, error:{code, detail?}}`。`detail` 可选、完整不截断的底层诊断；无法解析的输入 `request_id` 为 null。
- 宿主固定注入必需的 `params.host`，包含 `roots`/`state_dir`/`platform` 三字段；可空路径也必须显式给出 null；UI 只传实例、选择与受限操作意图，不传配方/目标路径/任意 URL。

## 执行面

- `serve`：一次性短调用（扫描/投影、能力、来源读写、缓存清理）。
- `serve-task`：单任务、可取消、可流式（`install_patch`、`update_source`、`match_games`、`rematch_game`），一个任务一个子进程。任务面方法经 `serve` 调用一律拒绝并返回 `task_required`。
- 任务控制通道（非 JSON-RPC 方法）：`serve-task` stdin 行 `cancel`（先持久撤销再停获取/worker）；stdin EOF 等价 `cancel` 并回收 worker 进程组。

## 方法白名单（21）

与 `get_capabilities.methods` 精确一致：

- 安装器/只读面（12）：`get_capabilities`、`scan`、`project_instances`、`preview`、`install_patch`、`list_transactions`、`recover`、`discard_plan`、`cleanup_cache`、`cache_status`、`backup_status`、`cleanup_backups`。
- 来源面（9）：`list_sources`、`list_game_sources`、`set_source_enabled`、`set_game_source`、`add_source`、`set_source_update_interval`、`update_source`、`match_games`、`rematch_game`。

旧 `refresh_sources`/`scan_sources`/`discover_game` 已删除，调用返回 `unsupported_method`；更早的 `plan_install` 等已删除方法同样如此。

`get_capabilities` 是唯一能力协商入口，返回 installer、sources 与 methods。contracts 版本为 projection=3、actions=2、outcome=1、request_validation=3。唯一安装入口为任务通道的 `install_patch`。业务参数包括 `instance_id`、`operation`、`cleanup_policy`，以及 `selection_id`、`manual_download`、`local_archive` 中的一项。缺少安装项返回 `selection_required`。幂等 ID 使用外层 `request_id`。`preview` 接受 `instance_id` 与 `selection_id`。`release_id` 作为结果和历史事务身份。`PatchActions` 包含 automatic、reinstall、overwrite 和 primary。

来源面参数与结果：

- `project_instances {instance_ids: string[]}` → `{settings_revision: number|null, instances: InstanceProjection[]}`（只投影请求的实例，缺失实例 `instance_not_found`）。
- `set_source_update_interval {source_id, interval_hours}`（`0`=关闭）→ `{settings_revision, source_id, interval_hours}`。
- `update_source {source_id, force?}`（仅 `serve-task`）→ `SourceUpdateResult{source_id, settings_revision, status: SourceStatus, revision, complete, affected_appids}`。
- `match_games {instances?, name_hints?, force_details?}`（仅 `serve-task`；instances 缺省=当前库全部 installed）→ `{settings_revision, source_revisions, results: GameMatch[]}`。
- `rematch_game {instance_id?|appid?, name_hints?}`（仅 `serve-task`，二者至少一个）→ 同上；未安装游戏可用 appid+空名。
- `GameMatch{appid, instance_id?, status, candidates, diagnostics, source_revisions}`，status 六态：`pending|publisher_match|fallback_match|no_match|incomplete|failed`。
- `list_sources` 的 `SourceSummary` 新增 `revision`、`complete`、`interval_hours`、`next_due_at?`；到期时间只由 `checked_at + interval_hours*3600` 派生，不单独持久化。

`scan.result` 每行含 `game`、`match_status`、`patches`、`discovery`。`patches[].actions` 是必需动作 DTO，包含 automatic、reinstall、overwrite 的可用性与结构化阻断，以及 primary 的 operation、label、input。`scan` 是整库只读投影，`discovery` 来自持久化匹配记录。无记录时为 `pending` 且候选为空。`preview.result` 只读，`executable` 恒为 `false`。

## 事件

四类事件均为平铺 JSONL 任务通道事件，`(request_id, sequence)` 用于去重，`sequence` 从 0 起严格递增、每任务独立；宿主只发 payload，由 `serve-task` 外层注入 `protocol_version`/`request_id`/`sequence`。

- `install_progress`：`instance_id`、`selection_id?`、`stage`、`substage?`、`bytes_done`、`total_bytes?`、`files_done`、`total_files?`、`current_file?`、`archive_bytes?`。`stage`（9）：`connecting`、`downloading`、`validating`、`reading_archive`、`extracting`、`planning`、`applying`、`rolling_back`、`cleanup`。内部子状态 `backing_up`/`writing`/`committing` 折叠为 `applying`，仅以 `substage` 诊断；`bytes_done` 随阶段可重置为 0，未知总量为 `null`。
- `source_progress`：`source_id`、`phase:"index"|"details"|"matched"`、`completed`、`total`、`running`、`settings_revision`。索引更新与详情/匹配阶段明确区分，界面不得把整条任务宣称为纯离线。
- `source_update`：`source_id`、`status: SourceStatus`、`settings_revision`；`update_source` 终态回显。
- `match_progress`：`phase:"inventory"|"index"|"details"|"fallback"`、`completed`、`total`、`running`、`settings_revision`。
- `match_update`：`instance_id?`、`appid`、`status`（`GameMatch` 六态）、`candidates`、`diagnostics`、`settings_revision`。

## 终态：`InstallerOutcome`

新安装终态保留原事务字段，并包含 `disposition`（completed/cancelled/failed）、`cause`、`recovery` 和 `cleanup`。EXE/ZIP 均为 direct 纯提取；未完成可返回 state=failed，已写入文件不自动恢复。用户取消以 disposition=cancelled 单列，部分写入时 cause.code=cancelled_incomplete；宿主不能把它显示为“安全取消”。completed 的辅助 warning 保留在 error 中，不能改判提取结果。历史 Transaction 保留原 error 字符串。活动同 request_id 由 OS 锁拒绝，完成记录重放；释放所有权后的旧非终态可用同 ID 重新提取，不需先恢复旧状态。

计划建立前失败返回 `ok:false + error{code,detail?}`。DomainError 代码为开放字符串，宿主保留未知合法代码，不能把 detail 或历史错误文本解释成权限。

## 能力与错误

- `get_capabilities.sources`（v5）：`index_schema_version`、`detail_schema_version`、`match_schema_version`、`schedule_schema_version`、`adapter_version`、`parser_version`、`encoding_version`（除 `parser_version=2` 外均为 1）与 9 个来源方法；`validate_capabilities` 要求版本与 methods 精确一致。生命周期写入前校验版本、methods、四项 contracts 版本及全部 installer/source 版本；不匹配必须先于状态目录创建或修改。
- `get_capabilities.installer.links.*.available`（按平台探针）决定是否可安装；`formats` 仅表示核心支持该类格式，不代表本机可用。隔离缺失只阻断对应 EXE，来源页与动态 ZIP 路线保留。
- 新增/冻结错误码：`unsupported_protocol`、`capability_mismatch`、`installer_schema_unsupported`、`cleanup_failed`、`task_required`、`unknown_source`、`source_not_indexable`、`instance_required`、`instance_not_found`。契约不匹配明确报错并保留真实 `detail`，不做“仅静态扫描”降级。

## 动态来源与本地事务

客户端只内置来源规则和解析脚本。`selection_id` 标识已选来源补丁，`manual_download` 提供来源候选的显式下载直链。`local_archive: { upload_id, format }` 指向宿主暂存文件，`upload_id` 为小写标准 UUID v4，`format` 为 `exe` 或 `zip`。核心从状态目录的 `host-v3/remote-uploads/` 读取文件，要求 `operation: overwrite` 和 `cleanup_policy: disabled`。本地包的进度和结果中 `selection_id` 为 `null`。

历史事务及本地 InstallPlan 的 release_id、catalog_revision 等已存储字段保留原序列化契约并只读展示。生产 recover 仅将已中断的 direct 记录标为未完成；不恢复或删除 legacy 文件/备份，也不改写其历史状态。新安装只校验实际输入、目标目录与文件写入，不依赖游戏事实、行为报告或旧计划授权。详见[单一纯解压设计](../../docs/features/generic-exe-installation/design.md)；[静态目录退役设计](../../docs/features/remove-static-catalog/design.md)保留原阶段范围。
