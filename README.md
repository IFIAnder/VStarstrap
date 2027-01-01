<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="public/brand/vstarstrap-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="public/brand/vstarstrap-light.svg" />
    <img src="public/brand/vstarstrap-dark.svg" alt="VStarstrap Logo" width="104" height="104" />
  </picture>

  <h1>VStarstrap</h1>

  <p>Windows 下的 Material 3 Expressive 风格 Roblox 启动器 · Tauri 2</p>

  <p>
    <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11-5b3ba8?style=for-the-badge&logo=windows&logoColor=white" alt="Windows" />
    <img src="https://img.shields.io/badge/Tauri-2.x-b99af7?style=for-the-badge&logo=tauri&logoColor=1e1235" alt="Tauri 2" />
    <img src="https://img.shields.io/badge/Rust-1.88%2B-2a1b4a?style=for-the-badge&logo=rust&logoColor=e7d9ff" alt="Rust 1.88+" />
    <img src="https://img.shields.io/badge/UI-Material%203%20Expressive-9b7be0?style=for-the-badge&logo=materialdesign&logoColor=1e1235" alt="M3E" />
  </p>

  <p>
    <a href="docs/GUIDE.md">详细文档与构建指南</a> ·
    <a href="installer/README.md">安装与卸载向导</a> ·
    <a href="src-tauri/rb-linker-rs/LICENSE">RB-Linker 许可</a>
  </p>
</div>

---

