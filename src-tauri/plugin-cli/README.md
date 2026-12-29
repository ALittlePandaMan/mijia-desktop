# `mijia-plugin-cli`

Mijia Desktop Plugin API v3 离线静态检查器与 QuickJS-NG 模拟测试运行器。与桌面客户端复用完全相同的 Rust 清单校验、ESM 模块检查、`EffectScope` 生命周期与 `DeviceStateRegistry` 实现，**全流程离线执行、绝不触碰真实硬件或线上小米账号**。

## 命令用法

在 `mijia-desktop` 仓库根目录运行：

```powershell
# 1. 静态检查插件目录或打包好的 .zip（清单、跨平台能力、全部 .mjs 语法与静态导入、位图魔数与体积上限、Sidecar SHA-256）
cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- check <插件目录或 mijia-plugin.zip>

# 2. 在离线 Mock 后端上运行 JS 插件，校验卡片派生、详情积木、写入帧，并硬断言退出后 EffectScope 零泄漏
cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- test <插件目录> --fixture <offline.fixture.json>
```

### 仓库内置示例运行

```powershell
cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- check plugins/flydigi-bs2-pro-v3
cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- test plugins/flydigi-bs2-pro-v3 --fixture plugins/flydigi-bs2-pro-v3/fixtures/offline-full.fixture.json

cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- check plugins/pc-hardware-control-v3
cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- test plugins/pc-hardware-control-v3 --fixture plugins/pc-hardware-control-v3/fixtures/offline-full.fixture.json

cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- check plugins/home-assistant-v3
cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- test plugins/home-assistant-v3 --fixture plugins/home-assistant-v3/fixtures/offline-50-devices.fixture.json

cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- check plugins/openrgb-v3
cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- test plugins/openrgb-v3 --fixture plugins/openrgb-v3/fixtures/offline-loopback.fixture.json
```

## `check` 检查项

1. **清单与跨平台一致性**：`apiVersion === 3`、`id`/`version`/`minHost` 规范、必填非空 `platforms`、`permissions` 中每项能力都必须被 `platforms` 展开后的全部目标架构支持（防“假跨平台”），`services.provide` 命名防抢注校验；
2. **资源白名单与解压防炸弹**：`assets/` 仅允许 PNG / WebP / JPEG（校验文件头魔数，单文件 ≤ 2 MiB，禁 `.svg`）；ZIP 校验使用流式有界读取，纯 JS 包 ≤ 16 MiB（解压累计 ≤ 32 MiB），L3 Sidecar 包 ≤ 64 MiB（解压累计 ≤ 128 MiB）；
3. **JS ESM 模块验证**：`runtime.kind === "js"` 时校验入口及全部相对路径 `.mjs`/`.js` 子模块语法与静态导入（≤ 16 文件、总 JS ≤ 4 MiB，禁 `node_modules`、`.cjs`、裸模块导入与符号链接）；
4. **Sidecar 完整性**：`runtime.kind === "sidecar"` 时验证 `platforms` 覆盖的每个目标架构二进制与 `libraries` 均存在且 64 位小写 SHA-256 精确匹配。

## `test --fixture` 夹具结构与零泄漏门禁

夹具为 camelCase JSON，支持以下顶层字段（完整 Schema 见 [运行时与清单参考](../../docs/skills/mijia-desktop-plugin-development/references/runtime-and-manifest-v3.md)）：

- `hostPlatform`：可选，指定模拟平台 `{ os, arch, target, packageKind, hostVersion }`；
- `mock`：离线模拟数据（`bleDevices`、`bleReads`、`bleInitialNotifications`、`bleWriteRules`、`telemetry`、`hostInfo`、`initialStorage`、`displayRefresh`、`displayMonitors`、`hardwareGpus`、`hardwareBusContentionChannels`、`hardwareElevationBanner`、`httpRules`、`mdnsRecords`、`hidDevices`、`hidReads`、`serialPorts`、`serialReads`、`mijiaProperties`）；
- `expectMinCards` / `expectInitialCard`：启动后卡片数量与首张卡片（`cardId`、`subtitle`、`connection`、`active`、`largeMax`、`hasShortcut`）断言；
- `actions`：按顺序执行的步骤数组（`kind` 为 `"renderDetail"`、`"cardAction"` 或 `"blockAction"`，支持 `expectError`、`expectCard`、`expectMinBlocks`、`expectBlockTypes`）；
- `expectWrites`：断言 BLE 写记录中按顺序包含指定的 `{ serviceUuid, characteristicUuid, payloadHex }`。

执行完全部 `actions` 后，`test` 自动关闭插件并**硬断言** `finalScope.isZeroLeaks() === true`（定时器、BLE 连接/订阅、文件句柄、硬件租约、跨插件服务、网络/HID/串口句柄、设备与在途 RPC 全部归零），任一项泄漏均以非零退出码失败。

## 退出码与输出

- 成功：退出码 `0`，stdout 输出格式化 JSON 报告（`"ok": true`）；
- 失败：退出码 `1`，stderr 输出 `{ "ok": false, "error": "..." }`。
