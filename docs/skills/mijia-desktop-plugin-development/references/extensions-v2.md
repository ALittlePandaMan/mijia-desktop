# Manifest API v2

宿主以 ZIP 中的 `manifest.json` 生成插件详情。采用 `pluginApi: 2`，保留稳定的插件 ID、SemVer、宿主兼容范围与 `adapter.wasm`。配置或操作插件可以省略 devices。完整示例见 `plugins/example-tool` 和 `plugins/mchose-hub`。

| extensions 字段 | 声明与行为 |
| --- | --- |
| settings | 每项填写 id、label、kind。toggle、text 填 default，number 再填 min、max、step，choice 再填 options。secret 使用独立系统凭据条目，前端仅获得是否已设置。 |
| actions | 每项填写 id、label、kind。local 接收 action 和 settings，返回有限长度文本、数字、布尔值或 null。http 填固定 HTTPS URL 与 GET 或 POST，可用 bearer 引用已声明的 secret。 |
| permissions | HID 外设需要 hid，GATT 外设需要 bleGatt，配对状态需要 bluetoothStatus，网络操作需要 https。 |
| views | 按型号 ID 声明 summary、readiness、connection 与对应的 online 值、battery、image 和 sections。section.items 按顺序引用真实控件，遗漏的控件使用通用渲染。 |
| rules | 在具体型号视图内，以从属控件 ID 为键，填写 source 与 allowed。scoped 为 true 时，各源值分开保存读数。作用域的源控件直接提供已确认值。 |
| icon 与 image | 使用包内 assets/ 下的小写 PNG 或 WebP 路径。每个成员最多 1 MiB，每张图的宽和高各不超过 2048 像素，整个 ZIP 最多 5 MiB。 |

## 控件布局

| `kind` | 控件及补充字段 |
| --- | --- |
| `control` | 单个控件。按 `reading`、`switch`、`enum` 或 `range` 渲染。 |
| `range`、`brightness`、`discrete` | 单个范围或枚举。可填 `minimum`、显示用的 `scale` 和 `suffix`。 |
| `choices` | 单个枚举。用 `icons` 将枚举数值或通配符 `*` 绑定到 [宿主支持的图标](../../../../packages/plugin-sdk/widget-icons.json)，用 `omit` 隐藏指定选项。 |
| `rate` | 单个枚举。使用设备返回的选项子集，按声明值的相对顺序绘制强度。 |
| `stepper` | 单个范围。默认每次前进一个支持的值，可用 `quickStep` 指定步幅。 |
| `stages` | 绑定 `stages.active` 枚举。挡位值从 1 对应到 `slots`；`value` 和各槽位是范围控件。可调数量和删除分别绑定范围控件 `count` 和 `remove`。 |
| `sleep` | 单个范围或枚举，或在后面附加一个开关。可选 `minimum`、`scale`、`suffix` 和 `offLabel`。 |
| `switches`、`hidden` | 前者显示一组开关，后者省略指定控件。 |

每个控件只能在同一视图的布局中出现一次。连接绑定的 `online` 值必须与控件类型和值域一致。电量显示 0–100 的数值，电量和连接的绑定都可省略。

使用 0.1.6 新增能力时，插件清单的 `host` 需声明 `>=0.1.6` 或更高的最低版本。原有的单开关 `headerSwitch` 和分组读数页头继续按原版本要求校验。

从客户端 0.1.6 起，`headerLayout` 和 `productHeader` 可用 `battery` 在状态栏右侧显示共享电池图标。将 `battery.level` 绑定到返回 0–100 的读数，将 `battery.charging` 绑定到返回布尔值的充电状态读数。两个控件均须列在该视图的 `summary` 中。打开详情期间，客户端持续刷新这两个读数，并在确认充电时显示闪电。

插件操作使用插件自己的配置和数据。HTTPS 操作使用独立客户端和已解析的公共 IPv4 地址，禁止重定向。携带凭据的调用只返回 HTTP 状态码。普通请求最多返回 2048 字节的 UTF-8 文本。

使用 SDK 的 `export_adapter!(handler, dispatch_tool)` 处理本地操作。导出符号为 `plugin_buffer_v1` 和 `plugin_step_v1`。每次操作有独立内存、燃料与消息大小上限。插件升级或回退后需重新启用。同源升级仅在发布来源可验证、权限未扩大且凭据的 HTTPS 请求范围未增加时保留同名密钥。普通配置按当前字段的类型和范围读取。

商店收录提交到独立目录。未收录的版本在安装或更新前展示声明权限。通过 GitHub 链接输入 `owner/repo`，通过本地上传输入插件 ID。

## 复合控件与读数卡片

- `curve` 以递增的整数数组 `x` 指定 2–32 个横坐标，可声明 `xUnit`。`y` 包含 `min`、`max`、`step`，纵轴单位使用控件的 `unit`。读写值使用纵坐标整数数组。`monotonic` 可指定 `increasing` 或 `decreasing`。`maximumControl` 引用同型号的数值范围控件。提交曲线前宿主独立读取该值。
- `color` 使用小写 `#rrggbb` 字符串。`palette` 使用相同格式的数组，通过 `minColors`、`maxColors` 限定 1–16 色。
- `action` 只接收一次性写入，值为 `null`。型号至少有一个可读控件。动作本身不提供读回。
- `readings` 小组件组合多个只读控件。`icons` 以控件 ID 或 `*` 为键。范围、档位和选项卡的 `headerSwitch` 可引用同型号的布尔控件。Hero 的 `summary` 根据控件 ID 显示实时读数。从客户端 0.1.6 起，`headerSwitch` 也可使用开关 ID 数组，根据当前模式显示能读取状态的开关。`availableOptionsOnly` 可将选项限制为设备实际报告的项目。`readingSummary` 在客户端 0.1.6 起显示最多四项横向读数，使用 `title` 设置卡片标题，可用 `headerReading` 引用独立的型号读数。

