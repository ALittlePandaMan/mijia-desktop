---
name: mijia-desktop-plugin-development
description: Develop, validate, and publish Mijia Desktop Plugin API v3 plugins (QuickJS-NG ESM or L3 Native Sidecar) with declarative UI blocks, hardware/network/MiJia capabilities, offline CLI verification, and registry-v3 store publishing.
---

# 米家 Desktop 插件开发（Plugin API v3）

先确认用户要开发新插件、适配新型号/控件、迁移旧版 v2 WASM 插件、离线验证打包，还是发布 Release 与提交商店收录，再按需读取对应资料。

| 当前任务 | 只读所需资料 | 交付与核对 |
| --- | --- | --- |
| 新建插件、声明权限、L3 Sidecar 或离线测试夹具 | [开发指南](../../PLUGIN_DEVELOPMENT.md) · [运行时与清单参考](references/runtime-and-manifest-v3.md) | 编写 `plugin.json`（`apiVersion: 3` + 必填 `platforms`）与纯 ESM 入口，通过 `esbuild` 输出至干净发布目录（不含 `node_modules`/`.ts`/`.cjs`/SVG）。 |
| 设计卡片、23 种详情积木、遥测、MCP 与米家联动 | [详情页积木规范](../../PLUGIN_CUSTOM_DETAIL.md) · [积木与能力参考](references/blocks-and-capabilities-v3.md) | 使用 `ctx.devices.register` + `ctx.devices.publishState` 单一真源，全部 `writable: true` 属性在 `onCardAction` 路由，仅使用真实 23 种 `BlockNode` 与 `ctx.onDispose`。 |
| 离线校验、零泄漏测试与打包 | [开发指南 §3](../../PLUGIN_DEVELOPMENT.md#3-离线校验与零泄漏模拟测试) · [运行时与清单参考 §4](references/runtime-and-manifest-v3.md#4-离线-cli-测试夹具-json-schema) | 运行 `mijia-plugin-cli check` 与 `mijia-plugin-cli test --fixture`，确保跨平台、全部子模块与 `EffectScope` 零泄漏通过。 |
| 为外部插件仓库配置 AI 规范 | [外部插件 AI Agent 指南](../../PLUGIN_AGENT_GUIDE.md) | 复制该模板作为外部插件仓库根目录的 `AGENTS.md`。 |
| 发布 Release 与商店收录 | [发布与商店收录](../../PLUGIN_PUBLISHING.md) | 上传干净打包的 `mijia-plugin.zip` 到公开 GitHub Release，核对 SHA-256 与字节大小，按需更新 `registry-v3.json`。 |

## 核心开发铁律

- **纯 ESM + 干净发布目录**：JS 插件通过 `esbuild` 打包为纯标准 ESM 输出至独立发布目录（≤ 16 个 `.mjs`/`.js` 文件、总计 ≤ 4 MiB，绝不含 `node_modules`、`.cjs`、`.ts`、`.svg` 或符号链接）；本地目录挂载与 `.zip` 打包均以该发布目录为准。
- **精确契约与单一状态真源**：
  - 导出契约仅包含 `{ setup(ctx), renderDetail?, onCardAction?, onBlockAction? }`，清理必须通过 `ctx.onDispose(...)` 注册；
  - `ctx.devices.publishState(deviceId, { connection?, properties?, cardOverride? })` 同步驱动首页卡片、桌面固定卡片、详情页与 MCP；卡片高亮通过 `card.activeProp` 或 `cardOverride.active` 控制；
  - 详情页仅使用真实 23 种 `BlockNode` 类型，按 `(blockId, type)` 保持稳定 `blockId`。
- **跨平台硬规则**：`plugin.json` 必填 `platforms`；强依赖（Windows 专用的 `ble` / `hid` / `serial` / `telemetry` / `hardware.gpu` 等）声明在 `permissions`，跨平台插件只能将平台受限能力写入 `optionalPermissions` 并在运行期检查 `ctx.capabilities.has(...)`。
- **真实读数、ACK 确认与静默回滚**：绝不将未获设备确认的写入伪造为已确认读数；失败时抛出错误由宿主静默回滚，绝不添加说明性悬停提示或设备控制 Toast。
- **MCP 完整路由**：已启用插件在开启本机 MCP 服务后默认开放 `plugin_list_devices` / `plugin_read_device` / `plugin_control_device`；所有声明为 `writable: true` 的属性必须在 `onCardAction` 中按属性名处理。
- **离线验证与授权边界**：自动化测试必须使用离线 Mock 夹具，绝不向真实外设或米家账号发写命令；向用户汇报时明确区分「离线夹具通过」与「实机已验证型号」；仅在用户明确要求时执行 `git push` 或发布外部 Release/PR。

参考实现见仓库内 [飞智（BS2 Pro）](../../../plugins/flydigi-bs2-pro-v3/plugin.json)、[Home Assistant](../../../plugins/home-assistant-v3/plugin.json)、[PC 硬件控制](../../../plugins/pc-hardware-control-v3/plugin.json) 与 [Plugin SDK](../../../packages/plugin-sdk/index.d.ts)。
