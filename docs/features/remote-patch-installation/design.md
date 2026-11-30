# Remote 上传补丁安装

## 目标与交互

访问端连接 PatchHub Remote 后，可以在「Steam 游戏」页签选择宿主设备上已安装的 Steam 游戏，把访问端的 EXE 或 ZIP 文件上传到宿主并安装。Windows 与 Steam Deck（Decky）使用同一网页，继续沿用本机 Remote 开关、连接地址和访问密钥。[现有 Remote 设计](../remote-source-management/design.md)

- 登录后默认打开「全局来源」。首次进入「Steam 游戏」读取宿主游戏列表，可用游戏名或 AppID 搜索，也可手动刷新。按安装实例列出游戏，优先显示本地化名称。同一 AppID 有多个安装实例时，显示 Steam 库位置供选择。
- 游戏选中后显示文件选择和「上传并安装」按钮。提交前同时显示目标游戏、文件名、大小以及「会覆盖游戏目录中的同名文件」。点击按钮后依次显示「正在上传」「正在提交」和宿主安装进度。上传阶段可以中止传输，安装阶段使用原任务的取消操作。
- 游戏可以没有订阅来源或匹配候选。EXE 按现有受支持格式静态提取成员，ZIP 沿用普通 ZIP 路径映射和直接写入规则。游戏文件由现有安装链写入，保留本机操作记录。成功显示「安装完成」。失败或取消以安装结果为准，若已写入部分文件，明确显示「已写入文件未恢复」。[现有 EXE / ZIP 安装](../generic-exe-installation/archive-extraction-plan.md) · [ZIP 直接安装](../install-footprint-and-compatibility/zip-direct-installation/design.md)

## 模块划分与依赖

| 位置 | 职责 |
| --- | --- |
| [apps/remote-web](../../../apps/remote-web) | 在现有 Tabler 布局中切换页签。读取列表、过滤游戏、选择文件、上传和展示结果。直接用 `XMLHttpRequest.send(file)` 发送文件，使用上传事件显示字节进度。收到任务 ID 后使用现有任务 URL。 |
| [Windows Remote 入口](../../../apps/windows-flutter/lib/host/remote_server.dart) | 通过现有 `CoreClient.call('scan')` 读取游戏。流式接收并暂存文件，通过 `AppTasks.startInstall` 交给本机安装任务。安装结束后用现有 AppModel 刷新游戏及事务状态。 |
| [Decky Remote 入口](../../../apps/decky/backend/remote_server.py) | 通过现有 bridge `scan()` 读取游戏。以分块方式读取 aiohttp 请求并暂存文件，调用插件的受控安装入口和 `TaskManager`。CLI、worker 和游戏写入沿用 Steam 用户身份。 |
| [协议](../../../crates/protocol/src/lib.rs) → [CLI](../../../crates/cli/src/runtime.rs) → [Rust 安装服务](../../../crates/core/src/installer/service.rs) | 在 `install_patch` 增加本地包入口，通过宿主状态目录定位文件，按 `instance_id` 重新解析 Steam 安装实例。复用 ZIP/EXE 的已取得文件入口、容量与目标边界检查、进度、取消和安装结果。现有订阅选择和手动下载保持原契约。 |

网页依赖固定 Remote HTTP 契约。两端宿主分别把请求映射到本机已有任务入口。文件取得后的处理由共享 Rust 安装服务负责。Remote 游戏列表直接读取现有 scan 结果里的 `installs[].game`，仅投影 `availability == "installed"` 的实例，读取列表本身不触发订阅源匹配任务。

## 接口与数据结构

| HTTP 接口 | 契约 |
| --- | --- |
| `GET /api/games` | 返回 `{ games: RemoteGame[] }`。`game_id` 是当前监听会话内稳定的宿主分配 ID，映射到完整 `instance_id`。相同实例刷新时保留 ID，消失的实例移除。只有同一 AppID 的多个安装实例才返回 `library` 文案。 |
| `POST /api/games/{game_id}/installations` | `Content-Type: application/octet-stream`，`X-Patch-Format: exe` 或 `zip`，`X-Submission-Id: <浏览器生成的随机 UUID>`，请求体为原始文件字节。文件完整写入并注册安装任务后返回 `202 { task_id }`。未知游戏返回 `404`，上传或安装忙返回 `409`，接收或暂存失败返回现有 `{ code, detail }` 形状。 |
| `GET /api/games/installations/current` | 返回 `{ installation: RemoteInstallation \| null }`，供打开页签或上传响应丢失时读取当前监听会话的最近一次提交。收到 `started` 后查询原任务。若为 `receiving`，继续等待宿主回执。 |
| `GET /api/tasks/{id}`、`POST /api/tasks/{id}/cancel` | 复用任务快照契约。安装任务 `progress` 映射现有安装阶段和字节、文件计数，`result` 使用安装结果语义。仅当前 Remote 会话提交的任务 ID 可查、可取消。 |

```ts
type PatchFormat = "exe" | "zip";
type RemoteGame = { game_id: string; appid: number; name: string; library?: string };
type RemoteInstallation = { submission_id: string; game: RemoteGame; format: PatchFormat } & (
    | { state: "receiving" }
    | { state: "started"; task_id: string }
    | { state: "upload_failed"; error: { code: string; detail?: string | null } }
);

function loadRemoteGames(): Promise<RemoteGame[]>;
function uploadPatch(
    game: RemoteGame,
    format: PatchFormat,
    file: File,
    submissionId: string,
    signal: AbortSignal,
    onProgress: (sent: number, total: number | null) => void,
): Promise<{ task_id: string }>;
```

