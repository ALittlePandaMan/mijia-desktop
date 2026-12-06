# 飞智散热器插件

通过 BLE 读取 BS2 Pro 与 BS1 的实际和目标转速，识别 BS2 Pro 标准版和 EVA。BS2 Pro 标准版支持手动档位、档位转速、供电上限、温控曲线，以及单色、多色、旋转、呼吸和流光灯效。在 **灯效** 中选择 **智能** 后，插件可在智能变频下依据 CPU 或 GPU 温度切换灯效档位。BS1 和 EVA 提供只读状态。灯效设置保存在客户端，点选后直接生效。

0.2.0 将固定转速、智能变频、RGB 灯光和底座设置整合在同一详情页。设备图下方展示温度、实际转速和输入电压。请使用支持产品页头和条件控件的配套客户端。

0.1.1 按已验证的 BS2 Pro 特征属性声明有回执写入。实际和目标转速已在配对的 BS2 Pro 上读回。调速、温控和灯效写入使用模拟传输验证。

在支持 BLE GATT 的客户端中打开 **设置 → 插件 → 商店 → 本地上传**，选择插件 ZIP。完成风险确认后启用插件。在 Windows 配对散热器后，从设备房间打开设备详情。

从插件目录的上一级运行打包命令。独立仓库可以随附 SDK、契约库、清单 Schema 和打包脚本。

```powershell
python package.py flydigi-cooler
```

协议参考 [飞智 BLE 状态与命令资料](https://raw.githubusercontent.com/a923946240/flydigi-bs2pro/v0.1.1/protocol/protocol.go) 和 [BS2 Pro 灯效数据说明](https://raw.githubusercontent.com/a923946240/flydigi-bs2pro/v0.1.1/protocol/rgb.go)。
