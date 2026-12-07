# 插件独立详情页

米家 Desktop 0.1.5 起在 Windows 支持 API v2 插件独立详情页。详情页资源随插件 ZIP 安装。首页、房间和桌面固定卡片由宿主绘制。保留普通 `sections` 声明，供无法打开独立页面时使用。

## 声明和打包

在 `extensions.views` 的目标型号下添加 `detailPage`，并将清单的 `host` 下限设为 `0.1.5`。

```json
{
  "bridgeVersion": 1,
  "entry": "detail/index.html",
  "files": ["detail/index.html", "detail/style.css", "detail/bridge.js", "detail/page.js"],
  "read": ["connection", "rpm", "fan-speed"],
  "write": ["fan-speed"],
  "actions": [],
  "tasks": []
}
```

整个 ZIP 上限为 5 MiB。详情资源最多 64 个，解压后总量最多 4 MiB，每文件最多 1 MiB。支持 HTML、CSS、JS、PNG、WebP、静态 SVG 和 WOFF2。使用小写文件名，从当前目录相对引用已声明文件。根级页面可用 `../assets/product.webp` 引用已声明的产品图。本地脚本、样式、字体和组件库随插件分发，脚本可打包为普通 JS 或 ES 模块。

`python package.py <插件目录>` 构建并校验 ZIP。复用既有适配器时，传入 `--adapter <adapter.wasm> --adapter-sha256 <摘要>`。调整页面后递增插件版本，再通过本地上传升级并重新启用。

## 页面桥接

将 [detail-bridge.js](../plugins/sdk/detail-bridge.js) 复制到详情资源中，先加载它，再加载插件脚本。用 `window.mijiaDetail.subscribe(callback)` 订阅状态，返回值可取消订阅。

- 状态包括主题、连接和就绪状态、获准访问的控件和任务。使用 `confirmed` 展示传感器读数，使用 `displayed` 展示当前可调目标。
- `write(id,value)` 走宿主设备提交队列。结合控件的 `options`、`ranges`、动态上限和 `blocked` 渲染界面。设备返回较早的值时，继续显示宿主的当前目标。首次读回失败时随宿主恢复确认值。
- `read(ids)` 请求最多 16 项授权读数。常用读数随快照更新，静态规格按详情会话读取。
- `action(id)` 触发一次已声明的动作。`task(id,enabled)` 切换已声明的周期任务。离开详情页后，已启用的后台任务按原有规则运行。
- `close()` 返回设备列表。关闭详情、切换设备和替换插件时，宿主吊销旧页面会话。
