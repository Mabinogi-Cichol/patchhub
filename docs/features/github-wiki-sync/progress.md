# GitHub Wiki 建设与 CI 自动同步施工记录

当前状态：**阶段 1～2 已完成，待合并推送并验收线上 GitHub CI 与 Wiki 同步**。

## 2026-12-20

- 完成现状调研：梳理仓库现有用户文档（`README.md`、`docs/client-guide.md`、`docs/custom-subscription-sources.md`、`docs/privacy.md`、`apps/decky/README.md`、`crates/core/resources/sources.json`、`docs/releases/v0.9.0.md`、`docs/releases/v0.9.1.md`）以及 `.github/workflows/ci.yml`、`.github/ci/select_jobs.py`。
- 确认 `docs/client-guide.md` 与 `docs/privacy.md` 属于 Windows 应用分发输入，不可删除或移动；确认 `docs/wiki/*.md` 不在 `select_jobs.py` 白名单内，不会触发主 CI 全平台构建。
- 创建功能分支 `feature/github-wiki-sync`，编写 [design.md](design.md) 与本施工记录，并更新 [docs/features/README.md](../README.md) 索引。
- 阶段 1 完成（通过 Codex `gpt-6.1-terra` 会话 `01a28fc3-3d96-7fb3-9cba-cd5ec8735e58` 执行）：
  - 新建 `docs/wiki/` 全部 9 个页面：`Home.md`、`_Sidebar.md`、`Installation.md`、`User-Guide.md`、`LAN-Remote.md`、`Custom-Sources.md`、`Custom-Sources-Reference.md`、`FAQ.md`、`Privacy.md`。
  - 统一使用 `raw.githubusercontent.com` 图片绝对地址与无 `.md` 后缀的 Wiki 短链接；仓库源码引用统一使用完整 `blob/main/` 链接。
  - 更新 `docs/privacy.md` 默认启用来源列表补齐 `HIKARI PULSE`。
  - 更新 `README.md` 顶部导航与正文中指向 GitHub Wiki 的入口链接，保留既有锚点与本地构建说明。
- 阶段 2 完成：
  - 新建 `.github/workflows/sync-wiki.yml`：监听 `main` 分支 `docs/wiki/**` 与工作流自身变更（及 `workflow_dispatch`），通过内置 `GITHUB_TOKEN` 与 `rsync -a --delete --exclude='.git'` 镜像同步至 `Mabinogi-Cichol/patchhub.wiki.git`，无变更时跳过提交。
- 本地验证结果：
  - `python -m unittest discover -s .github/ci -p "test_*.py" -v`：9 项全部通过。
  - `select_jobs(['docs/wiki/Home.md', 'docs/wiki/FAQ.md'])`：返回 `core`/`windows`/`decky` 全 `False`。
  - PyYAML 语法校验 `.github/workflows/sync-wiki.yml` 通过；`git diff --check` 通过。
  - WSL 下模拟 `rsync -a --delete --exclude='.git'` 验证镜像删除与重复同步无变更行为通过。
  - 质检核对 `git status --short`、`git diff --stat` 及 `sync-wiki.yml` / `_Sidebar.md` / `README.md` / `docs/privacy.md` diff，均在改动边界内。

## 待办

- [x] 阶段 1：编写 `docs/wiki/` 全部 9 个页面（含 `_Sidebar.md`），同步更新 `docs/privacy.md` 与 `README.md`。
- [x] 阶段 2：新增 `.github/workflows/sync-wiki.yml` 并完成本地同步干跑与 `select_jobs` 校验。
- [ ] 阶段 3：合并 `main` 并推送后观测 `Sync GitHub Wiki` 运行与远端 Wiki 仓库内容。
