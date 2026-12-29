# Plugin API v3 积木、遥测、MCP 与生态能力参考

完整 TypeScript 类型见 [index.d.ts](../../../../packages/plugin-sdk/index.d.ts)、纯 ESM 构建器见 [blocks.js](../../../../packages/plugin-sdk/blocks.js)、图标白名单见 [widget-icons.json](../../../../packages/plugin-sdk/widget-icons.json)。

---

## 1. 设备真源与卡片派生

1. 在 `setup(ctx)` 中调用 `ctx.devices.register(descriptor)` 声明：
   - `deviceId`、`name`、`category`、`riskTier`（`'L1' | 'L2' | 'L3'`）；
   - `properties`（每个属性声明 `label`、`valueType`、`unit?`、`min?`/`max?`/`step?`、`enumValues?`、`readable`、`writable`、`riskTier?`）；
   - `actions`（每个动作声明 `label`、`description`、`inputSchema`、`riskTier`、`idempotent`）；
   - `card`（`artwork?`、`connectionProp?`、`subtitle: CardTextPart[]`、`activeProp?`、`shortcut?: { kind: 'power' | 'action', prop?, action?, icon? }`、`largePresentation?` 支持 `minProp` / `maxProp`）。
2. 状态变化时调用：
   ```ts
   ctx.devices.publishState(deviceId, {
     connection: 'connected',
     properties: { power: true, actualRpm: 1300 },
     cardOverride: { active: true }, // 可选：name / artwork / subtitle / active
   });
   ```
   - 宿主在一次原子操作中更新权威属性（供 MCP `plugin_read_device` 读取）、重新派生首页与桌面卡片副标题与激活态（优先 `cardOverride.active`，否则由 `card.activeProp` 派生），并按 10Hz 尾沿合并推送 `PluginCardDelta(revision)`。

---

## 2. 内置 MCP `plugin_control_device` 路由约定

开启 **设置 → MCP** 服务后，已启用插件设备自动通过 3 个固定工具向 AI 助手开放：`plugin_list_devices`、`plugin_read_device` 与 `plugin_control_device`（强制 UUID `requestId` 写前防重放日志与严格 Schema 校验）。

`plugin_control_device` 执行写操作时，宿主先按设备注册的 `properties` / `actions` 校验参数，再统一路由到插件的 `onCardAction(event)`：

| MCP `operation` | 宿主校验依据 | 派发给 `onCardAction(event)` 的载荷 | 插件侧必须做的事 |
| --- | --- | --- | --- |
| `"setProperty"` | `properties[target]` 必须存在且 `writable: true`，`value` 满足类型、`min`/`max`、`enumValues` | `{ deviceId, action: target, value }`（`action` 即**属性名**） | 为每个 `writable: true` 属性在 `onCardAction` 中处理并真实写入硬件/远端，然后通过 `publishState` 同步确认态；不支持时显式 `throw new Error(...)` |
| `"invokeAction"` | `actions[target]` 必须存在，`value` 满足 `inputSchema`（含 `required`、`additionalProperties: false`） | `{ deviceId, action: target, value }`（`action` 即**动作名**） | 兼容直接传入标量值或 `inputSchema` 对象参数（如 `typeof value === 'object' ? value.rpm : value`） |

> 严禁在 `onCardAction` 中忽略未识别的 `action` 后静默返回 `undefined`，否则 MCP 日志会将未执行的控制错误记录为 `submitted`。

---

## 3. 详情页全部 23 种积木与 `onBlockAction` 载荷速查

在 `renderDetail(deviceId)` 返回扁平 `BlockNode[]`（完整字段说明见 [详情页与卡片规范](../../../PLUGIN_CUSTOM_DETAIL.md)）：

- **页头与只读展示（5 种，不触发 `onBlockAction`）**：`header`（支持 `connection` / `metrics` / `status` 的 `product-panel` 页头）、`section`（扁平分组标题）、`readings`（多列自动换行读数卡）、`chart`（折线/柱状图）、`progress`（进度条）。
- **交互控制与状态（18 种）**：

