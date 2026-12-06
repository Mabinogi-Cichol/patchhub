# 可导入脚本来源适配器施工记录

[设计文档](design.md) · [施工计划](implementation-plan.md) · [当前问题与修复方案](fix-plan.md)

## 当前状态

**施工中。P0–P7 的既有范围保持原记录；2026-11-16 的内置 Lua 单文件、双端具名字段表单、Steam 本体/DLC 匹配、YOZAKURA 文章地址与 Lua 驱动浏览器传输重构已实现，并在 Windows/Linux 双平台与 Deck 实机完成自动化、真实网站、部署与界面验证（166 条完整索引、26 个正式文件哈希一致、新表单界面截图）。实体手柄/软键盘与剪贴板粘贴、空内置发行形态的界面粘贴导入、Windows 原生界面导入、真实游戏补丁安装仍等待实际验收，不代表重构全部验收完成。同日新增的“关联 DLC 匹配归类（`variant = dlc`、`requires_dlc` 绑定）与本地 `appmanifest` 已安装 DLC 状态检测及前端适用条件展示”已完成代码实现与双端定向自动化验证，实机与真实 Steam 库展示待验收。**

- 调研基线：`main@cb06188`，2026-10-30。
- 文档开发分支：`feature/script-source-adapters`。
- 用户此前要求开始施工，并逐阶段要求提交和继续施工。P0 代码/文档为 `138c0c6` / `57dd65c`，P1 为 `901e592` / `5abf92a`，P2 为 `4c97d0e` / `ca581e9`，P3 为 `03cb2ae` / `45a2a85`；P4 代码/文档为 `20f921d` / `7550815`。随后用户要求“提交并开始 P6”：P5 文档/代码已提交为 `2009704` / `66ac372`，P6 代码已提交为 `c39fd62`，本文件随独立文档提交保存本阶段证据。截至 P6 提交时未推送、合并或操作设备；随后 P7 的授权部署见后文，未安装真实游戏补丁。
- 已有来源名称编辑/示例功能属于此前工作，不是脚本适配器功能的实现或验收证据。

## 阶段状态

| 阶段 | 工作 | 实现 | 自动化 | 实机/真实网络 |
| --- | --- | --- | --- | --- |
| P0 | 运行时原型与 API 合同 | 原型及合同已完成 | Windows / WSL Linux 各 18 项通过 | 3 个真实页面已录制；非全站/Deck 实机验收 |
| P1 | 导入、读取与原子设置 | 核心已完成 | Windows 10 / Linux 9 专项通过，完整回归通过 | 本地隔离状态验证；无 UI/设备验收 |
| P2 | 运行时、宿主能力与取消 | 核心执行器已完成 | Windows/Linux 运行时专项各 8 项，完整回归及 lint 通过 | 录制夹具及本地 TCP 验证；无新增网站/设备验收 |
| P3 | 发行商索引/详情与缓存、安装一致性 | 已实现 | 两平台 9 项链路专项与完整范围回归通过，Windows workspace lint 通过 | 本地 HTML/JSON 夹具与真实核心调用；无新网站/设备/实际安装验收 |
| P4 | 脚本补查与多源聚合 | 已完成 | 两平台 11 项专项、完整范围回归及最终边界专项通过；Windows workspace lint/契约通过 | 离线 HTTP 夹具与真实核心读取/投影，无新增真实网站或设备验收 |
| P5 | 协议与两端导入/编辑 | 已完成 | 两平台协议/CLI、跨语言、双端表单和真实核心往返通过 | Windows 桌面安装版、Decky 游戏模式输入/软键盘待 P7；无新增真实站点验收 |
| P6 | 全部内置来源/通用表格脚本迁移及旧 Rust 路径退役 | 已完成 | Windows 668 / Linux 679 passed，各 9 ignored；双端往返、lint/构建/契约通过 | 四源只读元数据抽样通过；非全量目录、下载或设备验收 |
| P7 | 全面验收、发行包与约定范围实机验证 | 施工中 | 双端 Release/ZIP、原有 NSIS 核验与隔离 ZIP/EXE 安装通过；本次未重新构建 NSIS | Kagura 完整目录与自定义样例通过；Deck 部署/RPC/界面及 Windows 原生后台更新通过，双端受控到期入口通过；其余原生输入/实体手柄待验收 |

## 2026-10-30：调研与计划

- 检查工作区为干净的 `main`，从当前基线建立设计分支。
- 核对适配器注册、来源白名单、索引更新、Kagura 专用详情解析、只读快照、缓存候选读取与 ZIP/EXE/手动候选重新解析路径。
- 确认当前补查结果为聚合记录，计划复用该形状扩展来源集合和查询键，不预先新建每源查询数据库。
- 编写独立设计与施工计划，分为 P0–P6；更新功能索引。运行时拟选 Lua 5.4/`mlua`，实际版本和平台可行性留待 P0 原型验证。
- 查阅 Lua 与 `mlua` 官方资料，确认宿主可控制库集合、注册 scoped 回调和 hook；该查阅不能代替本项目构建、取消或权限测试。

## 2026-10-30：按用户要求明确全部迁移目标

- 用户明确最终目标是全部内置来源迁移，修正初稿“不以全部迁移作为交付前提”的范围设定。
- 将四个内置来源与通用表格脚本化列为交付条件，增设 P6 逐源迁移和旧 Rust 网站路径退役，原最终验收顺延为 P7；设计、施工计划与索引同步更新。
- Rust 网站实现只允许在分阶段接入期间临时共存；最终删除对应模块/分派及脚本失败回退路径。HTTP、DOM、URL、缓存、身份、下载和安装等通用核心能力继续保留。
- 明确内置脚本随包提供、与自定义脚本共用运行时；保留来源 ID 与用户设置，内置已迁移脚本可显式保存为用户覆盖。迁移时解析身份的变化按真实缓存/选择边界处理。
- 本次仍仅修改计划文档；全部来源迁移、代码退役与 P0–P7 功能验证均待实施。

## 方案过度设计审阅

结论：**本轮方案可进入 P0 验证；没有把未实现能力写成已支持。** 对象为本目录设计与施工计划，依据为上述代码基线和实际调用路径，属于静态方案审阅。

- 按用户确认的目标将全部内置来源统一到脚本执行器，允许分批迁移但不长期保留双实现；迁移本身属于需求范围。无脚本商店、远端自动更新、通用插件框架或多语言运行时。
- 必要边界有实际依据：导入可执行代码需要限制主机能力；Lua 纯计算循环需要接入用户取消；脚本变化必须改变缓存和安装选择身份。方案未据此增加正常任务的任意页数、文件大小、内存或总时长上限。
- 同文件提交规则/代码、内容摘要及只读加载要求对应真实跨进程与快照一致性；明确 P1 需证明完整设置事务，不能仅沿用表面相似的多个独立写调用。
- 覆盖了内置分派之外的 Kagura 详情路径、缓存直接读取和安装重新解析；没有将“索引更新能调用 Lua”当作完整支持。
- 多补查源先复用现有聚合回执，要求明确混合成功/失败语义与完整无结果条件；不因为新增脚本就增加每源数据库或恢复状态机。
- 尚待原型核实的关键依据：库版本/构建、回调生命周期、非表格真实样例覆盖、长 C 调用取消边界及源码替换失效所需最少字段。均已设为 P0/P3 出口，未通过增加防御代码来假定解决。

## 本轮文档验证

- 18 个本地文档链接及功能索引的设计/施工记录/施工计划三个入口已检查，均指向存在的文件。
- `git diff --check` 通过；改动范围仅为本功能三份文档与功能索引。
- 功能自动化、真实网站、双端构建、部署、安装和实机验收：**均未执行**；不是文档阶段的通过项。

## 2026-10-30：开始施工，完成 P0 原型与接入合同

- 沿用 `feature/script-source-adapters` 与未提交设计材料，基线仍为 `cb06188`；保留用户已有文档内容。
- core 新增开发依赖 `mlua = 0.12.2`（`lua54/vendored/serialize`）和已有 DOM 树使用的 `ego-tree 0.11`，更新锁文件；实际编译 Lua 5.4.9。`cargo tree -p patchhub-core --edges normal -i mlua` 无生产依赖路径。
- 新增原型测试、测试宿主和 [Kagura EN Lua 样例/夹具](../../../crates/core/tests/fixtures/script-sources/README.md)。P0 当时宿主仅编入测试目标，不注册到产品；P2 后代码迁为 [核心执行器](../../../crates/core/src/sources/adapters/script.rs) 和 [单元测试](../../../crates/core/src/sources/adapters/script/tests.rs)，下述 P0 命令记录为当时执行证据。
- 验证 scoped HTTP 借用及回调失效、DOM 节点所有权、独立 VM、显式标准库、纯文本语法检查不执行顶层、GET/表单/Cookie/重定向/域名、类型错误与 JSON/UTF-8/数值转换。网络策略沿用现有 `RequestContext`，未新增脚本重试框架。
- 实验确认 hook yield 在 `string.gsub` 的 C 回调嵌套受保护循环中不能取消，手动中断该实验。最终采用 hook 报错 + 私有原始 `pcall/xpcall` 包装前后取消检查；覆盖 C 回调、错误处理器、模块顶层、普通循环及捕获取消后伪成功，普通保护调用语义保持。
- `mlua` 默认转换存在混合键丢失及空对象变数组的真实问题；在边界一次检查连续数组/对象/循环与非有限数，再使用类型转换，显式空数组保留 metatable。JSON 超出 Lua 有符号整数范围明确报错，不静默转浮点。
- 只读录制 Kagura EN `/patch/`、产品分类和一个补丁详情，均 HTTP 200；保存提取夹具、URL、日期与 SHA-256。列表/详情与原 Rust 解析器在相同录制输入上相等；真实详情没有 Steam ID，合成 Steam 链接测试单独标记。多根分页的终止页也是合成输入，未将其当成全站抓取通过。
- 新增 [P0 合同](p0-contract.md) 与 [全部来源迁移矩阵](migration-matrix.md)，明确导入/读取 DTO、宿主与入口、值/错误边界、JSONL v5 + Lua API v1、最少索引解析身份字段及后续实现责任。
- 沿真实代码核对：现有设置修改先改内存再单独 bump/save，P1 必须新建完整的锁内设置提交；P3 索引修订目前只比较条目/完整性/队列，必须补解析身份并覆盖缓存直接读取及安装；这些仍是未实现项，不能引用原型测试宣称通过。

### 已执行验证

| 验证 | 命令 / 证据 | 结果 |
| --- | --- | --- |
| Windows 原型 | `./scripts/cargo.ps1 test --locked -p patchhub-core --test script_runtime_prototype '--' '--include-ignored' '--nocapture'` | **18 passed**，包含单独标为测量用途的 C 标准库用例 |
| Linux 原型 | WSL Ubuntu，设置仓库 `.tools/linux-cargo` / `.tools/linux-rustup` / `target/linux`，运行相同 `cargo test --locked ... -- --include-ignored --nocapture` | **18 passed**，非 Steam Deck 实机 |
| 静态分析 | `./scripts/cargo.ps1 clippy --locked -p patchhub-core --test script_runtime_prototype '--' '-D' 'warnings'` | 通过；现有 Windows 增量缓存硬链接失败后复制提示仍存在，不是新增代码 lint |
| 原注册入口回归 | `./scripts/cargo.ps1 test -p patchhub-core --lib sources::adapters::tests::unknown_adapter_is_rejected` | 1 passed |
| 依赖与产物 | Windows `dumpbin /DEPENDENTS`、Linux `ldd` | 无外部 Lua DLL / `.so`；Lua 静态库 debug 大小分别 1,610,388 / 1,798,916 字节 |
| 类型转换 | 两平台同一原型目标 | 中文/emoji、空对象/数组/null、`u32::MAX/i64::MAX` 及错误输入通过 |

规范夹具尾随空白后两平台再次完整通过。最终示例调用 Lua 分配约 44,745 字节；64 MiB `string.rep` 测量 Windows 184.5876 ms、WSL 482.747817 ms，保留 Lua 分配 67,127,664 字节。取消只能在 C 调用返回后被宿主拒绝发布，**不是内存隔离或取消延迟保证**。测试 EXE / ELF 含测试框架和其他 core 代码（约 10.2 MB / 106.7 MB debug），不能作为正式安装包的体积增量；正式 release/SBOM/许可证随包检查仍归 P7。`mlua`、`mlua-sys`、`lua-src` 与 Lua 均为 MIT，已核对锁定源码的许可元数据/文本。

本轮最终格式/文档检查：`cargo fmt --all -- --check`、`git diff --check` 与新增文件尾随空白检查通过；本功能所有新增/修改 Markdown 共 201 个本地链接均存在。夹具记录同时保留完整响应文件字节摘要、解码并统一 LF 的摘要及规范后的夹具摘要，未将它们混作原始 HTTP 字节。

### P0 实现过度设计审阅

结论：**未发现需增加或删除的无依据防御策略，可进入 P1。** 对象为本轮开发依赖、原型宿主和 Lua 样例；追踪代码加载 → 保护调用 → scoped 网络/DOM → 输出转换 → 取消检查。

- `pcall/xpcall` 包装来自已复现的取消失效，不引入 watchdog、重试、指令配额或进程框架。
- DOM 句柄所有权解决真实生命周期，复用 scraper；未增加独立 HTML 引擎、运行时池或站点专用 Rust 回调。
- 表结构与数值校验针对实际有损转换，位于 Lua/Rust 边界；无脚本字节数、条目数、页数、任务总时长或额外内存限额。
- 样例仍是 P0 证据，不承担生产完整性判定、部分结果发布、缓存失效或四源迁移验收；P1–P7 继续按原计划推进。

## 2026-10-30：提交 P0，完成 P1 核心导入与设置事务

- 按用户要求先提交已有工作，拆分为 `138c0c6 test(sources): 验证 Lua 脚本运行时与取消边界` 和 `57dd65c docs(sources): 记录脚本适配器方案与 P0 验证`。沿用已有验证，未在提交前重复执行 P0 测试；提交后工作区干净，再开始 P1。
- 核心 `Sources` / `SourceRegistry` 新增 `import_script_source` 与 `get_script_source`，保存原始 UTF-8 源码与核心生成的 API v1 / SHA-256 描述。语法检查只编译文本，不执行模块顶层；错误 API/UTF-8/语法明确失败；缺失入口按设计留到 P2 执行时报告。`mlua` 移为正常核心依赖，P0 语法检查复用产品实现，DOM/执行原型仍只在测试目标中。
- 首次导入拒绝同 ID；`replace=true` 只更新已有脚本来源，不能覆盖 Rust 内置来源。替换保留用户名称覆盖、有效启用、逐游戏订阅与间隔；角色改变后继续执行现有发行商/补查调度约束。原 `add_source` 白名单继续拒绝 Lua，不能绕过导入。
- 增加 `SourceRule.script`（无脚本时省略）及设置 `script_sources`（缺省空、为空时不输出）。未迁移来源的原指纹保持，脚本变化改变规则指纹，名称覆盖不改变它。普通列表只含描述，源码仅通过显式读取返回。
- 设置文件单独升级为 schema 3，命名空间 marker 与索引/详情/匹配格式保持旧版本。旧设置读写打开时一次升级并保留 revision、名称、启用、订阅等内容；只读接受 v1–v3，不改文件。已验证升级不会重跑命名空间 v1→v2 迁移、不会碰原缓存文件，第二次打开不重写设置。旧二进制不能读取 v3 设置，不承诺降级兼容。
- 完整设置事务在现有进程锁/文件锁内读取最新落盘状态，修改副本，一次原子保存后再更换内存；初始化/升级也持文件锁。启用、名称、订阅、普通来源添加和间隔改为同一事务，移除旧 `apply_overrides → bump_revision` 分步链。否则旧 writer 会覆盖新导入的脚本/名称/订阅，此调整是脚本一致性所需的共同写入路径修正。
- 读取与 `SourceSnapshot` 从同一捕获设置中取得规则/源码。显式读取检查 API 与摘要；损坏/缺失源码报告该来源错误，不回退旧代码，也不阻断其他来源元数据列表。只读加载、列表、读取不创建 Lua VM、不执行代码、不联网。
- 审阅导入校验时直接删除共用规则中的页面数 5、域名数 8 上限及专属拒绝断言，保留实际必需的非空、域名、URL 和角色校验；没有为 Lua 另造豁免分支或扩大阈值。合法的大源码、多入口和多域名导入已有测试。
- 因 `SourceRule` 同时是 wire DTO，同步生成 TS/Python/JSON Schema 与 Flutter bundled schema，保持现有客户端契约一致；没有提前添加 P5 的导入/读取 RPC、能力方法或编辑器。

### P1 已执行验证

| 范围 | 命令 / 证据 | 结果 |
| --- | --- | --- |
| Windows 核心/协议/CLI | `cargo test --locked -p patchhub-core -p patchhub-protocol -p patchhub-cli`（仓库工具链） | 常规测试 **637 passed / 8 ignored**；首次 doc 阶段并行构建检查造成 rlib 缺失，随后串行重建 `cargo test --locked -p patchhub-core -p patchhub-protocol --doc` 通过，0 个文档用例 |
| Linux 核心/协议/CLI | WSL 仓库工具链同一 `cargo test --locked ...` | 全部常规及文档目标通过；原本 ignored 的网络/原型资源测量未执行 |
| P1 最终专项 | `cargo test --locked -p patchhub-core --test script_source_import` | Windows **10 passed**；Linux **9 passed**。Windows 额外用共享文件句柄阻止 rename，验证真实保存失败、旧字节/内存保留及释放后重试成功 |
| 共用事务故障注入 | core 单元测试 `failed_full_settings_write_does_not_publish_partial_memory_or_disk` | 两平台完整回归中通过：注入 writer 确认完整规则/摘要/源码/revision 已组成一个文档，返回失败后磁盘与内存均为旧值 |
| 精简校验后的复验 | `cargo test --locked -p patchhub-core --lib sources::validate::tests` | 两平台各 **12 passed** |
| 静态分析与契约 | `cargo clippy --locked --workspace --all-targets -- -D warnings`、`cargo run --locked -p patchhub-contract-gen -- check` | 通过；Windows 原有增量缓存硬链接提示不属于代码 lint |
| Flutter 契约 | `flutter test --no-pub test/wire_contract_test.dart` | **117 passed**，包含 schema 资源一致性及旧夹具 |
| Decky / 公共契约 | Python `test_v5_bridge.py`、`npm run test:contracts`、`npm run typecheck` | Python **13 passed**；共享 TypeScript/Flutter 展示夹具与类型检查通过 |

专项覆盖：编译不执行顶层、重启读取、显式替换、重复/不存在 ID、API/UTF-8/语法错误、普通 add_source 拒绝、摘要损坏/源码缺失、用户设置保留、同 ID 两 writer 仅一个成功、陈旧 writer 不覆盖其他设置、源码与规则快照一致、只读文件字节不变、大源码/多入口、旧格式一次升级与失败不发布。Windows 文件锁/原子替换测试、Flutter 工具缓存和 Decky 桥接在受限沙箱内遇权限阻碍，按现有工具权限机制在正常权限下验证通过；没有修改产品阈值来规避测试环境。

最终 `cargo fmt --all -- --check`、`git diff --check` 和新增文件尾随空白检查通过；本轮修改 Markdown 的 180 个本地链接均指向存在的文件。

### P1 实现过度设计审阅

结论：**未发现未关闭的过度设计问题，P1 出口已满足。** 基线为 `57dd65c` 后本轮 diff；覆盖导入编译、重复/替换校验、锁内设置读改写、失败返回、快照读取及元数据序列化。

