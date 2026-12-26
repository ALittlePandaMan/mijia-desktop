# 摄像机兼容性核对与待取证清单

核对基于本地摄像机档案、协议测试、MIoT 描述夹具、兼容性资料和 Git 历史。公开目录中仍有型号缺少实时媒体、SD 或云回看档案。各表列出了这些型号以及已登记机型仍需补齐的证据。

## 休眠、隐私和播放诊断

明确的隐私禁止会停止播放和唤醒。读取休眠或隐私属性返回操作超时（`-704083036`）时，每次检查最多补读一次同一属性。状态仍未知时，只有主动播放、手动重试或主动启动监控才可尝试一次媒体协商。未知状态不能解除已确认的隐私锁，不能触发唤醒或云直播。自动重连和后台刷新不会使用主动播放许可。

播放错误可打开 **脱敏诊断**，预览后可复制 JSON。属性读取和 MISS 协商分别记录阶段及数字业务码。报告中的关联值仅在本份文件内可对照。统计字段仅在相应阶段确实已观测到时写入。

| 样本 | 变更与证据边界 |
| --- | --- |
| `chuangmi.camera.026c05` | 公开 UDP 样本的周期停顿由每秒 CS2 保活缓解。客户端同时验证 TCP 帧头和 UDP 媒体 ACK，真机仍待验证。见 [UDP 保活修复](https://github.com/AlexxIT/go2rtc/pull/2755)。 |
| `chuangmi.camera.081ae2` | 仅对公开报告的 `5.3.2_0808` 固件使用 16 kHz 单声道、40 ms Opus 帧。其他固件继续走已有配置。见 [C700 对讲样本](https://github.com/AlexxIT/go2rtc/pull/2778)。 |
| `midr.camera.bw400`（BW500） | [公开规格](https://home.miot-spec.com/spec/midr.camera.bw400)确认 12.1 可读写。仅在自有设备主动播放、隐私明确允许且视频协商拒绝码为 -3 时，读取一次合法夜视值并原值写回一次。收到成功回执后等待 5 秒，重新协商一次。唤醒效果仍待实机确认。 |
| `midr.camera.bw300` | 公开样本在媒体低功耗拒绝后，通过原值回写 `banya-ipc.camera-night-shot`（兼容已核实的 `night-shot`） 唤醒媒体核。仅精确型号、明确允许的隐私状态、主动播放、明确归属和匹配的新鲜合法返回一起成立时才执行。保留云台、对讲和 SD 为未核实。见 [电池摄像机样本](https://github.com/AlexxIT/go2rtc/pull/2512)。 |
| `xiaomi.camera.bw701a` | 同属 `banya-ipc` 太阳能 4G 低功耗双摄平台；[公开规格 v2/v3](https://home.miot-spec.com/spec/xiaomi.camera.bw701a) 确认全局电源 `25.1` 与夜视属性 `2.3`（`camera-control.night-shot`，`0..=2` 可读写）。仅在自有设备主动打开/重试、全局电源明确允许且 MISS 协商返回 `-3` 或 `-5` 时，读取一次合法夜视值并原值写回一次，等待 5 秒后重新协商一次。实机唤醒与双镜头能力仍待实机确认。 |

同一有效账号及家庭中的详情和监控可共享直播连接。附加观看者使用独立的有界队列，控制留在原会话。明确隐私禁止会停止该连接。现有录像文件保持原样。

## 优先一 · 播放失败反馈

| 型号 | 已核对 | 待补脱敏样本 |
| --- | --- | --- |
| `chuangmi.camera.ipc019` · 小米智能摄像机 云台版 | `4.3.9_0448` 通过档案的 `3.5.5_0399` 门限，使用登记的自动、流畅、高清档。云返回 `-6` 的具体步骤仍待确认。 | 客户端状态区显示的阶段和业务码，设备属于自有家庭、共享家庭或单独分享中的哪一类，以及该型号该固件的原版 RN 视频配置。目录与协商失败分别记录。 |
| `chuangmi.camera.039a01` · 小米智能摄像机2 云台版 | 档案已有 MISS、云台与 PCMA 16 kHz 对讲。市场名称相近的反馈需用公开型号确认。 | 同一会话的阶段码、协议号、是否收到首个关键帧，以及解码器是否呈现首帧。 |
| `chuangmi.camera.079ac1` · 小米智能摄像机 4 4K | 档案已有 4K、480P 和自动档，以及云台、OPUS 16 kHz 和 SD 回看。黑屏目前无法归到传输、取帧或呈现。 | 原版 RN 中自动与低清的开流字段，以及同固件成功与失败的编码号、首个关键帧和首帧呈现结果。 |

## 优先二 · 已知能力与特定缺口

| 型号 | 已有证据 | 需补原版 RN 模块或协议样本 |
| --- | --- | --- |
| `chuangmi.camera.ipc019`、`chuangmi.camera.ipc009` | 各自的固件门限、自动及流畅档、SD 档案。`ipc019` 另有高清档。 | 云台动作绑定与入参，对讲开关、编码和采样率。保留两款机型各自的固件信息。 |
| `mijia.camera.v1` | 固件门限、实时画质与 SD 档案。 | 仍需独立的对讲和云台绑定证据。 |
| `mijia.camera.v3` | 保留 `3.5.1_0070` 固件门限、画质和 SD 档案。米家客户端有该机型的音频上行处理。 | 固定镜头。对讲实测范围见下方验收记录。 |
| `isa.camera.cw300d`、`xiaomi.camera.501dh` | Hualai SD 回看使用通道 0、10。 | 实时开流字段与镜头标志位、每路画质和默认值映射、云台及对讲绑定。 |
| `chuangmi.camera.019e04`、`lumi.camera.aq1` | 本地 MIoT 描述含摄像机属性。`aq1` 另有 P2P 起停服务声明。 | 原版 RN 的实际传输、开流选择与结果结构。描述里的 P2P 服务不足以识别实时协议。 |

## 优先三 · 剩余目录机型

批量收集时按下列型号核对 RN 包与固件。先确认协商和传输，随后核对画质、SD、镜头、云台及对讲。遇到 TUTK、MTP 或厂商私有云时，记录已验证的协议号和插件入口，将接入工作按实际传输归类。

| 型号前缀 | 待取证型号 |
| --- | --- |
| `chuangmi`（21） | `chuangmi.camera.021e02`、`chuangmi.camera.025b02`、`chuangmi.camera.038a02`、`chuangmi.camera.040a02`、`chuangmi.camera.042a02`、`chuangmi.camera.055c02`、`chuangmi.camera.065ac1`、`chuangmi.camera.066a01`、`chuangmi.camera.086ac1`、`chuangmi.camera.27a02`、`chuangmi.camera.ipc004b`、`chuangmi.camera.ipc007b`、`chuangmi.camera.ipc010`、`chuangmi.camera.ipc013d`、`chuangmi.camera.ipc019b`、`chuangmi.camera.ipc019e`、`chuangmi.camera.v3`、`chuangmi.camera.v4`、`chuangmi.camera.v5`、`chuangmi.camera.v6`、`chuangmi.camera.xiaobai` |
| `xiaovv`（33） | `xiaovv.camera.bp340`、`xiaovv.camera.bq36`、`xiaovv.camera.c1`、`xiaovv.camera.c12k`、`xiaovv.camera.fj12`、`xiaovv.camera.fj20`、`xiaovv.camera.fjcam2`、`xiaovv.camera.fjcam3`、`xiaovv.camera.fjcam4`、`xiaovv.camera.fjcam5`、`xiaovv.camera.fjcam6`、`xiaovv.camera.lamp`、`xiaovv.camera.p1`、`xiaovv.camera.p12l`、`xiaovv.camera.p94mp`、`xiaovv.camera.ptz`、`xiaovv.camera.q1`、`xiaovv.camera.q12`、`xiaovv.camera.q2`、`xiaovv.camera.q24mp`、`xiaovv.camera.q2lite`、`xiaovv.camera.q8`、`xiaovv.camera.svp940`、`xiaovv.camera.xv4g2`、`xiaovv.camera.xva3`、`xiaovv.camera.xvb4`、`xiaovv.camera.xvcb2`、`xiaovv.camera.xvcb3`、`xiaovv.camera.xvd5`、`xiaovv.camera.xvsnowman`、`xiaovv.camera.xvvc02`、`xiaovv.camera.xvvc04`、`xiaovv.camera.xvvc12` |
| `isa`（6） | `isa.camera.hl5`、`isa.camera.hlc6`、`isa.camera.hlv3c`、`isa.camera.isc5`、`isa.camera.panjd1`、`isa.camera.qf3` |
| `mxiang`（3） | `mxiang.camera.moc001`、`mxiang.camera.mwc10`、`mxiang.camera.mwc11` |
| 其他（10） | `careco.camera.650`、`fimi.camera.c1`、`imou99.camera.tp2`、`loock.camera.c1k`、`lumi.camera.gwagl01`、`midr.camera.bw400`、`miir.camera.ir01`、`qcy.camera.c1pro`、`xiaomi.camera.bw701a`、`yunyi.camera.v1` |

提交样本时保留公开型号、固件、入口、阶段、数字代码和必要的字段结构。移除账号和设备标识、凭据、签名、密钥、地址与私人画面。自动化验证使用模拟请求和合成视频。

## MISS over TUTK 直连

小米云返回协议 1 时，客户端从当前账号的设备目录取得摄像机局域网地址，使用同一个 MISS 媒体会话播放。Windows 单播无应答时，客户端可通过与目标同子网的已选接口发起一次定向广播。协议 4 继续使用 CS2。公开参考实现生成的合成字节向量用于校验报文转换。回环检查覆盖握手取消、会话代际隔离、认证消息帧格式、初始握手窗口结束后的保活和媒体 ACK，以及拦截其他源端口的消息。分片夹具覆盖单帧内有界乱序重组、去重和序号回绕。运动视频夹具使用本机 FFmpeg 生成 H.264、HEVC 与 PCMA 源，校验关键帧和后续帧经重组、解密和 TS 封包后逐帧一致。

| 机型 | 公开依据 | 用户测试时要核对的范围 |
| --- | --- | --- |
| `mijia.camera.v1`、`mijia.camera.v3`、`chuangmi.camera.ipc016` | 有 MISS/TUTK/25 样本 | 回传脱敏诊断以核对协商代际、首次应答端口切换与持续出流。 |
| `chuangmi.camera.v2` | 已报道 4.0.9 使用 MISS/TUTK/25，3.3.6 和 3.4.5 使用 Legacy/TUTK/18 | 核对 4.0.9 及后续出现场景的协商结果、认证和持续媒体。Legacy 继续诊断。 |
| `chuangmi.camera.ipc019` | 有 CS2/TCP 与 MISS/TUTK/25 样本 | 保持 CS2 路径，按真实协商结果区分两个传输。 |
| `chuangmi.camera.ipc009` | 有 MISS/TUTK/UDP 出包证据及帧间持续解码失败的报告 | 核实会话代际及连续参考帧。 |
| `isa.camera.df3`、`isa.camera.isc5c1` | 有 MISS/TUTK/18 样本。`df3` 的已知 MISS 样本为 5.5.1_1025 | 回传实际固件的鉴权、开流画质和音视频时间戳。 |

参考 [go2rtc v1.10.0 设备表](https://github.com/AlexxIT/go2rtc/blob/v1.10.0/internal/xiaomi/DEVICES.md)、[TUTK 实现](https://github.com/AlexxIT/go2rtc/tree/v1.10.0/pkg/tutk)、[MISS 播放实现](https://github.com/AlexxIT/go2rtc/blob/v1.10.0/pkg/xiaomi/miss/client.go)及 [ipc009 连续解码反馈](https://github.com/AlexxIT/go2rtc/issues/2442)。

局域网直播覆盖 TUTK/25 和上述两项有依据的 MISS/TUTK/18。TUTK/18 画质在开流时选定。TUTK/18 保持关闭对讲和云台。TUTK/25 另按设备档案和本次会话判断。两种 TUTK 传输都不开放 SD 控制。旧版鉴权、其他未经验证的 TUTK 代际、Agora 和 MTP 保留原有诊断边界。

### 对讲与云台验收

设备档案决定候选能力。当前账号必须有控制权限，且本次原生会话必须已通过鉴权。只读共享、被动镜像、云直播和回看均不授予直播对讲或云台权限。双镜头详情中，排列顺序不会改变方向键对应的云台镜头。

| 公开型号 | 当前配置 | 依据与实机缺口 |
| --- | --- | --- |
| `chuangmi.camera.036a02`、`chuangmi.camera.046d02` | 四向云台。分别沿用 PCMA 8 kHz 和 Opus 16 kHz。 | 两个型号的原有配置不同，不能只按 Y2 商品名套用。 |
| `chuangmi.camera.046b02` | 四向云台和 Opus 16 kHz 测试配置。 | 米家 11.9.623 设备目录将这三款列为同系列，`046d02` 的型号说明记录了从 `046b02` 改动云存储方案。同系列资料不能证明所有固件的上行编码和方向应答一致。 |
| `mijia.camera.v3` | PCMA 8 kHz 测试配置，云台关闭。 | 米家 11.9.623 有该机型的语音发送处理。公开媒体描述和下行样本只佐证 G.711 语音能力。上行验收以扬声器实际出声为准。 |

CS2 沿用原生语音通道。TUTK/25 在同一会话内等待扬声器开启应答和反向音频订阅，两个条件都满足后才发送加密语音。取消、超时、切换账号或会话结束时释放麦克风。未确认的开启请求不会自动重发。视频下行暂时没有声音时仍单独判断上行能力。

云台方向键每次点按只提交一条指令。方向应答不带请求编号。如果上一条尚未确认，或者应答超时，用户仍可继续点按。该连接后续只记录提交结果，忽略无法对应的应答，不推断镜头位置，也不重放之前的动作。实测时应在同一次直播中检查连续同向点按、换向以及间隔 8 秒以上再次点按。

2026-12-13 实测反馈确认，标准 Y2 与固定镜头小米米家智能摄像机的局域网详情页、监控墙及已能出画的原生远程连接均可对讲。该结果只覆盖本次受测设备和可用路径。初版 Y2 只能完成第一次转动。修复版在同一次直播中通过了同向连续点按、换向和等待 9 秒后再次点按的实机复测。

自动化仅用合成音频和回环对端。人工验收时，在同一局域网和已经能出画的原生跨网路径分别检查详情页与监控墙的通话。用短句确认摄像机扬声器实际出声，结束后确认收音停止、视频持续播放。Y2 仅在详情页逐次点按四个方向，并确认固定镜头无可用方向键。

### TUTK/25 局域网直连与跨网策略

当前版本将旧款 TUTK 摄像机收敛为**局域网直连优先（暂不启用跨网 TUTK 打洞与 UDP 中继）**：中国大陆账号收到有效的 `vendor=1` 连接资料后，直接按同子网局域网路径发起 UDP 发现与 MISS/Legacy 握手；跨网或无可用局域网路径时立即返回明确提示，同时保留已核实的云直播备用回退（如 `chuangmi.camera.ipc009`、`mijia.camera.v3`）。下方保留先前针对跨网目录、会合与中继协议的静态取证记录及离线单元测试说明。

区域选择与引导地址依据本地米家 Android 客户端的 `TUTK_SDK_Set_Region` 和 `GetMasterFallbackIp`。目录请求及响应格式依据 `AddUDPQueryDeviceInfoTask` 和 `_IOTC_Packet_Handler`，会合和打洞流程还参照 [go2rtc 的会话建立实现](https://github.com/AlexxIT/go2rtc/blob/v1.10.0/pkg/tutk/session0.go)。客户端使用同一 UDP 套接字，限制候选数，核对来源、设备与会话，随后执行原有 MISS 签名鉴权。测试用本地回环代替区域服务、接入节点和摄像机。公网节点可达性、固件实际应答和不同 NAT 下持续出图均需真机验收。

TUTK/25 接收先还原 16 字节包头。第 4 字节最低位为 1 时只再处理 48 字节，保留后面的目录记录和会合应答中的会话字段。目录解析只读取声明长度内的数据，截断、错误来源、不匹配的设备或会话继续拒绝。依据为本地米家 Android `libIOTCAPIs.so`（SHA-256 `daef4adb7f4f25f455676a17e50edb193203f86ef90537635e6fa47213249384`，AArch64 `0x2b6e4` 至 `0x2b744`）及 [go2rtc 的分段处理](https://github.com/AlexxIT/go2rtc/blob/v1.10.0/pkg/tutk/crypto.go)。离线测试覆盖整包、前缀和目录填充，并贯穿回环会合、穿透、MISS 鉴权和媒体读取。

远程失败时查看 `transport.remote_probe`。若随后走云直播，原记录移至 `prior_error.transport.remote_probe`。计数只属于最后一次失败的阶段。`sent` 表示本机已将数据报交给系统，`target_replies` 统计指定来源的应答，`changed_ports` 统计来源端口变化且未采用的回包，`prefix_replies` 和 `matching_replies` 分别统计前缀模式及设备标识匹配。`setup_error`、`io_error` 只列固定类别。无回包时 Windows 可报告只读防火墙策略，未获取的字段省略。无回复不能单独证明防火墙阻断。云播放列表的 HTTP 403 也不能判断 TUTK 中继权限。

大陆区优先解析米家目录服务名，最多选择三个公网 IPv4 地址。解析超时、失败或仅返回内网及代理保留地址时，使用 2026-12-13 由两处公共 DNS 核对的同一服务地址快照。只缓存目录地址，未缓存设备标识。脱敏诊断的 `directory_source` 与 `directory_count` 记录解析结果类别与地址数。目录无响应时没有可用的中继节点。

在取得会合节点且远程直连无响应时，客户端可向同一节点申请 TUTK/25 UDP 中继。申请与会话分配分别记为 `relayRequest` 和 `relaySession`，`direct_phase` 保留上一步无响应的阶段，`relay_status` 记录固定状态。只有服务端明确准许且设备、随机会话和分配标识匹配时才开始 MISS 握手。休眠、鉴权拒绝和取消会终止连接。中继不增加设备权限，不能替代云直播授权。

封装核对了 MuMu 中米家 11.9.623 与本地样本的两份同哈希原生库。另参考 [公开的旧版 IOTC 帧格式](https://github.com/zmerlynn/seestar-spec/blob/v1/spec/transport/iotc/framing.md) 和 [中继授权与分配流程](https://github.com/zmerlynn/seestar-spec/blob/v1/spec/auth/cloud-auth/relay.md)。这些资料描述其他设备，不能证明米家生产服务已授权。测试限回环模拟 UDP 直连与中继，不覆盖 TCP 中继、新版传输或公网实机，参见 [TUTK 连接与服务说明](https://www.throughtek.cn/help-p2pConnection/)。

诊断预览和 JSON 按已观测情况记录协商协议与代际、路径、候选数、同子网标记、握手与首帧耗时，以及分开的收包、重组丢弃和队列丢帧。测试使用本地回环与合成媒体。真机播放仍待用户测试。


### 中继地址和旧版 TUTK 取证

- 米家 11.9.623 的 `libIOTCAPIs.so`（SHA-256 `daef4adb7f4f25f455676a17e50edb193203f86ef90537635e6fa47213249384`，REA `ev_ddfc6a291faacdfedbf16e43b531bccf308647e4df13f698c2ca5e9dbd8e845c`）的 `_IOTC_Packet_Handler` 在 `0xdfb8` 处理 `0x0303` 分配并在 `0x166d4` 附近组成确认。确认发回原回包来源。内置测试验证虚构的包体地址、异源分配、旧 SID 和错误分配标识无法改变连接。
- 本机 `libAVAPIs.so`（REA `ev_8e0494cc0be4b80c224b62b76620bf05d305e7363eb6d4efc98f7dc809c9e22a`）含 AV 鉴权、音视频接收和控制入口。`libmiss.so`（REA `ev_980e1d3edc83fbb6e7b43e30e28528c94274ace64082b40d9c8d9435d41e6636`）可核对 MISS 接口。导出表不能确定特定摄像机固件走了哪些入口。
- `chuangmi.camera.ipc009` 的标准 HLS 绑定已核对 Spec `chuangmi-ipc009:1` 的 Alexa 状态及 Google Home 开流和停止动作。仅对同一自有设备、隐私已确认允许且处于清醒状态授予一次兜底尝试。MISS 画质值继续使用档案的自动与流畅。需要实际媒体或原版设置样本才能补入其他档位。[ipc009 规格](https://home.miot-spec.com/spec/chuangmi.camera.ipc009) · [ipc009 帧间播放报告](https://github.com/AlexxIT/go2rtc/issues/2442)
- 自有摄像机（保留独立唤醒流程的电池机型除外）的标准 MISS 协商明确返回 `-6` 时，使用新密钥请求一次 `devicepass`。仅报告签名、密码或未知模式。密码只用于识别响应模式。小白 1080P 云台版 `chuangmi.camera.v3` 允许无密码的传输探测并保留错误阶段。已查的本地样本和公开资料缺少该机型的原版 AV 登录、开流和加密帧结构。[小白 v3 规格](https://home.miot-spec.com/spec/chuangmi.camera.v3) · [小白 v3 的 go2rtc 功能请求](https://github.com/AlexxIT/go2rtc/issues/2171)
- `chuangmi.camera.v2` 的 3.3.6、3.4.5 和独立型号 `chuangmi.camera.xiaobai` 使用已知 TUTK/18 Legacy 格式。客户端按已证实的指令和媒体格式支持签名分支。所有 Legacy 密码凭据都在响应分类后释放。旧代际专用中继和受保护的密码 AV 握手仍需原版依据。[go2rtc 机型记录](https://github.com/AlexxIT/go2rtc/blob/v1.10.0/internal/xiaomi/DEVICES.md) · [Legacy 播放代码](https://github.com/AlexxIT/go2rtc/blob/v1.10.0/pkg/xiaomi/legacy/client.go) · [会话格式](https://github.com/AlexxIT/go2rtc/blob/v1.10.0/pkg/tutk/session16.go)

测试使用 Mock 云、回环 UDP 与合成画面。原版库指令和回环结果只验证各自对应的代码路径，跨网授权、设备固件和实机持续出画需独立核对。

### MISS/TUTK 连接失败诊断

实机反馈的旧报告仅含协商结果 `returned_vendor: 1` 及 `transport` 阶段。它能确认客户端选择了 MISS/TUTK，无法确定当时的网络路径、UDP 回包或鉴权结果。

- 新报告仍使用 `schema_version: 1`。查看 `diagnostic.kind`、`transport.phase`、`network_path`、`same_subnet` 和 `candidates_count` 可区分选路、发现、握手和鉴权。CS2 在首帧前建连失败也保留协议号 4。
- 目标地址确认无同子网时直接结束局域网尝试。Windows 仅在验证到唯一接口时发送一次定向广播。等排名接口使用最多两条各自绑定的同网单播路径，同样受单次建连预算限制。收到目标 UDP 数据后，仅保留安全报头类别、代际、分桶长度和计数。客户端先验证发现格式，再绑定对端端口并执行 MISS 鉴权。
- `arp_reachable` 是选定接口上、有限诊断时间内的邻居可达结果。`firewall_enabled`、`outbound_default_blocked` 和 `firewall_block_rule` 是可判定的 Windows 防火墙配置线索。缺失表示未能判定。Windows 和其他安全软件的实际 UDP 过滤仍需现场核实。
- `chuangmi.camera.v2` 的 `4.0.9` 和 `4.0.9_0000` 按同一固件门限处理。此前可验证的机型能力和厂商控制范围沿用原档案。

### 双摄系统解码首批数据

长合成视频的监控串测中，详情页副镜头的模拟 IPC 已读完数据，Windows 浏览器的 MSE 在 12 秒内从未收到可追加的分段。定位到客户端先收到了首批媒体，再打开系统播放器的 IPC 输入。系统解码现在会在输入就绪时顺序接收该镜头原有的有界启动缓存，软件解码仍使用同一份缓存。首帧呈现、超时预算、主副镜头隔离和原始录像策略保持现有契约。
