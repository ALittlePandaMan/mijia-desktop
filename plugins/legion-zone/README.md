# Legion Zone

适用于 Windows 上支持系统硬件授权的米家 Desktop。当前适配机型为 Lenovo Legion R7000P2021H（82JU）。插件从 Windows 识别机型，通过联想固件读取性能模式、显卡模式、触摸板和 Over Drive；可用刷新率由 Windows 报告。

1. 在 **设置 → 插件 → 商店 → 本地上传** 选择 Legion Zone ZIP，按提示输入 `legion-zone`。
2. 在 **已安装** 启用 **Legion Zone**。更新已有插件后也需要重新启用。
3. 打开 Legion Zone 的设备卡片，选择 **授权硬件控制**，在 Windows 提示中确认。
4. 切换显卡启动模式后，可在方便时重启电脑应用设置。

生产包中的联想固件控制以硬件返回的能力为准。自定义功耗、风扇曲线、电池养护和快充仍在离线夹具中。安静、均衡、野兽和自定义的可选档位由固件报告。

在仓库根目录运行 `python plugins/package.py legion-zone` 生成正式格式的 ZIP。离线验收使用 `python plugins/package.py legion-zone-fixture` 与模拟系统传输。
