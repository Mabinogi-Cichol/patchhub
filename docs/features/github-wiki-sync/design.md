# GitHub Wiki 建设与 CI 自动同步设计

## 目标

建立 PatchHub 面向用户的 GitHub Wiki 体系，并以仓库内 `docs/wiki/` 作为单一事实源（Single Source of Truth），通过 GitHub Actions 自动镜像同步至 `Mabinogi-Cichol/patchhub.wiki.git`，消除仓库文档与 Wiki 手动双份维护带来的内容漂移。

## 方案

### 1. 目录与页面规划（单一事实源 `docs/wiki/`）

所有 Wiki 页面集中存放在 `docs/wiki/`。文件名统一使用 ASCII kebab-case，保证 GitHub Wiki URL 整洁且跨平台稳定；侧边栏与页面正文标题统一使用简体中文。

| 文件 | 页面用途 | 主要内容与素材来源 |
| --- | --- | --- |
| `docs/wiki/Home.md` | Wiki 首页 | PatchHub 一句话简介（Windows 桌面端 / Steam Deck Decky 插件）、核心能力、双端截图与场景导航入口 |
| `docs/wiki/_Sidebar.md` | 侧边栏导航 | 按“快速开始 / 自定义订阅源 / 支持与说明”三组组织全部 Wiki 页面跳转链接 |
| `docs/wiki/Installation.md` | 安装与更新指南 | Windows 安装版（`setup.exe`）与便携版（`portable.zip`）、Steam Deck 前置要求（Decky Loader）、命令行在线安装及常用参数（`--check` / `--version` / `--yes` / `--recover`）、ZIP 离线安装（开发者模式提示）、双端应用内更新；剔除原 `apps/decky/README.md` 中的内部研发/未发布表述 |
| `docs/wiki/User-Guide.md` | 客户端使用指南 | 扫描筛选、6 个内置订阅源（Shiravune / `patchmoe`、Kagura 国内、Kagura 海外、YOZAKURA、HIKARI PULSE、HGamer 补查源）、索引源与补查源区别、ZIP/7Z/EXE 安装与覆盖语义、无自动备份/回滚/卸载风险提示、缓存清理 |
| `docs/wiki/LAN-Remote.md` | 局域网 Remote 使用指南 | Windows / Steam Deck 开启 Remote、选择局域网 IPv4、6 位一次性密钥、远程上传本地补丁安装、远程管理订阅源与导入 Lua 脚本、HTTP 明文局域网安全提醒 |
| `docs/wiki/Custom-Sources.md` | 自定义订阅源：导入与 AI 生成 | 面向普通用户的 4 步流程（复制 AI 提示词 → 问答确认 → 粘贴 Lua → 保存导入）、宿主自动生成 ID 与改名规则、内置源只读保护与复制为新源、调试清缓存与安全提醒 |
| `docs/wiki/Custom-Sources-Reference.md` | 自定义订阅源：Lua 开发参考 | 面向脚本作者与 AI 助手：`meta` 元数据表规范、废弃字段提醒、入口函数与数据契约、`ctx` 完整 API、Lua 5.4 沙箱限制与错误码速查、3 个完整单文件示例与内置脚本链接 |
| `docs/wiki/FAQ.md` | 常见问题与故障排查 | 新增汇总：扫描不到游戏、Shiravune WebView2 与真人验证失败、Decky 本地 ZIP 安装入口需开启开发者模式、命令行安装排错（勿用 `sudo`、Loader 与 CEF 端口要求）、安装中断恢复、代理/FakeIP 网络注意、日志脱敏与 Bug 反馈 |
| `docs/wiki/Privacy.md` | 隐私与本地数据说明 | 复用 `docs/privacy.md`，补齐 v0.9.1 新增的 `HIKARI PULSE` 默认启用说明，说明无遥测/无账号、联网清单、后台浏览器会话隔离、日志脱敏与 Decky 降权运行 |

### 2. 图片与链接策略

- GitHub Wiki 为独立仓库，不支持主仓库相对路径；Wiki 内所有截图统一使用绝对原始文件地址：
  `https://raw.githubusercontent.com/Mabinogi-Cichol/patchhub/main/docs/images/...`
- Wiki 页面之间互相跳转统一使用 GitHub Wiki 原生短链接（例如 `[安装与更新指南](Installation)`），不附带 `.md` 后缀。
- 引用仓库源码文件（如内置 Lua 脚本、AI 提示词模板）时使用完整 GitHub `blob/main/` 链接。

### 3. CI 自动同步方案（`.github/workflows/sync-wiki.yml`）

