# 米家 Desktop 插件开发（Plugin API v3）

> **Plugin API v3 已全面取代旧版 Plugin API v1/v2（WASM）。** 客户端仅运行 `apiVersion: 3` 插件；导入旧版 `manifest.json (pluginApi: 1 | 2)` 插件包会被自动识别并提示升级至 Plugin API v3。

Plugin API v3 插件由 `plugin.json` 与纯标准 ESM 代码（如 `dist/index.mjs`，可选拆分多个相对路径 `.mjs` 文件）组成，运行在独立线程的 QuickJS-NG 沙箱与 `EffectScope` 生命周期内（重型原生驱动或跨语言栈可选 L3 Native Sidecar）。宿主统一渲染原生首页卡片、桌面固定卡片与 23 种原生积木详情页，并在开启本机 MCP 服务后默认将已启用插件设备暴露给 MCP。

## 参考资料与示例

- **开发与规范**：[详情页与卡片规范](PLUGIN_CUSTOM_DETAIL.md) · [发布与商店收录](PLUGIN_PUBLISHING.md) · [外部插件 AI Agent 指南模板](PLUGIN_AGENT_GUIDE.md)
- **强类型 SDK 与 CLI**：[SDK 说明](../packages/plugin-sdk/README.md) · [index.d.ts](../packages/plugin-sdk/index.d.ts) · [blocks.js](../packages/plugin-sdk/blocks.js) · [plugin.schema.json](../packages/plugin-sdk/plugin.schema.json) · [图标目录](../packages/plugin-sdk/widget-icons.json) · [CLI 说明](../src-tauri/plugin-cli/README.md)
- **Skill 参考**：[插件开发 Skill](skills/mijia-desktop-plugin-development/SKILL.md)（含完整运行时、积木、遥测、MCP、夹具 Schema 与 Sidecar 线协议参考）
- **历史设计归档**：[Plugin API v3 架构方案](PLUGIN_V3_ARCHITECTURE_PLAN.md)
- **仓库内参考插件**：
  - [飞智（BS2 Pro）](../plugins/flydigi-bs2-pro-v3)（BLE GATT 串行 ACK + 主机遥测 + 大卡片动态量程 + 8 点温控曲线 + 多色 RGB）
  - [Home Assistant](../plugins/home-assistant-v3)（`net.lan` 局域网通信 + 55+ 多设备同步 + `checklist` / `brightness` 积木 + 跨平台可选能力降级）
  - [OpenRGB](../plugins/openrgb-v3)（`net.loopback` 本机回环端口 + `standard.lighting` 跨插件服务）
  - [PC 硬件控制](../plugins/pc-hardware-control-v3)（L2 硬件代理 GPU 功耗/温控曲线 + L1 用户态 DDC/CI 显示器控制）
  - [Sidecar 副屏示例](../plugins/sidecar-rgb-screen-v3)（L3 Native Sidecar 8 字节头混合二进制帧 + `hardwareRecoveryHook`）

## 1. 干净发布目录与产物边界

**重要：无论是打包 `.zip` 还是通过「设置 → 插件 → 商店 → 本地目录」挂载开发调试，都必须指向一个干净的发布目录（Staging Directory），绝不能直接挂载包含 `node_modules/`、`src/*.ts` 或 `package.json` 的开发工程根目录。**

```text
stage/                       # 干净发布目录（供「本地目录」挂载或直接压缩为 mijia-plugin.zip）
├── plugin.json              # 必填：apiVersion: 3 清单（必填 platforms）
├── dist/
│   ├── index.mjs            # 必填：纯标准 ESM 入口（esbuild/rollup 打包输出）
│   └── helper.mjs           # 可选：相对路径 .mjs/.js 子模块（最多 16 个，总计 ≤ 4 MiB）
└── assets/
    └── icon.png             # 可选：仅支持 PNG / WebP / JPEG 位图（单文件 ≤ 2 MiB，禁 SVG）
```

标准 TypeScript + `esbuild` 构建流（详见 [SDK 说明](../packages/plugin-sdk/README.md)）：

```bash
# 1. 类型检查
npx tsc --noEmit
# 2. 打包为纯标准 ESM 到干净发布目录 stage/dist/index.mjs（内联 @mijia-desktop/plugin-sdk/blocks）
npx esbuild src/index.ts --bundle --format=esm --platform=neutral --target=es2022 --outfile=stage/dist/index.mjs
# 3. 同步 plugin.json 与 assets/ 到 stage/（确保不含 node_modules、.ts、.cjs、.svg 或符号链接）
```

核心边界限制：

