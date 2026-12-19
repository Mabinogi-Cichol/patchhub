# 安装与更新指南

从 [GitHub Releases](https://github.com/Mabinogi-Cichol/patchhub/releases/latest) 下载适合设备的安装包。

## Windows

- **安装版**：下载 `patchhub-windows-x64-setup.exe`，运行并按提示安装。
- **便携版**：下载 `patchhub-windows-portable.zip`，完整解压后运行 `patchhub.exe`。

Shiravune 来源更新需要 Microsoft Edge WebView2 Runtime；如果缺少，请安装 [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)。

## Steam Deck

先安装并启用 [Decky Loader](https://github.com/SteamDeckHomebrew/decky-loader)。

### 命令行在线安装

在桌面模式打开 Konsole，以 Steam 用户运行，保持 Steam 与 Decky 运行，不要加 `sudo`。确认 CEF 调试端口已开启；更新前先结束进行中的下载、安装等任务，并确认已安装的插件在 Decky 中启用。输入以下命令，按提示确认：

```bash
curl -fsSL https://raw.githubusercontent.com/Mabinogi-Cichol/patchhub/main/install.sh | bash
```

需要参数时使用 `bash -s --`，例如：

```bash
curl -fsSL https://raw.githubusercontent.com/Mabinogi-Cichol/patchhub/main/install.sh | bash -s -- --check
```

| 参数 | 用途 |
| --- | --- |
| `--check` | 下载并检查安装包，然后清理 |
| `--version vX.Y.Z` | 安装指定 Release 版本 |
| `--yes` | 无人交互安装 |
| `--recover` | 继续上次的恢复与清理 |

### ZIP 离线安装

1. 从 Releases 下载 `patchhub-decky.zip`，传到 Steam Deck。
2. 打开 Decky 设置，通过本地 ZIP 安装入口选择该文件。部分 Decky Loader 版本需要先启用开发者模式，才会显示入口。
3. 返回游戏模式，按 **“…” → Decky → PatchHub** 打开插件。

## 应用内更新

在设置中选择“检查更新”。Windows 下载新版后按提示重启并更新；Steam Deck 按提示更新，替换完成后插件会重新加载，期间可能暂时断开。更新前先结束进行中的任务。

遇到问题请查看[常见问题](FAQ)。
