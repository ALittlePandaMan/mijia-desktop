# 设备卡片 UI Kit

首页设备网格、Windows 固定卡片、内置详情和插件的 `extensions.views` 共用 `src/ui-kit` 的布局、组件和样式。插件开发者可以在清单中选择现有预设、安排控件和绑定位值。下表的 CSS 变量用于宿主页面和预设样式。

## 组件入口

| 路径 | 组件 |
| --- | --- |
| `cards/` | 卡片壳、快捷按钮、尺寸过渡、紧凑布局和大卡温度、亮度、窗帘等控件 |
| `layout/` | 详情页头、滚动区、卡片栈、产品图、分组指标、被动读数、设置行和双按钮底栏 |
| `controls/` | 标题、圆形电源、内联开关、模式选择、分段页签、连续和分挡滑轨及步进控件 |
| `composites/` | 温控折线编辑、单色和多色色板 |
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

插件作者可查阅 [插件开发指南](PLUGIN_DEVELOPMENT.md) 并通过现有清单字段配置控件和预设。宿主的 CSS 变量遵循当前预设，插件清单无需增加字段。

## 离线验证

使用 `scripts/check-ui-kit-geometry.mjs capture` 从基线采集数据，再使用 `compare` 比对。两个指令都需要指定工作树外的 JSON 路径。数据来自相同的离线夹具，覆盖浅色、深色以及 1280×900、480×780 两种窗口尺寸。基线 `src/style.css` 为 121,756 字节，提取共享规则后为 113,433 字节，按 Git 的 LF 格式计量。
