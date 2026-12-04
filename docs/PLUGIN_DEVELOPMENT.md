# 米家 Desktop 插件开发

API v2 提供插件配置、用户触发的操作、设备卡片和资源加载。v1 外设包继续使用既有的 Windows HID 接口。开发者提供清单与 WebAssembly 适配器，宿主根据清单生成设备卡片和控件。写完后可以用 ZIP 或 GitHub 链接分发，也可以提交到商店收录。

- **开始开发**｜使用仓库里的最小适配器、Rust SDK 和清单 Schema。 [配置和操作示例](../plugins/example-tool) · [外设示例](../plugins/example) · [SDK](../plugins/sdk) · [v2 清单 Schema](../plugins/manifest-v2.schema.json)
- **使用 Codex**｜在任务中指定仓库内的 `SKILL.md`，或将整个 `mijia-desktop-plugin-development` 技能文件夹复制到你的 Codex 技能目录。保留 `references/`，开发时使用与目标宿主对应的 SDK、Schema 和打包脚本。 [插件开发 Skill](skills/mijia-desktop-plugin-development/SKILL.md)
- **准备发布**｜查看安装包要求、GitHub Release、商店收录及版本更新。 [发布与商店收录](PLUGIN_PUBLISHING.md)

## API v2 快速接入

1. 将 `plugins/example-tool`、`plugins/sdk` 和 `plugins/package.py` 复制到独立仓库，保留示例与 SDK 的相对路径。填写自己的稳定 ID、名称和版本。设备适配器可从 `plugins/example` 起步。
2. 在清单中填写配置、操作和设备视图。在 Rust 适配器实现本地操作或设备协议，使用离线数据测试。每次调用使用独立 WASM 实例。 [v2 清单](../plugins/manifest-v2.schema.json) · [字段与权限](skills/mijia-desktop-plugin-development/references/extensions-v2.md)
3. 在独立仓库生成并保留 Cargo.lock，安装 Rust 的 wasm32-unknown-unknown 目标。运行 `python package.py example-tool`，在客户端「设置 → 插件 → 商店 → 本地上传」中选择生成的 ZIP，启用后打开齿轮设置。示例可以修改称呼并生成问候。
4. 将同一 ZIP 作为稳定 GitHub Release 的 `mijia-plugin.zip` 资产发布。向独立目录提交收录条目，审核合并后可在商店按名称或描述搜索。 [发布与收录](PLUGIN_PUBLISHING.md)

## v1 外设适配器开发

### 1. 在独立仓库开始

在自己的插件仓库中保留适配器源码、`manifest.json`、`Cargo.lock`、使用说明与许可证。以最小示例为起点，将下面的文件复制到插件仓库。保持 SDK 与适配器目录的相对位置，示例的 Cargo 配置已经引用 `../sdk`。

| 宿主仓库来源 | 插件仓库中的位置 |
| --- | --- |
| `plugins/example/` | `adapter/` |
| `plugins/sdk/` | `sdk/` |
| `plugins/package.py` | `package.py` |
| `plugins/manifest-v1.schema.json` | `manifest-v1.schema.json` |

为插件选一个稳定的 `id`，例如 `example.peripheral`。将示例的模拟型号、选择器与控件替换为已验证的设备信息。示例使用的 `demo.mock.hid` 和模拟 HID 选择器仅用于验证构建流程。已有插件升级时保持插件、型号与控件 ID 稳定，避免中断已有安装和配置。

### 2. 描述每个型号的能力

| 清单内容 | 填写依据 |
| --- | --- |
| `pluginApi`、`version`、`host` | API 填 `1`，版本用 SemVer，`host` 填已核对的宿主兼容范围。 |
| `devices[].id`、`name`、`deviceType`、`connection` | 以厂商登记的型号名和对应连接方式为准，保留型号大小写与后缀。分别核对 USB 有线和 2.4G 接收器。 |
| `interfaces` | 记录实际匹配的 VID、PID、Usage Page 与 Usage。共用 HID 集合且有多个型号时，使用可验证的身份查询区分设备。 |
| `reports` 或 `reportProfile` | 按操作声明报告方向、ID、含 ID 的完整长度及能核对的固定命令前缀。读取前必须发送的查询按 `read` 声明。 |
| `controls` | 只声明已证实的 `reading`、`switch`、`enum` 或 `range`。用真实单位、步长和值域。若可用选项随设备配置改变，可在读回值里提供已验证的枚举子集。 |

适配器先识别型号，再读取、提交或返回 `unavailable`。写入后的设备值由独立读回确认。超时、错误型号或无法关联的回包不能当作写入成功。USB 有线与 2.4G 需要分别记录支持范围。宿主可为已核实的蓝牙配对名显示连接状态和可取得的电量，v1 插件的控制仍使用 HID。

清单 Schema 校验字段和形状，宿主还会校验设备匹配、报文授权、范围与 WASM 边界。 [v1 接口与运行限制](skills/mijia-desktop-plugin-development/references/abi-v1.md)

### 3. 离线测试并生成 ZIP

使用 Rust、`wasm32-unknown-unknown` 目标和 Python 3.11 或更高版本。在独立仓库根目录执行下列命令。若已有 `adapter/Cargo.lock`，保留现有锁文件。若 Cargo 使用工作区，则在工作区根目录维护锁文件。

```sh
rustup target add wasm32-unknown-unknown
cargo generate-lockfile --manifest-path adapter/Cargo.toml
cargo test --locked --manifest-path adapter/Cargo.toml
python package.py adapter
```

打包输出 `dist/adapter/mijia-plugin.zip`，同时打印插件 ID、版本和 ZIP 的 SHA-256。在宿主源码仓库试用模拟示例时，执行 `cargo test --manifest-path plugins/Cargo.toml --workspace --locked` 和 `python plugins/package.py example`。

离线夹具应覆盖型号识别、未知型号、报文序列、超时、写入拒绝与独立读回。保留一份按型号和连接方式的验证记录，注明哪些功能经过离线测试，哪些经过实机验证。自动化使用模拟传输；实机写入由用户授权并明确触发。

打开支持插件的 Windows 客户端，进入 **设置 → 插件 → 商店 → 本地上传**，选择 ZIP。核对安装预览并完成确认，再到 **已安装** 启用。可以用模拟示例验证包是否能被受理。验证真实设备时使用对应连接方式，检查设备卡片、读数、调节项和断开后的状态。

测试通过后，按发布指南生成公开 Release 并提交商店目录。 [发布与商店收录](PLUGIN_PUBLISHING.md)
