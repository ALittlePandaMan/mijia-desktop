# 米家 Desktop 插件开发

API v2 插件由 `manifest.json` 和 `adapter.wasm` 组成。清单描述配置项、操作、设备控件和所需权限。应用读取清单并生成界面，插件可以在独立仓库开发和发布。

- [设置与操作示例](../plugins/example-tool)通过配置面板修改称呼，再运行一个本地操作。
- [模拟外设示例](../plugins/example)用厂商自定义 HID 集合演示读取和设置指示灯。
- [PC 硬件验证示例](../plugins/legion-zone)用 Mock 验证系统通道的档位、读数和参数写入。
- [局域网设备示例](../plugins/wled-example)用两条独立配置的灯带演示局域网设备卡片、调色及后台周期。
- [BLE 外设示例](../plugins/flydigi-cooler)通过独立适配器读取设备通知，演示通道声明、报文校验和实时读数。
- [Rust SDK](../plugins/sdk)、[清单 Schema](../plugins/manifest-v2.schema.json)和[插件开发 Skill](skills/mijia-desktop-plugin-development/SKILL.md)随客户端源码维护。

## 1. 创建插件

将示例目录、`plugins/sdk`、`plugins/contract`、`plugins/package.py` 和 `plugins/manifest-v2.schema.json` 复制到自己的插件仓库。保留示例与 SDK 的相对位置，示例的 Cargo 配置引用 `../sdk`。将根目录的 `rust-toolchain.toml` 一并复制以选择同一 Rust 工具链。使用 Rust 1.98.1、`wasm32-unknown-unknown` 目标和 Python 3.11 或更高版本。

为插件选择稳定的 `id`，填写 `pluginApi: 2`、名称、说明和 SemVer 版本。用 `host` 声明已核对的客户端版本范围，例如 `>=0.1.4, <0.2.0`。已发布的插件升级时沿用 ID。配置或工具插件可以省略 `devices`。各字段和权限见[声明式扩展规范](skills/mijia-desktop-plugin-development/references/extensions-v2.md)。

## 2. 适配设备和控件

| 字段 | 填写依据 |
| --- | --- |
| `devices[].id`、`name`、`deviceType`、`connection` | 保留实际型号名及后缀，分别核对 USB 有线和 2.4G 接收器。 |
| `interfaces` | 使用设备实际的 VID、PID、Usage Page 和 Usage。共用 HID 集合的型号通过 `probes` 识别。 |
| `reports` 或 `reportProfile` | 声明报告方向、ID、含 ID 的长度和已确认的命令前缀。读取前发送的查询使用 `read`。 |
| `bleGatt` | 声明配对要求、精确名称、服务 UUID 和可用的特征通道。BLE 型号可以省略 HID 接口。 |
| `system` | 按整机、主板、WMI 类或显卡选择设备，声明通道和具体操作。 |
| `serial` | 通过 USB VID/PID 选择串口，声明波特率、帧长度、读写通道及可选前缀。 |
| `localHttp` | 引用默认值为空的文本地址配置，为指定的私有 IP 绑定固定 HTTP 路径和请求上限。 |
| `controls` | 声明 `reading`、`switch`、`enum` 或 `range`，也可以使用 `curve`、`color`、`palette` 和 `action`。使用实际单位、步长和值域。对动态枚举，由读回结果提供可用子集。 |
| `extensions.views` | 按型号声明控件布局、连接、电量和设备图片。控件 ID 可以自由命名，连接和电量通过字段绑定。 |

测试覆盖型号识别、未知型号、报文序列、超时、写入拒绝与独立读回。以新鲜、可匹配的硬件读数确认写入。记录离线覆盖和实际设备验证范围。运行协议测试时使用模拟传输。 [WebAssembly 接口与运行限制](skills/mijia-desktop-plugin-development/references/wasm-abi.md)

### 主机遥测与硬件概览

在 `extensions.permissions` 中声明 `hostTelemetry`。只读控件可用 `metric` 绑定数值，或用 `hostInfo` 绑定脱敏规格文本。使用 `hostInfo` 的控件省略 `metric`、`unit` 和 `localDefault`。将这些控件放进 `readings` 视图可显示被动列表。

`tick.metrics` 使用同样的指标名称。任务运行时持续采集已声明的指标，即使设备详情页已关闭。宿主传入当前可用的新鲜样本。适配器检查所需样本和 `sampledAt`，并根据可用数据决定回退或暂停调整。安装版优先读取后台服务，便携版在服务缺失时使用 AIDA64 共享内存和 Windows 用户态接口。[遥测字段与风扇映射](skills/mijia-desktop-plugin-development/references/extensions-v2.md#主机遥测)

## 3. 离线校验和打包

在**独立插件仓库**运行打包器。示例位于 `example` 子目录时执行下列命令。如果插件的 `Cargo.toml` 和 `manifest.json` 位于脚本同级，可以省略 `example`。已有锁文件时直接沿用。

```powershell
rustup target add wasm32-unknown-unknown
cargo generate-lockfile --manifest-path example/Cargo.toml
cargo test --locked --manifest-path example/Cargo.toml
python package.py example --host-version 0.1.4
```

脚本从随附的 `contract` 编译校验器，先校验清单，再校验生成的 ZIP。打包输出在 `dist/example/mijia-plugin.zip`，同时打印 SHA-256。传入 `--host-version` 校验目标客户端版本。省略该参数时，客户端源码仓库自动读取当前版本，独立仓库校验兼容范围的语法。也可以用 `--validator` 指向已构建的 `mijia-plugin-check`。

Schema 检查字段结构。共享校验器还会核对字段引用、权限、报告约束、图片和 WASM。实机协议行为通过对应型号的设备验证。

## 4. 安装和发布

在 **设置 → 插件 → 商店 → 本地上传** 选择 ZIP，完成确认后在 **已安装** 中启用。受限 HID 和含 GATT 发送通道的插件可以先本地自测。阅读风险提示并输入完整插件 ID，安装后再启用。点击齿轮打开插件详情。模拟外设示例可验证打包和安装，设备读写通过离线传输测试。

验证新接入的 HID 集合或 GATT、复合控件时，`host` 下限应填写首个支持该集合且通过验证的客户端发布版。已有不同来源的同 ID 插件时，可使用独立的测试 ID。

若看到已安装插件提示使用旧版接口，先卸载旧包，再通过商店或本地 ZIP 安装 API v2 包。核对兼容客户端版本和 ZIP 后，将 `mijia-plugin.zip` 上传至自己的 GitHub Release。 [发布与商店收录](PLUGIN_PUBLISHING.md)

## 5. 设备详情页

在 `extensions.views` 中声明型号的图片、读数、控件分组和显示条件。客户端使用内置组件绘制详情页，统一处理主题、布局、设备写入与读回。优先采用清单中的预设控件。 [详情页声明与旧包兼容](PLUGIN_CUSTOM_DETAIL.md)
