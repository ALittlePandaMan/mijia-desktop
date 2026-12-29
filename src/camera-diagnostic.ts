import type {AppError,CameraDiagnostic,CameraNetworkDiagnostic,DeviceContext} from './types';
import type {CameraMediaEvidence} from './camera-types';
import {PlaybackTrace,type PlayerMode} from './camera-playback-trace';

const labels:Record<CameraDiagnostic['stage'], string> = {
 spec:'摄像机描述读取失败',
 power:'摄像机休眠状态读取失败',
 wake:'摄像机媒体唤醒失败',
 homeInventory:'家庭摄像机目录读取失败',
 sharedInventory:'共享摄像机目录读取失败',
 negotiation:'小米视频协商失败',
 legacyCredentials:'旧版摄像机鉴权信息读取失败',
 transport:'摄像机视频传输连接失败',
 mediaPacket:'摄像机视频包格式无效',
 cloudStart:'云直播请求失败',
 cloudReceipt:'云直播开流响应异常',
 cloudPlaylist:'云直播列表读取失败',
 cloudSegment:'云直播分片读取失败',
};

const cloudLiveMessages=new Map([
 ['videoCloudLiveUnavailable','此摄像机暂时无法使用云直播。'],
 ['videoCloudLiveDenied','小米云未授权本次直播。'],
 ['videoCloudLiveTimeout','等待云直播画面超时。'],
 ['videoCloudLiveFormat','云直播返回的媒体格式暂不支持。'],
]);
const diagnosticKinds = new Set([
 ...cloudLiveMessages.keys(),
 'cloud','network','protocol','permissionDenied','forbidden','authExpired','offline',
 'cameraOff','cameraInUse','cameraPrivacyUnknown','videoUnsupported','videoCloudRejected','videoCloudNetwork',
 'videoCloudService','videoNegotiationInvalid','videoLegacyCredentials','videoLegacyUnsupported','videoProtocolUnsupported','videoProtocol',
 'videoTransportUnavailable','videoNetwork','videoConnectTimeout','videoAuthTimeout','videoAuthRejected',
 'videoTutkRemoteUnavailable','videoTutkDiscoveryMismatch','videoCodecUnsupported','videoLensChannelUnsupported',
 'videoMediaPacketInvalid','videoDecode','videoReadTimeout','videoPresentationTimeout','videoRuntime',
 'videoDecoderStart','videoRender','videoPacketLoss','videoQualityRestore',
]);

const networkPaths=['missingHost','crossSubnet','onLink','ambiguous','noOnLink','unknown'] as const;
const networkPhases=['route','discovery','directory','rendezvous','punch','relayRequest','relaySession','handshake','authentication'] as const;

const legacyMode=(value:unknown)=>(['signed','password','unknown'] as const).find(mode=>mode===value);
const remoteEligibility=(value:unknown)=>(['eligible','region','firmware','peerFormat'] as const).find(reason=>reason===value);

function parseRemoteProbe(value:unknown):CameraNetworkDiagnostic['remoteProbe'] {
 if(!value||typeof value!=='object')return;
 const data=value as Record<string,unknown>;
 // Three discovery rounds with at most three approved destinations per round.
 const sent=count(data.sent,9),sendErrors=count(data.sendErrors,9);
 const receiveErrors=count(data.receiveErrors,65535),otherSources=count(data.otherSources,65535);
 const changedPorts=count(data.changedPorts,65535),prefixReplies=count(data.prefixReplies,65535);
 const matchingReplies=count(data.matchingReplies,65535),elapsedMs=count(data.elapsedMs,0xffffffff);
 if(sent===undefined||sendErrors===undefined||sent+sendErrors>9||receiveErrors===undefined||
    otherSources===undefined||changedPorts===undefined||prefixReplies===undefined||
    matchingReplies===undefined||elapsedMs===undefined)return;
 const errors=['permissionDenied','unreachable','portUnreachable','timeout','other'] as const;
 return {sent,sendErrors,receiveErrors,otherSources,changedPorts,prefixReplies,matchingReplies,elapsedMs,
  setupError:sent===0?(['peerFormat','session','socket'] as const).find(kind=>kind===data.setupError):undefined,
  ioError:errors.find(kind=>kind===data.ioError)};
}

