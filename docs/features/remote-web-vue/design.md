# Remote 网页 Vue 3 + Naive UI 重构

## 目标与功能范围

Windows 和 Decky 共用一套由 Vue 3、TypeScript、Naive UI 和 Vite 构建的 Remote 网页。重新设计视觉、导航和操作流程，以现有业务结果作为迁移基线。宿主客户端的 Remote 开关、监听地址、访问密钥和本机安装入口继续沿用。海报墙通过同源请求读取宿主封面。

| 功能 | 新界面提供的操作与反馈 |
| --- | --- |
| 连接 | 输入宿主显示的访问密钥，显示连接成功、密钥错误或连接失败。密钥只留在当前页面内存。 |
| 补丁安装 | 在真实 Steam 竖版海报墙里浏览或刷新宿主已安装游戏，按名称或 AppID 查找，识别同一 AppID 的不同库实例。选择 EXE 或 ZIP 后展示目标、文件名、大小和覆盖提示。点一次「确认上传并安装」，在同一面板连续显示上传、安装进度及最终结果。进度区提供取消和异常时的重查操作。 |
| 来源管理 | 区分索引源和补查源，查看启用状态、域名、条目数、状态及最近检查。支持刷新列表、启停、改名、调整索引源更新间隔、单个或批量更新，以及查看各来源的进度、取消、重查和异常详情。 |
| Lua 脚本 | 选择本地 Lua 文件或粘贴代码导入，查看内置脚本，编辑和删除自定义来源。可查看、复制或手动选取 AI 提示词。区分脚本保存失败与脚本已保存但首次更新未启动。 |

业务基线见[来源管理](../remote-source-management/design.md)和[补丁安装](../remote-patch-installation/design.md)。

## 界面设计

连接页只显示 PatchHub Remote、当前访问地址、密钥输入和连接按钮。连接后以左侧侧栏作为一级菜单，包含「安装补丁」「订阅源」，默认进入「安装补丁」。内容区顶部显示当前页面标题。

