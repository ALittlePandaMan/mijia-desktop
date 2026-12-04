<h1 align="center">米家桌面版 · Mijia Desktop for Windows</h1>

<p align="center">在 Windows 上按房间控制智能家居设备、固定桌面小组件，或同屏查看多路米家摄像头。</p>

<p align="center"><strong>简体中文</strong> · <a href="README.en.md" lang="en">English</a></p>

<p align="center">
  <a href="https://github.com/ALittlePandaMan/mijia-desktop/releases/latest"><img alt="最新版本" src="https://img.shields.io/github/v/release/ALittlePandaMan/mijia-desktop?style=for-the-badge&amp;label=release&amp;color=2563eb"></a>
  <a href="https://github.com/ALittlePandaMan/mijia-desktop/releases"><img alt="累计下载量" src="https://img.shields.io/github/downloads/ALittlePandaMan/mijia-desktop/total?style=for-the-badge&amp;label=downloads&amp;color=0e7490"></a>
</p>

<p align="center">
  <a href="https://github.com/ALittlePandaMan/mijia-desktop/releases/latest"><strong>下载 Windows 版</strong></a> ·
  <a href="https://mijia.panda626.site/">官网</a> ·
  <a href="https://mijia.panda626.site/demo/">在线演示</a> ·
  <a href="docs/MCP.md">MCP 指南</a> ·
  <a href="https://github.com/ALittlePandaMan/mijia-desktop/issues">反馈</a>
</p>

> [!NOTE]
> 正式版支持 **Windows 10 / 11（x64）**，运行需要 Microsoft Edge WebView2 Runtime。

米家 Desktop 是为 Xiaomi Home（Mi Home）用户开发的第三方开源米家客户端。用手机米家 App 扫码，就能在电脑上管理同一账号的家庭和设备，也可以通过内置的 MCP 服务连接 AI 助手。

![米家 Desktop 首页，上方切换家庭与房间，下方查看和控制设备卡片](docs/screenshots/home.webp)

## 核心功能

- **设备管理**可按家庭和房间查看设备、读数和详情，也可直接通过卡片控制设备。卡片可以拖动排序；支持额外快捷项或读数的型号可设为大卡片。
- **米家桌面小组件**可以把常用设备卡片固定在 Windows 桌面。每台显示器都能独立设置栅格、留白和布局。[桌面卡片指南](docs/DESKTOP_WIDGETS.md)
- **米家监控**可全屏查看当前家庭或多个家庭的摄像头。支持的型号还可回看、对讲、截图和录像。[视频播放与兼容性](docs/VIDEO_PLAYBACK.md)
- **米家 MCP 集成**通过 Model Context Protocol 让兼容的 AI 助手控制设备、查询读数或启动场景。设备匹配和操作由米家云端处理。[MCP 接入说明](docs/MCP.md)
- **插件商店**可搜索、安装和管理独立插件。

### 多路摄像机监控

![米家 Desktop 监控模式，四路摄像机画面按两行两列排列](docs/screenshots/monitor.webp)

截图使用模拟设备与合成监控画面。

## 下载与使用

从 GitHub Releases 下载米家电脑版，可选择 Windows x64 安装版或便携版。[最新 Release](https://github.com/ALittlePandaMan/mijia-desktop/releases/latest)

- **安装版**（`.exe`）运行安装程序，缺少 WebView2 时会引导安装。
- **便携版**（`.zip`）完整解压，再运行目录中的 `mijia-desktop.exe`。

用手机上的米家 App 扫码确认登录，再选择家庭。设备功能取决于型号、固件和账号权限。[平台支持与数据说明](docs/PLATFORMS.md) · [应用内更新](docs/APP_UPDATES.md)

[设备适配](docs/DEVICE_COVERAGE.md)

## 插件

在 **设置 → 插件 → 商店** 搜索插件名称并安装。也可粘贴 GitHub 仓库或 Release 链接，点击 **查看插件**，或通过 **本地上传** 选择发行附件里的 `mijia-plugin.zip`。安装后到 **已安装** 启用插件，点击齿轮可配置插件或管理版本。

例如，搜索 **MCHOSE HUB** 可以安装迈从鼠标与键盘插件，支持兼容型号的 USB 有线和 2.4G 接收器连接。米家 Desktop v0.1.4 支持插件 API v2，也可继续使用 API v1 插件。MCHOSE HUB v0.1.1 使用 API v2，旧客户端通过商店仍可安装 v0.1.0。 [MCHOSE HUB v0.1.1](https://github.com/ALittlePandaMan/mijia-desktop-plugin-MCHOSE-HUB/releases/tag/v0.1.1) · [插件商店收录目录](https://github.com/ALittlePandaMan/mijia-desktop-plugin-registry)

开发者可用 SDK 和示例编写插件，通过清单声明权限、配置、操作和设备卡片。打包后即可独立安装。发布 GitHub Release 并提交目录收录后，用户便可在商店按名称搜索。 [插件开发](docs/PLUGIN_DEVELOPMENT.md) · [发布与商店收录](docs/PLUGIN_PUBLISHING.md)

## 从源码运行

[![构建状态](https://github.com/ALittlePandaMan/mijia-desktop/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ALittlePandaMan/mijia-desktop/actions/workflows/ci.yml)

米家 Windows 客户端基于 Tauri 2、Rust 和 TypeScript。安装 Git、Node.js、Rust 及 [Tauri 系统依赖](https://v2.tauri.app/start/prerequisites/)后，运行以下命令启动开发客户端。

```bash
git clone https://github.com/ALittlePandaMan/mijia-desktop.git
cd mijia-desktop
npm ci
npm run tauri -- dev
```

## 反馈与许可

查看 [更新日志](CHANGELOG.md)，或在 [GitHub Issues](https://github.com/ALittlePandaMan/mijia-desktop/issues) 提交版本号、系统版本和脱敏后的复现步骤。

米家 Desktop 是独立第三方客户端，与小米或米家无隶属关系。原创代码采用 [MIT 许可](LICENSE)。第三方素材、字体及依赖遵循各自许可，详见 [第三方声明](docs/THIRD_PARTY_NOTICES.md)。
