# Manifest API v2

宿主以 ZIP 中的 `manifest.json` 生成插件详情。采用 `pluginApi: 2`，保留稳定的插件 ID、SemVer、宿主兼容范围与 `adapter.wasm`。配置或操作插件可以省略 devices。完整示例见 `plugins/example-tool` 和 `plugins/mchose-hub`。

| extensions 字段 | 声明与行为 |
| --- | --- |
| settings | 每项填写 id、label、kind。toggle、text 填 default，number 再填 min、max、step，choice 再填 options。secret 使用独立系统凭据条目，前端仅获得是否已设置。 |
| actions | 每项填写 id、label、kind。local 接收 action 和 settings，返回有限长度文本、数字、布尔值或 null。http 填固定 HTTPS URL 与 GET 或 POST，可用 bearer 引用已声明的 secret。 |
| permissions | 设备需要 hid，已验证的蓝牙状态需要 bluetoothStatus。网络操作需要 https。 |
| views | 按型号 ID 声明 summary、readiness、connection 与对应的 online 值、battery、image 和 sections。section.items 按顺序引用真实控件，遗漏的控件使用通用渲染。 |
| rules | 在具体型号视图内，以从属控件 ID 为键，填写 source 与 allowed。scoped 为 true 时，各源值分开保存读数。作用域的源控件直接提供已确认值。 |
| icon 与 image | 使用包内 assets/ 下的小写 PNG 或 WebP 路径。每个成员最多 1 MiB，每张图的宽和高各不超过 2048 像素，整个 ZIP 最多 5 MiB。 |

## 控件布局

| `kind` | 控件及补充字段 |
| --- | --- |
| `control` | 单个控件。按 `reading`、`switch`、`enum` 或 `range` 渲染。 |
| `range`、`brightness`、`discrete` | 单个范围或枚举。可填 `minimum`、显示用的 `scale` 和 `suffix`。 |
| `choices` | 单个枚举。用 `icons` 将枚举数值或通配符 `*` 绑定到 [宿主支持的图标](../../../../plugins/contract/data/widget-icons.json)，用 `omit` 隐藏指定选项。 |
| `rate` | 单个枚举。使用设备返回的选项子集，按声明值的相对顺序绘制强度。 |
| `stepper` | 单个范围。默认每次前进一个支持的值，可用 `quickStep` 指定步幅。 |
| `stages` | 绑定 `stages.active` 枚举。挡位值从 1 对应到 `slots`；`value` 和各槽位是范围控件。可调数量和删除分别绑定范围控件 `count` 和 `remove`。 |
| `sleep` | 单个范围或枚举，或在后面附加一个开关。可选 `minimum`、`scale`、`suffix` 和 `offLabel`。 |
| `switches`、`hidden` | 前者显示一组开关，后者省略指定控件。 |

每个控件只能在同一视图的布局中出现一次。连接绑定的 `online` 值必须与控件类型和值域一致。电量显示 0–100 的数值，电量和连接的绑定都可省略。

插件操作使用插件自己的配置和数据。HTTPS 操作使用独立客户端和已解析的公共 IPv4 地址，禁止重定向。携带凭据的调用只返回 HTTP 状态码。普通请求最多返回 2048 字节的 UTF-8 文本。

使用 SDK 的 `export_adapter!(handler, dispatch_tool)` 处理本地操作。导出符号为 `plugin_buffer_v1` 和 `plugin_step_v1`。每次操作有独立内存、燃料与消息大小上限。插件升级或回退后需重新启用。同源升级仅在发布来源可验证、权限未扩大且凭据的 HTTPS 请求范围未增加时保留同名密钥。普通配置按当前字段的类型和范围读取。

商店收录提交到独立目录。受限 HID 插件可通过本地上传调试。先阅读风险提示，再输入插件 ID。通过商店、GitHub 链接或更新流程安装时，目录维护者需审核具体包的选择器和报文，并将其 ZIP 摘要加入 `reviewedHidDigests`。
