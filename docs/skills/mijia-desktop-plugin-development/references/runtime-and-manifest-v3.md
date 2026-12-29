# Plugin API v3 运行时与清单参考

本文概述 Plugin API v3 清单契约、QuickJS-NG 沙箱边界与离线 CLI 校验项，完整 TypeScript 类型见 [index.d.ts](../../../../packages/plugin-sdk/index.d.ts) 与 [plugin.schema.json](../../../../packages/plugin-sdk/plugin.schema.json)。

## 1. `plugin.json` 最小结构

```json
{
  "apiVersion": 3,
  "id": "vendor.product",
  "name": "示例插件",
  "version": "1.0.0",
  "description": "简洁说明支持的外设或平台",
  "author": "AuthorName",
  "license": "MIT",
  "minHost": "0.1.10",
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

- `apiVersion` 必须为 `3`；`id` 使用 `[a-z0-9][a-z0-9._-]{1,63}` 且跨版本保持稳定；`version` 与 `minHost` 为合法 SemVer。
- `platforms` 必填非空，可选 `"windows"` / `"macos"` / `"linux"` 或 6 项精确架构 `"windows-x64"` / `"windows-arm64"` / `"macos-x64"` / `"macos-arm64"` / `"linux-x64"` / `"linux-arm64"`。
- `permissions` 中的每一项能力都必须被 `platforms` 展开后的全部目标平台支持，否则 `mijia-plugin-cli check` 与安装器会直接拒绝（防止“假跨平台”清单）。
- `runtime.kind == "js"`：入口与所有相对路径子模块均为 `.mjs`/`.js`，≤ 16 文件、总 JS ≤ 4 MiB、纯 JS ZIP ≤ 16 MiB；禁止 `node_modules`、`.cjs`、符号链接与裸模块说明符（如 `import 'node:fs'`）。
- `runtime.kind == "sidecar"`：必须为 `platforms` 覆盖的每个 `<os>-<arch>` 提供 `runtime.executable[target]` 及 64 位小写 `sha256`，ZIP ≤ 64 MiB，首次启用或指纹变更需完成桌面高危确认。
- `assets/` 仅允许 PNG / WebP / JPEG 位图（校验文件头魔数，单文件 ≤ 2 MiB，禁止 `.svg`）。

## 2. QuickJS-NG 沙箱与生命周期

- 每个 JS 插件运行在独立 `std::thread` + 专属单线程 Tokio 运行时上，绝不阻塞主窗口或摄像头解码。
- 预置最小 Web API Polyfills：`TextEncoder`、`TextDecoder`、`URL`、`URLSearchParams`、`AbortController`、`AbortSignal`、`atob`、`btoa`、`setTimeout` / `setInterval`、`console`。
- 5 层防过载保护：32 MiB 内存 / 1 MiB 栈 / 单回合 500ms 中断预算、单回合 ≤ 1,000 微任务、双令牌桶限流（控制类与二进制 I/O 分桶）、最多 32 个并发 RPC、高频触发自动熔断 (`CIRCUIT_OPEN`) 并经 `EffectScope` 确定性释放全部定时器、连接、监听、文件句柄与硬件租约。
- 插件导出 `export default { setup(ctx), onCardAction?(payload), renderDetail?(deviceId), onBlockAction?(payload), dispose?() }`，所有注册的资源在卸载或热重载时自动销毁。

## 3. 离线 CLI 校验与零泄漏回归

```powershell
# 静态校验清单、全部 ESM 模块语法与静态导入、平台一致性与位图白名单
cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- check <插件目录或zip>

# 在离线 Mock 传输上运行插件并硬断言退出后 EffectScope 零泄漏
cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- test <插件目录> --fixture <fixture.json>
```
