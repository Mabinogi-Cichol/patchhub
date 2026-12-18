# 原生支持 `.7z` 补丁包设计方案

> 状态：设计待确认（`feature/7z-patch-support`）

## 1. 背景与问题

在接入 HIKARI PULSE 等官方订阅源时，部分补丁直链为 `.7z` 压缩包（例如 `https://extended.hikarifield.co.jp/parfait/parfait_extended_contents.7z`）。

当前仓库中的格式识别、安装编排与契约仅覆盖 `.zip` 与 `.exe`：
- `crates/core/src/sources/identity/text.rs::format()` 仅识别 `.exe` 和 `.zip`，其余后缀统一返回 `"web"`。
- `crates/core/src/sources/identity/candidates.rs` 将对应镜像归类为 `ArtifactFormat::Web`，无法在 `crates/core/src/projection.rs` 与 `crates/core/src/installer/resolve.rs` 中生成 `selection_id`。
- 结果导致前端展示「未找到下载链接」（或仅能作为普通网页引导），且在手动输入直链、Remote 本地上传及核心安装流程中均无法自动下载、解压并安装 `.7z` 补丁包。

---

## 2. 目标与非目标

### 2.1 目标
1. **全链路原生支持 `.7z` 补丁包**：覆盖来源识别、候选构建、自动/手动下载获取、流式解压直接安装、手动输入直链与 Remote 本地上传。
2. **双平台一致实现**：Windows 与 SteamOS/Linux（Decky）共用同一套纯 Rust 核心解压逻辑与安全校验。
3. **跨端契约与交互同步**：同步更新协议 v5 能力声明、生成契约、Windows Flutter、Decky 插件、Remote 网页及自定义订阅源文档。
4. **复用现有链路、避免过度设计**：复用现有的下载缓存、请求账本、直接写入事务、包装目录剥离及路径安全校验，只引入必需的最小改动。

### 2.2 非目标
- **不支持多卷分卷压缩包**（如 `.7z.001`、`.7z.002`）。
- **不支持加密（需密码）`.7z` 包**的交互式输入密码或解密。
- **不修改静态签名目录下载器**（`crates/core/src/download.rs` 保持冻结，仅面向动态来源、手动直链与 Remote 本地上传）。
- **不引入重型备份或自动回滚机制**：严格沿用 v0.2.0 起确立的直接覆盖安装语义（不创建自动备份、完整暂存副本或自动回滚）。

---

## 3. 格式模型与向后兼容

### 3.1 独立格式标识 `7z` 与压缩包编排复用
采用**独立格式标识 `7z`**（不将 `.7z` 伪装为 `zip`），同时在安装编排层复用现有压缩包直接安装管线：

| 模块 / 文件 | 变更内容 |
| --- | --- |
| `crates/core/src/sources/identity/text.rs` | `format(url)` 新增 `.7z` 后缀识别，返回 `"7z"`（仅匹配路径以 `.7z` 结尾，不匹配 `.7z.001` 等分卷后缀）。 |
| `crates/core/src/sources/model.rs` | `ArtifactFormat` 枚举新增 `#[serde(rename = "7z")] SevenZip`。 |
| `crates/core/src/sources/identity/candidates.rs` | `parse_format` 新增 `"7z" => ArtifactFormat::SevenZip`；`mirror_key` 扩展为 `"zip" \| "7z" \| "exe"` 以正确提取文件名与版本号；`validate_candidate` 允许 `mirror.format` 为 `"7z"`。 |
| `crates/core/src/sources/adapters/script.rs` | `validate_detail` 中 `reported_format` 白名单扩展包含 `"7z"`。 |
| `crates/core/src/catalog.rs` | `SupportLevel` 枚举新增 `#[serde(rename = "publisher_7z")] Publisher7z`。 |
| `crates/core/src/installer/resolve.rs` | `MirrorKind` 新增 `SevenZip`；新增 `sevenz_selection_id`、`parse_7z_selection_id`、`resolve_7z`（选择 ID 格式 `7z-selection-<hex24>-<appid>`，复用 `parse_selection_id`）；`manual_selection::selection_id` 与 `resolve` 扩展支持 `"7z"`。 |
| `crates/core/src/installer/service.rs` | 新增 `SevenZipSelectionId`、`InstallTarget::Publisher7zSelection`、`LocalArchiveFormat::SevenZip`（`#[serde(rename = "7z")]`）。 |
| `crates/core/src/projection.rs` | `HostCapabilities` 新增 `seven_zip: LinkCapability`；`PreviewTarget` 新增 `Publisher7zSelection(String)`；`project_instance_impl` 识别 `"7z"` 镜像并生成 `SupportLevel::Publisher7z`（保持与 `zip` 一致的自动/手动镜像选择与预览能力）。 |
| `crates/protocol/src/lib.rs` | `InstallerFormats` 新增 `seven_zip`（`#[serde(rename = "7z")]`）；`InstallerLinks` 新增 `seven_zip`（`#[serde(rename = "7z")]`）；`validate_capabilities` 校验 `"7z": "supported"` 与 `"publisher_7z"` 策略；`validate_request` 校验 `SevenZipSelectionId`。 |
| `crates/cli/src/runtime.rs` | `capabilities()` 输出 `"formats": { "zip": "supported", "7z": "supported", "exe": "supported" }`、`"strategies": ["publisher_zip", "publisher_7z", "publisher_exe"]` 及 `"links": {"zip": link, "7z": link, "exe": link}`；`install_patch` 与 `preview` 分发 `7z-selection-` 前缀。 |

