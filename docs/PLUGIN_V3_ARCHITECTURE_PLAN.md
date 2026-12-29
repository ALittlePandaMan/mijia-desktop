# 米家 Desktop 下一代插件系统（Plugin API v3）架构设计与实施计划

> [!NOTE]
> **历史设计归档**：本文档记录了 Plugin API v3 从 Phase 0 到 Phase 4 的原始架构决策与分阶段实施规划。**最新且具权威性的插件开发契约、23 种积木载荷与能力接口请以 [PLUGIN_DEVELOPMENT.md](PLUGIN_DEVELOPMENT.md)、[PLUGIN_CUSTOM_DETAIL.md](PLUGIN_CUSTOM_DETAIL.md) 及 [packages/plugin-sdk/index.d.ts](../packages/plugin-sdk/index.d.ts) 为准。**

> [!IMPORTANT]
> **文档状态：Phase 0 冻结基线版本（Frozen Baseline — Ready for Phase 0）**
> - 本文档已完成源码审计、安全评审与最终拍板，作为 Plugin API v3 分阶段实施的**唯一技术真源**。
> - **核心路线**：保留并扩展 [src/ui-kit](../src/ui-kit) 米家积木 UI；通过 **“单一设备状态真源 + 类 DeepSeek Harness 的 `ctx`/Service Seam/`Effect Scope` + QuickJS-NG 独立线程 / Native Sidecar 双运行时”**，让外设、跨生态智能家居（Home Assistant / 绿米 / 华为开放协议 / Apple HomeKit / Matter / MQTT）与本机 PC 底层硬件控制全部做到 **“只写插件、不改主程序”**。
> - **去风险迁移**：Phase 0–2 期间 `plugin_v3` 与旧 v2 并行挂载；待 Phase 2 飞智 BS2 Pro v3 全量离线与实机回归验收后，于 **Phase 2.5** 独立退役旧 v2 WASM 与 `wasmi`。

---

## 1. 总体架构：一套语义、传输分层、双运行时、积木渲染

```mermaid
flowchart TB
    subgraph HostRust["Rust 宿主主进程（普通用户权限常驻，主 Tokio 运行时）"]
        Vault["绝对隔离区（米家 Cookie / passToken / OAuth / 摄像头密钥 / MCP Bearer Key / 标准键鼠防盗录）"]
        CoreBus["Plugin v3 管理器（Effect Scope 自动回收 / Service Seam / 统一 Device Registry / 平台预检）"]
        Gateways["能力网关（L1 BLE / HID / Serial / L1 Display / 三档 Net + 加密流 / Crypto / Telemetry / Storage / FileHandle / Notify / 受控 Mijia）"]
        McpBridge["内置 MCP Server（src-tauri/src/mcp：Bearer Token 鉴权 + 10 固定工具）"]
        HwClient["L2 硬件客户端（安装版可选服务 / 便携与开发态按需 UAC 会话 Broker）"]
    end

    subgraph Elevated["独立提权硬件域（L2，按需启用）"]
        HwSvc["mijia-hardware-broker.exe（安装版 --service 或交互跳板 / 便携版会话进程）"]
        BusMutex["PC 生态全局总线锁（PCI / ISA / EC / SMBUS）+ 内部硬件租约表"]
        Watchdog["独立提权 Watchdog --restore（BREAKAWAY_FROM_JOB + WaitForSingleObject + S0ix + Preshutdown + DisarmAndExit）"]
        HwSvc --- BusMutex
        HwSvc <--> Watchdog
    end

    subgraph Runtimes["隔离运行时（共享控制面语义，数据面分层优化）"]
        QJS["内置 QuickJS-NG（独立 std::thread + current_thread Tokio，有界通道通信，纯 ESM + Uint8Array）"]
        Sidecar["L3 Native Sidecar（OS 独立进程 + Job Object + Shadow Copy + 混合二进制帧 / SHM）"]
    end

    subgraph FrontendUI["前端统一米家 UI 积木层（严格遵守 widget-boundary）"]
        HomeGrid["主窗口首页与房间网格（增量 revision Patch + 全尺寸卡片）"]
        DesktopWin["Windows 桌面固定卡片 widget.html（仅订阅已固定 deviceId，严禁引入 ECharts）"]
        BlockPage["主窗口详情页与向导（src/ui/plugin-blocks.ts + src/ui-kit 积木 + 交互锁）"]
        AssetProto["plugin-asset 自定义协议（位图白名单 + 路径防逃逸 + CSP 放行）"]
    end

    Gateways <--> CoreBus
    CoreBus <--> McpBridge
    CoreBus <--> HwClient
    HwClient <--> HwSvc
    CoreBus <-->|"有界通道：控制面 JSON-RPC + 数据面 Uint8Array"| QJS
    CoreBus <-->|"Named Pipe/stdio：控制面 0x01 + 二进制帧 0x02 / SHM 0x03"| Sidecar
    CoreBus -->|"PluginCardDelta / BlockPatch"| FrontendUI
    FrontendUI -->|"onCardAction / onBlockAction / onWizard"| CoreBus
    AssetProto --> FrontendUI
```

---

## 2. 空间可组合性、单一设备状态真源、MCP 闭环与 AI 开发工具链

### 2.1 跨插件 Service Seam 与防抢注规范（对齐 DeepSeek Harness / Cordis）

在 `plugin_v3/protocol.rs` 与 `Effect Scope` 中引入强版本跨插件服务注册与消费契约：

```ts
export interface ServiceCallMeta {
  callerPluginId: string;
  causal: CausalContext;
}

export interface ServiceHandle<T extends Record<string, (params: Json) => Promise<Json>>> {
  readonly name: string;
  readonly providerPluginId: string | null;
  readonly state: 'available' | 'suspended';
  call<K extends keyof T>(method: K, params: Parameters<T[K]>[0], opts?: { timeoutMs?: number }): ReturnType<T[K]>;
  onStateChange(listener: (state: 'available' | 'suspended') => void): Disposable;
}

export interface ServicesApi {
  provide(
    name: string,          // 命名规则见下方防抢注约束
    version: string,       // 合法 SemVer，如 "1.0.0"
    methods: Record<string, (params: Json, meta: ServiceCallMeta) => Promise<Json>>
  ): Disposable;
  use<T extends Record<string, (params: Json) => Promise<Json>>>(
    name: string,
    versionReq: string     // SemVer 约束，如 "^1.0.0"，由宿主 semver::VersionReq 校验
  ): ServiceHandle<T>;
}
```

- **命名防抢注与冲突策略（宿主 `provide()` 强制校验）**：
  1. **插件私有服务**：必须以 **`<pluginId>.`** 为前缀（例如 `openrgb.lighting`、`flydigi-cooler.thermal`）；若声明的 `<prefix>` 与调用方 `pluginId` 不一致，宿主直接拒绝 `INVALID_SERVICE_NAMESPACE`。
  2. **公共标准接口（保留命名空间 `standard.*`）**：如 `standard.lighting`、`standard.fan-advisor`、`standard.media-session`，同一标准接口在同一时刻**全局唯一**：
     - 首位满足接口契约的提供方自动成为活跃提供方；
     - 后注册的同名提供方默认返回 **`SERVICE_ALREADY_PROVIDED`**（并记录在候选提供方列表中）；
     - 仅当用户在**设置 → 插件 → 标准服务默认提供方**中显式切换该 `standard.*` 接口的默认提供方时，宿主才执行原子移交（先向旧提供方解绑、置消费方为 `suspended`，再绑定新提供方并切回 `available`）。
- **生命周期状态机（写入 `scope.rs`）**：

```mermaid
stateDiagram-v2
    [*] --> Suspended: "消费者调用 ctx.services.use 且尚无匹配提供方"
    [*] --> Available: "已存在满足 SemVer 的活跃提供方"
    Available --> Suspended: "提供方卸载 / 禁用 / 热重载 / 熔断 / 被用户切换"
    Suspended --> Available: "活跃提供方重新注册且满足 SemVer"
    Suspended --> [*]: "消费者自身 Scope 销毁"
    Available --> [*]: "消费者自身 Scope 销毁"
```

- **上游故障隔离与防循环**：提供方 `Effect Scope` 销毁时，宿主立刻置服务为 `Suspended`、对全部在途 RPC 返回可重试错误 `SERVICE_SUSPENDED` 并触发消费方 `onStateChange('suspended')`，**绝不崩溃下游插件**；跨插件调用维护 `call_stack: Vec<PluginId>`，最大嵌套深度 **4**，检测到循环或超深立即返回 `SERVICE_CYCLE_DETECTED`。
- **交付排期**：**Phase 0 冻结全部 Service Seam 协议 Schema 与 `.d.ts`**；**Phase 4 开放运行时路由实现**。

### 2.2 单一设备状态真源（Device Capability Schema）与内置 MCP Server 闭环

#### 消除“双写漂移”：单一原子状态真源

禁止插件分别维护 `ctx.devices` 与 `ctx.cards` 两份状态（彻底杜绝首页卡片显示 `2400 rpm` 而 MCP 读出旧值的问题）。所有设备共享唯一权威存储 `DeviceRuntimeState`：