- 完整设置事务直接替换旧分步写入，不叠加日志、租约、重试或恢复服务；private writer 参数仅为故障注入复用同一事务，不形成产品配置/多后端层。
- 设置 schema 与缓存命名空间分离，避免无关缓存迁移；不清空用户设置或索引，不为每种对象新增一套代际。
- 摘要只在明确脚本读取处核对，列表不编译/执行；不重复运行语法校验来“验证”只读状态。
- 页面/域名数量上限直接删除；未新增源码容量、任务时长限制或 Lua/Rust 失败回退。

P1 此时改动尚未提交，后续按用户要求提交，见下节。真实来源解析、脚本替换后的缓存/安装消费者失效、补查、多端编辑和全部内置来源迁移仍分别属于 P2–P7，不能以本阶段通过代替。

## 2026-10-30：提交 P1，完成 P2 核心运行时

- 按用户要求先提交已验证的 P1，代码为 `901e592 feat(sources): 支持脚本来源导入与完整设置事务`，文档为 `5abf92a docs(sources): 记录脚本来源 P1 实现与验证`；沿用已有验证，提交后工作区干净再开始 P2。
- 将 P0 宿主移入 [adapters/script.rs](../../../crates/core/src/sources/adapters/script.rs)，原型用例迁入该模块单元测试，删除旧测试目标/宿主文件。`ego-tree` 移为正常依赖，Lua/DOM/值转换和 scoped HTTP 只有一套实现。
- 新增 `collect_index`、`resolve_page`、`discover` 类型化入口。每次调用创建独立 VM，验证规则/源码摘要，加载文本模块并执行入口；仍显式选择标准库、使用拥有文档的 DOM 句柄。采集返回现有 `IndexOutcome`；详情返回 `PageFact`；补查只返回页面与身份事实，候选生成/多源聚合仍待 P4。
- 边界校验条目类型、标题、Steam ID、页面/下载域名、完整与 pending 的关系；304 复用需要已有完整索引。详情/补查拒绝伪造候选权限字段，镜像格式由核心重算。脚本修改传入 hosts 不能扩大捕获规则的实际网络权限。诊断/进度的来源 ID 和入口由宿主绑定。
- 返回结构化语法、运行、合同、摘要和 API 错误，保留来源、入口、可取得的 Lua 位置及完整原因；领域错误经 `io::Error` 和 CLI 映射仍保留详情。取消统一为 `task_cancelled`，顶层、入口、受保护循环和捕获取消后返回均不能发布成功。
- 实际检查确认旧阻塞 `send`/正文读取在等待网络时不能及时观察取消。将安装下载已有的异步取消等待抽为 `operation::cancellable`，来源 HTTP 以现有同步 `Fetcher` 接口驱动 async reqwest，等待响应头和逐块正文均复用该机制；网络策略和既有请求超时保持。删除被替代的同步正文读取及其专属测试，增加真实本地 TCP 等待/大正文用例；无任务总时长限制或正文大小上限。
- 普通元数据列表、只读快照仍不创建 VM、不执行代码。尚未修改 `builtin_adapter` 的生产分派、索引解析身份或安装消费者，避免在缓存绑定未完成时启用脚本来源。

### P2 已执行验证

| 范围 | 命令 / 证据 | 结果 |
| --- | --- | --- |
| Windows 核心/协议/CLI 完整回归 | `./scripts/cargo.ps1 test --locked -p patchhub-core -p patchhub-protocol -p patchhub-cli` | **644 passed / 8 ignored**，所有常规及文档目标通过；最终新增取消用例后按下列专项复验 |
| Linux 同范围完整回归 | WSL Ubuntu，仓库 Linux 工具链/`target/linux`，相同 `cargo test --locked ...` | **655 passed / 8 ignored**，所有常规及文档目标通过；非 Steam Deck 实机 |
| 最终运行时专项 | `cargo test --locked -p patchhub-core --test script_source_runtime` | 两平台各 **8 passed**：导入非表格样例列表/详情、部分结果/诊断、错误详情、域名/权限、补查事实、条件 GET/POST/GBK/304、捕获取消、顶层/受保护入口循环取消 |
| 原型语料迁移回归 | core 单元测试 `sources::adapters::script::tests` | 两平台各 **17 passed / 1 ignored**；资源测量仍单独 ignored，P0 测量证据保留，不重复运行 |
| 网络上下文 | core 单元测试 `sources::http::tests` | 两平台各 **28 passed**；最终 TCP 夹具 lint 修正后额外复验 `real_transport` 两项均通过，含等待响应头/正文取消及 9 MiB 正文完整读取 |
| CLI 错误传播 | `cargo test --locked -p patchhub-cli script_error_tests` | 两平台各 **1 passed**，保留长中文 Lua 详情及错误码 |
| 静态分析 / 契约 | `cargo clippy --locked --workspace --all-targets -- -D warnings`、`cargo run --locked -p patchhub-contract-gen -- check` | 通过，无生成契约漂移；现有 Windows 增量缓存硬链接失败改复制的提示不属于代码 lint |

完整回归已覆盖 P1 导入、设置事务和原来源行为；最后的小范围错误映射/测试夹具变更仅补相关专项。8 个 ignored 为已有网络/手工或资源测量用例，未记作通过。本轮未新增真实站点请求，也未执行双端 UI、正式发行包、设备部署/安装验证。

最终 `cargo fmt --all -- --check`、`git diff --check` 通过；本功能 Markdown、夹具说明及功能索引共 203 个本地链接均存在，已更新迁移后的源码/测试链接。旧原型测试命令保留为 P0 历史证据，不作为当前命令。

### P2 实现过度设计审阅

结论：**未发现未关闭的过度设计问题，P2 出口已满足，P3 尚未实施。** 基线为 `5abf92a` 后本轮 diff；沿类型化入口 → 摘要验证 → 私有文本执行 → scoped 网络/DOM → 事实校验 → 领域错误与取消传播检查。

- 迁移原型而非复制执行器；一次调用一个 VM，无运行时池、额外线程服务或脚本失败回退。
- 表结构、域名及字段校验位于可执行代码返回事实的真实边界，进度/诊断身份由宿主生成；不把结构通过等同于事实可信。
- 取消 hook 和受保护调用包装复用 P0 复现依据。网络等待机制抽自现有安装下载以修复实际阻塞路径，25 ms 是观察取消的唤醒间隔，不是任务期限；未加 watchdog、重试、内存/源码/条目/正文硬上限。
- 纯 C 长调用仍只能返回后检查取消，没有内存隔离或取消延迟保证；已在合同和历史测量中说明。
- P3 需要统一外层借用取消接口与运行时 `Arc` 所有权，并覆盖更新、匹配、缓存直接读取、只读投影及 ZIP/EXE/人工安装解析；当前执行器测试不能代替这些链路的验收。

P2 此时改动尚未提交，后续按用户要求提交，见下节。生产调度分派、源码替换后的缓存/安装身份、补查聚合、双端编辑、全部来源迁移及发行/实机分别留待 P3–P7。

## 2026-10-30：提交 P2，实施 P3 发行商生产链路

- 先沿用 P2 已有验证，拆分提交 `4c97d0e feat(sources): 接入核心 Lua 执行器与可取消宿主` 与 `ca581e9 docs(sources): 记录 P2 运行时实现与双平台验证`，确认工作区干净后开始 P3。
- 在 [adapters/mod.rs](../../../crates/core/src/sources/adapters/mod.rs) 增加捕获有效源码的 `SourceAdapter`，接入真实 `update_source` 和发行商详情解析。Lua 来源不进入 Rust Kagura 解析，也不在脚本失败后回退；尚未迁移的来源继续原 Rust 实现，全部内置迁移/退役归 P6。
- `match_page_entries` 与分类遍历统一调用详情入口，覆盖直接命中、分类内联正文、链接和下一页。索引更新仅采集列表；匹配仅读共享索引和命中的详情，不重新抓全站列表。同页面详情以既有修订跨游戏共享，失败保留此前正式详情并返回诊断，取消不能保存当前游戏的假成功。
- `SourceIndex.parser_fingerprint` 保存脚本解析身份，旧 Rust 来源缺省/省略。旧源码索引和私有进度不供新代码复用，保留原文件；发布新脚本时基于旧正式索引递增修订，即使条目字面相同，也使旧详情/匹配按 `index_revision` 失效。不完整/异常仍不覆盖正式索引。
- 在 [index.rs](../../../crates/core/src/sources/index.rs) 集中解析相容性和候选绑定。`SourceCandidate` 增加同一个可选解析指纹，核心绑定候选 ID 和候选指纹；ZIP/EXE 选择 ID 纳入该指纹，人工选择与手动 URL 继续核对当前真实候选。补充此字段的实际原因是：只改索引修订时，相同事实仍会产生相同旧选择 ID。未迁移来源无新增字段，其候选/选择 ID 与既有夹具保持。
- [registry.rs](../../../crates/core/src/sources/registry.rs) 的懒读与冻结快照均检查脚本索引相容性；匹配复用、来源/游戏列表、`matches`、`cached_candidates`、`cached_discovery`、直接条目投影及公开匹配摘要排除旧解析结果，重算投影状态。旧缓存不能在替换后或只更新未匹配时继续授权。匹配摘要读取设置失败明确返回失败诊断，不将无法核对的脚本候选当作当前结果。
- ZIP、EXE、人工候选与显式 URL 的安装重新解析都读取同一有效视图，保持原域名/格式/身份/订阅检查；读取和核心预览不执行 Lua、不联网、不写设置。用顶层无限循环的脚本替换后验证这些路径仍可返回。此阶段验证到预览和来源解析，没有执行实际文件安装。
- CLI、更新、匹配/重匹配及直接调用统一传递同一 `Arc<AtomicBool>` 并建立操作作用域，hook 和网络观察同一取消信号；无 `unsafe` 或与任务脱节的新标志。任务开始/复用和提交时核对跨进程规则替换：旧实例不能复用旧成功，途中替换不发布旧索引，旧匹配文件保留但不作为新定义的成功返回。
- 同步候选字段的 TS/Python/schema 和 Flutter bundled schema。设置仍为 schema 3，命名空间 2，索引/详情/匹配均为 1；新增字段可缺省，仅脚本结果写入，无新全库迁移或清空。导入/读取 RPC、编辑器和能力方法扩展仍归 P5；多源补查仍归 P4。

### P3 已执行验证

| 范围 | 命令 / 证据 | 结果 |
| --- | --- | --- |
| Windows 核心/协议/CLI | 先运行 `cargo test --locked -p patchhub-core -p patchhub-protocol -p patchhub-cli`，取消夹具修正后按目标复验并续跑未到达目标 | 29 个常规/文档目标合并去重为 **655 passed / 8 ignored**，最终全部通过 |
| Linux 核心/协议/CLI | WSL Ubuntu 仓库工具链，相同全范围及目标续跑 | 29 个常规/文档目标合并去重为 **666 passed / 8 ignored**，最终全部通过；非 Steam Deck 实机 |
| 最终生产链路专项 | `cargo test --locked -p patchhub-core --test script_source_pipeline` | 两平台各 **9 passed**。覆盖非表格导入→更新→匹配→核心预览/重新解析、共享详情、源码替换各时点/同条目、分类分页、取消、失败保留、途中替换和设置错误 |
| 显式 URL 与直链条目 | core 单元测试 `installer::manual_selection::script_binding_tests` | 两平台各 **1 passed**；无需匹配任务的直链投影也绑定脚本身份，替换前/后旧候选 ID 均不能解析显式 URL |
| 取消与设置变化回归 | `source_acceptance`、`source_matching`、`source_update` | 两平台各 **11 / 24 / 18 passed**；失效/失败项已修复并复验 |
| 静态分析 / 契约 | `cargo clippy --locked --workspace --all-targets -- -D warnings`、`cargo run --locked -p patchhub-contract-gen -- check` | Windows 最终通过；原有增量缓存硬链接改复制提示仍存在，不属于代码 lint |
| 跨语言 / Flutter | `npm run test:contracts`、`npm run typecheck`、Python `test_v5_bridge`、Flutter `test/wire_contract_test.dart` | 共享夹具和类型检查通过；Python **13 passed**，Flutter **117 passed** |

回归中两处旧取消夹具此前只给适配器传裸标志，未让 HTTP 观察同一操作作用域；统一后取消可在响应解码前返回。已将“完成游戏保留”测试改在第一游戏提交后的回调取消，将“完成列表页保留”改为第一页解析后、第二请求期间取消，保留原业务断言；不放宽产品取消检查。最初 lint 的测试多余借用已修正，最终通过。生成契约曾遇 Windows 文件映射占用，释放后重跑生成/检查通过，无产品重试分支。

最终 `cargo fmt --all -- --check`、`git diff --check` 通过；本功能 Markdown、夹具说明与索引共 206 个本地链接均存在。

上述自动化使用离线夹具、隔离状态与真实核心调用。P0 真实页面录制继续作为已有证据，本轮没有新增真实网站抓取；实际安装、双端 UI 导入/编辑、正式发行包、部署与设备验收均未执行。8 项 ignored 仍为既有 live/手工或资源测量，不计通过。

### P3 实现过度设计审阅

结论：**未发现未关闭的过度设计问题，P3 出口与双平台自动化已完成。** 基线为 `ca581e9` 后本轮 diff，沿导入后的规则/源码捕获 → 更新/详情分派 → 发布修订 → 详情/匹配复用 → 懒读/冻结投影 → ZIP/EXE/人工选择/显式 URL 重新解析核对。

- 两种适配器分派直接表达迁移期间的 Rust/Lua 入口；无脚本失败兜底，也未复制详情遍历、HTTP 或候选算法。旧网站模块仅按 P6 计划暂存。
- 索引解析指纹解决同条目代码变化，候选上的同一指纹解决现有选择 ID 不含解析身份这一已验证缺口；继续沿用已有详情/匹配修订，无每源数据库或每种 DTO 独立代际。
- 跨进程替换检查位于真实持久化读取/发布边界，启用/订阅沿原绑定；去掉为同一次提交重复加载设置的辅助函数。旧文件保留不等于旧结果授权。
- 取消共享同一拥有生命周期的信号；没有增加超时、重试、TTL、配额、运行时池、看门狗或全库清理。C 长调用与资源隔离边界仍按 P0/P2 合同说明。

P3 代码已提交为 `03cb2ae`，文档另行提交；P3 出口已完成，下一阶段为 P4，不能据此宣称补查聚合、双端导入或全部内置来源脚本化已完成。

## 2026-10-30：继续完成 P4 脚本补查与多来源聚合

- 按用户要求核对 Git：P3 代码/文档为 `03cb2ae` / `45a2a85`，工作区干净，无遗漏改动，未创建空提交；继续实施 P4。
- [SourceAdapter](../../../crates/core/src/sources/adapters/mod.rs) 接入 `discover`。Lua 输出页面/内联事实后由公共算法生成候选，补全当前 AppID 的确认别名、重算镜像格式并绑定解析身份；其他游戏身份不能授权当前候选。HGamer 沿同一分派运行，仍待 P6 完整迁为脚本。
- [matching.rs](../../../crates/core/src/sources/matching.rs) 从单个补查源改为按优先级/ID 遍历全部启用且订阅的来源。每源看到当前已知候选事实；本次单源失败保留其他源候选和来源归属/完整错误详情，不吞异常为无结果。取消在各源之间及入口返回后检查，不保存本轮部分聚合为成功。任务开始及提交时也核对跨进程新增来源，不能用旧规则列表漏掉新增来源再复用或发布旧聚合。
- 聚合保留原 `FallbackMatchRecord`：可信候选为 `Matched`（保留失败诊断），全部完整且无候选才为 `NoMatch`，部分完成/仅线索为 `Incomplete`，全部失败且无候选为 `Failed`。游戏总状态继续沿原发行商覆盖规则推导，不把聚合失败强行改成整个游戏全部失败。保留发行商可信命中优先及索引覆盖完整后补查的既有调度条件；补查来源不能全站更新或配置索引定时。
- 查询键包含 AppID、名称/提示、排序后的全部有效规则/脚本摘要和解析版本。聚合记录增加默认缺失的 `sources_fingerprint`：只读路径没有原前端提示，需用该来源集合摘要核对当前结果。来源增删、启用/订阅、源码变化后，普通缓存、匹配摘要、冻结快照及候选解析均不展示旧聚合；名称显示覆盖不触发失效。旧无绑定结果保留文件、重新匹配，无全库清理或额外数据库。
- [registry.rs](../../../crates/core/src/sources/registry.rs) 只对实际返回可信候选的补查源标记命中，不再因聚合成功而把所有补查源标记为命中；部分线索在任务返回与缓存视图保持可见。显式重新匹配查询所有参与来源并把 `force` 交给脚本。
- 审阅确认旧补查包装在候选校验失败后仍保留原正候选，可能将无效候选当作部分命中。删除该保留路径，改为明确失败，由聚合层保存其他来源成功；新增来源 ID 不一致的边界用例证明不会返回正结果。
- 无新增 wire 字段、RPC 或客户端界面。存储 schema 保持，`sources_fingerprint` 仅在聚合缓存中可选保存；迁移形成的无绑定旧记录仍可读取，但不作为当前结果。旧验收中需要“有效当前结果”的夹具已补真实集合绑定，迁移/状态推导夹具仍保留缺省字段验证兼容读取。

### P4 已执行验证

| 范围 | 命令 / 证据 | 结果 |
| --- | --- | --- |
| Windows 核心/协议/CLI | `cargo test --locked -p patchhub-core -p patchhub-protocol -p patchhub-cli` | 30 个常规/文档目标，**666 passed / 8 ignored**，完整通过；最终包装校验修正后补下列相关专项 |
| Linux 核心/协议/CLI | WSL Ubuntu，仓库 Linux 工具链/独立 `target/linux`，同一全范围命令 | **677 passed / 8 ignored**，全部常规及文档目标通过，非 Steam Deck 实机 |
| 最终补查专项 | `cargo test --locked -p patchhub-core --test script_source_fallback` | 两平台各 **11 passed**：多脚本/仅 HGamer/混合、混合失败、完整空/部分/线索、重启复用、集合/订阅/代码失效、外游戏身份、取消、途中新增/替换、只读投影/旧选择、旧负缓存、输入顺序/名称提示/强制重查 |
| 最终包装校验与既有匹配 | core `sources::adapters::tests`、`source_matching` | 两平台各 **6 / 24 passed**；包装专项含最后新增的 1 项无效候选拒绝用例，不将 6 项重复计入完整回归总数 |
| 既有验收/只读与缓存 | `source_acceptance`、`source_snapshot`、core `sources::registry::tests` | Windows 首轮专项各 **11 / 5 / 8 passed**；两平台完整回归包含相同目标 |
| 静态分析与契约 | `cargo clippy --locked --workspace --all-targets -- -D warnings`、`cargo run --locked -p patchhub-contract-gen -- check` | Windows 最终通过，无生成契约漂移；原有增量硬链接改复制提示不属于代码 lint |

完整回归后对最后的无效候选错误传播及跨进程新增来源绑定补相关专项，两平台均通过；未重复全量测试。最终 `cargo fmt --all -- --check`、`git diff --check` 通过，功能 Markdown 与索引共 209 个本地链接均存在。8 项 ignored 为既有 live/手工/资源测量用例，不计通过。本轮未新增真实网络、双端界面、正式发行包、部署或实际安装/设备验证；客户端代码/生成 wire 契约未变化，沿用 P3 的跨语言验证，不重复执行 Flutter/Python/前端测试。

### P4 实现过度设计审阅

结论：**未发现未关闭的过度设计问题，P4 出口已完成。** 基线为 `45a2a85` 后本轮 diff；沿脚本事实 → 公共候选/身份算法 → 全来源循环与聚合状态 → 查询复用 → 普通/冻结读取 → 旧选择重新解析检查。

