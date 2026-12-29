# 插件详情页与卡片规范（Plugin API v3）

Plugin API v3 采用**声明式原生积木引擎**：插件在 `renderDetail(deviceId)` 中返回标准 `BlockNode[]` 积木树（推荐使用 `@mijia-desktop/plugin-sdk/blocks` / [packages/plugin-sdk/blocks.js](../packages/plugin-sdk/blocks.js) 的零依赖 Builder 构造），由宿主 [src/ui/plugin-blocks.ts](../src/ui/plugin-blocks.ts) 复用 `src/ui-kit` 原生组件统一渲染，确保浅色/深色主题、MiSans 字体阶梯、间距圆角与键盘焦点和米家内置设备保持一致。

---

## 1. 首页与桌面卡片绑定（`card: CardTemplateBinding`）

在 `ctx.devices.register(...)` 的 `card` 字段声明轻量卡片模板（首页网格与桌面固定卡片共享同一份定义）：

```ts
card: {
  artwork: 'assets/device.webp',          // 可选：assets/ 下 PNG / WebP / JPEG，禁 SVG
  connectionProp: 'online',               // 可选：布尔连接态属性
  subtitle: [                             // 必填：CardTextPart[]
    { literal: '已连接' },
    { prop: 'actualRpm', suffix: ' rpm' },
    { prop: 'tempC', suffix: '°C', decimals: 1, fallback: '—' },
  ],
  activeProp: 'power',                    // 可选：控制卡片激活背景与快捷按钮选中态（声明在 card 顶层）
  shortcut: {                             // 可选：右上角快捷按钮；无软开关的外设建议省略
    kind: 'power',                        // 必填：'power' | 'action'
    prop: 'power',                        // 可选：关联属性名
    action: 'toggle',                     // 可选：点击触发的 onCardAction 名称（缺省回退 prop）
    icon: 'power',                        // 可选：宿主图标名（见 widget-icons.json，缺省 'power'）
  },
  largePresentation: {                    // 可选：大卡片滑块或读数布局
    kind: 'slider',                       // 'slider' | 'stepper' | 'brightness' | 'curtain' | 'readings'
    prop: 'targetRpm',
    action: 'setTargetRpm',
    label: '目标转速',
    unit: ' rpm',
    min: 1300,
    max: 4000,
    minProp: 'minCap',                    // 可选：动态下限属性名
    maxProp: 'supplyCap',                 // 可选：动态上限属性名（如 5V/9V/20V 供电上限）
    step: 50,
    readingProps: ['cpuTemp', 'gpuTemp'], // 仅 kind === 'readings' 时使用
  },
}
```

关键规则：

- **副标题求值真源在 Rust 宿主**：`enum` 属性自动映射 `enumValues[].label`，`boolean` 属性默认输出 `开` / `关`，`number` 按 `decimals`（0–6）四舍五入，数值 `0` 与缺失值 `—` 严格区分。
- **卡片状态由 `ctx.devices.publishState(deviceId, payload)` 原子派生**：`payload` 仅包含 `{ connection?, properties?, cardOverride?: { name?, artwork?, subtitle?, active? } }`；激活态通过 `card.activeProp` 派生或通过 `cardOverride.active` 显式覆盖。
- **位图资产**：`artwork` 仅允许 `assets/` 下的 PNG / WebP / JPEG（单文件 ≤ 2 MiB，禁 `.svg`），宿主经 `plugin-asset://` 协议按 `reloadEpoch` 自动破缓存。

---

## 2. 详情页全部 23 种原生积木（与 `BlockNode` 1:1 对齐）

插件在 `renderDetail(deviceId)` 返回扁平 `BlockNode[]` 数组；所有 23 种积木精确对应 [packages/plugin-sdk/index.d.ts](../packages/plugin-sdk/index.d.ts) 与 `src-tauri/src/plugin_v3/protocol.rs`：

