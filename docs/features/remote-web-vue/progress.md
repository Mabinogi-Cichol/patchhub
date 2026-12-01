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