`install_patch` 内部请求增加可选字段 `local_archive: { upload_id, format }`，与 `selection_id`、`manual_download` 三选一。`preview` 的参数保持原样。`upload_id` 由宿主生成，按 UUID 校验，HTTP 请求不提供它，也不提供源路径、游戏目录或安装参数。宿主使用 `operation: overwrite`，暂存文件按任务生命周期独立清理，不触发全局下载缓存清理。

```rust
pub struct LocalArchiveInput {
    pub upload_id: String,
    pub format: LocalArchiveFormat,
}

pub enum LocalArchiveFormat { Exe, Zip }

// InstallTarget 新增的变体
// LocalArchive { input: LocalArchiveInput }
```

宿主将每次上传写入自身状态目录的 `host-v3/remote-uploads/<upload_id>.partial`。完整收件并关闭句柄后改名为 `<upload_id>.exe` 或 `<upload_id>.zip`，再向安装任务移交。Decky 暂存目录和文件沿用已有宿主状态所有权规则，确保降权后的 CLI 和 worker 可读。Rust 从可信状态目录与 `upload_id` 拼出输入，只接受普通文件，复用归档格式探测与现有解析器。ZIP 和 EXE 直接编排接收内容身份与本地文件，来源候选解析和下载只在来源入口使用。本地包身份由实际归档内容产生，记录关联真实 Steam 安装实例。

## 调用链与生命周期

```mermaid
sequenceDiagram
    actor U as 访问端用户
    participant B as Remote 网页
    participant H as Windows / Decky 宿主
    participant T as 本机安装任务
    participant C as Rust 安装服务
    U->>B: 打开 Steam 游戏页签
    B->>H: GET /api/games
    H->>C: scan
    H-->>B: 已安装 Steam 游戏
    U->>B: 选游戏与文件，点击上传并安装
    B->>H: POST 原始文件字节
    H->>H: 完整接收，关闭暂存文件
    H->>T: 提交目标实例与 local_archive
    H-->>B: 202 和 task_id
    T->>C: install_patch
    C->>C: 重读 Steam 安装实例，解包并写入
    loop 任务运行中
        B->>H: 查询或取消任务
        H-->>B: 当前阶段及进度
    end
    C-->>T: 安装结果
    T->>T: 清理暂存文件，更新本机状态
    B->>H: 查询最终任务状态
    H-->>B: 完成、失败或取消
```

```mermaid
stateDiagram-v2
    [*] --> 待选择
    待选择 --> 上传中: 提交目标及文件
    上传中 --> 上传未完成: 中止、断线或暂存失败
    上传中 --> 提交中: 浏览器已发送完毕
    提交中 --> 上传未完成: 收件失败或安装入口拒绝
    提交中 --> 安装中: 宿主注册任务
    安装中 --> 取消中: 请求取消
    安装中 --> 已结束: 安装终态
    取消中 --> 已结束: 安装终态
    上传未完成 --> 待选择: 用户重新选择或提交
    已结束 --> 待选择: 用户继续安装
```

- 上传入口先检查当前会话鉴权、Origin、目标 ID 及忙状态。每台宿主同时接收一份上传，固定大小分块写盘，依据实际磁盘写入结果报告空间不足。以请求体正常读完为提交条件，有 `Content-Length` 时核对实际长度。文件关闭后再次检查监听会话及退出、更新状态，再由现有任务入口决定能否取得安装槽位。若本机安装在上传期间抢先启动，清理暂存并返回忙状态。
- 上传取消、断线或关闭 Remote 在移交前终止接收并清理暂存。移交后由宿主安装任务持有文件，切换页签、关闭页面或停用 Remote 后继续安装。安装任务结束、失败或取消均释放文件，包括任务启动后尚未进入 CLI 就被取消的情况。应用退出、Decky 卸载或自更新走现有关闭路径，停止收件并等待安装任务收尾。宿主异常退出留下的暂存文件在下次启动且确认旧安装任务已退出后清理。
- 浏览器上传结束仅表示字节已发送。响应丢失时查询当前会话记录，按 `submission_id` 识别本次提交，避免把其他浏览器的任务当作本次结果。标识仅用于匹配回执。任务轮询失败时保留任务 ID，连接恢复后查询同一任务。停用后旧访问密钥和网页任务记录失效。现有本机安装记录继续提供完成结果。[Remote 访问边界](../remote-source-management/design.md#调用链与生命周期)
- 所有 API 沿用现有 Bearer 密钥、Host 和写请求 Origin 检查。暂存目录在游戏库之外，包内成员目标由现有安装器做路径和容量检查。普通 HTTP 沿用可信局域网使用范围。

## 实施与验收

1. 扩展 `install_patch` 参数及生成契约。接入本地包和共享 EXE/ZIP 编排。验证原有两个入口、互斥校验、格式错误、实例已经移除、ZIP/EXE 解包写入及直接写入后的取消语义。核对 TS、Python、Flutter schema 和协议夹具。
2. 实现双端游戏列表、上传接收、任务投影和生命周期。验证同一 AppID 的双库实例、无订阅游戏、坏包、全长与截断请求、错误密钥与跨源请求、本机安装抢占、关闭/更新时收尾，以及成功和失败后的暂存清理。
3. 接入共享页签并按 `apps/remote-web/build.cjs` 生成随包脚本。桌面和手机窄屏验证游戏选择、上传进度、网络中断后找回任务、取消和失败提示，回归来源页现有操作。定向运行 Remote 网页、Flutter、Decky 后端和受影响 Rust 包验证，执行格式、Clippy 与生成物检查。
4. 分别以 Windows 和 Steam Deck 为宿主，从另一台设备上传受支持的 EXE 和 ZIP，核对写入的是选定 Steam 库实例、安装结果在网页与本机记录一致、暂存已释放。使用跨越 32 位大小边界的测试文件验证进度、接收与清理，使用真实格式补丁验证游戏目录落盘。