```ts
export type RiskTier = 'L1' | 'L2' | 'L3';

export interface DevicePropertySchema {
  label: string;
  valueType: 'boolean' | 'number' | 'integer' | 'string' | 'enum' | 'array';
  unit?: string;
  min?: number;
  max?: number;
  step?: number;
  enumValues?: { value: string | number; label: string }[];
  readable: boolean;
  writable: boolean;
  riskTier?: RiskTier; // 缺省继承设备 riskTier
}

export interface DeviceActionSchema {
  label: string;
  description: string;
  inputSchema: JsonSchemaObject; // 强校验，禁止 additionalProperties: true
  riskTier: RiskTier;
  idempotent: boolean;
}

export type CardTextPart =
  | { literal: string }
  | { prop: string; prefix?: string; suffix?: string; fallback?: string };

export interface CardTemplateBinding {
  artwork?: string;
  connectionProp?: string;       // 可选绑定属性或显式传 connection
  subtitle: CardTextPart[];      // 自动按 ' | ' 拼接，直接绑定 properties 键名
  activeProp?: string;           // 直接从 properties 推导卡片高亮态
  shortcut?: { kind: 'power' | 'action'; prop?: string; action?: string; icon?: string };
  largePresentation?: CardPresentationBinding; // 大卡片直接绑定属性与动作
}

export interface DeviceCapabilityDescriptor {
  deviceId: string;              // 插件内唯一，正则 ^[a-z0-9][a-z0-9._-]{0,63}$
  name: string;
  category: 'cooler' | 'light' | 'ac' | 'curtain' | 'switch' | 'sensor' | 'pc-hardware' | 'peripheral' | 'other';
  riskTier: RiskTier;
  properties: Record<string, DevicePropertySchema>;
  actions: Record<string, DeviceActionSchema>;
  card?: CardTemplateBinding;    // 声明后由宿主直接基于 properties 派生首页与桌面卡片
}

// 唯一原子发布接口（单次修订同时更新属性真源、卡片增量与详情页通知）
export interface PublishStatePayload {
  connection?: 'reading' | 'connected' | 'disconnected';
  properties?: Record<string, Json>; // 写入前按 DevicePropertySchema 做类型与范围校验
  cardOverride?: Partial<CardRenderOverride>; // 仅用于覆盖标题/临时图标等非属性展示项
}
```

- 插件调用 **`ctx.devices.publishState(deviceId, payload)`** 时，宿主在同一个锁内原子递增 `revision`：
  1. 更新权威 `properties` 字典（MCP `plugin_read_device` 与详情页 `render` 读取同一份快照）；
  2. 基于 `card` 绑定模板自动求值派生最新 `PluginCardSnapshot` 并生成 `PluginCardDelta(revision)`（首页卡片与 Windows 桌面固定卡片与 MCP 永远消费同一帧已确认状态）；
  3. 仅当插件需要完全无设备语义的纯信息卡（如纯文本天气提示卡）时，才使用 `ctx.cards` 轻量快捷包装（其底层同样写入统一注册表并标记 `riskTier: 'L1', writable: false`）。

#### 内置 MCP Server 闭环（最终拍板：7 + 3 = 10 固定工具）

- **核验后的现有 MCP 架构**（[mcp/mod.rs](../src-tauri/src/mcp/mod.rs)、[transport.rs](../src-tauri/src/mcp/transport.rs)、[tools.rs](../src-tauri/src/mcp_core/tools.rs)、[local_secret.rs](../src-tauri/src/local_secret.rs)）：
  - 当前本地端点 `http://127.0.0.1:<local_port>/mcp`（默认 `8765`）**已强制启用 256-bit 随机 Bearer Token 鉴权**（密钥存于系统凭据库 `io.mijiadesktop.client.mcp.v1`，`transport.rs` 使用 `zeroize::Zeroizing` + `subtle::ConstantTimeEq` 常量时间比对、`key_epoch` 立即吊销、限制 `allowed_hosts`/`allowed_origins` 为本机回环、2 MiB 请求体上限、16 并发信号量）。
- **最终拍板方案**：
  - 在现有 7 个米家智能家居固定工具基础上，在**同一 `/mcp` 端点**新增 **3 个通用插件固定工具**（总计 **10 个固定工具**；绝不把单个插件设备动态注册进 `tools/list`，绝不恢复已退役的直控 MIoT 路由）：
    1. `plugin_list_devices({ pluginId?, category?, cursor? })`：只读，返回已注册插件设备的元数据、在线状态与属性/动作摘要；
    2. `plugin_read_device({ cardId, properties? })`：只读，直接读取统一 `DeviceRuntimeState` 中的最新已确认属性；
    3. `plugin_control_device({ cardId, requestId, operation: 'setProperty' | 'invokeAction', target, value? })`：写操作，强制携带 UUID `requestId` 写入 [journal.rs](../src-tauri/src/mcp_core/journal.rs) 执行持久化防重放（超时/未知结果绝不自动重放），并严格校验设备 Schema 与可写属性范围。
  - **默认暴露策略（实施后修订）**：
    - 不再在设置页单独增加「向 MCP 暴露插件设备」或按插件勾选的二次开关；只要用户在 **设置 → MCP** 开启本机 MCP 服务，所有已启用的插件设备均默认向 MCP 暴露并允许读写与动作控制（仍保留本机 256-bit Bearer 鉴权、固定 10 工具、UUID `requestId` 写前防重放与参数 Schema 校验）。
  - **文档与规范同步**：Phase 4 同步修订根目录 [AGENTS.md](../AGENTS.md) MCP 条款、[tools.rs](../src-tauri/src/mcp_core/tools.rs)、[guide.rs](../src-tauri/src/mcp_core/guide.rs)、[generate-mcp-guide.mjs](../scripts/generate-mcp-guide.mjs) 及 `docs/MCP*.md`，确保 `npm run mcp:docs:check` 与 `protocol_tests.rs` 全绿。

### 2.3 开发者与 AI 造插件的可验证闭环

1. **强类型 SDK（`packages/plugin-sdk/` → `@mijia-desktop/plugin-sdk`）**：
   - 零运行时依赖的 `index.d.ts` + 积木 Builder 辅助函数（`blocks.modeCard` / `slider` / `curve` / `chart` / `wizard` / `checklist` / `filePicker` / `banner` / `progress`）+ `plugin.schema.json`（Draft 2020-12，与 Rust `plugin_v3/manifest.rs` 单测互检）。
2. **离线 CLI 校验器与 Mock Runner（`src-tauri/plugin-cli/` → `mijia-plugin-cli`）**：
   - `mijia-plugin-cli check <dir|zip>` 执行全量静态检查：
     - `plugin.json` Schema、必填 `platforms` 与 `permissions` / `optionalPermissions` 合法性；
     - **跨平台一致性硬校验**：若 `platforms` 声明包含 `macos` / `linux`（或其任意具体架构），但必选 `permissions` 包含仅 Windows 支持的能力（如 `ble`、`hid`、`serial`、`hardware.gpu`、`hardware.fans`）→ **直接校验失败**，杜绝发布“假跨平台”插件；
     - **Sidecar 架构完整性硬校验**：若 `runtime.kind == "sidecar"`，`platforms` 覆盖的每一个具体 `<os>-<arch>` 目标都必须在 `runtime.executable` 中提供对应文件与有效 64 位十六进制 `sha256`，否则校验失败；
     - ESM 语法与体积上限、位图白名单（禁 `.svg`）与路径规范检查。
   - `mijia-plugin-cli test <dir> --fixture <mock.json>`：链接同一份 Rust `rquickjs` 运行时，离线注入 Mock 硬件/网络/遥测事件，回放 `onCardAction` / `onBlockAction`，校验所有卡片与积木 Schema 并在卸载后硬断言 **`Effect Scope` 零泄漏**（活动定时器 / 硬件订阅 / Socket / 硬件租约全部归零）。
3. **产物边界（写死）**：
   - 插件构建期自 Bundle 为标准 ESM（如 `esbuild src/index.ts --bundle --format=esm --platform=neutral --outfile=dist/index.mjs`）；
   - 包内 JS/ESM 文件 ≤ 16 个、总 JS ≤ 4 MiB、纯 JS ZIP ≤ 16 MiB、含多架构 Sidecar ZIP ≤ 64 MiB；
   - **宿主绝不执行 `npm install`、绝不解析 `node_modules`、绝不支持 CommonJS `require()`**。

---

## 3. QuickJS-NG (`rquickjs`) 线程隔离与传输分层工程规范

### 3.1 纯 ESM 加载、独立线程模型与最小 Polyfill

- **纯 ESM 加载（写死方案 ①）**：宿主仅执行标准 ES Module（`.mjs` / `.js`），绝不内嵌 TS 转译器。本地开发由模板 `esbuild --watch` 输出 `dist/index.mjs`，宿主通过 `notify` 监听入口文件（80ms 防抖）执行热重载（< 30ms）。
- **Cargo 编译约束**：`rquickjs` 必须**禁用 `bindgen` feature**（采用预生成绑定 + `cc` 编译 QuickJS-NG C 源码），确保 Windows/macOS/Linux 6 平台 CI 与本地开发机零 `libclang`/LLVM 依赖，并在 `licenses/` 登记 QuickJS-NG (MIT)。
- **严格隔离执行线程（防止同步阻塞饿死 Tauri 主 Tokio 线程池）**：
  - **硬性禁令**：**QuickJS-NG 运行时严禁直接 `tokio::spawn` 在 Tauri 共用的主多线程 Tokio 运行时上**（否则多个插件触及 500ms 同步 `InterruptHandler` 预算会直接拖死主窗口 IPC、摄像头实时解码与内置 MCP 服务）。
  - **强制线程模型**：每个启用中的 JS 插件（或容量受限的独立插件 Worker 线程池，每线程承载固定分片，优先单插件独立轻量 OS 线程，栈 2 MiB）运行于专属 **`std::thread::Builder::new().name(format!("plugin-js-{id}"))`** + **`tokio::runtime::Builder::new_current_thread().enable_time().build()`** 中；
  - 插件线程与 Tauri 主运行时之间**严格通过有界通道通信**：
    - 入站事件通道 `event_tx: tokio::sync::mpsc::Sender<HostEvent>`（容量 **256**，满载按通道丢弃最旧遥测/通知并记录 `droppedCount`）；
    - 出站宿主调用通道 `rpc_tx: tokio::sync::mpsc::Sender<HostRpcRequest>`（容量 **64**，配合每插件 32 个 in-flight 上限实现天然背压）。
