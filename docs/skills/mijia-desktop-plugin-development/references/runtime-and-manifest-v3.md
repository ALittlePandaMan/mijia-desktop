# Plugin API v3 运行时、清单、测试夹具与 L3 Sidecar 线协议参考

本文严格以 Rust/TS 源码为真源，完整列出 Plugin API v3 的清单校验、QuickJS-NG 沙箱生命周期、TypeScript 构建打包流、`mijia-plugin-cli test --fixture` JSON Schema 以及 L3 Native Sidecar 8 字节头混合帧与 JSON-RPC 线协议。完整类型定义见 [index.d.ts](../../../../packages/plugin-sdk/index.d.ts) 与 [plugin.schema.json](../../../../packages/plugin-sdk/plugin.schema.json)。

---

## 1. `plugin.json` 结构与跨平台规则

```json
{
  "apiVersion": 3,
  "id": "vendor.product",
  "name": "示例插件",
  "version": "1.0.0",
  "description": "简洁说明支持的外设或平台",
  "author": "AuthorName",
  "license": "MIT",
  "minHost": "0.1.11",
  "icon": "assets/icon.png",
  "platforms": ["windows"],
  "runtime": {
    "kind": "js",
    "entry": "dist/index.mjs"
  },
  "permissions": {
    "hid": true,
    "storage": true,
    "desktopWidgets": true
  },
  "optionalPermissions": {
    "telemetry": true
  }
}
```

### 关键校验规则

- `apiVersion` 必须为 `3`；`id` 匹配 `[a-z0-9][a-z0-9._-]{1,63}` 且跨版本稳定；`version` 与 `minHost` 为合法 SemVer。
- `platforms` 必填非空，可选 `"windows"` / `"macos"` / `"linux"` 或 6 项精确架构 `"windows-x64"` / `"windows-arm64"` / `"macos-x64"` / `"macos-arm64"` / `"linux-x64"` / `"linux-arm64"`。
- **平台能力硬门禁**：`permissions` 中每项能力都必须被 `platforms` 展开后的全部目标架构支持，否则 `mijia-plugin-cli check` 与客户端安装器直接拒绝：
  - **全平台（Windows / macOS / Linux）**：`runtime.js`、`runtime.sidecar`、`net.public`、`net.lan`、`net.loopback`、`crypto`、`mijia`、`notify`、`storage`、`files`、`services`、`desktopWidgets`；
  - **仅 Windows（x64 + ARM64）**：`ble`、`hid`、`serial`、`hardware.display`、`telemetry`、`hardware.gpu`、`hardware.fans`、`hardware.wmi`；
  - **仅 Windows x64 安装版**：`telemetryService`（即 `telemetry.service`；Windows 便携版建议放在 `optionalPermissions` 并配合 `telemetry` 降级）。
- `permissions.files` 支持 `true` 或 `{ accept?: string[], maxBytes?: number }`；宿主在弹框和 `ctx.files.readChunk` 时强制校验该权限并将请求钳制在清单声明范围之内。
- `permissions.ble` 支持 `true` 或 `{ serviceUuids?: string[], namePrefixes?: string[] }`；宿主对 `ble.scan` 与 `ble.connect` 强制执行 `namePrefixes` 过滤，对读写订阅强制校验 `serviceUuids` 与跨插件连接归属，并全局拦截标准 BLE HID 键鼠服务（`0x1812` 及 `0x2a22`/`0x2a32`/`0x2a33`/`0x2a4a`–`0x2a4e`）。
- `runtime.kind === "js"`：入口与所有相对路径子模块均为 `.mjs`/`.js`，≤ 16 文件、总 JS ≤ 4 MiB、ZIP ≤ 16 MiB（解压累计 ≤ 32 MiB）；严禁 `node_modules`、`.cjs`、裸模块导入与符号链接。
- `runtime.kind === "sidecar"`：必须为 `platforms` 展开后的每个 `<os>-<arch>` 提供 `runtime.executable[target]` 及 64 位小写 `sha256`（伴随 DLL 写在 `libraries: [{ path, sha256 }]`），ZIP ≤ 64 MiB（解压累计 ≤ 128 MiB），首次启用或摘要变更需完成桌面高危二次确认。
- `assets/` 仅允许 PNG / WebP / JPEG 位图（校验文件头魔数，单文件 ≤ 2 MiB，禁止 `.svg`）。

---

## 2. QuickJS-NG 沙箱与生命周期

