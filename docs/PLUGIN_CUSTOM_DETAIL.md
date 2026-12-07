# 插件设备详情页

在 `extensions.views` 中为每个型号声明详情页。用 `image` 绑定设备图片，用 `summary` 选择页头读数，用 `sections` 分组控件。需要按设备状态切换控件时，用 `when` 描述显示条件，用 `rules` 描述控件依赖。

客户端根据声明使用内置控件，统一处理主题、布局、读数和交互。插件用 WASM 处理设备协议，控件通过客户端的提交队列写入设备。后台任务继续按清单中的周期和启停条件执行。

## 分组读数页头

在型号视图中添加 `headerLayout`，并将清单的 `host` 下限设为 `0.1.6`。用 `metrics` 声明图片下方居中的读数，用 `status` 声明与连接状态同一行的读数。两组各支持三项，每项须对应 `summary` 中的只读控件，且只能出现一次。`icons` 可为状态行的读数绑定客户端预设图标。

```json
{
  "summary": ["temperature", "fan-speed", "input-voltage"],
  "headerLayout": {
    "metrics": ["temperature"],
    "status": ["fan-speed", "input-voltage"],
    "icons": { "fan-speed": "fan", "input-voltage": "bolt" }
  }
}
```

新页头沿用标准详情页的标题栏和控件样式。已使用 `productHeader` 的插件会保留原有预设。每个型号选择一种页头配置。

## 从独立详情页迁移

旧 ZIP 中的 `detailPage` 和关联资源仍通过相同的安全校验。打开设备时，客户端使用清单中的预设详情页声明。

发布新版时，将原页面中需要保留的读数、动作和显示条件写入 `extensions.views`，再移除 `detailPage` 和只供原页面使用的 HTML、CSS、JS 等文件。保留预设页面仍引用的图片，以及适配器和设备声明。增加插件版本号后，用 `python package.py <插件目录>` 打包，并在客户端验证浅色和深色主题下的读写行为。

[插件开发指南](PLUGIN_DEVELOPMENT.md)
