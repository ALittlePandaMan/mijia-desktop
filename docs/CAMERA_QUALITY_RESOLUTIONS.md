# 摄像头画质与码流去重

## 行为

- 详情、双镜头详情和监控墙使用同一套画质标签及尺寸记录。
- 画质菜单只显示型号支持的“超清、高清、流畅、自动”，不附带分辨率。高清和流畅使用不同的协议参数时，即便暂时解码出同样的宽高，仍保留两个选项。重复的超清档可按稳定尺寸合并。
- 最多保留 128 台设备的当前账号代次、家庭、型号、镜头和手动档位观测。标称尺寸、自动档和旧版磁盘读值不参与去重；不主动切换画质探测。
- 命令确认和视频边界分别处理。双镜头独立等待关键帧和稳定解码尺寸。切换前的帧及后台低码流不写入前台档位。

## 协议依据和边界

[公开的机型与码流记录](https://github.com/AlexxIT/go2rtc/blob/master/internal/xiaomi/DEVICES.md)和 [MISS 开流实现](https://github.com/AlexxIT/go2rtc/blob/master/pkg/xiaomi/miss/client.go)支持以下补充。流畅值为 1，自动值为 0。

| 高清请求值 | 新增型号 |
| --- | --- |
| 2 | `mijia.camera.v1`、`mijia.camera.v3`、`chuangmi.camera.ipc019`、`chuangmi.camera.v2`、`isa.camera.hlc7` |
| 3 | `chuangmi.camera.046c04`、`chuangmi.camera.72ac1`、`xiaomi.camera.c01a01`、`isa.camera.hlc9a`、`mxiang.camera.mod11` |

上述 10 款使用型号档案同步约束菜单、开流、切换和回读。`chuangmi.camera.72ac1` 单独登记，保留原有两路画质字段。`mijia.camera.v3` 的公开记录包含 1920×1080 和 640×360 两档，菜单不承诺实际分辨率。切换确认后仍持续收到低清尺寸时，保留既有单次重新开流限制。

112 款中有 60 款登记了独立高清档。其余保留原有可用档位。`chuangmi.camera.ipc016` 仅登记自动档，进入监控时使用自动档。TUTK/18 继续在开流时选择画质，云直播只读会话不提供实时切换。未核实的型号不根据型号相似性或镜头默认值推断高清参数。

归档原版标准摄像头插件 4433：
归档证据 `research/evidence/camera-original-standard-4433/module-1.js`。
`getQualityDisplayArray` 对 `chuangmi.camera.069a01`、`chuangmi.camera.069a02`、`xiaomi.camera.069a03` 使用 `[1,8,6]`，并依次绑定 MISS 画质 1、2、3。`getHighestVideoResolution` 公布索引 1 为 864×480，索引 6 为 2960×1666。该提取文件没有公布索引 8 在这些型号上的精确宽高，故保留首次解码后记录，不套用其他型号数值。

REA 静态 Evidence：`ev_f4921cbdfa811692398cf5096b5d7c023020ac5fe94d63ffca4b0cba583991d1`；摘要 `ev_3c8ea6f3fe16f8caf346bee9af318282ca339a7b541e1014e81f08a97d067612`。仅选取该模块，其他模块关系仍未分析，静态观察不等于实机验证。Evidence 已导出 `.tools/camera-quality-resolution-rea.json`。未执行原版插件代码。

## 验证范围

离线测试覆盖画质档位合并以及从过渡帧、后台码流和旧记录中隔离已确认尺寸。真实摄像头的档位与码率按型号验收。

## 双镜头核查

实时媒体档案包含 112 个型号，其中 22 个有实时双镜头配置。SD 档案包含 95 个型号，其中 11 个使用双通道数组请求。实时开流与画质切换覆盖所有已登记双镜头的 `videoquality` / `videoquality2`，每路独立处理帧、解码与失败状态。

| 型号 | 已有协议依据 | 仍缺的证据 |
| --- | --- | --- |
| `isa.camera.cw300d` | Hualai SD 索引及回看通道 0、10 | 此型号原版插件的实时双路标记、画质字段、对讲和云台绑定 |
| `xiaomi.camera.501dh` | Hualai SD 索引及回看通道 0、10 | 此型号原版插件的实时双路标记、画质字段、对讲和云台绑定 |

六个已登记双镜头型号记录了不同的镜头默认值 1、2，包括 `chuangmi.camera.068ac1`、`chuangmi.camera.111ae1`、`chuangmi.camera.111ac1`、`chuangmi.camera.075ae1`、`isa.camera.500dh` 和 `xiaomi.camera.082ac1`。档案中的默认值用于核对原版配置。仓库历史及现有插件证据尚未给出这些默认值与自动、流畅档位之间的分路映射，开流和切画质继续沿用现有请求值。

测试使用合成视频、模拟会话及本机回环传输。型号档案的验证结论来自静态证据和离线测试，真实设备各固件的码流、画质与执行结果需实机核验。

播放失败的阶段诊断、反馈机型和待取证型号见[摄像机兼容性核对与待取证清单](CAMERA_COMPATIBILITY_AUDIT.md)。
