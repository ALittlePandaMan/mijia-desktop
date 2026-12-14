# 第三方声明

本项目原创代码采用根目录 MIT LICENSE。第三方依赖、字体、图标、图片、商标和服务数据保留原有权利与许可，不因本仓库开源而转为 MIT。

## 原版静态素材

界面使用米家 APK、设备插件及明确标记的原版页面截图中的静态图形。图片保持原始字节，Android 矢量和 MiSymbol 字形按原始路径转换；不包含或执行插件 JavaScript、APK 或固件。

当前只保留实际引用的素材。包哈希、成员路径、转换来源与文件哈希见 `src/assets/mijia/library-manifest.json`、`bindings.json`、相关 provenance.json 以及 `licenses/mijia-assets/NOTICE.txt`。截图素材只包括界面图形，不包含家庭画面。权利归各自权利人；来源记录不声明额外的再分发授权或小米背书。

应用品牌图标的蓝色展示变体位于 `src/assets/brand/`：将原米家标志的底色调整为 `#3A83F7`，母版内嵌原图并保留白色标志与透明边缘。生成脚本、原图及输出哈希单独记录，不覆盖 `src/assets/mijia/` 中的厂商原始文件。此颜色变体不改变原标志的商标及其他权利归属。

MCHOSE HUB 插件标识使用 M HUB 1.0.0 自带的 `resources/icon.ico` 中原始 256 × 256 PNG 帧，保存于 `src/assets/peripherals/mchose/m-hub-icon.png`。迈从标识用于识别对应的外设插件。

## Primer Octicons

应用使用官方 Primer Octicons v19.15.0 的 [GitHub 标志](https://github.com/primer/octicons/blob/v19.15.0/icons/mark-github-16.svg)和[设置齿轮](https://github.com/primer/octicons/blob/v19.15.0/icons/gear-16.svg)。原始素材位于 `src/assets/brand/`，许可见 `licenses/github-octicons-LICENSE`。

## MiSans

内置未经修改的 MiSans VF 4.009，来自小米官方字体下载包。适用许可和来源哈希见 `licenses/fonts/MiSans/`。项目 MIT 不覆盖字体，字体仅作为本应用的组成部分提供。

## 协议实现参考

认证和 MIoT 协议由 Rust 编写，开发中参考公开实现核对协议，不是隔离式 clean-room 开发：

- Xiaomi-cloud-tokens-extractor，MIT，固定提交 `c4db715dace9806e905153c2977608873e8ab7c9`，参考二维码、STS 和 RC4 云信封；许可见 `licenses/references/xiaomi-cloud-tokens-extractor/`。
- go2rtc，MIT，固定提交 `7c05066c90ab6ad1fccb506d5f0408aa31ebe60f`，参考签名顺序、认证及摄像机协议。MISS/TUTK 会话和封装另参考 go2rtc v1.10.0；许可见 `licenses/references/go2rtc/` 和 `licenses/camera/`。
- hass-xiaomi-miot，Apache-2.0，固定提交 `f78158257e19a21902adaf6bcc8440c3ba172a91`，参考家庭设备查询和 MIoT 接口；许可见 `licenses/references/hass-xiaomi-miot/`。该固定版本没有独立 NOTICE。
- 摄像机 CS2/MISS 还参考 MIT 的 Xiaomi Camera Viewer；许可见 `licenses/camera/`。不分发 Go 或 Java 运行时。

研究中接触过 GPL 的 mijia-api 和采用受限许可证的官方 Home Assistant 项目，仅用于识别接口和许可边界；产品没有复制、移植或链接它们的代码，也没有使用官方 Home Assistant OAuth 客户端凭据。原始研究克隆、反编译材料、账号资料与历史记录不属于本仓库发布资源。

## 依赖

项目使用官方 Rust MCP SDK（rmcp，Apache-2.0）、Tauri 自启与单实例插件，以及 Axum、rustls、image 等依赖。MCP 仅提供本机连接，已移除局域网服务器及证书生成依赖。相应版本及许可原文随依赖清单更新。视频优先使用系统播放路径，失败时使用随包的最小 FFmpeg 9.0.2 动态库（LGPL-2.1-or-later），不启用 GPL、nonfree 或网络协议。对应源码、许可、构建命令和哈希在 media-decoder 目录中提供；本项目未修改 FFmpeg 源码。详见 [VIDEO_PLAYBACK.md](VIDEO_PLAYBACK.md)。

锁定依赖清单、许可原文和声明见 [DEPENDENCY_LICENSES.md](DEPENDENCY_LICENSES.md) 与 `licenses/`。许可证表达式来自对应版本，不同平台可选依赖也在清单中披露。MPL-2.0 单一许可依赖的同版本原始源码归档保存在 `licenses/sources/cargo/`，未修改这些第三方源码。更新依赖后应同步许可和来源记录。

本软件是独立第三方客户端，与小米及各参考项目没有隶属或背书关系。

## Windows 硬件遥测

安装版的只读服务使用 LibreHardwareMonitorLib 0.9.6（MPL-2.0）及系统已有的 .NET Framework 4.7.2 或更高版本。安装程序优先复用已安装的 PawnIO，需要时从上游获取固定版本的官方安装器并校验 SHA-256 和 Authenticode。PawnIO 驱动遵循 GPL-2.0 及上游许可例外，Pawn 模块遵循归档中的许可。卸载米家时保留共享驱动。 [PawnIO 2.2.0](https://github.com/namazso/PawnIO.Setup/releases/tag/2.2.0)

安装包和便携包包含许可证、声明及来源摘要。LibreHardwareMonitor、PawnIO 驱动与模块、MPL-2.0 传递依赖的原始源码归档可在对应发行版的 `mijia-desktop-v<版本>-windows-x64-telemetry-sources.zip` 附件中获取，也可按来源清单下载同版本归档。Cargo 依赖的原始源码链接与摘要见锁定依赖清单。 [发行版与源码附件](https://github.com/ALittlePandaMan/mijia-desktop/releases) · [遥测源码来源](../licenses/sources/hardware-telemetry/sources.json) · [锁定依赖](DEPENDENCY_LICENSES.md)

用户态遥测可读用户自行启用的 AIDA64 共享内存。AIDA64 软件另行分发并适用其自身许可。
