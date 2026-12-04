# 模块复杂度精简施工记录

设计文档：[design.md](design.md)。当前状态：P1 已完成，P2–P6 待实施。

## 阶段进度

- [x] P1：CLI 强类型分发与死代码清理
- [ ] P2：移除生产期手写 JSON Schema 运行时校验
- [ ] P3：`crates/core/src/installer` 编排收敛与测试归位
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