桌面用 `NLayoutSider` 常驻显示左侧菜单。窄屏用内容区顶部的「菜单」按钮打开从左侧滑出的 `NDrawer`，选择页面后自动关闭。两种宽度共用一个 `NMenu` 实例、同一份菜单项与当前选中状态，由 Vue `Teleport` 将菜单放入窄屏抽屉。抽屉支持遮罩和 `Esc` 关闭，关闭后焦点回到菜单按钮。 [Vue Teleport](https://vuejs.org/guide/built-ins/teleport.html) · [Naive UI Drawer](https://github.com/tusen-ai/naive-ui/blob/main/src/drawer/demos/enUS/index.demo-entry.md)

| 页面 | 布局和操作 |
| --- | --- |
| 安装补丁 | 海报墙以 2∶3 Steam Library Capsule 为主图，图下固定显示游戏名和 AppID。同一 AppID 的安装实例各占一张卡，清楚标注库位置。海报墙占满工作区，点选游戏实例后，从当前视口右边缘滑出「安装到所选游戏」抽屉。确认动作在文件摘要旁一次完成，进度和结果在同一个抽屉更新。 |
| 订阅源 | 工具条提供「刷新」「更新全部」「导入脚本」。按索引源和补查源分组，每行展示名称、启停和任务状态。索引源的更新、取消或重查在该行完成。点开「管理」进入同一个 `NDrawer`，可查看详情及更改设置。 |
| 脚本编辑 | 使用同一个 `NModal` 承载导入、编辑和只读查看。导入时显示文件选择和 AI 提示词入口。代码区使用等宽字体，保存错误靠近提交按钮。删除使用确认对话框。 |

**桌面与手机共用同一个组件树。** 海报墙由 `NGrid` + `NGridItem` 根据容器宽度调整列数，375px 手机两列，宽屏工作区通常四到五列。`NFlex` 让工具条和来源操作区换行。调整宽度保留抽屉开合、选中游戏、文件、草稿和在途任务。 [Naive UI Grid 接口](https://github.com/tusen-ai/naive-ui/blob/main/src/grid/demos/enUS/index.demo-entry.md)

### 安装抽屉

- 初次进入时抽屉收起。从海报墙任意滚动位置点选游戏后立即打开，覆盖当前视口右侧，宽度约 400 CSS px 且受视口宽度限制。标题与关闭按钮始终可见，内容独立滚动并留出手机安全区。遮罩锁定背景交互和滚动，海报墙保持原位置与列数。
- 点击关闭按钮、遮罩或按 `Esc` 收起。抽屉一收起，所有游戏卡恢复未选中样式。再次点选同一实例可返回原先选择的文件，并恢复对应卡片的选中态。切换到其他 `game_id` 时清空前一实例的文件和表单结果，安装进行中沿用现有目标锁定。
- 抽屉收起后，仅在当前上传或安装仍在进行时显示状态入口。桌面在右下角、手机在底部显示目标和当前阶段，点击可回到任务。已发起任务的取消等待和回执核对沿用该入口，直到确认结束。只选了游戏或文件、宿主拒绝提交、回执核对无任务和任务结束时均隐藏入口。
- 在安装页跟踪的任务确认安装成功时，若抽屉已收起，自动展开原抽屉一次并显示成功结果。抽屉已经打开时直接更新结果。查看后关闭即保持收起。失败、取消以及仅恢复历史结果时保持当前开合状态。若左侧菜单正打开，等待菜单关闭后展示成功结果。成功时若已切到订阅源，结果留在原目标的安装详情。
- 打开时焦点进入抽屉。关闭后优先回到打开它的控件，原控件因搜索、刷新或任务锁定而不可用时回到可见的状态入口或搜索框。恢复宿主回执后，仍在进行的任务提供状态入口。离开安装工作区时收起抽屉，返回后按当前进度决定是否显示入口。

主题改为石墨蓝画布、墨蓝面板和浅紫主动作，游戏海报提供主要色彩。标题、说明和操作在各页采用同一排版节奏，安装和订阅源各自仅突出一个主动作。抽屉打开时，其目标卡片显示描边和「已选」文字。运行状态由 `NProgress` 和文字共同表达。

各页面、弹层和关键状态见[可操作 UX 预览](ux-preview.html)。布局、动效、视觉审查与整体交互见 [UX 规范与流程图](ux.md)。

## 宿主 Steam 本地库海报

- 游戏列表先显示。网页以已认证的 `GET /api/games/artwork?appids=...` 按需查询首屏和进入视口的海报。Windows 和 Decky 只接受当前 Remote 扫描结果里的 AppID，再通过现有 JSON-lines 桥调用 Core 的批量读图入口。同 AppID 的多个安装实例共用海报，用 `game_id` 区分安装目标。
- Core 复用自身的 Steam 根目录定位和界面语言读取，参考现有 Windows `SteamArtworkStore` 的竖版查找顺序。对当前 Steam 账号优先找 `userdata/<account>/config/grid/<appid>p` 自定义竖版图，其次在 `appcache/librarycache/<appid>` 读取语言对应或默认的 `library_600x900`、`library_capsule`。以 Steam 用户身份读取，Decky 继续走现有降权桥。读取范围限定在 Core 找到的 Steam 图片目录，匹配图片文件并返回类型及内容，网页请求仅携带 AppID。实施时用两端实际目录验证大小写、嵌套布局和旧版缓存命名。 [Core Steam 库定位](../../../crates/core/src/steam.rs) · [现有 Windows 海报查找](../../../apps/windows-flutter/lib/host/steam_artwork.dart)
- `GET /api/games/artwork` 返回 `RemoteArtwork`。批量复用现有进程与 JSON 响应契约，JPEG、PNG 或 WebP 以 MIME 和 Base64 返回，网页为可见图片生成 `data:` 图源。图源和查询均由 Remote 宿主提供，沿用目前同源和 `img-src 'self' data:` 约束。按视口分批，保留当前游戏页内已取到的封面，刷新库时更新结果。以实测检查大库首屏耗时与读取规模。
- 所有海报先预留 2∶3 图位。丢失、损坏或不可读的海报使用同尺寸标题占位，游戏仍可选择和安装。验收覆盖宿主断开互联网、同 AppID 多实例、长名称和缺图。审阅图使用此前从 Steam 取得的真实封面本地副本。

## 模块、依赖与接口

依赖方向为页面组件 → 各自的 composable → 同源 HTTP 客户端 → Windows 或 Decky Remote 宿主。页面直接导入使用到的 Naive UI 组件，`NConfigProvider` 集中设置主题。导航选中项、表单草稿和任务状态由 Vue `ref`、`computed` 与对应 composable 持有。

```text
apps/remote-web/
  package.json · vite.config.ts · index.html · pubspec.yaml
  src/
    main.ts · App.vue · theme.ts
    remote-api.ts
    sources/  SourcesView.vue · ScriptEditor.vue · useSources.ts
    install/  InstallView.vue · PatchPanel.vue · useInstallation.ts
  dist/       index.html · app.js · style.css（构建生成）
```

| 位置 | 职责 |
| --- | --- |
| `App.vue` | 连接表单、会话状态、主题和左侧一级菜单。切换菜单项时，已打开的工作区继续持有自身状态。 |
| `sources/` | 来源列表、管理抽屉和脚本弹窗。用 `source_id` 关联任务、用 `task_id` 查询状态。列表和任务更新独立，刷新来源时保留正在编辑的草稿。 |
| `install/InstallView.vue` | 海报墙、搜索、右侧 `NDrawer` 和状态入口。管理抽屉开合及焦点归还，接收一级菜单提供的工作区可见状态。 |
| `install/PatchPanel.vue` | 抽屉内的游戏实例与库路径、文件摘要、提交和进度视图。通过现有事件向安装页报告文件选择、提交、取消和重查。 |
| `install/useInstallation.ts` | 持有选中实例、文件与任务状态。以 `game_id` 标识目标，以 `submission_id` 对账，以 `task_id` 跟踪宿主安装。 |
| `remote-api.ts` | Bearer 和 JSON 请求、现有写请求顺序及错误解析。上传走同源 XHR，传入原始 `File`、补丁格式和提交 ID，通过上传事件反馈进度。 |
| 两端宿主与暂存入口 | 供应相同的构建产物及相应 MIME，提供现有 Remote 服务。宿主负责鉴权、操作互斥和安装等业务判定。 |

复用 `packages/contracts/generated/protocol` 中已有的来源、脚本与安装类型。Remote 专用类型取自现有网页与两端响应形状。以下是模块接口骨架。

```ts
type RemoteError = { code: string; detail?: string | null }
type SourceTaskRef = { source_id: string; task_id: string }
type RemoteGame = { game_id: string; appid: number; name: string; library?: string }
type RemotePoster = { mime: 'image/jpeg' | 'image/png' | 'image/webp'; base64: string }
type RemoteArtwork = { posters: Record<number, RemotePoster> }
type PatchFormat = 'exe' | 'zip'
type RemoteInstallation = {
  submission_id: string; game: RemoteGame; format: PatchFormat
} & (
  | { state: 'receiving' }
  | { state: 'started'; task_id: string }
  | { state: 'upload_failed'; error: RemoteError }
)
type UploadProgress = { sent: number; total: number | null }
type UploadHandle = { result: Promise<{ task_id: string }>; cancel(): void }
type ScriptEditorMode = { kind: 'import' } | { kind: 'edit' | 'view'; source: SourceSummary }
type ScriptEditorEmits = { save: [code: string]; close: [] }
type InstallViewProps = { api: RemoteApi; active: boolean }
type PatchPanelEmits = { file: [file: File | undefined]; submit: []; cancel: []; recheck: [] }

interface RemoteApi {
  request<T>(path: string, method?: 'GET' | 'POST' | 'PUT' | 'DELETE', body?: object): Promise<T>
  uploadPatch(input: { gameId: string; format: PatchFormat; file: File; submissionId: string },
    events: { onProgress(progress: UploadProgress): void }): UploadHandle
}

declare function createRemoteApi(accessKey: string): RemoteApi
declare function useSources(api: RemoteApi): {
  sources: Readonly<Ref<readonly SourceSummary[]>>
  refresh(): Promise<void>
  update(sourceId?: string): Promise<void>
  cancel(sourceId: string): Promise<void>
  recheck(sourceId: string): Promise<void>
}
declare function useInstallation(api: RemoteApi): {
  games: Readonly<Ref<readonly RemoteGame[]>>
  refreshGames(): Promise<void>
  loadPosters(appids: readonly number[]): Promise<void>
  restoreCurrent(): Promise<void>
  submit(game: RemoteGame, file: File): void
  cancel(): void
  recheck(): Promise<void>
}
```

来源的写入操作继续调用 `/api/sources`、`/api/sources/{id}` 及已有的 `/enabled`、`/name`、`/interval`、`/script` 子路径。更新使用 `/api/updates` 或 `/api/sources/{id}/updates`，AI 提示词使用 `/api/script-prompt`。安装使用 `/api/games`、`/api/games/{id}/installations` 和 `/api/games/installations/current`。`GET /api/games/artwork` 返回 `RemoteArtwork`，缺图 AppID 从 `posters` 省略。两种任务使用 `/api/tasks/{id}` 与 `/api/tasks/{id}/cancel`，继续解析宿主的 `progress`、`result`、`error` 和 `control_error`。

宿主桥新增只读方法 `steam_library_artwork({ appids: number[] }) → RemoteArtwork`。Core 读取原图字节，CLI 在 JSON-lines 边界编码 Base64，宿主验证 AppID 后转发结果。普通库扫描继续直接返回游戏列表，封面读取由独立请求触发。

## 调用链与生命周期

```mermaid
sequenceDiagram
    actor User as 用户
    participant UI as Vue 网页
    participant Host as Windows 或 Decky Remote
    participant Core as Rust Core
    participant Task as 宿主任务
    User->>UI: 输入访问密钥
    UI->>Host: GET /api/sources 验证密钥
    Host-->>UI: 来源列表
    UI->>Host: GET /api/games 与当前安装回执
    Host-->>UI: 游戏与回执，绘制预留图位
    UI->>Host: GET /api/games/artwork 查询当前显示的海报
    Host->>Core: 以 Steam 用户身份读取本地库封面
    Core-->>Host: 海报的 MIME 与内容
    Host-->>UI: 本地海报的 MIME 与内容
    alt 安装补丁
        User->>UI: 点选海报墙里的游戏实例
        UI-->>User: 从当前视口右侧打开安装抽屉
        User->>UI: 选择文件并点击确认上传并安装
        UI->>Host: XHR 上传原始 File 与 submission_id
        Host->>Task: 暂存完成后启动安装
        Host-->>UI: 202 与 task_id
        UI->>UI: 在同一面板接续显示安装进度
    else 更新来源
        User->>UI: 更新单个来源或全部来源
        UI->>Host: POST 更新请求
        Host->>Task: 启动来源更新
        Host-->>UI: 来源 ID 与任务 ID
    end
    loop 任务运行中
        UI->>Host: GET 任务快照
        Host-->>UI: 进度、取消状态或结果
    end
    UI-->>User: 展示结果，来源任务结束后刷新来源列表
```

```mermaid
stateDiagram-v2
    state "海报墙 · 无安装摘要" as Gallery
    state "右侧安装抽屉已打开" as Open
    state "抽屉已收起 · 仅进行中的任务显示入口" as Closed
    [*] --> Gallery
    Gallery --> Open: 点选游戏实例
    Gallery --> Closed: 恢复宿主仍在执行的上传或安装
    Open --> Closed: 关闭、遮罩或 Esc，清除卡面选中态
    Closed --> Open: 打开状态入口或点选游戏
    Closed --> Open: 当前安装成功，自动展开一次
    Open --> Open: 选择文件、确认或收到任务更新
    Closed --> Closed: 任务更新入口内容，结束时隐藏入口
    Open --> Closed: 离开安装工作区
    Open --> Gallery: 刷新后目标已移除且无任务结果
    Closed --> Gallery: 刷新后目标已移除且无任务结果
    Open --> [*]: 会话结束
    Closed --> [*]: 会话结束
```

```mermaid
stateDiagram-v2
    state "等待连接" as Login
    state "工作区" as Workspace
    state "上传中" as Uploading
    state "异常时核对任务" as Reconciling
    state "安装中" as Installing
    [*] --> Login
    Login --> Workspace: 密钥验证通过
    Workspace --> Uploading: 确认上传并安装
    Uploading --> Installing: 收到任务 ID，原面板接续更新
    Uploading --> Reconciling: 中止、断线或回应不可读
    Uploading --> Workspace: 宿主拒绝提交并显示错误
    Workspace --> Installing: 恢复宿主已有安装任务
    Reconciling --> Reconciling: 后台核对，无法确定时提供重查
    Reconciling --> Installing: 找到本次提交的任务 ID
    Reconciling --> Workspace: 确认上传失败或已取消
    Installing --> Installing: 轮询或请求取消
    Installing --> Workspace: 展示完成、失败或取消
    Workspace --> Login: 宿主拒绝密钥
    Workspace --> [*]: 页面销毁
```

- 文件传输完成后保留原面板及传输进度。宿主按现有契约自动开始安装，网页收到 `task_id` 后在原处更新安装进度。使用 `crypto.getRandomValues` 生成提交 UUID，补丁直接发送原始 `File`。
- 中止传输、连接断开或回应不可读时，后台按原 `submission_id` 自动核对。无法确定结果时提供手动重查。重查只读状态，重新上传须由用户提交。
- 轮询沿用单次请求完成后再安排下一次。身份已变化的列表、编辑会话或任务响应丢弃。来源与安装跟踪互不依赖，切换一级菜单和改变宽度均持续跟踪。重新认证或 Vue 应用卸载时清理定时器和在途请求。宿主已启动的任务按宿主生命周期运行，安装状态通过当前回执恢复。
- 来源更新失败、缓存继续可用、需要站点验证或取消失败时显示对应结果。安装失败或取消时，按宿主结果显示回滚或已写入文件可能保留。

## 安装抽屉实施顺序

1. 在 `InstallView.vue` 用单个 `NDrawer` 的 `placement="right"` 承载 `PatchPanel`，移除原桌面布局列和桌面／手机的面板挂载目标。将抽屉挂到视口层，沿用 Naive UI 遮罩与焦点约束。工作区切换时显式收起抽屉，避免迁移到工作区外的弹层继续覆盖订阅源页面。
2. 将抽屉开合与 `useInstallation` 的实例、文件和任务状态独立维护。抽屉打开且 `game_id` 匹配时，卡片才显示选中背景、描边和「已选」标记，同步更新 `aria-pressed`。抽屉收起时，状态入口使用现有 `busy` 和当前安装阶段判断。对本页提交并跟踪的任务或已确认在运行的恢复任务，以同一 `task_id` 首次收到 `disposition: 'completed'` 的状态转换触发展开，焦点进入抽屉。焦点归还时保持海报墙滚动位置，收起后释放滚动锁。原进度轮询、回执对账和取消操作沿用现有调用。
3. 在浏览器回归用多行游戏触发真实滚动，核对抽屉位置、开关前后滚动量和任务继续更新。以手机横屏及窄视口复查抽屉内容、状态入口与长文件名布局。

## 构建接入、实施顺序与验收

1. **验证工具链和 CSP。** 将 `apps/remote-web` 加入现有 npm workspace，使用根锁文件、Vite 和 `vue-tsc`。在 CI 的 Node 22 上核对版本要求。先用发布模式的少量组件验证真实宿主头部下的主题、网格、抽屉、弹窗和表单。Naive UI 运行时生成 `<style>`，若锁定版本提供受支持的 nonce 接口，使用宿主 HTML 响应生成的 nonce。需要范围更宽的兼容方式时，方案为仅 HTML 使用 `style-src-elem 'self' 'unsafe-inline'`，先记录并确认该策略再采用。脚本、同源连接及样式属性策略继续受原 CSP 约束。 [Naive UI 样式挂载源码](https://github.com/tusen-ai/naive-ui/blob/main/src/_mixins/use-theme.ts) · [CSP Level 3](https://www.w3.org/TR/CSP3/#directive-style-src-elem) · [Vite Node 要求](https://vite.dev/guide/#scaffolding-your-first-vite-project) · [Vue TypeScript 工具链](https://vuejs.org/guide/typescript/overview.html)
2. **迁移页面和业务连接。** 实现连接、导航和主题，从现有 `app.ts` 提取 HTTP 行为、任务处理和真实错误映射，再迁移游戏安装及来源脚本业务。接入 Core 的批量本地封面读取及两端 HTTP 映射，用真实 Steam 封面、同 AppID 多实例和缺图样本验证海报墙。Lua 文件及文本沿用现有校验，提示词在 HTTP 环境下仍可复制或选中文本手动复制。`NUpload` 只负责选择文件，安装由现有 XHR 原始字节链发起。进度、失败和重查从宿主回执及任务快照驱动。
3. **切换双端打包。** 构建固定的 `dist/index.html`、`dist/app.js`、`dist/style.css`，保留 `/`、`/index.html`、`/app.js` 和 `/style.css` 的静态映射。构建产物不提交。Windows 标准构建脚本在 Flutter 处理资源前构建 Remote，`pubspec.yaml` 打包 `dist` 中的三个文件，Windows CI 补齐 Node 和 `npm ci`。Decky 的 `package:plugin` 在暂存前构建同一 workspace，暂存脚本把这三个文件复制到已有 `remote/` 目录，后端启动时检查文件是否齐全。普通 `flutter run/test/build` 从干净工作区执行前先运行 Remote 构建，记录在构建指南中。移除 Tabler 资源和旧编译检查，同步替换双端资源测试、Decky 暂存夹具和 SBOM 的 Tabler 条目。新依赖由根锁文件进入 SBOM，按实际打包依赖提供所需许可通知。 [Vite 静态构建](https://vite.dev/guide/build.html)
4. **定向验证并做视觉验收。** Remote 类型检查和生产构建通过，运行现有跨端契约以及 Windows、Decky Remote 相关测试。浏览器场景接替绑定旧 DOM 的网页测试，断言行为、HTTP 请求与结果。检查干净构建的 Windows 和 Decky 包均可由各自宿主打开连通，静态资源和海报请求都来自宿主。定向测试 Core 的读图接口与 Web 桥，并按 [UX 规范的验收矩阵](ux.md#视觉与动效验收)检查生产界面。

验收覆盖以下场景。

- 桌面宽屏和手机窄屏均能通过左侧一级菜单切换页面。验证移动抽屉的打开、选中后关闭、`Esc` 与焦点返回。用同一页面在上传中跨断点调整视口，菜单选中项、游戏、文件和任务状态保留，无整页横向滚动，主操作可键盘和触摸访问，长名称和错误详情可阅读。
- 在桌面和窄屏滚到长海报墙中部、底部，点选游戏后立即看到视口右侧的标题和文件选择，背景的滚动位置及网格列数保持。用关闭按钮、遮罩与 `Esc` 分别收起，回到原位置且焦点可见，所有卡片均为未选中。验证重开同一实例时恢复该卡选中态并保留文件，切换同 AppID 的不同库实例时仅标记新目标并清空旧文件。
- 仅选游戏或仅选文件时收起抽屉，无状态入口，重新点同一卡仍可继续。实际上传、安装和相关核对期间收起后，状态入口随任务更新，重开仍是同一任务。验证宿主拒绝、核对无任务和任务结束后入口隐藏。验证在安装页收起时收到成功结果会自动展开，已展开时原地更新，查看后再次关闭会保持收起。覆盖失败、取消、首次读取历史成功结果以及成功时正在浏览订阅源。
- 验证来源操作权限和角色差异、Lua 导入和编辑错误、内置只读、自定义删除、HTTP 下 AI 提示词复制、独立任务进度与取消，以及保存成功后列表刷新失败的反馈。
- 双端局域网验收覆盖已装游戏搜索和同 AppID 实例、EXE/ZIP、超过 4 GiB 的 ZIP、取消上传、宿主安装取消、断线回执核对、刷新后恢复安装状态和部分写入结果。正常路径一次确认后从上传自动续接安装，全程在原面板更新；模拟宿主延迟回包时验证进度面板稳定。验证 HTTP 401、宿主忙、可用空间不足和任务状态重查的页面反馈。
- 使用两个宿主实际返回的 CSP 和 MIME 加载生产包，检查所用组件样式、控制台和同源请求。验证访问密钥未进入 URL 或浏览器存储，保存及安装期间无重复提交。

工程边界集中在静态资源与 CSP、网页状态迁移、双端构建顺序。网页规模为两个工作区，组件本地状态和两个业务 composable 足以覆盖生命周期。安装与来源的操作能力由现有 API 提供。
