<h1 align="center">Mijia Desktop · Xiaomi Home desktop client</h1>

<p align="center">Control smart home devices by room, pin desktop widgets and watch multiple Xiaomi cameras on one screen.</p>

<p align="center"><a href="README.md" lang="zh-CN">简体中文</a> · <strong>English</strong></p>

<p align="center">
  <a href="https://github.com/ALittlePandaMan/mijia-desktop/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/ALittlePandaMan/mijia-desktop?style=for-the-badge&amp;label=release&amp;color=2563eb"></a>
  <a href="https://github.com/ALittlePandaMan/mijia-desktop/releases"><img alt="Total downloads" src="https://img.shields.io/github/downloads/ALittlePandaMan/mijia-desktop/total?style=for-the-badge&amp;label=downloads&amp;color=0e7490"></a>
</p>

<p align="center">
  <a href="https://github.com/ALittlePandaMan/mijia-desktop/releases/latest"><strong>Download the app</strong></a> ·
  <a href="https://mijia.panda626.site/en/">Website</a> ·
  <a href="https://mijia.panda626.site/en/guide/">User guide</a> ·
  <a href="https://mijia.panda626.site/en/download/">Platform downloads</a> ·
  <a href="https://mijia.panda626.site/demo/">Live demo</a> ·
  <a href="https://mijia.panda626.site/en/mcp/">MCP guide</a> ·
  <a href="https://mijia.panda626.site/feedback/?lang=en">Feedback</a>
</p>

Mijia Desktop (米家桌面版) is an independent, open-source client for Xiaomi Home, also known as Mi Home. Scan the sign-in QR code with the mobile app to access the homes and devices on your Xiaomi account. The built-in Model Context Protocol (MCP) server also connects compatible AI assistants to your smart home.

![Mijia Desktop home screen with a room selector and device control cards](docs/screenshots/home.webp)

## Download and get started