- **预置最小 Web API Polyfill 集（写死）**：
  - QuickJS 原生：`Uint8Array`/`Int8Array`/`Uint16Array`/`Uint32Array`/`DataView`/`ArrayBuffer`、`Promise`、`Map`/`Set`、`JSON`；
  - 宿主预置：`console.{debug,info,warn,error}`（写入插件结构化日志环，单条 ≤ 4 KiB）、`TextEncoder`/`TextDecoder`（UTF-8）、`URL`/`URLSearchParams`、`AbortController`/`AbortSignal`、`atob`/`btoa`、`structuredClone`、`queueMicrotask`、`performance.now()`；
  - **Scope 绑定定时器**：全局 `setTimeout`/`clearTimeout`/`setInterval`/`clearInterval` 由宿主注入并全部强制登记在当前插件 `Effect Scope`（最小间隔下限 50ms），保证打包进来的第三方 JS 库开的定时器在卸载时 100% 自动销毁。

### 3.2 语义统一、传输分层（控制面 vs 数据面）

- **控制面（语义 100% 统一）**：`DeviceCapabilityDescriptor`、`PublishStatePayload`、`PluginCardDelta`、`BlockNode`、`ServiceProvide`/`ServiceUse`、错误码在 QuickJS 与 Sidecar 之间共享同一套 `protocol.rs` 类型。
- **数据面（按运行时分层，彻底消灭高频二进制 Base64 开销）**：
  1. **QuickJS-NG 侧**：`ctx.ble`、`ctx.hid`、`ctx.serial`、`ctx.net.tcp/udp/ws`、`ctx.crypto`、`ctx.files.readChunk` 全部通过 `rquickjs::TypedArray<u8>`（`Uint8Array`）在 Rust 与 JS 堆间单次连续拷贝传递，零 Base64/JSON 分配。
  2. **Native Sidecar 侧**：Named Pipe / stdio 采用 **8 字节定长头混合二进制帧协议**：
     ```text
     +------------+---------------+-----------+---------------------+
     | magic (1B) | frame_type(1B)| flags(2B) | payload_len (4B LE) |
     |   0x4D 'M' | 0x01/0x02/0x03| bitflags  |   0 .. 4,194,304    |
     +------------+---------------+-----------+---------------------+
     ```
     - `0x01`：UTF-8 JSON-RPC 2.0 控制帧（上限 **1 MiB**）；
     - `0x02`：Raw Binary Stream Frame `[channel_id: u32 LE][seq: u32 LE][raw_bytes]`（上限 **4 MiB**，覆盖 60Hz RGB、高频 HID/BLE 字节流）；
     - `0x03`（大帧零拷贝预留）：Shared Memory Ring Buffer Descriptor（Windows File Mapping `Local\MijiaPluginShm.<pluginId>.<ringId>`，供水冷副屏高帧率位图/视频帧推送）。

### 3.3 5 层异步死循环与洪泛熔断

| 防护层级 | 写死阈值 | 触发后的确定性行为 |
| --- | --- | --- |
| 1. 内存与同步超时 | `memory_limit = 32 MiB`，`max_stack_size = 1 MiB`，单次 JS Turn `InterruptHandler` 上限 **500ms**（在独立插件线程内中断，绝不影响主 Tokio 池） | 抛出 `RuntimeInterrupted` / `OutOfMemory`，违约计数 +1 |
| 2. 异步微任务风暴 | 单次事件循环 pump 最多执行 **1,000** 个 Promise jobs | 超限强制 yield 并计违约 +1（连续 5 次触发熔断） |
| 3. 双桶 RPC 限流 | 控制面 Token Bucket：`capacity = 60, refill = 30/s`；数据面二进制写：`capacity = 240, refill = 120/s` | 立即返回 `RATE_LIMITED`，不阻塞主运行时 |
| 4. In-Flight 并发上限 | 单插件最大并发宿主异步调用 **32**；入站事件队列 **256** | 超并发立即返回 `TOO_MANY_INFLIGHT` |
| 5. UI 节流与熔断降级 | 卡片增量按 `deviceId` 合并，前端推送上限 **10Hz（100ms 尾沿 flush）**；详情页增量仅页面可见时推送，上限 **15Hz（66ms 尾沿 flush）**；10 秒内触发 ≥ 20 次限流或连续崩溃/超时 ≥ 3 次 → 状态置 **`Faulted (CircuitOpen)`** | 立刻取消 `Effect Scope`（释放全部硬件/Socket/定时器），展示内联 `banner`（原因 +「查看日志 / 重启插件」按钮），不自动无限重启 |

### 3.4 重状态加密流协议边界（HomeKit HAP-IP vs Matter）

- **Rust 宿主提供 `ctx.net.encryptedStream` 句柄**：为 HomeKit (HAP-IP) 等长连接 AEAD 分帧协议提供 `ctx.crypto.srp6a`（RFC 5054 3072-bit）与 `tcpHandle.upgradeAead({ cipher: 'chacha20-poly1305', txKey, rxKey, framing: 'hap-1024' })`，由 Rust 单一异步任务独占维护 64-bit 单调 Nonce 计数器与加解密串行队列，向 JS 暴露明文 `send(Uint8Array)` / `onFrame(Uint8Array)`，彻底根除 JS 跨异步边界 nonce 错序断连。
- **L3 Sidecar 专属域**：完整 **Matter** 控制器（CASE/PASE 证书链、UDP MRP 重传、Thread 路由交互）与厂商闭源原生驱动一律归属 L3 Sidecar。

---

## 4. Windows 本机硬件控制（L1 / L2 / L3）的实战安全与防蓝屏加固

### 4.1 三级硬件安全域（修正 Session 0 归属 + 降低普通用户杀软误报）

| 安全域 | 运行形态、权限与分发策略 | 涵盖硬件与能力 | 平台范围 |
| --- | --- | --- | --- |
| **L1 用户态外设与显示域** | **主进程普通用户权限直接调用（零 UAC、零 Session 0 隔离问题）** | BLE GATT（非 `0x1812`）、非键鼠 HID、串口、**`hardware.display`（显示器刷新率 `ChangeDisplaySettingsExW` 与 DDC/CI 亮度/输入源 `EnumDisplayMonitors`/`GetPhysicalMonitorsFromHMONITOR`）**、OpenRGB 本地 TCP (`6742`) | Windows 主力（非 Win 平台见 5.3 节拦截矩阵） |
| **L2 宿主受控硬件域** | **安装版 (`package_kind() == "installer"`)**：纯 Rust 服务 **`MijiaDesktopHardwareControl`**（`mijia-hardware-broker.exe --service`）作为 **NSIS 安装包可选组件（默认不勾选）**，并在用户**首次启用需要 L2 权限的插件时按需引导一次性 UAC 注册服务**（不打扰只用米家控灯的 90% 普通用户，大幅降低无 EV 签名服务的 Defender/火绒/360 误报面）；<br>**便携版 (`"portable"`) 与开发态 (`cfg!(debug_assertions)` / `cargo tauri dev`)**：始终走按需 `ShellExecuteExW("runas")` 启动一次性会话型 `mijia-hardware-broker.exe <id> <pid>`（开发态绝不连接已安装的系统服务，避免重编译后 `mijia-desktop.exe` SHA-256 变化触发服务拒连；UI 内联 `banner` 提示便携授权仅本次运行有效）。<br>**只读遥测保持解耦**：现有 `.NET 4.7.2` `MijiaDesktopTelemetry`（`\\.\pipe\io.mijiadesktop.telemetry.v1`）**保持纯只读单向广播职责不变**，绝不混入写指令 | GPU 功耗墙/温度墙/风扇控制（NVML / NVAPI / ADLX / IGCL）、主板与笔记本 WMI 性能模式及风扇 PWM 控制、受控硬件传感器读回 | `windows-x64`、`windows-arm64`（纯 Rust `hardware-broker` 已由 [build.rs](../src-tauri/build.rs) 双架构编译） |
| **L3 独立原生 Sidecar 域** | 独立 OS 进程（默认普通用户权限；`elevation: "admin"` 需独立 UAC 与高危二次确认），受 Windows **Job Object (`KILL_ON_JOB_CLOSE`)** 托管 | 宿主未内置的新主板 SuperIO/EC 芯片、新显卡私有 DLL、内存/主板原生 SMBus RGB、厂商私有 SDK、Matter 原生控制器 | 按 `platforms` + `runtime.executable["<os>-<arch>"]` 精确匹配 |

#### Session 0 显卡驱动兼容性前置 Spike 与提权跳板兜底（Phase 3A 强制前置）

AMD ADLX 与部分 NVIDIA NVAPI 调用在 Session 0（`LocalSystem`）中可能因缺少交互桌面/图形上下文而初始化失败或无法控扇。因此：
- **Phase 3A 第 0 步强制执行实机 Spike**：在 Windows 11 实机上分别以 `LocalSystem`（Session 0）与交互会话管理员身份验证 NVML/NVAPI、AMD ADLX、Intel IGCL 的功耗墙读取/写入与风扇读写/恢复。
- **架构兜底方案（写死）**：对任何经 Spike 证实无法在 Session 0 稳定初始化或控扇的厂商驱动，`MijiaDesktopHardwareControl` 服务自动退化为 **免 UAC 提权跳板**：
  1. 通过 `WTSGetActiveConsoleSessionId` + `WTSQueryUserToken` 取得当前活跃交互会话令牌（或 `LocalSystem` 复制令牌并 `SetTokenInformation(TokenSessionId)` 切入目标交互会话）；
  2. 使用 `CreateProcessAsUserW` 校验并派生同源 `mijia-hardware-broker.exe --interactive-worker <pipeId> <parentPid>` 进入活跃交互桌面会话执行驱动调用；
  3. 保持 **零 UAC 弹窗**、**同一套 Named Pipe 鉴权** 与 **同一套 Watchdog 恢复机制**。

