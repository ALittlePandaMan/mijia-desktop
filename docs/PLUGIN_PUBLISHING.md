# 插件发布与商店收录

| 目标 | 操作 | 用户怎么找到插件 |
| --- | --- | --- |
| 自测或分享测试包 | 分享打包生成的 `mijia-plugin.zip` | **设置 → 插件 → 商店 → 本地上传** |
| 发布给用户安装 | 在自己的公开 GitHub 仓库发布 Release，上传 ZIP | 在商店搜索框粘贴仓库或指定 Release 链接，点 **查看插件** |
| 让用户按名称搜索 | 提交商店目录 PR，维护者审核并合并到 `main` | 重新进入 **设置 → 插件 → 商店**，按名称、简介里的型号、仓库名或分类搜索 |

插件源码和 Release 留在插件作者的仓库。收录只需向独立插件目录仓库提交一条目录记录。发布到 GitHub 后可以通过链接安装，按名称搜索需要先完成收录。

## 1. 发布公开 GitHub Release

1. 运行离线测试，打包并在客户端用 **本地上传** 验证。ZIP 根目录包含 `manifest.json` 和 `adapter.wasm`。包必须采用 API v2，可附带清单声明的 `assets/` 图片。ZIP 上限为 5 MiB，单个成员上限为 1 MiB，图片解压后合计上限为 8 MiB。 [开发与打包](PLUGIN_DEVELOPMENT.md)
2. 在插件仓库创建稳定版 Release，例如清单版本 `0.1.0` 对应标签 `v0.1.0`。标签指向生成该 ZIP 的提交。在 Release 附件上传 `mijia-plugin.zip`。若未使用该文件名，Release 必须只有一个 ZIP 附件。描述新增能力、验证过的型号和连接方式。发布后用公开链接检查下载；GitHub 自动生成的 **Source code (zip)** 是源码归档。 [GitHub Release 操作说明](https://docs.github.com/en/repositories/releasing-projects-on-github/managing-releases-in-a-repository)
3. 在商店搜索框粘贴 `https://github.com/OWNER/REPO` 或 `https://github.com/OWNER/REPO/releases/tag/v0.1.0`，点击 **查看插件**。前者读取仓库的最新 Release，后者用于验证指定标签。未收录的版本在安装或更新前展示清单权限并要求输入确认文本。GitHub 来源按界面提示输入仓库名，本地来源输入插件 ID。
4. 如需收录，从已发布 Release 下载 ZIP，核对它的 SHA-256 与打包输出和 GitHub Release API 返回的 `digest` 一致。目录填写 SHA-256 的 64 位小写十六进制值，去除 API 值中的 `sha256:` 前缀。

使用 GitHub CLI 可以查询 Release 资产。将命令中的 `OWNER`、`REPO` 和标签替换为实际值。

```sh
gh api repos/OWNER/REPO/releases/tags/v0.1.0 --jq '.assets[] | select(.name == "mijia-plugin.zip") | {name, size, digest}'
```

### 可选的自动发布

在独立仓库的 GitHub Actions 里复用离线测试和打包步骤。可以由版本标签触发，也可以像 MCHOSE HUB 一样，主分支的包内容变更通过测试后自动发下一个补丁版本。发布前核对标签与 ZIP 内版本一致，并校验上传的资产摘要。已发布版本需要修复时，使用新版本和新标签。 [MCHOSE HUB 发布工作流](https://github.com/ALittlePandaMan/mijia-desktop-plugin-MCHOSE-HUB/blob/main/.github/workflows/release-plugin.yml)

## 2. 提交商店收录 PR

在插件目录仓库的 fork 中修改 `registry-v1.json`，将插件添加到 `plugins` 数组，再向目录仓库的 `main` 提交 PR。更新已收录插件时，编辑同一个 `id` 的条目。保留其他插件条目。 [当前收录目录](https://github.com/ALittlePandaMan/mijia-desktop-plugin-registry/blob/main/registry-v1.json) · [从 GitHub 编辑并创建 PR](https://github.com/ALittlePandaMan/mijia-desktop-plugin-registry/edit/main/registry-v1.json)

| 字段 | 内容 |
| --- | --- |
| `id` | 与 ZIP 内的 `manifest.json` 一致。目录内唯一，后续版本沿用。 |
| `name` | 商店展示名称，最多 72 个字符。 |
| `repo` | 插件仓库的 `owner/repo`，例如 `example/mijia-desktop-plugin-example`。 |
| `tag` | 已发布的稳定标签，例如 `v0.1.0`。 |
| `version` | ZIP 清单内的 SemVer，例如 `0.1.0`。 |
| `digest` | 已上传的 `mijia-plugin.zip` 的 SHA-256，64 位小写十六进制。 |
| `description` | 可选，最多 300 个字符。写清品牌、主要能力和已验证型号，方便用户搜索。 |
| `category` | 可选，最多 24 个字符，例如 `外设`。 |
| `iconPng` | 可选，商店列表使用的小图标。填写宽高各不超过 256 像素的 PNG 的 Base64 字符串。 |

PR 说明可直接使用下面的结构，实际填写已验证的内容。

```markdown
## 插件与发行包

- 插件名称和 ID
- 公开 GitHub Release 链接
- 版本、资产名和 SHA-256

## 支持与验证

- 支持的型号、连接方式、读数和控件
- 离线测试结果、实机验证范围和已知限制
- 本地 ZIP 安装及 GitHub 链接安装的验证结果
- 源码与许可证链接
```

维护者通过公开 Release、ZIP 清单、资产摘要与验证记录检查条目。匹配目录锁定版本和包摘要的插件使用普通安装确认。商店的默认安装版本由目录锁定的版本、标签和摘要决定。

## 3. 确认商店里能搜到

1. PR 合并后，确认 `main` 的目录 JSON 已包含正确条目。客户端从这个地址读取目录。 [客户端读取的目录](https://raw.githubusercontent.com/ALittlePandaMan/mijia-desktop-plugin-registry/main/registry-v1.json)
2. 退出插件设置页再打开 **设置 → 插件 → 商店**，等待目录加载。可先清空搜索框核对条目，再搜索插件名或者一个型号。搜索按商店行展示的文本做连续片段匹配，忽略大小写。名称、版本、简介、仓库名和分类参与匹配。清单里的型号和 GitHub Topics 不会自动变成关键词，想让用户搜到型号就把常用型号写入目录简介。
3. 点 **安装** 检查版本、来源和安装预览。若客户端还没有收到新目录，先核对线上 JSON，再打开设置重新读取。若历史版本提示接口或应用版本不兼容，选择支持当前客户端的发布包。等待收录或目录暂不可读时，可以用发布链接或 ZIP 安装。

如果设置里没有 **插件** 入口，先确认使用的是支持插件功能的 Windows 客户端。

## 4. 给已安装用户提供更新

| 安装来源 | 下一版怎么提供 |
| --- | --- |
| 通过商店收录条目安装 | 先发布更高版本的 Release，再更新同一目录条目的 `tag`、`version`、`digest`。通过独立目录 PR 更新版本和 SHA-256。 |
| 通过公开 GitHub 链接安装 | 在原仓库发布更高的稳定版本，保证仓库的最新稳定 Release 包含合规 ZIP。 |
| 通过本地 ZIP 安装 | 可手动提供新版 ZIP。若已安装的 ID 已获收录，且 ZIP 摘要匹配该版本在目录或原仓库 `v版本号` Release 中的资产，也可跟随目录更新。 |

客户端检测到新版本后，用户可在 **已安装** 里点击 **更新** 选择安装版本。创建新 Release 和发布商店目录是各自独立的步骤。已有兼容旧客户端的版本时，可保留该版本为 GitHub Latest，把 API v2 的稳定版本作为指定标签发布并更新独立目录。 [独立插件目录](https://github.com/ALittlePandaMan/mijia-desktop-plugin-registry)

## 声明依赖的主机指标

在 Release 的支持范围里写明使用的 `hostTelemetry` 指标、宿主最低版本，以及便携模式缺少读数时的行为。验证现有包时可复用原 ZIP 和摘要。首次采用新指标或 `hostInfo` 时，用实际支持该字段的宿主版本校验并设置 `host`。
