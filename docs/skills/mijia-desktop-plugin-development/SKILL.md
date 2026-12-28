---
name: mijia-desktop-plugin-development
description: Develop and validate 米家 Desktop API v2 plugins with settings, actions, or device controls. Use for HID adapters, standalone ZIP packaging, GitHub releases, and store submissions.
---

# 米家 Desktop 插件开发

先确认用户要开发适配器、验证插件包、发布版本，还是提交商店收录。根据任务读取对应文档。若 Skill 单独复制到了 Codex 的技能目录，直接读取随附的 `references/wasm-abi.md`，并从对应的宿主源码版本打开 `docs/PLUGIN_DEVELOPMENT.md` 和 `docs/PLUGIN_PUBLISHING.md`。独立插件仓库已有 SDK、Schema 或打包器时，先核对其版本与目标宿主匹配。

| 当前任务 | 只读所需资料 | 交付与核对 |
| --- | --- | --- |
| 新建插件、适配新型号或修改控件 | [开发指南](../../PLUGIN_DEVELOPMENT.md) · [WebAssembly 接口](references/wasm-abi.md) | 按型号、硬件版本和连接方式核对匹配规则、报文权限与控件，交付适配器、清单和离线结果。 |
| 打包、发布或升级 | [发布指南](../../PLUGIN_PUBLISHING.md#1-发布公开-github-release) | 用目标客户端版本运行 `mijia-plugin-check`，再核对 ZIP SHA-256、标签、包内版本及安装结果。 |
| 收录或排查商店搜索 | [商店收录与搜索](../../PLUGIN_PUBLISHING.md#2-提交商店收录-pr) | 检查 Release 和目录锁定值，准备目录 PR 或核对已合并的线上条目。用展示名称、简介、仓库名或分类验证搜索。 |

## 声明式接入

- 开发设置或工具插件时，从 `plugins/example-tool` 复制示例。按清单声明字段、默认值、操作和最小权限。在应用中使用第三方 ZIP 完成导入、启用、配置、执行、停用和卸载。 [v2 扩展规范](references/extensions-v2.md)
- 外设插件从 `plugins/example` 起步，声明通用 HID 权限、独立设备 ID 和控件绑定，再按目标客户端版本运行打包器。模型图片与品牌图标随包分发。按控件 ID 声明布局与依赖，在模拟传输上覆盖立即调节、回读失败与撤销。插件商店按具体版本和 ZIP SHA-256 锁定发布包。

## 适配和验证

- 用厂商资料或脱敏协议证据核对设备名称和 HID 指纹。USB 与 2.4G 分别核对。对共用接收器的型号覆盖不同身份、未知身份和换配对。仅在证据覆盖的型号上公开控件，按设备真实能力提供范围或枚举选项。
- 发送查询再接收数据的流程使用 `read` 权限。写入需要独立读回确认；不完整、过期或无法关联的回包交给宿主按未知结果处理。保持现有插件、型号和控件 ID 稳定。
- 测试用模拟传输覆盖身份、报文与结果。把通过的离线场景和实际验证的型号分别列出。实机写入需要用户授权。

## 发布和收录

- Release 放在作者的独立仓库，上传打包后的 `mijia-plugin.zip`。GitHub 链接安装可以独立验证。商店关键词来自独立目录仓库 main 分支的 `registry-v1.json`，维护者合并收录或更新条目后才会反映在目录版本和搜索中。
- 只有用户明确授权发布、推送或提交 PR 时才执行对应外部操作。报告实际完成的验证及当前阶段，区分本地构建、公开 Release、PR 审核以及目录已合并。

插件的规范、示例和 SDK 随 [米家 Desktop 源码](https://github.com/ALittlePandaMan/mijia-desktop) 维护。Plugin API v3 参考实现见 [飞智 BS2 Pro v3](../../../plugins/flydigi-bs2-pro-v3/plugin.json) 与 [Plugin API v3 架构方案](../../PLUGIN_V3_ARCHITECTURE_PLAN.md)。
