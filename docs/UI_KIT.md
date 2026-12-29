# 设备卡片 UI Kit

首页设备网格、Windows 固定卡片、内置详情和 Plugin API v3 插件详情积木共用 `src/ui-kit` 的布局、组件和样式。插件开发者通过 [Plugin SDK](../packages/plugin-sdk/blocks.ts) 的声明式积木组合原生控件与预设。下表的 CSS 变量用于宿主页面和预设样式。

## 组件入口

| 路径 | 组件 |
| --- | --- |
| `cards/` | 卡片壳、快捷按钮、尺寸过渡、紧凑布局和大卡温度、亮度、窗帘等控件 |
| `layout/` | 详情页头、滚动区、卡片栈、产品图、分组指标、被动读数、设置行和双按钮底栏 |
| `controls/` | 标题、圆形电源、内联开关、模式选择、分段页签、连续和分挡滑轨及步进控件 |
| `composites/` | 温控折线编辑、单色和多色色板、图表、多步向导（含标准二维码）、勾选列表、受控文件选择器与状态横幅/进度条 |
| `component.ts`、`component-tree.ts` | 原地更新、手势保护、详情控件复用和释放 |

## 样式变量

| 变量 | 默认值或作用 |
| --- | --- |
| `--surface-card`、`--text-primary`、`--text-secondary`、`--border-subtle`、`--focus-ring` | 当前主题的表面、文本、边框和焦点色 |
| `--ui-card-bg`、`--ui-card-radius`、`--ui-card-padding`、`--ui-card-ink` | 单个卡片的背景、圆角、内边距和文字颜色 |
| `--device-gap`、`--device-control-inset` | 卡片间距 14 px、行内容左右内边距 23 px |
| `--adjustment-card-padding`、`--device-track-height`、`--device-action-height` | 输入卡内边距 19/15/15 px、详情滑轨 44 px、双按钮底栏最小高度 48 px |
| `--mode-selected-background`、`--adjustment-accent`、`--continuous-slider-fill` | 模式选中、温控和连续滑杆的配色 |
| `--device-action-accent`、`--device-action-disabled-bg`、`--device-action-ink` | 底栏主操作的正常、禁用和文字配色 |
| `--ui-swatch-size`、`--ui-swatch-radius` | 取色控件的尺寸与圆角。保留普通选色 42/12 px 和带标签色块 20/3 px |

## 接入新设备

1. 用 `detailHeader`、`detailPage`、`controlRegion` 和 `cardStack` 组织页面，内容区只应用一次页边距。专用画布可保留原有结构，外围卡片使用 `.ui-card` 并在对应容器设置局部变量。
2. 在 `src/ui/adapters` 或设备自己的适配器中校验设备能力、值和单位。组件只接收展示数据、禁用状态、图标节点及回调。被动读数使用 `readingRow` 或 `readingCard`，将缺失值传为 `undefined`。
3. 用组件句柄的 `update(state)` 推送最新展示状态。原生滑轨负责预览和取消，设备适配器负责投影、指令队列、确认与静默回滚。退出详情时释放组件监听。原 `src/ui` 路径继续提供兼容导出。

插件作者可查阅 [插件开发指南](PLUGIN_DEVELOPMENT.md) 与 [插件详情页积木指南](PLUGIN_CUSTOM_DETAIL.md)，使用 `renderDetail` 返回声明式积木节点。宿主的 CSS 变量遵循当前主题预设，插件无需自定义样式表。

## 离线验证

使用 `scripts/check-ui-kit-geometry.mjs capture` 从基线采集数据，再使用 `compare` 比对。两个指令都需要指定工作树外的 JSON 路径。数据来自相同的离线夹具，覆盖浅色、深色以及 1280×900、480×780 两种窗口尺寸。第一阶段将 `src/style.css` 从 121,756 字节缩减到 113,433 字节，按 Git 的 LF 格式计量。

## 设置和设备交互控件

| 入口 | 用途 |
| --- | --- |
| `controls/inline-switch.ts` | 单按钮轨道和整行开关，更新时保留焦点键和无障碍状态 |
| `controls/segmented-tabs.ts` | 带数量、图文或状态的分段页签，支持页签和按钮组两种语义 |
| `controls/dropdown.ts` | 下拉选择和动作菜单，保留键盘导航与按钮值 |
| `controls/form.*` | 原生复选框、面板按钮与带状态圆点的徽章 |
| `overlays/modal.ts`、`overlays/dialog-focus.ts` | 通用弹窗、确认框、遮罩关闭和焦点恢复 |
| `overlays/choice-list.ts`、`overlays/wheel.ts` | 单选、多选和有界滚轮草稿 |

| 样式变量 | 用途 |
| --- | --- |
| `--ui-switch-width`、`--ui-switch-height`、`--ui-switch-thumb-size` | 轨道和滑块尺寸。设备默认 44×24 px，设置 40×24 px，「关于」34×20 px |
| `--ui-switch-track`、`--ui-switch-track-hover`、`--ui-switch-accent` | 关态、关态悬停和开启颜色 |
| `--ui-dialog-accent`、`--ui-dialog-backdrop`、`--ui-dialog-layer` | 模态动作颜色、遮罩颜色和局部层级 |
| `--ui-checkbox-size`、`--ui-checkbox-radius`、`--ui-checkbox-accent`、`--ui-checkbox-glyph` | 复选框尺寸、圆角、勾选颜色和图标资源 |
| `--ui-status-dot-size` | 状态圆点尺寸，默认 5 px |

旧页面的 `src/ui/dropdown.ts` 继续传入原版米家箭头。`dialog-dismiss`、`dialog-focus` 和 `purifier-wheel` 的原有导入路径继续可用。页面代码负责保存和确认，弹窗与选择器负责交互和焦点。要比较第二阶段的控件，请将当前的 `check-ui-kit-geometry.mjs` 和 `ui-kit-v2-fixture.html`、`ui-kit-v2-fixture.ts` 复制到独立基线工作树的 `scripts/`，在采集和比对时均设置 `MIJIA_UI_KIT_V2=1`。这会覆盖空气炸锅开关、温度滚轮、洗衣机参数弹窗和设置开关。报告单列已确认的空气炸锅开关尺寸变化，并记录 Tab 循环及 Esc 逐层关闭的结果。