Mijia Desktop supports **Windows 10 and 11 (x64)** and requires Microsoft Edge WebView2 Runtime. Get the installer or portable ZIP from GitHub. [Download the app](https://github.com/ALittlePandaMan/mijia-desktop/releases/latest)

- **Installer (`.exe`).** Run setup and confirm the administrator prompt once. Only x64 setup includes the telemetry service. On x64 systems with .NET Framework 4.7.2 or newer, setup registers the read-only telemetry service and fetches the PawnIO driver when needed. The app still installs on systems with an older framework and uses Windows user-mode APIs or AIDA64 shared memory when enabled. Setup can install WebView2 when needed.
- **Portable (`.zip`).** Extract the entire archive and run `mijia-desktop.exe`. The app can use an installed telemetry service, or fall back to Windows user-mode APIs and AIDA64 shared memory when enabled.
- **Windows ARM64 (experimental)** offers native setup and portable packages with matching updates. It excludes the x64 telemetry service and PawnIO.
- **Linux (experimental)** provides x64 and ARM64 DEB and RPM packages. Install WebKitGTK 4.1 and enable Secret Service.
- **macOS 12+ (experimental)** offers Intel and Apple Silicon DMG and app archives. The app uses an ad-hoc signature and is not notarized. Verify the source and SHA-256 before opening. If blocked, try opening once, then choose **System Settings → Privacy & Security → Open Anyway**.

Official Linux DEB/RPM packages and macOS `.app` builds support signed in-app update checks and updates (Linux requires administrator authorization; because macOS uses ad-hoc signing without notarization, updating may prompt for Keychain access or require signing in again), and include experimental desktop widgets, in-app system notifications while running or minimized to the tray, fullscreen monitor keep-awake and the bundled FFmpeg software decoder. The Windows hardware broker, telemetry service and post-exit background notification daemon remain Windows-only, and Linux desktop widget layering varies by desktop environment (GNOME Wayland restricts client window positioning). Choose a file listed on the latest release page.

Set **Server region (服务器地区)** to match the Xiaomi Home mobile app, scan the QR code with your phone, confirm sign-in, and choose a home. Available controls depend on the device model, firmware, and account permissions. [Platform support and data](docs/PLATFORMS.md) · [In-app updates](docs/APP_UPDATES.md) · [Device coverage](docs/DEVICE_COVERAGE.md)

On restricted networks, open **Settings → Network (设置 → 网络)** to configure Xiaomi Home sign-in and cloud requests. **System (跟随系统)** and **Direct (直接连接)** take effect immediately. For **Custom proxy (自定义代理)**, enter an HTTP or HTTPS proxy address with a port, add a username and password if needed, and select **Save (保存)** next to the address. The app stores proxy credentials in the system credential manager. Switching away from the custom proxy clears its settings, so you’ll need to re-enter them to use it again. Local devices still connect directly. You can open Settings from the system tray before signing in.

## Features

- **Device control.** Browse homes and rooms, check readings and control supported devices from their cards. Supported metered outlets show current power on the card. Drag cards to reorder them. Models with extra shortcuts or readings can use a larger card.
- **Desktop widgets.** Pin device cards to the desktop (full support on Windows, experimental support on macOS and Linux) and configure the grid, spacing and layout separately for each monitor. [Desktop widgets guide](docs/DESKTOP_WIDGETS.md)
- **Multi-camera monitoring.** View cameras from one or more homes together in full screen. Supported models also offer playback, two-way audio, snapshots and recording. If playback fails, open **Diagnostics (脱敏诊断)** and select **Copy JSON (复制 JSON)**. [Video playback and compatibility](docs/VIDEO_PLAYBACK.md)
- **MCP integration.** Ask a compatible AI assistant to control Xiaomi Home and enabled plugin devices, read sensors, or run scenes through ten fixed tools. Xiaomi Home's cloud service matches and executes MiJia commands. [MCP setup](docs/MCP.md)
- **Plugin platform (Plugin API v3).** Install independent plugins from the store, GitHub Release links, or local ZIP packages to add peripherals, cross-ecosystem smart home bridges, and PC hardware controls across the home grid, desktop widgets, and MCP.

### Multi-camera view

![Mijia Desktop monitor mode displaying four cameras in a two-by-two grid](docs/screenshots/monitor.webp)

The screenshots use simulated devices and synthetic camera footage.

## Plugins

1. Open **Settings → Plugins → Store** (**设置 → 插件 → 商店**) to browse and install plugins compatible with your current system. You can also paste a public GitHub repository, Release tag, or direct `.zip` link into the search box and click **View plugin** (**查看插件**), click **Local upload** (**本地上传**) to import `mijia-plugin.zip`, or click **Local directory** (**本地目录**) for local hot-reload development.
2. Enable the plugin under **Installed** (**已安装**), then click the gear button to pick a display room, open devices, hot-reload, or inspect logs.

When upgrading from 0.1.10 or earlier, install the matching Plugin API v3 packages. Older v1 and v2 packages cannot run. Plugins may include native programs, so install only plugins you trust. Enabling MCP lets the assistant query and control devices from enabled plugins by default. Xiaomi Home selections do not restrict plugin devices.

Use the SDK, offline CLI validator, and built-in reference plugins to build, test, and publish plugins independently. Once listed in the catalog, users can search for them in the store. [Plugin development (Chinese)](docs/PLUGIN_DEVELOPMENT.md) · [Detail blocks guide (Chinese)](docs/PLUGIN_CUSTOM_DETAIL.md) · [Publishing and store listings (Chinese)](docs/PLUGIN_PUBLISHING.md)

## Run from source

[![Build status](https://github.com/ALittlePandaMan/mijia-desktop/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ALittlePandaMan/mijia-desktop/actions/workflows/ci.yml)

The client is built with Tauri 2, Rust and TypeScript. Install Git, Node.js, Rust and the [Tauri system prerequisites](https://v2.tauri.app/start/prerequisites/), then run the following commands.

```bash
git clone https://github.com/ALittlePandaMan/mijia-desktop.git
cd mijia-desktop
npm ci
npm run tauri -- dev
```

To build the Windows x64 installer, use .NET SDK 10.0.404 and run `pwsh -File scripts/stage-windows-telemetry.ps1` to stage the telemetry service before applying `tauri.windows-x64.conf.json` as described in the [build guide](docs/RELEASING.md).

## Feedback and license

If a device displays incorrect information or a control fails, go to **Settings → About → Feedback (设置 → 关于 → 问题反馈)**. Select the device, describe the issue and attach up to three screenshots. Remove personal information from your text and images before selecting **Send feedback (点击反馈)** and **Confirm (确认反馈)**.

The app includes redacted device specifications, readings and diagnostic details. Only administrators can see the original submission. Visit the [feedback page](https://mijia.panda626.site/feedback/?lang=en) to see reports and screenshots approved for publication and track their progress.

Read the [changelog](CHANGELOG.md) or report an issue with the app version, operating system version and steps to reproduce. Remove personal information before posting. [GitHub Issues](https://github.com/ALittlePandaMan/mijia-desktop/issues)

Mijia Desktop is a third-party project unaffiliated with Xiaomi. The original code is distributed under the [MIT license](LICENSE). Assets, fonts and dependencies retain their respective licenses. [Third-party notices](docs/THIRD_PARTY_NOTICES.md)

## Star history

<a href="https://www.star-history.com/#ALittlePandaMan/mijia-desktop&amp;Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=ALittlePandaMan/mijia-desktop&amp;type=Date&amp;theme=dark">
    <img alt="GitHub stars over time" src="https://api.star-history.com/svg?repos=ALittlePandaMan/mijia-desktop&amp;type=Date">
  </picture>
</a>
