# HGamer 补查顺序施工记录

## 2026-12-06

- 状态：待实现，设计待确认。分支 `fix/hgamer-fallback-order`，基于含 Kagura 海外验证修复的 `c470d81`。
- 已核对 `match_one`、`rematch_source`、`decide_fallback`、结果归并及缓存复用。现有定向测试已确认缺索引和部分覆盖时 HGamer 请求数为零。
- 已登记 [设计方案](design.md)。过度设计复核采用现有按游戏同步流程和缓存，移除完整索引对补查的硬门槛，普通源失败仍参与最终状态判定。
- 本项尚未进入代码施工或运行新方案的回归测试。
- 用户修订展示规则。普通源有失败时，HGamer 成功查完且无匹配也显示「无补丁」，普通源失败保留为诊断。已同步设计状态表、实施步骤和验收用例。修订后的设计待确认，代码待实现。
- 用户进一步统一展示规则。HGamer 补查结束后没有匹配就显示「无补丁」，含 HGamer 查询失败。已同步结果表、流程图和验收标准。代码待实现。
- 用户已确认开始施工。按现有设计在 `fix/hgamer-fallback-order` 实施，沿用 Core 的来源调度与缓存。
- Core 已移除索引完整度对 HGamer 的拦截。来源回填优先处理目标源，再按需补齐其他普通源。已调整终态投影、旧记录重算及当前索引修订校验，待运行定向回归。
- 已统一发现结果与安装候选投影。新增离线请求轨迹、旧 `NotQueried` 重算、索引发布、设置变更及取消回归，并更新依赖旧拦截行为的测试。Windows 首轮全量 Core 单测在沙箱的 junction 用例失败，改用沙箱外复测。来源脚本和流程回归已完成首轮检查，修订旧请求数断言后复跑。
- 沙箱外 junction 用例恢复通过。全量 Core 单测发现已命中普通源的未分类变体需要继续支持手动安装，已保留此路径。WSL 首轮发现 HGamer 搜索 URL 对空格使用 `+`，已修正请求轨迹断言。

### 最终验证

| 环境 | 命令 | 结果 |
| --- | --- | --- |
| Windows | `cargo test --offline --locked --quiet -p patchhub-core -p patchhub-cli --lib --bins --test source_matching --test source_acceptance --test source_data_v2 --test source_update --test source_snapshot --test script_source_pipeline --test script_source_fallback --test builtin_script_regression --test browser_source_update --test projection_smoke` | 518 通过，5 个既有忽略项。 |
| WSL Ubuntu（非 root） | `cargo test --offline --locked --jobs 6 --quiet -p patchhub-core --test source_matching --test source_acceptance --test source_update --test source_data_v2 --test script_source_fallback` | 80 通过。 |
| WSL Ubuntu（非 root） | `cargo test --offline --locked --jobs 6 --quiet -p patchhub-cli scan_reads_the_persisted_match_summary` | 1 通过。 |
| Windows | `cargo fmt --all -- --check` | 通过。 |
| Windows | `cargo clippy --offline --locked --quiet -p patchhub-core -p patchhub-cli --all-targets -- -D warnings` | 通过。 |

离线请求轨迹覆盖普通源失败后另一普通源命中、全部普通源处理结束后补查、HGamer 查询失败投影、缓存复用、任务取消和并发设置或索引变更。Windows 和 WSL 均通过定向验收。实站请求与 Steam Deck 实机本轮未执行。

代码提交 `4d68da3`。