function parseNetwork(value:unknown):CameraNetworkDiagnostic|undefined {
 if(!value||typeof value!=='object')return;
 const data=value as Record<string,unknown>;
 if(data.transport!=='udp'||(data.route!=='lan'&&data.route!=='punch'&&data.route!=='relay'))return;
 const relay=data.route==='relay';
 const remote=data.route!=='lan';
 const phase=networkPhases.find(value=>value===data.phase);
 const probe=data.route==='punch'&&(phase==='directory'||phase==='rendezvous'||phase==='punch')
   ||relay&&(phase==='relayRequest'||phase==='relaySession');
 const lengths=data.unrecognizedLengths;
 const flag=(key:string)=>typeof data[key]==='boolean'?data[key] as boolean:undefined;
 return {
  transport:'udp',route:data.route,
  path:networkPaths.find(path=>path===data.path),
  phase,
  directorySource:remote?(['dns','dnsError','dnsTimeout','dnsFiltered'] as const).find(v=>v===data.directorySource):undefined,
  directoryCount:remote?count(data.directoryCount,3):undefined,
  directPhase:relay?(['rendezvous','punch'] as const).find(v=>v===data.directPhase):undefined,
  remoteEligibility:remoteEligibility(data.remoteEligibility),
  relayStatus:relay?(['pending','granted','allocated','unsupported','unavailable','timeout','denied'] as const).find(v=>v===data.relayStatus):undefined,
  sameSubnet:flag('sameSubnet'),
  candidatesCount:count(data.candidatesCount,255),
  targetReplies:count(data.targetReplies,65535),
  unrecognizedReplies:count(data.unrecognizedReplies,65535),
  unrecognizedLengths:Array.isArray(lengths)&&lengths.length===5
   &&Array.from(lengths).every(value=>count(value,65535)!==undefined)?Array.from(lengths):undefined,
  unidentifiedHeaders:count(data.unidentifiedHeaders,65535),
  tutkHeaders:count(data.tutkHeaders,65535),
  udpPortUnreachable:flag('udpPortUnreachable'),
  remoteProbe:probe?parseRemoteProbe(data.remoteProbe):undefined,
  arpReachable:flag('arpReachable'),
  firewallEnabled:flag('firewallEnabled'),
  firewallBlockRule:flag('firewallBlockRule'),
  outboundDefaultBlocked:flag('outboundDefaultBlocked'),
  inboundDefaultBlocked:flag('inboundDefaultBlocked'),
  inboundAllowRule:flag('inboundAllowRule'),
 };
}

function reofferedVendor(value:unknown,finalVendor?:number):1|3|6|undefined {
 if(value===1&&(finalVendor===4||finalVendor===undefined))return 1;
 return value===3||value===6?value:undefined;
}

