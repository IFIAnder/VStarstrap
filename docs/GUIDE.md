# VStarstrap 详细说明与开发指南

本文件承接主页精简后的细则说明，涵盖游戏内叠加层、即时回放、RB-Linker、本地数据与测试命令。

## 启动器更新与下载加速

Windows 地区设为中国大陆时，启动器和安装向导优先从 GH Proxy（`gh-proxy.org`）下载公开的 VStarstrap 安装包，其他地区优先直连 GitHub。首选线路 3 秒内未收到前 256 KiB 时，会同时尝试另一条线路，先收到有效数据的线路继续下载。大文件支持四段并行下载和断线续传。

版本、大小和 SHA-256 由 GitHub 直接提供，不经过 GH Proxy。允许预发布版本的客户端在 GitHub 版本接口受限时还会检查官方发布订阅源。下载或校验失败时换线路重试，校验未通过不会安装。Roblox 客户端和账号请求不走 GH Proxy。

在「更新与缓存 → 启动器更新」里可以关闭「自动更新启动器」：关闭后打开 VStarstrap 不再自动检查或下载新版本，也不会在退出时自动安装；仍可随时手动点「检查启动器更新」或「选择版本」升级、降级或重装。重新打开开关后会立刻检查一次。该开关随其他设置一起保存。

## 游戏内叠加层与布局

- 进入 Roblox Player 后按 `Alt + F` 呼出菜单，按同键或 `Esc` 返回游戏；若热键被占用会自动尝试 `Alt + Shift + F`，可在「集成 → 游戏内叠加层」修改。
- **位置调整**：点击控制面板顶部「叠加层位置」，分别选择灵动岛、状态胶囊或控制面板，用九宫格初定位，再用方向键微调（默认 1%，按住 `Shift` 为 5%），保存至独立的 `overlay-layout.json`。
- **状态胶囊**：默认开启。在「集成 → 状态胶囊」勾选地区与游玩时长、FPS / Ping、本地时间、录制与回放，选择标准或紧凑尺寸。背景不透明度可调至 0%，不会淡化文字和图标。显示器采集提示不受显示项开关影响。
- **数据来源**：FPS 取自 Windows 的 Player 画面提交计数或游戏日志。房间、时长和 Ping 需要活动追踪，地区还需开启服务器位置提示。Ping 优先使用游戏日志；没有读数时，仅在游戏前台对已确认的游戏服务器低频测量 ICMP 往返时间。实时读数 5 秒后失效。
- **建连耗时**：没有实时 Ping 时，「建连」显示本次进服时从选定中继到连接被接受的耗时。这是一次性测量，不是实时延迟。收到新 Ping 后会自动切换，离开房间即清除。两项都测不到时隐藏。
- **房间与音量**：展开房间卡片可分别复制 Place ID 和 Job ID。公开服务器还可复制直连链接、重连原房或重新匹配。后两项仅在确认单个 Player 和当前房间后才会请求正常退出（最多等待 12 秒，不强杀）。重新匹配由 Roblox 分配房间，可能回到原服。音量控制只作用于对应的 Player 进程。
- **服务器信息**：展开房间卡片还能看到服务器类型（公开服务器 / 保留服务器 / 私人服务器 / 非公开服务器）、服务器 IP、Ping 与 FPS。类型与 IP 来自活动追踪；Ping / FPS 为实时测量，5 秒无读数时显示 `—`。是否显示该信息取决于「集成 → 活动追踪」与「服务器位置提示」。
- **截图与录制**：面板中可开关自动回放、查看录制计时，或用「一键截图」保存 PNG。截图始终只取游戏窗口，不使用显示器后备。「媒体文件夹」打开 `视频\VStarstrap`，录屏、回放和截图均保存在这里。

## 顶部灵动岛与 B 站直播联动（RB-Linker）