| 积木 `type` | 默认 `event.action`（未显式传 `action` 时） | `event.value` / `event.fileHandle` |
| --- | --- | --- |
| `power-card` | `prop ?? 'toggle'` | `boolean`（目标开关态 `!on`） |
| `switches` | `item.action ?? item.prop ?? item.id` | `boolean` |
| `mode-card` | 选项：`prop ?? 'select'`；`headerSwitch`：`headerSwitch.action` | 选项：`option.value`；`headerSwitch`：`boolean` |
| `segmented` | `prop ?? 'select'` | `string`（`option.value`） |
| `slider` | 滑块：`prop ?? 'set'`；`footerSwitch`：`footerSwitch.action ?? footerSwitch.prop ?? footerSwitch.id` | 滑块：`number`；`footerSwitch`：`boolean` |
| `brightness` | `prop ?? 'set'` | `number` |
| `color-temp` | `prop ?? 'set'` | `number` |
| `curtain` | `prop ?? 'set'` | `number`（0–100） |
| `stepper` | `prop ?? 'step'` | `number` |
| `dropdown` | `prop ?? 'select'` | `string` |
| `color` | `prop ?? (colors ? 'setColors' : 'setColor')` | 单色：`string`（`#rrggbb`）；多色 `colors`：`string[]` |
| `input` | `prop ?? 'input'` | `number`（`inputKind === 'number'`）或 `string` |
| `curve` | `'setCurve'`（支持 `yStep?` 与自动小量程步长；设 `disabled: true` 切为只读查看态） | `Array<{ x: number; y: number }>` |
| `action-footer` | `primary.action` / `secondary.action` | `undefined` |
| `banner` | `node.action`（仅提供 `actionLabel` + `action` 时可点） | `undefined` |
| `wizard` | `'wizardStep'` | `{ direction: 'back' | 'next', stepId: string }` |
| `checklist` | 无 `submitLabel`：`'toggleItem'`；有 `submitLabel`：`'submitChecklist'` | `{ itemId, checked, selectedIds }` 或 `{ selectedIds }` |
| `file-picker` | `'pickFile'` | `fileHandle: { handleId, name, size, mime }`（同时写入 `value`），配合 `ctx.files.readChunk` / `close` 读取字节 |

---

## 4. `ctx.telemetry` 完整枚举键值（仅 Windows）

`telemetry` 为 Windows 专用能力（跨平台插件请声明在 `optionalPermissions` 并先检查 `ctx.capabilities.has('telemetry')`）。

### 4.1 `ctx.telemetry.read(metrics)` — 15 个指标 Key（`TelemetryMetricKey`）

| 指标 Key | 单位 | 合法值范围 | 指标 Key | 单位 | 合法值范围 |
| --- | --- | --- | --- | --- | --- |
| `cpuTemperature` | `°C` | `1..=125` | `cpuFrequency` | `MHz` | `1..=12000` |
| `cpuUtilization` | `%` | `0..=100` | `cpuFanSpeed` | `RPM` | `0..=30000` |
| `gpuTemperature` | `°C` | `1..=130` | `systemFanSpeed` | `RPM` | `0..=30000` |
| `gpuUtilization` | `%` | `0..=100` | `gpuHotspotTemperature` | `°C` | `1..=130` |
| `memoryUtilization` | `%` | `0..=100` | `gpuFrequency` | `MHz` | `1..=12000` |
| `gpuPower` | `W` | `0..=2000` | `gpuFanRpm` | `RPM` | `0..=30000` |
| `gpuFanSpeed` | `%` | `0..=100` | `diskTemperature` | `°C` | `1..=105` |
| `cpuPower` | `W` | `1..=1000` | | | |

返回 `Record<string, { metric, value, source }>`；当前无可用传感器的指标不会出现在返回对象中（切勿把缺失当 `0`）。