> [!NOTE]
> 这个启动器纯属个人审美的产物，当初做它只是想要一款 Material 3 Expressive 风格的 Roblox 启动器。随缘更新，不保证稳定，大部分功能可能长期都处于实验性状态。
>
> 有想要的新功能可以去 [Discussions](https://github.com/IFIAnder/VStarstrap/discussions) 聊聊（看到合适的会收进来），也欢迎直接提 [Issue](https://github.com/IFIAnder/VStarstrap/issues) 或 [PR](https://github.com/IFIAnder/VStarstrap/pulls)。

## 主要功能

- **启动与版本**：支持 Roblox Player / Studio 管理、Place ID 直连、渠道切换、历史版本下载与实验性多开。首页「启动 Roblox」折叠菜单提供「安全启动」（本次不应用 FastFlags、资源包、自定义字体与帧率上限，停用叠加层与状态胶囊）、「快速重进」（立即用上一次的 Universe + JobID 重进服务器）和「导出诊断包」（脱敏配置与最近日志打包为 zip，仅保存在本机）。同一会话只运行一个 VStarstrap 实例，重复启动会把已有窗口（包括最小化到托盘时）带到前台；「引擎」页的帧率上限提供「无限制」档位。
- **自定义**：支持 FastFlags 编辑、免安装换字体和 Mods 导入，随时可以还原。
- **游戏内叠加层**：按 `Alt + F` 呼出，可查看当前房间信息（地区、服务器类型、服务器 IP、Ping、FPS、Job ID、Place ID 与直连链接）、重连或换服、截图和调音量，带状态胶囊与灵动岛提示。从 VStarstrap 启动的 Roblox 最小化时会暂停采集与状态胶囊，恢复后自动重新挂接；叠加层菜单的「本次运行」里还可以把叠加层或状态胶囊临时停用到下一次启动。「性能提示」可设置 FPS 下限与 Ping 上限，游戏内连续 3 秒低于 / 高于阈值时用灵动岛胶囊提示一次。
- **直播间弹幕**：在「集成 → 直播间弹幕」开启后，用叠加层显示 B 站直播间的弹幕（仅本人开播时显示），可选 9 个显示位置、背景不透明度与同屏最多 3 / 5 / 10 条；按 `Alt + J`（可自定义）呼出回复框，Enter 发送弹幕（1–20 字），Esc 返回游戏。
- **回放与录屏**：即时回放时长可调（30 秒 / 1 / 1.5 / 2 / 3 / 5 / 10 分钟，默认 2 分钟，`Alt + Shift + S` 保存），也支持手动录屏，安装包已自带 FFmpeg。
- **游戏历史与统计**：自动按游戏记录累计游玩时长，并单独显示主场景时长；进入同一游戏的其它场景时，该场景会按场景名折叠在所属游戏下，可展开查看每个场景的时长与会话数。另按天统计会话数、游玩时长与 Roblox 主页停留时长，「游玩趋势」把三项数据画在同一张多色折线图里（最近 30 天）。游戏统计默认显示前 8 个游戏、最近会话默认显示 12 条，可展开或「显示更多」；点击任意游戏的详情按钮打开「游戏详情」窗口，可查看该游戏或指定场景的时长、会话数、每日趋势、性能聚合与最近会话，并直接跳到对应会话的性能报告。每局会话还会保存性能报告（平均 / 最低 / 1% Low FPS、平均 Ping、地区与时长），在「游戏历史」页的「会话性能报告」下拉中选择会话即可查看 FPS / Ping 折线图与优化建议。数据只保存在本机。
- **Roblox 账号**：支持使用快捷登录码（在 `roblox.com/crossdevicelogin/ConfirmCode` 输入或手机扫码）登录 Roblox 账号，登录后右上角显示头像与名称（未登录时隐藏）；可在账号对话框里保留最多 10 个账号并随时切换或移除，启动 Player / Studio 时会把当前账号写入 Roblox 客户端登录缓存，使下载的客户端自动以同一账号登录。登录凭据用 Windows DPAPI 加密保存（`account.json` 中的 `dpapi:` 密文），不以明文落盘。网络无法连接 Roblox 或接口返回 403 时会保留已登录状态，只有确认登录失效（401）才退出登录。
- **好友列表**：右上角常驻好友入口（未登录时点击会提示登录），打开独立的 Steam 风格好友小窗：卡片式列表按「请求 / 置顶 / 游戏中 / 在线好友 / 离线好友」分组，可折叠分组与最大化，窗口默认高度与启动器一致；待处理的好友请求收在刷新按钮旁的小按钮里（带数量角标），点开后可「接受」或「忽略」；以显示名为主、`@用户名` 为辅，游玩中绿色、在线蓝色、离线白色、Studio 黄色，好友正在游戏时头像前显示小尺寸游戏图标；可一键加入好友所在服务器（私人服务器当前有运行实例时会自动获取访问码一并携带），右键好友可以置顶、查看个人资料或复制用户名。好友列表通过分页接口完整拉取（不受旧接口 200 人上限影响）并批量补全名称；结果会缓存在本地（`friends-cache.json`），打开窗口立即显示，点击刷新按钮重新拉取，窗口打开期间约每 10 秒实时更新在线状态。好友窗口顶部可按显示名、用户名或游戏名搜索；「游戏中」分组里同一款游戏有两位及以上好友时会以游戏名为标签折叠，确认在同一服务器游玩的好友会排在一起并加上同色竖线。点「加入」时主窗口会切入启动窗口显示加入进度。
- **托盘与好友通知**：启动器默认常驻系统托盘图标，关闭主窗口时最小化到托盘继续在后台运行（可在「集成 → 托盘与好友通知」中关闭）；托盘右键菜单可直接「启动 Roblox Player」「启动 Roblox Studio」、从「最近游戏」子菜单快速启动，或「打开好友列表」。好友上线或开始游戏时会提醒——不在游戏中时在右下角弹出桌面通知（从窗口 / 桌面边缘自下而上浮出并堆叠，最多同时 4 条），在游戏中时改用屏幕顶部横幅，可选择仅好友开始游戏时提示、仅置顶好友提示、仅在游戏内提示，并可发送预览通知。通知开关改动即时生效，开启「仅在游戏内提示」后不会再弹出桌面通知；桌面通知不会一直停留，超时会自动隐藏。
- **背景图片**：可分别为启动器界面与启动窗口设置自定义背景，支持自动 / 平铺 / 居中 / 拉伸四种填充方式，并可调节模糊与不透明度；「外观」页还可以从启动器背景图提取主色生成主题色。
- **其他集成**：内置 RB-Linker（B 站弹幕加好友，直接使用启动器当前登录的 Roblox 账号）、活动追踪、Discord RPC、缓存清理和自动更新；开启「启动前检查加速器或代理」后，启动 Roblox 时会先在启动窗口中显示检查步骤（不阻塞启动窗口的出现），未检测到加速器或代理时在启动窗口内确认（检测只读取进程名与系统代理设置，不保存任何内容）。启动器自动更新可在「更新与缓存」里关闭，关闭后仍可手动检查或选择版本。首页「启动 Roblox」折叠菜单里也可以强制重装 Roblox Player 或 Roblox Studio。
- **工具卡片**：「工具」页首页展示工具卡片，点击卡片进入对应的提取工具，左上角可随时返回。
- **游戏音频提取**：在「工具」页扫描 Roblox 缓存（`rbx-storage` 的 RBXH 封装、临时缓存与客户端内置音效），识别其中封装的 OGG / MP3 / WAV / FLAC 音频与时长；可按时间或时长分组查看与搜索，借助内置 FFmpeg 转码导出为 OGG 或 MP3，并按 `日期 / 时长` 自动分文件夹。扫描结果默认全选并折叠，可直接一键导出全部；展开列表后可逐条试听、预览并调整选择。另支持一键清空音频缓存，只检索之后游戏新加载的声音。
- **游戏图像与印花提取**：在同一个「工具」页扫描 Roblox 缓存中的 PNG / WebP / JPEG / GIF / BMP 图像（游戏缩略图、图标与印花贴图），解析宽高并按时间或尺寸分组、搜索与多选；可按原始格式或转码为 PNG / JPG 导出，并按 `日期 / 尺寸` 自动分文件夹。扫描结果默认全选并折叠，展开后可点击缩略图预览大图。同样支持一键清空图像缓存。
- **场景档案**：内置 6 套场景（默认均衡、低配流畅、高帧竞技、高清画质、直播录制、纯净模式），也可把当前外观、引擎、FastFlags、集成与录制设置保存为自定义档案，一键应用或覆盖更新。
- **命令面板**：按 `Ctrl + K` 搜索页面、操作与档案，键盘即可完成跳转、保存、启动和主题切换。
- **FastFlags 诊断**：自动检查渲染器/光照阶段冲突、纹理覆盖配对与 MSAA 等非法值，并在编辑器中给出提示。
- **浅紫主题**：默认使用 `#C9B6F2` 种子色与 `vibrant` 方案，深色与浅色模式都保持统一的薰衣草紫观感；可在「外观」页开启「跟随系统深浅色」随 Windows 自动切换明暗模式（手动切换明暗会关闭该选项）。
- **界面语言**：支持简体中文、繁体中文与英语三种界面语言，在「外观 → 语言」切换后立即生效并同步到所有窗口；托盘菜单、状态胶囊与原生提示也会跟随所选语言。

## 快捷键

| 按键 | 功能 |
| :--- | :--- |
| `Alt + F` | 打开 / 关闭游戏内叠加层 |
| `Alt + J` | 呼出直播间弹幕回复框（发送后按 Esc 返回游戏，可在「集成」修改） |
| `Alt + Shift + S` | 保存即时回放（时长可调，默认 2 分钟） |
| `Esc` | 关闭叠加层 |
| `Ctrl + K` | 打开 / 关闭命令面板 |
| `Ctrl + S` | 保存当前配置 |

## 本地构建

安装 Node.js、Rust `1.88+`、Windows C++ 构建工具和 WebView2 后执行：

```powershell
npm ci
npm run tauri:dev    # 开发运行
npm run tauri:build  # 打包 NSIS 安装包
```

更多配置说明、数据目录与测试命令见 **[docs/GUIDE.md](docs/GUIDE.md)**。

## 代码签名

Windows 主程序、NSIS 安装包（及安装包内的 `ffmpeg.exe`、NSIS 插件与卸载程序）使用自签名代码签名证书 **Ander. Tech** 签名，避免 Windows 以“未知发布者”为由拦截运行。自签名证书只在其已被信任的计算机上显示发布者：其他用户可将 [`certs/ander-tech-codesign.cer`](certs/ander-tech-codesign.cer) 导入“受信任的根证书颁发机构”与“受信任的发布者”（仅在你信任该证书时这样做）。私钥不随仓库分发，也不要提交到仓库。

当本机证书存储（`Cert:\LocalMachine\My` 或 `Cert:\CurrentUser\My`）中存在指纹为 `1824D95CE3B28028086F36F63380DED866FBFF2F` 且带私钥的证书时，`npm run tauri:build` 会通过 Tauri 的 `bundle.windows.signCommand` 自动为各产物签名；证书不存在时自动跳过签名，构建未签名的安装包。脚本会用 `scripts/signtool-shim.rs` 在 `.tools/signtool.exe` 生成一个只实现 `verify` 的 signtool 替身并通过 `TAURI_WINDOWS_SIGNTOOL_PATH` 注入，因此不需要安装 Windows SDK。指纹可用 `VSTARSTRAP_SIGN_THUMBPRINT` 覆盖，时间戳服务可用 `VSTARSTRAP_SIGN_TIMESTAMP` 覆盖。也可手动签名：

```powershell
npm run sign -- <文件路径> [<文件路径> ...]
```

Tauri 打包结束后会把 `target/release/vstarstrap.exe` 恢复为未签名的原始文件，签名后的主程序位于安装包内部；校验签名请检查安装包（`Get-AuthenticodeSignature` 应显示 `Valid` 与发布者 `Ander. Tech`）。

若需要让所有用户无需手动信任即显示发布者，需要由公共证书颁发机构（CA）签发的代码签名证书。

## 常见问题

- **双击安装包后窗口闪现随即退出**：安装程序的界面向导基于 WebView2。如果安装包或程序位于受限目录（例如带有低完整性标签的工作区、只读位置或压缩包预览），WebView2 在普通权限下会初始化失败，表现为窗口闪一下便退出。把安装包移到桌面、下载文件夹等普通位置后再运行即可；右键“以管理员身份运行”也能绕过该限制。程序在 WebView2 启动失败时会弹出带原因说明的对话框，而不是静默退出。
- **出现“未知发布者”提示**：见上一节“代码签名”。在你的电脑上导入 [`certs/ander-tech-codesign.cer`](certs/ander-tech-codesign.cer) 后，发布者会显示为 `Ander. Tech`。

## 来源与致谢

本项目基于 [Flowstrap](https://github.com/Flowstrap/Flowstrap) 修改而来（修改版，非官方），更名为 VStarstrap，并调整了默认配色、补充了场景档案、命令面板与 FastFlags 诊断等扩展功能。原始项目版权归 Flowstrap 贡献者所有。

## 许可

VStarstrap 与 Flowstrap 一样遵循 **GNU General Public License v3.0 (GPLv3)**，完整条款见 [LICENSE](LICENSE)。你可以自由使用、修改与再分发本项目，但分发衍生作品时须同样以 GPLv3 开源并提供完整源代码。

- `src-tauri/rb-linker-rs` 遵循 **PolyForm Noncommercial 1.0.0**（[LICENSE](src-tauri/rb-linker-rs/LICENSE)）— `Copyright (c) 2026 RB-Linker contributors`。
- `public/fonts/` 内置字体（Inter / Noto Sans SC / JetBrains Mono）遵循各自目录中的 SIL OFL 授权。
- Windows 安装包内置的 `ffmpeg.exe` 采用 **FFmpeg-Builds LGPL** 构建，遵循 **GNU LGPL v2.1+**（安装后位于 `licenses/ffmpeg.txt`）。