- 灵动岛提示进服、录制开始与结束、回放或截图保存、Discord 动态开关和好友申请。通知不抢焦点，鼠标可穿透；切出游戏和控制面板后不补发。
- 在「集成 → B 站直播联动 → 配置」填写直播间号与 Roblox 凭据，开启后在页面内扫码登录 B 站即可监听 `#好友 用户名或 ID` 弹幕排队发送好友申请。
- 手机确认后，看到「B 站登录检查通过」表示账号已验证。「直播间：已连接」表示弹幕监听已就绪。若只有直播间号有误，修改后重新开启联动即可，不必清除登录信息。
- 自动同意与直播间公开反馈默认关闭；**开启自动同意会处理所有待处理申请（含历史申请）**。待处理申请按轮询获取（默认 60 秒）。
- `src-tauri/rb-linker-rs` 作为本地库运行（无 HTTP 服务和终端），配置与 B 站登录缓存位于本地数据目录 `rb-linker/`，使用当前 Windows 账户的 DPAPI 加密，二维码仅驻留内存。

## 即时回放与持续录制（FFmpeg）

- **自动缓冲**：保持 VStarstrap 与游戏内菜单开启，Player 首次进入前台即自动在内存缓冲最近可配置时长的 H.264/AAC 分组（默认 2 分钟，可在「集成 → 游戏内叠加层 → 回放时长」选择 30 秒 / 1 / 1.5 / 2 / 3 / 5 / 10 分钟），按 `Alt + Shift + S` 输出 MP4 至 `视频\VStarstrap`。内存上限随时长缩放（约每分钟 0.14 GB 缓冲，2 分钟约 0.3 GB，10 分钟约 1.4 GB）。
- **系统要求**：Windows Build `20348` 及以上、支持硬件编码（按 `NVENC → AMF → QSV` 依次尝试）的显卡驱动。
- **内置 FFmpeg**：Windows 安装包已自带 LGPL 版 `ffmpeg.exe`（安装到 `vstarstrap.exe` 同目录，许可见 `licenses/ffmpeg.txt`），安装完即可使用回放与录屏。若是从源码自行构建，`npm run tauri:build` 会自动运行 `npm run prepare:ffmpeg` 下载并校验；如需改用本地版本，可设置环境变量 `VSTARSTRAP_FFMPEG_BIN` 指向你的 `ffmpeg.exe`（须支持 `hwnd`、`hmonitor`、`display_border`）：
  ```powershell
  ffmpeg -hide_banner -h filter=gfxcapture
  ```
- 默认仅按 HWND 采集游戏窗口（建议无边框窗口模式）及 Player 进程树音频；全屏黑屏时可在设置中显式授权「显示器后备」（注意可能录入其他顶层窗口或通知）。

## 背景图片与游戏历史

- **背景图片**：在「外观 → 背景图片」分别为启动器界面与启动窗口选择 PNG / JPG / WebP / GIF / BMP / AVIF（≤ 40 MB）图片；图片会复制到 VStarstrap 本地数据目录的 `backgrounds/`，不依赖原文件。可选自动（等比铺满并裁剪）、平铺、居中、拉伸四种填充方式，并可调节模糊（0–30 px）与不透明度（0–100%）。启动窗口背景直接应用到启动卡片，外观页的「预览小窗」也会同步显示。
- **游戏历史与统计**：在「游戏历史」页查看累计游玩时长、游戏数与最近会话；开启「集成 → 活动追踪」后，每次离开服务器或切换游戏时自动记录一条会话（游戏、开始时间、时长、地区）。统计按游戏（universe）聚合：进入同一游戏的其它场景时，会话会归到该游戏下，并在该游戏行里按场景名折叠显示；游戏行显示总时长与主场景时长，展开可查看每个场景的时长与会话数，最近会话里也会标注所在场景。统计按累计时长排序，历史与统计只保存在本机 `config.json`，最多保留 200 条会话 / 200 个游戏，可在页面右上角「清空历史」一键清空。
- **强制重装**：首页「启动 Roblox」右侧折叠菜单中新增「强制重装 Roblox Player / Studio」，会重新下载并覆盖安装所选渠道的客户端（确认后执行，期间请先关闭对应客户端）。

## Roblox 账号与好友列表