### 4.2 Watchdog 权限、毫秒级触发、全电源覆盖与优雅停机防锁死

对现有 [recovery.rs](../src-tauri/hardware-broker/src/recovery.rs) 实施 5 项硬加固：

1. **同级提权 + 脱离宿主 Job Object**：
   - Broker 启动 `--restore <broker_pid>` 时继承同级提权令牌，传入 **`CREATE_BREAKAWAY_FROM_JOB | CREATE_NO_WINDOW`**（任何托管 Broker 的外层 Job 必须声明 `JOB_OBJECT_LIMIT_BREAKAWAY_OK`），确保主程序或 Broker 崩溃绝不连带杀掉 Watchdog。
2. **进程句柄毫秒级触发**：
   - Watchdog 调用 `peer::verified_parent(broker_pid, "mijia-hardware-broker.exe")` 取得带 `SYNCHRONIZE` 权限的 `broker_process_handle`，在独立等待线程执行 `WaitForSingleObject(broker_process_handle, INFINITE)` 并与命令管并发 `tokio::select!`：Broker 崩毁或被任务管理器强杀时，**OS 内核毫秒级触发 Watchdog 立即执行 `HardwareRestorePlan`**。
   - 同时保留单插件 5 秒租约续期心跳：单个插件卡死/断连超 5 秒即由 Broker 主动触发该插件名下执行器的恢复。
3. **全电源周期覆盖（Win11 S0ix Modern Standby + 关机/重启）**：
   - Watchdog 与 Broker 均注册 **`PowerRegisterSuspendResumeNotification(DEVICE_NOTIFY_CALLBACK, ...)`**（复用 [power.rs](../src-tauri/src/plugin_v3/native_io/power.rs) 经验证实现）：收到 `PBT_APMSUSPEND`（含 Win11 S0ix）立即执行 `HardwareRestorePlan` 并拒绝后续写入；收到 `PBT_APMRESUMEAUTOMATIC` / `PBT_APMRESUMESUSPEND` 递增 `power_epoch`、释放旧租约并通知插件重探。
   - Windows Service 模式（`MijiaDesktopHardwareControl`）在 SCM 处理器声明接受 **`SERVICE_ACCEPT_PRESHUTDOWN | SERVICE_ACCEPT_POWEREVENT | SERVICE_ACCEPT_STOP`**；收到 `SERVICE_CONTROL_PRESHUTDOWN` 时上报 `SERVICE_STOP_PENDING`，**同步完成全部恢复后再上报 `SERVICE_STOPPED`**。
4. **优雅停机握手（彻底防止 Watchdog 锁死 `mijia-hardware-broker.exe` 导致 NSIS 更新失败）**：
   - 正常退出（`Runtime::quit()`）、禁用插件、`SERVICE_CONTROL_STOP` 以及 `NSIS_HOOK_PREINSTALL` 停服流程中：
     1. Broker 先将全部活跃 `HardwareRestorePlan` 执行完毕并确认恢复；
     2. 向 Watchdog 发送明确指令 **`WatchdogCommand::DisarmAndExit`**；
     3. 等待 Watchdog 进程句柄正常退出（超时 **2,000ms**）；若超时则记录错误并调用 `TerminateProcess` 强制回收，保证 `mijia-hardware-broker.exe` 文件句柄 100% 释放，NSIS 自动覆盖更新永不因文件占用失败。
5. **6 重强制回退触发条件**：① 插件卸载/禁用/熔断；② 插件租约心跳超 5 秒未续期；③ Broker 进程句柄发信号（毫秒级）；④ 对应温度传感器连续 3 次不可读；⑤ 触及紧急高温保护阈值（GPU 核心 ≥ 95°C / 热点 ≥ 105°C / CPU ≥ 100°C）；⑥ PCI/显示适配器拓扑变更（`CM_Register_Notification`）或进入 S0ix/S3 睡眠/预关机。

### 4.3 Named Pipe 5 层防本地提权（LPE）鉴权

1. **严格 SDDL + 禁远程**：
   - 便携版 / 开发态管道 `\\.\pipe\mijia-hardware-<uuid>`：`D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)`，`reject_remote_clients(true)`，`first_pipe_instance(true)`，`max_instances(1)`；
   - 安装版服务管道 `\\.\pipe\io.mijiadesktop.hardware.v3`：`D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)`，`reject_remote_clients(true)`。
2. **服务端强制校验连接方身份（升级 [peer.rs](../src-tauri/hardware-broker/src/peer.rs)）**：
   - `GetNamedPipeClientProcessId` 取得 `client_pid`；
   - **区分会话校验**：便携版继续校验 `same_interactive_session(client_pid)`；**服务版（Session 0）改为校验 `ProcessIdToSessionId(client_pid) != 0` 且等于活跃交互会话**（规避原有 `same_interactive_session` 在 Session 0 必败的陷阱）；
   - `QueryFullProcessImageNameW` + `peer::open_locked()`（逐级检查零 `FILE_ATTRIBUTE_REPARSE_POINT` 防联接点劫持）+ `GetFileInformationByHandle` 比对卷号与 FileIndex 精确匹配安装目录下的 `mijia-desktop.exe`；
   - **SHA-256 摘要钉扎**：安装版通过仅 `SYSTEM`/`Administrators` 可写的 `hardware-broker.manifest.json` 钉扎 `mijia-desktop.exe` 的 SHA-256，服务握手时校验锁定句柄的完整哈希，彻底封堵任意本机恶意进程借道 Broker 或 PawnIO 提权。
3. **客户端反向校验服务端**：沿用 [pipe.rs](../src-tauri/src/plugin_v3/native_io/telemetry/pipe.rs) 的 `GetNamedPipeServerProcessId` + `trusted_owner`（仅 `WinLocalSystemSid` / `WinBuiltinAdministratorsSid`）+ SCM PID 复核，防假管道钓鱼。
4. **物理身份 + 动态驱动边界**：Broker 只接受不可变物理标识（`PCI Domain:Bus:Device.Function + UUID`），拒绝逻辑索引；写入前按实时驱动边界 `[min, max, step]` 硬校验；保持 `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)` 防 DLL 劫持。

### 4.4 外部硬件监控软件并发总线防蓝屏

L2 Broker 所有底层寄存器/总线读写强制接入 PC 硬件生态通用全局命名互斥锁（与 HWiNFO64 / FanControl / LibreHardwareMonitor / OpenRGB / MSI Afterburner 互通）：

| 硬件总线 | 全局命名互斥锁（`CreateMutexW`） | 固定加锁序 | 单次超时 |
| --- | --- | --- | --- |
| PCI 配置空间 | `Global\Access_PCI` | 1 | 250ms |
| SuperIO ISA 端口 | `Global\Access_ISA` | 2 | 250ms |
| 笔记本/主板 EC | `Global\Access_EC` | 3 | 250ms |
| SMBus / I2C | `Global\Access_SMBUS.HTP.Method` | 4 | 250ms |

- **确定性退避规则**：多锁严格按 `PCI → ISA → EC → SMBUS` 顺序获取防死锁；遇到 `WAIT_ABANDONED` 安全接管并告警；**超时严禁绕锁直写**，立即返回 `BUS_CONTENTION`；单通道连续 5 次冲突退避 2,000ms 并推送内联 `banner`；叠加宿主内部 `HardwareLease` 互斥锁防止多个米家插件互抢同一执行器。

### 4.5 L3 Native Sidecar 真实信任边界、Defender 误报与 Shadow Copy 热重载

- **诚实透明的真实信任边界（同步写入权限审批 UI 与文档）**：
  - **L3 Native Sidecar 是以当前操作系统用户权限运行的独立原生可执行程序**，它可以自行发起 OS 原生 Socket 连接（不受 QuickJS 沙箱的 `ctx.net` 回环/端口黑名单约束），并且在 Windows 上与 `mijia-desktop.exe` 同属当前登录用户安全上下文（同一用户进程理论上可访问同用户凭据区）。
  - 因此，**启用 L3 原生插件在安全上等同于以当前用户身份运行一个本地 `.exe` 程序**。它的真正防线不是网络沙箱，而是：**① 高危显式二次确认（需输入完整插件 ID）；② 精确到架构和伴随 `.dll` 的 SHA-256 哈希钉扎；③ 商店收录强制要求开源可复现构建（推荐代码签名）；④ Windows Job Object (`KILL_ON_JOB_CLOSE`) 进程树生命周期托管**。
  - **不自动享有 L2 看门狗**：L3 插件默认无防烧卡 Watchdog 兜底；支持可选 `hardwareRecoveryHook: true`（停用/退出前发 `lifecycle.beforeStop` 限时 2,000ms 优雅恢复），未声明时在审批 UI 明确标示无看门狗保护。
- **Defender / 杀软拦截提示**：若 `CreateProcessW` 返回 `ERROR_VIRUS_INFECTED (225)` 或 `ERROR_ACCESS_DENIED (5)`，宿主明确返回 `sidecarBlockedBySecuritySoftware`，在内联 `banner` 中展示被拦截路径与 SHA-256 哈希，绝不尝试绕过安全软件。
- **Shadow Copy 消除 Windows 开发热重载文件锁**：本地 Link 模式下，`runtime_sidecar.rs` 先将源目录可执行文件与声明依赖 DLL 拷贝至 `plugins-v3/.shadow/<pluginId>/<runUuid>/` 再启动并绑定 Job Object；源目录覆写编译零文件锁冲突，热重载时先杀旧 Job Object（限时 2,000ms）再回收副本目录，并在宿主启动时清扫孤儿 `.shadow` 目录。

