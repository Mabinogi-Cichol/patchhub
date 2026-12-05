# Windows 游戏库海报墙

## 目标与范围

Windows 启动进入「游戏库」海报墙。点击任意海报进入该安装实例的现有详情页，通过侧栏搜索框上方的「返回游戏库」回到墙面。全局标题栏直接衔接现有详情布局。

本功能增加 Windows 海报墙、侧栏返回入口和双向过渡。右侧详情的头图、标题、标签页、补丁卡片、状态与游戏信息、底部操作栏及响应式布局沿用现有 Flutter 组件。扫描、补丁匹配、安装确认、取消、记录和订阅沿用现有 `AppModel`、Core IPC 和任务生命周期。

## UX 示意图

[打开可点击原型](ux-preview.html) · [查看进入与返回的动效演示](ux-transition.webp)。点击首屏的 Hollow Knight 或 Hades，再点侧栏搜索框上方的「返回游戏库」，可查看两向封面过渡。也可以在侧栏切换游戏，或调整窗口宽度体验窄窗口的过渡。原型使用仓库 Remote 原型中的示例海报，状态与补丁内容为演示数据。

| 一级 · 游戏库海报墙 | 二级 · 选中游戏 |
| --- | --- |
| [查看大图](ux-overview.png) | [查看大图](ux-detail.png) |
| ![一级海报墙在标题、搜索和筛选下方显示游戏海报及补丁状态](ux-overview.png) | ![二级详情的返回按钮位于左侧栏搜索框上方，右侧沿用现有补丁详情布局](ux-detail.png) |

### 一级 · 游戏库海报墙

- 首次打开默认「全部游戏」，保持 `ScanSnapshot.rows` 的现有顺序。顶栏下方为「游戏库」、搜索框和「重新扫描游戏库」，筛选复用「全部游戏」「有补丁」「已安装补丁」「需处理」。计数沿用现有侧栏口径，随搜索词变化。搜索按游戏原名、本地化名称和 AppID 匹配。
- 单张海报对应一个 `GameRow.id`（`instance_id`）。卡片显示 2:3 封面、游戏名和现有补丁状态，整卡单击即可进入详情。只有同 AppID 存在多个安装实例时才补充现有库路径，用于区分实际安装目标。卡片上的状态保持图标与文字组合。
- 使用现有深浅主题、Segoe UI 和中文系统字体。深色示意沿用 `#101010` 页面、`#191919` 工具区、`#242424` 控件底色、`#EEEEEE` 正文、`#78A9FF` 焦点。将标题与卡片文字都左对齐，补丁状态放在封面下方。网格以约 158 dp 的最小列宽和 16 dp 列距自适应，在 850 dp 和 1180 dp 窗口分别约为 4 列和 6 列。搜索与扫描按钮在空间不足时换行，工具区保持可达。
- 封面未就绪、缺失或损坏时，保留同尺寸占位，游戏名、状态和点击区域始终可用。使用 Steam 自定义竖版封面及现有本地语言回退链。

### 二级 · 选中游戏

- 「← 返回游戏库」作为侧栏第一项，与搜索框左对齐。搜索、筛选、游戏列表和扫描入口保持现有顺序。右侧原样复用当前 `gameDetails(row)` 和补丁管理内容，现有标题、横幅、补丁信息及底部操作栏从全局标题栏下方直接开始。用户截图红框所指的是「补丁信息」卡里的竖版封面，它是共享过渡落点。点海报或切换侧栏游戏时，按现有逻辑打开该实例的「补丁管理」。
- 海报墙和侧栏共享搜索与筛选，各自拥有滚动位置。筛选发生变化时，详情仍展示当前实例，即使该实例暂时不在侧栏结果中。返回时使用最新搜索和筛选。若条件没变，恢复海报墙原滚动位置和入口海报的焦点。若结果已变但入口海报仍可见，滚入视野后聚焦它。入口海报已被筛掉或移除时，聚焦搜索框。侧栏切换 A → B 后返回，入口仍是最初打开详情的 A。
- `Tab` / `Shift+Tab` 按视觉顺序移动，`Enter` / `Space` 打开获得焦点的海报。进入详情时聚焦返回按钮。`Esc` 在普通详情等同返回，优先交由已开的弹层处理，也允许搜索输入框先结束输入法组字。安装弹窗按现有规则管理返回与取消。关闭设置回到进入设置前的画面。

### 双向过渡

