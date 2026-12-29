# Plugin API v3 积木、通信与生态能力参考

完整字段签名见 [index.d.ts](../../../../packages/plugin-sdk/index.d.ts) 与 [blocks.ts](../../../../packages/plugin-sdk/blocks.ts)。

## 1. 设备真源与卡片派生

1. 在 `setup(ctx)` 中调用 `ctx.devices.register(descriptor)` 声明：
   - `deviceId`、`name`、`category`、`riskTier`（`'L1' | 'L2' | 'L3'`）；
   - `properties`（每个属性声明 `label`、`valueType`、`unit`、`min`/`max`/`step`、`enumValues`、`readable`/`writable`）；
   - `actions`（每个动作声明 `label`、`inputSchema`、`riskTier`、`idempotent`）；
   - `card`（`subtitle` 模板、`artwork`、`shortcut` 及可选 `largePresentation` 动态滑块，支持 `minProp` / `maxProp`）。
2. 状态变化时调用 `ctx.devices.publishState(deviceId, { connection, properties, active? })`：
   - 宿主在一次原子操作中更新权威属性（供 MCP `plugin_read_device` 读取）、重新派生首页与桌面卡片副标题与快捷状态，并按 10Hz 尾沿合并推送 `PluginCardDelta(revision)`。

## 2. 详情页 22 种积木速查

在 `renderDetail(deviceId)` 中返回 `BlockNode[]`（可使用 `blocks.*` Builder）：

- **展示与布局**：`header`（`product-panel` 页头，支持 `metrics` 与 `status` 行内读数）、`section`、`reading-row`、`reading-grid`、`kv-list`、`banner`、`progress`、`chart`。
- **交互控件**：`power`、`toggle`、`mode`、`segmented`、`slider`（支持 `discrete`、`valueLabels`、`footerSwitch`）、`stepper`、`dropdown`、`button`、`button-group`、`color-swatch`、`curve`（支持编辑与 `readonly: true` 只读曲线展示）。
- **向导与文件**：`wizard`（支持标准二维码画布）、`checklist`（搜索 + 分组勾选 + 批量提交）、`file-picker`（返回受控只读 `FileHandle`，配合 `ctx.files.readChunk` / `close` 读取字节，不暴露磁盘路径）。

## 3. 硬件、网络与跨生态能力

- **L1 外设通信**：`ctx.ble`（WinRT GATT，零 Base64 `Uint8Array`，自动拦截标准 `0x1812` HID 键盘鼠标通道）、`ctx.hid`（原生 `hidapi` 字节读写，走高频二进制令牌桶）、`ctx.serial`（串口读写）、`ctx.display`（刷新率与 DDC/CI 亮度，主进程用户态执行）、`ctx.telemetry`（CPU/GPU 温度等主机传感器读数）。
- **L2 本机硬件控制**：`ctx.hardware`（GPU 功耗墙/温度墙/风扇、主板 PWM、WMI），强制通过物理标识租约 + 全局总线互斥锁（`Global\Access_{PCI,ISA,EC,SMBUS.HTP.Method}`）+ Watchdog 进程退出/睡眠恢复兜底。
- **三档网络与加密**：`net.public`（域名白名单 + DNS 后置私网/回环拒绝防 SSRF）、`net.lan`（仅 RFC1918 私网与 mDNS/MQTT，不含回环）、`net.loopback`（显式声明端口，硬拒绝宿主 MCP/内部端口）；支持 TCP `upgradeAead` 加密流与 `ctx.crypto`。
- **跨插件服务与米家联动**：
  - `ctx.services.provide(name, version, handlers)` / `ctx.services.use(name, versionRange)`：自定义名需 `<pluginId>.` 前缀，`standard.*` 全局唯一，最大调用深度 4 防循环；
  - `ctx.mijia`（`readProperties` / `setProperty` / `runScene`）：声明 `permissions.mijia` 后默认可访问当前登录账号全部家庭，强制受账号切换吊销、共享云端退避（`manual = false`）、滑窗配额（20 读/分、10 写/分/插件、30 写/分全局）与 3 跳 `CausalContext` 防死循环保护。
- **内置 MCP 固定工具**：开启 **设置 → MCP** 服务后，已启用插件设备默认通过 `plugin_list_devices`、`plugin_read_device`、`plugin_control_device`（强制 UUID `requestId` 防重放与 Schema 校验）向 AI 助手开放。