- **登录**：在右上角账号入口（或点击好友入口）打开账号对话框，点「获取登录码」后页面会显示 6 位快捷登录码与二维码。在 `https://www.roblox.com/crossdevicelogin/ConfirmCode` 输入该码，或用 Roblox 手机应用扫码并确认，启动器会每隔约 2 秒轮询一次，确认后自动完成登录并显示头像与名称。未登录时右上角不显示账号信息，好友入口仍常驻，点击会提示先登录。
- **自动登录客户端**：登录后每次启动 Player / Studio 时，启动器会把当前会话写入 `%LOCALAPPDATA%\Roblox\LocalStorage\RobloxCookies.dat`（Windows DPAPI 当前用户加密）中的 `.ROBLOSECURITY` 项，使下载的客户端直接以同一账号启动，无需再次输入密码。退出登录或 Roblox 客户端自行登出后该会话即失效。
- **好友列表**：点击右上角好友按钮打开独立的好友小窗（Steam 风格卡片列表，可拖动标题栏、最小化与关闭）。好友按「置顶 / 游戏中 / 在线好友 / 离线好友」分组，正在游戏的好友会显示游戏名，点「加入」即可直接用当前账号进入好友所在的服务器；右键好友可「加入游戏」「查看个人资料」「复制用户名」或「置顶 / 取消置顶」。置顶名单保存在本机配置 `friendsPinned` 中。
- **数据与接口**：登录凭据（Roblox 登录 cookie）只保存在应用本地数据目录的 `account.json`，不会返回给页面；好友列表、在线状态与头像分别请求 Roblox 官方接口（`friends.roblox.com`、`presence.roblox.com`、`games.roblox.com`、`thumbnails.roblox.com`），头像直接从 `tr.rbxcdn.com` 加载。

## 本地数据、字体与 Mods

- **应用配置目录**：保存 `config.json`、`overlay-layout.json` 与 Player FastFlags 允许列表缓存。
- **应用本地数据目录**：保存独立 Player/Studio 版本、下载包缓存、导入字体、Mods、恢复备份、加密后的 `rb-linker/` 与 Roblox 登录凭据 `account.json`。
- **字体与 Mods**：支持内置 OFL 字体或导入外部 `TTF / OTF / TTC`（≤ 64 MiB）；导入时通过系统文件选择对话框挑选本地文件，启动器读取后再校验并存入本地数据目录。FastFlags 与完整备份的导入同样使用系统文件对话框。Mods 仅允许 `content` / `shaders` 下受支持的普通文件，拒绝符号链接。
- **共享设置提示**：FPS 上限会写入 Roblox 共享的 `GlobalBasicSettings_13.xml`；可选的服务器大致地区查询会将服务器 IP 发往 `ipwho.is`。

## 场景档案与命令面板

- **场景档案**：在「场景档案」页可一键应用 6 套内置方案（默认均衡、低配流畅、高帧竞技、高清画质、直播录制、纯净模式）。档案快照包含主题与对比度、引擎设置、FastFlags、集成开关、叠加层与录制设置、字体与渠道配置；也可把当前状态保存为自定义档案（同名覆盖），支持应用、删除与随完整配置备份一起导入导出。
- **命令面板**：按 `Ctrl + K` 呼出，可搜索并执行页面跳转、保存配置（`Ctrl + S`）、保存并启动、启动 Player / Studio、切换深浅色、编辑 FastFlags JSON、检查更新以及应用内置或自定义档案。支持 `↑` / `↓` 选择、`Enter` 执行、`Esc` 关闭。
- **FastFlags 诊断**：FastFlags 页顶部会检查多项冲突（同时开启多个渲染器或光照阶段 flag、纹理覆盖开关与 `DFIntTextureQualityOverride` 不配对、纹理 / MSAA / 草地距离取值非法等），并在列表中给出可读提示；无问题时显示检查通过。
- **默认主题**：默认种子色 `#C9B6F2`、`vibrant` 方案，深色与浅色模式统一为浅紫（薰衣草）观感；仍可在「外观」页切换种子色、方案、对比度与明暗。

## 工具页与 Roblox 音频提取