- **触发条件**：
  - `push` 到 `main` 分支，且路径匹配 `docs/wiki/**` 或 `.github/workflows/sync-wiki.yml`。
  - 支持 `workflow_dispatch` 手动触发，便于首次初始化或异常补同步。
- **权限与并发**：
  - 工作流级 `permissions: contents: write`，直接使用仓库内置 `GITHUB_TOKEN`，不引入第三方 Wiki Sync Action。
  - 配置 `concurrency: { group: sync-wiki, cancel-in-progress: false }`，避免并发推送 Wiki 仓库产生冲突。
- **同步步骤**：
  - 运行环境：`ubuntu-22.04`，`timeout-minutes: 5`。
  - 使用 `actions/checkout@v4` 检出主仓库。
  - 克隆 `https://x-access-token:${GITHUB_TOKEN}@github.com/${GITHUB_REPOSITORY}.wiki.git` 至临时目录 `wiki/`。
  - 执行 `rsync -a --delete --exclude='.git' docs/wiki/ wiki/` 镜像同步（确保 `docs/wiki/` 删除或重命名页面时 Wiki 仓库同步更新）。
  - 检查 `git status --porcelain`：若存在差异，则以 `github-actions[bot]` 身份提交并推送（提交信息携带源 commit SHA）；若无差异则直接跳过，避免空提交报错。
- **对现有主 CI 的影响**：
  - 已核查 `.github/ci/select_jobs.py`：`docs/wiki/*.md` 不在应用嵌入 Markdown 白名单中，修改 Wiki 正文不会触发 `ci.yml` 的 `core`、`windows`、`decky` 全平台构建。

## 边界

- **保留随应用分发的文档**：`docs/client-guide.md` 与 `docs/privacy.md` 仍被 Windows 构建/打包流程引用（见 `.github/ci/select_jobs.py`），**必须保留在原路径**；施工时顺手在 `docs/privacy.md` 中补齐 `HIKARI PULSE` 条目，保持与 Wiki 一致。
- **保留历史外部链接**：`docs/custom-subscription-sources.md` 保留原位，避免已有外部引用失效。
- **精简 `README.md`**：保持项目简介、效果截图、最简一键安装与构建入口，仅补充指向 GitHub Wiki 的导航链接。
- **不进入 Wiki 的内容**：`docs/features/` 下的设计/进度/审查文档、`docs/releases/`（GitHub Releases 页面已自带展示）以及内部架构/协议说明（如 `apps/decky/README.md` 前半段）不发布至 Wiki。
- **不依赖第三方同步 Action**：仅使用官方 `actions/checkout@v4` 与原生 `git` / `rsync`。

## 前置条件与人工操作

1. **首次初始化 Wiki 仓库**：GitHub Wiki 仓库只有在网页端完成一次初始化（打开仓库 Wiki 页，点击 “Create the first page” 并保存任意首页）后，`https://github.com/Mabinogi-Cichol/patchhub.wiki.git` 才允许 `git clone` 和推送。
2. **确认 Actions 写入权限**：仓库 `Settings → Actions → General → Workflow permissions` 需允许工作流具备读写权限（或保证 workflow 级 `permissions: contents: write` 生效）。

## 分阶段施工计划

1. **阶段 1：编写 Wiki 文档与同步更新入口**
   - 编写 `docs/wiki/` 全部 9 个页面（含 `_Sidebar.md`）。
   - 同步更新 `docs/privacy.md`（补齐 `HIKARI PULSE` 默认启用说明）。
   - 更新 `README.md`，补充指向 GitHub Wiki 各核心页面的导航入口。
2. **阶段 2：新增 CI 自动同步工作流与本地验证**
   - 新增 `.github/workflows/sync-wiki.yml`。
   - 对同步逻辑执行本地干跑/校验，并运行 `.github/ci/test_*.py` 确认 `docs/wiki/*.md` 不会误触发主 CI 构建。
3. **阶段 3：合并与首次线上同步验收**
   - 合并至 `main` 后通过自动触发或 `workflow_dispatch` 执行首次同步。
   - 在线核验 GitHub Wiki 页面渲染、侧边栏跳转、图片加载及重复触发无空提交。

## 验收标准

- `docs/wiki/` 下 9 份 Markdown 文件结构完整、面向用户且无内部研发/未发布过时文案，站内短链接与图片绝对地址准确有效。
- 修改 `docs/wiki/*.md` 不会触发 `.github/workflows/ci.yml` 的 `core`、`windows`、`decky` 构建任务（通过 `.github/ci/test_*.py` 或 `select_jobs` 验证）。
- 推送 `main` 或手动触发 `.github/workflows/sync-wiki.yml` 后，GitHub Wiki 仓库准确镜像 `docs/wiki/` 内容；在内容无变化时重复触发不会报错或产生空提交。