export function parseCameraDiagnostic(value:unknown):CameraDiagnostic|undefined {
 if(!value||typeof value!=='object')return;
 const {stage,businessCode,protocolId,tutkVersion,network,initialVendor,legacyMode:rawMode}=value as Record<string,unknown>;
 if(typeof stage!=='string'||!Object.hasOwn(labels,stage))return;
 const result:CameraDiagnostic={stage:stage as CameraDiagnostic['stage']};
 if(typeof businessCode==='number'&&Number.isSafeInteger(businessCode)&&businessCode!==0)result.businessCode=businessCode;
 const wake=(value as Record<string,unknown>).batteryWake;
 if(wake==='profile'||wake==='submitted'||wake==='acknowledged'||wake==='renegotiated')result.batteryWake=wake;
 const vendor=positiveByte(protocolId);
 if(vendor!==undefined&&(stage==='negotiation'||stage==='transport'||stage==='mediaPacket'||stage.startsWith('cloud')&&vendor===1))result.protocolId=vendor;
 const mode=legacyMode(rawMode);
 if(mode&&(stage==='legacyCredentials'||vendor===1))result.legacyMode=mode;
 const first=reofferedVendor(initialVendor,result.protocolId);
 if(first!==undefined&&(stage==='negotiation'||result.protocolId!==undefined))result.initialVendor=first;
 if(vendor===1&&stage==='transport'){
  const version=positiveByte(tutkVersion);
  if(version!==undefined)result.tutkVersion=version;
  const evidence=parseNetwork(network);
  if(evidence)result.network=evidence;
 }
 return result;
}

export function cameraDiagnosticMessage(kind:string,value:unknown):string|undefined {
 const diagnostic=parseCameraDiagnostic(value);
 const cloud=cloudLiveMessages.get(kind);
 if(cloud&&(!diagnostic||!diagnostic.stage.startsWith('cloud')))return cloud;
 if(!diagnostic)return;
 const {stage,businessCode,protocolId,tutkVersion,network}=diagnostic;
 if(stage==='power'&&businessCode===-704083036)return '摄像机休眠状态读取超时（代码 -704083036）。';
 if(cloud&&kind==='videoCloudLiveDenied'){
  const title=stage==='cloudPlaylist'?'云直播列表访问被拒绝':stage==='cloudSegment'?'云直播分片访问被拒绝':'小米云未授权本次直播';
  return businessCode===undefined?`${title}。`:`${title}（代码 ${businessCode}）。`;
 }
 if(cloud&&(stage==='cloudPlaylist'||stage==='cloudSegment')){
  const subject=stage==='cloudPlaylist'?'云直播列表':'云直播分片';
  if(kind==='videoCloudLiveTimeout')return subject+'读取超时。';
  if(kind==='videoCloudLiveFormat')return subject+'格式不支持。';
  if(businessCode===404)return '未找到'+subject+'（代码 404）。';
 }
 if(kind==='videoProtocolUnsupported'&&tutkVersion!==undefined)return '此 TUTK 会话代际尚未接入（TUTK/'+tutkVersion+'）。';
 if(stage==='transport'){
  if(kind==='videoLegacyUnsupported')return diagnostic.legacyMode==='password'
   ?'此摄像机的旧版密码鉴权尚未接入。'
   :'已识别 TUTK 连接，旧版视频协议尚未接入。';
  if(protocolId===1){
   if(network?.route==='lan'&&(network.phase==='route'||network.phase==='discovery'&&network.targetReplies===0)){
    if(network?.remoteEligibility==='firmware')return '摄像机固件未满足 TUTK 远程连接条件。';
    if(network?.remoteEligibility==='region')return '当前账号地区尚未接入 TUTK 远程连接。';
    if(network?.remoteEligibility==='peerFormat')return '此摄像机的 TUTK 远程连接格式尚未接入。';
   }
   if(network?.route==='relay'&&kind==='videoTutkRemoteUnavailable'){
    if(network.relayStatus==='unsupported')return '此摄像机不支持 TUTK 中继。';
    if(network.phase==='relaySession')return '未获取到 TUTK 中继会话。';
    return 'TUTK 中继请求未完成。';
   }
   if(network?.route==='punch'&&kind==='videoTutkRemoteUnavailable'){
    if(network.phase==='directory')return '未获取到 TUTK 远程连接节点。';
    if(network.phase==='rendezvous')return '未获取到摄像机远程地址。';
    return '摄像机远程直连未建立。';
   }
   if(network?.route==='lan'&&network.sameSubnet===false&&network.path==='crossSubnet')return '旧款摄像机暂不支持跨网 TUTK 访问，请在同一局域网下观看。';
   if(kind==='videoTransportUnavailable'){
    if(network?.path==='missingHost')return '没有可用的摄像机局域网地址。';
    if(network?.path==='noOnLink'||network?.path==='unknown')return '无法确认到摄像机的局域网路径。';
    return '此摄像机需要可用的 TUTK 局域网连接。';
   }
   if(kind==='videoTutkDiscoveryMismatch')return '收到摄像机应答，但无法识别 TUTK 发现格式。';
  }
  if(kind==='videoConnectTimeout'){
   if(network?.phase==='discovery'&&network.targetReplies===0){
    if(network.firewallBlockRule===true)return '局域网摄像机连接超时，Windows 防火墙存在拦截规则，请在防火墙中放行「米家Desktop」后重试。';
    if(network.arpReachable===true&&network.firewallEnabled===true&&network.inboundDefaultBlocked===true&&network.inboundAllowRule===false){
     return '局域网摄像机连接超时，Windows 防火墙可能拦截了摄像机回包，请在防火墙中允许「米家Desktop」的局域网访问后重试。';
    }
    return '等待摄像机 UDP 发现应答超时。';
   }
   return network?.phase==='handshake'?'摄像机视频握手超时。':'连接摄像机超时。';
  }
  if(kind==='videoNetwork'||kind==='network')return '摄像机视频网络连接异常。';
  if(kind==='videoAuthTimeout')return '摄像机视频鉴权超时。';
  if(kind==='videoAuthRejected')return '摄像机拒绝了本次视频会话。';
  if(kind==='videoTransportUnavailable')return '没有可用的摄像机视频连接。';
 }
 if(kind==='videoProtocolUnsupported'&&protocolId!==undefined)return `视频传输协议尚未接入（协议 ${protocolId}）。`;
 if(kind==='videoNegotiationInvalid'&&stage==='negotiation'&&businessCode===undefined&&(protocolId===1||protocolId===4))return '小米服务返回的视频连接信息无效（协议 '+protocolId+'）。';
 const title=stage==='negotiation'&&kind==='videoCloudRejected'?'视频协商被拒绝'
  :stage==='negotiation'&&kind==='videoNegotiationInvalid'?'小米服务返回的视频连接信息无效'
  :labels[stage];
 return businessCode===undefined?`${title}。`:`${title}（代码 ${businessCode}）。`;
}