- 使用同一执行器和公共候选算法，不增加另一套站点引擎或脚本失败回退。校验失败明确返回，不保留无效候选假成功。
- 一个聚合结果、一份来源集合摘要；额外摘要针对只读路径缺少名称提示这一实际输入差异，不引入每源缓存数据库、代际/租约或恢复状态机。
- 单源失败只影响本次该源结果；已完成来源仍保留，取消则不发布本轮聚合。查询次序确定，集合摘要与输入次序无关。
- 无新增配额、总时长限制、重试框架、TTL、watchdog 或无关清理；已有覆盖调度和安装权限继续生效。

P4 代码已提交为 `20f921d`，文档按本轮用户要求独立提交。两端导入/编辑及全部内置来源迁移尚未完成，不能以核心补查通过代替 P5–P7。

## 2026-10-31：P5 协议、双端导入与编辑

- 按用户“开始 P5”从 `feature/script-source-adapters@7550815` 继续，开始时工作区干净；本轮未要求 Git 提交，不推送、不合并、不部署。
- [protocol](../../../crates/protocol/src/lib.rs) 新增 `import_script_source/get_script_source`，方法表由 22/10 扩展为 24/12。导入复用 `{rule, settings_revision}` 回执，读取返回作者规则、API、完整源码及 SHA-256；`replace` 默认 false。JSONL 仍为 v5，新增独立 `sources.script_api_version=1`，严格核对新旧能力组合。
- [CLI](../../../crates/cli/src/runtime.rs) 复用 P1 核心事务导入；读取使用只读冻结快照，不初始化、升级或写状态，不执行 Lua、不联网。没有接受脚本文件路径。同步 Rust、TS、Python、JSON Schema、固定语料和 Flutter bundled schema；有效大源码作为固定语料，不套用旧 Decky `add_source` 长度检查。
- 复核发现旧跨语言递归检查将任何 `code` 都视为短错误码，无法承载 Lua 文本。将错误码字符/长度约束归到相应 DTO 的 schema；源码 DTO 不设此限制。Rust 和 Flutter 的 schema 子集补上对应字段约束，错误回执也按 schema 检查；新增空码、大小写、过长码和含控制符的错误码的拒绝语料，保留未知合法错误码及完整详情。
- [Windows 编辑器](../../../apps/windows-flutter/lib/pages/script_source_editor.dart) 与 [Decky 编辑器](../../../apps/decky/src/script-source-editor.tsx) 使用三个有标签的文本输入：规则 JSON、API 版本、Lua 源码。新导入、卡片显式读取、原 ID 绑定的“保存并替换”、API/SHA 展示、语法错误完整显示均已接入；失败保留输入，查看和复制示例不覆盖草稿或自动创建记录。源码可视行数只是滚动区域，不是文本上限。
- 沿用现有名称、启用、订阅、间隔及更新/匹配入口。只在保存回执成功后清理 UI 的旧来源候选和动态补丁，再读取核心投影；签名目录结果保留，避免原“查询失败时保留结果”恢复已失效脚本选择。刷新来源/投影与保存分开，保存后刷新失败显示“已保存，但刷新失败”，不误报成未保存、不要求盲目重试导入。
- Decky Python 只传输文本与结果，不执行 Lua；新 RPC 保留 CoreError 的完整 Lua 诊断，避免插件异常字符串仅剩错误码。Windows 卡片脚本元数据增加独立 PageStorage key，修复新错误提示插入/卡片重建后，内部文本滚动恢复误读 ExpansionTile 布尔展开状态的实际异常。
- 保存只编译，不运行顶层和入口；保存成功不代表网站或执行通过。界面提示仅导入可信脚本、请求受规则域名约束，后续需更新来源或重新匹配。当前四个内置来源尚未脚本化，因此不显示脚本编辑按钮；P6 迁移后复用同一读取/显式用户覆盖路径，不在 P5 额外实现内置脚本版本层。
- 更新[来源指南](source-adapters.md)与[作者示例](examples/README.md)。示例采用占位域名/合成 HTML，核心实际执行验证直接条目，双端测试核对文档/界面内容一致；不冒充真实站点抓取或内置迁移验收。

### P5 已执行验证

| 范围 | 命令 / 证据 | 结果 |
| --- | --- | --- |
| Windows 协议/CLI | `cargo test --locked -p patchhub-protocol -p patchhub-cli` | 最终 **69 passed**，7 个常规/文档目标通过；含实际 JSONL 子进程导入、重开读取、重复 ID、显式替换、语法/API 失败不改盘、设置保留、缺失状态只读 |
| Linux 协议/CLI | WSL Ubuntu，独立 Linux 工具链与 `target/linux`，同一命令 | 最终 **69 passed**，全部通过；不是 Steam Deck 实机 |
| 核心运行时/作者样例 | 两平台 `cargo test --locked -p patchhub-core --test script_source_runtime` | 各 **9 passed**（原 8 项及新文档样例）；未重复未改动的全量 core 测试 |
| Rust lint / 生成契约 | `cargo clippy --locked --workspace --all-targets -- -D warnings`；`cargo run --locked -p patchhub-contract-gen -- check` | 最终通过；仅既有增量硬链接改复制提示，无代码 lint、无生成漂移 |
| Decky Python | 显式 `PATCHHUB_TEST_CORE=target/debug/patchhub-core.exe`，`python -m unittest discover -s apps/decky/backend -p 'test*.py'` | **117 tests / 114 passed / 3 skipped**；含真实 Windows Core 大源码往返、替换、失败保留与重开读取；跳过为既有平台/身份用例 |
| Decky → Linux Core | WSL `PATCHHUB_TEST_CORE=target/linux/debug/patchhub-core`，`test_bridge.BridgeIntegrationTests` | **2 passed**：实际扫描/错误与脚本服务往返；不等于设备插件部署 |
| Decky 前端 | `npm test -w apps/decky`；`npm run typecheck`；`npm run build:decky` | 最终 **88 passed**，类型检查/构建通过；实际 JSX + 控件回调验证导入、读取、替换、失败草稿、复制、刷新失败和旧结果清理，原生 Decky 控件在测试中由 HTML 替身表示 |
| Flutter 全量与最终相关回归 | `flutter test --no-pub`；最终再运行脚本编辑器/真实 CoreClient、source_model、wire_contract、core_protocol、global_sources_layout 共 6 个文件 | 全量 **283 passed / 1 skipped**；最终相关范围 **158 passed**。后者包含新增真实核心测试及新增错误语料，不与全量重复累计；深浅色、580×600 / 1.5 倍字体、长源码和卡片重建通过 |
| Flutter 静态分析 | `flutter analyze --no-pub`，相关 Dart 格式化 | 最终通过，无问题 |
| 共享契约表现 | `npm run test:contracts` | 生成 DTO / UTF-8 /动作/进度/URL 及 Flutter 表现夹具一致 |

最终固定语料含 69 个请求、102 个响应、25 个事件、3 组序列、8 个早期错误、2 个原始请求；Rust/Python/Flutter 均验证适用部分。源码传输包含超过旧入口 32768 字符限制的合法中文脚本，真实保存的顶层无限循环/抛错未被执行。完整回归后对错误码约束、保存/刷新边界和 UI 旧结果清理的最终修改补跑上述相关检查。最后将一项错误码语料收紧为末尾换行，补验两平台 Rust 语料各 3 项、Python 117 项及 Flutter 协议 143 项通过；未重复未改动的 UI、全量 core 或安装器测试。`cargo fmt --all -- --check`、`git diff --check` 与功能/指南/索引本地链接检查通过。

未执行：Windows 安装版交互、Decky Loader 中游戏模式手柄焦点/软键盘、正式发行包、远程设备部署、真实网站完整执行及实际安装。前端构建和离线/本机自动化不代替上述验收。

### P5 实现过度设计审阅

结论：**未发现未关闭的过度设计问题，P5 实现与本地自动化出口已完成。** 基线为 `7550815` 后的本轮改动；沿输入 → 能力/schema → JSONL/Python 转发 → 核心事务/只读快照 → 成功或错误回执 → 来源与游戏投影核对，并复查失败草稿、显式替换、只读与完整错误路径。

- 两端仅编辑/传输文本，复用一个 Lua 执行器及设置事务，没有脚本包管理器、前端解释器、额外文件路径执行或并行版本系统。
- 原 ID 绑定对应显式替换的实际覆盖风险；能力校验对应严格方法表；错误码字段分型对应源码被误拒绝的实际问题。没有对合法源码增加字符/文件/页数/报告上限或新的超时、重试与看门狗。
- 旧 UI 结果保留及保存/刷新误报均沿真实执行路径发现并关闭；只处理本次脚本管理需要的边界，没有扩展成通用缓存代际、自动恢复或重试框架。
- 输入草稿、错误详情、摘要和保存/执行状态均可直接查看；当前没有用核心测试、HTML 控件替身或 WSL 冒充安装版/Steam Deck 实机验证。

## 下一步

P6：将 Shiravune、Kagura 国内/海外、HGamer 及通用表格全部迁为随包 Lua，验证行为并删除旧 Rust 网站实现。随后进入 P7 发行资源与约定范围实机验收。P5 已于随后用户要求“提交并开始 P6”时拆分提交为：`2009704`（文档）、`66ac372`（代码）。未推送或合并。

## 2026-10-31：P6 开始全部内置来源迁移

- 按用户要求提交 P5 后开始 P6。`2009704` / `66ac372` 为独立文档/代码提交，提交后工作区干净；沿用 P5 已完成验证，没有重复运行 P5 全量检查。
- 迁移前旧适配器离线基线：`cargo test --locked -p patchhub-core sources::adapters --lib`，40 passed / 1 ignored；Kagura 录制列表/详情固定期望保留为 JSON。另用同一批输入比较旧 Rust 与新 Lua 的四源/通用表格索引、页面事实、候选事实及 HTTP 请求，9 组对照通过，固定输入/期望保存在 `tests/fixtures/builtin-migration/`。候选解析身份和观察时间属于明确变化，不作为站点事实等价字段。
- 新增内嵌 Lua 资源、共享 Lua 文本/DOM helper 与单一脚本分派。保留旧 adapter 名称仅用于定位随包源码；用户 adapter=lua 覆盖仍按原事务保存。正在迁移回归、验证只读/替换和安装消费路径；本阶段尚未完成，真实网络和最终双平台证据待记录。

### P6 实现与行为收口

- [随包资源](../../../crates/core/resources/source-scripts/) 包含 `common.lua`、Shiravune、Kagura 国内/海外共用代码、HGamer、通用表格。由 [builtin.rs](../../../crates/core/src/sources/builtin.rs) 静态内嵌完整源码并生成 API 1/SHA-256 描述；`.gitattributes` 固定 Lua LF。完整摘要见[迁移矩阵](migration-matrix.md)。不依赖外部解释器或额外源码文件部署。
- 旧 adapter 名只定位内嵌文本，[生产分派](../../../crates/core/src/sources/adapters/mod.rs) 统一执行 Lua。删除 `patchmoe.rs`、`kagura.rs`、`hgamer.rs`、`table.rs` 和旧站点 DOM 模块；网站选择器、表单、分页、正文提取全部迁入 Lua，公共 HTTP/DOM/URL、身份、候选、缓存与安装留在核心。
- 宿主只补真实迁移所需的直接子元素、URL 分解/规范化、公共 Steam 身份/别名/日期及单词匹配；没有站点专用解析回调。条件请求处理 `ctx.null` 的可选验证器，解决真实索引序列化后的 null 与 Lua 字符串转换冲突。表格 ID 改为字面比较，同时删除无依据的 20 列及 64 字节 ASCII ID 限制；第 22 列和 Unicode/冒号 ID 有生产路径回归。
- 读取内置脚本不初始化状态、不编译/执行、不联网；返回 `adapter=lua` 规则供显式同 ID 覆盖。导入只编译，用户覆盖在重启和后续默认规则变更后仍保留，名称覆盖、启用、逐游戏订阅和间隔保持。Windows CoreClient、Decky SourceService 均通过真实核心往返。
- 迁移后普通读取、快照、更新、匹配和安装继续检查当前脚本解析身份。旧无绑定索引/匹配文件保留但不授权新解析器。安装、投影、CLI 等旧合成测试补齐当前规则的索引/候选证据，未放宽生产身份门槛；迁移专用回归另验证旧无绑定缓存仍失效。
- 完整回归发现普通发行商索引修订变化会连带清除未变的 HGamer 补查结果。`current_record` 现在区分索引修订与解析身份：修订变化仅移除对应发行商记录，解析变化继续失效依赖证据，补查源集合/源码变更仍失效补查结果。既有“后续发行商命中隐藏旧补查”和“按源重匹配复用补查”回归恢复通过，P3/P4 源码替换失效回归继续通过。
- 取消遵循 P2 已冻结合同：脚本未返回事实时，不生成本轮 VM 局部进度；既有正式索引和已有进度保留。明确返回部分结果时才存 `pending`。迁移测试相应更新，不新增 VM 检查点、重试或总时长限制。运行时错误现在含来源/入口/行号，测试保留原因断言而不要求旧裸错误字符串。
- 历史设计/审计中指向已删除网站模块的链接改为对应 Git 基线，保留当时事实；当前指南、设计、合同、迁移矩阵与功能索引同步更新。

### P6 验证结果（2026-10-31）

| 范围 | 实际执行 | 结果 |
| --- | --- | --- |
| Windows Rust | `cargo test --locked -p patchhub-core -p patchhub-protocol -p patchhub-cli --no-fail-fast` | 668 passed / 9 ignored；35 个测试/文档测试目标，无失败 |
| WSL Ubuntu Rust | 独立 Linux target 执行相同命令 | 679 passed / 9 ignored；平台差异来自已有 OS 专用测试，无失败 |
| 迁移专项 | 九组固定结果/请求对照；迁移回归 18；内置读取/覆盖与旧缓存 2；发行商脚本 9；补查脚本 11；运行时 9 | 两平台全部通过；已包含在完整回归中，非额外累计 |
| 来源及消费者 | 来源更新 18、匹配 24、验收 11、安装投影 24，另有核心安装单元/集成回归 | 两平台通过；合成隔离状态和游戏目录，不是实际游戏生效验收 |
| Flutter | `flutter analyze --no-pub`；原生脚本往返、编辑器、wire contract、core protocol 四文件 | 无分析问题；148 passed；新增内置读取不初始化状态和显式覆盖 |
| Decky Python | 显式 `PATCHHUB_TEST_CORE=target/debug/patchhub-core.exe`，backend unittest discover | 117 tests，OK / 3 skipped；含真实 SourceService 内置读取与覆盖；未在 Deck 设备运行 |
| lint / 格式 / 契约 | workspace/all-targets clippy `-D warnings`、cargo fmt check、contract-gen check、`npm run test:contracts` | 通过，无生成漂移；仅既有增量硬链接降为复制的环境提示；修正一个等价布尔断言 lint 后补跑门禁，未重复无改动测试 |
| Decky 前端 | `npm run typecheck`、`npm run build:decky` | 通过；前端实现未修改，沿用 P5 表单自动化，不把构建当设备验收 |
| 文档/差异 | 功能目录、索引、指南与夹具说明的本地 Markdown 链接、`git diff --check` | 通过；旧模块无生产分派/引用 |

本地日志保留于忽略的 `.artifacts/p6-rust-{windows,linux}-final.log`、`p6-live.log`、`p6-python.log`、`p6-flutter.log`、`p6-clippy.log` 等，未将运行产物加入 Git。

### P6 真实网络证据

通过生产分派执行 `builtin_scripts_live` 与 `hgamer_live` 的显式 ignored 网络测试，只读取公开 HTML/元数据，没有下载补丁：

- Shiravune：完整索引 165 条，`complete=true`，无诊断；表单语言请求沿现有 Cookie/最终 URL 网络上下文执行。
- Kagura 国内：从当日首页选择 `https://kagurafan.com/2026/10/22/sacrifice_sanctuary_the_ritual_maidens_life_with_monsters/`，详情返回标题和 4 个镜像；该页没有 Steam ID。
- Kagura 海外：`https://www.kaguragames.com/product/sacrifice-sanctuary-the-ritual-maidens-life-with-monsters-patch/`，详情返回标题和 4 个镜像；该页没有 Steam ID。发行商网络用例耗时约 5.94 秒，4 个逻辑 URL（同首页的语言 POST 不作为新逻辑 URL）。
- HGamer：App1250180 查询 3 个逻辑请求，完整、0 候选、1 身份；App1227890 查询 5 个逻辑请求，完整、本体/DLC 两候选、1 身份、上游 Kagura；均无诊断，合计约 13.05 秒。

Kagura 真实验证仅为详情抽样，列表分页、多入口、分类、DLC 与候选变体由离线生产链路覆盖；未将其写成全站实时采集通过。后续只调整公共镜像标签边界/空白类名提取，最终离线回归已通过，未重复无必要的网络请求。

### P6 过度设计审阅

按 [overengineering-review](../../../.agents/skills/overengineering-review/SKILL.md) 审阅 `66ac372` 至本轮差异，并沿注册/覆盖/读取、更新/详情/补查、缓存身份与安装消费者追踪。结论：**未发现本阶段仍需修改的过度设计项。** 静态资源定位复用一个执行器和现有设置事务；公共宿主能力均有迁移输入依据；未增加第二引擎、VM 池、网站 Rust 回调、源码大小/条目/页数/总时长配额、TTL、重试或新检查点协议。旧表格无依据限制已连同校验分支及专属拒绝断言删除。测试用解析绑定仅在 cfg(test)/集成夹具中，生产旧缓存仍不能取得当前授权。此结论不代表发行包或设备验收完成。

### 下一阶段

P6 已完成，代码提交为 `c39fd62`；文档按仓库规范独立提交。P7：正式构建/发行资源与许可证核验、干净环境启动、自定义导入样例真实网络、全量目录与约定范围设备/手柄验收。实际游戏安装、设备部署和发布按后续用户授权执行；未执行项保持待验证。

## 2026-10-31：P7 开始发行与全面验收

- 用户要求“提交并开始 P7”。P6 拆分提交为 `c39fd62`（代码）与 `270ca13`（文档），开始本阶段前工作区干净；未推送/合并。
- 沿用 P6 已通过的 Windows 668 / Linux 679 项回归及双端/契约/lint 证据；未修改对应实现，不重复完整门禁。P7 新增验证针对 Release 优化构建、发行包资源/依赖、干净状态、自定义样例真实网络与全目录行为。
- 本轮先完成可在本地隔离状态执行的验收。设备部署、真实游戏安装和实体手柄操作尚未执行，不能将本地构建或自动化写成设备通过。

### P7 本地构建、打包与依赖结果

- Windows/Linux Release 核心和 worker 均以 `--release --locked` 构建通过。Windows 使用 `scripts/build-windows-flutter.ps1 -SkipRust -Preview` 构建实际 Release UI；这里 `Preview` 只跳过已通过的分析/测试门禁，生成的仍是 Release 包，未将其称为安装版界面验收。Decky 前端构建与 `package:plugin` 通过，Linux ELF 与 runtime manifest 相符。
- 发现原打包流程只记录 Lua/mlua 的 MIT 类型，未携带正文。补入 Lua 5.4.9 原始许可声明、mlua/rlua 及 lua-src wrapper 的 MIT 正文；Windows build/ZIP/NSIS 和 Decky 插件均携带相同正文，更新清单包含相应文件。SBOM 增加许可证路径与 SHA-256，并区分实际内嵌 Lua 5.4.9 与 `lua-src 551.0.2` crate 版本；没有增加运行时依赖。
- `cargo metadata --locked` 与当前 Flutter pub deps/SDK 元数据生成 CycloneDX SBOM，共 518 个组件（含开发/目标平台依赖，不是实际可达性分析）。Lua/mlua 三个相关条目许可与正文摘要齐全；沿用的 Flutter 收集器仍将 6 个 SDK 包的独立许可元数据标为待核对，并指向包内 `NOTICES.Z`，不能写成全量许可证审核已完成。
- 生成 Windows portable ZIP、NSIS 和 Decky ZIP，本地未发布、未打 Tag、未推送。该候选版本仍为项目当前 `0.4.0`，不因本地验收自行修改版本。

