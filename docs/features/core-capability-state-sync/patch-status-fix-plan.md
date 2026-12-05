# 补丁状态简化方案

方案已确认，施工和验收状态见 [进度记录](progress.md)。范围为 Core 安装投影、Windows 游戏库和补丁详情、Decky 游戏列表和补丁详情。

## 产品规则

**「已安装补丁」以当前 Steam 库实例的成功安装事务为准。** 来源安装、手动直链和 Remote 上传 ZIP／EXE 成功后，刷新已扫描游戏行的一个安装标记。列表、详情和「已安装补丁」筛选共用这个标记。游戏文件在安装时按现有流程处理，状态刷新和普通扫描只看事务记录。安装时间和事务结果从已有「操作记录」查看。

| 场景 | 列表与详情的主状态 | 详情中的操作 |
| --- | --- | --- |
| 当前有有效的成功安装事务 | 已安装补丁 | 选中的来源按自己的安装能力显示按钮 |
| 无有效的成功安装事务，有可执行的补丁候选 | 有可用补丁 | 显示对应的安装按钮 |
| 仅有来源线索 | 找到补丁来源 | 显示来源链接或补充下载链接入口 |
| 无候选结果 | 沿用查询反馈和「暂无补丁结果」 | 提供原有查询或订阅入口 |

- Windows 保留原有「补丁状态」和「游戏信息」面板。侧栏、详情标题与状态卡共用 `rowStatus`。有候选时，AppID、Build 显示在状态卡下方，路径留在「更多游戏信息」。窄窗口将面板放到补丁信息下方。
- Decky 列表与详情顶部共用 `installSummary`，删除单独的本地完成行。两端沿用已有的「操作记录」入口，安装对话框和 Remote 任务页继续反馈完成、失败或取消。
- 详情选候选或镜像时，主状态保持按游戏实例展示。来源可用性由原有 `actions`、按钮和阻断原因表达。已有本地安装但没有来源候选时，空态写「暂无可用来源」，主状态仍取实例安装结果。

## 模块与契约

| 模块 | 职责 |
| --- | --- |
| `crates/core/src/projection.rs` | 从已有事务快照判断本实例是否有当前有效的成功安装，返回一个 `patch_installed`。普通投影删除逐文件摘要检查 |
| `crates/core/src/install.rs` | 提供现有的提交、恢复和历史记录。安装时的文件处理留在安装流程 |
| Windows `models/app_model.dart`、Decky `src/session.ts` | 接收 Core 的安装标记，写回已有的游戏缓存行。来源事件只更新候选和来源缓存 |
| Windows `GameStatus` / `rowStatus`、Decky `installSummary` | 各自在列表和详情复用一个展示入口。两个客户端用同一份状态夹具，筛选和计数直接读取 Core 结果 |

```rust
pub struct InstanceProjection {
    // 省略其他字段。
    pub patch_installed: bool,
}

pub fn project_instance(
    inputs: &ProjectionInputs<'_>,
    instance_id: &str,
) -> Result<InstanceProjection, DomainError>;

pub fn project_batch(
    inputs: &ProjectionInputs<'_>,
    instances: &[String],
) -> Result<Vec<InstanceProjection>, DomainError>;
```

`patch_installed` 替换原有 `installation` 对象。宿主沿用安装终态和操作记录契约。

1. Core 复用 `current_commit`、现有计划归属检查和 `instance_id`。存在属于该安装目录的有效 `committed` 事务时返回 `true`。失败或取消不会新增安装标记。回滚或卸载后按当时仍有效的事务重新投影。损坏或有歧义的记录沿用现有诊断。
2. 候选的安装与覆盖按钮继续读取 Core 的 `actions`。覆盖文案沿用 `receipt_evidence` 已有的事务身份规则。普通投影删除 `dynamic_detection` 文件摘要检查，以及只用于这份检测的候选字段和页面分支。本地包安装成功只标记游戏实例。
3. 事务是持久记录，已经扫描出的游戏行保存 `patch_installed`。打开详情、切换来源、筛选和计数直接读取该字段。安装成功、回滚或卸载通过现有刷新路径更新标记，重建游戏缓存时从事务恢复。外部修改文件后，标记仍表示 PatchHub 的成功安装记录。失败、取消和恢复详情继续用已有任务反馈和操作记录。
4. 删除 `source_patch_verified`、`local_archive` 和两端因来源变更而重算安装状态的分支。复用现有读取顺序防止迟到结果回退安装标记。同步提升 `projection_version`，更新生成物和两端夹具，磁盘事务沿用原格式。

## 刷新与生命周期

```mermaid
sequenceDiagram
    participant Install as 安装或恢复任务
    participant Model as Windows / Decky 应用模型
    participant Core
    participant UI as 列表和详情
    Install-->>Model: 现有终态或安装版本变化
    Model->>Core: 沿用投影刷新与操作记录读取
    Core->>Core: 读取当前有效安装事务
    Core-->>Model: InstanceProjection.patch_installed
    Model-->>UI: 写回已扫描游戏行，更新主状态、筛选和计数
```

```mermaid
flowchart TD
    A[打开应用、扫描或收到安装状态变化] --> B{实例有当前有效的成功事务？}
    B -->|有| C[游戏行标记已安装]
    B -->|无| D[游戏行沿用来源和查询状态]
    C --> E[安装或恢复变动后刷新]
    D --> E
    E --> B
```

重开应用时从事务恢复标记。Windows 复用按 `instance_id` 定向刷新已有游戏行的路径。Decky 复用现有安装版本变化的快照刷新，通知只包含版本号时按现有方式刷新 Steam 库元数据。两端的普通投影都读取事务来判断安装状态。退出页面和应用沿用现有订阅释放及请求取消。

## 施工顺序与验收

1. **Core 和协议**。设定实例的 `patch_installed`，删除对来源/本地成功的双字段汇总及普通投影中逐文件计算摘要的路径。同步更新契约和夹具。
2. **Windows 和 Decky**。替换读模型与筛选，删除来源事件对安装状态的推导。Windows 保留详情状态面板，Decky 按上述规则复用 `installSummary`。用共享夹具核对两端的状态与计数。
3. **回归验收**。覆盖来源安装和 Remote ZIP／EXE、无订阅源的本地安装、换源、失败或取消、回滚或卸载、重启、同 AppID 多库，以及慢扫描与安装终态交错。断言打开详情、切换来源、筛选及计数时，安装状态只读游戏缓存。大 ZIP 样本用于确认安装后定向刷新与普通扫描只读事务和 Steam 元数据，读取量与补丁载荷大小无关。
