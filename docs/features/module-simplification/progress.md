# 模块复杂度精简施工记录

设计文档：[design.md](design.md)。当前状态：P1–P3 已完成，P4 实施中，P5–P6 待完成。

## 阶段进度

- [x] P1：CLI 强类型分发与死代码清理
- [x] P2：移除生产期手写 JSON Schema 运行时校验
- [x] P3：`crates/core/src/installer` 编排收敛与测试归位
- [ ] P4：`crates/core/src/sources` 去冗余与目录清理原语统一
- [ ] P5：双宿主重复基础设施收敛（`app_update` 下沉 + `remote_server` 瘦身）
- [ ] P6：Decky 状态同步瘦身与巨型前端单文件拆分

## 2026-12-05

- 完成全仓静态审阅（基线 `d797be49`）与 `design.md` 定稿，确认删除 `roots.len() > 32`、彻底退场 v1 迁移、将 `CookieJar` 切换为 `reqwest` 内置 `cookies`。
- 状态：待实现，尚未执行代码改动与验证。

### P1 CLI 强类型分发已验收

- 代码提交 `f0cc293`。CLI 直接分发 `RequestParams`，`serve` 和 `serve-task` 各解码一次。删除扁平 `Params`、二次 JSON 拆包、重复方法和必填字段检查、不可达 `apply` 以及 CLI 层的 32 个根目录上限。命令行参数在边界校验。协议和 Core 各自的根目录约束仍适用。
- 完整 diff 审阅通过。核对了启动期 `get_capabilities`、流式事件和取消、安装器及路径边界。两文件增加 762 行、删除 831 行，净减 69 行，其中生产代码净减 96 行，测试净增 27 行。
- Windows 通过 `./scripts/cargo.ps1 fmt --all -- --check`、`./scripts/cargo.ps1 clippy --offline --locked -p patchhub-cli --all-targets '--' '-D' 'warnings'`。使用仓库隔离工具链运行 `.tools/cargo/bin/cargo.exe test --offline --locked -p patchhub-cli`，53 项单测和 6 项进程集成测试全部通过。
- Ubuntu WSL 使用非 root 的 ext4 工作副本，核对两份变更文件 SHA-256 与 Windows 工作区一致。通过 `cargo fmt --all -- --check`、`cargo clippy --offline --locked -p patchhub-cli --all-targets -- -D warnings`、`cargo test --offline --locked -p patchhub-cli`，53 项单测和 6 项进程集成测试全部通过。WSL 已验证，待实机终验。
- Windows `./scripts/cargo.ps1 run --offline --locked -p patchhub-cli '--' get_capabilities` 与 WSL `cargo run --offline --locked -p patchhub-cli -- get_capabilities` 均返回协议 v5 和全部 28 个方法。双端命令行探针覆盖 33 个根目录、8 项参数错误、`update_source --name-hint` 对重匹配 `input_key` 的影响。`git diff --check` 通过。

### P2 范围确认

- 静态核对发现 Decky 正式包复制的生成版 `protocol.py` 另含一份完整 `SCHEMA`。Windows 无头探针、集成测试与 CI 仍引用旧资源路径。
- 用户确认将契约生成器及生成的 Python 常量模块、Windows 旧资源及其直接调用方、相关打包清单和契约回归纳入 P2。已更新设计清单，P2 代码与验收待实施。
- 用户补充确认 `core_task.dart` 的终态错误回执判断纳入 P2，复用轻量错误信封校验。

### P2 双宿主 Schema 退场已验收

- 代码提交 `8bfc408`。双宿主采用轻量 IPC 信封校验，保留启动握手、事件序列、取消和终态语义。生成版 `protocol.py` 移除 `SCHEMA` 与 `RESULT_TYPES`，从 63,297 字节降至 1,839 字节。Windows 删除 4,650 行重复 Schema 资产。双端完整契约回归直接读取仓库 Schema，测试辅助代码留在测试目录。
- 完整 diff 审阅通过，已核对最终提交的 36 个路径与验收源码。净减 4,405 行（增加 828、删除 5,233），其中生产代码与配置净减 330 行，测试与探针净增 577 行，资产和生成物净减 4,652 行。双端生成器检查通过，唯一有变化的生成物是 `protocol.py`。