| 操作 | 动效 |
| --- | --- |
| 打开游戏 | 约 320 ms。原海报封面浮到过渡层，平移并缩放到现有补丁信息卡封面。侧栏同时从窗口左边滑入，右侧详情在最终位置淡入。飞行期间隐藏两处原封面，落定时显示详情原封面 |
| 返回海报墙 | 约 260 ms。侧栏滑出，右侧淡出。当前详情封面沿反向飞到墙上同一安装实例的卡片。按浏览规则恢复滚动与焦点后，以当下真实位置为落点 |
| 封面无法配对 | 沿用侧栏滑动和页面淡入淡出。适用于现有详情在内容宽度低于 660 dp 时隐藏封面、当前标签页无封面、图片未加载，或同一实例的海报已被筛掉或在可视区之外。若侧栏从 A 切到了 B，B 的封面只与 B 的海报配对，返回焦点仍按 A 恢复 |
| 系统减少动画 | 直接切换页面、恢复滚动和焦点 |

两向采用减速曲线，侧栏以独立绘制变换滑动，右侧从第一帧按现有可用宽度完成布局。共享封面仅移动竖图，海报标题和状态留在各自页面。窗口改变尺寸、用户反向导航或刷新使当前实例失效时，结束当前过渡并清理临时图层。逻辑上的打开和返回即时生效，感知上的移动由动画层完成。保留现有弹层和键盘优先级。

### 加载、空态与刷新

| 情况 | 界面行为 |
| --- | --- |
| 首次扫描，无旧快照 | 显示「正在扫描游戏库」，完成后原地展示结果 |
| 扫描成功但库为空 | 显示「未发现已安装游戏」，提供「重新扫描游戏库」 |
| 搜索或筛选无结果 | 显示「没有符合条件的游戏」，提供「清除搜索」或「查看全部游戏」 |
| 重扫中已有结果 | 保留海报与详情，扫描按钮禁用并显示进度 |
| 读取或刷新失败 | 复用现有错误横幅及「查看原因 / 重新读取」。有旧快照时保留旧视图 |
| 新快照移除当前实例 | 清理详情选择，返回墙面并提示「该游戏已不在当前游戏库」。如有模态弹窗，等现有弹窗生命周期结束后再切换页面 |
| 安装、取消或重新匹配结束 | 按新投影更新状态。安装记录入口仍在二级「操作记录」，当前详情以下一次有效快照为准 |

## UX 流程图

```mermaid
flowchart TD
    Start([启动 Windows 客户端]) --> Scan[初次扫描游戏库]
    Scan --> Result{扫描结果}
    Result -->|有游戏| Wall[一级 · 全部游戏海报墙]
    Result -->|库为空| Empty[未发现已安装游戏]
    Result -->|读取失败| Error[查看原因或重新读取]
    Empty -->|重新扫描| Scan
    Error -->|重新读取| Scan
    Wall -->|搜索或筛选| Match{有符合条件的游戏？}
    Match -->|有| Wall
    Match -->|无| NoMatch[清除搜索或查看全部游戏]
    NoMatch --> Match
    Wall -->|点海报或键盘激活| Enter[侧栏滑入 · 同一封面飞向补丁信息]
    Enter --> Detail[二级 · 现有游戏详情]
    Detail -->|侧栏切换游戏| Detail
    Detail -->|管理补丁、看记录或订阅| Work[使用现有业务流程]
    Work -->|操作完成或关闭弹窗| Detail
    Detail -->|侧栏搜索框上方返回或 Esc| Restore[恢复墙面浏览位置与焦点]
    Detail -->|新快照移除当前实例| Removed[提示游戏已移出游戏库]
    Removed --> Restore
    Restore --> Exit[侧栏滑出 · 有配对时封面飞回墙上]
    Exit -->|按当前条件显示| Match
```

## 模块、数据与事件

| 位置 | 职责与依赖 |
| --- | --- |
| `apps/windows-flutter/lib/pages/library_page.dart` | `LibraryPage` 持有页面状态、查询、筛选、选择、过渡及其资源。依据 `settingsOpen` 与有效 `selectedId` 渲染设置、详情或海报墙 |
| `apps/windows-flutter/lib/pages/library_overview.dart` | 新增同库 `part`，实现网格、工具区与空态。接收 `GameRow` 和显示所需输入，通过回调上报事件 |
| `apps/windows-flutter/lib/pages/library_sidebar.dart` | 搜索框上方加入返回入口，将事件交给 `LibraryPage`。现有搜索、筛选、列表与扫描继续使用现有组件 |
| `apps/windows-flutter/lib/pages/patch_management_page.dart` | 仅为现有封面接入可选的测量锚点。沿用现有组件树、布局约束和响应式分支 |
| `apps/windows-flutter/lib/presentation/` 和 `host/steam_artwork.dart` | 复用 `filterGames`、`GameStatus`、`GameArtwork` 和 `SteamArtworkStore`。图片按 AppID 复用，安装目标按实例 ID 定位 |

