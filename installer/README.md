<div align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="./assets/installer-icon-light.svg">
    <source media="(prefers-color-scheme: dark)" srcset="./assets/installer-icon.svg">
    <img src="./assets/installer-icon.svg" width="96" height="96" alt="VStarStrap Installer Icon">
  </picture>

  <h1>VStarStrap Installer</h1>
  <p>VStarStrap 的 Windows 安装与卸载向导，基于 <code>@m3e/web</code> 与纯色莫奈配色。</p>

  <p>
    <img src="https://img.shields.io/badge/Material_3-Expressive-004E5D?style=flat-square&labelColor=151C1E" alt="Material 3 Expressive">
    <img src="https://img.shields.io/badge/UI-@m3e%2Fweb-00687B?style=flat-square&labelColor=151C1E" alt="@m3e/web">
    <img src="https://img.shields.io/badge/Windows-NSIS-334A50?style=flat-square&labelColor=151C1E" alt="Windows NSIS">
  </p>
</div>

## 简介

运行 `VStarStrap_*_x64-setup.exe` 即可打开向导。安装向导启动时会自动检查 GitHub Releases 最新版本，若发现更新则自动下载并移交至最新版安装程序（离线时回退使用当前安装包）。安装仅针对当前 Windows 用户，默认目录为 `%LocalAppData%\VStarStrap`，同时内置 LGPL 版 `ffmpeg.exe`。重新安装或卸载前，请先退出正在运行的 VStarStrap。

## 界面流程

| 步骤 | 说明 |
| :--- | :--- |
| **1. 开始** | 点击 **安装** 使用默认选项，或选择 **自定义**。检测到已有安装时，可重新安装或从下拉菜单选择 **卸载 VStarStrap**。 |
| **2. 选项** | 首次安装请选择本地空目录或新目录，可分别设置桌面快捷方式、开始菜单快捷方式与 `roblox://` 关联。重装沿用原目录，如需迁移请先卸载并保留配置。 |
| **3. 安装 / 卸载** | 进度来自实际文件写入和系统登记步骤。最终提交前可以取消，向导会回滚本次更改。 |
| **4. 完成** | 显示最终安装路径，可直接点击 **启动 VStarStrap** 或关闭安装程序。 |

## 协议与卸载

- 已有当前用户的 `roblox://` 处理程序时，首次安装默认不接管。选择关联后，VStarStrap 支持带有效 Place ID 的体验链接和可选的 `gameInstanceId`，不接管 `roblox-player:` 登录票据。
- 从 Windows「已安装的应用」或安装目录中的 `uninstall.exe` 进入卸载选项。默认保留配置，并在该协议仍由 VStarStrap 接管时恢复原关联。其他程序后来设置的关联不会被覆盖。
- 关闭「保留配置文件」会移除 `config.json`、`overlay-layout.json` 和 RB-Linker 的 `settings.dat`、`bilibili.dat`。卸载不会递归删除安装目录、游戏文件、Mods、录制视频或其他个人文件。

## 设计风格

- **纯色莫奈色阶**：完全依赖 `surface`、`surface-container`、`primary-container` 等纯色块区分层级，不使用渐变、1px 细边框和发光阴影。
- **M3E 交互组件**：采用 Split Button、Expressive 分段列表、变形 Loading Indicator 与波浪线性进度条，内置深浅色实时切换。
- **同源图标**：沿用 VStarStrap 主应用的双层八瓣曲奇外轮廓与液态 S 波浪倾斜方框，右下角加入下载箭头角标，仓库内同时提供深色与浅色两套 512×512 SVG。

## 目录结构

```text
.
├── index.html                    # 安装程序主页面
├── assets/
│   ├── installer-icon.svg        # 深色版安装器图标（512×512 SVG）
│   └── installer-icon-light.svg  # 浅色版安装器图标（512×512 SVG）
├── styles/
│   ├── tokens.css                # M3E 圆角、弹簧曲线与莫奈色阶 Token
│   └── installer.css             # 布局与组件样式
└── scripts/
    ├── desktop.js                # Tauri 命令、原生目录选择器与进度通道
    ├── icons.js                  # 内联 UI 小图标（离线可用）
    ├── monet.js                  # 莫奈动态取色计算
    └── installer.js              # 向导状态机与 window.VStarStrapInstallerAPI
```

## 预览、构建与测试

在仓库根目录执行以下命令。浏览器预览只展示界面，不会模拟安装成功，也不会修改系统。构建环境见[主项目说明](../README.md#快速构建)。

```powershell
npm ci
npm run dev           # 打开 http://127.0.0.1:1420/installer/index.html
npm run tauri:build   # 生成 src-tauri/target/release/bundle/nsis/ 下的安装包
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib installer::
```

[NSIS 模板](../src-tauri/installer/bootstrap.nsi) 负责准备 WebView2、解包和启动向导。安装与卸载使用独立的 Tauri 窗口和权限，不启动主界面、游戏监测或叠加层。[Rust 安装模块](../src-tauri/src/installer/) 负责路径校验、文件替换、快捷方式、注册表和回滚；[协议解析模块](../src-tauri/src/protocol.rs) 负责校验体验链接。安装模块测试使用独立临时目录和临时注册表项。

命令行支持 `/S` 静默安装、`/NS` 不创建快捷方式、`/R` 静默安装后启动。`/D=` 指定安装目录时放在最后。`uninstall.exe /S` 使用默认卸载选项，保留配置。

启动器自动更新使用 `/S /UPDATE`，立即重启时再加 `/R`。此模式等待原进程退出，只升级已登记的当前用户安装，沿用原目录、快捷方式和协议设置，不重复检查网络版本。启动器和安装向导都只接受本仓库对应版本和架构的安装包，并按发布资源的 SHA-256 摘要或 `SHA256SUMS.txt` 校验。
