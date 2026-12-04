# Manifest API v2

宿主以 ZIP 中的 `manifest.json` 生成插件详情。采用 `pluginApi: 2`，保留稳定的插件 ID、SemVer、宿主兼容范围与 `adapter.wasm`。配置或操作插件可以省略 devices。完整示例见 `plugins/example-tool` 和 `plugins/mchose-hub`。

| extensions 字段 | 声明与行为 |
| --- | --- |
| settings | 每项填写 id、label、kind。toggle、text 填 default，number 再填 min、max、step，choice 再填 options。secret 使用独立系统凭据条目，前端仅获得是否已设置。 |
| actions | 每项填写 id、label、kind。local 接收 action 和 settings，返回有限长度文本、数字、布尔值或 null。http 填固定 HTTPS URL 与 GET 或 POST，可用 bearer 引用已声明的 secret。 |
| permissions | 设备需要 hid，已验证的蓝牙状态需要 bluetoothStatus。网络操作需要 https，用户选定设备的读写分别需要 homeRead 和 homeWrite。 |
| views | 按型号 ID 声明 summary、readiness、connection 与对应的 online 值、battery、image 和 sections。section.items 按顺序引用真实控件，遗漏的控件使用通用渲染。 |
| rules | 在具体型号视图内，以从属控件 ID 为键，填写 source 与 allowed。scoped 为 true 时，各源值分开保存读数。 |
| icon 与 image | 使用包内 assets/ 下的小写 PNG 或 WebP 路径。每个成员最多 1 MiB，每张图的宽和高各不超过 2048 像素，整个 ZIP 最多 5 MiB。 |

家庭操作在插件页面上由用户选择设备、控件并点击运行。homeWrite 的 value 在清单里声明。宿主重新核对当前家庭、目录 generation、模板、控件及字段绑定，提交沿用设备控制队列。插件代码无法取得原始云会话。HTTPS 操作使用独立客户端和已解析的公共 IPv4 地址，禁止重定向。携带凭据的调用只返回 HTTP 状态码。普通请求最多返回 2048 字节的 UTF-8 文本。

WASM 仍使用 v1 的两个导出函数，使用 SDK 的 export_adapter!(handler,dispatch_tool) 处理本地工具调用。每次操作有独立内存、燃料与消息大小上限。插件升级或回退后需重新启用，密钥需重新填写。普通配置按当前字段的类型和范围读取。

商店收录提交到独立目录。受限 HID 访问需审核具体包的 VID/PID、集合、报文方向、长度与前缀，并将已复核 ZIP 的摘要加入 reviewedHidDigests。下载地址、名称或自称的权限均不能授予这项访问。
