# macOS 预览版

此分支面向 Apple Silicon，最低系统版本设为 macOS 12。建议先在已更新的 macOS 上测试。构建脚本使用临时签名，不需要开发者证书或上游更新私钥。安装包未经 Apple 公证，系统可能拦截从网上下载的应用。遇到拦截可从可信源码本地构建，无需关闭系统安全功能。

## 安装与验证

如果 [macos 分支的构建](https://github.com/HeathHuang-7243/mijia-desktop/actions?query=branch%3Amacos) 已成功运行，在对应任务的 **Artifacts** 下载并解压带有提交号的 ZIP。进入解压目录，运行 `shasum -a 256 -c *.dmg.sha256` 核对文件完整性。打开 DMG，把 **米家Desktop** 拖入 **应用程序**。

首次打开后，使用手机米家 App 扫码，核对家庭、房间和设备列表。退出后重新打开，验证钥匙串登录状态。测试关闭主窗口后从程序坞和菜单栏重新打开，以及按 ⌘Q 退出。只有在确认设备和现场安全后，才手动测试开关等实际控制。自动测试仅使用模拟数据。

## 本地构建

在 Apple Silicon Mac 上准备 Xcode 命令行工具、原生 arm64 Node.js（版本见 `.node-version`）和 rustup。仓库的 `rust-toolchain.toml` 指定 Rust 版本。

```bash
git clone --branch macos --single-branch https://github.com/HeathHuang-7243/mijia-desktop.git
cd mijia-desktop
npm ci --ignore-scripts
npm run build:macos
```

脚本会核对签名、架构、版本和挂载后的应用资源。验证完成后，DMG 和校验文件位于 `artifacts/macos-arm64/`。如需开发调试，运行 `npm run tauri -- dev`。

## 范围

视频使用系统 WebView 能力，播放效果取决于系统和码流。Windows 专用 FFmpeg 解码器、桌面卡片、硬件遥测、蓝牙及串口外设不在本版支持范围。应用内更新不可用，升级时手动替换应用。上游同步只更新 `main`，将经审查的提交合入 `macos` 后再构建预览版。

## Apple Silicon preview

The configured minimum is macOS 12. Use a current Apple Silicon Mac with Xcode Command Line Tools, native Node.js matching `.node-version` and rustup. Run the commands above or download a successful [macos branch build](https://github.com/HeathHuang-7243/mijia-desktop/actions?query=branch%3Amacos) from **Artifacts**. Extract the ZIP and run `shasum -a 256 -c *.dmg.sha256`. Open the DMG and drag **米家Desktop** into **Applications**. The app uses an ad hoc signature without notarization. If macOS blocks the download, build locally from trusted source.

Scan the QR code in Xiaomi Home. Check your homes and devices, Keychain persistence, Dock and menu bar reopening, and ⌘Q. Test physical controls only when safe. Playback depends on WebKit and the stream format. The Windows decoder, desktop widgets, hardware telemetry, Bluetooth and serial peripherals are unavailable. Install updates manually.
