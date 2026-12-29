# Mijia Desktop 外部插件仓库 `AGENTS.md` 模板（Plugin API v3）

> 复制本文件到你的独立插件仓库根目录并命名为 `AGENTS.md`，即可直接配合 Claude Code / Cursor / Codex / Antigravity 进行规范开发。

## 1. 目标协议与产物边界

- 仅针对 **Mijia Desktop Plugin API v3**（`plugin.json` 中 `"apiVersion": 3`）开发，禁止使用旧版 v1/v2 WASM `manifest.json`。
- JS 插件通过 `esbuild` / `rollup` 打包为纯标准 ESM（入口如 `dist/index.mjs`，≤ 16 个相对路径 `.mjs`/`.js` 文件，总计 ≤ 4 MiB），输出到**干净发布目录（如 `stage/`）**：
  - 发布目录与 `mijia-plugin.zip` 中**严禁包含 `node_modules/`、`src/*.ts`、`.cjs`、`require()`、符号链接或 `.svg` 图片**；
  - 位图资源仅放 `assets/`（PNG / WebP / JPEG，单文件 ≤ 2 MiB）；
  - 纯 JS ZIP ≤ 16 MiB（解压累计 ≤ 32 MiB）；L3 Sidecar ZIP ≤ 64 MiB（解压累计 ≤ 128 MiB）。
- `plugin.json` **必填非空 `platforms`**。`ble`、`hid`、`serial`、`hardware.display`、`telemetry`、`hardware.gpu`、`hardware.fans`、`hardware.wmi` 仅支持 Windows，`telemetryService` 仅支持 Windows x64 安装版；跨平台插件必须把它们放在 `optionalPermissions` 并用 `ctx.capabilities.has(...)` 降级。

## 2. 导出契约、状态真源与清理

- 默认导出仅支持 `{ setup(ctx), renderDetail?, onCardAction?, onBlockAction? }`。
- 所有清理必须通过 `ctx.onDispose(() => ... | async () => ...)` 注册，确保退出后 `EffectScope` 零泄漏（卸载前宿主提供 500ms 刷新异步清理）。
- 使用 `ctx.devices.register(...)` + `ctx.devices.publishState(deviceId, { connection, properties, cardOverride? })` 维护单一状态真源；卡片高亮由 `card.activeProp` 或 `cardOverride.active` 驱动；`card.shortcut` 必填 `kind: 'power' | 'action'`。
- 未获设备 ACK 确认前不覆写已确认读数；写失败直接抛错，由宿主静默回滚，不添加悬停说明或设备操作 Toast。
- 所有 `writable: true` 属性必须在 `onCardAction({ deviceId, action, value })` 中按属性名路由执行（用于 MCP `plugin_control_device`），未识别动作应显式抛错。
- `renderDetail(deviceId)` 仅基于内存状态快速返回，不执行阻塞 I/O。

## 3. 23 种合法详情积木（`@mijia-desktop/plugin-sdk/blocks`）

- 页头与展示：`header`、`section`（扁平标题）、`readings`、`chart`、`progress`、`banner`；
- 开关与选择：`power-card`、`switches`、`mode-card`、`segmented`、`dropdown`；
- 调节与输入：`slider`、`brightness`、`color-temp`、`curtain`、`stepper`、`curve`（支持 `yStep` 与 `disabled: true` 只读查看）、`color`、`input`；
- 流程与文件：`action-footer`、`wizard`、`checklist`、`file-picker`（需 `permissions.files`，通过 `event.fileHandle` 与 `ctx.files.readChunk`/`close` 读字节）。

## 4. 离线验证门禁

- 自动化测试一律使用离线 Mock 夹具，严禁向真实外设或线上米家账号发写指令。
- 提交前必须通过：`tsc --noEmit` → 构建干净 `stage/` → `mijia-plugin-cli check stage` → `mijia-plugin-cli test stage --fixture <mock.json>`（零泄漏）→ `mijia-plugin-cli check mijia-plugin.zip`。
- 汇报时区分「离线夹具通过」与「实机验证范围」；未经明确指示不执行 `git push` 或发布外部 Release。

完整类型与文档见 [README.md](README.md)、[index.d.ts](index.d.ts) 与 [PLUGIN_DEVELOPMENT.md](../../docs/PLUGIN_DEVELOPMENT.md)。