### 4.6 主机 RGB 控制三路策略

1. **路径 A（L1 QuickJS + `net.loopback: [6742]`）**：OpenRGB 插件直连本机 OpenRGB SDK Server，零内核驱动风险覆盖主板/内存/显卡/外设千款 RGB；
2. **路径 B（L1 QuickJS + `ctx.hid`）**：USB/2.4G HID 控制盒、水冷屏与外设灯效直连；
3. **路径 C（L3 Native Sidecar）**：厂商私有 SDK 或自研 SMBus 驱动，严格遵守 4.4 / 4.5 边界。

---

## 5. 安全隔离、小米账号风控与跨平台安装拦截闭环

### 5.1 `ctx.net` 三档独立权限 + 宿主端口硬拒绝（QuickJS 沙箱防绕过）

| 权限字段 | 允许范围 | 连接建立前由 Rust 强执行校验 | 风险等级 |
| --- | --- | --- | --- |
| `net.public` | `{ domains: string[] }`，公网 HTTPS / WSS | DNS 解析后复检**全部返回 IP**，强制拒绝 `127.0.0.0/8`、`::1`、`0.0.0.0`、RFC1918 私网、`169.254.0.0/16`、`fc00::/7`、`fe80::/10`（**彻底防 DNS Rebinding / SSRF**）；重定向每跳重复校验；永不带米家 Cookie | 普通（泛域名 `*` 归高风险） |
| `net.lan` | `boolean` 或 `{ cidrs?: string[] }`，局域网 HTTP/WS/TCP/UDP/mDNS/MQTT | 仅允许 RFC1918 私网、IPv6 ULA/链路本地及局域网组播（如 mDNS `224.0.0.251`/`ff02::fb`）；**严格排除一切回环地址（`127.0.0.0/8`、`::1`、`localhost`）与 `0.0.0.0`** | 设备级 |
| `net.loopback` | `{ ports: number[] }`（必须逐个显式声明端口，如 `[6742]`） | 仅允许 `127.0.0.1` / `::1` 且目标端口精确命中声明列表 | **高风险（显式审批）** |

- **宿主内部端口硬编码黑名单（针对 QuickJS 沙箱）**：连接前动态读取 `app_settings.mcp.local_port`（默认 `8765`）以及 `ui-inspect` (`9223`)、本地 OAuth 临时回调端口、Vite dev (`1420`)，回环命中一律硬拒绝 `FORBIDDEN_HOST_PORT`。
- **与 L3 Sidecar 的安全边界分工**：上述 `ctx.net` 封禁严格保护 QuickJS 沙箱插件；同时内置 MCP Server 已在 [transport.rs](../src-tauri/src/mcp/transport.rs) 强制执行 256-bit Bearer Token 常量时间校验（Token 存于 [local_secret.rs](../src-tauri/src/local_secret.rs) 系统凭据区，绝不向任何插件 API 暴露），确保未授权本地进程与 QuickJS 插件均无法越权调用 MCP；对于高风险 L3 Native Sidecar，严格依据 4.5 节的进程级信任边界进行高危审批与哈希审计。

### 5.2 `ctx.mijia` 防账号风控与自动化死循环

1. **隔离家庭上下文与账号作用域**：通过 [state.rs](../src-tauri/src/state.rs) `AppState::fork_home(home_id)` 持有独立家庭上下文（不污染主窗口 `generation`），强绑定 `account_scope()`，登出/切换账号立即吊销全部句柄；所有写入 future 按 `AGENTS.md` **boxed** 进入 `AppState::with_control_intent`（Windows worker stack 安全）。安装并启用声明了 `permissions.mijia` 的插件后默认允许访问当前登录账号下的全部家庭与设备/场景（无需额外的手动填家庭 ID 弹窗）。
2. **共享 `cloud_backoff::Gate` 与配额双限**：复用 [cloud.rs](../src-tauri/src/cloud.rs) `Cloud.backoff`（[cloud_backoff.rs](../src-tauri/src/cloud_backoff.rs)），插件调用一律传 **`manual = false`** —— 遇到 `429 rateLimited` 或 `-127 clientWithdrawn` 立刻快速失败并透传 `retryAfterSeconds`，绝不重试、绝不绕过冷却；叠加单插件限额（**20 次读/分钟、10 次写/分钟**）与全局插件合计算额（**30 次云端写/分钟**）。
3. **防乒乓死循环（`CausalContext` + `MAX_HOPS = 3`）**：所有 `ctx.mijia` 写/场景触发及跨插件 `ctx.services`/`ctx.events` 携带不可伪造的 `CausalContext { trace_id, origin_plugin_id, hop, visited }`；当 `hop >= 3` 或目标节点已在 `visited` 中，宿主立刻终止并返回 `CAUSAL_LOOP_DETECTED`。

### 5.3 跨平台能力矩阵与 4 层安装期硬拦截闭环

#### 静态平台能力矩阵（对齐 [release-platforms.mjs](../scripts/release-platforms.mjs) 全部 6 发行目标）

| 能力键（权限 / `ctx.capabilities.has(...)`） | 权限层级 | `windows-x64` | `windows-arm64` | `macos-x64` / `arm64` | `linux-x64` / `arm64` |
| --- | --- | :---: | :---: | :---: | :---: |
| `runtime.js` (QuickJS-NG) | 内置 | ✅ | ✅ | ✅ | ✅ |
| `runtime.sidecar` | L3 | ✅ (JobObject) | ✅ (JobObject) | ✅ (pgid) | ✅ (prctl/pgid) |
| `net.*` (`public`/`lan`/`loopback`/mDNS/MQTT) + `crypto` | 声明权限 | ✅ | ✅ | ✅ | ✅ |
| `mijia` (受控联动) / `notify` / `storage` / `files` | 声明权限 | ✅ | ✅ | ✅ | ✅ |
| `ble` (GATT) | L1 | ✅ (WinRT) | ✅ (WinRT) | ❌（延后至 Phase 4 后独立迭代） | ❌（同左） |
| `hid` | L1 | ✅ (`hidapi`) | ✅ (`hidapi`) | ❌（当前 `Cargo.toml` 仅 Win 引入） | ❌（同左） |
| `serial` | L1 | ✅ | ✅ | ❌ | ❌ |
| `hardware.display` (刷新率 / DDC/CI 亮度) | **L1（主进程用户态）** | ✅ | ✅ | ❌ | ❌ |
| `telemetry` (主机传感器基础/服务遥测) | 系统权限 | ✅（含 LHM 服务） | ✅（用户态基础） | ✅（基础） | ✅（基础） |
| `telemetry.service` (仅声明需深度 LHM/PawnIO 传感器时) | 系统权限 | ✅（安装版） | ❌ | ❌ | ❌ |
| `hardware.gpu` / `hardware.fans` / `hardware.wmi` | **L2（Broker 服务/UAC）** | ✅ | ✅（按厂商驱动） | ❌ | ❌ |
| `desktopWidgets` (桌面固定卡片) | 宿主特性 | ✅ | ✅ | ❌ | ❌ |

`ctx.platform` 统一暴露 `{ os: 'windows'|'macos'|'linux', arch: 'x64'|'arm64', target: '<os>-<arch>', packageKind: 'installer'|'portable'|'app'|'deb'|'rpm'|'unknown', hostVersion: string }`。

#### 必填 `platforms` 与 `permissions` / `optionalPermissions` 拆分规则

- **`plugin.json`（同时覆盖 `js` 与 `sidecar`）必须显式声明**：
  - `platforms`（**必填非空数组**）：枚举值支持 OS 级（`"windows"`, `"macos"`, `"linux"`）与精确架构级（`"windows-x64"`, `"windows-arm64"`, `"macos-x64"`, `"macos-arm64"`, `"linux-x64"`, `"linux-arm64"`）；
  - `permissions`（**必选强依赖**）：声明在此字段中的每一项能力都由宿主在**安装期对照上述静态能力表强制校验**，任一能力不被当前平台支持即**直接禁止安装**；
  - `optionalPermissions`（**可选增强能力**）：允许跨平台安装，运行期通过 `ctx.capabilities.has(...)` 检测并平滑降级（例如全平台 Home Assistant 插件在 `optionalPermissions` 中声明 `telemetry`，在 macOS/Linux 照常安装运行）。
- **`registry-v3.json` 同步包含** `platforms` 与 `requiredCapabilities`（从 `permissions` 推导的扁平能力键数组），使商店在下载 ZIP 前即可准确过滤与提示。

#### 全链路 4 道跨平台拦截闸口（写死）

1. **闸口 1 — 插件商店浏览与详情**：
   - 商店列表严格按当前平台 `target` + `requiredCapabilities` 过滤，仅展示适配当前操作系统的插件（已安装但新版本移除当前平台支持的条目保留不可更新提示）；
   - 通过粘贴 GitHub 仓库/Release 链接或直链 `.zip` 预览不兼容插件时，**禁用安装按钮**并在按钮旁内联展示精确原因（例如：「仅支持 Windows (x64 / ARM64)」或「当前系统暂不支持该插件必需的能力：蓝牙 BLE」）。
2. **闸口 2 — 安装 / 本地 ZIP 导入 / 本地 Link 挂载 / 版本更新**：
   - 在任何文件落盘 `plugins-v3/` 或加载运行时之前，统一执行共享函数 `check_platform_compatibility(manifest, current_host)`：
     - 校验 `platforms` 是否命中当前 `(os, arch)`；
     - 校验 `permissions` 推导出的全部必选能力是否全部在当前平台能力表中为 `true`；
     - 若为 `sidecar`，校验 `runtime.executable[current_target]` 是否存在且哈希有效。
   - 不通过即立刻中止并返回结构化错误 **`pluginUnsupportedPlatform { currentPlatform, supportedPlatforms, missingCapabilities }`**，绝不写入 `plugins-v3/`；
   - **版本更新保护**：若新版本移除了当前平台支持或新增了当前平台不支持的必选权限，阻止更新、展示原因并完整保留现有旧版运行。