| 本地候选 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `patchhub-windows-portable.zip` | 19896578 | `0efc0bfdfb17ab0be0fe0c78cd8a1f0ec3aba17a44a02a764fc0708ac22cbf6b` |
| `patchhub-decky.zip` | 8272487 | `f634c5f58cdd55aed87ac3cade201aaaaf024ecfbec6e93c34ba60d1074ce822` |
| `patchhub-windows-x64-setup.exe` | 15002357 | `66db71ff85ac2c2c4314b24e0d1b2d6be87d22a09cbf52c78e11146d3fe6e7b7` |

- 从上述两个实际 ZIP 解包，在临时工作目录、空 `PATH` 和不存在的状态目录启动各自核心，读取四源完整源码与 SHA-256，均与 Git Lua 资源逐字一致；读取没有创建状态。随后显式覆盖内置脚本为顶层无限循环，保存/读取成功且没有执行该循环。两包许可证正文与源文件相同；没有外部 Lua 可执行程序/DLL/SO。Linux `ldd` 只列系统 libc/libm/libgcc/loader；Windows `dumpbin /DEPENDENTS` 无 Lua/Python DLL。此为本地包内核心验证，不是 Deck SteamOS 实机兼容性结论。
- 包装回归 11 项、SBOM 回归 1 项、Flutter SBOM 回归 1 项通过；新增拒绝 Decky 过期许可证正文与 Lua 运行时标注断言。版本同步检查和差异格式检查通过。

### P7 真实网络与隔离安装

- 实际 Windows Release `serve-task update_source`：Kagura 国内完整索引 **472** 条，海外完整索引 **229** 条，均 `complete=true/source_refreshed`。这里完整指来源脚本完成其配置入口/分页并通过核心验证，不声称穷尽网站未公开或未链接的页面。
- 新增独立[产品详情页作者示例](examples/product-pages/source.json)与[源码](examples/product-pages/adapter.lua)，通过相同 Release RPC 导入、更新发布 1 条完整配置范围索引、跨进程读取。该脚本只采集显式配置的详情页，不把单页示例当成全目录。占位表格示例继续是合成离线输入；复杂内置四源的其他真实详情/补查证据沿用 P6，无重复无意义请求。
- 新增 `installer_service::script_source_update_to_isolated_zip_and_exe_install`：真实 Lua 生产分派提取合成列表/详情 → 发布索引 → 匹配 → 解析当前选择 → 公共 `install` 写入口；分别用合成 ZIP 和仓库 SF golden EXE，在临时 Steam/游戏/状态目录安装。EXE 使用本轮实际 Release worker，预先解析不写游戏文件，安装最终 `committed`，原有 inert `engine.exe` 保持，ZIP payload 字节核对、EXE payload 长度核对。
- Windows 与 Linux 上该专项各 1 项通过（每项包含 ZIP/EXE 两种格式）；新用例依赖显式 `SF_WORKER_TEST_BIN`，默认忽略，不自动操作任何真实游戏。对应 clippy `-D warnings` 通过；没有修改生产安装逻辑，因此未重复 P6 完整回归。
- 日志与候选保存在忽略目录 `.artifacts/p7-*`，例如 `p7-network-results.json`、`p7-package-probe-{windows,linux}.log`、`p7-script-install-{windows,linux}.log`、`p7-packaging.log`、`p7-nsis.log`。

### P7 Deck 设备准备与当前边界

- 用户已明确授权“Decky 部署与验收”，不含真实游戏补丁安装。按 [decky-deploy-verify](../../../.agents/skills/decky-deploy-verify/SKILL.md) 核对当前 Devkit 配对与独立可信 known_hosts，SSH 和 Loader/CEF 可用；未绕过主机密钥校验。
- 实际目标仍安装旧品牌“Steam 黄油补丁助手 0.3.0”，目录 `steam-patch-manager`，状态也为旧名称；不存在当前 `patchhub` 插件目录。活动任务 43 项均为终态，0 活动。没有把旧终态失败/取消记录清掉，也没有操作游戏。
- 技能明确“旧品牌不自动迁移”。因此停止正式插件替换，另向用户确认备份后迁移状态、安装 PatchHub 并移除旧插件的范围；普通部署授权未被自行扩大为品牌迁移。
- 已完成首份旧插件/状态备份及回滚 ZIP，清单 492 个文件（插件 25、状态 467），并取回本地核对哈希。证据与配对路径放在忽略目录 `.artifacts/script-source-adapters-p7-deck-20261031/`，不提交设备地址、凭证、真实库路径或原始任务数据。插件备份 SHA-256 `ab277fd0d605e9b055dc35fa7c8bf15e2393bc1ef9cf763ffddcac5bac742fe9`，状态备份 `cbebf205eca525403b360fc4e2355136da7b541aad5a18fb8e81c710674c747d`。
- 正式替换、后端重载、运行时 RPC/HTTP bundle 对齐、游戏模式画面、实体手柄及 Windows 原生界面尚未验收，P7 保持施工中。当前 SSH 隧道只用于本轮 CEF，结束后关闭；远端唯一暂存目录在证据取回并核验后按技能清理，不能删除唯一备份。

### P7 本地过度设计复核

沿 `270ca13` 后差异核对打包、许可证/SBOM 和新增合成安装路径：正文缺失是实际发行问题，直接复用现有拷贝、清单和回归，没有新许可证平台或运行时配置。作者示例明确自己的页面范围，无隐藏数量/时间限制；安装验收仅增加显式依赖 Release worker 的隔离用例，没有放宽生产权限或修改身份门槛。未发现需修改的过度设计项；设备收尾仍待实际证据。

- 本轮等待品牌迁移确认期间，已把 Loader/本插件设置、回滚 ZIP 和清单一并取回本地。再次核对两份完整备份 SHA 后，仅清理本轮远端暂存目录，原插件/原状态未修改；本轮 SSH 隧道关闭。继续部署前需重新检查实时活动任务和原状态，不将此前基线永久当成当前事实。


### 2026-10-31：授权直接迁移并完成 Deck 部署与抽样验收

