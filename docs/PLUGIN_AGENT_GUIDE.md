# Mijia Desktop 外部插件仓库 `AGENTS.md` 模板（Plugin API v3）

> 本文档可直接复制为独立外部插件仓库根目录的 `AGENTS.md`（同步维护于 [packages/plugin-sdk/AGENTS.md](../packages/plugin-sdk/AGENTS.md)），供开发者与 Claude Code / Cursor / Codex / Antigravity 等 AI 编码助手遵循。

---

## 1. 目标协议与产物边界

- 仅针对 **Mijia Desktop Plugin API v3**（`plugin.json` 中 `"apiVersion": 3`）开发，**不要使用已退役的旧版 v1/v2 WASM `manifest.json`**。
- JS 插件必须通过 `esbuild` / `rollup` 打包为纯标准 ESM（入口如 `dist/index.mjs`，最多 16 个相对路径 `.mjs`/`.js` 文件，总计 ≤ 4 MiB），输出至**独立的干净发布目录（如 `stage/`）**：
  - 发布目录与最终 `mijia-plugin.zip` 中**严禁包含 `node_modules/`、`src/*.ts`、`.cjs`、`require()`、符号链接或 `.svg` 图片**；
  - 位图资源仅放 `assets/` 下，仅允许 PNG / WebP / JPEG（单文件 ≤ 2 MiB）；
  - 纯 JS ZIP ≤ 16 MiB（解压累计 ≤ 32 MiB），L3 Sidecar ZIP ≤ 64 MiB（解压累计 ≤ 128 MiB）。
- `plugin.json` **必须显式声明非空 `platforms`**（`windows` / `macos` / `linux` 或 6 项 `<os>-<arch>`）。
  - 仅 Windows 支持的能力：`ble`、`hid`、`serial`、`hardware.display`、`telemetry`、`hardware.gpu`、`hardware.fans`、`hardware.wmi`、`telemetryService`（仅 Windows x64 安装版）；
  - 跨平台插件绝不能将仅 Windows 能力写入 `permissions`（应放入 `optionalPermissions` 并在运行期用 `ctx.capabilities.has(...)` 优雅降级）。

## 2. 插件导出与生命周期铁律

- 默认导出仅包含 `{ setup(ctx), renderDetail?, onCardAction?, onBlockAction? }`（**不存在顶层 `dispose` 导出方法**）。
- 所有清理逻辑（定时器、BLE/HID/串口/TCP/MQTT 连接、服务句柄、硬件租约、状态持久化）必须通过 `ctx.onDispose(() => ... | async () => ...)` 注册，确保卸载/热重载后 `EffectScope` 零泄漏（宿主在卸载前给予最多 500ms 刷新异步清理）。
- **单一状态真源**：
  - `setup(ctx)` 中调用 `ctx.devices.register(...)` 声明设备 `properties`、`actions` 与 `card`；
  - 设备状态更新统一通过 `ctx.devices.publishState(deviceId, { connection, properties, cardOverride? })` 发布；卡片激活高亮通过 `card.activeProp` 或 `cardOverride.active` 控制；
  - `card.shortcut` 若声明必须包含 `kind: 'power' | 'action'`；无软开关的外设建议省略 `shortcut`。

## 3. 真实读数、静默回滚与 MCP 路由

- **绝不伪造已确认读数**：未收到设备 ACK / 回包确认前，禁止提前改写已确认属性并发布；控制失败时抛出错误，由宿主自动静默回滚界面控件。
- **零悬停提示与零控制 Toast**：不要在 UI 文案里拼装悬停说明或操作成功/失败提示语；严格区分数值 `0` 与缺失值 `—`。
- **完整 MCP 路由**：所有在 `properties` 中声明了 `writable: true` 的属性，**必须在 `onCardAction({ deviceId, action, value })` 中按属性名完成路由并真实执行**；未识别的 `action` 必须抛出错误，不可静默吞掉。
- **非阻塞 `renderDetail`**：`renderDetail(deviceId)` 仅基于内存缓存同步返回积木树，绝不在其中执行慢速硬件/网络轮询。

## 4. 详情页 23 种合法 `BlockNode` 类型

使用 `@mijia-desktop/plugin-sdk/blocks` 构造详情页积木，仅限以下 23 种真实类型：

- **页头与展示**：`header`、`section`（扁平标题，无嵌套/无折叠）、`readings`、`chart`、`progress`、`banner`；
- **开关与选择**：`power-card`、`switches`、`mode-card`（支持 `variant: 'icons' | 'segments'` 与 `headerSwitch`）、`segmented`、`dropdown`；
- **调节与输入**：`slider`（支持 `discrete`、`valueLabels`、`footerSwitch`）、`brightness`、`color-temp`、`curtain`、`stepper`、`curve`（支持 `yStep` 与 `disabled: true` 只读查看态）、`color`（单色 `hex` 或多色 `colors` 调色盘）、`input`；
- **流程与文件**：`action-footer`、`wizard`（内置离线 QR 二维码）、`checklist`、`file-picker`（需声明 `permissions.files`，经 `event.fileHandle` 与 `ctx.files.readChunk` / `close` 读取字节）。

`ctx.telemetry.read` 仅支持 15 个标准键（`cpuTemperature`、`cpuUtilization`、`gpuTemperature`、`gpuUtilization`、`memoryUtilization`、`gpuPower`、`gpuFanSpeed`、`cpuPower`、`cpuFrequency`、`cpuFanSpeed`、`systemFanSpeed`、`gpuHotspotTemperature`、`gpuFrequency`、`gpuFanRpm`、`diskTemperature`）；`ctx.telemetry.hostInfo` 仅支持 9 个标准键（`cpuName`、`cpuSpecs`、`motherboardName`、`biosVersion`、`memorySummary`、`gpuSummary`、`storageSummary`、`osVersion`、`batterySummary`）。

## 5. 离线测试与验收门禁

- **严禁自动化测试向真实硬件、蓝牙/HID 外设或线上米家账号发写指令**；全部自动化测试必须使用离线 Mock 夹具。
- 每次提交或打包前必须跑通：
  1. `npx tsc --noEmit` 与构建干净发布目录 `stage/`；
  2. `mijia-plugin-cli check stage`（清单、跨平台、ESM 模块、资源白名单全绿）；
  3. `mijia-plugin-cli test stage --fixture fixtures/offline.fixture.json`（覆盖核心读写、失败回滚、MCP `cardAction` 路由，并断言退出后 `EffectScope` 零泄漏）；
  4. 打包 `mijia-plugin.zip` 后再次执行 `mijia-plugin-cli check mijia-plugin.zip`。
- 向用户汇报结果时，明确区分「离线夹具已验证」与「真机待验证 / 已验证型号」。未经用户明确指令，不执行 `git push` 或发布 Release。

详细参考：[PLUGIN_DEVELOPMENT.md](PLUGIN_DEVELOPMENT.md) · [PLUGIN_CUSTOM_DETAIL.md](PLUGIN_CUSTOM_DETAIL.md) · [SDK README](../packages/plugin-sdk/README.md) · [CLI README](../src-tauri/plugin-cli/README.md)。
