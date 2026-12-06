# Windows 游戏库海报墙施工记录

## 2026-12-06 · 设计草案

- 待实现，待用户确认方案。
- 从 `main` 建立 `feature/windows-library-poster-wall`。核对 Windows `LibraryPage`、侧栏、游戏状态、Steam 封面缓存和安装弹窗，记录首屏与详情导航、状态契约及验收范围。

## 2026-12-06 · UX 示意验收

- 完成可点击 HTML 原型、一级和二级静态示意，以及 Mermaid UX 流程图和技术时序图。
- `node .artifacts/windows-poster-wall-ux-check.cjs` 通过。无头 Chrome 检查了 1180×760 深色六列和 850×560 浅色四列、双实例选择、键盘进入及返回、滚动与焦点恢复、弹窗和设置优先级、搜索、筛选、空结果、缺图与重扫。核对了两种窗口尺寸的墙面和详情预览。
- 原型使用示例数据。本阶段完成方案与示意，Flutter 实现及原生验收待进行。

## 2026-12-06 · 按截图修订设计

- 用户要求沿用现有详情布局，返回入口放在左侧栏搜索框上方，并为进入和返回加入双向动效。设计已改用现有补丁信息卡封面作为过渡落点，补充窄窗口、当前实例变化和减少动画的处理。
- 更新 HTML 原型、1378×877 详情示意图和 WebP 动效演示。无头 Chrome 验证返回入口与搜索框的顺序、详情直接位于全局标题栏下、双向封面坐标和侧栏滑动，以及切换同 AppID 实例、动画中反向返回、改变窗口尺寸、无封面和减少动画时的收尾。复用原型检查脚本 `node .artifacts/windows-poster-wall-ux-check.cjs`，全部通过。
- 当前方案待确认，Flutter 实现仍待进行。

## 2026-12-06 · 方案确认

- 用户确认修订方案，允许在现有 `feature/windows-library-poster-wall` 分支开始 Flutter 实现。分支起点为 `df011e0`，工作树已有功能索引、设计、原型和 UX 图，继续沿用。
- 待实现并验证首屏海报墙、现有详情的进入与返回、按实例配对的双向封面动画，以及滚动、键盘焦点和弹窗优先级。

## 2026-12-06 · Flutter 接入与过渡

- 接入默认「全部游戏」海报墙、共享搜索与筛选、实例路径、空态和重扫。现有详情直接衔接全局标题栏，返回按钮只在侧栏搜索框上方。
- 接入侧栏位移、原位淡入淡出和补丁信息封面动画。按当前实例 ID 配对封面，按入口实例 ID 恢复位置和焦点。对窗口尺寸、系统减少动画、反向导航、缺少端点和模态期间实例移除做了处理，待定向验证。

## 2026-12-06 · 首轮 Flutter 验证

- `flutter test --no-pub --reporter expanded test/library_page_test.dart` 首轮 9 项通过，随后补充首扫空态和筛选隐藏当前实例时的动画降级。修正了从设置返回详情后 `Esc` 焦点恢复的问题。
- `flutter test --no-pub integration_test/modern_visual_test.dart -d windows` 已构建并启动原生 Windows 窗口。首轮 Steam 注册表读取失败，调整夹具走现有图片读取诊断和示例封面后通过，覆盖深浅主题和四种窗口尺寸。原生环境 DPI 为 100%。最终改动需重跑。
- 额外运行 `flutter test --no-pub --reporter expanded`，383 项通过、4 项跳过，`core_task_test.dart` 的实子进程 `terminal_nonzero` 退出码为 `-1073741816`，用例预期 7，需单独复核。日志保存至 `.artifacts/windows-library-poster-wall/flutter-test.log`。

## 2026-12-06 · 详情基线与封面读取

- 用 `df011e0` 的详情组件和现有实现跑同一 Widget 探针。在 1440×900、1180×760、850×560 与 1.0/1.5 文字缩放下，头图、标签、补丁信息、状态栏和底部操作区的矩形逐项相等，安装和目录按钮可命中。
- 合成样本用 180 张自定义封面文件触发 24 个并发查找，原有实现五轮耗时为 908/922/730/484/526 ms。按已确认设计，在 `SteamArtworkStore` 的一次刷新周期内共用活动账号自定义封面目录枚举；AppID 对应的本地语言回退和图片内容刷新继续使用现有规则。待复测。

### 定向 Flutter 验证