3. **闸口 3 — 数据目录跨机迁移兜底**：
   - 若用户将 Windows 下的 `plugins-v3/` 数据目录复制到 macOS/Linux，宿主启动扫描时再次执行 `check_platform_compatibility`；不兼容插件**严禁拉起任何运行时**，状态标记为 **`IncompatiblePlatform`**（在已安装列表置灰展示不兼容原因，仅提供「卸载」操作）。
4. **闸口 4 — 离线 CLI 强校验（`mijia-plugin-cli check`）**：
   - 在插件作者构建/打包阶段即拦截「`platforms` 含 macOS/Linux 但必选 `permissions` 含 Windows 专属能力」以及「`sidecar` 缺少 `platforms` 所覆盖任意架构二进制或 `sha256`」的错误清单，从源头杜绝假跨平台包进入生态。

---

## 6. 前端高频同步、资源隔离、积木补齐与商店隔离

### 6.1 卡片 ID 规范、增量 `revision` 同步与 30 秒休眠自愈

1. **卡片 ID 规范**：在 [widget_layout.rs](../src-tauri/src/widget_layout.rs) 中新增 `PLUGIN_CARD_PREFIX = "@plugin:"`，格式为 **`@plugin:<pluginId>:<deviceId>`**（总长 ≤ 160，字符集 `[a-z0-9._:-]`）；过渡期 `is_plugin_card_id(did)` 同时识别 `@peripheral:` 与 `@plugin:`，无缝兼容房间归类、视图独立尺寸、拖拽排序与 `desktop-widgets-v1.json`。
2. **按 `deviceId` 增量 Delta + 30 秒休眠自愈**：
   - 宿主以 `PluginCardDelta { revision: u64, plugin_id, ops: Vec<CardOp> }`（`Upsert` / `Patch` / `Remove`）推送变化，并保留最近 **256 条**环形历史；
   - 主窗口从 [desktop_idle.rs](../src-tauri/src/desktop_idle.rs) / [resource_policy.rs](../src-tauri/src/resource_policy.rs) 30 秒后台休眠唤醒或发现 `revision` 断号时，单次调用 `plugin_v3_cards_sync(last_revision)` 自动补齐缺口或重置全量活跃快照。
3. **桌面固定卡片精准订阅与 `widget-boundary` 合规**：
   - [desktop_widgets/mod.rs](../src-tauri/src/desktop_widgets/mod.rs) 仅向各显示器 `widget-*` 窗口推送已固定且 `resources.card_visible(&pin.id) == true` 的 `@plugin:*` 设备更新；
   - 严格遵守 [widget-boundary.mjs](../scripts/widget-boundary.mjs)：`src/widget.ts` 仅允许导入轻量 `src/plugin-card-snapshot.ts`、`peripheral-card.ts`、`card-controls.ts`，**严禁**静态或动态触及 `echarts`、`plugin-blocks.ts` 或详情页重组件；
   - 在 `desktop_widgets::guard()` 白名单中新增 `desktop_widget_plugin_action` 与 `desktop_widget_plugin_card_control` 两个受控命令，沿用本地乐观态与静默回滚规范。

### 6.2 插件静态资源安全加载（`plugin-asset` 自定义协议）

- 在 [lib.rs](../src-tauri/src/lib.rs) 注册 `.register_uri_scheme_protocol("plugin-asset", ...)`；
- 跨平台 URL Helper：Windows WebView2 使用 `http://plugin-asset.localhost/<pluginId>/<relPath>?v=<rev>`，macOS/Linux 使用 `plugin-asset://localhost/<pluginId>/<relPath>?v=<rev>`；
- 同步更新 [tauri.conf.json](../src-tauri/tauri.conf.json) `app.security.csp` 的 `img-src` 追加 `plugin-asset: http://plugin-asset.localhost https://plugin-asset.localhost`；
- 后端强校验：仅限 `assets/` 子目录、拒绝 `..`/反斜杠/盘符/符号链接（`open_locked`）、严格位图扩展名与魔数白名单（仅 `.png`/`.webp`/`.jpg`，**禁 `.svg`**，单图 ≤ 2 MiB）；正式版用 `?v=<sha256前12位>` 强缓存，热重载用 `?v=<reloadEpoch>` 立即破缓存。

### 6.3 积木组件体系（现有 `ui-kit` + 5 个补齐积木）

- **100% 复用现有 [src/ui-kit](../src/ui-kit)**（`src/ui/plugin-blocks.ts` 按 `blockId` 原地 diff + 拖拽交互防覆盖锁）：`header`、`power-card`、`switches`、`mode-card`、`segmented`、`slider`/`stepper`/`brightness`/`color-temp`/`curtain`、`curve`、`color`/`palette`、`readings`（区分 `0` 与 `—`）、`dropdown`、`input`、`action-footer`。
- **补齐 5 个通用新积木（全部归属主窗口懒加载 chunk，严禁进入 `widget.ts`，严禁添加悬停解释 tooltip）**：
  1. `chart`（ECharts 折线/柱状趋势图，复用主题 Token）；
  2. `wizard`（多步配对/扫码/OAuth 向导弹窗，本地 Canvas 绘二维码）；
  3. `checklist`（带搜索与分组的多设备筛选导入清单）；
  4. `file-picker`（宿主调用 `tauri-plugin-dialog` 选文件，**不暴露原始磁盘路径**，仅签发作用域只读 `FileHandle` + `ctx.files.readChunk` 按块读取，图片 ≤ 16 MiB / 固件 ≤ 32 MiB）；
  5. `banner` / `progress`（内联状态横幅 `info|warning|error` 与进度条，带明确单动作按钮，承接租约冲突、看门狗回滚、总线争用、插件熔断与配对进度展示）。

### 6.4 商店版本隔离与生产边界合规

- 独立存储 `plugins-v3/`（`data/`、`.shadow/`、独立系统凭据前缀 `io.mijiadesktop.client.plugin-v3.<pluginId>`）与独立商店索引 **`registry-v3.json`**（保持现有 `registry-v1.json` 兼容 v0.1.x 客户端）；
- Phase 2.5 退役 v2 后，导入旧 `manifest.json (pluginApi: 1 | 2)` 返回明确结构化错误 `pluginLegacyApi`；
- 生产边界合规：本地目录挂载与热重载使用中性用户文案（**「加载本地插件目录」**、**「热重载」**、**「插件日志」**），绝不触发 [check-production-boundary.mjs](../scripts/check-production-boundary.mjs) 禁止标记。

---

## 7. 代码仓库改造清单（精确对应现有源码路径）

### 7.1 新增模块

| 模块路径 | 核心职责 |
| --- | --- |
| `src-tauri/src/plugin_v3/` | `mod.rs`、`manifest.rs`（含 `platforms` + `check_platform_compatibility`）、`protocol.rs`（统一控制面 + 混合二进制帧 + Service Seam + `DeviceCapabilityDescriptor` + `PublishStatePayload`）、`scope.rs`（`Effect Scope` + `CausalContext`）、`runtime_js.rs`（独立 `std::thread` + `current_thread` Tokio + `rquickjs` 5 层熔断）、`runtime_sidecar.rs`（Job Object + Shadow Copy + 混合二进制帧）、`assets.rs`（`plugin-asset` 协议）、`store.rs`（`plugins-v3/` + `registry-v3.json`）、`services/{ble,hid,serial,display,net,crypto,telemetry,hardware,storage,files,mijia,notify,service_seam}.rs` |
| `src-tauri/plugin-cli/` | 离线校验与 Mock 测试工具（`mijia-plugin-cli check / test`，含跨平台一致性与 Sidecar 架构完备性硬检查） |
| `packages/plugin-sdk/` | `@mijia-desktop/plugin-sdk`（纯 `.d.ts` + 积木 Builder + `plugin.schema.json`） |
| `src/plugin-v3.ts` & `src/plugin-card-snapshot.ts` | 轻量卡片增量同步与 30s 休眠自愈（供 `main.ts` 与 `widget-host.ts` 共用，零重依赖） |
| `src/ui/plugin-blocks.ts` | 主窗口详情积木引擎（局部 `blockId` diff + 拖拽交互锁） |
| `src/ui-kit/composites/{chart-card,wizard-modal,checklist-card,file-picker-card,status-banner}.ts` | 5 个补齐通用积木（严格位于主窗口 chunk） |

### 7.2 改造现有模块

