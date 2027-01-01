<h1 align="center">米家桌面版 · Mijia Desktop</h1>

<p align="center">在电脑上按房间控制智能家居设备、固定桌面小组件，或同屏查看多路米家摄像头。</p>

<p align="center"><strong>简体中文</strong> · <a href="README.en.md" lang="en">English</a></p>

<p align="center">
  <a href="https://github.com/ALittlePandaMan/mijia-desktop/releases/latest"><img alt="最新版本" src="https://img.shields.io/github/v/release/ALittlePandaMan/mijia-desktop?style=for-the-badge&amp;label=release&amp;color=2563eb"></a>
  <a href="https://github.com/ALittlePandaMan/mijia-desktop/releases"><img alt="累计下载量" src="https://img.shields.io/github/downloads/ALittlePandaMan/mijia-desktop/total?style=for-the-badge&amp;label=downloads&amp;color=0e7490"></a>
</p>

<p align="center">
  <a href="https://github.com/ALittlePandaMan/mijia-desktop/releases/latest"><strong>下载桌面版</strong></a> ·
  <a href="https://mijia.panda626.site/">官网</a> ·
  <a href="https://mijia.panda626.site/guide/">使用指南</a> ·
  <a href="https://mijia.panda626.site/download/">分平台下载</a> ·
  <a href="https://mijia.panda626.site/demo/">在线演示</a> ·
  <a href="https://mijia.panda626.site/mcp/">MCP 指南</a> ·
  <a href="https://mijia.panda626.site/feedback/">问题反馈</a>
</p>

米家 Desktop 是为 Xiaomi Home（Mi Home）用户开发的第三方开源米家客户端。用手机米家 App 扫码，就能在电脑上管理同一账号的家庭和设备，也可以通过内置的 MCP 服务连接 AI 助手。

![米家 Desktop 首页，上方切换家庭与房间，下方查看和控制设备卡片](docs/screenshots/home.webp)

## 下载与使用

