---
name: mijia-desktop-plugin-development
description: Develop, validate, and publish Mijia Desktop Plugin API v3 plugins (QuickJS-NG ESM or L3 Native Sidecar) with declarative UI blocks, hardware/network/MiJia capabilities, offline CLI verification, and registry-v3 store publishing.
---

# 米家 Desktop 插件开发（Plugin API v3）

先确认用户要开发新插件、适配新型号/控件、迁移旧版 v2 WASM 插件、离线验证打包，还是发布 Release 与提交商店收录，再按需读取对应资料。

| 当前任务 | 只读所需资料 | 交付与核对 |
| --- | --- | --- |
| 新建插件、声明权限或接入通信/硬件 | [开发指南](../../PLUGIN_DEVELOPMENT.md) · [运行时与清单参考](references/runtime-and-manifest-v3.md) | 编写 `plugin.json`（`apiVersion: 3` + 必填 `platforms`）与纯 ESM 入口，确保不引入 `node_modules` / `.cjs` / SVG。 |
| 设计首页卡片、桌面卡片与详情页积木 | [详情页积木规范](../../PLUGIN_CUSTOM_DETAIL.md) · [积木与能力参考](references/blocks-and-capabilities-v3.md) | 使用 `ctx.devices.register` + `ctx.devices.publishState` 单一状态真源，`renderDetail` 返回声明式 `BlockNode[]`，不阻塞 I/O、不加悬停提示。 |
| 离线校验、模拟测试与打包 | [开发指南 §3](../../PLUGIN_DEVELOPMENT.md#3-离线校验与零泄漏模拟测试) | 运行 `mijia-plugin-cli check` 与 `mijia-plugin-cli test --fixture`，确保全部子模块语法与 `EffectScope` 零泄漏通过。 |
| 发布 Release 与商店收录 | [发布与商店收录](../../PLUGIN_PUBLISHING.md) | 上传 `mijia-plugin.zip` 到公开 GitHub Release，核对 SHA-256 与字节大小，按需更新 `registry-v3.json`。 |

## 核心开发规范

- **纯 ESM + 单一状态真源**：JS 插件使用 `esbuild` 等工具构建为纯 ESM（允许拆分 ≤ 16 个相对路径 `.mjs` 文件，总计 ≤ 4 MiB），严禁依赖 `node_modules` 或 CommonJS。设备状态通过 `ctx.devices.publishState` 原子发布，让首页卡片、桌面卡片、详情页和内置 MCP 共享同一份已确认读数。
- **跨平台显式声明**：在 `plugin.json` 必填 `platforms`。强依赖（如 Windows 专用的 `ble` / `hid` / `serial` / `hardware.gpu`）写入 `permissions`，由客户端在安装期硬拦截；可选能力写入 `optionalPermissions`，运行期用 `ctx.capabilities.has(...)` 优雅降级。
- **真实读数与静默回滚**：绝不把未确认写入直接冒充硬件实时读数；写操作需等待设备回包或收敛查询确认，失败时静默回滚到已确认状态，不在界面输出悬停提示或设备操作 Toast。
- **MCP 与米家联动**：已启用插件的设备在开启本机 MCP 服务后默认通过固定工具 `plugin_list_devices` / `plugin_read_device` / `plugin_control_device` 暴露；声明 `permissions.mijia` 后 `ctx.mijia` 默认可访问当前登录账号下的家庭与场景（受云端退避、滑窗配额与 3 跳因果环路保护）。
- **离线验证与边界**：所有自动化测试必须使用离线 Mock 传输，绝不向真实外设或米家账号发送写命令。向用户汇报时明确区分「离线夹具通过」与「实机已验证型号」。只有用户明确授权时才执行 `git push`、发布 Release 或提交外部 PR。

参考实现见仓库内 [飞智（BS2 Pro）](../../../plugins/flydigi-bs2-pro-v3/plugin.json)、[Home Assistant](../../../plugins/home-assistant-v3/plugin.json) 与 [Plugin SDK](../../../packages/plugin-sdk/index.d.ts)。