## 动态边界

数值控件可使用 `minimumControl` 和 `maximumControl` 引用同一型号的数值读数，供滑块与步进器共用。边界沿用原声明的区间和步长。缺少边界时暂不可编辑。宿主在提交设备写入前独立读取边界，并拒绝越界或无法确认的操作。`curve.maximumControl` 同样支持数值读数。

## 系统设备与局域网

`devices[].system` 使用 `models` 匹配型号，或使用 `match` 匹配一组同时成立的条件，包含 `familyPrefix`、`versionPrefix`、`modelPrefix`、`boardManufacturer`、`boardProductPrefix`、`gpu` 和 `requiredWmiClasses`。省略整机厂商时，每组条件都要包含主板、显卡或必需 WMI 类。

从客户端 0.1.6 起，系统设备视图可用 `systemProductName: true` 显示 Windows 报告的产品型号。`match` 最多支持 96 组条件。同一控件的 WMI 或 IOCTL 读通道可用 `preflight: true` 声明写入前的只读能力查询。`fallbackOnUnavailable: true` 允许适配器在只读通道不可用时收到 `null` 并测试备用读通道。写入拒绝和传输中断继续透传。ROOT WMI 的 `readWmiInteger` 可用 `filter: {property, equals}` 读取匹配条件的唯一行。

客户端 0.1.6 起，使用 `image` 的视图可同时声明 `artworkSize: "wide"`。中号和大号卡片与产品页头会给横向设备图更多空间，图片保留原始比例。

从客户端 0.1.6 起，区间控件可声明 `liveRange: true`。适配器使用 `rangeValue` 返回当前值、最小值、最大值和步长。声明的单个 `ranges` 仍限定允许范围。提交前客户端会独立读取实时范围。组件项的 `requiresReading` 可在读数暂不可用时隐藏该控件。

从客户端 0.1.6 起，`wmiMethod.outputs` 可绑定同一次查询的多个返回字段。`requiresAc` 要求该写入处于外接电源状态，可与供电和固件条件一起使用。

`system.channels` 声明绑定的控件、能力和操作阶段，用同名 `system.operations` 声明操作。WMI 查询接收固定属性名。`ROOT\WMI` 方法需要匹配宿主审核的机型和操作。宿主和 Broker 校验包、参数和联锁，写入需要设备卡片授权。`bytes` 接收定长字节数组。离线夹具使用 `ioctl` 模拟传输，真实设备通道仅提供已接入的 WMI、显示和 GPU 操作。

GPU 规则使用 `gpuIndex`，默认 `0`，按厂商及完整 PCI 地址稳定排序。已有的 `pci` 规则也支持可选 `domain`。两种字段互斥。Broker 按实际显卡身份重新核验，设备变化后重新授权。功耗支持 NVIDIA 的 `powerLimitWatts` 与 AMD 的 `powerOffsetPercent`。风扇通过 `gpuFan` 绑定 `fanMode`（自动为 0，手动为 1）和 `fanTargetPercent`。读数、实际转速与目标值分开。写入取决于驱动报告的能力、温度和可恢复性。Plugin API v3 硬件控制契约见 [Plugin API v3 架构方案](../../../PLUGIN_V3_ARCHITECTURE_PLAN.md)。

`devices[].localHttp` 引用一个默认值为空的文本设置。用户填写完整的私有 IPv4 或 IPv6 ULA 设备地址后出现标准卡片。每条通道固定一个相对路径，读操作使用 GET，写操作使用 POST 和 JSON 对象。每个请求和响应最多 2048 字节。重定向、回环、链路本地地址和自动代理均不适用于该传输。更新或回退后须重新绑定设备地址。

`devices[].serial` 按 USB VID/PID 选择端口并固定波特率。通道声明读写方向、帧长度和可选前缀。所有帧最多 1024 字节。Windows 重新打开串口时核对 USB 身份。

后台周期为 500 至 60000 毫秒。一个型号最多 128 个控件。`tick` 支持范围、开关、枚举、单色和多色目标。宿主独立读回写入结果，手动接管、设备解绑或系统挂起取消闭环。

## 主机遥测

以下控件需要在 `extensions.permissions` 声明 `hostTelemetry`。`metric` 和 `hostInfo` 仅用于 `reading` 控件且互斥。`hostInfo` 使用文本，省略 `unit` 和 `localDefault`。

| 单位 | 指标 |
| --- | --- |
| °C | `cpuTemperature`、`gpuTemperature`、`gpuHotspotTemperature`、`diskTemperature` |
| % | `cpuUtilization`、`gpuUtilization`、`memoryUtilization`、`gpuFanSpeed` |
| W | `cpuPower`、`gpuPower` |
| MHz | `cpuFrequency`、`gpuFrequency` |
| RPM | `cpuFanSpeed`、`systemFanSpeed`、`gpuFanRpm` |

`hostInfo` 可取 `cpuName`、`cpuSpecs`、`motherboardName`、`biosVersion`、`memorySummary`、`gpuSummary`、`storageSummary`、`osVersion`、`batterySummary`。宿主省略无法验证的字段。

对已验证的联想双风扇接口，宿主将 Fan1 映射为 `cpuFanSpeed`、Fan2 映射为 `systemFanSpeed`。单风扇使用 `cpuFanSpeed`。该映射用于稳定展示，连体散热模组可能同时为 CPU 和 GPU 散热。

支持华硕风扇状态接口的机型可通过 OEM WMI 读取 CPU 风扇和第二路机身风扇。返回状态缺少传感器存在标记时，该路读数不可用。