### 3.2 缓存与指纹向后兼容
1. **不递增缓存 Schema 版本号**：
   - 保持 `SOURCE_INDEX_SCHEMA_VERSION`、`SOURCE_DETAIL_SCHEMA_VERSION` 与 `PARSER_VERSION` 不变，避免用户升级后所有无关来源索引与详情缓存整体失效。
   - `ArtifactFormat::SevenZip` 与 `SupportLevel::Publisher7z` 为纯新增枚举变体，反序列化完全向后兼容已有本地 JSON 记录。
2. **存量 `.zip` / `.exe` / `web` 指纹零扰动**：
   - 已有 `.zip`、`.exe` 及普通网页镜像的 `candidate_id`、`fingerprint` 与 `selection_id` 保持 100% 不变。
3. **旧缓存 `.7z` 条目的惰性重判**：
   - 对于升级前已落盘为 `mirror.format = "web"` 但 `mirror.url` 指向 `.7z` 的存量 `SourceDetail` 缓存，在 `candidates.rs::detail_candidates` 构造候选时执行惰性重判：当 `m.format == "web"` 且 `text::format(&m.url) == "7z"` 时，按 `"7z"` 处理（同步更新镜像格式视图与 `format_observed`）。用户无需强制清理缓存，重新匹配或更新来源即可生效。

---

## 4. 下载、解压与安装实现方案

### 4.1 依赖选型：`sevenz-rust2`
- **选型结论**：在 `crates/core/Cargo.toml` 引入纯 Rust crate `sevenz-rust2`。
- **许可证与跨平台**：`sevenz-rust2` 采用 **Apache-2.0** 许可证，与仓库 `MIT` 许可证兼容；纯 Rust 实现，无任何 C/C++ 工具链或系统外部命令（`7z` CLI）依赖，在 Windows 与 SteamOS/Linux 上行为完全一致。
- **依赖体积复用**：`crates/core/Cargo.toml` 当前已直接依赖同维护者（`hasenbanck`）的 `lzma-rust2 = "0.21"`；`sevenz-rust2` 底层直接复用 `lzma-rust2` 处理 LZMA / LZMA2，可支持 COPY、LZMA、LZMA2、PPMD、BCJ、BCJ2、DELTA 等常用编码与过滤器，显著控制二进制体积与依赖树增量。
- **Feature 约束**：生产 `[dependencies]` 仅启用解压所需的最小默认能力（施工时对齐与 `lzma-rust2 = "0.21"` 兼容的稳定版本）；`compress` feature 仅在 `[dev-dependencies]` 启用，用于单元测试构造各类 `.7z` 夹具。

### 4.2 下载获取与缓存（`crates/core/src/installer/acquire.rs`）
1. **魔数识别**：将 `copy_verified` 与 `detect_archive` 的魔数读取缓冲从 4 字节扩展到 **6 字节**，新增 7z 文件头魔数校验：`b"7z\xBC\xAF\x27\x1C"`（`[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]`）。
2. **`ArchiveKind` 扩展**：
   - `ArchiveKind` 新增 `SevenZip`（扩展名 `"7z"`，允许 `allowed_url(..., true)`）。
   - `ArchiveKind::Manual` 在 `detect_archive` 中自动识别 `Zip` / `SevenZip` / `Exe`，并在错误信息中兼容扩展提示。
   - `local_archive` 支持校验 `"7z"` 格式魔数。
