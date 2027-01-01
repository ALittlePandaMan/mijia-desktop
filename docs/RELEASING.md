# 发布维护

## 版本与检查

Windows x64 为主平台，Windows ARM64、Linux 和 macOS 为实验平台。使用 `npm run version:set -- <SemVer>` 同步桌面和官网的清单、锁文件、Tauri 配置与 MCP 参考中的应用版本，再运行 `npm run version:check`。

Build 工作流在推送 `main` 或提交面向 `main` 的 Pull Request 时运行，也可手动启动。它检查前端、Rust、离线浏览器、MCP 参考及分发文件。正式版额外检查签名包与原生启动。`development` 保留在本地，并在本地验证组件库。自动化使用模拟账号和设备传输。

更新版本后运行 `npm run licenses`，核对清单中的锁文件摘要，再运行 `node --test scripts/distribution-files.test.mjs`。

本次可在 `codex/release-0.1.11` 或 `main` 手动运行 Release，保持 `publish=false`，核对六组包、十份更新签名和汇总清单。独立预打包分支仅用于验证。正式发布前确认 `main` 上的最终提交已通过 CI 和预打包，再在该提交创建 `v<版本>` 标签。标签必须与项目版本完全一致。后续正式版本使用新标签。

## 分发内容

正式 Release 包含 26 个附件。

- `mijia-desktop-v<版本>-windows-<x64|arm64>-setup.exe`
- `mijia-desktop-v<版本>-windows-<x64|arm64>-portable.zip`
- Linux x64 和 ARM64 的 `.deb`、`.rpm`
- macOS Intel 和 Apple Silicon 的 `.dmg`、`.app.tar.gz`
- 上述 10 份应用内更新包各自的 `.sig`（Windows 安装版/便携版 4 份、Linux DEB/RPM 4 份、macOS `.app.tar.gz` 2 份）
- `mijia-desktop-v<版本>-windows-x64-telemetry-sources.zip`
- `latest.json`
- `SHA256SUMS`
- `SHA256.json`

源码由 GitHub 标签归档提供。便携包内含程序、便携标记、必要的用户文档及许可；安装资源使用同源文档清单，不分发开发审查、测试输出或私有备份。文件清单定义于 `scripts/distribution-files.mjs`。

发布工作流在各自系统打包，核对 EXE 架构、ZIP 内程序、版本和签名；独立发布任务再核对提交、文件名、大小和 SHA-256，先创建草稿、上传全部附件后公开。普通 CI 只有读取权限，发布任务才授予 contents:write。

## 签名与构建

仓库 Secret `TAURI_SIGNING_PRIVATE_KEY` 必须与 Tauri 配置中的公钥匹配；有密码时还需 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。不要输出或提交私钥，不要随意更换既有更新公钥。

本地正式构建通过受保护环境提供私钥内容和可选密码，运行：

```bash
npm ci
pwsh -File scripts/stage-windows-telemetry.ps1
npm run tauri -- build --target x86_64-pc-windows-msvc --config src-tauri/tauri.windows-x64.conf.json -- --locked
node scripts/package-artifacts.mjs windows-x64
```

Windows ARM64 先在 Ubuntu 24.04 运行 `MIJIA_MEDIA_ARCH=arm64 bash scripts/build-media-decoder-linux.sh`，脚本核对 llvm-mingw 20261215 的 SHA-256 后交叉编译。将解码器目录传至 Windows ARM64，以 `aarch64-pc-windows-msvc` 为目标构建，不运行遥测准备脚本，不叠加 x64 配置。六组产物就绪后运行 `node scripts/release-artifacts.mjs`。

汇总和发布脚本还校验 `GITHUB_SHA`、标签及版本，应在相应发布环境运行。`TAURI_SIGNING_PRIVATE_KEY_PATH` 仅适用于独立 signer 命令，不能替代原生构建要求的私钥内容。

Tauri 更新签名与 Windows Authenticode 不同；当前没有商业代码签名证书。签名或校验失败应停止发布，不关闭安全校验来绕过错误。

## 更新与依赖

稳定版更新地址保持固定 GitHub 仓库。latest.json 为 Windows 安装版与便携版、Linux DEB/RPM 以及 macOS Intel/Apple Silicon 分别提供签名更新包；预发布不替代稳定版。手动检查与更新行为见 [应用内更新](APP_UPDATES.md)。

依赖变动后执行 `cargo fetch --locked` 与 `npm run licenses`，核对锁文件、许可清单和来源。仅删除当前清单已不再引用的生成许可目录；保留素材、字体、协议参考、补充许可和需要随附的源码归档。

`main` 从 0.1.0 的单次提交开始，后续版本保留增量历史。可在 `main` 手动运行 Build 检查或 Release 工作流生成签名候选包。公开发布由新建的版本标签触发。标签已推送且尚未触发工作流时，可在 Actions 选中该标签运行 Release，并勾选 `publish`。手动发布沿用标签、`main` 提交、启动和签名校验。
