# 米家 Desktop 插件开发

> **Plugin API v3 已正式取代旧版 Plugin API v1/v2（WASM）。** 请以 [Plugin API v3 架构真源文档](PLUGIN_V3_ARCHITECTURE_PLAN.md)、[Plugin SDK 类型与积木定义](../packages/plugin-sdk/index.d.ts) 及 [清单 Schema](../packages/plugin-sdk/plugin.schema.json) 为准。

API v3 插件由 `plugin.json` 和 ESM 入口（如 `dist/index.mjs`）组成，在独立线程 QuickJS-NG 沙箱与 `EffectScope` 生命周期内运行，并由宿主统一渲染原生首页卡片、桌面卡片与积木详情页。

- [飞智 BS2 Pro v3 参考插件](../plugins/flydigi-bs2-pro-v3)通过 BLE GATT 与主机遥测演示完整卡片模板、大卡片动态量程、8 点温控曲线、多色 RGB 调色盘与离线夹具验证。
- [Plugin SDK](../packages/plugin-sdk/index.d.ts)、[清单 Schema](../packages/plugin-sdk/plugin.schema.json)、[支持图标目录](../packages/plugin-sdk/widget-icons.json)和[插件开发 Skill](skills/mijia-desktop-plugin-development/SKILL.md)随客户端源码维护。

## 1. 创建与校验插件

参考 `plugins/flydigi-bs2-pro-v3` 目录结构，准备 `plugin.json`（`apiVersion: 3`）、`dist/index.mjs`、`assets/`（仅支持 PNG/WebP/JPEG 位图，禁 SVG）及离线模拟夹具 `fixtures/*.json`。

使用随仓库维护的离线 CLI 工具进行静态校验与零泄漏回归测试：

```powershell
cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- check plugins/flydigi-bs2-pro-v3
cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- test plugins/flydigi-bs2-pro-v3 --fixture plugins/flydigi-bs2-pro-v3/fixtures/offline-full.fixture.json
```

## 2. 安装与热重载

在 **设置 → 插件** 中：

- 点击 **导入插件包 (.zip)** 导入打包好的 Plugin API v3 `.zip`；旧版 `manifest.json (pluginApi: 1 | 2)` 插件包会被自动识别并提示升级至 Plugin API v3。
- 点击 **加载本地插件目录** 直接挂载本地插件目录，支持编辑后热重载与插件日志查看。
- 历史发布规范见[发布与商店收录](PLUGIN_PUBLISHING.md)与[详情页规范](PLUGIN_CUSTOM_DETAIL.md)。