### 4.2 `ctx.telemetry.hostInfo(key)` — 9 个主机信息 Key（`TelemetryHostInfoKey`）

`cpuName` · `cpuSpecs` · `motherboardName` · `biosVersion` · `memorySummary` · `gpuSummary` · `storageSummary` · `osVersion` · `batterySummary`（不可用时返回 `null`）。

---

## 5. 外设、网络、服务与 `ctx.mijia` 米家联动

- **L1 外设通信（Windows）**：
  - `ctx.ble`（WinRT GATT，零 Base64 `Uint8Array`，强制校验 `serviceUuids`、`namePrefixes` 与连接归属，禁 `0x1812` HID 键鼠特征）；
  - `ctx.hid`（原生 `hidapi` 字节读写，严禁标准键盘/鼠标 Usage Page）；
  - `ctx.serial`（`permissions.serial: true` 枚举全部可用串口，或传 `{ devices: [{ vendorId, productId }] }` 按 VID/PID 白名单过滤）；
  - `ctx.display`（L1 主进程用户态刷新率与 DDC/CI 亮度/输入源控制，零 UAC）。
- **L2 本机硬件控制（Windows）**：`ctx.hardware`（GPU 功耗墙/温度墙/风扇、主板 PWM、WMI），强制不可变物理标识租约（如 `pci:0000:01:00.0:<uuid>`、`pwm:<chip>`、`wmi:root/wmi`）+ 4 把全局总线互斥锁（`PCI`/`ISA`/`EC`/`SMBUS`）+ Watchdog 进程退出/S0ix 休眠恢复兜底。
- **三档网络与加密（全平台）**：
  - `net.public`（域名白名单 + DNS 后置私网/回环拒绝防 SSRF + 跨源重定向剥离 `Authorization`/`Cookie` + 流式响应体上限防炸弹）；
  - `net.lan`（仅 RFC1918 私网 / ULA / 链路本地，支持 `fetch`、`connectTcp`、`upgradeAead`、`mdnsBrowse`、`connectMqtt`，不含回环）；
  - `net.loopback`（显式声明 `ports`，硬拒绝宿主 MCP 等内部端口 `FORBIDDEN_HOST_PORT`）；
  - `ctx.crypto`（SHA-256/512、HMAC-SHA256、Ed25519、X25519、ChaCha20-Poly1305/AES-256-GCM、RFC 5054 3072-bit SRP-6a）。
- **跨插件服务（`ctx.services`）**：自定义服务名必须以 `<pluginId>.` 为前缀，`standard.*` 全局唯一，最大调用深度 4；`use()` 返回的 `ServiceHandle` 支持 `call`、`onStateChange` 与 `dispose()`。
- **受控米家联动（`ctx.mijia`）**：声明 `permissions.mijia: { read: true, write: true, scenes: true }`（按需最小化勾选）。内置 `plugins/home-assistant-v3` 仅演示 `net.lan` 局域网实体桥接、未使用 `ctx.mijia`；需要与米家设备/场景联动时按如下方式调用并妥善处理云端冷却与因果透传：

```ts
// 1. 批量读取米家属性（单插件 20 读/分钟，单次最多 20 项）
const rows = await ctx.mijia.readProperties(homeId, [
  { did: '123456', siid: 2, piid: 1 },
]);

// 2. 写入米家属性或执行场景（单插件 10 写/分钟，全局 30 写/分钟，云端退避 manual=false）
const writeRes = await ctx.mijia.setProperty(homeId, '123456', 2, 1, true, incomingCausal);
if (!writeRes.accepted && writeRes.retryAfterSeconds) {
  ctx.log.warn('MiJia cloud cooling down', { retryAfterSeconds: writeRes.retryAfterSeconds });
}

// 3. 执行手动场景（若经跨插件服务链路触发，自动透传并单调合并 CausalContext，3 跳封顶）
await ctx.mijia.runScene(homeId, 'scene_evening_mode', writeRes.causal);
```
