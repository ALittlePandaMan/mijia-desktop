# 水冷副屏与灯效（L3 Native Sidecar 标杆插件）

零外部依赖的纯 Rust `std` L3 Sidecar 示例插件，演示 8 字节定长头混合二进制数据面（`0x01` JSON-RPC 2.0 控制面、`0x02` 60Hz 原始二进制流、`0x03` 共享内存环形缓冲区描述符）与 `hardwareRecoveryHook`。

## 本地构建与校验

仓库不追踪编译态 `.exe` 产物。本地调试或加载目录前，在本目录执行：

```powershell
.\build-sidecar.ps1
```

脚本会离线编译 `target/release/mijia-sidecar-rgb-screen.exe`，复制到 `bin/mijia-sidecar-rgb-screen-windows-x64.exe`（已由 `.gitignore` 忽略），并自动将最新 SHA-256 写入 `plugin.json`。随后可从仓库根目录执行：

```powershell
cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked --offline -- check plugins/sidecar-rgb-screen-v3
```