export type CameraReportTiming='requested'|'authenticated'|'firstMedia'|'firstRendered';
export type CameraReportIdentity={device?:string;home?:string;account?:string;base?:string};
type CameraReportSample={
 timings:Partial<Record<CameraReportTiming,number>>;
 error?:AppError;
 negotiated?:boolean;
 evidence?:CameraMediaEvidence;
 codec?:string;
 decoder?:PlayerMode;
 decodeStage?:string;
 sampleRate?:number;
 width?:number;
 height?:number;
 counters?:{decodeFailures?:number;queueDrops?:number;reassemblyDrops?:number;networkPackets?:number};
};
const timings:readonly CameraReportTiming[]=['requested','authenticated','firstMedia','firstRendered'];
const codecNames=new Set(['h264','h265','hevc','opus','pcma','aac','pcm']);
const playerModes=['system','opening','software','keyframe','failed'] as const;
const cs2LanStates=['direct','missingHost','offSubnet','noRoute','ambiguous','noReply','identityMismatch','connectionFailed','authenticationFailed'] as const;
const decoderStages=['keyframeTimeout','decodeFailed','decodeInput','decodeRender','decodeBackpressure','decodeProtocol','decodeClosed','staleContext',
 'runtime','start','decode','unsupported','format','timeout','network','render','policy'] as const;

function count(value:unknown,max=Number.MAX_SAFE_INTEGER):number|undefined {
 return typeof value==='number'&&Number.isSafeInteger(value)&&value>=0&&value<=max?value:undefined;
}