| 分类 | 积木 `type` | `blocks.*` Builder | 用途与关键字段 |
| --- | --- | --- | --- |
| **页头与分组** | `header` | `blocks.header` | 详情页产品页头：`title`、`subtitle?`、`artwork?`、`badge?`、`connection?: { label, online, transport? }`、`metrics?: { label, value }[]`、`status?: { label, value, icon? }[]`。首项包含 `artwork`/`connection`/`metrics`/`status` 时自动升级为原生 Hero / `product-panel` 布局，绝不重复显示主标题。 |
| | `section` | `blocks.section` | 扁平分区标题（渲染为 `<h3 class="device-section-title">`）：仅含 `{ type: 'section', blockId, title }`，无嵌套子节点、不支持折叠。 |
| | `readings` | `blocks.readings` | 被动只读读数卡：`title?`、`items: { id, label, value, unit?, icon? }[]`；超过 3 项自动按 3 列换行防横向裁切，无悬停态与 Tab 焦点，严格区分 `0` 与 `—`。 |
| **电源与开关** | `power-card` | `blocks.powerCard` | 独立大圆电源按钮卡：`label`、`prop?`、`on: boolean`、`disabled?`、`action?`。 |
| | `switches` | `blocks.switches` | 多行内联开关卡：`title?`、`items: { id, label, prop?, checked, disabled?, action? }[]`；无 `title` 时自动使用原生 `.peripheral-switch-card` 细分割线样式。 |
| **模式与选择** | `mode-card` | `blocks.modeCard` | 档位/模式选择卡：`title`、`subtitle?`、`prop?`、`selected`、`options: { value, label, icon?, disabled? }[]`、`variant?: 'icons' | 'segments'`（6 选项自动 6 格布局）、可选标题栏右侧 `headerSwitch?: { id, label, checked, disabled?, action }`、`disabled?`、`action?`。图标白名单见 [widget-icons.json](../packages/plugin-sdk/widget-icons.json)。 |
| | `segmented` | `blocks.segmented` | 分段胶囊页签：`title?`、`prop?`、`selected: string`、`options: { value, label }[]`、`disabled?`、`action?`。 |
| | `dropdown` | `blocks.dropdown` | 宿主原生下拉选择器：`title`、`prop?`、`selected: string | null`、`options: { value, label }[]`、`disabled?`、`action?`。 |
| **连续调节与曲线** | `slider` | `blocks.slider` | 通用滑块卡：`title`、`prop?`、`value: number | null`、`min`、`max`、`step`、`unit?`、`decimals?`、`discrete?`（分挡蓝轨）、`valueLabels?`（离散刻度文案）、`footerSwitch?`（底栏内联开关）、`disabled?`、`action?`。 |
| | `brightness` | `blocks.brightness` | 太阳图标填充亮度条：`title`、`prop?`、`value: number | null`、`min`、`max`、`step`、`disabled?`、`action?`（固定单位 `%`）。 |
| | `color-temp` | `blocks.colorTemp` | 色温渐变条：`title`、`prop?`、`value: number | null`、`min`、`max`、`step`、`disabled?`、`action?`（固定单位 `K`）。 |
| | `curtain` | `blocks.curtain` | 窗帘开合滑块：`title`、`prop?`、`value: number | null`、`opening: 'left' | 'right' | 'double'`、`disabled?`、`action?`（固定范围 `0–100%`）。 |
| | `stepper` | `blocks.stepper` | 步进调节卡（圆形 `±` 按钮 + 中置轨道）：`title`、`prop?`、`value: number | null`、`min`、`max`、`step`、`unit?`、`decimals?`、`disabled?`、`action?`。 |
| | `curve` | `blocks.curve` | 单调多点折线卡：`title`、`points: { x, y }[]`、`xLabel`、`yLabel`、`xMin`、`xMax`、`yMin`、`yMax`、`yStep?`（缺省按量程自动取步长：跨度 ≤ 200 取 `1`、≤ 1000 取 `5`、更大量程自动对齐 `50`）、`disabled?`（置 `true` 时切换为只读指针悬停查看点值，不可拖拽）、`action?`。 |
| **色彩与输入** | `color` | `blocks.color` | 单色或多色 RGB 色盘卡：`title`、`prop?`、单色传 `hex?: string | null`、多色传 `colors?: string[]` + `minColors?` + `maxColors?`、可选快捷色块 `presets?: string[]`、`disabled?`、`action?`。 |
| | `input` | `blocks.input` | 文本/数字/密码输入框：`title`、`prop?`、`value: string`、`placeholder?`、`inputKind: 'text' | 'number' | 'password'`、`disabled?`、`action?`（聚焦期间锁住后台刷新，失焦或提交时触发）。 |
| **操作栏与状态** | `action-footer` | `blocks.actionFooter` | 底部双胶囊操作栏：`primary: { label, action, disabled? }`、`secondary?: { label, action, disabled? }`。 |
| | `banner` | `blocks.banner` | 状态提示横幅：`tone: 'info' | 'warning' | 'error'`、`title`、`message`、`actionLabel?`、`action?`。 |
| | `progress` | `blocks.progress` | 进度指示卡：`title`、`value: number | null`、`max`、`indeterminate: boolean`、`detail?`（纯展示）。 |
| **高级通用积木** | `chart` | `blocks.chart` | 折线/柱状图卡：`title`、`chartKind: 'line' | 'bar'`、`unit?`、`xLabels: string[]`、`series: { id, label, values: (number | null)[], color? }[]`（纯展示）。 |
| | `wizard` | `blocks.wizard` | 多步引导向导：`title`、`stepIndex`、`steps: { id, title, description }[]`、`qrPayload?`（宿主离线生成 ISO/IEC 18004 标准可扫二维码）、`canBack`、`canNext`、`nextLabel?`、`action?`。 |
| | `checklist` | `blocks.checklist` | 可搜索分组勾选清单：`title`、`searchable: boolean`、`items: { id, label, subtitle?, group?, checked, disabled? }[]`、`submitLabel?`（提供时进入批量提交脏态保护模式）、`action?`。 |
| | `file-picker` | `blocks.filePicker` | 宿主安全文件选择器：`title`、`description?`、`accept: string[]`、`maxBytes: number`、`selectedName?`、`action?`（需声明 `permissions.files`，宿主按清单范围钳制后仅下发不透明 `FileHandle`）。 |

