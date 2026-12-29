# 插件详情页与卡片规范（Plugin API v3）

Plugin API v3 采用**声明式原生积木引擎**：插件在 `renderDetail(deviceId)` 中返回标准 `BlockNode[]` 积木树（推荐使用 [packages/plugin-sdk/blocks.ts](../packages/plugin-sdk/blocks.ts) 的 Builder 构造），由宿主 [src/ui/plugin-blocks.ts](../src/ui/plugin-blocks.ts) 复用 `src/ui-kit` 原生组件统一渲染，确保浅色/深色主题、MiSans 字体阶梯、间距圆角与键盘焦点和米家内置设备保持一致。

## 1. 首页与桌面卡片绑定

在 `ctx.devices.register(...)` 的 `card` 字段声明轻量卡片模板（首页网格与桌面固定卡片共享同一份定义）：

- `subtitle`：使用 `CardTextPart[]`（文本片段或 `{ prop, prefix?, suffix?, fallback?, decimals? }`）直接绑定已确认属性；枚举属性自动显示 `enumValues[].label`，布尔值默认显示 `开` / `关`，数字 `0` 与缺失值 `—` 严格区分。
- `artwork`：指向插件包内 `assets/` 下的位图路径（PNG/WebP/JPEG，禁 SVG），宿主经 `plugin-asset://` 安全协议加载并在热重载时自动附带 `?v=<reloadEpoch>` 破缓存。
- `shortcut`：配置快捷开关按钮绑定的 `action` 与投影状态属性 `activeProp`（或使用默认开关）。
- `largePresentation`（可选）：声明大卡片滑块（支持固定 `min`/`max` 或通过 `minProp`/`maxProp` 动态绑定供电上限等设备属性）。

> 首页卡片与桌面固定卡片均由 `ctx.devices.publishState(deviceId, payload)` 原子派生，宿主按 10Hz 尾沿合并推送单调递增的 `PluginCardDelta(revision)`，并在窗口休眠唤醒或 revision 断档时自动全量重同步。

## 2. 详情页 22 种原生积木

插件在 `renderDetail(deviceId)` 返回 `BlockNode[]`；用户点击或拖动控件时，宿主回调插件的 `onBlockAction({ deviceId, blockId, action, value })`。

| 分类 | 积木 `type` | 常见用途与关键特性 |
| --- | --- | --- |
| **页头与分组** | `header` | 详情页产品图与状态页头（支持 `artwork`、`subtitle`、`deviceStatus`、`metrics` 居中指标、`status` 行内读数与图标、右上角快捷动作） |
| | `section` | 带标题的分组容器，支持折叠与嵌套子积木 |
| | `reading-row` / `reading-grid` / `kv-list` | 被动只读指标展示（两行/网格/键值列表），无悬停态与 Tab 焦点，严格区分 `0` 与 `—` |
| **标准设备控件** | `power` | 独立大圆电源按钮卡片 |
| | `toggle` | 内联开关行（支持副标题与禁用态） |
| | `mode` | 模式/挡位/功能选择卡（自动沿用 `RGB (85, 142, 255)` 选中高亮，支持图标与多列） |
| | `segmented` | 分段胶囊页签（如模式切换、灯效 Tab） |
| | `slider` | 连续或分挡滑块（支持 `discrete` 蓝色分挡轨道、`valueLabels` 离散刻度标签与 `footerSwitch` 底栏内联开关） |
| | `stepper` | 步进调节卡（支持圆形档位按钮与 `±` 精细调节，如鼠标 DPI 或目标温度） |
| | `dropdown` | 宿主原生下拉选择行 |
| | `button` / `button-group` | 单个或成对胶囊操作按钮（支持 `primary` / `danger` 语义） |
| | `color-swatch` | 单色或多色 RGB 色板（可选自定义取色器与标签） |
| | `curve` | 温控/风扇多点折线卡片；支持可拖拽编辑或 `readonly: true` 只读曲线展示（含鼠标悬停/指针查看对应点数值） |
| **高级通用积木** | `chart` | 折线/柱状数据图表 |
| | `wizard` | 多步引导流程（内置离线 ISO/IEC 18004 二维码画布，用于扫码配对或引导配置） |
| | `checklist` | 支持搜索过滤、分组勾选与批量提交脏态保护的列表 |
| | `file-picker` | 宿主托管系统文件选择框（仅向插件返回只读 `FileHandle` 与文件名，绝不暴露磁盘绝对路径） |
| | `banner` / `progress` | 状态提示横幅（如硬件总线争用、看门狗已回滚）与进度条 |

## 3. 交互与视觉约束（与主程序一致）

1. **就地 Diff 与手势防覆写**：宿主按 `(blockId, type)` 稳定复用 DOM 节点，请为每个积木提供稳定的 `blockId`。用户正在拖动滑块、编辑曲线点或勾选批量清单时，后台遥测推送不会打断或覆写当前交互态。
2. **静默回滚与无悬停提示**：禁止在积木文案或菜单中塞入说明性悬停提示（宿主不渲染 `title` 提示）；设备控制失败时静默回滚到已确认状态，不在卡片或详情里弹出成功/失败提示语。
3. **非阻塞打开**：`renderDetail(deviceId)` 应立即基于内存缓存返回最新积木树，避免在 `renderDetail` 内阻塞等待慢速蓝牙/HID 轮询，以免打开详情页出现卡顿。

更多类型定义见 [packages/plugin-sdk/index.d.ts](../packages/plugin-sdk/index.d.ts)，整体开发与调试流程见 [插件开发指南](PLUGIN_DEVELOPMENT.md)。