| 现有文件 | 精确改造点 |
| --- | --- |
| [src-tauri/Cargo.toml](../src-tauri/Cargo.toml) | 引入 `rquickjs`（禁 `bindgen`）、`notify`；Phase 2.5 移除 `wasmi` 与 `mijia-plugin-contract` |
| [src-tauri/tauri.conf.json](../src-tauri/tauri.conf.json) | `img-src` 追加 `plugin-asset: http://plugin-asset.localhost https://plugin-asset.localhost` |
| [src-tauri/src/lib.rs](../src-tauri/src/lib.rs) | 注册 `plugin-asset` 自定义协议、初始化 `PluginV3Host`、注册 v3 Tauri commands |
| [src-tauri/src/app_runtime.rs](../src-tauri/src/app_runtime.rs) | `Runtime::quit()` 在 `app.exit(0)` 前 `await plugin_v3.shutdown()`（取消全部 Scope、终止 Sidecar Job Object、执行 Watchdog `DisarmAndExit` 握手） |
| [src-tauri/src/widget_layout.rs](../src-tauri/src/widget_layout.rs) & [desktop_widgets/mod.rs](../src-tauri/src/desktop_widgets/mod.rs) | 新增 `PLUGIN_CARD_PREFIX = "@plugin:"`、精准订阅已固定设备 Delta、`guard()` 白名单放行插件卡片操作命令 |
| [src-tauri/hardware-broker/src/](../src-tauri/hardware-broker/src) | 支持 `--service`（可选/按需注册 `MijiaDesktopHardwareControl` + `SERVICE_CONTROL_PRESHUTDOWN` + Session 0 交互跳板兜底）、`peer.rs` Session 0 鉴权与 SHA-256 钉扎、4 把 PC 全局总线互斥锁、`recovery.rs` 毫秒级句柄监听 + S0ix + `DisarmAndExit` 优雅退出、v3 能力级 Grant |
| [src-tauri/windows/](../src-tauri/windows) | NSIS 增加**默认不勾选**的「硬件控制后台服务（可选）」组件，并在 `NSIS_HOOK_PREINSTALL` / `NSIS_HOOK_PREUNINSTALL` 中按需停服（含 Watchdog 退出等待）防更新文件锁 |
| [src-tauri/src/app_settings.rs](../src-tauri/src/app_settings.rs)、[mcp/](../src-tauri/src/mcp)、[mcp_core/](../src-tauri/src/mcp_core)、[AGENTS.md](../AGENTS.md) | Phase 4 新增 `mcp.expose_plugins`（默认 `false`）及 3 个固定插件 MCP 工具（共 10 工具），同步更新 `AGENTS.md`、`scripts/generate-mcp-guide.mjs` 与 `docs/MCP*.md` |

---

## 8. 去风险分阶段实施路线图与验收标准

> [!TIP]
> 所有阶段均在特性分支推进，自动化测试强制使用离线 Mock Transport（**严禁向真实硬件发送写指令**），每阶段合并前必须在 `main` worktree 通过 `npm test`、`npm run build`、`node scripts/check-production-boundary.mjs --dist`、`node --test scripts/widget-boundary.test.mjs`、`npm run source:check` 与 `cargo test`。

### Phase 0：契约冻结、公共驱动抽离与并行挂载（保留旧 v2）
- 冻结第 9.2 节全部 7 份契约真源（含必填 `platforms`、`permissions`/`optionalPermissions`、`DeviceCapabilityDescriptor`、`PublishStatePayload`、Service Seam 与 Broker/Watchdog 协议）；
- 抽离现有 `gatt.rs` / `windows.rs` / `serial.rs` / `system.rs (display)` / `telemetry/*` 的纯传输原语供 v2 与 v3 共享；
- 在 `lib.rs` 并行挂载 `plugin_v3` 骨架与 `plugin-asset` 协议，更新 `tauri.conf.json` CSP；
- **验收标准**：旧 v2 全量功能与现有 1,483+ TS 测试、Rust 单测、CI 边界检查全部保持绿灯。

### Phase 1：独立线程 QuickJS 运行时 + `Effect Scope` + 原子状态同步 + 离线 CLI（标杆：**飞智 BS2 Pro v3 卡片版**）
- 落地独立 `std::thread` + `current_thread` Tokio 的 `rquickjs`（禁 `bindgen`）运行时、Polyfill、5 层熔断、本地目录热重载与日志流；
- 接通 `check_platform_compatibility` 全链路预检（安装/ZIP/Link/迁移）、`ctx.ble`（`Uint8Array` 零拷贝 + `onNotify`）、`ctx.telemetry`、`ctx.storage`、`ctx.scheduler`、`ctx.devices.publishState`（卡片绑定派生 + `PluginCardDelta` + `revision` 30s 休眠自愈 + 桌面卡片精准订阅）；
- 交付 `packages/plugin-sdk` 与 `mijia-plugin-cli check / test`；
- **验收标准**：`mijia-plugin-cli check` 能拦截假跨平台清单；`mijia-plugin-cli test` 离线验证飞智 v3 零泄漏；实机验证首页与桌面卡片实时 `已连接 | 2400 rpm`、切挡实时收敛、死循环插件不阻塞主窗口 IPC 与摄像头。

### Phase 2：积木式详情页引擎与 5 个新通用积木（标杆：**飞智 BS2 Pro v3 完整版**）
- 落地 `src/ui/plugin-blocks.ts`（局部 `blockId` diff + 拖拽交互锁）及 5 个新通用积木（`chart`/`wizard`/`checklist`/`file-picker`/`banner`+`progress`）；
- 打通插件大卡片 `CardPresentation`（首页与桌面卡片一致）；
- **验收标准**：飞智 BS2 Pro v3 全部功能通过积木树完整还原；`widget-boundary.test.mjs` 验证 `widget.ts` 零重依赖泄漏；离线 Mock 与实机全量回归通过。

### Phase 2.5：旧版 v2 彻底退役与仓库瘦身
- 仅在 Phase 2 实机全量验收后独立提交清理：移除旧 `src-tauri/src/plugins/`、`plugins/contract`、`plugins/sdk`、`wasmi`、旧 `src/plugins.ts`；将 CI 切换为 `mijia-plugin-cli check/test` + v3 离线测试；启用 `pluginLegacyApi` 错误提示。

### Phase 3A：L2 Hardware Broker、Session 0 驱动 Spike 与极限防烧卡压测（标杆：**PC GPU/风扇控制插件**）
- **前置 Spike**：实机验证 NVML/NVAPI、AMD ADLX、Intel IGCL 在 Session 0（`LocalSystem`）下的行为；必要时启用服务侧 `WTSQueryUserToken` 交互跳板兜底；
- 落地可选/按需注册的 `MijiaDesktopHardwareControl` 服务（便携版与 `cargo tauri dev` 走会话 Broker）、Named Pipe 5 层防 LPE 鉴权、4 把 PC 全局总线互斥锁、以及升级版 Watchdog（`CREATE_BREAKAWAY_FROM_JOB` + `WaitForSingleObject` 毫秒级触发 + S0ix + `SERVICE_CONTROL_PRESHUTDOWN` + `DisarmAndExit` 优雅退出）；
- 接通 L1 `hardware.display`（主进程用户态刷新率与 DDC/CI）；
- **验收标准**：模拟强杀插件/强杀 Broker/断传感器/S0ix 睡眠/拓扑变更，Watchdog 100% 毫秒级恢复风扇自动；验证 NSIS 升级停服不锁死 `mijia-hardware-broker.exe`；验证第三方持 `Global\Access_SMBUS.HTP.Method` 时 250ms 安全退避 `BUS_CONTENTION`；验证恶意进程连 Named Pipe 被 100% 拒绝。

### Phase 3B：L3 Native Sidecar 运行时与混合二进制数据面（标杆：**原生硬件/副屏示范插件**）
- 落地 `runtime_sidecar.rs`：Job Object 托管、SHA-256 锁定、混合二进制帧（`0x01`/`0x02`/`0x03` SHM 预留）、开发 Link 模式 Shadow Copy 热重载、Defender 拦截精确提示与高危审批 UI；
- **验收标准**：Rust Sidecar 示范插件验证 60Hz 二进制帧推送无卡顿、开发期覆写 `.exe` 零文件锁、禁用/热重载后零孤儿进程与 `.shadow` 残留。

### Phase 4：Service Seam、全量网络/加密流、`ctx.mijia`、10 工具 MCP 闭环与商店分发（标杆：**Home Assistant / OpenRGB / HomeKit 示范插件**）
- 开放 `ctx.services`（含 `<pluginId>.` 前缀校验与 `standard.*` 全局唯一/用户切换策略）；
- 接通三档 `ctx.net`（DNS 后置 IP 复检、宿主端口硬黑名单、`encryptedStream` AEAD 加密流、mDNS、MQTT）+ `ctx.crypto` + `ctx.hid` + `ctx.serial` + `ctx.notify`；
- 接通 `ctx.mijia`（`fork_home` + `cloud_backoff::Gate(manual=false)` + 独立配额 + `CausalContext` 3 跳防循环）；
- 修订 `AGENTS.md` 并上线 `mcp.expose_plugins` 总开关与 3 个固定插件 MCP 工具（共 10 工具，同步 `npm run mcp:docs:check`）；
- 上线 `registry-v3.json` 商店与 4 道跨平台拦截体验；
- **验收标准**：零修改主程序接入 Home Assistant（50+ 模拟设备）与 OpenRGB（`loopback: [6742]`）；红队单测验证 QuickJS 调本地 MCP 端口硬拒绝、DNS Rebinding 拒绝、`clientWithdrawn` 冷却期立刻拒发、3 跳死循环拦截、MCP 写 L2/L3 默认硬拦截、以及 macOS/Linux 商店与本地导入对 Windows-only 插件 100% 精准拦截。

---

## 9. 关键架构决策记录（ADR）与 Phase 0 冻结清单

### 9.1 关键架构决策记录（ADR）