---

## 3. 全部 23 种积木的 `onBlockAction` 事件载荷表

用户操作任意可交互积木时，宿主调用 `onBlockAction(event)`，其中 `event` 形状固定为：

```ts
interface BlockActionEvent {
  deviceId: string;
  blockId: string;
  action: string;
  value?: Json;
  fileHandle?: { handleId: string; name: string; size: number; mime: string };
}
```

下表严格对齐 [src/ui/plugin-blocks.ts](../src/ui/plugin-blocks.ts) 的实际派发逻辑：

| 积木 `type` | 触发动作 | `event.action` 默认回退顺序 | `event.value` / `event.fileHandle` |
| --- | --- | --- | --- |
| `header` | 纯展示 | — | 不触发 `onBlockAction` |
| `section` | 纯展示 | — | 不触发 `onBlockAction` |
| `readings` | 纯展示 | — | 不触发 `onBlockAction` |
| `chart` | 纯展示 | — | 不触发 `onBlockAction` |
| `progress` | 纯展示 | — | 不触发 `onBlockAction` |
| `power-card` | 点击圆形电源键 | `node.action ?? node.prop ?? 'toggle'` | `value: boolean`（取反后的目标开关态 `!node.on`） |
| `switches` | 切换任一行开关 | `item.action ?? item.prop ?? item.id` | `value: boolean`（新勾选态） |
| `mode-card` | 点击选项按钮 | `node.action ?? node.prop ?? 'select'` | `value: Json`（所选 `option.value`） |
| `mode-card` | 切换 `headerSwitch` | `headerSwitch.action` | `value: boolean`（新勾选态） |
| `segmented` | 切换分段页签 | `node.action ?? node.prop ?? 'select'` | `value: string`（所选 `option.value`） |
| `slider` | 拖动释放 / 键盘提交 | `node.action ?? node.prop ?? 'set'` | `value: number` |
| `slider` | 切换 `footerSwitch` | `footerSwitch.action ?? footerSwitch.prop ?? footerSwitch.id` | `value: boolean` |
| `brightness` | 拖动释放 / 键盘提交 | `node.action ?? node.prop ?? 'set'` | `value: number` |
| `color-temp` | 拖动释放 / 键盘提交 | `node.action ?? node.prop ?? 'set'` | `value: number` |
| `curtain` | 拖动释放 / 键盘提交 | `node.action ?? node.prop ?? 'set'` | `value: number`（0–100） |
| `stepper` | 点击 `±` 或拖动提交 | `node.action ?? node.prop ?? 'step'` | `value: number` |
| `dropdown` | 选中下拉项 | `node.action ?? node.prop ?? 'select'` | `value: string` |
| `color` | 修改色盘或点击预设 | `node.action ?? node.prop ?? (colors ? 'setColors' : 'setColor')` | 单色模式：`value: string`（`#rrggbb`）；多色 `colors` 模式：`value: string[]` |
| `input` | 失焦 / 回车提交 (`change`) | `node.action ?? node.prop ?? 'input'` | `inputKind === 'number'` 时 `value: number`，其余为 `value: string` |
| `curve` | 拖拽节点释放 / 键盘提交 | `node.action ?? 'setCurve'` | `value: Array<{ x: number; y: number }>`（完整更新后的点集） |
| `action-footer` | 点击主/次按钮 | `primary.action` / `secondary.action` | `value: undefined` |
| `banner` | 点击可选操作按钮 | `node.action`（需同时提供 `actionLabel` 与 `action`） | `value: undefined` |
| `wizard` | 点击上一步 / 下一步 | `node.action ?? 'wizardStep'` | `value: { direction: 'back' | 'next', stepId: string }` |
| `checklist` | 即时勾选（未设 `submitLabel`） | `node.action ?? 'toggleItem'` | `value: { itemId: string, checked: boolean, selectedIds: string[] }` |
| `checklist` | 批量提交（已设 `submitLabel`） | `node.action ?? 'submitChecklist'` | `value: { selectedIds: string[] }` |
| `file-picker` | 选中文件并经宿主校验通过 | `node.action ?? 'pickFile'` | `fileHandle: { handleId, name, size, mime }`（同时兼容写入 `value`）；用户取消则静默不触发 |

---

## 4. 交互与视觉约束（与主程序完全一致）

1. **就地 Diff 与手势防覆写**：宿主按 `(blockId, type)` 稳定复用 DOM 节点，请确保 `blockId` 在刷新间保持不变。用户正在拖拽滑块/曲线、输入文本或勾选批量清单时，后台推送不会覆盖当前交互态。
2. **静默回滚与零悬停说明**：不向菜单或控件添加说明性悬停提示（宿主不渲染 `title` 属性）；设备控制失败时抛出错误即可，宿主会自动静默回滚控件至最新已确认状态，绝不弹出设备操作成功/失败提示语。
3. **非阻塞 `renderDetail`**：`renderDetail(deviceId)` 应直接基于内存已确认状态构建并返回 `BlockNode[]`，不要在 `renderDetail` 内执行慢速蓝牙/网络轮询。

完整能力与 MCP / 遥测契约见 [积木与能力参考](skills/mijia-desktop-plugin-development/references/blocks-and-capabilities-v3.md)，整体工程流见 [插件开发指南](PLUGIN_DEVELOPMENT.md)。
