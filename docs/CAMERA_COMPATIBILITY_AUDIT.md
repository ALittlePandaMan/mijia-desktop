# 摄像机兼容性核对与待取证清单

核对基于本地摄像机档案、协议测试、MIoT 描述夹具、兼容性资料和 Git 历史。公开目录的 138 个摄像机型号中，78 个尚未出现在实时媒体、SD 或云回看档案。现有本地证据不足以为这些型号新增媒体档案，也不足以为下列已登记型号新增缺失能力。

## 优先一 · 播放失败反馈

| 型号 | 已核对 | 待补脱敏样本 |
| --- | --- | --- |
| `chuangmi.camera.ipc019` · 小米智能摄像机 云台版 | `4.3.9_0448` 通过档案的 `3.5.5_0399` 门限，使用登记的自动、流畅档。云返回 `-6` 的具体步骤仍待确认。 | 客户端状态区显示的阶段和业务码，设备属于自有家庭、共享家庭或单独分享中的哪一类，以及该型号该固件的原版 RN 视频配置。目录与协商失败分别记录。 |
| `chuangmi.camera.039a01` · 小米智能摄像机2 云台版 | 档案已有 MISS、云台与 PCMA 16 kHz 对讲。市场名称相近的反馈需用公开型号确认。 | 同一会话的阶段码、协议号、是否收到首个关键帧，以及解码器是否呈现首帧。 |
| `chuangmi.camera.079ac1` · 小米智能摄像机 4 4K | 档案已有 4K、480P 和自动档，以及云台、OPUS 16 kHz 和 SD 回看。黑屏目前无法归到传输、取帧或呈现。 | 原版 RN 中自动与低清的开流字段，以及同固件成功与失败的编码号、首个关键帧和首帧呈现结果。 |

## 优先二 · 已知能力与特定缺口

| 型号 | 已有证据 | 需补原版 RN 模块或协议样本 |
| --- | --- | --- |
| `chuangmi.camera.ipc019`、`chuangmi.camera.ipc009` | 各自的固件门限、自动及流畅档、SD 档案。 | 云台动作绑定与入参，对讲开关、编码和采样率。保留两款机型各自的固件信息。 |
| `mijia.camera.v1`、`mijia.camera.v3` | 各自的固件门限、实时画质与 SD 档案。 | 按型号确认有无云台或对讲入口，若存在则补其实际绑定。 |
| `isa.camera.cw300d`、`xiaomi.camera.501dh` | Hualai SD 回看使用通道 0、10。 | 实时开流字段与镜头标志位、每路画质和默认值映射、云台及对讲绑定。 |
| `chuangmi.camera.019e04`、`lumi.camera.aq1` | 本地 MIoT 描述含摄像机属性。`aq1` 另有 P2P 起停服务声明。 | 原版 RN 的实际传输、开流选择与结果结构。描述里的 P2P 服务不足以识别实时协议。 |

## 优先三 · 剩余目录机型

批量收集时按下列型号核对 RN 包与固件。先确认协商和传输，随后核对画质、SD、镜头、云台及对讲。遇到 TUTK、MTP 或厂商私有云时，记录已验证的协议号和插件入口，将接入工作按实际传输归类。

| 型号前缀 | 待取证型号 |
| --- | --- |
| `chuangmi`（23） | `chuangmi.camera.021e02`、`chuangmi.camera.025b02`、`chuangmi.camera.038a02`、`chuangmi.camera.040a02`、`chuangmi.camera.042a02`、`chuangmi.camera.055c02`、`chuangmi.camera.065ac1`、`chuangmi.camera.066a01`、`chuangmi.camera.086ac1`、`chuangmi.camera.27a02`、`chuangmi.camera.ipc004b`、`chuangmi.camera.ipc007b`、`chuangmi.camera.ipc010`、`chuangmi.camera.ipc013d`、`chuangmi.camera.ipc016`、`chuangmi.camera.ipc019b`、`chuangmi.camera.ipc019e`、`chuangmi.camera.v2`、`chuangmi.camera.v3`、`chuangmi.camera.v4`、`chuangmi.camera.v5`、`chuangmi.camera.v6`、`chuangmi.camera.xiaobai` |
| `xiaovv`（33） | `xiaovv.camera.bp340`、`xiaovv.camera.bq36`、`xiaovv.camera.c1`、`xiaovv.camera.c12k`、`xiaovv.camera.fj12`、`xiaovv.camera.fj20`、`xiaovv.camera.fjcam2`、`xiaovv.camera.fjcam3`、`xiaovv.camera.fjcam4`、`xiaovv.camera.fjcam5`、`xiaovv.camera.fjcam6`、`xiaovv.camera.lamp`、`xiaovv.camera.p1`、`xiaovv.camera.p12l`、`xiaovv.camera.p94mp`、`xiaovv.camera.ptz`、`xiaovv.camera.q1`、`xiaovv.camera.q12`、`xiaovv.camera.q2`、`xiaovv.camera.q24mp`、`xiaovv.camera.q2lite`、`xiaovv.camera.q8`、`xiaovv.camera.svp940`、`xiaovv.camera.xv4g2`、`xiaovv.camera.xva3`、`xiaovv.camera.xvb4`、`xiaovv.camera.xvcb2`、`xiaovv.camera.xvcb3`、`xiaovv.camera.xvd5`、`xiaovv.camera.xvsnowman`、`xiaovv.camera.xvvc02`、`xiaovv.camera.xvvc04`、`xiaovv.camera.xvvc12` |
| `isa`（7） | `isa.camera.df3`、`isa.camera.hl5`、`isa.camera.hlc6`、`isa.camera.hlv3c`、`isa.camera.isc5`、`isa.camera.panjd1`、`isa.camera.qf3` |
| `mxiang`（3） | `mxiang.camera.moc001`、`mxiang.camera.mwc10`、`mxiang.camera.mwc11` |
| 其他（10） | `careco.camera.650`、`fimi.camera.c1`、`imou99.camera.tp2`、`loock.camera.c1k`、`lumi.camera.gwagl01`、`midr.camera.bw400`、`miir.camera.ir01`、`qcy.camera.c1pro`、`xiaomi.camera.bw701a`、`yunyi.camera.v1` |

提交样本时保留公开型号、固件、入口、阶段、数字代码和必要的字段结构。移除账号和设备标识、凭据、签名、密钥、地址与私人画面。自动化验证使用模拟请求和合成视频。
