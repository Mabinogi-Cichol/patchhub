# Remote 网页 Vue 3 + Naive UI 重构施工记录

## 2026-12-01　方案待确认，待实现

- 基线为 `main` 的 `4df0be3`。核对现有 Remote 网页、Windows 和 Decky 宿主、双端构建入口及契约夹具。
- 设计稿提出单套 Vue 组件响应式排版、安装和来源两个工作区，以及 Vite 静态资源的双端接入。根据用户补充，宽窄屏共用组件树、状态与交互。
- 对照现有功能及项目过度设计审阅规则检查了方案。Naive UI 运行时样式在两端生产 CSP 下的验证列入第一阶段。
- `git diff --check` 通过。使用 `python -` 检查两份新文档的尾随空白、代码块边界、本地链接与功能索引，检查通过。
- 根据用户补充，将一级导航改为左侧侧栏，窄屏从左侧抽屉打开同一个菜单，补充了缩放和键盘操作验收。
- 使用 `ui-ux-pro-max` 重审宽窄屏布局、焦点、错误、海报加载与动效，产出八组静态示意图和一张整体 UX 流程图。示意图使用从 Steam 取到的六张真实 300 × 450 海报，库与任务信息为示例。
- 根据用户补充，实施方案改为 Rust Core 读取 Remote 宿主的 Steam 本地库封面，网页经现有鉴权访问宿主图片数据。设计图资产保留在功能文档内，供方案评审。
- 核对了 40 个示意状态的静态出图、画板尺寸、文档链接及四组关键文字或焦点颜色对比度。`git diff --check` 通过。
- 根据用户补充恢复可操作的 `ux-preview.html`，用实际 DOM 展示同样的 40 个方案状态。预览保留真实 Steam 海报，支持直接操作和切换视口。规范文档链接到 HTML，整体流程图保留 Mermaid 源文，静态截图移至 Git 忽略的 `.artifacts/remote-web-vue-ux-static/`。
- Chromium 本地文件验证通过。检查了 40 个状态在 375、768、1024、1440px 的布局，以及搜索、模拟上传、手机菜单、Esc 焦点归还和切换视口时的 Lua 草稿与任务保留。页面无外部网络请求，文档链接与本地海报资源检查通过。
- 将补丁安装改为一次「确认上传并安装」，移除正常路径中的独立接收步骤。Chromium 在 1440px 和 375px 验证预览在原面板自动显示上传、写入、完成，另验证手机菜单切换、取消上传与异常重查。预览现有 39 个可查看状态。
- 待用户确认设计。前端实现、Core 读图接口、构建及双端实机验收均待执行。

## 2026-12-01　方案确认，开始施工

- 用户确认 Vue 3、Naive UI、响应式左侧导航与海报墙，以及一次确认的上传安装流程。从 `main` 的 `4df0be3` 创建 `feature/remote-web-vue`，进入工具链、Core 读图和界面迁移阶段。

## 2026-12-01　界面与双端接入

- 生产网页已迁移到 Vue 3 + Naive UI，使用 Vite 生成同一套资源。Windows 和 Decky 已接入固定路径、许可证通知及本地海报 HTTP 请求。宿主按次生成 HTML 的样式 nonce。浏览器验证发现 `style-mount-target` 未覆盖 VueUC，改为由 Vite 在 CSS Render 的共用样式创建入口加入 nonce。
- 已实现源任务跟踪、Lua 编辑和一站式安装预览对应的生产交互。只读复核找到初始回执可能覆盖新选游戏的竞态，已在用户切换游戏时使旧响应失效，进入整体验证。
- `python -m unittest discover -s scripts -p test_project_version.py` 14 项、`python -m unittest discover -s scripts -p test_build_sbom.py` 1 项以及 `npm run test:contracts` 通过。实机、原生构建和生产包浏览器验证持续跟进。

## 2026-12-01　定向回归

- Windows 与 WSL Linux 的 `cargo test --locked -p patchhub-core --test steam_artwork` 各 4 项通过，覆盖当前账号、语言、旧缓存、损坏内容与链接边界。`cargo fmt --all -- --check`、协议测试 5 项、生成物检查和 Core、CLI、协议的 Clippy `-D warnings` 通过。
- `npm run typecheck` 和 `npm run test:contracts` 通过。`npm test -w apps/remote-web` 在 1440 和 375px Chromium 中通过，覆盖登录、同 AppID 多实例、本地海报、迟到回执、一次上传安装、内置脚本只读、Lua 错误和 HTTP 复制回退。浏览器未报告 CSP 违规，资源与 API 请求均为同源。
- Windows 的 `flutter test --no-pub test/remote_server_test.dart test/remote_page_test.dart test/wire_contract_test.dart` 151 项通过。Decky 的 `test_remote_server` 15 项、`test_bridge.GeneratedContractTests` 3 项通过。

