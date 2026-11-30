# Remote 上传补丁安装施工记录

状态 **已实现，四阶段验收完成**。[设计](design.md)

## 2026-12-01

- 从 `main` 的 `e9a09f4` 创建 `feature/remote-patch-installation`。核对共享 Remote 网页、双宿主鉴权和任务、Steam scan 投影、`install_patch` 参数及 Rust EXE/ZIP 已取得文件编排。
- 完成首版设计和功能索引。按 `overengineering-review` 复核方案，采用单请求直接上传、现有安装槽位和现有解包写入入口。上传 ID 对应单个暂存文件，网页重连时从会话恢复任务查询。
- 运行 `git diff --check` 并检查设计文档的相对链接、功能索引及两张 Mermaid 图。应用代码、运行测试与双端实机验收待施工。
- 用户确认开始施工，要求完成四个阶段。Rust 安装与协议、Decky 宿主、共享网页并行推进，Windows 宿主和集成验收同步开展。

### 第 1 阶段 · Rust 安装与协议

- `install_patch` 已接入 `local_archive`，复用现有 ZIP/EXE 解包、直接写入和事务结果。本地包不依赖候选或下载，也不触发全局缓存清理。已生成 TS、Python、Flutter schema 和请求夹具。
- Windows Rust 安装器 120 项通过，3 项按条件跳过。单独提供生产 worker 运行上传 EXE golden 测试，校验真实写入文件的 SHA-256。ZIP 测试覆盖首次安装、覆盖重装、无订阅、保留缓存、直接写入后取消、格式错误和移除实例。
- `cargo test -p patchhub-cli --offline` 的 51 项单测和 6 项集成通过，另补跑 CLI 真实上传 ZIP 与 `selection_id: null` 进度验证。协议 5 项、Decky 生成契约 3 项通过。格式、对应包全目标 Clippy、生成物一致性检查通过。

### 第 2 阶段 · Windows 与 Decky 宿主

- 接通 Steam 实例列表、原始请求体上传、已有安装槽位及任务查询和取消。独立审阅发现 Windows 后续安装会覆盖旧网页回执，双端异常退出会留下暂存文件。Windows 改用有界会话任务表，双端启动或首次上传时确认没有旧的 core/worker 进程后清理遗留文件，并在正常退出路径等待安装和暂存收尾。
- WSL 执行 `test_remote_server.py`（14 项）和 `test_install_pipeline.py`（4 项）通过。Flutter 静态分析及 Remote、应用生命周期、安装流程、核心协议六组定向测试（46 项）通过。

### 第 3 阶段 · 共享 Remote 网页

- 新增「Steam 游戏」页签、搜索、选包、上传/安装进度和取消。响应丢失时按提交 ID 找回原任务。原有来源操作继续通过契约和交互回归。
- `npm run test:contracts`、Decky 类型检查与打包通过，Windows Release 构建完成。Chrome 以 1280 px 和 390 px 连接实际 Deck Remote，检查选择流程、文件控件、焦点和横向尺寸。验收时去掉重复标题，并限制长游戏列表的显示高度，让文件控件保持可达。

### 第 4 阶段 · 双设备实机验收

- Steam Deck 的 Decky Loader v3.3.1 使用本地 ZIP 安装 PatchHub 0.7.4 验收包。通过实际 Steam CEF 检查单一插件实例与本机扫描、安装任务及事务 RPC。旧版 0.7.2 部署前无活动安装。
- Windows Chrome 经物理局域网向 Deck 上传 ZIP、126,137,104 字节的 EXE 和 4,294,967,583 字节的 ZIP64，均完成安装。浏览器的上传进度到达完整 ZIP64 字节数。Deck Steam 测试实例实际写入 2,505 个文件，ZIP64 成员 4,294,967,325 字节，上传暂存目录已空。
- Steam Deck 经物理局域网向 Windows 上传 ZIP 和 EXE，均完成。Windows 界面自动化未获批准，实际接口与写入由 Flutter 验收进程运行生产 Remote 服务、随包资源和 Release CLI/worker。最终 Windows Release 构建成功，并逐一核对 5 份随包网页文件。
- 两端相同 ZIP/EXE 产生的 2,504 个文件大小和 SHA-256 全部相同。5 次 HTTP 安装结果的事务 ID 均与各宿主 CLI 或 RPC 历史一致，前一次成功安装在下一次覆盖后显示为 `superseded`。验收进程最初把两条 Windows 历史都预期为 `committed`，改用实际状态和事务 ID 复核后通过。
- 最终 Decky 测试包 SHA-256 为 `491b1f47e1ba5d1a3ff533246be5962703ced0eb4959508b79b9669b45aac8d6`。设备上 32 项文件及实际 HTTP 提供的 5 份网页资源均与包一致。Loader 正常运行、插件实例为 1，设置文件哈希前后一致。已验证游戏模式 Remote 设置页和最新桌面、窄屏网页。按开发部署流程未备份旧插件。
- Windows 与 Deck 的上传暂存均为空。已移除双方 Steam 验收实例及本轮 Deck 传输暂存，恢复 Deck Remote 为关闭。截图、SHA-256 清单与 RPC/CLI 验收摘要见本地忽略目录 `.artifacts/remote-patch-installation/`。落盘验收对象为隔离的 Steam 测试实例。