| 验收 | 实跑命令与结果 |
| --- | --- |
| Rust 与生成物 | Windows 通过 `./scripts/cargo.ps1 run --offline --locked -p patchhub-contract-gen '--' generate`。双端通过 `cargo run --offline --locked -p patchhub-contract-gen -- check`、`cargo fmt --all -- --check`、`cargo clippy --offline --locked -p patchhub-protocol -p patchhub-contract-gen --all-targets -- -D warnings` 和 `cargo test --offline --locked -p patchhub-protocol -p patchhub-cli`，各 64 项测试通过。Windows 使用仓库 Cargo 脚本，WSL 使用非 root ext4 副本。双端真实 Core JSONL `get_capabilities` 和 `scan` 冒烟通过。 |
| Decky WSL | `python -m pytest apps/decky/backend -q` 使用本轮 Linux Core，147 项测试和 264 个子用例通过。`npm run typecheck -w @patchhub/decky` 和 `npm test -w @patchhub/decky` 通过，前端 129 项测试通过。WSL 已验证，待实机终验。 |
| Flutter Windows | `flutter analyze --no-pub` 通过。`flutter test --no-pub` 在正常 Windows 子进程权限下 377 项通过、4 项条件跳过。沙箱中的 `terminal_nonzero` 失败在独立基线副本同样复现，正式重跑通过。 |
| Windows 原生 | 隔离副本执行 `flutter test integration_test/p2_startup_smoke_test.dart -d windows --no-pub --dart-define=PATCHHUB_SMOKE_CORE=<本轮 release Core>`，1 项通过，真实握手返回协议 v5 和 28 个方法，合成库扫描成功，Flutter 资产清单无 Schema。旧 `script_import_acceptance_test.dart` 原生导入测试等待后终止。`dart run tool/core_probe.dart` 遇到 Dart VM 无法加载已有 `dart:ui` 依赖。 |
| 打包 | `python scripts/test_package_artifacts.py` 双端各 12 项通过。Windows `./scripts/build-windows-flutter.ps1 -SkipRust -ProtocolTestsOnly` 通过并完成 142 项 wire 契约测试和 release 构建。WSL `npm run package:plugin -w @patchhub/decky` 通过。分别运行 `scripts/package-artifacts.py --platform windows` 与 `--platform decky` 并核对实际 ZIP，Windows 50 个条目、Decky 30 个条目，均无 Schema 资源。Decky 包内 `protocol.py` 与生成源码 SHA-256 一致。 |

### P3 安装编排与测试归位

- 核对分支 `feature/module-simplification` 的 `f19a541` 基线及工作区已有改动。ZIP 与 EXE 共用请求占用、绑定、重放、归档获取及终态回写，格式各自负责解析与提取。保留两种格式已有的取消判定和错误码，游戏写锁持有到终态回写完成。
- `install.rs` 尾部内联的是约 65 行绑定与历史兼容测试。原 `src/install_tests.rs` 已独立保存其余安装回归。本轮将两处测试归位至 `crates/core/tests/install/`，继续以单元测试编译以访问私有安装状态，测试内容未变。
- 代码提交 `125c003`。独立静态复核覆盖 ZIP/EXE 的请求重放、取消、错误和目录写入边界。`git diff --check` 通过。
- Windows 和非 root Ubuntu WSL 均通过 `cargo fmt --all -- --check`、`cargo clippy --offline --locked -p patchhub-core --all-targets -- -D warnings` 和 `cargo test --offline --locked -p patchhub-core`。Windows 539 项通过、10 项跳过，WSL 549 项通过、10 项跳过。Windows 初次沙箱运行的目录链接夹具因权限失败，在正常权限下完整重跑通过。WSL 已验证，待实机终验。

### P4 来源与目录原语

- 开始收敛目录遍历、退场 v1 迁移、替换 URL 和 HTTP Cookie 实现。候选构建、文本解析、发布索引匹配、详情解析和补查决策正在按职责归位。