function positiveByte(value:unknown):number|undefined {
 const result=count(value,255);
 return result!==0?result:undefined;
}
function cloudReadReport(read:CameraMediaEvidence['cloudRead']){
 if(!read)return;
 const phase=['http','received','connect','response','body','timeout','size'].find(item=>item===read.phase);
 const attempts=count(read.attempts,6),elapsed=count(read.elapsedMs,0xffffffff),status=count(read.httpStatus,599);
 if(!phase||!attempts||elapsed===undefined)return;
 return {phase,attempts,elapsed_ms:elapsed,http_status:status!==undefined&&status>=100?status:undefined};
}
function relayReport(status:CameraNetworkDiagnostic['relayStatus'],unrecognized?:number){
 return {
  relay_status:status,
  relay_node:status==='allocated'?'allocationSource':undefined,
  relay_validation:status==='allocated'?'accepted':unrecognized?'unmatched':undefined,
 };
}
function transportReport(value:CameraMediaEvidence|undefined,diagnostic:CameraDiagnostic|undefined) {
 const cloud=value?.transport==='https'&&value.route==='cloud'&&value.protocolId===1&&value.videoOnly===true;
 const network=cloud?undefined:diagnostic?.network;
 const probe=network?.remoteProbe;
 const detail=network?{
  network_path:network.path,
  phase:network.phase,
  same_subnet:network.sameSubnet,
  candidates_count:network.candidatesCount,
  directory_source:network.directorySource,
  directory_count:network.directoryCount,
  direct_phase:network.directPhase,
  ...(network.route==='relay'?relayReport(network.relayStatus,network.unrecognizedReplies):{}),
  remote_eligibility:network.remoteEligibility,
  target_replies:network.targetReplies,
  unrecognized_replies:network.unrecognizedReplies,
  unrecognized_lengths:network.unrecognizedLengths,
  unidentified_headers:network.unidentifiedHeaders,
  tutk_headers:network.tutkHeaders,
  udp_port_unreachable:network.udpPortUnreachable,
  remote_probe:probe?{
   sent:probe.sent,send_errors:probe.sendErrors,receive_errors:probe.receiveErrors,
   other_sources:probe.otherSources,changed_ports:probe.changedPorts,prefix_replies:probe.prefixReplies,
   matching_replies:probe.matchingReplies,elapsed_ms:probe.elapsedMs,io_error:probe.ioError,setup_error:probe.setupError,
  }:undefined,
  arp_reachable:network.arpReachable,
  firewall_enabled:network.firewallEnabled,
  firewall_block_rule:network.firewallBlockRule,
  outbound_default_blocked:network.outboundDefaultBlocked,
  inbound_default_blocked:network.inboundDefaultBlocked,
  inbound_allow_rule:network.inboundAllowRule,
 }:undefined;
 if(!cloud&&value?.transport!=='tcp'&&value?.transport!=='udp')return network?{type:network.transport,route:network.route,tutk_version:diagnostic?.tutkVersion,...detail}:undefined;
 const route=value.route;
 const tutk=!cloud&&value.protocolId===1;
 return {
  type:value.transport,
  route:cloud?'cloud':route==='lan'||route==='punch'||route==='relay'?route:undefined,
  cloud_read:cloud?cloudReadReport(value.cloudRead):undefined,
  lan_status:value.protocolId===4?cs2LanStates.find(status=>status===value.lanStatus):undefined,
  first_packet_ms:count(value.firstPacketMs),
  tutk_version:tutk?positiveByte(value.tutkVersion):undefined,
  candidates_count:tutk?count(value.candidatesCount,255):undefined,
  same_subnet:tutk&&typeof value.sameSubnet==='boolean'?value.sameSubnet:undefined,
  client_start_ms:tutk?count(value.clientStartMs):undefined,
  first_control_ms:tutk?count(value.firstControlMs):undefined,
  first_video_packet_ms:tutk?count(value.firstVideoPacketMs):undefined,
  first_keyframe_ms:count(value.firstKeyframeMs),
  video_session_ready:typeof value.videoSessionReady==='boolean'?value.videoSessionReady:undefined,
  video_only:cloud?true:tutk&&typeof value.videoOnly==='boolean'?value.videoOnly:undefined,
  ...(tutk&&route==='relay'&&value.relayStatus==='allocated'?relayReport('allocated'):{}),
  ...detail,
  remote_eligibility:network?.remoteEligibility??(tutk?remoteEligibility(value.remoteEligibility):undefined),
 };
}