- 用户明确回复“**不备份直接迁移**”。按本次指示未新增备份；上一轮已完成的本地备份保持原样，不重做也不覆盖。复核 Devkit 当前配对、Loader v3.3.0、0 活动任务和目标目录不存在后执行迁移。
- 通过 Loader 正常卸载旧品牌插件以停止后端，再将旧状态及本插件设置目录直接重命名为 `patchhub`，未复制出额外备份。移动前后 **467 个状态文件逐文件哈希相等**，owner 仍为设备用户。安装后来源设置自动由 schema 2 升为 3；实际存在的 `enabled/added/games/intervals` 字段与迁移前一致，分别覆盖启用、已有规则、逐游戏订阅和间隔。旧版没有名称覆盖字段，名称保留仍以 P6 对应回归为依据。
- 使用 Loader v3.3.0 当前的[安装/卸载入口](https://github.com/SteamDeckHomebrew/decky-loader/blob/v3.3.0/backend/decky_loader/utilities.py)与[安装请求语义](https://github.com/SteamDeckHomebrew/decky-loader/blob/v3.3.0/backend/decky_loader/browser.py)，逐次核对事件返回的名称、版本、请求 ID、SHA 和类型后确认。未裸拷正式文件、未手工 kill 后端、未修改 SteamOS 系统分区或其他插件。
- 初次迁移候选为前文 `f634c5…`，随后实机发现并修复两个界面问题，重新经 Loader 安装最终候选。最终 Decky ZIP **8273287 字节**，SHA-256 **`d2cfd637040f9f6c0df78d3f750141a2006326ad348a010f1b99910af58ef131`**；最终正式目录的 **28 个文件全部匹配**，core/worker 均可执行。前文候选哈希保留为历史，当前 `.artifacts/patchhub-decky.zip` 对应此最终包；Windows ZIP/NSIS 未改变。
- 当前只存在 **1 个 PatchHub 0.4.0** 实例，旧品牌实例与旧插件目录已移除。Loader 重装曾删除本插件排序成员，已仅按原相邻位置将 PatchHub 放回 Storage Cleaner 后，其他插件及 frozen/hidden/disabled 成员关系保持。未全量覆盖旧 Loader 设置。

### P7 实机发现及修复

1. 来源页向下滚动后点击“编辑脚本”，新编辑器插入页顶但仍停留原滚动位置；实测规则输入框 top 为约 **-1065 CSS px**。在 `GlobalSources` 的编辑器容器挂载后用一次 layout effect 定位，没有定时器/轮询。重新挂载最终路由后 top 为约 **399 CSS px**，编辑器标题和首个输入在 854×534 CSS 视口内。重新部署后仍打开的旧路由会保留旧函数；通过退出再进入路由验证了实际新组件，未只凭 HTTP 新字节宣称修复生效。
2. 实际语法错误从核心带回来源和 Lua 行号，但 Loader 的异常对象 `String(error)` 只有“Python Exception”，正文放在 `pythonTraceback`。新增脚本管理边界的短格式化函数，取当前 Loader 包装的异常正文，保留完整多行 Lua 诊断，不向用户堆栈式展示 Loader 内部帧。读取、保存失败和保存后刷新失败复用同一处理；没有改变核心错误码或 RPC 形状。新增回归使用真实错误形态，并覆盖正文内再次出现 `Exception:` 时不截断。

修复后 **Decky 89 项测试、typecheck、构建/打包通过**。新增改动只涉及 Decky 展示层，沿用未变核心/Windows/契约的 P7/P6 验证，不重复完整 Rust 回归。按 UI/UX 技能核对可见性及错误提示，并按过度设计技能复核实际执行路径：仅新增有实机依据的容器定位和错误正文提取，无额外兼容引擎、重试、配额或状态平台。

### P7 最终设备证据

- 正式文件、本地构建与设备 HTTP `dist/index.js` 字节一致：**149567 字节**、SHA-256 **`2a1aa9d3c74a90f5d1a7031dc8a81eeabda940ea3e6b6a23d52434b83d3e6524`**；当前已挂载新组件，脚本编辑行为与新实现相符。
- 真实 `scan()`（当前插件为无参数签名）返回 **27 个安装实例**，`list_transactions` 为 **25** 条，历史 installer task **43** 项均终态。两个扫描诊断均为 `library_unavailable`，未将不可用库隐藏为成功；没有调用游戏安装/卸载/回滚接口。
- 四个内置脚本经实际 RPC 读取，在设备浏览器内重新计算源码 SHA，与核心描述及本地源码相同；API 1，作者规则为 `adapter=lua`。来源、间隔及开关保持。
- 真实 QAM 的 PatchHub 主界面、页底设置/扫描入口、全屏来源卡片和编辑器均截图检查；完整 SHA 可换行。无横向溢出。截图是设备 CDP/DOM 操作证据，不代表实体手柄或 Steam+X 键盘输入已验收。
- 在实际编辑器输入 `return {` 并提交，显示 `script_source_syntax_error`、`source=patchmoe` 和 `source/patchmoe.lua:1`；草稿保留，来源设置文件 SHA 仍为 `8cc2a9efa05b6a13f83d60bfe99387c5513d09cc519859357398476ce35418b5`，没有留下有效用户覆盖。随后关闭测试草稿。
- 实际设备运行 Shiravune Lua 元数据更新：经历 `running/index`，最终 **completed / complete=true / 165 条 / revision 2**。随后实际启动 Kagura 国内元数据更新并取消，最终 **cancelled / task_cancelled / running=false**。仅请求网页元数据，未下载补丁，未改变自动更新间隔。源码缓存因新解析身份需更新的提示符合 P6 设计。
- 重装通过 Loader 正常停止/启动后端，最终 RPC 和用户策略对照均通过。期间一次 Loader 自身出现“5 秒停止后 SIGKILL”的告警，未由本任务手工终止；后续日志可见卸载完成、0.1 秒停止与重新加载，未形成遗留活动任务。保留日志，不将这次过程描述为全程无告警。
- 最终证据、截图、迁移摘要与相关 Loader 日志位于忽略目录 `.artifacts/script-source-adapters-p7-deck-20261031/`。未把配对凭据、设备地址、真实库路径或原始任务数据加入 Git。

### 当前剩余验收

P7 保持施工中：Windows 原生桌面界面的实际导入/取消/重启，Deck 实体手柄焦点/返回及 Steam+X 输入、设备界面的有效自定义导入保存，仍待相应实际验证。真实游戏补丁安装和游戏内生效不在本轮授权范围。未发布或合并；P7 代码提交与本轮推送授权见末节。

- 本轮结束前已取回最终部署/迁移摘要、策略对照与相关日志；核验正式 28 文件后仅清理本轮远端唯一迁移暂存目录。恢复原 Steam 导航、关闭菜单/草稿、移除本轮临时监听与调试变量，并关闭 SSH 隧道。新插件和迁移状态保持运行，Loader service 为 active。


### 2026-10-31：按用户要求拆分提交并推送功能分支

用户明确要求“提交 GIT 并推送”。沿用本 session 已完成且实现未再变化的验证，不重复运行测试；提交前核对工作区与暂存区并执行差异格式检查。同一 `index.tsx` 中的两个修复按改动块分别暂存。

- `4386c12 build(sources): 补齐 Lua 发行许可证与依赖清单`
- `2c05444 test(sources): 验证脚本候选的隔离 ZIP 与 EXE 安装`
- `d35f7d2 fix(decky): 打开脚本编辑器时定位到可见区域`
- `dfd8d37 fix(decky): 保留脚本 RPC 的完整 Lua 错误正文`

本文、设计/索引及作者示例另作独立文档提交。推送目标为 `origin/feature/script-source-adapters`，包含此前尚未推送的阶段提交；未要求合并 main 或发布。提交/推送不改变上文仍待实际验收的事项，P7 不标为全部完成。

### 2026-10-31：Shiravune 问题调查与 Breaking Change 决策

- 用户报告 `SACRIFICE VILLAINS：牺牲恶棍` 不能从 Shiravune 匹配、来源出现 `patchmoe_language_forms_missing`，并要求审阅 Lua 哈希的必要性。按过度设计审阅技能检查实际缓存、脚本、匹配和安装选择路径；没有修改产品代码或用户数据。
- 本机旧索引有 160 条、覆盖完整，仍有目标游戏中英繁标题及补丁链接，但没有新版解析指纹。当前核心按设计排除该索引；新索引因访问验证页无法生成。隔离历史 EN/CN 网页实验能够解析出该游戏候选并重新解析 ZIP 选择；没有执行下载或安装，也未证明当前真实列表内容。
- 最初对话建议一次性转换旧索引；用户随后明确“**不需要，这次作为 Breaking Change**”。已撤回该建议，设计保持旧索引/选择不复用，需更新索引和重新匹配，不新增迁移或兼容路径。
- 用户提醒旧 Rust 曾处理验证流程。回查 `main@cb06188` 的 `PatchmoeAdapter`、共享 HTTP 和迁移后执行器：旧能力为重定向、Cookie 及表单 POST，当前仍保留。当前专项 `cargo test --locked --offline -p patchhub-core --test builtin_script_regression patchmoe::language_forms_are_posted_with_cookie_jar` **1 项通过**。
- 将 `main@cb06188` 的源码导出到忽略目录并构建独立只读探针，和当前 Lua 探针在同一环境顺序请求相同 URL。两者均收到 HTTP 200 验证页（无 form），分别报原始 `patchmoe_language_forms_missing` 和 Lua 包装的同一错误。没有发现该页面对应的 Rust 成功、Lua 失败差异；不据此否定用户记忆中的历史成功行为。
- 首次受限环境下旧探针返回网络错误，未用作站点结论；允许网络访问后取得上述实际页面。网络对照、历史离线实验和回归日志保存在忽略目录 `.artifacts/shiravune-investigation/`，旧基线和探针也仅在 `.artifacts/` 中；不提交网页中的设备或访问标识。
- 修正方案见 [fix-plan.md](fix-plan.md)：先准确处理已复现的失败页，继续调查真实访问要求；不以改错误文案宣称恢复采集，撤回无证据的浏览器会话接入方案。哈希保留内部身份作用、简化正常来源卡片展示仍是待实现建议。
- 本轮仅调整本功能方案与进度。无代码修复、设备部署、Git 提交或推送；当前在线索引恢复和完整游戏匹配验收未通过。

### 2026-10-31：按用户浏览器证据更新完整访问修复计划

- 用户提供三张截图及实际操作说明：浏览器等待请求验证完成，用户对年龄提示选择 YES 后能进入补丁列表。因此将当前问题认定为来源访问能力缺口；旧 Rust 与 Lua 同样失败不能证明功能正确。以上是用户提供的浏览器证据，不是助手已完成产品验收。
- 助手尝试查看现有 Edge 页面，Computer Use 因无法可靠识别当前浏览器 URL 而停止。没有完成浏览器现场对照、读取验证会话或进行年龄确认；未据此断言 Cookie 可直接转交 Core。
- 更新 [fix-plan.md](fix-plan.md)：浏览器辅助访问纳入本功能范围，先分别验证 Windows/Decky 同一会话获取真实列表及三语言响应，再接入现有 Lua、更新任务与用户继续/取消操作。请求验证和年龄确认均由用户完成，完整列表才发布；真实索引、目标游戏匹配及重启读取为完成标准。自动化夹具和错误提示改善不替代真实访问闭环。
- 保留用户确认的 Breaking Change：不收养旧索引，不补写解析指纹，不复用旧安装选择。哈希普通卡片展示简化仍列为待实现，内部内容身份保留。
- 用户明确要求继续当前功能分支。本轮曾创建无独立提交的 `fix/shiravune-access-flow`，收到指示后已切回 `feature/script-source-adapters` 并删除该临时分支；全部未提交文档保留。修复按当前功能开发继续，不新增修复分支。
- 用户同时要求将分支处理原则写入仓库规则，已更新根 `AGENTS.md`：尚未合并功能的开发/测试/验收问题在原分支完成；独立缺陷另行处理；明确用户指示优先。
- 同步修订设计中原先排除全部浏览器辅助的范围与 P7 计划、功能索引；保留前一轮调查和建议的历史记录，当前方案以更新后的修复计划为准。按过度设计审阅技能核对，未预设通用浏览器平台、重试框架、缓存迁移或任意等待时限；具体接入仍待原型验证。
- 本轮为文档与开发规则更新，未修改产品代码、重跑网站请求、操作设备或提交/推送 Git。产品修复、浏览器原型及双端验收仍待执行。
- 文档验证：6 份改动文件的 **213 个本地链接**（含新增章节锚点）检查通过，`git diff --check` 通过。未重复运行未修改的产品测试；方案审阅与链接检查不代表浏览器原型或产品验收通过。

### 2026-10-31：开始修复，区分人工原型与后台自动产品流程

- 用户要求开始修复。所有改动继续在 `feature/script-source-adapters`，未提交或推送；Breaking Change 和源码内容身份保留。
- Windows 原型最初因插件未注册报 `MissingPluginException`；补齐当前机器已有的目录联接构建方式后，旧 `webview_windows 0.4.0` 又与 MSVC 14.51 的协程编译不兼容。改用 `webview_flutter_windows 1.3.0`，按插件指定 SHA-256 核对官方 NuGet 后构建成功；没有启用系统开发者模式或修改安全设置。
- 用户在 Windows 和 Deck 手工原型中完成年龄确认。两端同会话均取得根页及英/繁/简三次 POST；使用实际 Core/Lua 在隔离状态发布 **165 条完整索引**，存在目标游戏中英繁标题及正确补丁 URL，ZIP 选择只读解析成功。这是人工原型/传输可行性证据，不是后台自动更新通过。
- 用户进一步明确正式产品要求为普通更新和定时更新全程后台自动完成；原型操作不应成为正式用户步骤。已移除开发中的 Windows 手动网页页面、Deck 弹出网页与“在网页验证并更新”按钮及相关前端 RPC。当前设计与修复计划同步改为后台自动运行环境；不会代替用户作出真实个人声明或破解验证码。
- Windows 新建独立 profile、不给网页组件挂载、只加载原已配置 `https://www.patch.moe/?flag=1` 的自动原型，在没有点击或采集动作的情况下取得 **4 个真实响应**。记录为 `.artifacts/shiravune-investigation/auto-browser-result.json`；手工采集结果另留 `browser-pages.json`，两者不混用。
- Deck 已按技能重新核对 Devkit 当前配对、可信主机记录、Loader active、1 个 PatchHub 0.4.0 实例；43 项安装任务及 6 项来源任务均无活动项。`aiohttp` 可用。正式插件暂未替换；原型与隔离运行文件仅在本轮 `/tmp/patchhub-shiravune-*` 目录，证据保存在 `.artifacts/shiravune-deck-validation/`。
- Steam 实测与类型定义存在差异：`CreatePopup` 没有采用预期初始 URL，完成事件传回空 URL，默认视口为零。改用 `BrowserView.Create`、显式加载唯一空白地址、按真实显示尺寸设布局并保持不可见，再绑定自己创建的 target ID。产品后台路径不再打开 popup 或按标题/事件 URL 猜测网页。
- 新 Deck `SourceService.start_update_source` 在隔离状态经真实 Core、隐藏 BrowserView 和语言 POST 自动完成 **165 条完整索引**；调用者没有提供手工响应，结果 `completed` / `source_refreshed`。这是普通后台任务的实际网络证据；正式插件及到期入口仍待验收。
- Windows 宿主把浏览器阶段并入同一个 `CoreTask`，第二次 Core 调用使用独立 wire request ID；正常按钮与 `schedulerTick` 复用同一路径。浏览器阶段保留进度及取消，只有真实完整列表才发布。源码仍由 Lua 解析，浏览器响应通过 URL/方法/表单体绑定进入现有 `RequestContext`。
- 已执行的中间验证：Windows 相关核心 48 项、Linux 对应 48 项及协议/CLI 回归通过；新增浏览器更新专项 3 项；Windows Flutter 旧范围 **288 项通过、1 项跳过**，新后台入口原生集成验证执行中；Deck 前端旧范围 94 项通过（含后来移除的手工原型 5 项，最终计数需重跑），新后台 Python **39 项通过**。Windows/MSVC 与 WSL 的权限、目录联接及换行问题单独记录，不作为产品通过项。
- 当前未执行真实补丁下载安装。正式普通/定时入口、最终打包、部署与清理仍需补齐；本记录不将上述原型和中间结果写成完整修复完成。

### 2026-10-31：后台访问修复验证与正式 Decky 部署

- Windows 原生集成测试通过正式 `GlobalSourcesPage` 的普通更新按钮及实际 `AppModel.schedulerTick`；后者仅将隔离状态设为到期，实际任务使用真实时间、当前 Release Core 和后台 WebView2。两次均自动完成，完整索引 **165 条**，目标 **SACRIFICE VILLAINS：牺牲恶棍** 恢复标题候选及正确 ZIP 地址。候选仍为 `match_basis=title` / `incomplete`，没有把标题线索提升为可信身份。证据：`.artifacts/shiravune-investigation/windows-native-auto/result.json`、`windows-native-auto.log`。独立新 profile 自动原型与原生任务测试分别记录，不能混为同一会话。
- 最终 Flutter **291 项通过、1 项跳过**，静态分析无问题；新增同一宿主任务切换浏览器传输、独立 wire ID、浏览器阶段取消及真实年龄声明阻断的测试。Decky 前端 **89 项**、类型检查与构建通过，Python 浏览器/来源/任务 **39 项**通过。沿用本次未再修改核心的 Windows/Linux 各 **48 项**专项、协议/CLI 和 Clippy 记录；生成契约检查、共享展示契约、版本同步检查通过。打包回归 **11 项**通过。
- 按 [Deck 部署技能](../../../.agents/skills/decky-deploy-verify/SKILL.md) 复核当前配对、43 项安装任务和6项来源任务均终态后，保存当前 PatchHub 0.4.0 全插件、状态、设置与可安装回滚包。首次备份未覆盖，已取回 `.artifacts/shiravune-deck-validation/shiravune-auto-20261031-2350/`。通过现有 Loader 连接安装已核验本地 ZIP，未裸复制正式目录或终止后端进程。
- 本轮冻结 Decky ZIP **8313455 字节**，SHA-256 **`1e65e1046aad2f70ca17001a1c7c6597ad2e1262bf69109fd64c455343ed0ffa`**。正式目录 **30 个文件全部匹配**，core/worker ELF 与可执行位正常，`plugin_loader` active，运行中仅 **1 个 PatchHub 0.4.0**。实际 HTTP 前端 **149879 字节**，SHA-256 **`45a5dfd33dbcd388c82fb18d1d39f3b5169a2d8efd421200fda3870e2382dc4a`**，与本地一致。
- 正式插件普通 `update_source('patchmoe', true)` 经真实 Core、隐藏 BrowserView、三语言 POST 自动完成，**165 条完整索引**，23 个已有 AppID 完成增量匹配；没有向 RPC 提供手工页面。Deck 不含目标游戏3137110，因此目标候选证据来自 Windows 原生隔离库与核心专项，不声称是 Deck 已安装游戏匹配。
- Deck 到期验证调用**正式安装的 `Plugin._check_due_sources`**，使用独立 `automatic-state` 和受控 `now=next_due_at+1`；真实网站、正式 Core 和后台浏览器完成165条完整索引。证据 `scheduled-result.json`；这证明正式到期入口，未等待一小时墙钟周期。尝试启用正式来源间隔时发现既有规则要求当前解析器至少有一次有效尝试，否则没有 `next_due_at`；未改变该调度契约。临时间隔已恢复为原来的 **0**，没有改写用户缓存时间。
- 正式 `scan()` 返回 **27 个安装实例**、2项既有 `library_unavailable` 诊断；事务仍为 **25 条**。更新后无活动安装任务或残留产品 BrowserView。Loader 安装移除了 PatchHub 排序成员，已仅恢复到 Storage Cleaner 后，其余插件顺序/设置保持。随后通过 Loader 正常重载，重新读取仍为165条完整索引、同一脚本SHA和关闭的自动更新设置。
- 真实游戏模式页面与来源详情截图已查看，无横向溢出（854 CSS px），普通卡片只有 Lua/API，完整摘要仍可通过脚本编辑器读取；没有手工验证/采集按钮。证据 `formal-sources.png`、`formal-source-details.png`、`visible-result.json`。这些为 CDP/DOM 实机证据，不代表实体手柄、软键盘或SteamOS重启验收。
- Windows 最终 Release 已重建，候选包包含 WebView2 插件、Loader DLL、共享采集脚本及当前 Core。打包入口补齐新生产模块/运行时资源的检查，SBOM按当前锁文件与Flutter依赖重建；最终ZIP哈希记录在本轮 `windows-package-final.json`。本次没有重建 NSIS、安装用户桌面版本或发布Release。
- 按 [过度设计审阅](../../../.agents/skills/overengineering-review/SKILL.md) 沿普通/定时入口→宿主浏览器→受限响应传输→当前Lua→索引发布/增量匹配，以及失败/取消/销毁路径复核：未发现需新增机制的项。浏览器能力仅限已复现的 Shiravune JavaScript 缺口；没有通用浏览器平台、缓存收养、Rust回退、隐式成功、任务总时长限制或新配额。请求/响应URL与当前来源权限、方法/表单体绑定仍保留；内部SHA用于解析身份，普通UI删除完整SHA。
- 本轮不下载或安装真实游戏补丁，未提交/推送Git。Shiravune本次访问修复已实现并完成上述边界内验证；P7其余原生交互、实体手柄/软键盘、全新Deck会话及真实游戏安装仍待验收。远端临时材料与原型窗口清理结果见下方收尾记录。
- 收尾：首次备份三个归档的 SHA-256 已逐一核对，本地回滚材料保留。确认绝对路径后，已删除本轮 `/home/deck/patchhub-validation/shiravune-auto-20261031-2350` 与 `/tmp/patchhub-shiravune-SAV41dJx`；已通过原生 Destroy 关闭开发原型，正式产品 BrowserView 数为0，退出来源页并关闭菜单。未删除正式插件、状态或游戏文件。
- 最终静态核验：8份相关文档共227个本地文件链接通过，`git diff --check`通过。Windows便携ZIP为20213253字节，SHA-256 `e85cc6e4d813187f172d002737d9df13f6fcc3fc0e6e137784de5696c5fa6ded`；解包确认当前Core、WebView2插件/Loader与采集脚本一致。本轮SSH隧道已关闭。

### 2026-11-01：审计“添加自定义来源”对 Lua 脚本的支持

用户指出来源已全部改为 Lua 脚本后，添加自定义来源也需要相应支持。本轮先按只读审计核对新增/导入/编辑/删除、启用/名称/订阅/间隔/调度、索引/详情/补查/匹配/安装/展示六条链路，再修复经代码路径确认的缺口；未改动用户状态、未访问真实网站、未操作设备。

#### 审计结论（已支持）

- 导入校验对 `adapter=lua` 没有多余要求：`columns/table_id` 只约束 `table_html`，`download_hosts` 只对非 `discovery_only` 来源要求，`discovery_only` 显式接受 `lua`（`validate.rs`）。
- 新建/替换语义闭环：同 ID 新建报错、显式替换保留名称/启用/订阅/间隔，规则与源码同事务写入；两个 writer 只有一个成功。
- 启用、名称、逐游戏订阅、间隔、两端调度均按 `role` 与规则集合判断，没有内置来源 ID 白名单；新建来源默认订阅全部游戏，间隔默认 0（关闭）。
- 索引更新、详情解析、补查聚合、候选绑定/解析指纹、ZIP/EXE/人工候选与显式 URL 解析使用同一生产分派，无按站点 ID 的分支；状态目录拼接受 `valid_source_id` 字符集限制（小写字母数字与连字符，≤48）。
- 两端导入后刷新来源列表与游戏投影，新建来源会出现在游戏订阅页。

#### 本轮修复

1. **脚本来源首次尝试失败后永不自动重试**（核心）。`list_sources` 为隐藏旧解析身份的状态，把脚本来源在没有已发布索引时的上次尝试一并过滤，导致 `checked_at` 与 `next_due_at` 同时为空；新建自定义来源第一次更新失败后不再进入自动调度，与 `docs/source-adapters.md` 和 `p1-contract §10` 的 `next_due_at = status.checked_at + interval_hours*3600` 不一致。现改为：卡片展示继续过滤旧解析状态，到期计算使用真实上次尝试（`crates/core/src/sources/registry.rs`）。新增回归 `script_source_first_failed_attempt_still_schedules_a_retry`。
2. **添加自定义来源无法新增 Lua 来源**（两端）。原“高级：添加来源规则 / 添加源”一律走 `add_source`，核心只接受声明式适配器名，`adapter=lua` 会返回 `source_exists_or_adapter_unavailable`（与 ID 冲突同码），用户无法判断是自己写错还是需要走脚本导入。现两端解析规则：`adapter=lua` 打开脚本编辑器并带入该规则，只需补填源码后按 `replace=false` 导入；其他适配器仍走 `add_source`。Windows 实现在 [source_pages.dart](../../../apps/windows-flutter/lib/pages/source_pages.dart) 与 [script_source_editor.dart](../../../apps/windows-flutter/lib/pages/script_source_editor.dart) 的 `draftRule`；Decky 新增 source-rule.ts 判定（该入口与文件在本日后续改动中已删除）并在 [index.tsx](../../../apps/decky/src/index.tsx) 打开同一编辑器（`draftRule`）。未改核心错误码，也没有让 `add_source` 接受 lua。
3. **Windows 规则错误文本崩溃**（顺带修复的实机可达缺陷）。`SelectableText` 与同页 `ExpansionTile` 共用 PageStorage 标识，规则 JSON 解析失败后渲染错误文本抛出 `type 'bool' is not a subtype of type 'double?'`；为该文本补独立 `PageStorageKey('global-sources:rule-error')`，与既有来源卡片错误文本一致。

#### 审计发现但本轮未实施（待决策）

1. **无删除/撤销来源能力**：核心、协议、CLI、两端均无删除入口。自定义来源只能停用；内置来源被“保存并替换”后无法回到随包脚本。需要新增协议方法并同步生成契约、CLI 与两端，删除时清理 `added/script_sources/enabled/names/intervals/games` 与运行中的任务；旧索引/详情/匹配文件可按解析身份自然失效，不必另行清理。
2. **补查类自定义来源的展示仍按 `hgamer` 字面量判断**：Decky [discovery.ts](../../../apps/decky/src/discovery.ts) 的来源名称与“补丁索引/发行商补丁源”后缀、[packages/ui](../../../packages/ui/src/index.ts) 的普通源命中抑制与排序、Flutter [library_presentation.dart](../../../apps/windows-flutter/lib/presentation/library_presentation.dart) 的同类判断，以及 [source_pages.dart](../../../apps/windows-flutter/lib/pages/source_pages.dart) 的分组兜底 `|| id == 'hgamer'`。自定义 `publisher` 来源显示原始 ID，自定义 `fallback_indexer` 来源被标成发行商补丁源且不会被抑制。应按 `role` 判定。
3. **无 `fallback_indexer` 作者示例**：示例目录只有 `publisher` 与“自选产品详情页”，补查脚本只能按 API 合同自行编写。
4. **Decky `add_source` 的 32 KiB 参数上限**与 Windows、脚本导入不一致，属于只剩一端的遗留限制。

#### 已执行验证

| 范围 | 命令 | 结果 |
| --- | --- | --- |
| 核心完整回归 | `cargo test --locked -p patchhub-core` | **603 passed / 9 ignored**，含新增调度回归；集成目标（含 `script_source_import`、`script_source_pipeline`、`script_source_fallback`）全部通过 |
| 核心静态分析 | `cargo clippy --locked -p patchhub-core --all-targets -- -D warnings`、`cargo fmt --all -- --check` | 通过；仅有既有增量缓存硬链接改复制提示 |
| Decky 前端 | `npm test`（apps/decky） | **94 passed**，含新增“lua 规则打开脚本编辑器而不是 add_source”与 `draftRule` 预填 |
| Decky 类型/构建 | `npm run typecheck`、`npm run build` | 通过 |
| Windows 客户端 | `flutter analyze --no-pub lib test`、`flutter test --no-pub` | 静态分析无问题；**292 passed / 1 skipped**，含新增 lua 规则路由与错误文本回归 |
| 共享契约 | `npm run test:contracts` | 通过（本轮未改协议与生成物） |

未执行：双端实机界面与实体手柄输入、真实网站上的自定义脚本导入/更新、完整 workspace 构建与发行包。以上都不因自动化通过而视为已验收。

#### 本轮过度设计复核

沿“规则输入 → 路由 → 导入事务 → 列表/调度 → 任务”路径核对：调度修复只在汇总时改用真实上次尝试，没有新增状态字段、迁移或重试框架；两端路由复用既有编辑器与 `import_script_source`，没有让 `add_source` 接受 lua、没有新增协议方法或模板系统；PageStorageKey 是有复现堆栈的实际崩溃修复。未发现需要新增的防御分支或配置项。剩余缺口（删除能力、补查展示按 role、补查示例、Decky 参数上限）以审计记录保留，未提前实现。

### 2026-11-01：删除自定义来源、内置来源只读与 add_source 限制清理

用户就上一轮审计给出决定：新增删除自定义来源的能力；内置来源的编辑改为只读；不需要补查类自定义来源；删除 `add_source` 的参数上限。本轮按此实施并在双端接入，未访问真实网站、未部署设备、未提交 Git。

- 核心 [registry.rs](../../../crates/core/src/sources/registry.rs)：新增 `remove_source(source_id)`，只删除 `settings.added` 中的用户规则，并清掉该 ID 的源码、启用、名称与间隔；逐游戏订阅保留，重新添加同一 ID 时沿用。内置来源与未知 ID 分别报 `source_builtin_readonly` / `unknown_source`，删除与失败写入都不改动设置字节。`import_script_source` 的 `replace=true` 只接受用户已有规则：内置来源改为只读（`source_builtin_readonly`），新建同 ID 仍报 `script_source_exists`。
- 核心 [matching.rs](../../../crates/core/src/sources/matching.rs)：只读记录清理中，规则已不存在的脚本候选不再获得授权（旧 Rust 无指纹条目保持既有语义），使删除来源后 `match_summary`/只读投影同样看不到其候选；索引/详情/状态文件保留在磁盘，但按解析指纹不再生效。
- 协议与 CLI：[lib.rs](../../../crates/protocol/src/lib.rs) 新增 `remove_source` 方法、`RemoveSourceParams`、`SourceRemovedResult`，方法表 24/12 → **25/13**；[fixtures](../../../crates/protocol/src/fixtures.rs) 补齐请求/成功夹具；[runtime.rs](../../../crates/cli/src/runtime.rs) 与帮助文本接入。生成契约、`packages/contracts/fixtures/v5/cases.json` 与 Flutter bundled schema 已重新生成并通过 `check`。
- 两端：Windows [source_pages.dart](../../../apps/windows-flutter/lib/pages/source_pages.dart) 对 `origin=builtin` 显示“查看脚本”，对内建只读编辑器禁用输入并隐藏保存；用户来源显示“编辑脚本/删除来源”，删除前需确认。Decky [index.tsx](../../../apps/decky/src/index.tsx) 同样按 `origin` 分流，删除为两步确认，并经 `remove_source` RPC 后刷新来源与投影。两端编辑器新增 `readOnly`。
- Decky `main.py` 移除 `add_source` 的 32768 字符检查；Windows 与脚本导入本来没有该上限。
- 旧版保存过的同 ID 用户覆盖仍按用户规则加载、可编辑、可删除，删除后恢复随包脚本；不再允许新建此类覆盖。

#### 已执行验证

| 范围 | 命令 | 结果 |
| --- | --- | --- |
| 核心/协议/CLI 完整回归 | `cargo test --locked -p patchhub-core -p patchhub-protocol -p patchhub-cli` | 全部目标通过（核心 370 lib + 集成目标；含新增删除/只读/调度回归） |
| 静态分析 / 格式 | `cargo clippy --locked --workspace --all-targets -- -D warnings`、`cargo fmt --all -- --check` | 通过（仅既有增量缓存硬链接提示） |
| 生成契约 | `cargo run -p patchhub-contract-gen -- check`、`npm run test:contracts` | 无漂移；共享 DTO/夹具与 Flutter 展示一致 |
| Windows 客户端 | `flutter analyze --no-pub lib test`、`flutter test --no-pub` | 无分析问题；**295 passed / 1 skipped** |
| Decky 前端 | `npm test`、`npm run typecheck`、`npm run build` | **96 passed**，类型检查与构建通过 |
| Decky Python | `python -m unittest test_source_service test_bridge test_v5_bridge` | **51 passed**，含真实 Core 的内置只读、用户来源删除与重启读取 |

新增回归覆盖：内置来源替换/删除被拒且不改设置字节；用户来源删除只清自己的设置、可重新导入；删除后旧匹配候选在 `matches`/`cached_candidates`/`match_summary` 均不可用；旧版同 ID 覆盖可加载、删除后恢复随包定义；CLI 进程内创建-删除-重建与错误码；双端界面只读查看与两步删除。

未执行：双端实机界面与实体手柄输入、真实网站上的来源删除/更新、发行包与设备部署。补查类自定义来源按用户决定不再扩展。

#### 本轮过度设计复核

删除只清理设置条目、不引入缓存清理任务或迁移；候选授权按解析指纹判断，未新增字段或世代号；只读是同一编辑器的一个布尔状态，没有第二套查看器；`add_source` 只删掉一条无依据的长度检查，未换成别的配额。未发现需要新增的防御分支。

### 2026-11-01：删除声明式表格来源，自定义来源只保留 Lua

用户提问：既然旧 Rust 适配器都删了、内置来源也全是 Lua，为什么“添加来源”还要选 adapter。核对后确认 adapter 现在只剩两个作用：内置规则用它定位随包 Lua 文本（`builtin::code`），用户规则用 `lua` 标记自有源码；而 `add_source` 仍按旧白名单接受 patchmoe/kagura/hgamer，等于让用户“选一个别人的选择器去抓自己的页面”。据此按用户决定删除声明式表格来源，新增侧只留 Lua。

- 协议/CLI：[lib.rs](../../../crates/protocol/src/lib.rs) 删除 `add_source` 方法、`AddSourceParams` 与请求/结果映射，方法表回到 **24 / 12**；[fixtures](../../../crates/protocol/src/fixtures.rs)、生成契约、`packages/contracts/fixtures/v5/cases.json` 与 Flutter bundled schema 重新生成；[runtime.rs](../../../crates/cli/src/runtime.rs) 与帮助文本同步。
- 核心：[registry.rs](../../../crates/core/src/sources/registry.rs) 删除 `add_source`，[mod.rs](../../../crates/core/src/sources/mod.rs) 删除已无使用者的 `BUILTIN_ADAPTERS`。`RawSourceRule.adapter` 改为可省略、缺省即 `lua`，作者规则不再需要写适配器；内置规则继续用历史名字定位随包脚本，不受影响。
- 存量兼容：随包 `table.lua`、`columns/table_id` 字段与既有校验保留，只因为有用户可能已经保存过这类规则——删字段会让 `deny_unknown_fields` 直接读不出旧设置。这类规则仍然加载和执行，但**没有任何新建入口**，可在来源卡片里删除后改用 Lua。没有自动改写或迁移用户规则。
- 两端：Windows [source_pages.dart](../../../apps/windows-flutter/lib/pages/source_pages.dart) 与 Decky [index.tsx](../../../apps/decky/src/index.tsx) 删除“高级：添加来源规则 / 添加源”的 JSON 输入、示例与复制，`import_script_source`（导入脚本来源）成为唯一入口；两侧编辑器去掉不再使用的 `draftRule` 预填参数，Decky 同时删除 `source-rule.ts` 与其测试。
- 作者示例：`examples/publisher/source.json` 与 `examples/product-pages/source.json` 去掉 `adapter`，两端示例常量同步（仍由测试逐字对照）。
- 文档：[source-adapters.md](source-adapters.md) 删除“添加表格网站”章节，改为“自定义来源（只有 Lua）/内置站点脚本”；[design.md](design.md)、[p0-contract.md](p0-contract.md)、[implementation-plan.md](implementation-plan.md)、[migration-matrix.md](migration-matrix.md) 与功能索引同步；[source-display-names](../source-display-names/progress.md) 记录规则示例入口随之移除。

#### 已执行验证

| 范围 | 命令 | 结果 |
| --- | --- | --- |
| 核心/协议/CLI | `cargo test --locked -p patchhub-core -p patchhub-protocol -p patchhub-cli` | 全部通过；核心 370 lib + 集成目标，含删除/只读/调度回归 |
| 静态分析/格式 | `cargo clippy --locked --workspace --all-targets -- -D warnings`、`cargo fmt --all -- --check` | 通过 |
| 生成契约 | `cargo run -p patchhub-contract-gen -- generate/check`、`npm run test:contracts` | 无漂移，共享 DTO 与 Flutter 展示一致 |
| Windows | `flutter analyze --no-pub lib test`、`flutter test --no-pub` | 无分析问题；**290 passed / 1 skipped**（删除原添加规则示例与路由用例） |
| Decky 前端 | `npm test`、`npm run typecheck`、`npm run build` | **90 passed**，类型检查与构建通过 |
| Decky Python | `python -m unittest test_source_service test_bridge test_v5_bridge` | **51 passed**，大请求用例改用 `import_script_source` 夹具 |

新增/调整回归：删除两端添加规则示例与路由用例；大请求桥接测试改用脚本导入夹具；示例文件与两端常量保持一致。

未执行：双端实机界面、真实网站与发行包。存量表格规则的实际执行仅由既有回归覆盖，未做真实站点验证。

#### 本轮过度设计复核

删除的是入口、方法和失去使用者的常量，没有新增开关或兼容分支；保留执行器与字段的唯一理由是既有设置会被 `deny_unknown_fields` 拒绝，属于可复现的数据兼容问题，不是假想场景。端到端只剩“导入脚本来源”一条新增路径，未再引入类型选择或模板系统。

### 2026-11-01：Lua API 版本固定为 1，界面不再要求填写

用户询问“Lua API 版本是什么”。核对后确认 `SCRIPT_API_VERSION = 1`（[script.rs](../../../crates/core/src/sources/script.rs)），它标识脚本与宿主的入口/能力合同版本（入口 `collect_index/resolve_page/discover`、`ctx.get/post/html/...`），既不是 Lua 语言版本（运行时为内嵌 Lua 5.4），也不是客户端 JSONL 协议版本（v5）；导入与读取都只接受 1，否则报 `unsupported_script_api_version`。该字段与 `adapter` 一样属于内部合同细节，界面上没有可选项。

- Windows [script_source_editor.dart](../../../apps/windows-flutter/lib/pages/script_source_editor.dart) 与 Decky [script-source-editor.tsx](../../../apps/decky/src/script-source-editor.tsx) 删除“Lua API 版本”输入与整数校验，保存时固定提交 `api_version: 1`；已有脚本仍显示“当前 API 1 · SHA-256”供核对，只读查看保持只读。
- 协议不变：`import_script_source` 仍要求 `api_version`，两端固定传 1；[source-adapters.md](source-adapters.md)、[design.md](design.md)、[p0-contract.md](p0-contract.md) 同步说明“无需用户填写”。

验证：Decky `npm run typecheck` 与 `npm test`（**90 passed**）；Windows `flutter analyze --no-pub lib test` 无问题、脚本导入/编辑器/来源页相关 **11 项通过**。本轮未改 Rust 与协议，未重复运行核心回归；未做实机与真实网站验证。

### 2026-11-01：来源卡片与脚本查看界面不再展示脚本元数据

用户指出来源卡片展开后仍显示“Lua 脚本 · API 1”，查看脚本的二级界面也显示“当前 API 1 · SHA-256”，既然 API 已固定为 1、摘要只用于内部身份，这两处都不必展示。

- Windows [source_pages.dart](../../../apps/windows-flutter/lib/pages/source_pages.dart) 与 Decky [index.tsx](../../../apps/decky/src/index.tsx) 删除卡片里的“Lua 脚本 · API”行，只保留“查看脚本/编辑脚本/删除来源”与只读提示。
- 两端编辑器（[script_source_editor.dart](../../../apps/windows-flutter/lib/pages/script_source_editor.dart)、[script-source-editor.tsx](../../../apps/decky/src/script-source-editor.tsx)）删除“当前 API · SHA-256”元数据行；编辑模式保留“替换同 ID 来源…”提示，只读查看只显示只读说明。协议与存储不变，摘要仍由核心计算并用于解析身份校验。
- 文档：[source-adapters.md](source-adapters.md) 与 [design.md](design.md) 同步为“卡片不展示脚本元数据”。

验证：Decky `npm run typecheck`、`npm test`（**90 passed**，原“显示完整元数据”用例改为断言不显示摘要与 API）、`npm run build`；Windows `flutter analyze --no-pub lib test` 无问题，脚本编辑器与来源页相关 **10 项通过**。本轮未改 Rust 与协议；未做实机验证。

### 2026-11-01：v0.5.0 合并与发布集成检查

- 用户授权提交当前功能分支、合并到 main 并发布 v0.5.0；沿用上文对应当前源码的核心/协议/CLI、双端及实机证据，不把未执行验收改记为通过。
- 发布前版本同步测试发现旧夹具漏建 Lua 许可证、Decky source_browser.py 与共享 shiravune-browser.js；只补齐夹具所需文件，不修改生产打包行为。修正后版本同步 **12 项通过**，打包回归 **11 项通过**，`project_version.py --check` 与 `git diff --check` 通过。
- 本轮新增修改仅为上述夹具及应用版本/发行文档。按精简原则核对：未增加限制、重试、超时、状态或兼容路径。双平台完整回归、正式构建与最终包以 v0.5.0 标签 CI 和发行附件核验为准，发布结果记录在[发行检查](../../releases/release-checklist.md)。
- P7 原生交互、实体手柄/软键盘、全新会话及真实游戏安装等原有待验收项仍保留；本轮没有额外部署或操作游戏。

### 2026-11-01：v0.5.0 已正式发布并核验最终附件

- 功能分支已合并、推送 main，注解标签 v0.5.0 固定于合并提交 a20356b7514b73f64cb0aebacb95a95ecae8b3db；标签 CI 41233605892 的 7 个任务全部成功，正式 Release 已公开，中文说明已读回一致。
- 公开四附件的 SHA-256/清单全部匹配；Windows 47 文件、Decky 30 文件的 CRC、白名单、版本、架构、契约/浏览器模块/资源来源、SBOM 和许可核验通过。正式 Windows 便携包隔离启动/正常退出通过，版本 0.5.0+1。详见[发行记录](../../releases/release-checklist.md#v050-发布记录2026-11-01)，证据在 .artifacts/release-v0.5.0/。
- 本轮没有部署最终 Decky 包或操作真实游戏；P7 其余实机/实体输入验收继续保留。重跑依赖审计存在既有 RustSec/npm 公告命中，未修复，详见发行记录，不将构建或包核验通过表述为安全审计通过。

## 2026-11-16：内置 Lua 单文件与订阅源表单重构待实现

- 在 `main@6c83576` 上检查构建拼接、脚本绑定与运行、无状态和快照脚本文档读取、导入事务以及 Windows 和 Decky 编辑入口。记录五个内置来源及旧表格适配器的完整文本长度与 SHA-256，作为重构后的缓存兼容回归基线。
- 新增[重构计划](standalone-lua-form-plan.md)并关联[功能设计](design.md)。采用独立 Lua 和现有 DTO，记录双端具名字段、可选值、持久化兼容、施工顺序及真实 Kagura 文件复制验收。Shiravune 新 ID 的浏览器采集条件已列入计划。
- 补查 `v0.4.0` 的创建白名单及表格调用方后，明确 core 提供通用原语，Lua 保留页面及数据解释。用户确认退役旧表格来源兼容，计划删除 `table.lua` 与 `table_html` / `table` 映射，并验证旧条目退出而其余来源仍可用。Shiravune 的表格解析与现有自定义 Lua 的规则字段继续由对应脚本使用。
- `overengineering-review` 已完成静态计划审阅，结论和依据见计划。已复算摘要并检查本轮文档链接及差异格式。产品代码、自动化测试、线上及 Steam Deck 实机验收均待实施或执行。

### 同日补记：确认本体与 DLC 匹配职责，待实现

- 用户确认用 Steam 动态提供的本体和关联 DLC 名称匹配同一个游戏，在本体的「补丁选择」同时展示本体与 DLC 的补丁。拥有和安装状态不参与筛选。验收样例为《夏日狂想曲：乡间的难忘回忆》与《夏日狂想曲+》。Steam 元数据接口及双端可用性待核实。
- 记录侧会话的 Kagura 国内及 YOZAKURA 抽样结论，并静态核对当前源码。网页 AppID 的提取、纠错及比对交给来源 Lua。计划移除 `identity.rs` 的原始网页 AppID 硬拒绝和 Kagura DLC 硬编码，并处理列表多 URL 当前返回空候选及索引层 AppID 抢先筛选的问题。
- 已将原 ID / 新 ID 匹配、YOZAKURA 正确链接与错链、Shiravune 受控浏览器路径、空内置构建恢复五源纳入[定向验收](standalone-lua-form-plan.md#施工与定向验收)。本轮为文档修订及静态审阅，Steam 接口验证、产品实现、双端构建和实机均待执行。

### 同日补记：确认删除 Shiravune 专用 JS

- 用户确认删除 `shiravune-browser.js` 属于本次交付。计划已明确 `patchmoe.lua` 复用现有 HTTP 路径的站点逻辑，双端宿主在同一会话逐次传输并返回实时字段。删除范围包括加载、打包、宿主来源 ID 分支和旧专用测试夹具。验收覆盖两端空内置构建仅导入 Lua 和规则、实时字段、取消和本人确认状态。
- 通用职责条款已按用户要求写入 [AGENTS.md](../../../AGENTS.md#订阅源脚本与应用宿主的职责)。具体 Shiravune 资源的删除与双端验收仍列为[重构待办](standalone-lua-form-plan.md#shiravune-的浏览器传输)。

### 同日补记：确认 YOZAKURA 详情地址方案

- 已写入用户确认的[详情地址方案](standalone-lua-form-plan.md#yozakura-的详情地址)。静态核对了现有规范化在索引、详情调用、缓存读写和候选生成的调用点。`/?p=150` 和 `/?p=161` 的索引、请求、缓存及候选独立性，以及其它来源的去重与缓存回归均待实施验证。

### 同日施工：单文件嵌入与 YOZAKURA 文章地址

- 五份内置 Lua 从旧构建产物机械落盘，五份的字节数和 SHA-256 均与计划基线一致。构建直接读取映射中的完整 Lua，删除共同片段和 Kagura 拼接片段。旧表格脚本暂按同一方式嵌入，等待退役及通用测试夹具迁移。
- YOZAKURA 随后的有意修改由 Lua 从文章地址选择 `p`，其摘要随之改变。通用页面 URL 规范化保留脚本给出的查询串，历史 v1 索引转换继续使用原有去查询参数语义。回归覆盖文章 150/161 的实际请求、缓存键和候选以及文章 150 的已知错链。
- 此阶段尚未完成旧表格来源退役、双端具名表单、Steam 本体/DLC 关系、网页 AppID 匹配职责调整、Shiravune 通用浏览器传输或双端空内置构建和实机验收。

| 本轮验证范围 | 命令 | 结果 |
| --- | --- | --- |
| WSL Linux 格式与静态分析 | `cargo fmt --all -- --check`；`cargo clippy --locked -p patchhub-core --all-targets -- -D warnings` | 通过 |
| WSL Linux 来源单测 | `cargo test --locked -p patchhub-core --lib sources::` | 115 通过，2 忽略 |
| WSL Linux 来源集成 | `cargo test --locked -p patchhub-core --test builtin_scripts --test builtin_script_migration --test builtin_script_regression --test source_acceptance --test source_matching --test source_update` | 76 通过 |
| 差异检查 | `git diff --check` | 通过 |

首次 WSL 整包单测遇到 root 环境下的安装器失败及两项历史索引转换失败。已修正转换路径并通过来源模块回归，安装器整包测试未在非 root 环境重跑。原生 Windows 未找到 Cargo，未执行 Windows Rust 测试。未触发线上 CI。

过度设计复核沿构建、脚本读取、索引、详情缓存和候选投影检查。直接读取单文件沿用既有摘要与默认规则生成。URL 改动仅区分仍需去除查询串的历史转换和来源页面，不增加规则字段、站点分支或缓存结构。来源续跑地址一并保留原有查询串，例如 Shiravune 的 `?flag=1`。旧表格适配器和 Shiravune 专用 JS 仍待清理。

### 同日施工：退役声明式表格来源

- 删除生产表格 Lua、`table_html` / `table` 构建映射及专用校验。保留 Lua 使用的列配置和表格 ID。普通加载、只读快照和设置写入事务统一过滤旧规则，沿用删除来源的覆盖值清理语义；正常只读访问保留磁盘设置字节，下一次设置写入持久化清理。安装解析仍要求来源存在于有效注册表。
- 旧解析器专项用例随实现移除；通用索引发布、失败保留快照、匹配与验收改用测试专用 Lua。混合设置回归覆盖两个退役 adapter、内置来源与用户 Lua 共存，检查只读和可写打开以及下一次设置写入。
- WSL Linux 上 `cargo test --locked -p patchhub-core --lib sources::` 通过 114 项，忽略 2 项。第一轮六个来源集成目标共 71 项通过。加入只读断言后，`builtin_scripts`、`script_source_import`、`script_source_pipeline`、`script_source_fallback` 共 36 项通过。CLI `cargo test --locked -p patchhub-cli --test script_sources_smoke` 通过 2 项。格式检查、Core Clippy（`--all-targets -- -D warnings`）及差异检查通过。
- 过度设计复核沿设置解码、规则注册、候选展示和安装入口检查。退役沿用现有写入事务与来源覆盖值清理，无单独迁移服务和缓存清理任务。具名表单及其余计划工作仍待施工。

### 同日施工：Windows 与 Decky 具名表单

- 导入、编辑和只读查看共用具名字段。编辑锁定来源 ID，启用状态仍由来源卡片管理。支持多行页面与域名、选填字符串的未设置与显式空串、优先级和列索引的零值。沿用现有导入 RPC、规则校验及错误诊断，失败时保留表单与 Lua 草稿。
- 内置查看提供复制完整 Lua，移除双端界面示例与重复常量。用户指南改为填写字段并从随包脚本或仓库复制源码。
- Windows 原生环境 `flutter --no-version-check analyze --no-pub lib test` 通过，无诊断。脚本表单与 CoreClient 两个测试目标共 5 项通过，其中进程通信测试使用现有本地 Core 二进制。Decky `npm run typecheck`、`npm test`（112 项）、`npm run build` 通过。实体手柄、软键盘、实际发行形态复制导入和双端空内置验收待执行。
- 过度设计复核沿字段回填、输入转换、保存错误和只读复制路径。表单只构造既有 DTO，并沿用现有核心校验和事务。Steam 本体/DLC、网页 AppID 职责和 Shiravune 浏览器改动仍待施工。

### 同日施工：列表补丁保留多个下载项

- 列表匹配按实际下载 URL 归并，同一 URL 仍优先中文行。不同下载 URL 均进入候选，即使共享同一页面和语言。候选身份纳入下载 URL，避免补丁选择列表按 ID 合并不同文件。首次匹配任务和无任务时的索引投影共用该逻辑。
- WSL Linux 的来源单测通过 114 项、忽略 2 项，`source_matching`、`source_acceptance`、`builtin_scripts` 共通过 40 项。格式检查和 Core Clippy（`--all-targets -- -D warnings`）通过。
- 过度设计复核沿索引选择、候选身份和只读投影检查。复用现有选择和安装入口，无额外自动选择机制。
- Steam 元数据核对已定位双端共用的 Core Steam 扫描与 `appcache/appinfo.vdf` 读取，现有解析只请求已安装本体的名称。尚待核实实际缓存中本体到 DLC 的字段与名称覆盖情况，以及缺项时的数据来源。多下载回归使用合成列表，Steam 本体/DLC 同屏实样仍待施工和验收。

### 同日施工：Steam 本体和 DLC 匹配输入

- Windows 本机 Steam `appcache/appinfo.vdf` 实样包含本体 1227890、DLC 1390150 及双方英文名称。本体 `extended.listofdlc` 为整数 1390150。DLC 的 `common.parent` 与 `extended.dlcforappid` 都指向 1227890。[Steam 商店 DLC 页](https://store.steampowered.com/app/1390150/)也标记了本体依赖。
- Windows 与 Decky 的 Core CLI 共用 Steam 扫描。复用已打开的 appinfo 文件读取本体的整数或列表关系，再读取相关 DLC 的显示名称。加入同一游戏的索引与详情查询名称，DLC 不受客户端提示条数限制。缓存输入包含关联 AppID 和名称。扫描不读取 DLC 的拥有或安装状态，也不需要 DLC manifest。
- 本体有 AppID 命中时，可信 Steam 名称的精确列表命中同样进入候选。定向用例先匹配本体，然后在索引不变时加入 DLC 元数据，验证缓存重算及两个下载候选并存。另用独立 appinfo 夹具验证 DLC 记录位于本体之前且没有 DLC manifest 时仍能读取中文名。
- WSL Linux 上 appinfo 单测 17 项、`steam_scan` 6 项、`source_matching` 24 项、`source_acceptance` 11 项以及最终 `localized_game_names` 6 项通过。格式、Core/CLI Clippy（`--all-targets -- -D warnings`）和生成契约检查通过。首次候选回归揭示可信标题命中会被 AppID 命中遮蔽，修正后通过。生成器识别出先前仅因 URL 函数名文档变化产生的漂移，最终 v5 生成物保持一致。
- Steam Deck 上尚未读取实机 appinfo，也未验收真实 Kagura 页面和客户端同屏选择。若本地缓存缺少 DLC 名称，当前只保留关系 ID。Lua 对网页 AppID 的采信与历史 Kagura 特判清理仍待施工。

### 同日施工：Lua 网页 AppID 判断与 Kagura 候选

- API v1 增加可选 `match_appid`，接受网页 ID 和 Steam 查询事实。YOZAKURA 在 Lua 内纠正文章 150 的链接并决定本体或关联 DLC 的 AppID 是否匹配。缺少回调的旧脚本保留同 AppID 正向匹配。索引和候选生成路径允许按名称匹配网页 ID 未获采信的页面。
- 删除 Core 的 Kagura 来源及游戏 AppID 特判。带 Steam DLC 关系时，精确命中的本体和 DLC 详情标题可绑定本体 AppID。使用合成 Kagura HTML 和实际游戏标题验证两个无商店链接的 ZIP 都可生成选择 ID。
- WSL Linux 来源单测 114 项通过、2 项忽略。七个来源集成目标共 75 项通过，包含 YOZAKURA 正确与已知错链两个文章、Kagura 本体/DLC 双候选，以及 Lua 补查和自定义来源。格式、Core/CLI Clippy（`--all-targets -- -D warnings`）及 v5 契约检查通过。
- 过度设计复核沿详情缓存到来源判断及候选验证检查。详情仍保存查询无关事实，AppID 决策每次匹配按需调用 Lua，沿用原任务和缓存。真实页面录制验收、双端实机选择、Shiravune 浏览器传输及独立导入发行形态仍待完成。

### 同日施工：Lua 浏览器请求与 CLI 双向传输

- Lua 运行时新增 `ctx.browser_get` / `ctx.browser_post`，在普通 HTTP 旁调用任务提供的浏览器传输。Core 校验请求与响应 URL，沿用任务取消。
- `serve-task` 复用 stdin 控制流，逐次发送浏览器请求并接收匹配响应或错误。现有事件序列和最终响应保留。取消或 EOF 关闭正在等待的浏览器响应通道。
- WSL Core 来源单测通过 115 项、忽略 2 项，新增测试覆盖 GET 到 POST 的实时字段反馈与域名校验。CLI `script_sources_smoke` 共 3 项通过，包含同一进程 GET 到 POST 再成功发布索引。格式、Core 和 CLI Clippy（`--all-targets -- -D warnings`）通过。
- 目前浏览器传输骨架只有 Core 与 CLI 进程验证，Windows、Decky 与 Shiravune 正式请求均待接入，旧站点 JS 仍在使用。

### 同日施工：Windows 任务内浏览器会话

- Windows `CoreTask` 已接收 CLI 浏览器请求，为每个更新任务复用一个 WebView 会话，并经原进程 stdin 交回响应。取消结束等待，任务收尾释放会话。请求校验页面域名，GET 监控导航并在回传前复核 URL，POST 使用同源请求并拒绝重定向。GET 快照读取 input 的实时值。
- Windows Flutter 静态分析通过，`core_task_test.dart` 20 项通过。新增进程夹具使用自定义来源 ID，验证 GET/POST 在同一任务和会话中往返。实际 WebView 的受控页面及首跳前拦截跨域跳转仍待验证。Shiravune 仍使用旧链路，待 Decky 和 Lua 一并切换后清理。

### 同日施工：Decky 任务内浏览器会话

- Decky 桥接识别 CLI 浏览器请求并经 stdin 回传响应或错误；更新任务按需创建一个不可见的 Steam BrowserView 并在收尾销毁。GET 使用 CDP 拦截文档请求，校验目标和重定向，回传 DOM 的实时 input 值。POST 在同一会话中发送同源请求。
- Windows 宿主环境执行 Decky Python `test_source_service`、`test_bridge`、`test_v5_bridge`，51 项通过。测试覆盖既有服务和桥接回归，Steam BrowserView 实机与新链路的受控页面尚待验收。旧 Shiravune Lua 切换与旧 JS 清理仍待继续。

### 同日施工：Shiravune 切换与旧资源删除

- `patchmoe.lua` 检测请求验证后改用任务内浏览器 GET 与表单 POST。两条路径共享语言表单、字段、补丁行和镜像解析。要求本人确认的页面保留显式状态。
- 删除旧 JS、双端按来源 ID 的浏览器分支、旧站点夹具和打包资源引用。Windows 现有浏览器集成测试换为观察通用会话入口。CLI 旧响应列表参数仍存在，应用更新已走逐次交换。
- WSL Core 四个定向集成目标通过 34 项，包含请求验证到三语言提交、响应匹配和生成 ZIP 选择。CLI 冒烟 3 项通过。格式、Core/CLI Clippy 通过。Windows Flutter 静态分析和 17 项任务测试通过。Decky Python 49 项、打包与版本同步夹具 24 项通过。
- 实际 WebView、Steam BrowserView、取消与本人确认的受控页面验收，以及空内置发行形态与 Steam Deck 实机均待执行。Windows 的导航监听可停止已观察到的跨域导航，跳转请求发出前的拦截仍需补齐。浏览器 GET 的状态当前按完成导航返回 200，真实状态验证仍待补齐。

### 同日施工：Decky 浏览器导航响应状态

- Decky GET 从 CDP 顶层文档响应读取 HTTP 状态，页面加载完成后分开读取实时 DOM。子框架响应不覆盖主文档状态。
- Python 浏览器夹具 2 项通过，覆盖顶层 403 与子框架 200 并存，以及越过来源白名单的重定向在恢复请求前被拒绝。Steam BrowserView 实机与 Windows WebView 对应能力仍待验收。

### 同日验收：WSL 空内置 Core 导入

- 在隔离副本将 sources 和 bundled_scripts 清空，使用 WSL Linux 执行 cargo build --locked -p patchhub-cli。新状态的 list_sources 返回空列表。
- 逐个通过 v5 import_script_source 恢复 patchmoe、kagura-cn、kagura-en、yozakura、hgamer。跨进程重读时五个来源均为 added，规则字段、源码原文和 SHA-256 全部吻合。
- 此项验证覆盖空内置 Core 的构建及普通导入路径。空内置双端发行包、界面粘贴、来源更新与匹配、实际浏览器和 Steam Deck 操作继续待验收。

### 同日施工：移除旧浏览器响应重放契约

- 删除 update_source 的 browser_responses 参数及 CLI 批量重放入口，保留任务内逐次响应通道。重新生成 v5 共享契约并同步 Flutter 内嵌 schema。
- WSL 生成契约检查、CLI 冒烟 3 项、CLI/Protocol Clippy 与格式检查通过。Windows 上 npm run test:contracts 通过，两份 schema 的 SHA-256 一致。
- 冒烟首次运行复用了空内置验收的 Cargo 构建输出。刷新普通构建的 sources.json 输入时间后重新编译，内置脚本只读冒烟恢复通过。后续空内置构建应使用独立目标目录。

### 同日施工：Windows 浏览器导航响应状态

- Windows GET 从当前文档的 PerformanceNavigationTiming.responseStatus 读取状态。状态不可用或导航失败且仍显示成功文档时返回加载错误。
- 已核对当前 WebView Flutter 插件的导航事件仅报告完成、URL 变更和错误。导航请求发出前的白名单拦截仍需原生导航接口，当前 URL 监听只能停止已观察到的跳转。
- Windows 定向 Flutter 静态分析通过。真实 WebView HTTP 状态和跳转拦截还需运行验收。

### 同日验收：Decky 浏览器取消

- 增加浏览器会话取消回归。测试在请求实际进入等待后取消，验证调用只在请求的收尾逻辑结束后返回取消错误。
- Windows 宿主上 Decky Python 浏览器与来源服务测试共 22 项通过。覆盖 Python 会话生命周期，Steam BrowserView 实机关闭仍待验收。
- WSL browser_source_update 扩展覆盖同一 Shiravune 原文按 shiravune-copy 普通导入后的三语言浏览器更新、匹配和 ZIP 选择解析。3 项通过，定向 Clippy 与格式检查通过。传输响应使用夹具。

### 同日验收：原生 Windows 空内置 Core 导入

- 找到仓库隔离工具链 .tools/cargo 与 .tools/rustup。使用独立源码副本与独立 Cargo target，清空来源和脚本映射后在原生 Windows 执行 cargo build --locked -p patchhub-cli。
- 新状态来源列表为空。通过 v5 普通导入恢复五源，逐个跨进程核对规则字段、Lua 字节和 SHA-256，全部一致。结果与 WSL 空内置 Core 相符。构建日志与验证脚本位于 .artifacts/empty-sources-windows。
- Flutter 发行包和界面粘贴后的更新与匹配仍待验证。

### 同日验收：Windows 空内置 Flutter 发行目录

- 隔离副本通过 scripts/build-windows-flutter.ps1 的 Release 预览构建流程生成 Flutter 发行目录和更新清单。首次构建因副本带入现有插件生成目录失败，移走该隔离目录后复用已构建的 Release Core，重新生成 Flutter 插件链接及应用。
- 随包 Core 与隔离 Release Core 的 SHA-256 相同，发行目录中无旧 Shiravune 资源。直接执行随包 Core 验证初始空列表和五源普通导入，跨进程规则、源码和摘要逐一一致。
- 本项覆盖 Windows 发行目录与随包 Core。Flutter 界面粘贴、真实浏览器状态与跨域跳转、Windows 发行 ZIP 及 Steam Deck 仍待验收。

### 同日验收：Decky 空内置发行目录

- 在独立 WSL Cargo target 编译空内置 Release Core 和 Worker。隔离目录中的 Decky 前端通过 npm ci --offline 与 npm run build；补齐副本的品牌图片后打包脚本生成 plugin-output 和 runtime 清单。
- WSL 直接运行 plugin-output/bin/patchhub-core，通过初始空列表、五源普通导入、跨进程规则和源码读回以及 SHA-256 检查。产物无旧 Shiravune JS。
- 覆盖本地发行目录及随包 ELF。Steam Deck 加载、游戏模式剪贴板和控制器以及实际网站更新仍未执行。

### 同日验收：Kagura 真实本体与 DLC 页面

- 原生 Windows 运行忽略标记的定向 live 用例。将 Kagura 国内 Lua 用普通入口导入为 summer-cn-copy，索引入口只设本体与 DLC 两个公开分类。通过来源原文进行索引更新、详情请求和同一个 Steam 本体的匹配。
- 《夏日狂想曲：乡间的难忘回忆》和《夏日狂想曲+》各生成一项绑定本体的候选，分别识别 Base 和 Dlc，均带 5 个镜像。未请求补丁文件。执行日志位于 .artifacts/kagura-summer-live.log。

### 同日实测：Windows Shiravune 更新

- 原生 Windows 使用当前 Release Core 执行 Flutter integration_test/source_browser_test.dart，隔离状态下从来源界面触发更新。应用进入正常任务并返回未完成结果，状态为 source_browser_verification_required。未达到后续定时更新与匹配断言。
- 日志在 .artifacts/windows-browser-live-20261116-155703。测试已补充失败时输出浏览器会话计数和回执。当前浏览器 GET 只等一次加载完成，若验证页之后才导航或更新 DOM，Lua 会收到仍需验证的页面。需要继续验证页面变化与取消路径。

### 同日施工：验证页延迟变化

- Lua 识别浏览器仍显示请求验证时，使用 browser_snapshot 读取当前文档，避免重新导航。双端复用同一会话和实时表单快照。Core 每次读取前以可取消的等待节流。Lua 在验证文案消失后继续解析，年龄声明仍由 Lua 报告。
- 原生 Windows 浏览器 Core 集成 3 项通过，三语言夹具覆盖首次浏览器 GET 返回验证页、下一次快照出现表单。Flutter 定向分析、Decky 浏览器和来源服务 22 项通过。真实站点回归尚待重跑。
- Windows 真实 Shiravune 回归重跑（.artifacts/windows-browser-live-20261116-160044）已越过先前的请求验证状态，但站点返回的下一页没有可识别的语言表单，Lua 报 patchmoe_language_forms_missing。未建立索引，定时更新与匹配未执行。当前证据还无法确定该页是另一种验证状态还是页面结构变更。
- 后续 Windows 实测记录了首次 GET 为 HTTP 200「请稍候…」，随后 SNAPSHOT 曾捕获标题为空且没有表单的中间文档（.artifacts/windows-browser-live-20261116-160258）。宿主现在只回传 document.readyState 为 complete 的快照，其他情况等待导航完成事件。再次实测（.artifacts/windows-browser-live-20261116-160407）确认创建一个浏览器会话，初始验证页后以 source_refresh_failed 结束，仍未发布索引。需要保留浏览器请求错误细节以区分导航切换和站点拒绝。
- Windows 真站重跑通过（.artifacts/windows-browser-live-20261116-160529）。初始 GET 为「请稍候…」，同一会话快照随后出现 3 个语言表单。手动更新与定时更新均完成，共 2 个浏览器会话，索引 166 项。真实数据对 SACRIFICE VILLAINS 匹配得到 publisher_match。上一轮 source_refresh_failed 未复现。

### 2026-11-16：核查重构进度、修正详情键回归并完成 Deck 部署验证

按用户要求核查 `feature/script-source-adapters` 未提交改动与重构计划的对应关系，再补齐剩余验证。计划前四步（单文件 Lua、表格来源退役、双端具名表单、Steam 本体/DLC 与多候选、YOZAKURA 文章地址、Lua 驱动浏览器传输并删除 `shiravune-browser.js`）已在工作区实现；本轮未新增功能代码，只修正一处与合同冲突的旧断言并完成端到端验证。

- **回归发现并修正**：`crates/core/tests/source_data_v2.rs` 的 `schema2_records_round_trip_and_failed_writes_keep_the_last_snapshot` 仍按旧语义断言详情缓存键会丢弃页面查询串。本次重构已改为保留脚本选定的查询串、仅丢片段（`canonical_page_url`），因此同一用例失败。现改为：`#top` 片段不影响键，`?p=150` 与服务页得到不同键。该断言只描述新合同，未改动产品代码。
- **验证环境说明**：Linux 首次以 root 执行时 `installer_host_requires_non_root` 使 3 个目标失败（安装器相关）。这不是代码回归。改用 uid 1000 用户、独立 ext4 target 重跑完整套件后全部通过；未修改产品权限门槛，也未跳过这些用例。

| 范围 | 命令 | 结果 |
| --- | --- | --- |
| Windows Rust 全范围 | `./scripts/cargo.ps1 test --locked -p patchhub-core -p patchhub-protocol -p patchhub-cli --no-fail-fast` | **577 passed / 9 ignored**，全部目标通过 |
| Linux Rust 全范围（非 root，独立 target） | `cargo test --locked --offline -p patchhub-core -p patchhub-protocol -p patchhub-cli --no-fail-fast` | **586 passed / 9 ignored**，全部目标通过；之前 root 失败的 `installer_host_requires_non_root` 用例随身份修正通过 |
| 静态分析与格式 | workspace `clippy --all-targets -- -D warnings`、`cargo fmt --all -- --check`、`git diff --check` | 通过；仅既有增量缓存硬链接提示 |
| 生成契约 | `cargo run -p patchhub-contract-gen -- check` | v5 契约无漂移 |
| Windows 客户端 | `flutter analyze --no-pub lib test`、`flutter test --no-pub` | 分析无问题；**313 passed / 2 skipped** |
| Decky 前端 | `npm test`、`npm run typecheck`、`npm run build:decky`、`npm run package:plugin` | **112 passed**；类型检查、构建与插件打包通过 |
| Decky Python | 真实 Core：`test_source_service test_bridge test_v5_bridge test_source_browser` | **52 passed**（含浏览器导航状态、跨域重定向与取消） |
| 打包/版本/SBOM | `scripts/test_package_artifacts.py`、`scripts/test_project_version.py`、`scripts/build-sbom.py`、`package-artifacts.py --platform decky` | 各 12 项通过；SBOM 438 组件；Decky ZIP 生成成功 |

#### Deck 部署与实机验证（按 decky-deploy-verify 技能）

- 部署前核对 Devkit 当前配对（设备/登录/密钥路径）、本轮 `known_hosts`（ED25519 指纹 `SHA256:1eQWToCx6mKr5lz/YPXgwit390H7XTkWcpR56L0mJx8`，与本次配对连接一致）、`plugin_loader` active、插件实例 1、51 条任务全部终态、0 活动任务。插件目录为 root 所有，因此走 Loader 本地 ZIP 安装，未裸拷文件或结束进程。
- 冻结并经 Loader 安装的 Decky ZIP：**7,648,052 字节**，SHA-256 `064bd160dd6652766f835dab97e2d076957304109c73a7f08e19290413e5203d`；Loader 事件回执的名称/版本/请求 ID/哈希/类型（REINSTALL）逐一核对。正式目录 **26 个文件**（插件 25 + SBOM）与本地清单逐文件哈希一致，core/worker 为可执行 ELF；`dist/index.js` **153,263 字节**、SHA-256 `34956845259e1a5f60f77b0d8a98032a28156f1ef25412ab5c23c69b62d188ab`，与本地构建、HTTP 字节一致；实例保持 1，`plugin_loader` active。
- 真实 RPC：五个内置来源 `get_script_source` 的 SHA-256 与仓库 Lua 逐字一致，`adapter=lua`、API 1，`origin=builtin`；`list_sources` 只返回五源。
- 真实网站更新：`update_source('patchmoe')` 经隐藏浏览器会话完成，**166 条**、`source_refreshed`、revision 5。第一次尝试返回 `source_refresh_failed` 且未发布空索引（进度文件 `pending=[首页]`、0 条目），随后重试成功；这与既有「失败不发布、保留旧索引」语义一致，未放宽任何门槛。调度同时触发的 YOZAKURA 更新以 `source_refreshed` revision 1 结束。
- 浏览器传输诊断：用临时诊断来源（验证后 `remove_source` 删除）确认设备上 `ctx.browser_get` 返回 HTTP 200 / 30,854 字节 / 3 个语言表单，`ctx.browser_form` 返回 HTTP 200 / 30,079 字节 / 120 行补丁表，Lua 浏览器分支单独执行得到 166 条且 `complete=true`。据此确认首次失败来自站点侧的首次请求状态，而非传输或脚本回归。
- 站点侧现状：`kagura-en` 更新得到 `source_offline_cached`，匹配诊断包含 `source_http_403` 与网络错误；沿用旧缓存而非清空，属真实站点条件。
- 界面：真实 QAM 的 Decky 插件列表、全屏「管理订阅源」、来源卡片分组与新的具名字段导入表单（来源 ID、规则名称、角色、仅发现、安装布局、启用、起始页面、页面域名、下载域名、起始 URL 等，滚动高度 2,713 CSS px）均截图检查，无横向溢出。
- 证据保存在忽略目录 `.artifacts/script-source-adapters-lua-20261116/`（baseline/sources/update/browser-probe/install JSON、QAM 与全屏截图、`known_hosts`）。远端唯一暂存目录已删除，SSH 隧道、侧栏与草稿已关闭，未下载或安装任何游戏补丁，未修改其他插件。

#### 仍待实际验收

空内置发行形态与 Windows 原生界面导入已在本轮补齐（见下节）；按用户明确指示，实体手柄/软键盘/剪贴板输入、真实游戏补丁安装与生效不再列入本轮验收。剩余仅 Windows 原生窗口的取消后重试等交互细节可在日常使用中顺带确认，不影响本轮结论。

### 2026-11-16：空内置发行形态与 Windows 原生界面导入验收

按用户“完成剩下的验收”并排除手柄/软键盘/剪贴板与真实补丁安装后，本轮只做两件事：空内置构建仅凭仓库 Lua 与规则恢复五个来源，以及 Windows 原生窗口中的真实导入/取消/重启。

- 隔离副本 `.artifacts/empty-sources-current/` 把 `crates/core/resources/sources.json` 置为 `{"schema_version":2,"bundled_scripts":{},"sources":[]}`，分别构建 Windows debug 核心与 Linux Release core/worker；Windows 侧首次 `list_sources` 返回 `[]`，确认没有任何随包规则或脚本。
- 新增 [empty_builtin_import_test.dart](../../../apps/windows-flutter/test/empty_builtin_import_test.dart)（`PATCHHUB_EMPTY_CORE` 指定空内置核心）：
  - 表单用例把真实 `ScriptSourceEditor` 挂在对话框里，逐项填写来源 ID、名称、仅发现、优先级、起始页面、页面域名、下载域名与 Lua 后点“保存并导入”；五源全部保存成功，`get_script_source` 回读的每个已填字段与源码均与仓库一致；未设环境变量时跳过。
  - 真实网络用例用同一空内置核心经普通导入入口恢复五源，然后 `kagura-cn` **474** 条、`kagura-en` **230** 条、`yozakura` **5** 条均 `source_refreshed`；把 `kagura-cn` 删除后以新 ID `kagura-cn-copy` 导入同一份规则与 Lua，索引条数同为 **474** 且状态码一致；`scan` + `match_games` 正常返回。
- 新增 [script_import_acceptance_test.dart](../../../apps/windows-flutter/integration_test/script_import_acceptance_test.dart)：真实 Windows 窗口打开“全局来源”，点击“导入脚本来源”，填写字段与 Lua 后保存，界面出现新来源卡片，回读源码一致；随后用新客户端（等同重启）确认该来源与源码仍在。证据在忽略目录 `.artifacts/native-import-20261116/`。
- Deck 侧把空内置插件（ZIP 7,637,909 字节，SHA-256 `4417d253…4f1af9`）经 Loader 安装，`list_sources` 为 0 条；通过普通导入 RPC 用仓库规则与 Lua 恢复五源（`origin=added`，五个 SHA-256 与仓库逐字一致），真实 `patchmoe` 更新走隐藏浏览器完成 **166 条**，`kagura-cn` 与原样副本各 **474 条**。完成后用 `remove_source` 清掉这六个用户来源，再用正式 ZIP（`064bd160…`）重装，五源恢复为 `origin=builtin`、SHA 不变，实例仍为 1；远端暂存目录与 SSH 隧道已清理。

#### 本轮未通过/受限项（真实记录）

- Deck 上 `kagura-en` 刷新返回 `source_offline_cached`（站点 403/网络错误），因此“发行商覆盖完整”这一既有补查门控未满足，HGamer 按游戏补查在空内置状态下没有产生候选；同一网络下 Windows 侧 `kagura-en` 刷新成功（230 条）。该补查路径此前已在完整刷新状态与离线回归中通过，本轮不把它记为空内置验收通过项。

验证汇总：Windows Flutter 全量 **313 passed / 4 skipped**（两条新用例在未提供环境变量时跳过；提供后 `empty_builtin_import_test.dart` 2 项 1 分 35 秒通过），`flutter analyze lib test integration_test` 无问题；原生集成用例 1 项通过。Rust 与 Decky 代码本轮未改动，沿用前一轮 577/586 与 112/52 的记录。

### 2026-11-16：确认关联 DLC 匹配归类与本地已安装 DLC 状态检测方案（待实现）

- 按用户在侧会话确认的设计方案，更新[重构计划](standalone-lua-form-plan.md)与[功能设计](design.md)，明确以下两项核心设计决策：
  1. **保留 `appinfo.vdf` 的全量关联 DLC 发现能力，并用匹配结果代替标题关键词臆测**：继续从 `appcache/appinfo.vdf` 的 `extended.listofdlc` 获取本体关联的所有 DLC（不论本地是否已安装）及其 `appid` 与多语言名称（如 `1390150` → `夏日狂想曲+`），未安装的关联 DLC 依然参与补丁搜索并展示在候选列表中。当补丁候选通过匹配关联 DLC 的名称或 AppID 命中时，直接判定为 `variant = dlc`，并自动绑定对应 DLC 的 AppID（`requires_dlc = [matched_dlc.appid]`）；原先基于 `+`、`dlc`、`plus` 等标题关键词的 `variant` 推断仅在未命中已知 DLC 时作为兜底。
  2. **新增从 `appmanifest_<appid>.acf` 检测本地已安装 DLC 状态的能力与适用条件展示更新**：在 `steam::scan` 解析游戏本体的 `steamapps/appmanifest_<appid>.acf` 时，顺带读取 `AppState.InstalledDepots` 下各 depot 的 `dlcappid`（及 `InstalledDLC`）以识别本地已实际勾选安装的关联 DLC。本地安装状态仅用于双端前端“适用条件”展示，不筛除候选或阻断安装：已检测到安装时展示 `需要 DLC <名称> (<appid>)（已安装）`（如 `需要 DLC 夏日狂想曲+ (1390150)（已安装）` 或无名称时 `需要 DLC 1390150（已安装）`），不再显示“（拥有及安装状态待确认）”；未检测到安装时保留候选展示，并明确标注 `需要 DLC <名称> (<appid>)（未检测到安装）` 提醒用户核对。
- **静态过度设计审阅结论**：方案复用既有 `appinfo.vdf` 与 `steam::scan` 已解析的 `appmanifest_<appid>.acf` 路径，无额外磁盘 I/O 或外部接口；`variant = dlc` 与 `requires_dlc` 直接由命中关联 DLC 名称/AppID 的事实派生，替代硬编码特判与纯关键词猜测；未安装状态仅作前端提示而不改变匹配筛选与安装许可边界，未发现过度设计项。
- **当前状态**：本轮仅更新设计与计划文档，**未修改任何产品或测试代码**；相关 Rust 核心解析/匹配改造、双端前端适配及定向验证均**待执行**。

### 2026-11-16：完成关联 DLC 匹配归类、本地已安装 DLC 检测与双端适用条件展示实现

- **Core（Steam 扫描与契约）**：
  - [steam.rs](../../../crates/core/src/steam.rs)：`GameInstall` 取消 `related_dlc` 的 `#[serde(skip)]` 并改为 `#[serde(default)]`，新增 `#[serde(default)] pub installed_dlc: Vec<u32>`；`SteamDlc` 增加 `ts_rs::TS` 派生。`parse_manifest` 新增 `parse_installed_dlc`，在解析本体 `appmanifest_<appid>.acf` 时顺带提取 `AppState.InstalledDepots.*.dlcappid` 与 `AppState.InstalledDLC` 中的有效 DLC AppID（排序去重并排除 `0` 与本体 `appid`）。
  - 重新运行 `patchhub-contract-gen generate` 同步生成 [v5.schema.json](../../../packages/contracts/generated/v5.schema.json)、[protocol.ts](../../../packages/contracts/generated/protocol.ts)、[protocol.py](../../../packages/contracts/generated/protocol.py) 与 [protocol-v5.schema.json](../../../apps/windows-flutter/assets/protocol-v5.schema.json)，并在 [packages/ui/src/index.ts](../../../packages/ui/src/index.ts) 导出 `GameInstall`。
- **Core（DLC 归类与绑定）**：
  - [identity.rs](../../../crates/core/src/sources/identity.rs)：`build_candidates_with_download_group` 新增 `matched_dlc_for_candidate`，优先按关联 DLC 的 AppID 或名称匹配（且排除已命中本体名称的情况）判定 `variant = Variant::Dlc` 与 `requires_dlc = Some(vec![matched_dlc.appid])`，未命中已知关联 DLC 时回退到 `identity::variant` 关键词判断；已绑定 `requires_dlc` 时不再仅因 `variant == Dlc` 触发 `dlc_conditions_unknown`。
  - [matching.rs](../../../crates/core/src/sources/matching.rs)、[adapters/mod.rs](../../../crates/core/src/sources/adapters/mod.rs) 与 [registry.rs](../../../crates/core/src/sources/registry.rs)：`select_entries`、`match_entry_rows`、`candidate_from_index_match` 与详情/补查路径同步传递并识别关联 DLC AppID/名称，生成对应 `variant = Dlc`、`requires_dlc` 与 `candidate_id`。
- **双端前端（适用条件展示）**：
  - Decky（[discovery.ts](../../../apps/decky/src/discovery.ts)、[index.tsx](../../../apps/decky/src/index.tsx)）与 Windows（[library_presentation.dart](../../../apps/windows-flutter/lib/presentation/library_presentation.dart)、[patch_management_page.dart](../../../apps/windows-flutter/lib/pages/patch_management_page.dart)）的 `candidateConditions` 结合 `game.related_dlc` 与 `game.installed_dlc`，将 `requires_dlc` 格式化为 `需要 DLC <名称> (<appid>)（已安装）` 或 `需要 DLC <名称> (<appid>)（未检测到安装）`（未知名称时退化为 `<appid>`），不筛除候选或阻断安装。
- **已执行定向验证**：
  - `./scripts/cargo.ps1 fmt --all -- --check` 与 `./scripts/cargo.ps1 clippy --locked -p patchhub-core -p patchhub-protocol -p patchhub-contract-gen --all-targets '--' '-D' 'warnings'`：通过。
  - `./scripts/cargo.ps1 test --locked -p patchhub-core --test source_matching`：**26 passed**（含新增 `matched_related_dlc_binds_variant_dlc_and_requires_dlc_with_keyword_fallback`）。
  - `./scripts/cargo.ps1 test --locked -p patchhub-core --test localized_game_names scan_extracts_installed_dlc_from_installed_depots_and_installed_dlc_sections`：**1 passed**。
  - `./scripts/cargo.ps1 run --locked -p patchhub-contract-gen -- check` 与 `npm run test:contracts`：通过。
  - `npm run typecheck` 与 `npm test -w apps/decky`：**112 passed**（含 `discovery.test.ts` 新增用例）。
  - `flutter test --no-pub test/library_presentation_test.dart`：**10 passed**（含 `candidateConditions` 名称与已安装/未检测到安装用例）。
  - 实机与真实 Steam 库界面展示：待验收。
# 2026-12-06：Kagura 海外年龄确认自动化

- 用户要求 Kagura 海外来源在无感更新和单游戏查询中由 Lua 自动完成年龄确认。本轮沿用既有来源任务浏览器通道，Lua 指定 Yes 按钮并等待确认页结束；Windows WebView 与 Decky BrowserView 提供通用 `CLICK` 请求，整库与单游戏匹配任务也可接收浏览器请求。现有 `fix-plan.md` 已同步用户修订。
- 已在公开站点的页面中确认 Age Gate 表单为 `form.age-gate__form`，Yes 按钮为 `button.age-gate__submit--yes`。官方 Age Gate 3.7.3 代码显示按钮点击会触发站点 JavaScript 请求并在浏览器内保存确认结果，因此 Lua 调用通用点击请求并在同一会话继续读取页面。
- Rust `browser_source_update` 7 项通过，包含来源目录和单游戏详情的年龄确认链路；Decky 浏览器、来源任务与桥接 43 项通过；Windows `core_task_test.dart` 21 项通过；相关 Dart 静态分析通过。Windows 原生集成探针两次在 Flutter 调试连接建立前退出，真实站点的新版自动确认链路尚未验收。
- 代码待最终复核与提交，现有本地分支为 `fix/kagura-age-gate`。
- 范围复核：`patchmoe.lua` 的 Lua 表单提交用于语言切换；其年龄页分支只报告 `source_age_verification_required`，没有提交年龄确认。Kagura 站点年龄确认由页面 JavaScript 写入浏览器 Cookie，因此现有 `browser_form` 无法替代浏览器中的按钮提交。保留 Lua 发起的通用 `CLICK` 和匹配任务浏览器传输；未增加站点专用宿主处理。
- 复核后 `./scripts/cargo.ps1 fmt --all -- --check`、Core/CLI Clippy `-D warnings`、Core 浏览器来源测试 7 项、CLI 浏览器往返 1 项、Decky 后端 43 项均通过。Windows `core_task_test.dart` 新增的两个匹配任务测试通过；全文件 20 项通过、1 项既有 `terminal_nonzero` 测试在本轮运行中收到子进程退出码 `-1073741816` 而非预期 `7`，需另行确认环境原因。

## 2026-12-06：先提交通用能力，再接入两个来源

- 通用浏览器点击和匹配任务浏览器通道已独立提交为 `aaf608b`。提交前重跑 CLI 浏览器往返通过。
- Patchmoe 公开入口在新会话返回年龄页，正向选择是 `.agecheck a[href="?flag=1"]`。使用隔离 Cookie 请求确认链接得到 302 回首页，同一会话的首页随后返回语言表单。
- 精简审阅与调整：Patchmoe 确认控件为普通链接，已移除对 `ctx.browser_click` 的依赖，改为识别 `.agecheck a[href="?flag=1"]` 后直接调用既有 `ctx.browser_get` 导航确认（仅尝试一次，避免重复提交死循环），随后沿用原有三语言查询；Kagura 海外保留通用 `CLICK` 路径。`./scripts/cargo.ps1 test --locked -p patchhub-core --test browser_source_update` 8 项全部通过。
- Kagura 海外核实：直接 `curl` 与内置浏览器访问 `https://www.kaguragames.com/patch/` 均返回 HTTP 403 / Cloudflare 安全验证（已按规范停止，未绕过），印证匹配任务开放浏览器通道确有必要；结合 Age Gate 3.7.3 JavaScript 模式（拦截提交并通过 REST/JS 写入 Cookie、原地撤除遮罩），保留通用 `CLICK` 仍比在 Lua 硬拼内部接口更稳妥，真实站点实机链路待在用户环境验收。

# 2026-12-06：Kagura 年龄确认识别修正与真实链路验收

- 真实站点观察（Edge 158 + CDP，系统中文环境；只观察站点既有行为，不绕过任何验证）：
  - 直连 `https://www.kaguragames.com/patch/` 返回 `HTTP 403` + `Cf-Mitigated: challenge`，页面为 `<title>请稍候…</title>` 与「正在进行安全验证」；真实 Chromium 前台约 5 秒自动通过安全检查，无需人工点击。
  - 通过后标题为 `Age Verification - Kagura Games`，服务端渲染 `form.age-gate__form`（`method=post`、无 `action`），隐藏字段为 `age_gate[age]`（加密值）、`age_gate[nonce]`、`_wp_http_referer`、`age_gate[lang]`、`age_gate[confirm]`，另勾选 `age_gate[remember]=1`；Yes 为 `<button type="submit" class="age-gate__submit age-gate__submit--yes">`。站点加载 `age-gate` 3.7.3 的 `all.js`/`age-gate.js`，与插件源码一致。
  - 点击 Yes：插件 JS 先 `preventDefault`，再向 `https://www.kaguragames.com/wp-json/age-gate/v3/check?...` 发 XHR **GET**，响应 `200` 后写入 `age_gate=18` Cookie 并**原地撤除遮罩**；URL 不变、无整页导航或表单提交，遮罩约 0.65 秒后消失，点击瞬间的同步快照仍是含遮罩的旧 DOM。
  - 页面始终在 `<template id="tmpl-age-gate">` 内保留同一套遮罩与按钮标记；确认后 DOM 只剩模板副本。
  - Patchmoe 复核：新会话访问 `https://www.patch.moe/` 返回 `.agecheck` 年龄页（`<a href="?flag=1">YES</a>`），导航到 `?flag=1` 直接得到首页与三语言表单（`action="/"`、`method=post`、隐藏 `lang`）；浏览器内 POST `lang=en|cn|tw` 均返回 `200` 与对应语言列表，无 Cloudflare 挑战、无重定向。
- 修正 `kagura-en.lua` 识别缺陷：原判断是「年龄文案 + 任意 `form.age-gate__form`」，而 Rust 侧 `scraper` 会遍历 `<template>` 内部节点，因此确认成功后和已确认的详情页都会被继续判成年龄页。实测后果是更新在 `CLICK` 后无限快照不结束、单游戏匹配对无遮罩详情页发起点击并因目标不存在失败。现改为只认页面实际渲染的遮罩 `body > .age-gate__wrapper`（模板副本不计），并补上中文挑战页 `<title>请稍候`；Cloudflare 分支仍只在不需要人工操作时继续等待。
- 判断可用性用真实快照验证：受限页（`body > .age-gate__wrapper` = 1）判为受限；点击后的确认快照与已确认详情页（仅模板副本，`body > .age-gate__wrapper` = 0）不再受限；旧判断对后两者仍返回受限。
- 回归测试：`browser_source_update.rs` 的 Kagura 夹具改为真实结构（`body > .age-gate__wrapper` 遮罩 + `tmpl-age-gate` 模板副本）。把 Lua 临时回退为旧判断后 `kagura_overseas_submits_age_gate_before_reading_the_index` 与 `kagura_overseas_submits_age_gate_during_one_game_match` 失败；改回新判断后 8 项全部通过。
- Windows 原生集成验收（`flutter test integration_test/source_browser_test.dart -d windows`，真实 WebView2 + 真实站点）：新增 Kagura 用例后两条用例通过。Kagura 实机顺序为 `GET /patch/ 403` → 多次 `SNAPSHOT`（Cloudflare 等待）→ `SNAPSHOT 200`（年龄页）→ `CLICK 200` → `SNAPSHOT 200`（遮罩撤除）→ 目录 12 页分页 → 单游戏 `rematch_game` 抓取 `/product/imperial-knights-patch/`。目录 `complete=true`、232 条；匹配记录 `detail_pages` 非空、无 `source_browser_*`/`source_http_*` 诊断，状态 `detail_incomplete` 属既有身份判定范围（该站产品页不含 Steam AppID 链接）。
- 其他验证：`./scripts/cargo.ps1 fmt --all -- --check` 通过；`clippy -p patchhub-core -p patchhub-cli --all-targets -D warnings` 通过；`browser_source_update` 8 项通过；`script_sources_smoke` 3 项通过。Decky 后端本轮未改 Python，未重跑（当前 Windows 与 WSL 环境均无 pytest）。
- 待办：等用户确认后再按 Lua/测试/文档拆分本地提交；Decky 实机链路仍按原计划「WSL 已验证，待实机终验」。