## 2026-12-02　候选构建完成

- Windows `flutter test --no-pub test/remote_native_test.dart` 通过，实际以 HTTP 提供资源、生成每次响应独立的样式 nonce，并通过新 Core 持久化 Lua 管理。Decky 的 `test_bridge.BridgeIntegrationTests.test_real_core_v5_scan_and_error` 通过。Windows 和 SteamOS release CLI 均从隔离 Steam 缓存读取真实封面，解码后的字节与原图一致，缺图 AppID 省略。
- `scripts/build-windows-flutter.ps1 -SkipRust -ProtocolTestsOnly` 完成 Windows 候选构建，Flutter analyze 和 136 项契约测试通过。实际比对发现 Flutter 增量目录留有旧 Tabler 文件，已补清理及打包夹具。`python -m unittest discover -s scripts -p test_project_version.py` 14 项通过。
- 以 Node 22 执行 `npm run package:plugin -w apps/decky` 和 `scripts/build-windows-flutter.ps1 -SkipRust -Preview` 均通过。Windows Flutter 资源与 Decky 暂存目录的 HTML、JS、CSS 和许可证内容逐字节一致，两个候选目录已清理旧 Remote 资源。Vite 仍有单 JS 包超过默认 500 kB 的提示，当前约 627 kB，gzip 后约 187 kB。
- 待真实 Windows／Steam Deck 与手机之间的局域网验收、安装实际 EXE／ZIP 和 ZIP64、真实大库与断网海报测试。

## 2026-12-02　安装右侧抽屉方案待确认，待实现

- 核对当前安装页的桌面常驻卡片、手机底部抽屉和任务状态持有位置。
- 将方案改为从海报墙任意滚动位置点选游戏后打开右侧抽屉，补充关合后的列表位置与焦点归还、状态入口及后台任务的验收场景。同步更新 UX 规范和可操作预览。
- 用 Playwright 驱动 Chromium 检查 375、768、1024、1440 CSS px 下的预览。验证滚动后开合、列表位置与列数、遮罩和键盘操作，以及模拟上传中切换视口、收起后任务继续、重开结果和换库实例清空选件。文档链接、预览资源和 `git diff --check` 通过。
- 待用户确认设计后修改生产安装页并运行定向回归。
- 根据用户补充，抽屉收起时清除所有卡片的选中样式和 `aria-pressed` 选中状态，重开时仅标记目标卡片。Chromium 在 375、768、1024、1440 CSS px 验证开合时的卡片状态，模拟上传收起后继续并可重开查看。
- 根据用户补充，状态入口仅在抽屉收起且上传或安装仍在进行时出现。Playwright 驱动 Chromium 在 375、768、1024、1440 CSS px 验证仅选游戏或文件时隐藏、实际进入模拟上传和安装后可重开、结束后自动隐藏及焦点归还。另覆盖宿主拒绝、无回执、失败、取消和仍在核对的状态。`git diff --check` 通过。
- 根据用户补充，留在安装页且抽屉收起时，安装成功自动展开一次。Playwright 驱动 Chromium 在 375、768、1024、1440 CSS px 验证预览自动展开、结果焦点和手动关闭后保持收起。另验证已打开时原地更新，手机菜单关闭后展示成功结果，订阅源页仍可继续操作。`git diff --check` 通过。

## 2026-12-02　安装右侧抽屉方案确认，开始施工

- 用户确认开始施工，在 `feature/remote-web-vue` 接入右侧抽屉、实际任务入口和成功自动展开。
- 生产安装页已接入单个右侧 `NDrawer`，用抽屉开合控制海报选中态，并根据真实上传或安装状态显示入口。成功结果通过当前任务的首次完成事件触发，处于订阅源页时保留结果，手机菜单关闭后才展示待展开的结果。
- `npm run test:contracts` 通过，覆盖共享生成契约、Flutter 呈现夹具和 Remote TypeScript 检查。`npm test -w apps/remote-web` 通过，在 nonce CSP 下运行构建后的生产包，覆盖 1440px 桌面、375px 手机和 820 × 375px 横屏。验证长列表打开、遮罩阻挡背景滚动、关闭归还焦点、换库实例清空选件、实际请求发出后显示任务入口，以及成功自动展开和再次关闭。验收也覆盖历史回执、菜单和订阅源页中的完成，以及失败与取消时隐藏入口。默认动效及减少动效均有覆盖。
- `git diff --check` 通过。Vite 仍报告既有的单包体积提示，生产 JS 约 628 kB，gzip 后约 188 kB。浏览器以模拟宿主接口验证，Windows／Steam Deck 与手机的真实局域网验收待执行。

