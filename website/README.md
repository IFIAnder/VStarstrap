# VStarStrap 官网

简体中文首页 `/` 与下载页 `/download/`，英文首页 `/en/` 与下载页 `/en/download/`。Vite 构建时生成完整 HTML，网页端只负责主题、交互和版本查询。官网不加载 Tauri、访问本机的启动器配置或分发本地测试包。

## 本地预览

在本目录执行，推荐 Node.js 24：

```sh
npm ci
npm run dev
# 或预览生产构建
npm run build
npm run preview
```

开发和预览均使用与线上相同的 `/api/release` 处理器。请通过 HTTP 打开，不要双击 HTML 文件。四个入口文件中的标记交给 `vite.config.js` 处理，正文模板在 `src/components/`，中英文文案在 `src/locales/`。

## Vercel

1. 将包含本目录的 Git 仓库导入 Vercel，设置 **Root Directory** 为 `website`。不要选用仓库根目录的桌面端构建。
2. Framework 选 **Vite**，Install Command 为 `npm ci`，Build Command 为 `npm run build`，Output Directory 为 `dist`。使用 Node.js 24；普通构建无需安装 Chrome、Rust、桌面端依赖或读取父目录。
3. 如已确定正式域名，将 `SITE_URL` 设置为带 `https://` 的站点根地址，并重新构建。未设置时，使用 `VERCEL_PROJECT_PRODUCTION_URL` 生成 canonical、双语替代链接和分享图地址。两者皆无时本地使用相对站点路径且不输出 canonical。
4. 先检查 Preview 的四个页面、语言切换和 `/api/release`，再按需发布。`api/release.js` 作为 Vercel Function 与静态页面一起部署；只上传 `dist` 不会部署版本接口。无需 SPA 重写或 GitHub 密钥。

## 发布安装包

版本接口并行读取 `IFIAnder/VStarStrap` 的最新正式 Release 和最近 20 条发布记录。测试版选取其中发布时间最新、已提供安装包的公开预发布版本，忽略草稿。上传完成且非空的 `VStarStrap_<版本>_x64-setup.exe` 必须来自该仓库、该标签的 Releases 下载路径。标签使用字母、数字、下划线、点、加号或连字符，例如 `v0.1.1-alpha`。安装包随 GitHub Release 发布，不要放进网站的 `public` 目录。

`/api/release` 顶层字段仍表示正式版，可下载的测试版放在可选的 `preview` 中。两者都可用时正式版排在前面，分别展示安装包、日期、大小、更新说明及可用的 SHA-256。只有测试版时直接显示「下载测试版」和稳定性提醒。两者都不可用时显示构建指引、版本记录或重试入口。正常响应配置 300 秒 Vercel CDN 缓存，错误和部分失败不缓存。

下载页保留 GitHub 直连。有 GitHub SHA-256 且文件名与标签一致时，正式版和测试版还会显示「GH Proxy 加速」。只有点击该链接才会访问 `gh-proxy.org`，不会将版本查询或校验值来源切换到第三方。

## 主题与素材维护

- 主题选择保存在本站 `localStorage` 中，八种颜色与明暗模式在首页、下载页、浏览器图标和截图之间共享。未手选模式时跟随系统。截图展示的是现有中文客户端，游戏名、画面和回放通知为演示示例。
- 主题种子见 `src/seeds.js`。每套图标由启动器自己的 `VStarStrapMonet` 生成。`src/styles/palettes.css` 和 `public/screenshots/` 是已提交即可使用的预生成资源；实际页面只加载所选配色对应的图集。不要直接手改生成的 CSS。
- 如需更新界面素材：先在仓库根目录运行桌面前端 `npm run build`，再在此目录执行 `npm run capture`。脚本使用隔离浏览器上下文和匿名示例状态，仅读取本地页面，不启动游戏或安装程序。建议使用 Windows 和 Chrome；也可设置 `CHROME_BIN` 指向 Chromium 可执行文件。
- 修改中文文案后运行 `npm run fonts`，从启动器的三个字体生成 WOFF2 子集。许可说明保留于 `public/fonts/`。素材更新命令不参与 Vercel 构建流程。

## 检查

```sh
npm test
npm run build
npm run test:ui
```

接口测试使用固定数据。浏览器测试使用已安装的 Chrome（可用 `CHROME_BIN` 指定），覆盖 320–1920px 的四个页面、八组明暗配色、图标与截图一致性、键盘操作、主题记忆、版本状态、重试和复制校验值。截图输出到本地 `test-results/`，不会随站点发布。浏览器测试中模拟版本响应，不下载或运行任何软件。
