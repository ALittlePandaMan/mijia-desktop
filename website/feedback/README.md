# 设备问题反馈

在客户端的 **设置 → 关于 → 问题反馈** 选择设备，填写问题描述，按需添加截图并遮挡隐私。选择 **点击反馈** 后，弹窗会提示一并提交脱敏设备信息。选择 **取消** 可以继续编辑，只有选择 **确认反馈** 后客户端才向官网发起 HTTPS 请求。原文和截图不自动发布，也不会发往 GitHub。

## 数据边界

- 客户端从已授权的设备清单和本地缓存生成脱敏快照。网络请求只携带快照、用户输入、处理后的图片和随机请求编号。切换账号、家庭或关闭窗口会清除当前快照。已送达的请求不能撤回。
- 自动参数限于版本、系统、公开型号、规范化固件号、在线状态、规格结构、能力匹配、单位与倍率、部分已确认的缓存数值和摄像机错误分类。缓存读数可能过时。未核实的字段留空，超出容量会标记截断。不要直接序列化设备、云响应或媒体诊断。
- 客户端和服务端均检查常见敏感文本，重新编码截图。截图中的可见文字、人脸以及描述中的个人信息无法完全自动识别，请在提交前检查。
- 审核后台单独填写产品名、摘要、处理回复和版本。只有明确勾选公开的已确认、处理中、已解决或暂不支持记录才会进入公开列表。重复记录可填入主记录编号，合并后保留内部关联。
- 只有登录的管理员能查看原文、诊断、截图和内部备注。超过 90 天后停止提供原件，定时任务每天清除到期数据。后台支持提前清除或彻底删除。公开摘要和状态历史保留到撤回或删除。不要为原始资料建备份。

## 构建与部署

在 `website/` 执行 `npm run check` 和 `npm run feedback:build`。将 `feedback/dist/` 的内容放到 VPS 的 `/srv/mijia-feedback/`。客户端和官网链接使用固定域名。该页面与 Next.js 首页分开部署，首页同步不会覆盖反馈服务。

在 `website/feedback/` 使用 Python 3.13 虚拟环境安装 `requirements.txt`，再安装 HTTPX 并运行 `python -m unittest -v`。测试仅使用临时 SQLite 文件和进程内请求。

1. 创建无登录权限的系统用户及组 `mijia-feedback`。将 `service.py` 和 `schema.py` 放到只读目录 `/opt/mijia-feedback/`，用 `python3 -m pip install --target /opt/mijia-feedback/deps -r requirements.txt` 安装依赖。
2. 在受信任环境中通过 `argon2.PasswordHasher().hash(getpass.getpass())` 生成密码摘要，仅在服务器的 `/etc/mijia-feedback.env` 保存 `FEEDBACK_PASSWORD_HASH`，权限设为 root 0600。更换密码后重启服务使旧会话失效。
3. 将 `deploy/` 的三个 systemd 单元放到 `/etc/systemd/system/`，执行 `systemctl daemon-reload` 和 `systemctl enable --now mijia-feedback.service mijia-feedback-purge.timer`。服务只监听本机，单进程维护管理员会话和短期限流。数据文件位于 `/var/lib/mijia-feedback/`，不得放入静态网站目录。
4. 将 `deploy/site.caddy` 的路由加入官网站点，保留原有静态站点配置。代理必须覆盖客户端来源头，关闭访问日志，限制请求体大小。校验 Caddy 配置后使之生效。使用 `/api/feedback/v1/health`、`/feedback/` 和 `/feedback/admin/` 检查服务。未登录访问管理接口应返回 401。
5. 升级时先部署兼容的 API，再更新独立页面和客户端。回退时保留数据目录与环境配置，恢复上一版服务及静态资源。生产运维不要记录请求体、Cookie 或私有响应。