## 2026-12-02　按 UX 预览复核生产状态

- 用户报告成功结果仍显示「更换」、覆盖提示和提交按钮。此前浏览器回归验证了成功展开和结果文字，未断言结果页的完整内容。将文件确认表单与任务视图分开，生产状态使用只读文件摘要、与结果对应的颜色和操作。缺回执已由宿主确认时，可保留选件返回文件确认；恢复的历史回执仅展示宿主已知的补丁格式。
- 安装成功、失败、取消均提供「返回海报墙」。此操作确认已阅读结果，下一次选择同一游戏时从文件选择开始。上传、回执核对、宿主忙、安装、取消中和任务读取失败均核对状态文案和对应按钮；生产进度支持宿主仅报告文件数。预览同步补上无回执时的手动返回和确认结果后的清理交互。
- `npm test -w apps/remote-web`、`npm run test:contracts` 和 `git diff --check` 通过。回归新增成功色和说明、只读文件摘要、结果操作、安装表单已移除，以及结果确认后可重新选择同一游戏的断言。
- 以 `node .artifacts/remote-ux-audit.mjs` 在 Chromium 用模拟宿主对照构建出的生产包与预览全部 39 个状态。1440px 与 375px 各核对 38 个共用状态，手机菜单单独在 375px 核对，共 77 个检查。安装页 19 个状态的 38 项检查通过，成功状态已人工并排核对截图。整个 Remote 有 29 个状态符合本次核对的主要内容和操作，以下 10 个仍有差异。逐项结果及成功状态截图在本地 `.artifacts/remote-ux-state-audit/`。

| 页面 | 仍有差异的状态 | 差异 |
| --- | --- | --- |
| 连接 | 宿主无法连接 | 生产显示连接错误，预览另有专用说明和「重新连接」按钮。 |
| 订阅源列表 | 来源列表、读取中、空列表、读取失败 | 启停标记位于名称列。加载保留列表，空态按组显示，读取失败在原列表上提示。预览分别使用启停列、骨架、独立空态和独立错误面板。 |
| 订阅源设置 | 自定义设置、内置设置、保存失败 | 生产按字段保存，预览统一保存。生产报错位置更靠下，375px 下生产设置抽屉宽过视口。 |
| Lua | 导入、AI 提示词读取失败 | 两个场景均可完成对应操作，确认或重试按钮文案与预览有差别。 |

- 本轮修正安装页。登录和订阅源相关差异已记录，双端真实局域网验收仍待执行。

## 2026-12-02　全站按既有 UX 预览校准

- 用户要求生产页面完全按可操作预览还原，指出导航的选中态与图标、订阅源工具栏按钮、Lua 导入弹窗仍偏离设计。以当前预览为视觉基准，在 `feature/remote-web-vue` 实施并逐页对照，覆盖连接、导航、海报墙、安装抽屉、订阅源及 Lua 操作。
- 已接入预览中共用的按钮、输入框、图标、排版和状态样式，更新连接页和桌面／手机菜单，安装区沿用原有任务流程。订阅源恢复独立状态列和空／错／加载面板，设置抽屉提供一个保存入口，沿用现有接口。Lua 弹窗改为预览的文件行、提示词折叠区、编辑区及操作栏。
- 并排对照后补齐内容区独立滚动和固定滚动条留白、连接页地址圆点、移动抽屉内边距。独立审查实测发现脚本与删除弹窗叠加管理抽屉遮罩、来源重试仍沿用旧失败色，已修正并保留管理草稿和返回路径。
- `npm test -w apps/remote-web`、`npm run test:contracts` 和 `git diff --check` 通过。生产包回归增加导航选中样式和图标、来源工具栏样式、设置抽屉宽度、脚本弹窗尺寸和弹层切换的断言，也覆盖横屏的安装结果。
- Chrome 以模拟宿主运行生产包和本地预览，在 375、768、1024、1440 CSS px 核对 39 个状态的 154 个适用组合，全部通过。分别比较连接、手机菜单、海报墙、安装状态、订阅源和 Lua 弹窗的截图。最后四宽补核来源正常、首次更新未启动和保存后刷新失败，验证离线重查按钮、最近检查和重试过程的状态颜色。截图对照、逐项结果和可切换视口的目录页位于本地 `.artifacts/remote-preview-parity/`。
- 设置仍使用现有宿主的分字段接口。多项修改按顺序提交，发生部分失败时提示已有修改保存并保留表单。双端局域网实机验收仍待执行。

## 2026-12-02　生产包交互调研