export async function cameraReport(identity:CameraReportIdentity,sample:CameraReportSample,playback?:PlaybackTrace,secondary?:PlaybackTrace){
 const report=projectReport(sample,playback,secondary);
 const key=await crypto.subtle.generateKey({name:'HMAC',hash:'SHA-256'},false,['sign']);
 const encoder=new TextEncoder();
 const identities:CameraReportIdentity={};
 for(const name of ['device','home','account','base']as const){
  const id=identity[name];
  if(typeof id!=='string'||!id||id.length>256)continue;
  const signature=await crypto.subtle.sign('HMAC',key,encoder.encode(JSON.stringify([name,id])));
  identities[name]=Array.from(new Uint8Array(signature).slice(0,16),item=>item.toString(16).padStart(2,'0')).join('');
 }
 const phase=parseCameraDiagnostic(sample.error?.cameraPriorDiagnostic)?.batteryWake??parseCameraDiagnostic(sample.error?.cameraDiagnostic)?.batteryWake;
 return {...report,identities,...(phase?{battery_wake:{phase,submitted:phase!=='profile',acknowledged:phase==='acknowledged'||phase==='renegotiated',renegotiated:phase==='renegotiated'}}:{})};
}

// This projection never needs identity input or a clipboard document.
function projectReport(sample:CameraReportSample,playback?:PlaybackTrace,secondary?:PlaybackTrace){
 const primaryTrace=playback?.snapshot(),secondaryTrace=secondary?.snapshot();
 const evidence=parseCameraDiagnostic(sample.error?.cameraDiagnostic);
 const transportEvidence=transportReport(sample.evidence,evidence);
 const timeline=timings.flatMap(stage=>{
  const ms=count(sample.timings[stage]);
  const cloudReceipt=stage==='authenticated'&&transportEvidence?.route==='cloud';
  return ms===undefined?[]:[{stage:cloudReceipt?'cloudReceipt':stage,ms}];
 });
 const prior=parseCameraDiagnostic(sample.error?.cameraPriorDiagnostic);
 const kind=sample.error?.kind;
 const safeKind=typeof kind==='string'&&diagnosticKinds.has(kind)?kind:undefined;
 const project=(item:CameraDiagnostic|undefined)=>{
  if(!item)return;
  const {stage,businessCode,protocolId,tutkVersion}=item;
  return {stage,...(businessCode===undefined?{}:{businessCode}),...(protocolId===undefined?{}:{protocolId}),
   ...(tutkVersion===undefined?{}:{tutkVersion})};
 };
 const diagnostic=project(evidence);
 const priorError=prior?.network&&(evidence?.stage.startsWith('cloud')||transportEvidence?.route==='cloud')
  ?{...project(prior),transport:transportReport(undefined,prior)}:project(prior);
 const summary=cameraDiagnosticMessage(safeKind??'',evidence)??(kind==='cameraOff'?'摄像机隐私或休眠状态阻止播放。'
  :kind==='authExpired'?'登录已失效。'
  :kind==='permissionDenied'||kind==='forbidden'?'当前账号没有播放权限。'
  :kind==='videoDecode'?'视频解码失败。'
  :kind==='videoDecoderStart'?'视频解码器启动失败。'
  :kind==='videoRuntime'?'兼容播放器运行环境不可用。'
  :kind==='videoRender'?'视频已解码，但无法显示画面。'
  :kind==='videoPresentationTimeout'?'收到视频数据，但画面未能显示。'
  :timeline.some(item=>item.stage==='firstRendered')?'已呈现首帧。':'尚未观测到首帧。');
 const media={
  codec:typeof sample.codec==='string'&&codecNames.has(sample.codec)?sample.codec:undefined,
  decoder:playerModes.find(mode=>mode===sample.decoder),
  playback:primaryTrace,
  secondary_playback:secondaryTrace,
  decode_stage:decoderStages.find(stage=>stage===sample.decodeStage),
  sample_rate:count(sample.sampleRate,192000),
  width:count(sample.width,16384),
  height:count(sample.height,16384),
 };
 const counters={
  decode_failures:count(sample.counters?.decodeFailures),
  queue_drops:count(sample.counters?.queueDrops),
  reassembly_drops:count(sample.counters?.reassemblyDrops),
  reassembly_reordered:count(sample.evidence?.reassemblyReordered),
  network_packets:count(sample.counters?.networkPackets),
 };
 const legacy=legacyMode(evidence?.legacyMode??sample.evidence?.legacyMode);
 const vendor=positiveByte(sample.evidence?.protocolId)??diagnostic?.protocolId;
 const firstVendor=reofferedVendor(evidence?.initialVendor??sample.evidence?.initialVendor,vendor);
 const remoteOffer=transportEvidence?.route==='cloud'&&firstVendor===undefined
  ?['tutkOnly','unsupported','unavailable'].find(item=>item===sample.evidence?.remoteOffer):undefined;
 return {
  schema_version:1,
  summary,
  timeline,
  negotiation:sample.negotiated||vendor!==undefined||diagnostic?.stage==='negotiation'||legacy
   ?{requested_support_vendors:firstVendor===undefined?'TUTK_CS2_MTP':firstVendor===1?'CS2':'TUTK_CS2',
     remote_cs2_offer:remoteOffer,
     initial_vendor:firstVendor,returned_vendor:legacy?undefined:vendor,
     ...(legacy?{branch:'legacy',legacy_auth:legacy,
       ...(prior?.stage==='negotiation'?{miss_business_code:prior.businessCode,
          fallback_reason:prior.businessCode===-6?'noVendor':undefined}:{})}:{branch:'miss'}),
     business_code:diagnostic?.stage==='negotiation'||diagnostic?.stage==='legacyCredentials'?diagnostic.businessCode:undefined}:undefined,
  transport:transportEvidence,
  diagnostic:diagnostic||safeKind?{...diagnostic,...(safeKind?{kind:safeKind}:{})}:undefined,
  prior_error:priorError,
  media,
  counters,
 };
}