正式版主要支持 **Windows 10 和 11（x64）**，需要 Microsoft Edge WebView2 Runtime。请从 GitHub 下载对应的安装包。 [下载桌面版](https://github.com/ALittlePandaMan/mijia-desktop/releases/latest)

- **安装版**（`.exe`）运行安装程序，确认一次管理员授权。仅 x64 安装版包含遥测服务。系统具备 .NET Framework 4.7.2 或更高版本时，安装程序注册只读遥测服务，并按需获取 PawnIO 驱动。系统运行时不足时，应用仍可安装，遥测使用 Windows 用户态接口或已开启的 AIDA64 共享内存。缺少 WebView2 时，安装程序会引导安装。
- **便携版**（`.zip`）完整解压后运行 `mijia-desktop.exe`。可复用已安装的遥测服务，否则使用 Windows 用户态接口及已开启的 AIDA64 共享内存。
- **Windows ARM64 实验版**提供原生安装包、便携版和同架构更新，不含 x64 遥测服务与 PawnIO。
- **Linux 实验版**提供 x64 和 ARM64 的 DEB、RPM 包，需 WebKitGTK 4.1 和 Secret Service。
- **macOS 12 及以上实验版**提供 Intel 与 Apple Silicon 的 DMG 和应用归档。应用采用临时签名，未经 Apple 公证。请先核对来源和 SHA-256，首次打开若被拦截，在**系统设置 → 隐私与安全性**中选择**仍要打开**。

Linux 官方 DEB/RPM 和 macOS 应用包均支持应用内签名检查与更新（Linux 更新需管理员授权；macOS 因未公证，更新后可能需再次确认钥匙串权限或重新登录），并包含实验性的桌面卡片、应用运行期系统通知、全屏监控防息屏与内置 FFmpeg 兼容软解；Windows 硬件代理、遥测服务和退出后后台通知守护进程仍仅限 Windows，Linux 桌面卡片受桌面环境限制（GNOME Wayland 下窗口底层定位受限）。可用安装包以最新正式版页面为准。

打开客户端后，将 **服务器地区** 设为手机米家 App 使用的地区，再用手机扫码，确认登录并选择家庭。可用功能取决于设备型号、固件和账号权限。 [平台支持与数据说明](docs/PLATFORMS.md) · [应用内更新](docs/APP_UPDATES.md)

[设备适配](docs/DEVICE_COVERAGE.md)

在受限网络中，打开 **设置 → 网络** 可配置米家登录和云端请求。选择 **跟随系统** 或 **直接连接** 即可生效。选择 **自定义代理** 时，填写包含端口的 HTTP 或 HTTPS 代理地址，按需填写用户名和密码，再点击地址右侧的 **保存**。代理凭据保存在系统凭据管理器中。切换到其他连接方式后，重新使用自定义代理需要再次填写。局域网设备仍直接连接。尚未登录时也可从系统托盘打开设置。

## 核心功能

- **设备管理**可按家庭和房间查看设备、读数和详情，也可直接通过卡片控制设备。可在支持功率计量的插座卡片上查看当前功率。可拖动卡片调整顺序。支持额外快捷项或读数的型号可设为大卡片。
- **米家桌面小组件**可以把常用设备卡片固定在桌面（Windows 正式支持，macOS 与 Linux 提供实验性适配）。每台显示器都能独立设置栅格、留白和布局。[桌面卡片指南](docs/DESKTOP_WIDGETS.md)
- **米家监控**可全屏查看当前家庭或多个家庭的摄像头。支持的型号还可回看、对讲、截图和录像。播放失败时，可打开 **脱敏诊断** 并点击 **复制 JSON**。[视频播放与兼容性](docs/VIDEO_PLAYBACK.md)
- **米家 MCP 集成**通过 Model Context Protocol 让兼容的 AI 助手控制米家与已启用插件的设备、查询读数或启动场景（固定十个工具，米家设备匹配和操作由米家云端处理）。[MCP 接入说明](docs/MCP.md)
- **插件系统（Plugin API v3）**支持通过内置商店、GitHub Release 链接或本地压缩包安装独立插件，扩展外设、跨生态智能家居与本机硬件控制，并与首页卡片、桌面卡片和 MCP 协同工作。

### 多路摄像机监控

![米家 Desktop 监控模式，四路摄像机画面按两行两列排列](docs/screenshots/monitor.webp)

截图使用模拟设备与合成监控画面。

## 插件

1. 打开 **设置 → 插件 → 商店**，浏览并安装适配当前系统的插件。也可以在搜索框粘贴公开 GitHub 仓库、Release 标签或 `.zip` 链接后点击 **查看插件**，或点击 **本地上传** 导入 `mijia-plugin.zip`（开发者可点击 **本地目录** 挂载源码并热重载）。
2. 安装后在 **已安装** 启用插件，点击右侧齿轮图标设置设备显示房间、查看设备、热重载或查看日志。

从 0.1.10 或更早版本升级时，请重新安装对应的 Plugin API v3 插件。旧版 v1、v2 插件包无法运行。插件可包含原生程序，请只安装信任的插件。开启 MCP 服务后，已启用插件的设备默认可供助手查询与控制，米家家庭勾选范围不适用于插件设备。

开发者可参考 SDK、离线 CLI 校验器与内置示例编写、测试并独立发布插件，提交收录后即可在商店搜索。 [插件开发](docs/PLUGIN_DEVELOPMENT.md) · [详情页积木](docs/PLUGIN_CUSTOM_DETAIL.md) · [发布与商店收录](docs/PLUGIN_PUBLISHING.md)

## 从源码运行

[![构建状态](https://github.com/ALittlePandaMan/mijia-desktop/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ALittlePandaMan/mijia-desktop/actions/workflows/ci.yml)

米家 Desktop 基于 Tauri 2、Rust 和 TypeScript。安装 Git、Node.js、Rust 及 [Tauri 系统依赖](https://v2.tauri.app/start/prerequisites/)后，运行以下命令启动开发客户端。

```bash
git clone https://github.com/ALittlePandaMan/mijia-desktop.git
cd mijia-desktop
npm ci
npm run tauri -- dev
```

构建 Windows x64 安装包时，先用 .NET SDK 10.0.404 运行 `pwsh -File scripts/stage-windows-telemetry.ps1` 准备遥测服务，再按[发布维护](docs/RELEASING.md)叠加 `tauri.windows-x64.conf.json` 打包。

## 反馈与许可

遇到设备显示或控制问题时，打开 **设置 → 关于 → 问题反馈**，选择设备并描述问题。可添加最多三张截图。请先遮挡截图和描述中的个人信息，再点击 **点击反馈 → 确认反馈**。

客户端会一并提交脱敏的设备规格、读数和异常诊断。原始反馈仅管理员可见。可在[官网问题反馈页](https://mijia.panda626.site/feedback/)查看经审核公开的内容、截图和处理进度。

查看 [更新日志](CHANGELOG.md)，或在 [GitHub Issues](https://github.com/ALittlePandaMan/mijia-desktop/issues) 提交版本号、系统版本和脱敏后的复现步骤。

米家 Desktop 是独立第三方客户端，与小米或米家无隶属关系。原创代码采用 [MIT 许可](LICENSE)。第三方素材、字体及依赖遵循各自许可，详见 [第三方声明](docs/THIRD_PARTY_NOTICES.md)。

## Star 趋势

<a href="https://www.star-history.com/#ALittlePandaMan/mijia-desktop&amp;Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=ALittlePandaMan/mijia-desktop&amp;type=Date&amp;theme=dark">
    <img alt="GitHub Star 数量随时间的变化" src="https://api.star-history.com/svg?repos=ALittlePandaMan/mijia-desktop&amp;type=Date">
  </picture>
</a>
