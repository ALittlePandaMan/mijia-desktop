# WebAssembly 适配器接口

## 清单与边界

API v2 插件的 ZIP 根目录包含 `manifest.json` 与 `adapter.wasm`。压缩包最多 5 MiB，解压后的清单和适配器各自最多 1 MiB。设备绑定数最多 192。清单使用 `pluginApi: 2`，版本和宿主兼容范围使用 SemVer。设备、控件及插件 ID 使用小写字母、数字、点或短横线，最多 64 个字符，首字符为字母或数字。升级时保持 ID 稳定。Windows 设备匹配支持 USB-IF 已分配的外设用途页和厂商自定义页。非厂商页属于受限集合。

设备选择由宿主按 VID、PID、Usage Page 和 Usage 精确匹配。报文长度包括开头 ID 字节。发送项可声明 ID 之后的固定前缀，建议把权限缩到实际使用的命令。宿主验证方向、ID、长度、前缀和所属操作。Windows 还检查该方向的报告 ID 是否出现在匹配集合的 HID 描述符中。授权限定所选 HID 集合和已声明报文。

正式版 0.1.4 起支持 API v2。根据插件使用的功能和实际通过校验的客户端，填写 `host` 版本范围。

- `interfaces[].productName` 可声明精确 Windows HID 产品名，按 ASCII 不区分大小写。共用 VID/PID 的设备可通过产品名称或身份查询区分。
- 标准键鼠输入集合被拦截，包括 `0001:0002`、`0001:0006`、`0001:0007` 以及键盘用途页 `0007`。非标准键鼠集合可以使用 `usage: 0`。普通报告可以省略 `prefix`，设备识别探测中的发送报告仍需非空前缀。输入、输出和特征报告按设备实际描述符核对。 [USB-IF HID Usage Tables](https://www.usb.org/sites/default/files/hut1_7.pdf)
- `deviceType` 支持 `mouse`、`keyboard`、`controller`、`audio`、`keypad`、`ups` 和 `other`。`connection` 支持 `usb`、`receiver` 和 `bluetooth`。宿主对 `bluetoothNames` 声明且已验证的配对设备提供连接状态和可读取的电量。

- 共用同一选择器的型号在 `devices[].probe` 中引用同一个 `probes[].id`。每组独立声明 `reports`，仅使用 `read` 操作，查询发送项须带固定命令前缀。宿主在已启用插件的匹配集合上调用 `modelId=<probe id>`、`controlId=identify`。适配器读取身份后返回清单中的型号 ID。明确未知型号可返回 `unknown`。无有效回复时返回 `unavailable`。成功匹配后，单个控件请求仍按对应型号的报文权限执行。写入前再次核对实际型号。
- 共享报文用顶层 `reportProfiles` 定义报文列表。型号用 `reportProfile` 引用其中一个列表，或直接声明 `reports`。宿主展开列表后按型号校验。身份查询权限独立，不从该列表继承。

`range` 的区间按下限递增且互不重叠，端点须落在区间步长上。读回可以返回受型号限制的下拉选项。读数为整数、布尔值或短文字，单位使用 `unit`。

### BLE GATT

添加权限 `bleGatt`，在设备的 `bleGatt` 声明 `serviceUuid` 和 `channels`。`name` 按 ASCII 不区分大小写精确匹配已发现的设备名称。`pairedOnly` 限定已配对设备。UUID 使用小写的 36 字符格式。标准 HID over GATT 服务及其输入特征被拦截。

每个通道声明 `id`、`characteristicUuid`、`direction`、`maxLength`、`operations` 和可选的 `prefix`。方向支持 `read`、`writeWithResponse`、`writeWithoutResponse` 和 `notify`。报文最多 512 字节。通道可用 `serviceUuid` 覆盖设备默认服务，写入前缀可省略。查询发送可属于 `read`，真实设置使用仅属于 `write` 的写入通道。

Rust 适配器用 `Transcript::gatt(channel, data, after_write)` 请求已声明通道。读取和订阅使用空字节数组。`after_write` 可要求通知在本次事务内发送后抵达，通常用于等待查询回复。周期通知读取可复用 3 秒内匹配的最新帧。查询回复只消费发送后收到的匹配帧。设备切换、禁用和空闲超时会释放宿主连接。

## WASM 请求与响应

使用 `wasm32-unknown-unknown`。插件模块导出线性内存 `memory`、`plugin_buffer_v1() -> i32` 和 `plugin_step_v1(inputLength: i32) -> i32`。第一个函数提供 32768 字节缓冲区偏移。宿主写入 UTF-8 JSON，第二个函数用响应重写同一缓冲区，并返回字节数。模板 SDK 已实现这个边界。运行时无导入能力或自动启动函数。每次宿主操作有独立实例，使用 8 MiB 内存限制、每步 100 万指令燃料、最多 64 个报文交换和 8 秒事务期限。协议依赖应设计成有界过程。

输入是 `{modelId, controlId, operation, value, replies, sequenceSeed}`。操作为 `read` 或 `write`，读取的 `value` 是 `null`。支持该字段的 Windows 宿主还会传入可选的 `hidProductId`。它来自已核对的 HID 集合，可用于区分同一鼠标连接的不同接收器。`replies` 包含此前每一步的响应，发送完成以空数组记账，读取结果包含 ID 字节。

- `{"type":"exchange","direction":"output","id":7,"length":3,"data":[7,1,2]}` 请求发送。方向也可用 `setFeature`。声明必须涵盖这个方向和操作。
- `{"type":"exchange","direction":"input","id":7,"length":3,"data":[]}` 请求读取。方向也可用 `getFeature`。
- `{"type":"value","value":500,"options":[500,1000]}` 返回读取结果。宿主要求该操作已收到至少一个匹配的 HID 报告、GATT 读值或 GATT 通知。`options` 是可省略的已验证可写枚举子集，适合按读取到的设备配置调整可选回报率等控件。空数组表示当前没有可写选项。省略则使用清单选项。当前读值仍须是清单中声明过的值。
- `{"type":"submitted"}` 表示提交边界。宿主要求已经发送至少一个仅声明为写操作的报文。状态确认由宿主发起新的 `read`。
- `{"type":"unavailable"}` 表示型号、配置或报文无法确认。适配器在当前事务结束并释放设备。

每步可从头重算请求及消费 `replies`，返回首个尚未完成的动作。实机写入只由显式操作触发。插件界面由宿主渲染，适配器处理的是协议与数据。

### 按设备配置确认写入

配置可切换的适配器可以返回 `scopedSubmitted`，并在独立回读时返回带相同 `scope` 的 `scopedValue`。标识格式与插件 ID 相同，最多 64 个字符。用活动配置、连接方式或挡位等读到的明确字段构造标识。宿主将其和当前设备、控件及操作版本绑定。无需绑定配置的操作可以用 `submitted` 与 `value`。

## 发布

打包命令和维护流程统一在 [开发指南](../../../PLUGIN_DEVELOPMENT.md#3-离线测试并生成-zip) 和 [发布与商店收录](../../../PLUGIN_PUBLISHING.md)。

## 主机指标和后台周期

Windows 宿主通过 `hostTelemetry` 提供可选主机指标。只读控件用 `metric` 绑定数值，`tick.metrics` 请求相同名称。快照随指标分别标注 `source`，缺少可确认的传感器时省略该样本。API v2 的 32 KB 缓冲区和请求结构沿用现有契约。`hostInfo` 直接产生宿主格式化的只读文本，可作为普通 `reads` 值传入 `tick`。[完整字段](extensions-v2.md#主机遥测)

用户打开自动调节后，宿主按 `intervalMs` 调用适配器可选导出 `plugin_tick_v2(length) -> length`。请求包含 `modelId`、`readings` 与 `telemetry`。传感器样本包括数值、单位、来源和采样时间。宿主持续采集活动任务声明的指标，并传入当前可用的新鲜样本。首轮可能只包含部分指标或没有指标，适配器可根据已有样本选择安全回退或返回 `null`。

Rust SDK 可用 `export_tick!`。返回 `null` 表示暂无调整，返回 `{ "controlId": "target", "value": 2300 }` 表示调整目标。目标须在 `writes` 中声明。`guard` 校验已读取的硬件状态，`stopOn` 指定手动接管的控件。`keepAliveMs` 只允许重新发送已经独立读回确认的幂等目标。失去连接、禁用或退出会停止任务。系统休眠中止当前轮次，唤醒后宿主在设备与权限复核通过时用新鲜样本恢复仍启用的任务。已撤销的硬件授权需由用户重新取得。

## 配置驱动的设备动作

`localDefault` 将控件声明为设备本地配置。动作的 `configuration` 只列出本次操作所需的配置 ID。Rust `ConfiguredRequest` 可以通过 `export_adapter!(adapt, dispatch_configured)` 接收这些值。宿主只交付已验证的本机配置。普通事务最多交换 64 次，含声明配置的 GATT 动作最多 80 次，仍受 8 秒和沙箱燃料限制。


一个设备可保留 `tick` 的默认任务，并在 `ticks` 中声明独立命名的任务。`plugin_tick_v2` 通过 `taskId` 区分请求。任务共用设备写入队列。`afterControl` 将开关放在指定控件之后。`replyOnly` 适用于只靠写后 GATT 通知确认的内部控制。宿主记录回执用于去重，界面读数仍由设备读取。此类任务不能声明补发间隔，写入超时后停止而不重发。

## 串口和局域网交换

`serialExchange` 和 `localHttpExchange` 都使用 `channel` 与 `data`。读取时传入空字节数组。宿主将串口帧或 HTTP 响应正文追加到 `replies`。串口发送使用固定长度的原始帧。局域网发送使用 UTF-8 JSON 对象，目标地址由用户在插件设置中绑定。设备写入确认需要独立读取。