- **产物边界**：宿主不执行 `npm install`、不解析 `node_modules`、不允许 CommonJS（`.cjs` / `require()`）与符号链接。
- **体积上限**：纯 JS 插件 ZIP ≤ 16 MiB（解压累计 ≤ 32 MiB）；L3 Sidecar 插件 ZIP ≤ 64 MiB（解压累计 ≤ 128 MiB）。
- **跨平台硬规则**：
  - `plugin.json` 必须显式声明 `platforms`（`windows` / `macos` / `linux` 或具体架构如 `windows-x64` / `windows-arm64` / `macos-arm64`）。
  - 强依赖能力写入 `permissions`，由安装器与 `mijia-plugin-cli check` 对照平台能力矩阵硬校验（例如 `ble`、`hid`、`serial`、`telemetry`、`hardware.gpu` 等当前仅 Windows 支持，声明在跨平台 `permissions` 中会被直接拦截）。
  - 可选增强能力写入 `optionalPermissions`，运行期通过 `ctx.capabilities.has(...)` 检测并优雅降级。

## 2. 能力分级与核心 API

| 层级 | 能力键 | 说明 |
| --- | --- | --- |
| **L1 普通能力** | `ble`、`hid`、`serial`、`hardware.display`、`telemetry`（仅 Windows）、`net`、`crypto`、`storage`、`files`、`notify`、`mijia`、`services`、`desktopWidgets` | 在宿主安全沙箱或主进程用户态执行，零 Base64 二进制传输 + 5 层资源熔断 |
| **L2 受控硬件** | `hardware.gpu`、`hardware.fans`、`hardware.wmi`、`telemetry.service` | 经 Windows Hardware Broker + 全局总线锁（PCI/ISA/EC/SMBus）+ 看门狗兜底执行 |
| **L3 原生进程** | `runtime.kind: "sidecar"` | 独立原生可执行进程（Job Object 托管 + SHA-256 审批锁定 + 8 字节头混合二进制帧通信） |

- **单一状态真源**：调用 `ctx.devices.register(...)` 注册设备元数据、属性、动作和卡片模板，再通过 `ctx.devices.publishState(deviceId, { connection, properties, cardOverride? })` 原子发布已确认状态。首页卡片、桌面固定卡片、详情页与内置 MCP 始终消费同一份状态。
- **生命周期清理**：插件模块仅导出 `{ setup(ctx), renderDetail?, onCardAction?, onBlockAction? }`；所有定时任务、连接、监听与硬件租约清理必须通过 `ctx.onDispose(() => ... | async () => ...)` 注册（卸载前宿主提供 500ms 有界窗口刷新异步清理，随后由 `EffectScope` 确定性回收全部句柄）。
- **MCP 自动集成**：只要在 **设置 → MCP** 开启了本机 MCP 服务，已启用插件注册的设备即默认通过 `plugin_list_devices`、`plugin_read_device` 与 `plugin_control_device` 向 AI 助手开放读写与控制（强制 UUID `requestId` 防重放与 Schema 参数校验）。**所有在 `properties` 中声明了 `writable: true` 的属性，必须在 `onCardAction` 中按属性名完成路由执行。**
- **米家联动 (`ctx.mijia`)**：声明 `permissions.mijia`（支持细粒度 `{ read, write, scenes }`）后，插件可受控读写当前登录账号家庭设备并执行场景；宿主自动强制账号隔离、共享云端退避（`manual = false`）、滑窗配额与 3 跳 `CausalContext` 防死循环。
- **跨插件服务 (`ctx.services`)**：支持 `provide` / `use` 与 `Available` ↔ `Suspended` 状态联动；自定义服务名必须以 `<pluginId>.` 为前缀，公共标准接口（`standard.*`）同一时刻全局唯一。

## 3. 离线校验与零泄漏模拟测试

使用随客户端源码维护的 [mijia-plugin-cli](../src-tauri/plugin-cli/README.md) 在无真实硬件环境下校验清单、全部 `.mjs` 子模块、跨平台一致性、位图白名单，并验证退出后 `EffectScope` 零泄漏：

```powershell
cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- check plugins/flydigi-bs2-pro-v3
cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- test plugins/flydigi-bs2-pro-v3 --fixture plugins/flydigi-bs2-pro-v3/fixtures/offline-full.fixture.json
```

自动化测试必须使用离线 Mock 传输，绝不在测试中向真实外设或米家账号发送写指令。

## 4. 本地挂载、安装与热重载

打开客户端 **设置 → 插件**：

1. **本地开发热重载**：切换到 **商店** 页签，点击右上角 **本地目录** 选择**干净发布目录**（如 `stage/`）。重新打包更新 `stage/dist/index.mjs` 后，宿主会自动防抖热重载；也可进入 **已安装 → 齿轮图标（设置）** 手动点击 **热重载** 或 **查看日志**。
2. **安装压缩包**：在 **商店** 页签点击 **本地上传** 导入打包好的 `mijia-plugin.zip`，或在搜索框粘贴公开 GitHub 仓库 / Release 链接 / `.zip` 直链后点击 **查看插件** 预览与安装。
3. **房间归属与查看设备**：在 **已安装** 启用插件后，点击插件右侧齿轮图标可选择 **设备显示房间** 或点击 **查看设备** 直达卡片。