- 从 `feature/remote-web-vue` 的 `bf13f6f` 构建生产包。用 `npm.cmd run build -w apps/remote-web -- --outDir ../../.artifacts/remote-ux-interaction-20261202/dist` 和 `node .artifacts/remote-ux-interaction-20261202/audit.mjs` 完成 20 个调研用例并保存结果。优先复现了 Lua 源码焦点丢失、安装任务首次恢复查询失败时无重查入口、遮罩下背景仍滚动，以及批量更新启动时可重复提交。
- `npm test -w apps/remote-web` 使用本机 Chrome 通过。Playwright Headless Shell 两次在既有弹窗宽度断言处读到过渡中的尺寸，未通过该断言。具体交互、证据路径、待验证环境和分阶段验收条件见 [易用性调研与优化方案](ux-optimization.md)，待审阅、待实现。

## 2026-12-02　交互优化方案确认，开始施工

- 用户确认按易用性优化方案施工和本地提交。已核对 `feature/remote-web-vue`、基线 `bf13f6f`，工作区仅有交接的方案与进展记录改动。验证以生产包、模拟宿主和实际浏览器输入为准。

- 首轮实现已接入 Lua 与删除弹窗焦点边界、提示词复制回退、读写错误与批量启动保护。安装页按 `game_id` 持有任务及终态入口，新增目标定位、实际工作区滚动锁和恢复后的状态重查。连接密钥错误与清除搜索后回到对应输入。宿主接口沿用现有契约。
- `npm.cmd run test:contracts` 已通过共享契约、Flutter 呈现夹具和 Remote 类型检查。开始生产包浏览器回归。

- 首轮浏览器回归发现两个时序问题。恢复历史回执的首个快照未返回时不能顶替当前文件草稿。编辑和删除弹窗退出后，等退场完成才重开来源管理抽屉。Naive UI 的焦点查找需要按钮带显式 `tabindex` 才可从边界哨兵回到按钮，已补齐脚本、删除确认和菜单的首尾控件。
- 最新一轮已实测受信任环回、异步写入被浏览器策略拒绝、本机 WLAN 普通 HTTP、以及模拟两条自动复制路径均失败的四种情况。剪贴板独立读回 1,443 字符并逐字比较，最后均以实际键盘粘贴进入原生 Lua 编辑区。桌面和触屏模拟的源码点击、拖选、键盘选取以及只读写入保护已完成回归验证。

## 2026-12-02　生产包复验

- 修复代码和定向浏览器回归已提交为 `8cd409f`。
- 使用 `npm.cmd test -w apps/remote-web` 构建生产包并通过浏览器回归。本机 Chrome 和 Playwright Chromium Headless Shell 均通过。视口尺寸与弹窗宽度断言等断点状态和过渡稳定后执行。`npm.cmd run test:contracts`、`npm.cmd run typecheck` 及 `git diff --check` 通过。
- [交互复验脚本](../../../.artifacts/remote-ux-interaction-20261202-fix/audit.mjs) 对同一生产包使用模拟宿主、nonce CSP、鼠标、键盘和触点，20 个用例通过。[结果及请求记录](../../../.artifacts/remote-ux-interaction-20261202-fix/results.json) 包含生产文件 SHA-256。[运行日志](../../../.artifacts/remote-ux-interaction-20261202-fix/run.log) 记录焦点、剪贴板与滚动断言。原调研证据单独保留。
- 安装回归覆盖普通选中复原、双库实例精确定位、筛选和列表移除实例、任务跨工作区、上传 100% 等回执、遮罩下滚轮与触点锁定、失败、取消、无回执和首次 503 后原地重查。成功结果自动展开时保留入口占位，避免工作区在列表底部跳动。收起后可查看终态，直到确认或关闭提示。
- 来源回归覆盖导入文件、编辑、内置只读、删除确认的焦点循环与归还、GET 失败不发 PUT、写入失败保留原稿、删除失败原地重试、非法间隔和部分保存后的定向重试。延迟期间连点只发送一次批量 POST，空结果、启动失败及两行不同结果均验证。320、375 和 820px 下复核长错误文字无横向溢出，手机尺寸下检查关键按钮及提示词折叠行至少 44px 高。
- 触屏模拟中的普通菜单能一次触点关闭。在先滑海报、打开菜单、再滑遮罩的组合中，首次关闭触点有 `pointerup` 和 `touchend`，浏览器未生成 `click`。第二次触点产生 `click` 并关闭，待真实手机复验。真实 Android / iOS、系统剪贴板及长按菜单、读屏、Windows / Steam Deck 实际宿主和真实游戏安装仍待验。本次验证使用合成游戏与来源数据。
