# 设备问题反馈

在客户端的 **设置 → 关于 → 问题反馈** 选择设备，填写问题描述，按需添加截图并遮挡隐私。选择 **点击反馈** 后，弹窗会提示一并提交脱敏设备信息。选择 **取消** 可以继续编辑，只有选择 **确认反馈** 后客户端才向官网发起 HTTPS 请求。原文和截图不自动发布，也不会发往 GitHub。

## 数据边界

- 客户端从已授权的设备清单和本地缓存生成脱敏快照。网络请求只携带快照、用户输入、处理后的图片和随机请求编号。切换账号、家庭或关闭窗口会清除当前快照。已送达的请求不能撤回。
- 自动参数限于版本、系统、公开型号、规范化固件号、在线状态、规格结构、能力匹配、单位与倍率、经过校验的普通家电直接读数、共享与通道分类、已渲染模板、最近五次操作异常和摄像机播放阶段。历史上报只标记是否存在。客户端不附加设备或家庭标识、用户操作参数、媒体内容、地址、精确时刻和错误原文。缓存读数可能过时。未核实的字段留空，超出容量会标记截断。不要直接序列化设备、云响应或媒体诊断。
- 客户端和服务端均检查常见敏感文本，重新编码截图。截图中的可见文字、人脸以及描述中的个人信息无法完全自动识别，请在提交前检查。
- 审核后台单独填写产品名、公开正文、处理回复和内部版本。发布前逐张检查截图，勾选「允许随公开详情展示」才会公开该图片。请检查图片中的可见文字、人脸和其他个人信息。只有明确勾选公开的已确认、处理中、已解决或暂不支持记录会进入公开列表。
- 原文、诊断、原始截图和内部备注仅登录管理员可见。可提前清除，到期后最迟由每日任务删除。曾公开的反馈即使临时撤下，仍保留审核正文、历史和已审核图片。取消图片勾选并保存可删除对应副本。删除整条反馈会同时删除图片。不要为原始资料建备份。

## 构建与部署

设备品类图标来自 Pencil V3 的 20 款原创线性 SVG，按 [MIT 许可](public/device-icons.LICENSE.txt) 分发。同一份品类映射由反馈服务和网页共用。

在 `website/` 执行 `npm run check` 和 `npm run feedback:build`。将 `feedback/dist/` 的内容放到 VPS 的 `/srv/mijia-feedback/`。客户端和官网链接使用固定域名。该页面与 Next.js 首页分开部署，首页同步不会覆盖反馈服务。

在 `website/feedback/` 使用 Python 3.13 虚拟环境安装 `requirements.txt`，再安装 HTTPX 并运行 `python -m unittest -v`。Python 测试使用临时 SQLite 文件和进程内请求。从仓库根目录运行 `node website/feedback/check-browser.mjs` 可复验公开页面及管理后台。先构建反馈页面，再运行浏览器测试。可通过 `FEEDBACK_CHROME` 指定 Chromium 路径，或用 `FEEDBACK_SCREENSHOTS` 保存本地截图。

1. 创建无登录权限的系统用户及组 `mijia-feedback`。将 `service.py`、`schema.py`、`snapshot_v2.py`、`feedback-vocabulary.json`、`device_icons.py` 和 `device-icons.json` 一起放到只读目录 `/opt/mijia-feedback/`，用 `python3 -m pip install --target /opt/mijia-feedback/deps -r requirements.txt` 安装依赖。
2. 在受信任环境中通过 `argon2.PasswordHasher().hash(getpass.getpass())` 生成密码摘要，仅在服务器的 `/etc/mijia-feedback.env` 保存 `FEEDBACK_PASSWORD_HASH`，权限设为 root 0600。更换密码后重启服务使旧会话失效。
3. 将 `deploy/` 的三个 systemd 单元放到 `/etc/systemd/system/`，执行 `systemctl daemon-reload` 和 `systemctl enable --now mijia-feedback.service mijia-feedback-purge.timer`。服务只监听本机，单进程维护管理员会话和短期限流。数据文件位于 `/var/lib/mijia-feedback/`，不得放入静态网站目录。
4. 将 `deploy/site.caddy` 的路由加入官网站点，保留原有静态站点配置。代理必须覆盖客户端来源头，关闭访问日志，限制请求体大小。校验 Caddy 配置后使之生效。使用 `/api/feedback/v1/health`、`/feedback/` 和 `/feedback/admin/` 检查服务。未登录访问管理接口应返回 401。
5. 升级时先部署兼容的 API，再更新独立页面和客户端。回退时保留数据目录与环境配置，恢复上一版服务及静态资源。生产运维不要记录请求体、Cookie 或私有响应。

## 快照格式

升级后访问 `GET /api/feedback/v1/health`，确认返回 `{"ok":true,"snapshotSchemaVersion":2}`。路径中的 `v1` 表示接口版本，`snapshotSchemaVersion` 表示服务接受的设备快照版本。

提交地址仍为 `/api/feedback/v1/reports`，只接收 `schemaVersion: 2` 的设备快照。旧客户端提交 v1 快照会收到 422。已有记录保留。上线时先升级服务端和后台，再更新客户端。

快照只从本地会话中取数，切换账号或家庭后清空。提交失败后，在同一个反馈窗口内重试未修改的草稿会沿用原快照和请求编号。描述中可填写已核实的米家错误码，其他长数字及隐私信息仍会被拦截。

管理员在 JSON 上方查看诊断摘要。未观测到的字段和已清除的原件无法补采。快照按 UTF-8 编码最多 512,000 字节，截断优先保留诊断与已绑定属性。

`feedback-vocabulary.json` 是 Rust 与 Python 共用的封闭字段表。名称来自公开 MIoT 标准 URN 的规范段及客户端能力规则，枚举短名经单独审核。更新时只纳入公开名称，不要导入完整规格、厂商描述或用户数据。计量映射与客户端 `energy-profiles.json` 同步核对。

[模拟窗帘](fixtures/curtain.json)保留目标位置与当前位置，[模拟插座](fixtures/outlet.json)保留原始读数和已核实的换算倍率，[模拟摄像机](fixtures/camera.json)区分原生连接和云播放列表的失败阶段。三个样例只含离线构造的数据，供客户端和服务端交叉验证。
