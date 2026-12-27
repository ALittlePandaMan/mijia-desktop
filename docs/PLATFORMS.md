# 平台支持与数据

## 支持平台

正式版提供 Windows 10/11 x64 的 NSIS 安装程序和便携 ZIP。Windows ARM64 实验版也提供这两种包，不含 x64 遥测和 PawnIO。

Windows 运行需要 WebView2 Runtime。安装程序检测缺失或低于 111.0.1661.34 的运行时，按需联网引导安装或更新。便携版需完整解压。电脑无法联网时，可先由管理员或当前用户安装微软的 WebView2 Evergreen 对应架构的 独立安装程序。[微软离线安装说明](https://learn.microsoft.com/microsoft-edge/webview2/concepts/distribution#offline-deployment)

Windows Authenticode 商业代码签名尚未配置。应用内更新使用独立的 Tauri/Minisign 签名并校验版本。

## Linux 和 macOS 实验版

提供 x64 和 ARM64 包，尚未完成真机验收。请在目标系统安装 Tauri 2 的构建依赖、仓库指定的 Node.js 和 Rust，运行 `npm ci`。

- Linux x64 和 ARM64 发布包在 Ubuntu 22.04 基线构建，要求系统 glibc ≥ 2.35（如 Ubuntu 22.04+、Debian 12+、Deepin 25），并需要 WebKitGTK 4.1 与 Secret Service。本地构建需安装 DEB 和 RPM 打包工具，运行 `MIJIA_MEDIA_OS=linux bash scripts/build-media-decoder-unix.sh` 生成内置解码组件后，运行 `npm run tauri -- build --ci --target x86_64-unknown-linux-gnu -- --locked`，再运行 `node scripts/package-artifacts.mjs linux-x64 --unsigned-local`。如需额外收集 AppImage，请在同一次构建中指定 `--bundles deb,rpm,appimage`，收集时设置 `MIJIA_INCLUDE_APPIMAGE=1`。
- 在 Intel 或 Apple Silicon Mac 上用原生终端运行 `bash scripts/build-macos.sh`，生成内置解码组件、应用和 DMG。构建沿用本地签名配置，未做公证。

Linux 官方 DEB/RPM 与 macOS 应用包支持通过 Tauri/Minisign 签名进行应用内检查与更新（Linux 需系统管理员授权，macOS 因采用临时签名，更新后可能需要再次授权钥匙串或重新登录），并包含实验性的桌面卡片、应用运行/托盘期间的系统设备通知（Linux 使用 `notify-send` 或 `gdbus`，macOS 使用 `osascript`）、全屏监控防息屏（macOS `caffeinate` / Linux `systemd-inhibit`）以及原生编译的 FFmpeg 兼容解码组件。Windows 硬件代理、遥测服务以及退出主程序后的后台通知守护进程仍仅限 Windows；Linux 下 GNOME Wayland 会限制客户端桌面底层定位，建议使用 X11 或支持底层置放的桌面环境。

## 账号与数据

Windows 用户数据目录为 `%LOCALAPPDATA%/io.mijiadesktop.client`。账号、各业务会话、助手令牌及 MCP 密钥由系统凭据库或后端的系统保护存储管理，不回退为公开明文文件。

更新不清空账号、MCP 设置、家庭勾选、设备偏好或桌面布局。截图和录像默认保存到系统“视频/米家Desktop”目录；没有标准视频目录时使用用户目录下的 `Videos`。可在设置中更改位置，既有路径继续有效，更新不搬迁或删除媒体。

## 功能边界

- 设备能力取决于型号、固件、账号权限和服务响应；设备在线不代表所有功能均可用。
- 摄像机事件与录像日期使用 UTC+8，与后台查询一致；电脑处于其他时区也保持同一日期边界。
- 客户端随包提供 FFmpeg 兼容解码组件，覆盖授权会话的 H.264、HEVC 和支持的音轨。系统播放优先，Windows 软件兜底使用 WebView2 共享缓冲，macOS 与 Linux 实验版通过 Tauri 二进制通道传输解码帧。摄像机和对讲能力还取决于型号及权限。客户端无需 Go 或 Java 运行时。[视频播放与兼容解码](VIDEO_PLAYBACK.md)
- 监控的全屋范围独立于 MCP 家庭选择。切换监控范围不自动建立视频连接。
- 桌面卡片默认每屏关闭；屏幕关闭或断开时保留记录。跨屏仅允许已开启的屏幕，四边留白作用于工作区。
- MCP 仅提供本机 Streamable HTTP 与预配置 Bearer 认证，不提供标准 OAuth 自动发现。助手首版仅支持已验证的中国区服务组合；家庭列表参数不证明云端强隔离。
- 任务取消不能撤销已经发生的硬件动作。云端成功报告与设备实测核验分别表达，不用云端文字改写确认状态。

## 验证范围

CI 运行前端、Rust、浏览器 Mock、文档、能力及源码检查，所有自动化设备写入使用模拟传输。模拟测试不替代原生 Windows 鼠标、混合 DPI、多屏热插拔、各型号音视频和真实设备行为验收。

安装升级失败恢复、跨版本更新流程及未完成的真实设备／混合 DPI 场景不宣称已经通过。后续问题请在 [GitHub Issues](https://github.com/ALittlePandaMan/mijia-desktop/issues) 提供版本、系统和脱敏复现步骤，勿附账号令牌、密钥或家庭画面。
