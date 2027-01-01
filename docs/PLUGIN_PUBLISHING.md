# 插件发布与商店收录（Plugin API v3）

| 目标 | 操作 | 用户怎么找到插件 |
| --- | --- | --- |
| 自测或分享测试包 | 分享打包生成的 `mijia-plugin.zip` | **设置 → 插件 → 商店 → 本地上传** |
| 发布给用户安装 | 在自己的公开 GitHub 仓库发布 Release，上传 `mijia-plugin.zip` | 在 **设置 → 插件 → 商店** 搜索框粘贴仓库、Release 标签或 `.zip` 链接，点击 **查看插件** |
| 让用户按名称搜索 | 向独立插件目录仓库提交 `registry-v3.json` PR，合并到 `main` | 打开 **设置 → 插件 → 商店**，按名称、简介里的型号、作者或分类搜索 |

插件源码与 Release 留在作者自己的仓库，商店目录由独立仓库 [mijia-desktop-plugin-registry](https://github.com/ALittlePandaMan/mijia-desktop-plugin-registry) 维护。Plugin API v3 商店使用 `registry-v3.json`，与旧客户端的 `registry-v1.json` 彼此隔离。

## 1. 打包与离线校验

1. 打包前确认插件根目录包含 `plugin.json`（`apiVersion: 3`、必填 `platforms`）、纯 ESM 入口（如 `dist/index.mjs`，可选相对路径 `.mjs` 子模块）以及可选位图资源 `assets/`（PNG/WebP/JPEG，禁 `.svg`，无符号链接、无 `node_modules`、无 `.cjs`）。
   - 纯 JS 插件 ZIP 上限 **16 MiB**（JS 文件 ≤ 16 个、总源码 ≤ 4 MiB、单张位图 ≤ 2 MiB）；
   - 含多架构二进制的 L3 Sidecar 插件 ZIP 上限 **64 MiB**，且 `platforms` 覆盖的每个目标架构都必须在 `runtime.executable` 中提供对应二进制与 64 位小写 SHA-256。
2. 运行客户端仓库附带的离线 CLI 校验静态清单、全部 `.mjs` 子模块语法/静态导入、跨平台一致性，并在模拟夹具上验证 `EffectScope` 零泄漏：

```powershell
cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- check <插件目录或 mijia-plugin.zip>
cargo run --manifest-path src-tauri/plugin-cli/Cargo.toml --locked -- test <插件目录> --fixture <夹具.json>
```

3. 将插件文件打包为 `mijia-plugin.zip`（确保 `plugin.json` 位于 ZIP 根目录），在客户端 **设置 → 插件 → 商店 → 本地上传** 中完成安装与实机验证。详细开发说明见 [插件开发指南](PLUGIN_DEVELOPMENT.md)。

## 2. 发布公开 GitHub Release

1. 在插件仓库创建稳定版 Release（例如清单版本 `3.0.0` 对应标签 `v3.0.0`），上传附件 `mijia-plugin.zip`。若未命名为 `mijia-plugin.zip`，该 Release 必须仅包含唯一一个 `.zip` 附件。
2. 校验发布包的 SHA-256 与字节大小（可与 GitHub Release API 的 `digest` 核对，填入目录时去掉 `sha256:` 前缀）：

```sh
gh api repos/OWNER/REPO/releases/tags/v3.0.0 --jq '.assets[] | select(.name == "mijia-plugin.zip") | {name, size, digest, browser_download_url}'
```

3. 在客户端 **设置 → 插件 → 商店** 搜索框中粘贴以下任意公开链接，点击 **查看插件** 验证在线预览、平台兼容性提示和安装流程：
   - 仓库主页：`https://github.com/OWNER/REPO`（自动解析最新正式 Release）
   - 指定标签：`https://github.com/OWNER/REPO/releases/tag/v3.0.0`
   - 附件直链：`https://github.com/OWNER/REPO/releases/download/v3.0.0/mijia-plugin.zip`

## 3. 提交商店收录 PR（`registry-v3.json`）

在 [mijia-desktop-plugin-registry](https://github.com/ALittlePandaMan/mijia-desktop-plugin-registry) 的 fork 中编辑 `registry-v3.json`，将插件条目添加到 `plugins` 数组并向 `main` 提交 PR。更新已有插件时在对应 `id` 下更新 `latest` 并补充 `releases` 记录。

顶层结构：

```json
{
  "schemaVersion": 3,
  "apiVersion": 3,
  "generatedAt": "2026-12-29T00:00:00Z",
  "plugins": [
    {
      "id": "example.device",
      "name": "示例插件",
      "description": "简洁说明品牌、核心功能与已验证型号，便于用户搜索。",
      "author": "YourName",
      "homepage": "https://github.com/OWNER/REPO",
      "iconUrl": "https://raw.githubusercontent.com/OWNER/REPO/main/assets/icon.png",
      "runtimeKind": "js",
      "categories": ["外设"],
      "latest": "1.0.0",
      "releases": [
        {
          "version": "1.0.0",
          "minHost": "0.1.11",
          "runtimeKind": "js",
          "platforms": ["windows"],
          "requiredCapabilities": ["hid", "storage"],
          "optionalCapabilities": [],
          "downloadUrl": "https://github.com/OWNER/REPO/releases/download/v1.0.0/mijia-plugin.zip",
          "sha256": "64位小写十六进制SHA-256",
          "sizeBytes": 123456,
          "releaseNotes": "首个 Plugin API v3 稳定版本。"
        }
      ]
    }
  ]
}
```

### 字段说明

| 字段 | 说明 |
| --- | --- |
| `id` | 与 `plugin.json` 一致，目录内全局唯一，后续版本保持稳定 |
| `name` / `description` / `author` | 商店展示名称、搜索简介与作者名称 |
| `runtimeKind` | `"js"` 或 `"sidecar"`，需与 `plugin.json` 中 `runtime.kind` 一致 |
| `latest` | 最新稳定版 SemVer，必须匹配 `releases` 中的某一项 `version` |
| `releases[].minHost` | 最低兼容客户端版本（SemVer），与 `plugin.json` 一致 |
| `releases[].platforms` | 与 `plugin.json` 一致的平台列表（`windows` / `macos` / `linux` 或具体 `<os>-<arch>`） |
| `releases[].requiredCapabilities` | 从 `plugin.json` 的 `permissions` 推导的必选能力键数组，用于安装前平台兼容过滤 |
| `releases[].optionalCapabilities` | 可选，从 `optionalPermissions` 推导的能力键数组 |
| `releases[].downloadUrl` | 公开 `https://` 插件包下载地址（推荐使用 GitHub Release 附件链接） |
| `releases[].sha256` / `sizeBytes` | `mijia-plugin.zip` 的 64 位小写 SHA-256 与精确字节数 |
| `releases[].sidecarTargets` | 仅 `runtimeKind == "sidecar"` 必填，列出包内已提供的 `<os>-<arch>` 列表 |

PR 说明建议包含：

```markdown
## 插件与发行包

- 插件名称与 ID
- 公开 GitHub Release 链接
- 运行时类型（js / sidecar）、支持平台、版本与 SHA-256

## 支持与验证

- 支持的型号、连接方式、读数与控件
- `mijia-plugin-cli check` / `test` 离线零泄漏验证结果
- 实机验证范围与已知限制
- 源码与许可证链接
```

## 4. 商店过滤与跨平台更新规则

- 客户端从 `https://raw.githubusercontent.com/ALittlePandaMan/mijia-desktop-plugin-registry/main/registry-v3.json` 拉取目录。
- **按当前系统自动过滤**：**设置 → 插件 → 商店** 只展示适配当前操作系统与架构的插件（例如 Windows 上不会出现仅限 macOS 的插件，macOS/Linux 上不会展示强依赖 Windows BLE/HID 的插件）。
- **版本更新保护**：已安装插件若新版本移除了当前平台支持，客户端会阻止升级、保留当前可用版本，并内联说明原因。
- **安装后更新**：通过商店安装或已收录的插件发布更高版本并更新 `registry-v3.json` 后，用户可在商店直接点击 **更新**；通过公开 GitHub 链接或本地 ZIP 安装的用户也可重新粘贴新 Release 链接或上传新版 ZIP 原地更新。
