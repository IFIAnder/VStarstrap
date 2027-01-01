# Changelog

## [0.5.1-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.5.0-alpha...v0.5.1-alpha) (2027-01-01)


### 新功能

* combined trend chart, per-game and per-scene details, compact history lists and a visible performance report for 0.6.1-alpha ([485e0d5](https://github.com/IFIAnder/VStarstrap/commit/485e0d52bfb3ef6c8e06d0f50105aa7a402886e0))
* daily play trends, accelerator check, pinned-only friend alerts and default activity tracking for 0.6.0-alpha ([6f320d9](https://github.com/IFIAnder/VStarstrap/commit/6f320d98cb03fa634290a9ae2522b74e1781b7a7))
* danmaku overlay, launcher account for RB-Linker, real-time friends, performance alerts and stacked notifications for 0.5.5-alpha ([c356b96](https://github.com/IFIAnder/VStarstrap/commit/c356b965e586b1c3b811451b4aabd06183cad02a))
* show the accelerator check as a step inside the launch window ([f9efa13](https://github.com/IFIAnder/VStarstrap/commit/f9efa13e590a6b665d5ef26249ab68127f16f168))
* Simplified Chinese, Traditional Chinese and English interface languages for 0.5.7-alpha ([07e546f](https://github.com/IFIAnder/VStarstrap/commit/07e546f5ffc5a4446f481ccf998ae71e47be1b57))


### 问题修复

* private-server friend joins, private server detection and D3D11 FPS sampling for 0.5.6-alpha ([db56b96](https://github.com/IFIAnder/VStarstrap/commit/db56b9619ab092a06abb69af2d13b1bcaec6993e))
* private-server joins, single instance, stat icons, optional upgrades, unlimited FPS and offline sign-in for 0.5.8-alpha ([33a279d](https://github.com/IFIAnder/VStarstrap/commit/33a279da4362f06f2da86e1b9c52841c49e07e39))
* restore window close after tray shortcut, move session overlay switches into the in-game overlay for 0.5.9-alpha ([7946d0e](https://github.com/IFIAnder/VStarstrap/commit/7946d0e5d2f20a106a8ed5eb0f77c3f56cee6193))
* show point values when hovering trend and performance charts ([274bb89](https://github.com/IFIAnder/VStarstrap/commit/274bb891880636216c472ca49235aaac3f4162da))
* show the interface language setting full width instead of a stretched grid cell ([f5a0737](https://github.com/IFIAnder/VStarstrap/commit/f5a0737136e7606b25733712393864c25c076dc3))

## [0.6.1-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.6.0-alpha...v0.6.1-alpha) (2027-01-01)


### 新功能

* **history:** 新增「游戏详情」窗口：查看每个游戏与场景的时长、会话数、每日趋势、性能聚合与最近会话，并可直接打开对应会话的性能报告
* **history:** 总览趋势改为一张多色折线图：每日游玩时长、主页停留时长与会话数共用同一坐标轴（左轴分钟、右轴次数）


### 更改

* **history:** 「会话性能报告」移到「游玩趋势」之后；游戏统计默认显示 8 个、最近会话默认显示 12 条，可展开或「显示更多」
* **history:** 会话性能报告下拉中的游戏名过长时截断，场景名与紧凑日期保留显示


## [0.6.0-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.5.9-alpha...v0.6.0-alpha) (2026-12-31)


### 新功能

* **history:** 游戏历史统计新增每日趋势：按天统计会话数、游玩时长与 Roblox 主页停留时长，总览与每个游戏展开后均显示最近 30 天折线图
* **integrations:** 新增加速器 / 代理检测：启动 Roblox 前检查常见游戏加速器、系统代理、代理环境变量与直连可达性，都未检测到时先确认（可在「集成 → 活动追踪与 Discord」开启）
* **account:** 好友上线通知新增「仅置顶好友提示」，只提醒在好友列表中置顶的好友上线或开始游戏


### 更改

* **integrations:** 活动追踪与服务器位置提示改为默认开启（旧配置升级时自动开启一次，设置页保存的配置不会被覆盖）


## [0.5.9-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.5.8-alpha...v0.5.9-alpha) (2026-12-24)


### 修复

* **app:** 修复最小化到托盘后，再次从桌面快捷方式打开窗口时点击右上角关闭按钮没有反应的问题：再次启动改为通过单实例事件通知已有实例显示主窗口，不再用原生 `ShowWindow` 绕过窗口状态
* **overlay:** 「本次运行临时停用叠加层」与「本次运行临时停用状态胶囊」从「集成」设置移到游戏内叠加层菜单，由叠加层窗口直接切换并立即生效，不写入配置


## [0.5.8-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.5.7-alpha...v0.5.8-alpha) (2026-12-24)


### 新功能

* **engine:** 帧率上限新增「无限制」档位（写入 9999），读数、首页概览与性能建议同步识别


### 修复

* **launch:** 修复在好友列表加入好友的私人服务器后 Roblox 停在主页不加入：启动链接同时携带 `gameInstanceId` 与 `accessCode` 时客户端会报「Ambiguous key combination in JSON」并放弃加入，现在私人服务器只发送 `placeId` + `accessCode`
* **app:** 同一会话只允许运行一个 VStarstrap 实例，再次启动会把已有主窗口（包括最小化到托盘时）带到前台
* **history:** 修复「游戏统计」中游戏图标无法加载：统计项改用主场景的 Place ID 请求图标
* **installer:** 安装旧版安装包时不再强制下载并升级到最新版，改为在更新横幅中由用户选择「下载最新版」
* **account:** 网络无法连接 Roblox 或返回 403 时不再清除已保存的账号，只有确认登录失效（401）才会登出；离线时仍显示为已登录


## [0.5.7-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.5.6-alpha...v0.5.7-alpha) (2026-12-22)


### 新功能

* **app:** 新增界面语言支持：可在「外观 → 语言」切换简体中文、繁体中文与英语，切换后立即生效并同步到所有窗口；托盘菜单、状态胶囊与原生提示也会跟随所选语言


## [0.5.6-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.5.5-alpha...v0.5.6-alpha) (2026-12-21)


### 修复

* **friends:** 修复在好友列表加入好友的私人服务器时提示「无权限加入」：启动前在好友所在服务器的运行实例中匹配 Job ID 并自动附带访问码（`accessCode`），与 Roblox 官方加入流程一致
* **overlay:** 修复私人服务器被错误显示为「公开服务器」：经 VStarstrap 解析访问码发起的加入会直接标记为私人服务器，并识别新版客户端的私人 / 保留服务器传送日志标记；私人服务器的直连链接与重连入口相应隐藏
* **overlay:** 修复 D3D11 下无法获取 FPS：改用 WDDM 队列包提交计数为主、画面提交计数与游戏日志为辅的采样方式，D3D11 与 Vulkan 均可显示实时 FPS，状态胶囊、性能提示与会话性能报告随之生效


## [0.5.5-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.5.0-alpha...v0.5.5-alpha) (2026-12-21)


### 新功能

* **overlay:** 「集成」新增「直播间弹幕」：在游戏内叠加层显示 B 站直播弹幕，可选 9 个显示位置、背景不透明度与同屏最多 3 / 5 / 10 条；按 `Alt + J`（可自定义）呼出回复框，Enter 发送弹幕（1–20 字），Esc 返回游戏
* **linker:** RB-Linker 直接使用启动器右上角当前登录的 Roblox 账号，不再需要手动填写 Roblox Cookie；在启动器切换账号后重新开启联动即可生效
* **friends:** 好友请求改为刷新按钮旁的小按钮（带数量角标），不再默认展开请求列表
* **friends:** 好友窗口高度默认与启动器主窗口一致
* **friends:** 好友列表在线状态实时更新：好友窗口可见时约每 10 秒刷新一次，变化即时推送并保留当前滚动位置
* **integrations:** 「集成」新增「性能提示」：FPS 低于阈值或 Ping 高于阈值时在游戏内用灵动岛胶囊提示一次，可关闭并调整阈值（默认 30 FPS / 150 ms，连续 3 秒超阈值才提示，30 秒冷却）
* **notice:** 右下角桌面通知改为从窗口（或桌面）右下角自下而上浮出、自然堆叠（Steam 风格），并缩小卡片尺寸（最多同时显示 4 条）


### 性能

* **performance:** 启动时只渲染首页，游戏历史、FastFlags、Mods、集成、档案等页面在首次打开时再生成；客户端状态监测改为仅在内容变化时推送，Roblox 安装扫描从每秒一次降为每 5 秒一次


## [0.5.0-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.4.4-alpha...v0.5.0-alpha) (2026-12-21)


### 新功能

* **launch:** 首页启动菜单新增「安全启动」：本次启动不应用 FastFlags、资源包、自定义字体与帧率上限，停用叠加层与状态胶囊，并使用默认启动参数
* **diagnostics:** 启动菜单新增「导出诊断包」：把脱敏后的配置、`overlay.log`、最近启动日志 `launch.log`、应用版本与系统信息打包成 zip 并定位到文件
* **launch:** 启动菜单新增「快速重进」：立即用上一次的 Universe（Place）+ JobID 重进服务器
* **account:** 账号凭据改用 Windows DPAPI 加密存储（`dpapi:` 前缀），并支持多账号登录与切换、移除；启动 Player/Studio 前自动写入客户端 Cookie
* **friends:** 好友窗口新增「请求」分组：读取待处理的好友请求，可接受或忽略
* **tray:** 托盘右键菜单增强：直接启动 Roblox Player / Studio、最近游戏子菜单、打开好友列表
* **appearance:** 主题可跟随系统深浅色自动切换；新增「用背景图生成主题色」从启动器背景图提取主色生成调色板
* **history:** 会话性能报告：每局会话记录平均 / 最低 / 1% Low FPS、Ping 与地区并绘制折线图，平均帧明显低于帧率上限时给出优化建议


## [0.4.4-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.4.3-alpha...v0.4.4-alpha) (2026-12-21)


### 修复

* **overlay:** 叠加层在游戏刚启动时偶尔不显示（状态胶囊与 `Alt + F` 菜单同时缺失）的问题：新增每秒一次的看门狗对账，用实时前台窗口重新确认游戏目标，系统事件滞后或丢失时也会在约 1 秒内恢复叠加层与快捷键
* **overlay:** 恢复宽限计时器未触发时不会再长期停用叠加层（超过 5 秒自动解除）；新增 `overlay.log` 状态变化日志便于后续诊断


## [0.4.3-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.4.2-alpha...v0.4.3-alpha) (2026-12-21)


### 新功能

* **overlay:** 集成页「游戏内叠加层」与「状态胶囊」新增本次运行临时停用开关：勾选后直到下一次启动前保持关闭，不会写入已保存配置


### 修复

* **overlay:** 缓解从 VStarstrap 启动的 Roblox 在最小化后恢复时全屏白屏的问题：窗口最小化期间暂停窗口采集并隐藏状态胶囊，恢复后延迟约 0.7 秒再重新挂接采集
* **account:** 修复开启「仅在游戏内提示」后桌面好友通知仍会弹出的问题：游戏不在前台或叠加层不可用时不再回落为桌面通知，通知开关改动立即生效
* **notice:** 桌面好友通知增加超时自动隐藏，通知页计时被节流或未回报时也会在数秒后收起

## [0.4.2-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.4.1-alpha...v0.4.2-alpha) (2026-12-20)


### 新功能

* **friends:** 好友窗口新增搜索：可按显示名、用户名或正在玩的游戏过滤，搜索时自动展开匹配的游戏分组，无匹配时给出提示
* **friends:** 「游戏中」分组按游戏折叠：同一款游戏有两位及以上好友时以游戏名为折叠标签（默认折叠，点击展开）；确认在同一服务器游玩的好友会排在一起并加上同色竖线
* **friends:** 好友列表使用本地缓存（`friends-cache.json`）：打开窗口即可立即显示上次结果，只有点击刷新按钮才重新向 Roblox 拉取并更新缓存
* **launch:** 从好友窗口点击「加入」时主窗口会切入启动窗口并显示加入进度，不再静默启动

## [0.4.1-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.4.0-alpha...v0.4.1-alpha) (2026-12-20)


### 新功能

* **account:** 好友上线通知：好友上线或开始游戏时提醒，不在游戏中时在屏幕右下角显示通知，在游戏中时改用屏幕顶部横幅；可在集成页选择启用、仅好友开始游戏时提示或仅在游戏内提示，并提供预览按钮
* **app:** 启动器默认常驻系统托盘图标：关闭主窗口时最小化到托盘继续在后台运行，可在集成页「托盘与好友通知」中关闭
* **friends:** 好友窗口按 Steam 风格改版：显示名为主、用户名为辅，游戏中名称显示为绿色、在线为蓝色、离线为白色、Studio 为黄色，好友正在游玩时在头像前显示小尺寸游戏图标；分组支持折叠与窗口最大化


### 修复

* **friends:** 修复好友列表窗口空白卡死、无法拖动或关闭的问题（打开窗口的命令在工作线程中执行，不再阻塞主线程；并补齐好友窗口的窗口控制与事件监听权限）
* **friends:** 修复好友名称全部显示为「Roblox 用户」的问题（批量补全好友名称与显示名）
* **friends:** 修复好友列表只有 200 人的问题（改用分页接口，完整显示 349 位好友）

## [0.4.0-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.3.0-alpha...v0.4.0-alpha) (2026-12-20)


### 新功能

* **account:** 新增 Roblox 账号快捷登录码登录：显示 6 位登录码与二维码并轮询确认，登录后右上角显示头像与名称（未登录时隐藏）
* **friends:** 新增独立好友小窗（Steam 风格卡片列表）：按置顶 / 游戏中 / 在线 / 离线分组，可一键加入好友所在服务器，右键可置顶、查看个人资料与复制用户名
* **account:** 登录后启动 Player / Studio 时自动把当前会话写入 Roblox 客户端登录缓存，使客户端自动以同一账号登录
* **history:** 游戏历史按游戏聚合：同一游戏的其它场景以场景名折叠在所属游戏下，游戏行显示总时长与主场景时长，展开后可查看各场景时长与会话数
* **ui:** 导航「渠道与缓存」更名为「更新与缓存」


### 修复

* **fonts:** 修复点击「导入字体」无反应的问题（WebView2 内嵌文件选择器无法弹出，改用系统文件对话框并新增受控读取命令），FastFlags 与完整备份的导入也一并改用系统文件对话框

## [0.3.0-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.2.1-alpha...v0.3.0-alpha) (2026-12-20)


### 新功能

* **overlay:** 回放时长可调（30 秒 / 1 / 1.5 / 2 / 3 / 5 / 10 分钟，默认 2 分钟），录制与自动回放共用该设置
* **overlay:** 游戏内菜单（Alt+F）新增服务器信息：服务器类型（公开 / 预留 / 私人 / 非公开）、服务器 IP、Ping、FPS 与地区
* **appearance:** 新增背景图片设置，可分别为启动器界面与启动窗口设置背景，支持自动 / 平铺 / 居中 / 拉伸、模糊（0–30 px）与不透明度（0–100%）
* **history:** 新增「游戏历史」页，记录每个游戏的累计游玩时长、会话次数与最近会话，并支持一键清空
* **deployment:** 首页「启动 Roblox」折叠菜单新增「强制重装 Roblox Player」与「强制重装 Roblox Studio」
* **tools:** 工具页扫描 / 导出区域与设置分组间距修正

## [0.2.1-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.2.0-alpha...v0.2.1-alpha) (2026-12-20)


### 新功能

* **tools:** 工具页改为工具卡片首页，点击卡片进入音频 / 图像提取工具，并支持一键返回
* **tools:** 扫描结果默认折叠且默认全选，可直接一键导出全部；需要时点「展开列表」逐个选择
* **tools:** 音频列表支持实时试听（`vstaraudio` 协议，支持拖动进度），图像卡片支持点击缩略图大图预览
* **deployment:** 新增「自动更新启动器」开关，可关闭启动器自动检查与下载更新，仍可手动检查或选择版本

## [0.2.0-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.1.5-alpha...v0.2.0-alpha) (2026-12-20)


### 新功能

* **tools:** 新增「工具」标签页，提供 Roblox 游戏音频提取
* **tools:** 扫描 `rbx-storage`（RBXH 封装）、临时缓存与客户端内置音效，识别 OGG / MP3 / WAV / FLAC 音频与时长
* **tools:** 识别结果支持按时间（今天 / 昨天 / 近 7 天 / 近 30 天 / 更早）或时长（短音效 / 中等 / 长音频 / 超长）分组查看与搜索
* **tools:** 按 `日期 / 时长` 分文件夹转码导出为 OGG 或 MP3，支持进度显示与取消
* **tools:** 一键清空音频缓存，随后只识别游戏新加载的声音，便于缩小检索范围
* **tools:** 新增「Roblox 图像与印花提取」，识别缓存中的 PNG / WebP / JPEG / GIF / BMP 并解析尺寸
* **tools:** 图像结果支持按时间或尺寸（小图标 / 常规图 / 大图 / 超大图）分组、搜索与多选
* **tools:** 图像可按原始格式或转码为 PNG / JPG 按 `日期 / 尺寸` 分文件夹导出，缩略图通过 `vstarimage` 协议预览
* **tools:** 一键清空图像缓存，缩小之后的检索范围

## [0.1.5-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.1.4-alpha...v0.1.5-alpha) (2026-12-19)


### 问题修复

* 为启动器、安装向导和官网下载接入 GH Proxy 加速与直连回退 ([f70de8f](https://github.com/IFIAnder/VStarstrap/commit/f70de8fd649a98d5d327e403f4dbbdc0df05ddb2))
* 修复 B 站扫码登录与状态反馈，区分 HUD 实时 Ping 和建连耗时 ([e57a2e4](https://github.com/IFIAnder/VStarstrap/commit/e57a2e4115108818fc6d83a22d4542e146788df5))

## [0.1.4-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.1.3-alpha...v0.1.4-alpha) (2026-12-19)


### 新功能

* **deployment:** add custom Roblox version picker and downloader ([388e80a](https://github.com/IFIAnder/VStarstrap/commit/388e80a7d621ef3dfafb8a800622b1d7c7c21840))


### 文档更新

* simplify README tone and remove defensive caveats ([053c35c](https://github.com/IFIAnder/VStarstrap/commit/053c35cb648d5e7b345bd7ce8b1af8b1b17adfac))


### 杂项

* **release:** bump patch version while preserving -alpha suffix ([593099e](https://github.com/IFIAnder/VStarstrap/commit/593099e60e81018b85e57a00be364f39f54c16e2))
* **release:** use alpha1 prerelease numbering ([14cfc1e](https://github.com/IFIAnder/VStarstrap/commit/14cfc1eb7ea6ea908fbfeeb318e1074af12d7074))

## [0.1.3-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.1.2...v0.1.3-alpha) (2026-12-19)


### 问题修复

* 修复启动器自动更新、Player 即时更新与 HUD 性能采集和对齐 ([ee8273e](https://github.com/IFIAnder/VStarstrap/commit/ee8273e7fa51a949c3f0b3640c50e90583a87107))

## [0.1.2](https://github.com/IFIAnder/VStarstrap/compare/v0.1.1-alpha...v0.1.2) (2026-12-19)


### 新功能

* **overlay:** 重构游戏内状态胶囊、控制面板与灵动岛通知 ([9275ec5](https://github.com/IFIAnder/VStarstrap/commit/9275ec5393b28d90acebf3e63b278dd7404fe8fa))


### 文档更新

* add project status notice to README ([374bd99](https://github.com/IFIAnder/VStarstrap/commit/374bd995bf9b7995c9568157adf7b081b0889419))
* **website:** add project origin note and Discussions/Issues/PR links ([a15cb2f](https://github.com/IFIAnder/VStarstrap/commit/a15cb2f015597688a3d7dbc25ff05164f618a49d))

## [0.1.1-alpha](https://github.com/IFIAnder/VStarstrap/compare/v0.1.0...v0.1.1-alpha) (2026-12-18)


### 新功能

* add native Roblox overlay, automatic replay and RB-Linker ([bd9b3e7](https://github.com/IFIAnder/VStarstrap/commit/bd9b3e75a8def93f3740e42c06596099f6906a26))
* **installer:** add VStarstrap installer UI ([9412f76](https://github.com/IFIAnder/VStarstrap/commit/9412f76e6a1e28e77fdcdf4fb0695603ec30707d))
* **installer:** bundle LGPL ffmpeg.exe inside Windows setup package ([82f400b](https://github.com/IFIAnder/VStarstrap/commit/82f400b870eb46c9a98ed274f6dfd51399c3b3e2))
* **installer:** run the VStarstrap wizard for Windows setup and removal ([22653a4](https://github.com/IFIAnder/VStarstrap/commit/22653a4edb4ab4989d221a024596317d77ab18f2))
* **release:** use alpha prereleases before 1.0 ([a696ba8](https://github.com/IFIAnder/VStarstrap/commit/a696ba800eae427a3acd243a83e3f56e1e44fbbf))
* **ui:** upgrade to official M3E components and add beginner-friendly launcher features ([4385821](https://github.com/IFIAnder/VStarstrap/commit/438582186e3e137bba581262ddc28ded30d460dc))
* **update:** add GitHub Releases update check to launcher and installer ([d4310e0](https://github.com/IFIAnder/VStarstrap/commit/d4310e0f7ec2a0c4780132ca371e759fc10a7ae5))


### 问题修复

* **app:** disable DevTools in release builds ([2d56b93](https://github.com/IFIAnder/VStarstrap/commit/2d56b93cacf680fc4246174849ac04e8c5bc5b3b))
* **build:** use tar.exe to extract FFmpeg archive on Windows ([98c5a9c](https://github.com/IFIAnder/VStarstrap/commit/98c5a9c83d706018c5a321a0fee95c400ff17af3))
* **installer:** canonicalize shortcut target paths for 8.3 short names ([fee6b55](https://github.com/IFIAnder/VStarstrap/commit/fee6b554304c6b62a610a0345adadef6f89b25cc))


### 文档更新

* **installer:** polish README ([488b741](https://github.com/IFIAnder/VStarstrap/commit/488b741801cd33ad0b31a60ac241d3f20bfbf03c))
* remove emojis from README ([2b8def5](https://github.com/IFIAnder/VStarstrap/commit/2b8def5a18495c49135064feca69158b0c67ec83))
* restore hero badges and split guide to docs/GUIDE.md ([f9fa76d](https://github.com/IFIAnder/VStarstrap/commit/f9fa76d0285abdec227dc673654dd168fcf19f53))
* rewrite README ([1f21a8d](https://github.com/IFIAnder/VStarstrap/commit/1f21a8d9206399dc960b3772656da1d405e31c71))
* simplify README ([438d309](https://github.com/IFIAnder/VStarstrap/commit/438d3095e850bf94192ff6d6de71be0e5e48e72b))
