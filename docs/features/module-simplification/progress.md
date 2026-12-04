# 模块复杂度精简施工记录

设计文档：[design.md](design.md)。当前状态：待实现。

## 阶段进度

- [ ] P1：CLI 强类型分发与死代码清理
- [ ] P2：移除生产期手写 JSON Schema 运行时校验
- [ ] P3：`crates/core/src/installer` 编排收敛与测试归位
- [ ] P4：`crates/core/src/sources` 去冗余与目录清理原语统一
- [ ] P5：双宿主重复基础设施收敛（`app_update` 下沉 + `remote_server` 瘦身）
- [ ] P6：Decky 状态同步瘦身与巨型前端单文件拆分

## 2026-12-05

- 完成全仓静态审阅（基线 `d797be49`）与 `design.md` 定稿，确认删除 `roots.len() > 32`、彻底退场 v1 迁移、将 `CookieJar` 切换为 `reqwest` 内置 `cookies`。
- 状态：待实现，尚未执行代码改动与验证。