| ADR 编号 | 决策主题 | 最终拍板方案 | 放弃的备选与理由 |
| --- | --- | --- | --- |
| **ADR-01** | JS 运行时与线程模型 | Rust 后端内嵌 **QuickJS-NG (`rquickjs`，禁 `bindgen`)**，隔离运行于专属 **`std::thread` + `current_thread` Tokio**，经有界通道与主运行时通信 | 放弃 WebView/Worker（30s 后台休眠会杀断温控与桌面卡片）；严禁直接 `tokio::spawn` 在 Tauri 主池（防 500ms 同步超时饿死主 IPC/摄像头/MCP） |
| **ADR-02** | TypeScript 加载策略 | 宿主仅跑纯 ESM；本地开发由 `esbuild --watch` 输出 `dist/index.mjs` 触发热重载 | 放弃宿主内嵌 TS 转译器（零编译与包体膨胀，开发态与发布态产物 100% 一致） |
| **ADR-03** | 硬核底层硬件载体与信任边界 | **统一语义 + 双运行时**（QuickJS 默认 + L3 Native Sidecar 兜底）；诚实界定 L3 等同当前用户运行本地 `.exe`，靠高危审批 + SHA-256 + 开源可复现审计设防 | 放弃纯 QuickJS 兜底（无法加载厂商 DLL/Matter C++ 栈）；不虚构 L3 网络沙箱安全假象 |
| **ADR-04** | 高频二进制数据面 | **控制面 JSON-RPC + 数据面分层**（QuickJS 原生 `Uint8Array` / Sidecar `0x02` 二进制帧 + `0x03` SHM） | 放弃全量 JSON Base64（扛不住 60Hz RGB 与水冷副屏帧率） |
| **ADR-05** | 硬件服务分发、Session 0 与显示归属 | **`hardware.display` 归 L1 主进程用户态**；`.NET 4.7.2` `MijiaDesktopTelemetry` 保持纯只读；纯 Rust `MijiaDesktopHardwareControl` 为 **NSIS 可选组件（默认不勾选）+ 首次启用 L2 插件按需 UAC 注册**，开发态走便携 Broker；Phase 3A 先行 Session 0 显卡驱动 Spike，不兼容时退化为 `WTSQueryUserToken` 零 UAC 交互跳板 | 放弃往 `.NET` 遥测服务塞写命令；放弃默认强装 `LocalSystem` 写服务（避免引发 90% 普通用户的杀软误报） |
| **ADR-06** | 统一设备真源与 10 工具 MCP 契约 | `ctx.devices.publishState` 单一原子状态真源（卡片绑定属性派生，消除双写漂移）；同一 `/mcp` 端点（保留现有 256-bit Bearer Token 鉴权）采用 **7 + 3 = 10 固定工具**，开启本机 MCP 服务后默认暴露已启用插件设备并支持完整控制（保留 UUID `requestId` 防重放与 Schema 校验） | 放弃 `ctx.devices`/`ctx.cards` 双写分离；放弃动态单设备 MCP 工具与冗余二次开关 |
| **ADR-07** | 跨插件 Service Seam 防抢注 | 自定义服务强制 `<pluginId>.` 前缀；公共 `standard.*` 全局唯一，后注册者返回 `SERVICE_ALREADY_PROVIDED`，仅用户设置中显式切换才移交 | 放弃先到先得或后注册覆盖（防止恶意或冲突插件静默劫持他人服务） |
| **ADR-08** | 跨平台安装拦截与 BLE/HID 策略 | `plugin.json` 强制必填 `platforms`，权限拆分为 `permissions`（安装期硬拦截）与 `optionalPermissions`（运行期降级），建立商店/导入/迁移/CLI 四道闸口；跨平台 `hidapi`/BLE 延后至 Phase 4 后独立迭代 | 放弃允许 Windows-only JS 插件在 macOS/Linux 上装成空壳 |
| **ADR-09** | v2 退役、资源协议与网络防绕过 | Phase 0–2 并行、Phase 2.5 退役 v2；`plugin-asset` 自定义协议 + 位图白名单（禁 `.svg`）+ CSP 放行；QuickJS 三档 `ctx.net` + DNS 复检 + 宿主内部端口黑名单；`ctx.mijia` 复用 `fork_home` + `cloud_backoff::Gate(manual=false)` + `CausalContext(MAX_HOPS=3)` | 放弃 Phase 0 删 v2、放弃 IPC Base64 图床、放弃宽泛 `net: true` |

### 9.2 Phase 0 编码前必须冻结的 7 份契约文件清单

1. **`src-tauri/src/plugin_v3/manifest.rs` + `packages/plugin-sdk/plugin.schema.json`**
   - 冻结 `plugin.json`（`apiVersion: 3`、必填 `platforms`、`permissions` vs `optionalPermissions`、`runtime` 的 `js` / `sidecar` 多架构映射与 `sha256`）及静态平台能力矩阵表与 `check_platform_compatibility` 规则。
2. **`src-tauri/src/plugin_v3/protocol.rs`**
   - 冻结控制面 JSON-RPC 2.0、8 字节头混合二进制帧（`0x01`/`0x02`/`0x03`）、`DeviceCapabilityDescriptor`、`CardTemplateBinding`、`PublishStatePayload`、`PluginCardDelta(revision)`、`BlockNode`（含 5 个新积木）、`ServiceProvide`/`ServiceUse`/`ServiceState`（含命名防抢注与 `SERVICE_ALREADY_PROVIDED`）、`CausalContext` 及全部标准错误码（含 `pluginUnsupportedPlatform`、`pluginLegacyApi`、`BUS_CONTENTION`）。
3. **`packages/plugin-sdk/index.d.ts` + `packages/plugin-sdk/blocks.ts`**
   - 与 `protocol.rs` 1:1 对齐的 `PluginContext` 强类型声明、`ctx.platform`/`ctx.capabilities`、Polyfill 全局类型与零依赖积木 Builder。
4. **`src-tauri/hardware-broker/src/protocol.rs`**
   - 冻结 v3 `BrokerHandshake`（Session 0 活跃会话校验 + SHA-256 钉扎）、`HardwareLeaseKey`、`HardwareTarget`（GPU 功耗/温度墙/风扇、主板/笔记本 PWM、WMI）、`HardwareRestorePlan`、`WatchdogCommand`（含 **`DisarmAndExit`**）、全局总线锁错误码 `BUS_CONTENTION`。
5. **`src-tauri/src/plugin_v3/registry_schema.rs`（`registry-v3.json` 规范）**
   - 冻结商店 v3 索引结构（含 `apiVersion: 3`、`minHost`、`runtimeKind`、`platforms`、`requiredCapabilities`），与现网 `registry-v1.json` 彻底隔离。
6. **`src-tauri/src/plugin_v3/mcp_contract.rs`**
   - 冻结 3 个固定插件 MCP 工具（`plugin_list_devices` / `plugin_read_device` / `plugin_control_device`）的 `inputSchema`、`mcp.expose_plugins` 配置项及 `journal.rs` 防重放映射（Phase 4 随 `AGENTS.md` 同步生效）。
7. **`src/plugin-card-snapshot.ts`**
   - 冻结主窗口与桌面固定卡片共享的轻量卡片增量类型（通过 `scripts/widget-boundary.test.mjs` 永久守护零重依赖）。

---

## 10. 源码审计冲突解决记录（全部已拍板）

以下 6 项在源码审计阶段识别的真实代码库冲突与暗礁均已形成明确结论并合入正文与 ADR，**当前不存在阻断 Phase 0 启动的未决事项**：

| 序号 | 审计发现的冲突 / 暗礁 | 最终拍板与落位 | 状态 |
| --- | --- | --- | --- |
| **#1** | `AGENTS.md` 与 `mcp_core/tools.rs` 固定 7 工具约束 vs MCP 接入插件设备 | 拍板为同一 `/mcp` 端点 **7 + 3 = 10 固定工具**，开启本机 MCP 服务后默认暴露已启用插件设备（不动态注入单设备工具、不恢复旧 MIoT 直控、保留 UUID 防重放与 Schema 校验）；同步修订 `AGENTS.md`、`generate-mcp-guide.mjs` 与 `docs/MCP*.md`（见 2.2 节、ADR-06） | ✅ 已拍板 |
| **#2** | `MijiaDesktopTelemetry` 为 `.NET 4.7.2` 只读单向管道且仅限 `windows-x64` | 保持其纯只读不动；由纯 Rust `mijia-hardware-broker.exe --service`（`MijiaDesktopHardwareControl`）承担安装版零 UAC 硬件控制（双架构支持），设为 NSIS 可选组件（默认不勾选）+ 首次启用 L2 插件按需注册，开发态走便携 Broker；Phase 3A 先做 Session 0 显卡驱动 Spike 并具备 `WTSQueryUserToken` 交互跳板兜底（见 4.1 节、ADR-05） | ✅ 已拍板 |
| **#3** | `scripts/widget-boundary.mjs` 禁止 `src/widget.ts` 间接导入 `echarts` | 物理拆离轻量卡片层 `src/plugin-card-snapshot.ts` 与主窗口详情积木层 `src/ui/plugin-blocks.ts` + `chart-card.ts`，CI 强制守护（见 6.1 节、6.3 节） | ✅ 已解决 |
| **#4** | `tauri.conf.json` CSP 拦截 `plugin-asset://`、WebView2 域名映射差异与 `desktop_widgets::guard` 白名单 | Phase 0/1 同步更新 CSP `img-src`、封装跨平台 `pluginAssetUrl`、在 `desktop_widgets::guard()` 放行插件卡片操作命令（见 6.1 节、6.2 节） | ✅ 已解决 |
| **#5** | `hardware-broker/src/peer.rs` 的 `same_interactive_session()` 在 Session 0 必败，且 `hardware.display` 不可运行于 Session 0 | `hardware.display` 统一划归 **L1 主进程用户态**；服务版 `peer.rs` 拆出独立 Session 0 鉴权路径（活跃交互会话 + `open_locked()` + FileIndex + SHA-256 钉扎），Watchdog 补齐 `DisarmAndExit` 防更新锁死（见 4.1 节、4.2 节、4.3 节） | ✅ 已解决 |
| **#6** | `Cargo.toml` 中 `hidapi` 与 `gatt.rs` 目前仅限 Windows | 落地必填 `platforms` + `permissions`/`optionalPermissions` + 4 道跨平台安装拦截闸口：macOS/Linux 在安装期直接拦截强依赖 `ble`/`hid`/`serial` 的插件，仅放行 `optionalPermissions` 优雅降级；跨平台 `hidapi`/BLE 延后至 Phase 4 后独立迭代（见 5.3 节、ADR-08） | ✅ 已拍板 |
