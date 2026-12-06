# HGamer 按游戏补查顺序

## 1. 目标与职责

每次匹配一款游戏时，先完成该游戏启用且订阅的普通源查询。任一普通源确认得到补丁后，取消本轮 HGamer 补查。所有普通源都没有确认结果时，包括部分或全部来源查询失败，调用已启用且订阅的 HGamer。

| 位置 | 职责 |
| --- | --- |
| `crates/core/src/sources/matching.rs` | 按游戏使用普通源索引、查询候选详情、复用当前修订的结果，然后决定是否补查。 |
| `crates/core/src/sources/matching/fallback.rs` | 沿用订阅、命中与缓存规则执行按游戏补查。 |
| `crates/core/src/sources/match.rs` | 从普通源和补查事实计算已有匹配状态，保留来源失败诊断。 |

Windows、Decky 和 Remote 通过现有 Core 投影消费候选及诊断。普通源索引更新仍是独立任务。补查等待的是本轮**该游戏的匹配查询**，每个普通源使用当前可读的已发布索引。索引尚未发布是本轮的 `NoIndex`，后续发布会触发该源的现有回填。无普通源参与时沿用当前订阅语义。

## 2. 接口与结果

复用 `GameMatchRecord.sources`、`GameMatchRecord.fallback`、`SourceMatchStatus` 与 `FallbackMatchStatus`。`decide_fallback` 在普通源已处理后调用，移除 `coverage_complete` 参数。原有 `publisher_matched` 传递普通源是否已确认补丁。

```rust
pub(super) fn decide_fallback(
    query: &QueryContext,
    previous: Option<&GameMatchRecord>,
    known: &[SourceCandidate],
    fallback_rules: &[&SourceRule],
    script_sources: &BTreeMap<String, String>,
    has_publisher_sources: bool,
    publisher_matched: bool,
    force: bool,
    ctx: &mut RequestContext,
    cancel: &Arc<AtomicBool>,
    now: u64,
) -> Result<Option<FallbackMatchRecord>>;

pub fn derive_game_status(record: &GameMatchRecord) -> GameMatchStatus;
```

| 本轮结果 | 投影 |
| --- | --- |
| 任一普通源确认匹配 | `PublisherMatch`，展示确认的普通源候选。 |
| 普通源没有确认候选，HGamer 确认匹配 | `FallbackMatch`，展示补查候选，保留普通源诊断。HGamer 确认的上游文章提升为普通源命中时，按 `PublisherMatch` 展示。 |
| 普通源没有确认匹配，HGamer 补查已结束且没有确认匹配，包括 HGamer 查询失败 | `NoMatch`，显示「无补丁」。保留各源的查询诊断。 |
| HGamer 由用户关闭 | 沿用普通源结果的现有展示规则。 |
| 任务取消或有效设置、脚本归属已变化 | 沿用现有取消与提交校验语义，停止本轮工作。 |

## 3. 调用顺序与生命周期

整库和单游戏重匹配沿用各自现有入口，顺序处理普通源。普通源首个确认命中后，HGamer 本轮即确定跳过，其余普通源仍可贡献候选。仅更新某个普通源时优先刷新该源，其他普通源有当前修订结果就复用。只有目标源和已复用结果均未命中时，才补齐其他尚缺结果的普通源单游戏查询，再决定 HGamer。

```mermaid
sequenceDiagram
    participant H as 客户端或来源回填
    participant M as Core 游戏匹配
    participant P as 普通源查询
    participant G as HGamer
    H->>M: 匹配游戏
    loop 本轮候选普通源
        M->>P: 查询该游戏或复用当前修订结果
        P-->>M: 确认命中、无匹配或失败
        opt 首次确认命中
            M->>M: 跳过本轮 HGamer
        end
    end
    alt 任一普通源确认匹配
        M-->>H: 普通源候选
    else 普通源均已处理且无确认匹配
        M->>G: 查询该游戏或复用匹配缓存
        G-->>M: 候选、无匹配或失败
        M-->>H: 最终状态、候选和诊断
    end
```

```mermaid
flowchart LR
    A[等待普通源结果] -->|有确认命中| B[跳过 HGamer]
    A -->|每个候选均已处理且无确认命中| C[查询或复用 HGamer]
    A -->|任务取消| D[停止]
    C -->|任务取消| D
    B --> E[发布普通源结果]
    C -->|查询结束| F[显示补丁或无补丁]
```

## 4. 实施与验收

1. 调整 `match_one` 和来源回填的普通源结果收集。沿用当前索引和详情缓存，已有普通源命中时直接确定跳过补查。来源失败记录为本轮已处理，仍保留失败原因。
2. 移除补查的完整索引前置条件。普通源没有确认匹配时，HGamer 补查结束后按是否有确认匹配投影为 `FallbackMatch` 或 `NoMatch`。查询失败保留在补查记录和诊断中，供现有重试逻辑使用。只有已核实的上游页面才进入已有普通源回填流程。
3. 修正 `record_reusable` 和 `current_record`。旧的 `NotQueried` 在下一次匹配时重新判定。无可用索引时保留当前修订的 `NoIndex` 事实与有效补查缓存，新索引发布后用新修订重新匹配。手动重匹配沿用已有的补查重试语义。
4. 对照请求顺序验证普通源先失败后命中时 HGamer 请求数为零、全部无匹配或失败时最后一个普通源处理结束才出现 HGamer 请求。验证 HGamer 查无匹配和 HGamer 查询失败均显示「无补丁」，并保留相应诊断。覆盖缺索引、详情失败、混合结果、取消、关闭 HGamer、来源回填、旧记录重算和缓存复用。若来源查询中途切换设置或发布新索引，沿用设置归属及索引修订校验，确保较旧结果无法成为当前投影的有效候选。
5. 运行 Core 匹配、来源验收和更新测试，以及 CLI 投影回归、Rust 格式检查和对应 Clippy。用离线请求轨迹验证顺序，避免把站点实时可用性混入调度断言。

删去索引覆盖门槛后，自动匹配会对普通源全失败的游戏补查。复用已有终态补查记录和同批游戏去重来控制重复请求，沿用现有任务取消和传输节流。