3. **内容寻址缓存**：
   - 下载完成后按 `<sha256>.7z` 与 `<sha256>.json`（`format: "7z"`）落盘至 `installer/rust-v1/downloads/`。
   - `load_cached` 的格式白名单从 `"zip" | "exe"` 扩展为 `"zip" | "7z" | "exe"`。
   - `crates/core/src/installer/cache.rs` 按文件树扫描清理，无需额外改动；`crates/cli/src/remote.rs` 与 `apps/decky/backend/state_host.py` 中的远端上传孤儿文件清理白名单补充 `"7z"`。

### 4.3 压缩包共享抽象层与格式解码分层
将原有 `zip_recipe.rs` 中的通用规划与写盘逻辑下沉为共享压缩包层，与具体格式解码器解耦，避免在每个格式中重复编写目录核对、路径安全与写盘校验逻辑：

1. **共享压缩包层（新增 `crates/core/src/installer/archive_recipe.rs`）**：
   - **统一数据结构**：定义 `Member` 与 `RawMember`（由各格式解码器解析容器元数据后产出）。
   - **统一规划与目录核对（`plan_members`）**：
     - 校验游戏根目录绝对路径与 `no_links(root)`（`unsafe_game_root`）；
     - 跳过纯 `.` 目录条目，将反斜杠统一替换为 `/`；
     - 经 `relative()` 拦截 `..`、绝对路径、盘符前缀、`\0` 及 Windows NTFS ADS `:`；
     - 过滤空目录并拒绝空归档（`empty_recipe`）；
     - 统一执行 `strip_wrapper()` 剥离外层单一包装目录，确保不同压缩格式的目录对齐行为完全一致。
   - **统一单成员流式写盘与校验（`write_member_to_target`）**：
     - 核对 `plan.targets` 与 `member.destination` 一致性（`archive_member_plan_changed` / 原有对应错误码）；
     - 通过 `install::open_direct_target(&target.file)` + 256 KiB `BufWriter` 从任意 `impl Read` 流式写入；
     - 每次读写前检查 `cancel.load(Ordering::Relaxed)` 与 `operation::check()`，实现即时取消响应；
     - 逐文件调用 `operation::file`、`operation::advance`、`operation::finish_file` 汇报字节与文件进度；
     - 校验写入字节数 `total <= member.size` 与结束时 `total == member.size`，同步计算 SHA-256 并校验可选 `expected_sha256`，写入完成后调用 `sync_all()`；
     - 所有成员写入结束后，通过公共辅助函数统一对所有涉及的父目录调用 `install::sync_directory()`。
2. **格式解码层（`zip_recipe.rs` 与新增 `sevenz_recipe.rs`）**：
   - 仅负责容器打开、格式专属安全检查与遍历驱动，不承载路径剥离、磁盘写入与进度计算逻辑：
     - **`zip_recipe.rs`**：负责 EOCD/ZIP64/Central Directory 解析、UTF-8 文件名与 Unix 模式检查，产出 `RawMember` 交给 `archive_recipe::plan_members`；解压时按索引顺序读取成员流并交给 `archive_recipe::write_member_to_target`。
     - **`sevenz_recipe.rs`**：基于 `sevenz-rust2` 解析容器，执行加密检测（`sevenz_encrypted_unsupported`）、符号链接/重解析点/anti-item 检查（`sevenz_link_or_special_file` / `invalid_7z`）、损坏或分卷首片报错（`invalid_7z`），产出 `RawMember` 交给 `archive_recipe::plan_members`；解压时使用 `for_each_entries` 对固实（Solid）归档执行**单遍顺序流式解码**（避免按索引随机重开导致 $O(N^2)$ 性能退化），在回调中按索引映射目标并交给 `archive_recipe::write_member_to_target`。
3. **不使用重型 Trait 体系**：
   - 保持普通共享函数与轻量内部枚举，不引入复杂泛型或动态分发层；`extract_exe` 继续保持独立。

