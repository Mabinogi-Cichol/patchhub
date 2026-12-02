# Core 能力与安装状态同步设计

## 目标与范围

Core 提供权威业务事实和可重读的投影。Windows、Decky 与 Remote 提供各自的操作入口、任务生命周期与交互界面。阶段划分依据[全仓库职责和迁移复盘](architecture-review.md)。P1 优先解决安装状态，P2 和 P3 分别处理读模型与业务编排。P4 的来源调度资格提取先验证双端触发语义。

首阶段让 Windows 和 Steam Deck 原生 App 显示 Remote 安装结果及该 Steam 库实例的可重读记录。页面区分三种事实：

- **来源候选已安装**来自当前 Core 候选检测，可进入现有“已安装补丁”筛选。
- **本地补丁安装完成**来自 Core 的当前提交记录，显示为实例状态，可打开对应操作记录。其时间是当时完成写入的时间。当前文件是否仍一致、补丁来源和游戏内是否生效，凭此记录无法判定。第一阶段保留已安装筛选的文件检测口径。
- **读取或安装结果**来自当前任务和读取状态。部分写入、历史保存失败和重新读取失败各有自己的说明。错误或取消没有生成本地成功记录。

已知来源选择与没有来源归属的本地归档可以在同一游戏出现。当前上传 API 只具备本地归档的证据。即使测试人员知道归档就是某来源版本，上传后仍显示本地安装完成，候选卡保留 Core 当下给出的检测。来源识别需要独立的可信绑定，当前来源通常只有 URL，阶段一不增加选择声明、按文件名猜测或联网比对。依据见[现状调研](research.md)。

## 五项职责问题与实施阶段