- **入口与列表**：在「工具」页首页点击「游戏音频提取」卡片进入工具（左上角「返回工具」回到卡片列表）。扫描后结果默认全选并折叠，可直接点「导出音频」导出全部；需要挑选时点「展开列表」，逐行试听（`vstaraudio` 协议，支持拖动进度）并调整勾选。
- **扫描范围**：`%LOCALAPPDATA%\Roblox\rbx-storage`（RBXH 封装的资源缓存）与 `rbx-storage-sc`、`%TEMP%\Roblox` 下的 `http` / `http-wob` / `sounds` / `ContentProvider_*` 临时缓存，以及各 Roblox 版本目录下的 `content|ExtraContent|StudioContent\sounds` 内置音效；还可在页面里追加其他 Roblox 数据目录。
- **识别方式**：解析 RBXH 数据包（按 `link_len`、`status`、`header_len`、`content_len` 定位负载），对无封装文件在文件头 1 MiB 内按 OggS / ID3 / MPEG 帧头 / RIFF WAVE / fLaC 魔数识别 OGG、MP3、WAV、FLAC；时长取自 Vorbis 标识头与 Ogg 末页 granule、MPEG 码率估算、WAV `fmt` 与 FLAC `STREAMINFO`。
- **分类与导出**：识别结果可按时间（今天、昨天、近 7 天、近 30 天、更早、未知时间）或时长（30 秒内、30 秒–2 分钟、2–5 分钟、5 分钟以上、未知时长）分组查看与搜索；导出时按 `日期 / 时长` 分文件夹写入所选目录（默认 `%USERPROFILE%\Music\VStarstrap Audio`），使用内置 FFmpeg 转码为 OGG（libvorbis q5）或 MP3（libmp3lame q2）。
- **清空缓存**：「清空音频缓存」只删除识别出的缓存音频文件（`rbx-storage` 与临时缓存），不会动客户端内置音效与自定义目录；清理后再扫描即可只看到之后新加载的声音。

## 工具页与 Roblox 图像 / 印花提取

- **入口与预览**：在「工具」页首页点击「图像与印花提取」卡片进入；扫描结果默认全选并折叠，可直接导出全部，点「展开列表」后可按组浏览，点击缩略图打开大图预览（`vstarimage` 协议），预览不会改变勾选状态。
- **扫描范围**：`%LOCALAPPDATA%\Roblox\rbx-storage` 与 `rbx-storage-sc`、`%TEMP%\Roblox` 下的 `http` / `http-wob` / `ContentProvider_*` 临时缓存，以及页面里追加的自定义目录；不包含客户端 `Versions` 内置贴图目录，避免混入大量引擎资源。
- **识别方式**：解析 RBXH 包定位负载后按魔数识别 PNG、WebP、JPEG、GIF、BMP，并从文件头解析宽高；KTX2 等压缩纹理与非图像负载会被跳过，zstd 等压缩负载以及无法解析尺寸的魔数命中会被过滤，避免把压缩数据误报成图片。
- **分类与导出**：可按时间或尺寸（≤128px 小图标、129–512px 常规图、513–1024px 大图、>1024px 超大图）分组查看与搜索；导出支持原始格式、PNG、JPG，按 `日期 / 尺寸` 分文件夹写入所选目录（默认 `%USERPROFILE%\Pictures\VStarstrap Images`），PNG / JPG 使用内置 FFmpeg 转码。
- **缩略图**：通过应用自定义的 `vstarimage` 协议按扫描结果 id 读取缓存内图片，只有当前扫描结果中的条目能被读取。
- **清空缓存**：「清空图像缓存」只删除识别出的缓存图像文件，不会动客户端安装文件、内置贴图与自定义目录；清理后进入游戏重新加载缩略图与贴图，再回来扫描即可只看到之后加载的图像。

## 开发与测试命令

```powershell
# 若 Rust 安装在非标准位置
$env:VSTARSTRAP_RUST_BIN = "D:\Rust\bin"
npm run tauri:dev
```

```powershell
# 原生叠加层 / 音频 / 回放路径测试（不启动游戏）
cargo test --release --locked --manifest-path src-tauri/Cargo.toml --lib overlay:: -- --include-ignored --test-threads=1

# 灵动岛与抽屉真实 WebView 生命周期测试
npm run build
cargo test --release --locked --features custom-protocol --manifest-path src-tauri/Cargo.toml --lib real_webview_lifetime -- --ignored --nocapture
```
