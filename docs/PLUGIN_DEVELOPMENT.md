# 米家 Desktop 插件开发（Plugin API v3）

> **Plugin API v3 已全面取代旧版 Plugin API v1/v2（WASM）。** 客户端仅运行 `apiVersion: 3` 插件；导入旧版 `manifest.json (pluginApi: 1 | 2)` 插件包会被自动识别并提示升级至 Plugin API v3。

Plugin API v3 插件由 `plugin.json` 与纯标准 ESM 代码（如 `dist/index.mjs`，可选拆分多个相对路径 `.mjs` 文件）组成，运行在独立线程的 QuickJS-NG 沙箱与 `EffectScope` 生命周期内（重型原生驱动或跨语言栈可选 L3 Native Sidecar）。宿主统一渲染原生首页卡片、桌面固定卡片与积木详情页，并在开启本机 MCP 服务后默认将已启用插件设备暴露给 MCP。

## 参考资料与示例

- **架构规范**：[Plugin API v3 架构方案](PLUGIN_V3_ARCHITECTURE_PLAN.md)
- **强类型 SDK**：[index.d.ts](../packages/plugin-sdk/index.d.ts) · [blocks.ts](../packages/plugin-sdk/blocks.ts) · [plugin.schema.json](../packages/plugin-sdk/plugin.schema.json) · [图标目录](../packages/plugin-sdk/widget-icons.json)
- **详情页与发布**：[详情页积木指南](PLUGIN_CUSTOM_DETAIL.md) · [发布与商店收录](PLUGIN_PUBLISHING.md) · [插件开发 Skill](skills/mijia-desktop-plugin-development/SKILL.md)
- **仓库内参考插件**：
  - [飞智（BS2 Pro）](../plugins/flydigi-bs2-pro-v3)（BLE GATT + 主机遥测 + 大卡片动态量程 + 8 点温控曲线 + 多色 RGB）
  - [Home Assistant](../plugins/home-assistant-v3)（局域网通信 + 多设备同步 + `ctx.mijia` 联动）
  - [OpenRGB](../plugins/openrgb-v3)（本机回环端口 + 跨插件服务）
  - [PC 硬件控制](../plugins/pc-hardware-control-v3)（L2 硬件代理 + 租约与看门狗恢复）
  - [Sidecar 副屏示例](../plugins/sidecar-rgb-screen-v3)（L3 Native Sidecar 多架构二进制）

## 1. 目录结构与产物边界

```text
my-plugin/
├── plugin.json              # 必填：apiVersion: 3 清单（必填 platforms）
├── dist/
│   ├── index.mjs            # 必填：纯标准 ESM 入口（esbuild/rollup 打包输出）
│   └── helper.mjs           # 可选：相对路径 .mjs/.js 子模块（最多 16 个，总计 ≤ 4 MiB）
├── assets/
│   └── icon.png             # 可选：仅支持 PNG / WebP / JPEG 位图（单文件 ≤ 2 MiB，禁 SVG）
└── fixtures/
    └── offline.fixture.json # 推荐：离线模拟测试夹具
```

- **产物边界**：插件需自行 Bundle 为纯标准 ESM；宿主不执行 `npm install`、不解析 `node_modules`、不允许 CommonJS（`.cjs` / `require()`）与符号链接。
- **体积上限**：纯 JS 插件 ZIP ≤ 16 MiB；含多架构二进制的 L3 Sidecar 插件 ZIP ≤ 64 MiB。
- **跨平台硬规则**：
  - `plugin.json` 必须显式声明 `platforms`（支持 `windows` / `macos` / `linux` 或具体架构如 `windows-x64` / `windows-arm64` / `macos-arm64`）。
  - 强依赖能力声明在 `permissions`，安装期由宿主对照平台能力矩阵硬校验（例如 macOS/Linux 上声明必选 `ble` / `hid` / `serial` / `hardware.gpu` 会被安装期直接拦截）。
  - 可选增强能力声明在 `optionalPermissions`，运行期通过 `ctx.capabilities.has(...)` 检测并优雅降级。

## 2. 能力分级与核心 API

| 层级 | 能力键 | 说明 |
| --- | --- | --- |
| **L1 普通能力** | `ble`、`hid`、`serial`、`hardware.display`、`telemetry`、`net`、`crypto`、`storage`、`files`、`notify`、`mijia`、`services`、`desktopWidgets` | 直接在宿主安全沙箱或主进程用户态执行，支持零 Base64 二进制传输与 5 层资源熔断 |
| **L2 受控硬件** | `hardware.gpu`、`hardware.fans`、`hardware.wmi`、`telemetry.service` | 经 Windows Hardware Broker + 全局总线锁（PCI/ISA/EC/SMBus）+ 看门狗兜底执行 |
| **L3 原生进程** | `runtime.kind: "sidecar"` | 独立原生可执行进程（Job Object 托管 + SHA-256 审批锁定 + 混合二进制帧通信） |

- **单一状态真源**：调用 `ctx.devices.register(...)` 注册设备元数据、属性、动作和卡片模板，再通过 `ctx.devices.publishState(deviceId, { connection, properties, ... })` 原子发布已确认状态。首页卡片、桌面固定卡片、详情页与内置 MCP 始终消费同一帧状态。
- **米家联动 (`ctx.mijia`)**：声明 `permissions.mijia` 后，安装并启用的插件默认可读写当前登录账号下全部家庭的米家设备并执行场景；宿主自动附加账号隔离（登出/切号立即吊销）、共享云端退避、滑窗配额与 3 跳因果防死循环保护。
- **MCP 自动集成**：只要在 **设置 → MCP** 开启了本机 MCP 服务，已启用插件注册的设备即默认通过 `plugin_list_devices`、`plugin_read_device` 与 `plugin_control_device` 向 AI 助手开放读写与控制（强制 UUID `requestId` 防重放与 Schema 参数校验）。
- **跨插件服务 (`ctx.services`)**：支持 `provide` / `use` 与上下游生命周期联动；自定义服务名必须以 `<pluginId>.` 为前缀，公共标准接口（`standard.*`）同一时刻全局唯一。

## 3. 离线校验与零泄漏模拟测试

使用随客户端源码维护的 `mijia-plugin-cli` 在无真实硬件环境下校验清单、全部 `.mjs` 子模块语法与静态导入、跨平台一致性、资源白名单，并验证插件退出后 `EffectScope` 零泄漏（定时器、连接、订阅、文件句柄、设备与租约全归零）：

```powershell
cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- check plugins/flydigi-bs2-pro-v3
cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- test plugins/flydigi-bs2-pro-v3 --fixture plugins/flydigi-bs2-pro-v3/fixtures/offline-full.fixture.json
```

自动化测试必须使用离线 Mock 传输，不得在测试中向真实外设或米家设备发送写指令。

## 4. 本地挂载、安装与热重载

打开客户端 **设置 → 插件**：

1. **本地开发热重载**：切换到 **商店** 页签，点击右上角 **本地目录** 选择插件源码目录。修改并重新打包 `dist/index.mjs` 后，宿主会自动防抖热重载；也可进入 **已安装 → 齿轮图标（设置）** 手动点击 **热重载** 或 **查看日志**。
2. **安装压缩包**：在 **商店** 页签点击 **本地上传** 导入打包好的 `mijia-plugin.zip`，或在搜索框粘贴公开 GitHub 仓库 / Release 链接 / `.zip` 直链后点击 **查看插件** 进行预览与安装。
3. **房间归属与查看设备**：在 **已安装** 启用插件后，点击插件右侧齿轮图标可选择 **设备显示房间** 或点击 **查看设备** 直达卡片。