| 职责问题 | 目标所有者 | 对应阶段 |
| --- | --- | --- |
| 本地安装已记账，实例投影没有独立状态 | Core 根据同实例事务输出本地完成事实，原生端展示 | [P1 安装状态闭环](#p1-安装状态闭环) |
| 操作后的重读散在页面和入口回调，后台写入可能丢失刷新 | 宿主发布变化，应用模型负责重读与合并，页面展示结果 | [P1 安装状态闭环](#p1-安装状态闭环) · [P2 来源和缓存状态及共享规则](#p2-来源和缓存状态及共享规则) |
| CLI 决定来源发布后是否及对哪些游戏重匹配 | Core 决定回填范围，CLI 派发请求并编码结果 | [P3 Core 业务编排](#p3-core-业务编排) |
| 两个原生端重复判断候选补查优先级和哪些中断记录可整理 | Core 输出角色匹配结果与可整理规则，客户端管理按钮、文案与确认 | [P2 来源和缓存状态及共享规则](#p2-来源和缓存状态及共享规则) |
| Windows 与 Decky 各自挑选首次、到期更新和待匹配对象 | Core 给出符合条件的工作，平台宿主决定触发时机、互斥及执行 | [P4 来源自动调度资格](#p4-来源自动调度资格) |

## 模块与依赖

| 落点 | 职责 | 依赖 |
| --- | --- | --- |
| `crates/core/src/projection.rs` | 从同一只读快照投影实例安装事实和来源候选状态 | `install::TransactionSnapshot`、`detection`、Steam 和来源快照 |
| `crates/core/src/installer/`、`install.rs` | 执行、保存终态与文件证明、展示可整理事务的业务规则 | 已验证的宿主上下文、文件和 worker |
| `crates/protocol`、`crates/cli` | 发布 Core 投影的 wire 契约，接线输入、宿主能力、worker、进度和取消 | protocol 与 CLI 依赖 Core，Core 不依赖 wire |
| `apps/windows-flutter/lib/models/app_model.dart` 及 `host/` | 共用安装任务完成后的刷新，提交 InstanceProjection 与操作记录，管理 Windows 子进程和 LAN 边界 | CLI，应用生命周期 |
| `apps/decky/main.py`、`backend/tasks.py`、`src/session.ts`、`src/task-controller.ts` | Python 发布安装读取版本与原生/Remote 任务归属；TS 在可见页面按版本重读，并保留自己的进度、反馈和导航 | CLI、Decky RPC |
| `apps/remote-web/src/install/` | 继续显示上传进度、任务终态及取消，由宿主决定写入权限和实例 | 两平台的 Remote HTTP |

## 第一阶段 API 与数据契约

把共用语义追加到现有的 `InstanceProjection`。全量 `scan` 和定向 `project_instances` 使用同一个实现。

```rust
// crates/core/src/projection.rs
pub struct InstanceInstallation {
    pub source_patch_verified: bool,
    pub local_archive: Option<LocalArchiveCommit>,
}

pub struct LocalArchiveCommit {
    pub transaction_id: String,
    pub completed_at: u64,
}

pub struct InstanceProjection {
    // 现有 game、patches、discovery 等字段
    pub installation: InstanceInstallation,
}

fn project_installation(
    game: &GameInstall,
    patches: &[PatchMatch],
    snapshot: &TransactionSnapshot,
) -> InstanceInstallation;
```

- `source_patch_verified` 复用本次 `patches` 的 `installed_managed` / `installed_external`，不额外扫文件。两端列表和筛选消费它。实例视图在已验证候选之外独立显示本地提交，`discovery`、候选 `detection` 和动作选择仍从其各自字段读取。
- `local_archive` 取同一 `instance_id` 当前可证实的本地 `committed` 事务。依现有生产写入契约，`direct=true`、没有 `selection_id` 且有持久内容身份的提交记录可识别为无候选绑定的直接安装。源安装和原生候选的手工直链都有选择身份。旧历史只在满足该契约时投影，不用 release 前缀猜测候选或客户端。排除 `superseded`、失败和回滚。已读快照存在歧义或无法确认最新记录时，沿用事务诊断与历史记录入口，避免从更旧的事务回填当前成功。
- `completed_at` 取该提交记录的 `updated_at`，仅用于可读时间。安装未完成时历史中的上次有效提交仍可显示为上次操作，失败原因和遗留文件情况从本次任务或记录读出。`local_archive=None` 表示当前投影无可报告的本地完成证据，包含从未安装、已被更新和不可读取等情况，界面结合诊断和读错误显示。所有决定按完整 `instance_id`，AppID 仍用作来源匹配、订阅和 artwork 的键。
- 由已处理的任务状态和 Core 证据共同驱动刷新。候选查询失败时可以保留旧卡供查阅，旧卡不得把安装信号反写到新实例摘要。某张保留的卡缺当前投影时，当前检测显示未知。验证第一批结果包含变更文件及来源失败并发的情况。

```dart
// Windows AppModel，订阅统一 AppTasks 安装完成，恢复入口显式调用
Future<void> refreshInstallation(Set<String> instanceIds);
```

```ts
// Decky Native RPC，仅用于读模型失效，不进入协议 v5 或 Remote HTTP
type InstallationRevision = { epoch: string; revision: number };
type InstallTaskOrigin = "native" | "remote";
declare function installation_revision(): Promise<InstallationRevision>;
```

- Windows 在应用模型集中等待安装任务完成并刷新同一实例和操作记录。Remote 回调只负责暂存与 HTTP 任务句柄，原生对话框等待共享刷新结果来显示反馈。记录读取和目标行投影分别报错，前者的失败不会跳过后者。目标行尚未载入时走当前或下一次库扫描，目标已移除时不按 AppID 补行。
- Decky 在现有任务管理器的安装终点发布宿主内存版本，原生/Remote 安装共用终点。实际进入安装任务后的任一终态都使读取失效。恢复请求通过宿主忙碌检查并交给 Core 后，在完成时使读取失效，包括可能已经部分更新记录的错误返回。提交前受拒和上传中断沿用原路径。前后台归属加到现有任务元数据，RPC 控制器只接管原生任务，旧历史缺少来源时保留记录且不会被自动接管。宿主卸载和应用更新仍可按当前语义主动请求取消。
- Decky QAM 游戏列表和游戏详情共享一个版本检查循环。可见时立即查版本，然后按现有空闲轮询量级查询，最后一个订阅离开时停止，返回时立即检查。版本只读内存，无变化时不扫盘。第一次载入或 `epoch` 变化重新基线读取，其他版本变化复用 `readSnapshot` 读取报告和记录。一次全量读覆盖多次后台完成与恢复，无需保存变更队列。游戏页观察版本无需接管 Remote 进度，也不会发送取消。
- 两端复用单飞刷新，记录一次尚未合并的安装失效。先于该终态开始的读不可清除失效，等当前读结束后补一次。Decky 先取得该次将要读取的版本，成功应用对应数据后才推进已见版本，读取中再发生变更则继续补读。Windows 目标行和相同实例的其它投影提交需考虑请求顺序，禁止较早的全量或来源定向读取覆盖新的安装摘要。视图退出或应用关闭时停止提交 UI 更新。刷新出错保留上次成功值和错误提示，下次有效触发再读，任务成功仍按原始终态显示。
- 对持久化失败沿用直接提取的 best-effort 语义。实时任务可报告写入成功且历史保存失败。重开时只有可验证的持久记录可投影，禁止用任务缓存造成功记录或用空快照声称从未写入。

## 调用链与生命周期

现状为 Remote Web → HTTP 宿主 → 平台安装任务 → CLI/Core。Windows 在 Remote 回调里重读记录与单行，Decky 只清暂存。Core 从记录推导来源候选检测，实例没有本地状态字段。原生安装额外依赖页面终态回调触发整库重读。

```mermaid
sequenceDiagram
    actor User as 用户
    participant Web as Remote Web
    participant Host as 平台宿主
    participant Core as CLI / Core
    participant App as 原生 App
    User->>Web: 选择游戏与归档
    Web->>Host: 按 game_id 上传
    Host->>Core: install_patch(instance_id, local_archive)
    Core-->>Host: 安装进度
    Web->>Host: 查询该任务
    Host-->>Web: 任务快照
    Core-->>Host: InstallerOutcome
    par 网页任务结果
        Web->>Host: 查询该任务
        Host-->>Web: 安装终态
    and 原生安装状态
        alt Windows
            Host-->>App: 共享任务完成并使实例失效
        else Steam Deck
            Host->>Host: 推进安装版本
            App->>Host: 检查安装版本
            Host-->>App: epoch 和 revision
        end
        App->>Core: 经宿主读投影及操作记录
        Core-->>App: 实例安装事实、候选和记录
    end
```

原生安装从 App 直接进入同一宿主任务终点。原生/Remote 的安装结果保留各自的进度通道。

```mermaid
flowchart TD
    A["宿主接收上传或原生安装意图"] --> B["Core 验证目标实例与输入"]
    B -->|写入前退出| C["结束任务，保留之前的记录"]
    B -->|可提取| D["锁定目标，直接写入"]
    D -->|完成| E["提交安装记录，返回完成"]
    D -->|取消或错误| F["返回未完成，保留已经写入的文件"]
    D -->|异常退出| G["中断记录可由生产 recover 整理"]
    E --> H["宿主使原生安装视图失效"]
    C --> H
    F --> H
    G --> H
    H --> I["原生取新投影和记录"]
    I -->|读取成功| J["更新当前实例，保留候选匹配语义"]
    I -->|读取失败| K["保留上次快照，显示读错误"]
    K -->|下一次有效刷新| I
    J -->|页面关闭| L["解除订阅，下次打开检查"]
```

## 分阶段改动范围与验收

### P1 安装状态闭环

**改动范围**

- Core `projection.rs` 用同一事务快照构造实例摘要。协议随新增字段提升投影版本，保持 v5 信封，同步能力声明、生成物、夹具和协议参考。现有本地日志无需迁移。Remote HTTP 继续提供原有上传和任务形状。
- Windows 将安装/恢复后的重读放回 AppModel，原生对话框复用其结果，Remote 回调负责上传收尾。Decky 宿主提供安装版本与任务归属，原生会话统一更新记录、列表和详情。Decky 部分写入后取消时使用已有 `installationResult` 展示终态。

**验收标准**

| 场景 | 期望 |
| --- | --- |
| 两端原生 App 已打开，Remote 分别上传 ZIP 和 EXE | 文件写入选中目录，网页报终态，原生列表、详情和记录自动更新。Decky 进入或离开详情、重开 QAM 时，运行中的 Remote 任务继续执行 |
| 页面关闭、同会话重开、完整重启或手动扫描 | 读取已提交历史后恢复本地状态。闭页期间停止轮询。完整退出会结束 Remote 服务，重启验收使用宿主退出前已提交的记录 |
| 同 AppID 多库，或选择后目标实例已移除 | 只写入并更新选中实例。目标已移除时报告实例不存在，另一库维持原结果 |
| 原生已关联候选、已知与来源字节相同的本地包，以及无法关联的本地包 | 已关联候选继续按 Core 文件检测更新。两类 Remote 上传都能显示本地完成记录。无来源结果时也能看到本地安装。手工直链保留符合原契约的来源状态和事务记录 |
| 上传中断、错误归档、失败、取消、恢复及历史回滚 | 不完整上传不启动 Core。写入前失败或取消不新增成功。直接提取写入后失败或取消报告未完成，保留已写文件。生产整理与历史回滚按各自事务状态展示，`rolled_back`、`uninstalled`、`superseded` 不算当前完成 |
| 同时扫描、重试和持久化/读取失败 | 旧回包不能覆盖新状态。相同请求重放不重复写入。历史保存失败保留实时结果及告警，暂存照常清理，缺失记录不生成持久标记。读失败保留最近一次成功视图并可补读 |
| 协议、成本和设备 | 生成物检查和双端能力握手通过；旧日志可读。多库及大归档夹具确认新增状态仅查询现有快照；Decky 空闲只读内存版本。双端原生和局域网完成上述关键路径验收 |

### P2 来源和缓存状态及共享规则

**改动范围**

范围覆盖 Windows AppModel 和缓存模型、Decky SourceService/原生会话及缓存页面，以及 Core 的候选与事务读取逻辑。设置版本、索引版本和匹配证据继续各表其义。

- **设置提交与重读。** Windows 的普通设置写入已经集中在 AppModel。Decky Remote 的普通写入完成后由 SourceService 提供来自 Core 的最新已见 `settings_revision`，原生在现有来源轮询/重进路径读取它。宿主观察应用写入与任务事件时避免旧事件把已见版本调低。原生已应用版本落后时重读来源及受影响实例。新设置保存使先前来源视图失效，只读查询失败单独处理。
- **应用回包前核对版本。** 来源列表、全量 scan、定向行投影和匹配事件在应用业务内容前核对配置修订。来源列表若需要标记版本，用同一配置快照生成列表及其版本，避免把两个独立读取拼成一个看似一致的结果。低版本响应的任务进度可以保留，但数据不覆盖新版本。相同设置版本内，按实例或受影响 AppID 用现有请求顺序及 `source_revisions` 避免有确认依据的旧读覆盖。来源列表的最新尝试结果仍从 Core 重读。
- **终态与呈现分开完成。** 任务终态处理一次，若所需摘要或受影响行未成功读取，保留该次重读需求。下一次现有轮询、页面重开或用户刷新补读；成功后清除。涉及配置修订较老的待补读可以合并到更新的一次读取。
- **游戏数据缓存清理完成后重读。** Decky 在 `session.work` 结束后刷新游戏行。Windows 的库读取已在运行时，清理引起的下一次重读不能被已有扫描吞掉。缓存占用、清理结果和游戏数据使用各自的读取，清理反馈不受后续读取失败影响。
- **共享规则。** Core 的角色匹配输出处理普通源与补查源的优先级，验证当前流式和落盘候选都具备该语义后移除双端按站点 ID 的分支。事务可整理谓词同时驱动 Core 恢复候选和可读记录状态。宿主选择何时允许操作，界面保留确认，查询后变忙的实例由 Core 锁复核。

```ts
// Decky Native RPC。宿主返回已经观察到的 Core 配置修订。
declare function source_settings_revision(): Promise<number>;
```

```rust
// 如果现有来源读取无法同时提供列表和同一份设置修订，扩展这个读取结果。
pub struct SourceListSnapshot {
    pub settings_revision: u64,
    pub sources: Vec<SourceSummary>,
}

pub fn can_finalize_interrupted_direct(transaction: &Transaction) -> bool;
```

**验收标准**

| 场景 | 期望 |
| --- | --- |
| 两端原生来源页已打开，从 Remote 改名、启停、改周期、删除或替换脚本 | 来源摘要和受影响游戏行自动反映新设定，写入成功和后续读取错误可分别观察 |
| 设置保存前的投影或事件晚到；同一设置修订下并发来源更新 | 旧回包不能恢复被删、停用或替换的候选及其操作。按来源修订与请求顺序验证有效更新仍能展示 |
| 来源任务结束后第一次摘要读取或实例读取失败 | 下一次有效触发补读，摘要和目标行最终更新，任务终态只处理一次 |
| Decky 清理游戏数据缓存，Windows 清理时已有扫描在途 | 清理结果、缓存占用和游戏行可分别读取。旧扫描之后仍有一次有效重读，原有筛选、搜索及仍存在的实例选择得以保留 |
| 已确认 publisher、只有补查结果、可整理及已终结的事务 | Core 流式和落盘候选给出一致优先级，双端按相同结果展示。只有 Core 判定可整理的记录开放相应操作，并继续由 Core 检查并发占用 |

### P3 Core 业务编排

**改动范围**

将 `crates/cli/src/runtime.rs` 中全量/定向投影的只读快照组装，以及来源索引发布后的回填判断，分别移入 Core。保留 CLI 的宿主校验、依赖注入、进度及终态编码。原生 App 和 Remote 的入口沿用现有方法。

```rust
// Core 提供组装，现有 scan 与 project_batch 消费这个状态。
impl ProjectionState {
    pub fn load_ro(
        state_dir: Option<&Path>,
        steam: &steam::ScanReport,
        now: u64,
    ) -> Result<Self, DomainError>;
}

pub struct SourceRefreshFacts {
    pub published: SourceUpdateOutcome,
    pub settings_revision: u64,
    pub affected_appids: Vec<u32>,
    pub rematch_error: Option<DomainError>,
}

pub fn update_source_with_matches(
    sources: &Sources,
    source_id: &str,
    force: bool,
    name_hints: &[String],
    ctx: &mut RequestContext,
    cancel: &Arc<AtomicBool>,
    load_games: impl FnOnce() -> Result<Vec<GameQuery>, DomainError>,
    emit: impl FnMut(SourceRefreshEvent),
) -> Result<SourceRefreshFacts, DomainError>;
```

`ProjectionState` 复用现有事务快照与来源快照。安装行投影按需用 `match_summary_at` 补充 AppID 的 discovery，保持现有读范围与诊断。`SourceRefreshEvent` 表达现有索引进度、发布确认和匹配进度/结果，由 CLI 编码为当前事件。Core 根据索引版本和订阅信息确定受影响范围，由 CLI 将成功事实映射为现有 `SourceUpdateResult`。已发布索引后，回填出错时 Core 保留来源结果和已处理 AppID，CLI 继续用现有来源、匹配事件和错误终态表达部分结果。只在确有索引变化时获取新的游戏输入，保持当前扫描成本。

**验收标准**

| 场景 | 期望 |
| --- | --- |
| 相同数据分别执行全量扫描和定向投影 | 同实例的安装、候选、匹配和诊断一致。缺失实例及无状态目录语义保持原契约，读取不创建或改写来源与安装状态 |
| 来源刷新后索引版本未变或已变化 | 未变时不启动回填或额外扫描；变化时只匹配已安装且订阅该来源的游戏，返回去重后的受影响 AppID。同 AppID 的多个实例仍各自保留安装结果 |
| 索引已提交，回填途中失败或取消 | 可分别观察已发布索引、已处理游戏和终态诊断，已持久化结果可重读。Windows 与 Decky 继续消费同一任务方法和进度、终态契约 |

### P4 来源自动调度资格

**改动范围**

先用对照夹具确认现有触发语义。Core `sources::schedule` 给出首次/到期可更新的来源与待匹配实例，通过现有来源摘要和扫描的读取链路提供给宿主。Windows `AppModel`、Decky `SourceService`、`Plugin` 与原生会话消费资格结果。各自仍管理启动、计时、已有任务去重、更新维护门控和执行。

```rust
pub enum AutomaticUpdateTrigger { OnOpen, Periodic }
pub struct ScheduledSourceUpdate { pub source_id: String, pub force: bool }
pub fn automatic_updates(
    summaries: &[SourceSummary], now: u64, trigger: AutomaticUpdateTrigger,
) -> Vec<ScheduledSourceUpdate>;
pub fn pending_match_instances(report: &ScanReport) -> Vec<String>;
```

**验收标准**

| 场景 | 期望 |
| --- | --- |
| 首次打开、周期到期与失败后再次调度 | 启用的 publisher 首次打开时可强制刷新，即使周期为 0；周期更新只选择到期且启用周期的 publisher；失败后按最近尝试重新计算到期时间 |
| Windows 与 Decky 的触发差异 | Windows 打开应用时同时检查首次和到期，Decky 打开页面处理首次，周期仍由 Python 宿主触发。禁用、补查角色、活动任务及维护中状态按原有边界处理 |
| 扫描待匹配实例及手动操作 | 有启用 publisher 时，仅新发现或 `pending` 的已安装实例参与自动匹配；无索引时仍可以得出 `incomplete`。重复扫描不堆积任务。原有手动更新全部和重新查询保持可用 |

设计已确认进入施工。基线验证、实机范围和各阶段实施状态见[进展](progress.md)。