- 每个 JS 插件运行在独立 `std::thread` + 专属单线程 Tokio 运行时，不阻塞主窗口或摄像头解码。
- 预置最小 Web API Globals（`QuickJsPolyfillGlobals`）：`console`（`debug` / `info` / `log` / `warn` / `error`）、`TextEncoder`、`TextDecoder`、`URL`、`URLSearchParams`、`AbortController`、`AbortSignal`、`atob`、`btoa`、`structuredClone`、`queueMicrotask`、`performance.now()`、`setTimeout` / `clearTimeout`、`setInterval` / `clearInterval`。
- **导出契约（`PluginDefinition`）**：默认导出对象仅支持 4 个回调：
  - `setup(ctx): void | Promise<void>`（必填）
  - `renderDetail?(deviceId): BlockNode[] | Promise<BlockNode[]>`
  - `onCardAction?(event: CardActionEvent): void | Promise<void>`
  - `onBlockAction?(event: BlockActionEvent): void | Promise<void>`
- **清理机制**：所有清理逻辑（定时器、BLE/HID/串口/网络断开、硬件租约释放、状态落盘）**必须通过 `ctx.onDispose(() => ... | async () => ...)` 注册**。卸载或热重载时，宿主先按 LIFO 顺序调用所有 `onDispose` 回调并给予最多 **500ms** 窗口刷新异步 RPC，随后由 `EffectScope` 确定性回收全部残留资源。
- **5 层防过载保护**：32 MiB 内存 / 1 MiB 栈 / 单回合 500ms 中断预算、单回合 ≤ 1,000 微任务、控制面（60 突发 / 30/s）+ 二进制面（240 突发 / 120/s）+ 定时器（活跃上限 64、240 突发 / 120/s）令牌桶限流、最多 32 个并发在途 RPC、10 秒内触发限流 ≥ 20 次或连续故障自动熔断（`CIRCUIT_OPEN`）并推送 `plugin-v3-fault` 事件刷新界面状态。

---

## 3. 标准 TypeScript + `esbuild` 干净发布目录构建流

在独立插件工程中安装 `@mijia-desktop/plugin-sdk` 作为 `devDependencies`，将构建产物与静态资源输出至独立的干净发布目录（如 `stage/`），再校验与打包：

```bash
# 1. TypeScript 严格类型检查
npx tsc --noEmit

# 2. esbuild 打包为纯标准 ESM（自动内联 @mijia-desktop/plugin-sdk/blocks，零运行时依赖）
npx esbuild src/index.ts \
  --bundle --format=esm --platform=neutral --target=es2022 \
  --outfile=stage/dist/index.mjs

# 3. 复制 plugin.json 与位图资源到 stage/（切勿复制 node_modules、src/、.ts、.cjs、.svg）
cp plugin.json stage/plugin.json
cp -r assets stage/assets

# 4. 离线 CLI 静态校验 + 零泄漏模拟测试
cargo run --manifest-path ../mijia-desktop/src-tauri/plugin-cli/Cargo.toml --locked -- check stage
cargo run --manifest-path ../mijia-desktop/src-tauri/plugin-cli/Cargo.toml --locked -- test stage --fixture fixtures/offline.fixture.json

# 5. 将 stage/ 内容打包为 mijia-plugin.zip（确保 plugin.json 在 ZIP 根目录）
(cd stage && zip -r ../mijia-plugin.zip .)
cargo run --manifest-path ../mijia-desktop/src-tauri/plugin-cli/Cargo.toml --locked -- check mijia-plugin.zip
```

开发联调时，在客户端 **设置 → 插件 → 商店 → 本地目录** 直接选择 `stage/` 即可触发自动防抖热重载。

---

## 4. 离线 CLI 测试夹具 JSON Schema（`mijia-plugin-cli test --fixture`）

夹具文件对应 Rust `CliTestFixture`（`src-tauri/plugin-cli/src/lib.rs`）与 `MockFixtureData`（`src-tauri/src/plugin_v3/backend.rs`），所有字段均为 `camelCase`：