### 4.4 统一编排与事务、覆盖、回滚语义（`crates/core/src/installer/orchestrator.rs`）
- **统一压缩包安装编排（`extract_archive`）**：
  - 将原 `extract_zip` 泛化为统一的 `extract_archive`，通过轻量 `enum OpenedArchive { Zip(zip_recipe::Archive), SevenZip(sevenz_recipe::Archive) }` 封装“打开/规划”和“解压”入口。
  - 其余 `content_identity`、总大小溢出检查、`install::begin_direct_at`、`record_plan` 与 `finish_extraction`（`commit_direct_at` / `fail_direct_at`）全部共用一套编排逻辑，不复制第二份事务流程。
  - `orchestrator::ArchiveKind` 新增 `SevenZip`；本地/手动兜底 `release_id` 使用 `format!("7z-content-{}", acquired.sha256)`。
- **覆盖与回滚语义不变**：与现有 v0.2.0+ ZIP/EXE 直接安装保持完全一致——直接覆盖目标路径普通文件，不创建自动备份或完整暂存副本，不自动回滚；写入前取消返回 `task_cancelled`，写入后取消或失败记录 `cancelled_incomplete` / `install_incomplete`，允许用户重新安装覆盖。

### 4.5 后续压缩格式扩展规范
后续若需新增其他纯 Rust 支持的压缩归档格式，必须沿用本设计确立的分层约束：
1. **解码隔离**：仅新增独立的格式解码模块（只负责魔数识别、容器解析、格式专属安全校验及遍历驱动）。
2. **规划与写盘复用**：规划阶段的目录核对、路径安全、包装目录剥离，以及写盘阶段的流式写入、进度/取消、SHA-256 校验与落盘同步，一律复用 `archive_recipe.rs`。
3. **编排复用**：安装事务编排一律接入 `orchestrator.rs` 的 `OpenedArchive` 与 `extract_archive`，禁止复制粘贴第二份安装编排或目录核对逻辑。
4. **独立格式标识**：在识别层（`text.rs`、`ArtifactFormat`）、选择/能力层（`SupportLevel`、`crates/protocol`）与跨端 UI 中按独立格式标识同步接入。

---

## 5. 跨端契约、UI、Remote 与脚本规范同步

### 5.1 契约生成产物
修改 `crates/protocol/src/lib.rs` 后执行 `cargo run -p patchhub-contract-gen -- generate` 同步以下生成物：
- `packages/contracts/generated/v5.schema.json`
- `packages/contracts/generated/protocol.ts`
- `packages/contracts/generated/protocol.py`
- `packages/contracts/fixtures/v5/cases.json`

### 5.2 Windows Flutter 端
- `apps/windows-flutter/lib/host/protocol_models.dart`：扩展 `validateCapabilities`，校验 `installer['formats']['7z'] == 'supported'`、`strategies` 包含 `'publisher_7z'` 以及 `links['7z']`。
- `apps/windows-flutter/lib/presentation/library_presentation.dart`：`formatLabel` 增加 `'publisher_7z' => '7Z'`。
- `apps/windows-flutter/lib/pages/patch_management_page.dart`：手动输入直链提示文案与 `hintText` 从「ZIP 或 EXE」更新为「ZIP、7Z 或 EXE」。

### 5.3 Decky 端与共享 UI 包
- `apps/decky/backend/protocol_validation.py`：同步校验 `formats["7z"] == "supported"`、`strategies` 包含 `"publisher_7z"` 及 `links["7z"]`。
- `apps/decky/backend/state_host.py`：远端上传清理后缀白名单从 `("partial", "exe", "zip")` 扩展为 `("partial", "exe", "zip", "7z")`。
- `apps/decky/src/game_manager.tsx`：核对 `7z-selection-` 候选的信息展示与安装预览可用性（非 `exe-selection-` 均支持预览）。
- `packages/ui/src/index.ts`：新增 `publisher_7z: "7Z · 默认解压至游戏根目录"` 标签，并补充 `invalid_7z`、`sevenz_encrypted_unsupported`、`sevenz_link_or_special_file`、`sevenz_member_size_mismatch`、`download_not_7z` 等错误码的简体中文映射。

