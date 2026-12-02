# v1 宿主接口

## 清单与边界

ZIP 根目录包含 `manifest.json` 与 `adapter.wasm`。压缩包最多 5 MiB，解压后的清单和适配器各自最多 1 MiB。设备绑定数最多 192。清单使用 `pluginApi: 1`，版本和宿主兼容范围使用 SemVer。设备、控件及插件 ID 使用小写字母、数字、点或短横线，最多 64 个字符，首字符为字母或数字。升级时保持 ID 稳定。当前宿主支持 Windows 上的厂商 HID Usage Page（FF00–FFFF）。

设备选择由宿主按 VID、PID、Usage Page 和 Usage 精确匹配。报文长度包括开头 ID 字节。发送项可声明 ID 之后的固定前缀，建议把权限缩到实际使用的命令。宿主验证方向、ID、长度、前缀和所属操作。Windows 还检查该方向的报告 ID 是否出现在匹配集合的 HID 描述符中。授权限定所选 HID 集合和已声明报文。

正式版 0.1.3 起提供插件宿主，支持身份查询和共享报文。发布到正式版商店的插件将 `host` 下限设为 0.1.3 或更新。

- `interfaces[].productName` 可声明精确 Windows HID 产品名，按 ASCII 不区分大小写。对 OEM 共用 VID/PID 的设备，应结合产品名及有效身份回复。宿主仅对列入原生清单的 GLW 专用配置集合接受 `0001:0000`，并核对 ID 0、65 字节方向和命令前缀。
- `devices[].deviceType` 可声明 `mouse` 或 `keyboard`，`connection` 可为 `usb` 或 `receiver`。厂商明确列出的蓝牙配对名放在 `bluetoothNames`，同一插件中每个名称只归属一个设备型号。蓝牙接口由 Windows 宿主提供连接状态和可取得的电量，不调用适配器或透传 GATT。

- 共用同一选择器的型号在 `devices[].probe` 中引用同一个 `probes[].id`。每组独立声明 `reports`，仅使用 `read` 操作，查询发送项须带固定命令前缀。宿主在已启用插件的匹配集合上调用 `modelId=<probe id>`、`controlId=identify`。适配器读取身份后返回清单中的型号 ID。明确未知型号可返回 `unknown`。无有效回复时返回 `unavailable`。成功匹配后，单个控件请求仍按对应型号的报文权限执行。写入前再次核对实际型号。
- 共享报文用顶层 `reportProfiles` 定义报文列表。型号用 `reportProfile` 引用其中一个列表，或直接声明 `reports`。宿主展开列表后按型号校验。身份查询权限独立，不从该列表继承。

`range` 的区间按下限递增且互不重叠，端点须落在区间步长上。读回可以返回受型号限制的下拉选项。读数为整数、布尔值或短文字，单位使用 `unit`。

## WASM 请求与响应

使用 `wasm32-unknown-unknown`。插件模块导出线性内存 `memory`、`plugin_buffer_v1() -> i32` 和 `plugin_step_v1(inputLength: i32) -> i32`。第一个函数提供 32768 字节缓冲区偏移。宿主写入 UTF-8 JSON，第二个函数用响应重写同一缓冲区，并返回字节数。模板 SDK 已实现这个边界。运行时无导入能力或自动启动函数。每次宿主操作有独立实例，使用 8 MiB 内存限制、每步 100 万指令燃料、最多 64 个报文交换和 8 秒事务期限。协议依赖应设计成有界过程。

输入是 `{modelId, controlId, operation, value, replies}`。操作为 `read` 或 `write`，读取的 `value` 是 `null`。支持该字段的 Windows 宿主还会传入可选的 `hidProductId`。它来自已核对的 HID 集合，可用于区分同一鼠标连接的不同接收器。`replies` 包含此前每一步的响应，发送完成以空数组记账，读取结果包含 ID 字节。

- `{"type":"exchange","direction":"output","id":7,"length":3,"data":[7,1,2]}` 请求发送。方向也可用 `setFeature`。声明必须涵盖这个方向和操作。
- `{"type":"exchange","direction":"input","id":7,"length":3,"data":[]}` 请求读取。方向也可用 `getFeature`。
- `{"type":"value","value":500,"options":[500,1000]}` 返回读取结果。宿主要求该操作已收到至少一个匹配的 HID 报告。`options` 是可省略的已验证可写枚举子集，适合按读取到的设备配置调整可选回报率等控件。当前读值在宿主清单中的有效性独立于这组可写选项。
- `{"type":"submitted"}` 表示提交边界。宿主要求已经发送至少一个仅声明为写操作的报文。状态确认由宿主发起新的 `read`。
- `{"type":"unavailable"}` 表示型号、配置或报文无法确认。适配器在当前事务结束并释放设备。

每步可从头重算请求及消费 `replies`，返回首个尚未完成的动作。实机写入只由显式操作触发。插件界面由宿主渲染，适配器处理的是协议与数据。

### 按设备配置确认写入

配置可切换的适配器可以返回 `scopedSubmitted`，并在独立回读时返回带相同 `scope` 的 `scopedValue`。标识格式与插件 ID 相同，最多 64 个字符。用活动配置、连接方式或挡位等读到的明确字段构造标识。宿主将其和当前设备、控件及操作版本绑定。旧插件继续使用 `submitted` 与 `value`。声明新结果类型的插件要求宿主 0.1.3 或更新。

## 发布

打包命令和维护流程统一在 [开发指南](../../../PLUGIN_DEVELOPMENT.md#3-离线测试并生成-zip) 和 [发布与商店收录](../../../PLUGIN_PUBLISHING.md)。