```jsonc
{
  // 可选：指定模拟宿主平台，缺省为 windows-x64 / installer / CLI 所用的桌面客户端版本
  "hostPlatform": {
    "os": "windows",            // "windows" | "macos" | "linux"
    "arch": "x64",              // "x64" | "arm64"
    "target": "windows-x64",
    "packageKind": "portable",  // "installer" | "portable" | "app" | "deb" | "rpm" | "unknown"
    "hostVersion": "0.1.11"
  },
  // 离线 Mock 传输与初始状态（所有子字段均可选）
  "mock": {
    "bleDevices": [
      { "id": "ble://demo-1", "name": "Demo Device", "connected": true, "battery": 85, "lowEnergy": true, "paired": true }
    ],
    "bleReads": { "<serviceUuid>|<charUuid>": "010203" },
    "bleInitialNotifications": [
      { "serviceUuid": "...", "characteristicUuid": "...", "payloadHex": "5aa5...", "delayMs": 0 }
    ],
    "bleWriteRules": [
      {
        "serviceUuid": "...",
        "characteristicUuid": "...",
        "matchPrefixHex": "5aa509",
        "emitNotifications": [
          { "serviceUuid": "...", "characteristicUuid": "...", "payloadHex": "5aa50903ff0b", "delayMs": 0 }
        ]
      }
    ],
    "telemetry": {
      "cpuTemperature": { "metric": "cpuTemperature", "value": 64, "source": "mockSensor" }
    },
    "hostInfo": { "cpuName": "Offline Mock CPU" },
    "initialStorage": { "theme": "dark" },
    "displayRefresh": { "currentHz": 120, "ratesHz": [60, 120, 144] },
    "displayMonitors": [
      {
        "id": "display-1", "name": "主显示器", "primary": true, "supportsBrightness": true,
        "brightness": { "current": 70, "min": 0, "max": 100 },
        "inputSource": { "current": 15, "supported": [15, 17] }
      }
    ],
    "hardwareGpus": [ /* HardwareGpuInfo[] */ ],
    "hardwareBusContentionChannels": [],
    "hardwareElevationBanner": "便携模式说明",
    "httpRules": [
      { "urlPrefix": "http://192.168.1.50:8123/api/states", "method": "GET", "status": 200, "headers": {}, "bodyJson": [] }
    ],
    "mdnsRecords": [
      { "serviceType": "_hap._tcp.local.", "instanceName": "Demo", "host": "demo.local", "port": 51826, "addresses": ["192.168.1.20"], "txt": {} }
    ],
    "hidDevices": [
      { "path": "mock://hid/0", "vendorId": 1155, "productId": 22352, "usagePage": 65280, "usage": 1, "productName": "Demo HID" }
    ],
    "hidReads": { "mock://hid/0": "0102" },
    "serialPorts": [{ "id": "mock://com/1", "vendorId": 6790, "productId": 29987 }],
    "serialReads": { "mock://com/1": "4f4b" },
    "mijiaProperties": { "<homeId>|<did>|<siid>|<piid>": true }
  },
  // 可选：启动后卡片断言
  "expectMinCards": 1,
  "expectInitialCard": {
    "cardId": "@plugin:vendor.product:dev1",
    "subtitle": "已连接",
    "connection": "connected",
    "active": true,
    "largeMax": 4000,
    "hasShortcut": false
  },
  // 按顺序执行的交互动作
  "actions": [
    {
      "kind": "renderDetail",        // "renderDetail" | "cardAction" | "blockAction"
      "deviceId": "dev1",
      "expectMinBlocks": 3,
      "expectBlockTypes": ["header", "section", "slider"]
    },
    {
      "kind": "cardAction",
      "deviceId": "dev1",
      "action": "setTargetRpm",
      "value": 2400,
      "expectError": false,
      "expectCard": { "cardId": "@plugin:vendor.product:dev1", "subtitle": "已连接 | 2400 rpm" }
    },
    {
      "kind": "blockAction",
      "deviceId": "dev1",
      "blockId": "rpm-slider",
      "action": "setTargetRpm",
      "value": 2600
    }
  ],
  // 可选：断言 BLE 写记录按顺序包含以下帧
  "expectWrites": [
    { "serviceUuid": "...", "characteristicUuid": "...", "payloadHex": "5aa509020b" }
  ]
}
```

完整运行示例见 [mijia-plugin-cli README](../../../../src-tauri/plugin-cli/README.md)。

---

## 5. L3 Native Sidecar 8 字节头混合帧与 JSON-RPC 线协议

L3 Sidecar 通过标准输入（宿主 → Sidecar）与标准输出（Sidecar → 宿主）交换**8 字节定长头混合二进制帧**；`stderr` 每行自动采集进插件结构化日志环。

### 5.1 启动环境变量与托管策略