### 5.4 Remote 网页本地上传
- `crates/cli/src/remote.rs`：`api_upload` 接受 `X-Patch-Format: 7z` 映射为 `LocalArchiveFormat::SevenZip`；`clean_orphan_uploads` 清理后缀包含 `"7z"`。
- `apps/remote-web/src/remote-api.ts`、`apps/remote-web/src/install/PatchPanel.vue`、`apps/remote-web/src/install/useInstallation.ts`：文件选择器 `accept` 扩展 `.7z`，格式类型扩展 `'exe' | 'zip' | '7z'`。

### 5.5 Lua 订阅源规范与用户文档
- `docs/custom-subscription-sources.md`：
  - `SourceDetail.mirrors` 说明扩展：宿主依据 URL 自动判定压缩包（`zip`、`7z`）、可执行程序（`exe`）或网页（`web`）。
  - `reported_format` 合法值说明扩展为 `"unknown"`、`"zip"`、`"7z"`、`"exe"`、`"web"`。
- `docs/client-guide.md` 与 `apps/decky/README.md`：将支持的自动解压归档格式说明从「ZIP 或 EXE」更新为「ZIP、7Z 或 EXE」。
- `crates/core/resources/ai-source-prompt.md`：已引导 AI 拉取 `docs/custom-subscription-sources.md` 权威规范且未硬编码格式枚举，无需改动。

---

## 6. 分阶段实施计划与验收标准

### 6.1 分阶段实施计划
- **阶段 1（Core 识别与解压安装）**：引入 `sevenz-rust2` 依赖；拆分 `archive_recipe.rs` 共享压缩包规划与流式写盘层、重构 `zip_recipe.rs` 并合并 `orchestrator.rs::extract_archive`；完成 `text.rs`、`model.rs`、`candidates.rs`、`script.rs`、`catalog.rs`、`acquire.rs`、`sevenz_recipe.rs`、`resolve.rs`、`service.rs`、`projection.rs` 实现与单测。
- **阶段 2（协议、契约、CLI 与 Remote）**：更新 `crates/protocol`、`crates/cli/src/runtime.rs`、`crates/cli/src/remote.rs` 与 `patchhub-contract-gen` 生成物，补充 CLI 协议与上传单测。
- **阶段 3（跨端 UI 与文档同步）**：更新 Windows Flutter、Decky（Python/TS）、`packages/ui`、`apps/remote-web` 及 `docs/` 文档。
- **阶段 4（全链路验收）**：按下方验收标准执行双平台定向自动化与 `.7z` 夹具测试。

### 6.2 验收标准
1. **Rust 工作区代码质量与契约校验**：
   - `cargo fmt --all -- --check` 通过。
   - `cargo clippy --workspace --all-targets -- -D warnings` 通过。
   - `cargo run -p patchhub-contract-gen -- check` 无漂移。
2. **Core / Protocol / CLI 自动化与 `.7z` 夹具测试**：
   - `cargo test` 通过，重点覆盖：
     - `.7z` URL 格式识别、候选生成、旧 `"web"` 缓存惰性重判、`7z-selection-` 校验。
     - `acquire` 对 `7z` 魔数的校验、缓存复用与错误拒绝。
     - `archive_recipe` 公共层单测及现有 ZIP 解压/包装目录剥离/路径边界回归测试（确保抽取公共层后 ZIP 行为零回归）。
     - `sevenz_recipe` 夹具测试：固实（Solid）多文件 `.7z` 顺序解压、多层包装目录剥离、路径穿越（`../`、绝对路径、Windows ADS `:`）拦截、符号链接/anti-item 拒绝、加密包拒绝、损坏/截断包报错、提取中途取消响应。
     - `orchestrator` 与 `service` 端到端安装、覆盖安装及 `remote` 上传 `.7z` 用例。
   - 可选：针对真实 `.7z` 样本（如 HIKARI PULSE `.7z` 链接）执行 `live_download` / 解压探针验证。
3. **Windows Flutter 端**：
   - `flutter analyze` 与 `flutter test`（含 `protocol_models`、`library_presentation`、`patch_management_page` 用例）通过。
4. **Decky 与 Remote 端（WSL 闭环）**：
   - `pytest apps/decky/backend` 通过（含 `protocol_validation`、`state_host` 用例）。
   - `apps/decky`：`npm run typecheck && npm test` 通过。
   - `apps/remote-web`：前端类型检查/构建通过，`scripts/test_package_artifacts.py` 打包产物校验通过。
   - Steam Deck 真机在未授权实机验证前，按仓库规范标注“WSL 已验证，待实机终验”。
