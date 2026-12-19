# macOS 预览版

预览版适用于搭载 Apple Silicon 的 Mac，最低系统版本为 macOS 12。建议先在已更新的 macOS 上测试。构建脚本使用临时签名，不需要开发者证书或上游更新私钥。安装包未经 Apple 公证，系统可能拦截从网上下载的应用。遇到拦截可从可信源码本地构建，无需关闭系统安全功能。

## 安装与验证

1. 登录 GitHub，打开本仓库的 **Actions → macOS Apple Silicon preview**，选择对应提交的成功构建。
2. 在 **Artifacts** 下载名称以 `mijia-desktop-macos-arm64-` 开头的 ZIP 并解压。构建产物保留 14 天。若没有可用的安装包，可按下方说明[在本地构建](#本地构建)。
3. 进入解压目录，运行 `shasum -a 256 -c *.dmg.sha256`。校验通过后，如已安装旧版，请先按 ⌘Q 完全退出。打开 DMG，将 **米家Desktop** 拖入 **应用程序**。

打开新版后，用手机米家 App 扫描自动显示的二维码，确认家庭、房间和设备列表。只有在确认设备和现场安全后，才手动测试开关等实际控制。自动测试使用模拟数据。

## 在这台 Mac 上保持登录

直接扫描默认二维码即可保存登录。同一个应用构建在同一 Mac 用户下重开或重启后会尝试恢复登录。更换构建后，即使显示的版本号相同，也会直接显示新二维码。静默启动时，应用等到打开窗口后才请求二维码。小米账号授权过期或被撤销时可能需要重新扫码。

米家登录使用 Apple 安全隔区保护加密密钥。应用将客户端标识、米家会话和助手凭据加密保存在当前用户的应用数据目录中。登录流程不会访问、迁移或删除旧钥匙串记录。新版成功保存后会清理之前构建的本机加密登录文件。点 **退出登录** 可清除当前保存的登录。代理、插件及 MCP 的独立凭据仍按各自的方式存储。

在共用的 Mac 用户账户下，建议先点 **临时扫码登录**，再扫描新二维码。临时登录只保存在内存中，关闭主窗口后若应用仍常驻菜单栏，登录仍有效。按 ⌘Q 完全退出后需重新扫码。无法使用安全隔区或无法加密保存时，应用会提示仅本次登录有效。

## 窗口与菜单栏

主窗口和独立监控窗口使用系统标题栏，左上角的红、黄、绿按钮分别用于关闭、最小化和全屏。按 ⌘, 打开设置，按 ⌘W 关闭当前窗口，按 ⌘Q 完全退出。

- **菜单栏常驻**。默认关闭主窗口后保留菜单栏图标。点按图标可打开米家、进入监控、打开设置或退出。也可以从程序坞重新打开。可在设置的「应用与启动」中关闭「关闭窗口后保留在菜单栏」。
- **登录时启动**。先从「应用程序」打开米家，再从菜单栏或应用设置勾选「登录时启动」。如果只想后台运行，在「应用与启动」中同时开启「登录时不显示主窗口」。应用使用当前用户的 LaunchAgent，不需要管理员权限。如果系统阻止启动，请检查系统设置中的登录项与后台活动权限。注销并重新登录可验证系统是否允许启动。
- **硬件用量**。在菜单栏菜单中勾选「在菜单栏显示硬件用量」，即可查看本机 CPU、内存占用率与可用的 GPU 占用率。默认关闭，选择会保存。关闭后若无插件请求，采样会在几秒内停止。内存用量按匿名内存、联动内存和压缩内存计算，扣除可清除部分，可能与活动监视器略有差异。

## 本地构建

在 Apple Silicon Mac 上准备 Xcode 命令行工具、原生 arm64 Node.js（版本见 `.node-version`）和 rustup。仓库的 `rust-toolchain.toml` 指定 Rust 版本。在包含本指南的源码根目录运行以下命令。

```bash
npm ci --ignore-scripts
npm run build:macos
```

脚本会核对签名、架构、版本和挂载后的应用资源。验证完成后，DMG 和校验文件位于 `artifacts/macos-arm64/`。如需开发调试，运行 `npm run tauri -- dev`。

推送涉及 [macOS 工作流](../.github/workflows/macos.yml) 所列文件的变更时，GitHub Actions 会自动构建预览版。工作流进入默认分支后，有写入权限的维护者也可在 **Actions → macOS Apple Silicon preview → Run workflow** 选择要构建的分支。工作流只上传测试用安装包及校验文件，不发布正式版本。

## 范围

摄像头直播、录像回放和语音对讲已在一台 Apple Silicon Mac 上由用户验证，其他机型的播放效果取决于 WebKit 和码流。对讲需要麦克风权限。

兼容插件可按需读取 CPU、内存、系统版本及可用的 GPU、电池等本机信息。缺失的传感器不会用零值代替。Mac 不运行 Windows 硬件服务、驱动、WMI 或 AIDA64，不能通过这些接口读取温度、功耗和风扇转速，或控制风扇和电压。仅匹配 Windows 机型的插件、Windows 专用 FFmpeg 解码器、桌面卡片、蓝牙及串口外设仍不支持。应用内更新不可用，升级时手动替换应用。

## Apple Silicon preview

The preview requires an Apple Silicon Mac running macOS 12 or later. The app uses an ad hoc signature and has not been notarized by Apple.

1. Sign in to GitHub and open **Actions → macOS Apple Silicon preview** in this repository. Choose a successful run for the commit you want.
2. Under **Artifacts**, download the ZIP starting with `mijia-desktop-macos-arm64-`. Artifacts expire after 14 days.
3. Extract the ZIP and run `shasum -a 256 -c *.dmg.sha256` in the extracted directory. After verification, quit any installed copy with ⌘Q, open the DMG and drag **米家Desktop** into **Applications**.

To build locally, install Xcode Command Line Tools, native arm64 Node.js matching `.node-version` and rustup. Run `npm ci --ignore-scripts` followed by `npm run build:macos` from the source root. The DMG and checksum appear in `artifacts/macos-arm64/`.

Branch pushes that change files listed in the [macOS workflow](../.github/workflows/macos.yml) trigger a preview build. Once the workflow is on the default branch, maintainers with write access can also select a branch under **Actions → macOS Apple Silicon preview → Run workflow**. The workflow uploads build artifacts without publishing a release.

A new build automatically displays a QR code the first time the window opens, even if the version number is unchanged. A silent launch waits until you show the window. Scan with Xiaomi Home and check your homes and devices. The same build restores your session across restarts on this Mac user account while your authorization remains valid.

The Mac client encrypts the client ID, session and assistant credentials using a key protected by the Apple Secure Enclave. Sign-in leaves previous Keychain entries untouched. After saving a new session, the app removes encrypted snapshots from earlier builds. Choose **退出登录** (Sign Out) to remove the saved session. Proxy, plugin and MCP credentials keep their own storage.

On a shared Mac user account, choose **临时扫码登录** (temporary QR login) before scanning. This keeps the session in memory until you quit with ⌘Q. If secure persistence is unavailable, the app indicates that the session is temporary.

Test physical controls only when safe. A user has verified live view, playback and two-way audio on one Mac. Playback depends on WebKit and the stream format. Allow microphone access for two-way audio.

The main and detached monitor windows have native title bars. Press ⌘, for settings, ⌘W to close a window and ⌘Q to quit. By default the app stays in the menu bar when you close the main window. Reopen it from the menu bar or Dock. Launch the installed copy from Applications before enabling **登录时启动** (Open at Login). Enable **登录时不显示主窗口** in app settings for silent login. This uses a per-user LaunchAgent. Check Login Items and background activity permissions in System Settings, then log out and back in to verify.

Enable **在菜单栏显示硬件用量** in the menu bar to see CPU, memory and available GPU utilization. This preference is off by default. Compatible plugins can read these metrics and available host details. Sampling stops shortly after the last consumer disconnects. Missing sensors remain unavailable. Windows-only drivers, WMI, AIDA64, temperature, power and fan controls, Windows-only plugins, the Windows decoder, desktop widgets, Bluetooth and serial peripherals remain unsupported. Install updates manually.