- 启动前宿主校验目标二进制与全部 `libraries` 的 SHA-256（本地目录 Link 模式自动经 `<data_dir>/.shadow/<pluginId>/<runUuid>/` Shadow Copy 启动以消除文件锁）；
- Windows 使用独立 Job Object（`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`），Unix 使用独立进程组，保证主进程退出或熔断时零孤儿进程；
- 宿主注入环境变量：`MIJIA_PLUGIN_ID`、`MIJIA_PLUGIN_VERSION`、`MIJIA_PLUGIN_HOST_VERSION`、`MIJIA_PLUGIN_TARGET`、`MIJIA_PLUGIN_PROTOCOL=v3-framed`。

### 5.2 8 字节定长帧头（小端序）

```text
Offset  Size  Field        Description
0       1     magic        固定 0x4D ('M')
1       1     frame_type   0x01 = ControlJson (≤ 1 MiB)
                           0x02 = BinaryStream (≤ 4 MiB)
                           0x03 = ShmDescriptor (≤ 4 KiB)
2       2     flags        u16 LE，当前填 0
4       4     payload_len  u32 LE，后续 payload 字节数
8       N     payload      具体帧内容
```

- **`0x01` ControlJson**：UTF-8 JSON-RPC 2.0 请求 / 响应 / 通知（`"jsonrpc": "2.0"`，含可选 `error.errorCode: PluginV3ErrorCode`）；
- **`0x02` BinaryStream**：`[channel_id: u32 LE][seq: u32 LE][raw_bytes]`，受独立二进制令牌桶（240 突发 / 120/s）限流，不阻塞控制面。其中通道 `0xFFFF_FF01` 保留用于宿主向 Sidecar 零 Base64 投递 `files.readChunk` 字节块；
- **`0x03` ShmDescriptor**：UTF-8 JSON `{ pluginId, ringId, mappingName, capacityBytes, slotBytes }`，`mappingName` 必须严格匹配 `Local\MijiaPluginShm.<pluginId>.<ringId>` 且 `capacityBytes ≤ 16 MiB`。

### 5.3 控制面 JSON-RPC 方法清单

**宿主 → Sidecar 请求 / 通知**：

| 方法 | 载荷 | 说明 |
| --- | --- | --- |
| `lifecycle.init` | `{ pluginId, version, platform, activeCapabilities, hardwareRecoveryHook }` | 启动首包握手（超时即终止） |
| `detail.render` | `{ deviceId }` | 返回 `BlockNode[]` |
| `card.action` | `{ deviceId, action, value? }` | 卡片快捷操作与 MCP `plugin_control_device` 入口 |
| `block.action` | `{ deviceId, blockId, action, value?, fileHandle? }` | 详情积木交互入口 |
| `services.invoke` | `{ serviceName, method, params, callerPluginId, causal, callStack }` | 入站跨插件服务调用 |
| `services.stateChanged`（通知） | `{ handleId, state, providerPluginId }` | 上游服务 `available` / `suspended` 状态变化 |
| `lifecycle.beforeStop` | `{ reason: "hostStop" }` | 仅声明 `hardwareRecoveryHook: true` 时发送，限时 **2,000ms** 恢复硬件后停机 |

**Sidecar → 宿主请求**：

- **日志与设备真源**：`log`、`devices.register`、`devices.publishState`（`{ deviceId, state }`）、`devices.unregister`；
- **存储**：`storage.get`、`storage.set`、`storage.delete`、`storage.getSecret`、`storage.setSecret`、`storage.deleteSecret`；
- **遥测与显示**：`telemetry.read`、`telemetry.hostInfo`、`display.getRefreshRates`、`display.setRefreshRate`、`display.listMonitors`、`display.getBrightness`、`display.setBrightness`、`display.getInputSource`、`display.setInputSource`；
- **L2 硬件代理**：`hardware.status`、`hardware.listGpus`、`hardware.acquireLease`、`hardware.heartbeatLease`、`hardware.releaseLease`、`hardware.setGpuPower`、`hardware.setGpuTempLimit`、`hardware.setGpuFan`、`hardware.setMotherboardPwm`、`hardware.wmiWrite`；
- **受控文件句柄**：`files.readChunk`（经 `0x02` 通道 `0xFFFF_FF01` 返回原始字节并回复 `{ channelId, seq, length }`）、`files.close`；
- **跨插件服务与通知**：`services.provide`、`services.unprovide`、`services.use`、`services.call`、`services.release`、`notify.send`；
- **受控米家联动**：`mijia.readProperties`、`mijia.setProperty`、`mijia.runScene`（均严格按 `mijia.read` / `mijia.write` / `mijia.scenes` 细分权限与单调 `CausalContext` 校验）。

卡片、积木、遥测键值与 MCP 路由详见 [积木与能力参考](blocks-and-capabilities-v3.md)。