- 功能代码与测试提交 `df6af82`。以下 Flutter 命令在 `apps/windows-flutter` 执行，使用仓库 `.tools/flutter/bin/flutter.bat`。
- `flutter analyze --no-pub` 无问题。`dart format --output=none --set-exit-if-changed` 核对 14 个变更的 Dart 文件，均已格式化。`git diff --cached --check` 通过。
- `flutter test --no-pub --reporter expanded .dart_tool/poster_wall_probe/poster_wall_probe_test.dart test/library_page_test.dart test/library_presentation_test.dart test/game_artwork_test.dart test/steam_artwork_test.dart test/modern_layout_test.dart test/scaled_layout_test.dart test/error_layout_test.dart test/settings_page_test.dart test/patch_selection_test.dart test/patch_management_flow_test.dart test/installation_flow_test.dart test/modern_desktop_test.dart test/game_path_layout_test.dart` 全部通过，共 109 项仓库测试与 2 项本地探针。覆盖首扫、空态、筛选与计数、同 AppID 双实例、滚动与键盘焦点、弹窗与输入法优先级、设置往返、双向封面坐标、缺少落点、快速反向、缩放和减少动画。Widget 测试模拟 DPR 2.0 下 850×560 的网格与详情降级。
- 同进程对照探针再次用 180 张合成封面文件做 24 个并发查找，基线五轮 1169/764/552/550/508 ms，共用枚举后 639/667/406/376/339 ms，封面查找结果一致。该样本测量目录查找，不含图片解码。基线对照和定向测试记录在 `.artifacts/windows-library-poster-wall/focused.log`。
- 全量套件的 `core_task_test.dart` 中 `terminal_nonzero` 单独以 `flutter test --no-pub --reporter expanded test/core_task_test.dart --plain-name 'real child stream: terminal_nonzero'` 重跑，仍收到 `-1073741816`，预期为 7。用例及其 Core 任务实现相对 `df011e0` 无改动。日志为 `.artifacts/windows-library-poster-wall/core-task.log`。

### Windows 原生验收

- `flutter test --no-pub integration_test/modern_visual_test.dart -d windows --reporter expanded --dart-define=PATCHHUB_VISUAL_OUTPUT=<仓库>/.artifacts/windows-library-poster-wall/native-ui` 通过，使用真实 Windows 窗口，覆盖请求尺寸 1440×900、1382×1169、1180×760、850×560 与深浅主题。1180×760 对应客户区 1164×751，六列和双向封面过渡通过。850×560 对应客户区 834×551，四列、1.5 倍文字和无封面落点的双向过渡通过。现有标签、操作区、设置、原生窗口控制一并通过。
- 本机原生运行 DPI 为 100%。Steam 注册表读取失败，本轮使用仓库示例封面和扫描夹具验证窗口与动效。真实 Steam 图片和安装、以及更高原生 DPI 的窗口行为未验收。日志和 46 张截图位于 `.artifacts/windows-library-poster-wall/`。

## 2026-12-06 · 海报墙与侧栏分类统一

- 按用户调整，首次打开默认「有补丁」。海报墙沿用侧栏的「有补丁」「已安装补丁」「全部游戏」「需处理」顺序和图标。本条更新初版设计和原型中默认「全部游戏」的约定。
- 分类顺序、标签、图标和分类条件由 `GameFilter` 定义。海报墙和侧栏消费同一次搜索计算得到的筛选结果与计数，并共享当前分类与搜索词。新增往返回归用例。
- 实现提交 `8cb1e72`。`flutter test --no-pub --reporter expanded test/library_page_test.dart test/library_presentation_test.dart test/error_layout_test.dart test/scaled_layout_test.dart test/settings_page_test.dart test/patch_management_flow_test.dart test/modern_layout_test.dart test/detail_expansion_test.dart test/game_path_layout_test.dart test/patch_selection_test.dart test/installation_state_test.dart` 通过 93 项，覆盖默认分类、图标和顺序、搜索计数以及从海报墙到侧栏再返回的分类同步。最终单独复跑 `test/library_page_test.dart` 通过 12 项。
- `flutter analyze --no-pub`、Dart 格式检查、`git diff --cached --check` 通过。`flutter test --no-pub integration_test/modern_visual_test.dart -d windows --reporter expanded --dart-define=PATCHHUB_VISUAL_OUTPUT=<仓库>/.artifacts/windows-library-poster-wall/filters-native-ui` 通过，使用示例封面覆盖深浅主题、四种窗口尺寸以及 850×560 下的 1.5 倍文字。定向日志和原生截图位于 `.artifacts/windows-library-poster-wall/`。