function camelKeys(value:unknown):unknown{
 if(Array.isArray(value))return value.map(camelKeys);
 if(!value||typeof value!=='object')return value;
 return Object.fromEntries(Object.entries(value).filter(([,v])=>v!==undefined)
  .map(([k,v])=>[k.replace(/_([a-z])/g,(_,c:string)=>c.toUpperCase()),camelKeys(v)]));
}
export class CameraAttempt {
 changed?:()=>void;
 feedback(secondary?:PlaybackTrace,primary=this.playback):unknown{
  const {negotiation:n,diagnostic:d,transport:t,media,counters,timeline,prior_error:prior}=projectReport(this.current(),primary,secondary);
  const legacy=n&&'legacy_auth' in n?n:undefined;
  const transport=(row:ReturnType<typeof transportReport>)=>{
   if(!row)return;
   const {type,...rest}=row;
   return {...rest,transport:type};
  };
  const previous=prior&&{stage:prior.stage,protocol:prior.protocolId,businessCode:prior.businessCode,
   tutkVersion:prior.tutkVersion,...transport('transport' in prior?prior.transport:undefined)};
  return camelKeys({timeline,stage:d?.stage,kind:d?.kind,businessCode:d?.businessCode,
   protocol:n?.returned_vendor??d?.protocolId??positiveByte(this.sample.evidence?.protocolId),branch:n?.branch,initialVendor:n?.initial_vendor,
   legacyAuth:legacy?.legacy_auth,missBusinessCode:legacy?.miss_business_code,fallbackReason:legacy?.fallback_reason,
   remoteCs2Offer:n?.remote_cs2_offer,tutkVersion:d?.tutkVersion,priorError:previous,
   ...transport(t),...media,...counters});
 }
 playback=new PlaybackTrace();
 private failedLens?:number;
 private started=0;
 private sample:CameraReportSample={timings:{}};
 private prior?:CameraDiagnostic;
 begin():void{
  this.playback=new PlaybackTrace();
  this.started=performance.now();this.failedLens=undefined;
  this.sample={timings:{requested:0}};this.prior=undefined;
 }
 mark(stage:CameraReportTiming):void{
  if(this.sample.timings.requested===undefined)this.begin();
  if(stage==='authenticated')this.sample.negotiated=true;
  if(this.sample.timings[stage]!==undefined)return;
  this.changed?.();
  this.sample.timings[stage]=Math.max(0,Math.round(performance.now()-this.started));
 }
 format(codec?:string,sampleRate?:number):void{
  if(codec&&!this.sample.codec||sampleRate&&!this.sample.sampleRate)this.changed?.();
  if(codec)this.sample.codec??=codec;
  if(sampleRate)this.sample.sampleRate??=sampleRate;
 }
 rendered(width:number,height:number,lens=0):void{
  if(this.failedLens===undefined||this.failedLens===lens){
   if(this.sample.error)this.changed?.();
   this.sample.error=undefined;this.failedLens=undefined;
   this.sample.decoder=undefined;this.sample.decodeStage=undefined;
  }
  this.mark('firstRendered');this.sample.width??=width;this.sample.height??=height;
 }
 decoderFailure(decoder:PlayerMode,stage:string):void{
  this.changed?.();this.sample.decoder=decoder;
  this.sample.decodeStage=decoderStages.find(value=>value===stage);
 }
 observeTransport(evidence?:CameraMediaEvidence):void{
  if(!evidence)return;
  const last=this.sample.evidence;
  if(!last||last.route!==evidence.route||last.tutkVersion!==evidence.tutkVersion||last.protocolId!==evidence.protocolId
    ||last.firstKeyframeMs!==evidence.firstKeyframeMs)this.changed?.();
  this.sample.evidence=evidence;
  this.sample.counters={...this.sample.counters,networkPackets:evidence.networkPackets,
   reassemblyDrops:evidence.reassemblyDrops,queueDrops:evidence.queueDrops};
 }
 retainPrior(prior:unknown):void{this.prior=parseCameraDiagnostic(prior)??this.prior;}
 fail(error?:AppError,lens?:number):void{
  if(!error||error===this.sample.error&&lens===this.failedLens)return;
  this.failedLens=lens;
  this.retainPrior(error.cameraPriorDiagnostic);
  this.sample.error=error;this.changed?.();
  if(error.kind==='videoDecode'){
   this.sample.counters??={};
   this.sample.counters.decodeFailures=(this.sample.counters.decodeFailures??0)+1;
  }
 }
 private current():CameraReportSample{
  const snapshot=structuredClone(this.sample);
  if(this.prior){
   snapshot.error??={kind:'',retryable:false,message:''};
   snapshot.error.cameraPriorDiagnostic=this.prior;
  }
  return snapshot;
 }
 document(context:DeviceContext,secondary?:PlaybackTrace):Promise<Awaited<ReturnType<typeof cameraReport>>>{
  const snapshot=this.current();
  return cameraReport({device:context.did,home:context.homeId},snapshot,this.playback,secondary);
 }
}