公开入口及拟新增的内部 API 骨架如下。`visible` 是共享搜索与筛选结果，`rows` 为同一快照的全部实例，用于计数和识别同 AppID 多实例。

```dart
// 保留公开入口
const LibraryPage({Key? key, required AppModel model, SteamArtworkStore? artwork});

// LibraryPage 内部组件
const _LibraryOverview({
  required AppModel model,
  required List<GameRow> rows,
  required List<GameRow> visible,
  required GameFilter filter,
  required TextEditingController search,
  required ScrollController scroll,
  required SteamArtworkStore artwork,
  required ValueChanged<GameFilter> onFilterChanged,
  required ValueChanged<GameRow> onOpenGame,
});

// _LibraryPageState
void openGameFromOverview(GameRow row);
void selectGame(GameRow row);
void returnToOverview();

// 在原组件构造函数增加命名参数
// _LibrarySidebar: required VoidCallback onReturnToOverview
// PatchManagementPage: GlobalKey? coverAnchorKey
```

`_LibraryPageState` 复用 `filter`、`selectedId`、`selectedKey`、`mirror` 和 `tab`。共享搜索文本并按入口 `GameRow.id` 恢复视图，按当前 `GameRow.id` 配对封面。页面状态持有一个 `AnimationController` 和短期过渡图层。先读取起点的封面矩形，提交页面与滚动状态，再于布局后读取同一坐标系的落点。以现有封面图绘制过渡层，用位移与淡入淡出驱动已完成布局的侧栏和详情。收尾时移除图层并恢复原封面，窗口销毁时释放控制器。现有 `AppModel` 监听仍是数据更新来源。

## 调用链与生命周期

```mermaid
sequenceDiagram
    actor U as 用户
    participant P as LibraryPage
    participant M as AppModel
    participant O as 海报墙
    participant A as SteamArtworkStore
    participant D as 现有游戏详情
    P->>M: 添加监听并 initialize
    M-->>P: 扫描状态与 ScanSnapshot
    P->>O: 提供筛选结果和状态
    O->>A: 对可见或邻近的卡片按 AppID load
    A-->>O: 本地封面或占位
    U->>O: 点击或键盘激活海报
    O->>P: openGameFromOverview(GameRow)
    P->>O: 保存入口实例 ID、滚动位置与墙面封面矩形
    P->>D: 按现有布局打开该实例的补丁管理
    D-->>P: 现有封面布局完成后提供矩形（可缺省）
    P->>P: 滑入侧栏并按实例配对封面
    opt 订阅匹配或安装投影更新
        M-->>P: 通知状态变化
        P->>D: 按实例更新当前状态
    end
    U->>P: 点击侧栏内的返回游戏库
    P->>D: 读取当前实例的封面矩形（可缺省）
    P->>O: 以当前筛选恢复位置与焦点
    P->>P: 滑出侧栏，有配对时封面飞回墙上
    Note over P,M: 窗口退出时移除监听，释放页面控制器，沿用现有应用关停流程
```

## 实施顺序与验收

1. **接入页面层级。** 以未选中时渲染海报墙替换现有右侧空白引导。保留单一 `LibraryPage`、全局标题栏及设置切换。接入 `GridView.builder`，连通现有扫描、搜索与筛选。
2. **复用图片和详情。** 在可见与邻近网格项加载 `ArtworkKind.cover`，按设备缩放解码。扫描快照变化时复用现有失效逻辑。大量可见项首次加载时关注 `SteamArtworkStore` 对自定义封面目录的重复枚举，先用样本量测。若测到目录读取为瓶颈，在当前 store 的刷新周期内共用一次枚举结果即可。
3. **接入侧栏返回和双向过渡。** 用入口实例 ID 恢复焦点，用当前实例 ID 配对封面。在稳定布局后读取落点，异步刷新、窗口缩放或反向操作中途按已提交的页面状态收尾。覆盖无封面、筛选隐藏、非补丁标签页、减少动画与安装弹窗优先级。
4. **定向验证。** 扩充现有 `test/library_page_test.dart`，覆盖首屏、筛选计数、双实例、返回与焦点、扫描、设置往返、弹窗优先级及缺少过渡端点。以改动前界面为基线，比较过渡结束后右侧头图、标签、补丁信息、状态和底部操作栏的位置及可用性。执行受影响的 Widget 测试、`flutter analyze`，并用 `flutter test integration_test/modern_visual_test.dart -d windows` 核对 1180×760、850×560、深浅色和高 DPI 下的网格、详情与两向过渡。补丁操作沿用既有测试用例验证。
