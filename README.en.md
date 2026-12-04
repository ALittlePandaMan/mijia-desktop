<h1 align="center">Mijia Desktop · Xiaomi Home desktop client for Windows</h1>

<p align="center">Control smart home devices by room, pin desktop widgets and watch multiple Xiaomi cameras on one screen.</p>

<p align="center"><a href="README.md" lang="zh-CN">简体中文</a> · <strong>English</strong></p>

<p align="center">
  <a href="https://github.com/ALittlePandaMan/mijia-desktop/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/ALittlePandaMan/mijia-desktop?style=for-the-badge&amp;label=release&amp;color=2563eb"></a>
  <a href="https://github.com/ALittlePandaMan/mijia-desktop/releases"><img alt="Total downloads" src="https://img.shields.io/github/downloads/ALittlePandaMan/mijia-desktop/total?style=for-the-badge&amp;label=downloads&amp;color=0e7490"></a>
</p>

<p align="center">
  <a href="https://github.com/ALittlePandaMan/mijia-desktop/releases/latest"><strong>Download for Windows</strong></a> ·
  <a href="https://mijia.panda626.site/">Website</a> ·
  <a href="https://mijia.panda626.site/demo/">Live demo</a> ·
  <a href="docs/MCP.md">MCP guide</a> ·
  <a href="https://github.com/ALittlePandaMan/mijia-desktop/issues">Issues</a>
</p>

> [!NOTE]
> The release supports **Windows 10 and 11 (x64)** and requires Microsoft Edge WebView2 Runtime.

Mijia Desktop (米家桌面版) is an independent, open-source client for Xiaomi Home, also known as Mi Home. Scan the sign-in QR code with the mobile app to access the homes and devices on your Xiaomi account. The built-in Model Context Protocol (MCP) server also connects compatible AI assistants to your smart home.

![Mijia Desktop home screen with a room selector and device control cards](docs/screenshots/home.webp)

## Features

- **Device control.** Browse homes and rooms, check readings and control supported devices from their cards. Drag cards to reorder them. Models with extra shortcuts or readings can use a larger card.
- **Desktop widgets.** Pin device cards to the Windows desktop and configure the grid, spacing and layout separately for each monitor. [Desktop widgets guide](docs/DESKTOP_WIDGETS.md)
- **Multi-camera monitoring.** View cameras from one or more homes together in full screen. Supported models also offer playback, two-way audio, snapshots and recording. [Video playback and compatibility](docs/VIDEO_PLAYBACK.md)
- **MCP integration.** Ask a compatible AI assistant to control devices, read sensors or run scenes. Xiaomi Home's cloud service matches devices and processes commands. [MCP setup](docs/MCP.md)
- **Plugin store.** Find, install and manage independent plugins.

### Multi-camera view

![Mijia Desktop monitor mode displaying four cameras in a two-by-two grid](docs/screenshots/monitor.webp)

The screenshots use simulated devices and synthetic camera footage.

## Install the Mi Home Windows client

Choose a Windows x64 package from the [latest GitHub release](https://github.com/ALittlePandaMan/mijia-desktop/releases/latest).

- **Installer (`.exe`).** Run the installer. It prompts you to install WebView2 if needed.
- **Portable (`.zip`).** Extract the entire archive, then run `mijia-desktop.exe` from the extracted folder.

Scan the QR code with the Xiaomi Home mobile app, confirm sign-in and choose a home. Available controls depend on the device model, firmware and account permissions. [Platform support and data](docs/PLATFORMS.md) · [In-app updates](docs/APP_UPDATES.md) · [Device coverage](docs/DEVICE_COVERAGE.md)

## Plugins

Open **Settings → Plugins → Store** and search for a plugin by name. You can also paste a GitHub repository or release link into the search box, or use **Local upload** to select the `mijia-plugin.zip` release asset. After installation, enable the plugin under **Installed**. Use the gear button to access settings and manage versions.

For example, search for **MCHOSE HUB** to manage compatible MCHOSE mice and keyboards over wired USB or a 2.4 GHz receiver. Mijia Desktop v0.1.4 supports both plugin API v2 and existing API v1 plugins. MCHOSE HUB v0.1.1 uses API v2. The store still offers v0.1.0 to older clients. [MCHOSE HUB v0.1.1](https://github.com/ALittlePandaMan/mijia-desktop-plugin-MCHOSE-HUB/releases/tag/v0.1.1) · [Plugin registry](https://github.com/ALittlePandaMan/mijia-desktop-plugin-registry)

Use the SDK and examples to build a plugin and declare its permissions, settings, actions and device cards. The packaged plugin can be installed independently. Publish a GitHub release and submit it to the registry to make it searchable in the store. [Plugin development (中文)](docs/PLUGIN_DEVELOPMENT.md) · [Publishing and store listings (中文)](docs/PLUGIN_PUBLISHING.md)

## Run from source

[![Build status](https://github.com/ALittlePandaMan/mijia-desktop/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ALittlePandaMan/mijia-desktop/actions/workflows/ci.yml)

The client is built with Tauri 2, Rust and TypeScript. Install Git, Node.js, Rust and the [Tauri system prerequisites](https://v2.tauri.app/start/prerequisites/), then run the following commands.

```bash
git clone https://github.com/ALittlePandaMan/mijia-desktop.git
cd mijia-desktop
npm ci
npm run tauri -- dev
```

## Feedback and license

Read the [changelog](CHANGELOG.md) or report an issue with the app version, Windows version and steps to reproduce. Remove personal information before posting. [GitHub Issues](https://github.com/ALittlePandaMan/mijia-desktop/issues)

Mijia Desktop is a third-party project unaffiliated with Xiaomi. The original code is distributed under the [MIT license](LICENSE). Assets, fonts and dependencies retain their respective licenses. [Third-party notices](docs/THIRD_PARTY_NOTICES.md)
