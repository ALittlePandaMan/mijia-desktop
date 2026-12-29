import {expect,it} from 'vitest';
import {CameraAttempt,cameraReport} from './camera-diagnostic';
import {normalizeError} from './logic';
import {cameraViewMessage} from './playback-error';

it.each([
 ['cloud',{stage:'power',businessCode:-6},'摄像机休眠状态读取失败（代码 -6）。'],
 ['cameraPrivacyUnknown',{stage:'power',businessCode:-704083036},'摄像机休眠状态读取超时（代码 -704083036）。'],
 ['videoCloudLiveDenied',{stage:'cloudReceipt',protocolId:1,businessCode:-704010000},'小米云未授权本次直播（代码 -704010000）。'],
 ['videoCloudLiveDenied',{stage:'cloudPlaylist',protocolId:1,businessCode:403},'云直播列表访问被拒绝（代码 403）。'],
 ['videoCloudLiveDenied',{stage:'cloudSegment',protocolId:1,businessCode:401},'云直播分片访问被拒绝（代码 401）。'],
 ['videoCloudRejected',{stage:'negotiation',businessCode:-6},'视频协商被拒绝（代码 -6）。'],
 ['videoNegotiationInvalid',{stage:'negotiation',protocolId:1},'小米服务返回的视频连接信息无效（协议 1）。'],
 ['videoProtocolUnsupported',{stage:'negotiation',protocolId:6},'视频传输协议尚未接入（协议 6）。'],
 ['protocol',{stage:'mediaPacket'},'摄像机视频包格式无效。'],
 ['videoTransportUnavailable',{stage:'transport',protocolId:1},'此摄像机需要可用的 TUTK 局域网连接。'],
 ['videoProtocolUnsupported',{stage:'transport',protocolId:1,tutkVersion:16},'此 TUTK 会话代际尚未接入（TUTK/16）。'],
])('shows camera diagnostics for %s through IPC normalization and direct events', (kind,cameraDiagnostic,expected)=>{
 const error={kind,message:'private token and address',retryable:false,cameraDiagnostic};
 expect(cameraViewMessage(normalizeError(JSON.stringify(error)),'fallback')).toBe(expected);
 expect(cameraViewMessage(normalizeError(error),'fallback')).toBe(expected);
});

it('drops unknown metadata and never takes a code from the raw message',()=>{
 const malformed={kind:'protocol',retryable:false,message:'token=fixture code -6',cameraDiagnostic:{stage:'power',businessCode:'-6',protocolId:6,uid:'private'}};
 const issue=normalizeError(malformed);
 expect(issue.cameraDiagnostic).toEqual({stage:'power'});
 expect(cameraViewMessage(issue,'fallback')).toBe('摄像机休眠状态读取失败。');
 expect(cameraViewMessage(normalizeError({...malformed,cameraDiagnostic:{stage:'__proto__',businessCode:-6}}),'fallback')).toBe('fallback');
});

it('reports the original and final carrier without copying negotiation payloads',async()=>{
 const error=normalizeError({kind:'videoProtocolUnsupported',retryable:false,message:'canary',
  cameraDiagnostic:{stage:'negotiation',initialVendor:6,protocolId:3,sign:'canary',license:'canary'}});
 const failure=await cameraReport({},{timings:{requested:0},error});
 expect(failure.negotiation).toEqual({branch:'miss',requested_support_vendors:'TUTK_CS2',initial_vendor:6,returned_vendor:3});
 expect(failure.summary).toBe('视频传输协议尚未接入（协议 3）。');
 expect(JSON.stringify(failure)).not.toContain('canary');
 const connected=await cameraReport({},{timings:{authenticated:43},evidence:{protocolId:1,initialVendor:6}});
 expect(connected.negotiation).toMatchObject({requested_support_vendors:'TUTK_CS2',initial_vendor:6,returned_vendor:1});
 for(const invalid of ['3',1,4,7,null,{token:'canary'}]){
  const issue=normalizeError({...error,cameraDiagnostic:{stage:'negotiation',initialVendor:invalid,protocolId:6}});
  const report=await cameraReport({},{timings:{requested:0},error:issue});
  expect(report.negotiation?.initial_vendor).toBeUndefined();
  expect(report.negotiation?.requested_support_vendors).toBe('TUTK_CS2_MTP');
 }
});

it('separates native TUTK punching from an explicitly negotiated CS2 route',async()=>{
 const direct=await cameraReport({},{timings:{requested:0,authenticated:602,firstMedia:730},
  evidence:{protocolId:1,transport:'udp',route:'punch',tutkVersion:25,sameSubnet:false}});
 expect(direct.negotiation).toMatchObject({requested_support_vendors:'TUTK_CS2_MTP',returned_vendor:1});
 expect(direct.transport).toMatchObject({type:'udp',route:'punch',tutk_version:25,same_subnet:false});
 expect(direct.timeline.map(item=>item.stage)).toEqual(['requested','authenticated','firstMedia']);
 const cs2=await cameraReport({},{timings:{authenticated:9},
  evidence:{protocolId:4,initialVendor:1,transport:'udp',route:'relay'}});
 expect(cs2.negotiation).toMatchObject({requested_support_vendors:'CS2',initial_vendor:1,returned_vendor:4});
 expect(cs2.transport).toMatchObject({route:'relay'});
});

it.each([
 ['directory','未获取到 TUTK 远程连接节点。'],
 ['rendezvous','未获取到摄像机远程地址。'],
 ['punch','摄像机远程直连未建立。'],
])('keeps the TUTK %s stage without leaking a locator',async(phase,expected)=>{
 const error=normalizeError({kind:'videoTutkRemoteUnavailable',retryable:false,message:'fixture-private',
  cameraDiagnostic:{stage:'transport',protocolId:1,network:{transport:'udp',route:'punch',phase,
   path:'crossSubnet',sameSubnet:false,uid:'fixture-private',address:'fixture-private'}}});
 const report=await cameraReport({},{timings:{requested:0},error});
 expect(cameraViewMessage(error,'fallback')).toBe(expected);
 expect(report.summary).toBe(expected);
 expect(report.transport).toMatchObject({route:'punch',phase,network_path:'crossSubnet'});
 expect(JSON.stringify(report)).not.toContain('fixture-private');
});

it('keeps routed relay failure stages but never exports locators, raw status or session ids',async()=>{
 const injected={uid:'fixture-private',ip:'192.0.2.1',session:'fixture-private',mac:'00:11:22:33:44:55',
  key:'fixture-private',signedUrl:'https://fixture.invalid/?sign=fixture-private'};
 const reportFor=async(fields:Record<string,unknown>)=>{
  const error=normalizeError({kind:'videoTutkRemoteUnavailable',retryable:false,message:'fixture-private',
   cameraDiagnostic:{stage:'transport',protocolId:1,network:{transport:'udp',route:'relay',
    path:'crossSubnet',sameSubnet:false,...injected,...fields}}});
  const report=await cameraReport({},{timings:{requested:0},error});
  for(const secret of Object.values(injected))expect(JSON.stringify(report)).not.toContain(secret);
  return report;
 };
 const good=await reportFor({phase:'relaySession',directPhase:'punch',relayStatus:'granted',
  directorySource:'dnsFiltered',directoryCount:2});
 expect(good.transport).toMatchObject({route:'relay',phase:'relaySession',relay_status:'granted',
  direct_phase:'punch',directory_source:'dnsFiltered',directory_count:2});
 expect(good.summary).toBe('未获取到 TUTK 中继会话。');
 const forged=await reportFor({phase:'relayRequest',directPhase:injected.ip,relayStatus:injected.session,
  directorySource:injected.signedUrl,directoryCount:4});
 expect(forged.summary).toBe('TUTK 中继请求未完成。');
 expect(JSON.stringify(forged.transport)).not.toMatch(/directory_count|relay_status|direct_phase|directory_source/);
});

it('does not count a cloud receipt as a connected camera and retains the preceding transport failure',async()=>{
 const error=normalizeError({kind:'videoCloudLiveDenied',retryable:false,message:'fixture-private',
  cameraDiagnostic:{stage:'cloudPlaylist',protocolId:1,businessCode:403},
  cameraPriorDiagnostic:{stage:'transport',protocolId:1,network:{
   transport:'udp',route:'punch',phase:'rendezvous',path:'crossSubnet',sameSubnet:false,ip:'fixture-private'}}});
 const evidence={transport:'https',route:'cloud',videoOnly:true,protocolId:1,remoteOffer:'tutkOnly',
  cloudRead:{phase:'http',httpStatus:403,attempts:1,elapsedMs:2600,signedUrl:'fixture-private'}}as const;
 const report=await cameraReport({},{timings:{requested:0,authenticated:636},error,evidence});
 expect(report.timeline).toEqual([{stage:'requested',ms:0},{stage:'cloudReceipt',ms:636}]);
 expect(report.summary).toBe('云直播列表访问被拒绝（代码 403）。');
 expect(report.negotiation?.remote_cs2_offer).toBe('tutkOnly');
 expect(report.transport).toMatchObject({route:'cloud',cloud_read:{phase:'http',http_status:403,attempts:1,elapsed_ms:2600}});
 expect(report.prior_error).toMatchObject({stage:'transport',protocolId:1,transport:{route:'punch',phase:'rendezvous'}});
 expect(JSON.stringify(report)).not.toContain('fixture-private');
});

it('keeps only bounded remote directory counters when the HTTPS fallback also fails',async()=>{
 const probe={sent:5,sendErrors:1,receiveErrors:0,otherSources:0,changedPorts:1,prefixReplies:2,
  matchingReplies:1,elapsedMs:1520,ioError:'permissionDenied',endpoint:'fixture-private',uid:'fixture-private'};
 const reportFor=async(remoteProbe:unknown,route='punch',phase='directory')=>{
  const error=normalizeError({kind:'videoCloudLiveDenied',retryable:false,message:'fixture-private',
   cameraDiagnostic:{stage:'cloudPlaylist',protocolId:1,businessCode:403},
   cameraPriorDiagnostic:{stage:'transport',protocolId:1,network:{transport:'udp',route,phase,
    path:'crossSubnet',sameSubnet:false,targetReplies:3,remoteProbe}}});
  const report=await cameraReport({},{timings:{requested:0},error});
  expect(JSON.stringify(report)).not.toContain('fixture-private');
  expect(report.summary).toBe('云直播列表访问被拒绝（代码 403）。');
  return JSON.parse(JSON.stringify(report.prior_error)).transport.remote_probe;
 };
 expect(await reportFor(probe)).toEqual({sent:5,send_errors:1,receive_errors:0,other_sources:0,
  changed_ports:1,prefix_replies:2,matching_replies:1,elapsed_ms:1520,io_error:'permissionDenied'});
 expect((await reportFor({...probe,sent:0,setupError:'peerFormat'})).setup_error).toBe('peerFormat');
 expect((await reportFor({...probe,sent:0,setupError:'fixture-private',ioError:'fixture-private'})).io_error).toBeUndefined();
 for(const invalid of [{sent:10},{sent:9},{changedPorts:-1},{matchingReplies:65536},
   {elapsedMs:1.5},{receiveErrors:'fixture-private'}]){
  expect(await reportFor({...probe,...invalid})).toBeUndefined();
 }
 expect(await reportFor(probe,'lan','discovery')).toBeUndefined();
 expect(await reportFor(probe,'punch','authentication')).toBeUndefined();
});

it('exports only projected diagnostics and creates new report pseudonyms',async()=>{
 const identity={device:'did-fixture-800001',home:'fixture-private-home'};
 const sample={timings:{requested:0,firstMedia:420},codec:'signed-url?fixture-secret',error:normalizeError({
  kind:'videoCloudRejected',message:'Bearer fixture-secret',retryable:false,
  cameraDiagnostic:{stage:'negotiation',businessCode:-6,key:'fixture-secret'},
  cameraPriorDiagnostic:{stage:'power',businessCode:-6,signedUrl:'https://fixture-secret'},
 })}as const;
 const first=await cameraReport(identity,sample),second=await cameraReport(identity,sample);
 expect(first.summary).toBe('视频协商被拒绝（代码 -6）。');
 expect(first.prior_error).toEqual({stage:'power',businessCode:-6});
 expect(first.timeline).toEqual([{stage:'requested',ms:0},{stage:'firstMedia',ms:420}]);
 expect(first.identities.device).toMatch(/^[0-9a-f]{32}$/);
 expect(first.identities.device).not.toBe(second.identities.device);
 const json=JSON.stringify(first);
 for(const secret of ['fixture-secret','did-fixture-800001','fixture-private-home'])expect(json).not.toContain(secret);
});

it.each([
 ['lan','direct'],['relay','noReply'],['relay','offSubnet'],['punch','identityMismatch'],
] as const)('distinguishes CS2 %s delivery (%s) from a decoder failure',async(route,lanStatus)=>{
 const attempt=new CameraAttempt();
 attempt.begin();attempt.mark('authenticated');
 attempt.observeTransport({transport:'udp',protocolId:4,route,lanStatus});
 attempt.mark('firstMedia');attempt.format('hevc');
 attempt.decoderFailure('software','decodeFailed');
 attempt.fail({kind:'videoDecode',retryable:true,message:'fixture-secret'});
 const report=await attempt.document({did:'test-private-did',homeId:'home-canary',generation:1});
 expect(report.transport).toMatchObject({type:'udp',route,lan_status:lanStatus});
 expect(report.media).toMatchObject({codec:'hevc',decoder:'software',decode_stage:'decodeFailed'});
 expect(report.counters.decode_failures).toBe(1);
 expect(JSON.stringify(report)).not.toContain('fixture-secret');
});

it('isolates in-flight traces from the next camera and keeps cloud denial separate from decoding',async()=>{
 const attempt=new CameraAttempt(),context={did:'fixture-did',homeId:'fixture-home',generation:1};
 attempt.begin();
 const old=attempt.playback;
 old.enter('system',1);old.enter('opening',2);old.settled('system',1,true,true);
 attempt.decoderFailure('opening','start');old.enter('failed',2);
 attempt.fail({kind:'videoDecoderStart',retryable:false,message:'fixture-private'});
 const first=attempt.document(context);
 attempt.begin();old.worker('frame');
 expect((await first).media).toMatchObject({decoder:'opening',playback:{mode:'failed',generation:2,
  last_ignored_play:{started_in:'system',returned_in:'opening',ignored:true},ffmpeg_started:false}});
 attempt.fail({kind:'videoCloudLiveDenied',retryable:false,message:'https://fixture-private/?token=secret',
  cameraDiagnostic:{stage:'cloudPlaylist',protocolId:1,businessCode:403},
  cameraPriorDiagnostic:{stage:'transport',protocolId:1}});
 const report=await attempt.document(context);
 expect(report.media.playback).toBeUndefined();expect(report.counters.decode_failures).toBeUndefined();
 expect(report.prior_error).toEqual({stage:'transport',protocolId:1});
 expect(report.diagnostic).toEqual({stage:'cloudPlaylist',protocolId:1,businessCode:403,kind:'videoCloudLiveDenied'});
 expect(report.summary).toBe('云直播列表访问被拒绝（代码 403）。');
 expect(JSON.stringify(report)).not.toMatch(/fixture|token|secret/);
});

it('never projects untrusted CS2 or decoder strings, or CS2 status on another protocol',async()=>{
 const canary='https://203.0.113.11/?token=fixture-secret';
 const sample={timings:{},evidence:{transport:'udp',protocolId:4,lanStatus:canary},decodeStage:canary};
 const report=await cameraReport({},sample);
 expect(JSON.stringify(report)).not.toMatch(/fixture-secret|203\.0\.113|decode_stage|lan_status/);
 const other=await cameraReport({},{timings:{},evidence:{transport:'udp',protocolId:1,lanStatus:'direct'}});
 expect(JSON.stringify(other)).not.toContain('lan_status');
});

it('exports the observed TUTK protocol, network counters and timings from explicit fields',async()=>{
 const attempt=new CameraAttempt();
 attempt.begin();
 attempt.mark('authenticated');
 attempt.observeTransport({
  transport:'udp',protocolId:1,tutkVersion:25,route:'lan',sameSubnet:false,candidatesCount:1,
  clientStartMs:34,firstPacketMs:15,firstControlMs:50,firstVideoPacketMs:60,videoOnly:true,
  networkPackets:6,reassemblyDrops:2,queueDrops:1,
  ...{ip:'203.0.113.11',mac:'01:23:45:67:89:ab',uid:'test-private-uid',sign:'test-sign'},
 });
 attempt.rendered(320,180);
 const report=await attempt.document({did:'test-private-did',homeId:'home-canary',generation:1});
 expect(report.negotiation?.returned_vendor).toBe(1);
 expect(report.transport).toMatchObject({
  type:'udp',route:'lan',tutk_version:25,candidates_count:1,same_subnet:false,client_start_ms:34,
  first_packet_ms:15,first_control_ms:50,first_video_packet_ms:60,video_only:true,
 });
 expect(report.counters).toMatchObject({network_packets:6,reassembly_drops:2,queue_drops:1});
 expect(report.timeline.some(entry=>entry.stage==='firstRendered')).toBe(true);
 const exported=JSON.stringify(report);
 for(const secret of ['203.0.113.11','01:23:45:67:89:ab','test-private-uid','test-sign','test-private-did','home-canary']){
  expect(exported).not.toContain(secret);
 }
});

it.each([
 ['videoTutkRemoteUnavailable',{sameSubnet:false,path:'crossSubnet'},'旧款摄像机暂不支持跨网 TUTK 访问，请在同一局域网下观看。'],
 ['videoConnectTimeout',{phase:'discovery',targetReplies:0},'等待摄像机 UDP 发现应答超时。'],
 ['videoConnectTimeout',{phase:'handshake',targetReplies:1},'摄像机视频握手超时。'],
 ['videoNetwork',{path:'onLink'},'摄像机视频网络连接异常。'],
 ['videoAuthTimeout',{phase:'authentication'},'摄像机视频鉴权超时。'],
 ['videoTutkDiscoveryMismatch',{unrecognizedReplies:2},'收到摄像机应答，但无法识别 TUTK 发现格式。'],
])('distinguishes transport failure %s after normalization', (kind,network,expected)=>{
 const error=normalizeError({kind,message:'private fixture',retryable:true,
  cameraDiagnostic:{stage:'transport',protocolId:1,network:{transport:'udp',route:'lan',...network}}});
 expect(cameraViewMessage(error,'fallback')).toBe(expected);
});

it('exports only allowlisted pre-auth transport, health and kind through the diagnostic Canary',async()=>{
 const privateData={
  ip:'192.0.2.91',mac:'00:0f:c0:ff:ee:91',did:'canary-device-91',token:'private-token-91',
  signedUrl:'https://fixture.invalid/stream?sign=private-sign-91',uid:'canary-uid-91',
  ruleName:'canary-firewall-rule-91',interfaceName:'canary-interface-91',
 };
 const network={...privateData,transport:'udp',route:'lan',path:'onLink',phase:'discovery',
  sameSubnet:true,candidatesCount:1,targetReplies:2,unrecognizedReplies:2,unrecognizedLengths:[1,0,1,0,0],
  unidentifiedHeaders:1,tutkHeaders:1,udpPortUnreachable:false,arpReachable:false,
  firewallEnabled:true,firewallBlockRule:false,outboundDefaultBlocked:true};
 const reportFor=(kind:string,extra:Record<string,unknown>={})=>cameraReport({device:privateData.did},{
  timings:{requested:0},
  error:normalizeError({kind,message:Object.values(privateData).join(' '),retryable:false,
   cameraDiagnostic:{stage:'transport',protocolId:1,tutkVersion:25,...privateData,network:{...network,...extra}},
   cameraPriorDiagnostic:{stage:'power',businessCode:-6,...privateData}}),
 });
 const report=await reportFor('videoTutkDiscoveryMismatch');
 expect(report.negotiation?.returned_vendor).toBe(1);
 expect(report.transport).toMatchObject({type:'udp',route:'lan',tutk_version:25,network_path:'onLink',
  phase:'discovery',same_subnet:true,candidates_count:1,target_replies:2,unrecognized_replies:2,
  unrecognized_lengths:[1,0,1,0,0],unidentified_headers:1,tutk_headers:1,udp_port_unreachable:false,
  arp_reachable:false,firewall_enabled:true,firewall_block_rule:false,outbound_default_blocked:true});
 expect(report.diagnostic).toEqual({stage:'transport',protocolId:1,tutkVersion:25,kind:'videoTutkDiscoveryMismatch'});
 expect(report.prior_error).toEqual({stage:'power',businessCode:-6});
 for(const secret of Object.values(privateData))expect(JSON.stringify(report)).not.toContain(secret);
 const forged=await reportFor(privateData.token,{
  path:privateData.interfaceName,phase:privateData.uid,arpReachable:privateData.ip,firewallEnabled:'true',
  unrecognizedLengths:[1,privateData.token,1,0,0],unidentifiedHeaders:-1,tutkHeaders:65536,
 });
 expect(forged.diagnostic?.kind).toBeUndefined();
 for(const value of [forged.transport?.network_path,forged.transport?.phase,forged.transport?.arp_reachable,
  forged.transport?.firewall_enabled,forged.transport?.unrecognized_lengths,
  forged.transport?.unidentified_headers,forged.transport?.tutk_headers])expect(value).toBeUndefined();
 for(const secret of Object.values(privateData))expect(JSON.stringify(forged)).not.toContain(secret);
});

it('records CS2 negotiation even when no media evidence has arrived',async()=>{
 const report=await cameraReport({},{timings:{requested:0},
  error:normalizeError({kind:'videoConnectTimeout',message:'private recent address',
   cameraDiagnostic:{stage:'transport',protocolId:4},retryable:true})});
 expect(report.negotiation?.returned_vendor).toBe(4);
 expect(report.diagnostic?.kind).toBe('videoConnectTimeout');
 expect(report.summary).toBe('连接摄像机超时。');
 expect(JSON.stringify(report)).not.toContain('private recent address');
});

it.each([
 ['videoCloudLiveDenied','小米云未授权本次直播。'],
 ['videoCloudLiveTimeout','等待云直播画面超时。'],
 ['videoCloudLiveUnavailable','此摄像机暂时无法使用云直播。'],
 ['videoCloudLiveFormat','云直播返回的媒体格式暂不支持。'],
])('allows only fixed text and safe HTTPS evidence for %s',async(kind,summary)=>{
 const secret='https://cn.livestreaming.io.mi.com/hlstranscoder/fake/playlist.m3u8?token=canary';
 const error=normalizeError({kind,message:secret,retryable:false});
 const evidence={transport:'https',protocolId:1,route:'cloud',videoOnly:true,firstPacketMs:125,
  url:secret,key:'CANARY_PRIVATE_KEY',tutkVersion:25,sameSubnet:true} as const;
 const report=await cameraReport({},{timings:{requested:0},error,evidence});
 expect(cameraViewMessage(error,'fallback')).toBe(summary);
 expect(report.summary).toBe(summary);
 expect(report.diagnostic?.kind).toBe(kind);
 expect(JSON.parse(JSON.stringify(report.transport))).toEqual({type:'https',route:'cloud',video_only:true,first_packet_ms:125});
 expect(JSON.stringify(report)).not.toMatch(/canary|token|\.mi\.com|private_key/i);
 expect((await cameraReport({},{timings:{},evidence:{...evidence,protocolId:4}})).transport).toBeUndefined();
});

it('retains the Legacy offer and transport stage while redacting credential and routing canaries',async()=>{
 const secrets={ip:'203.0.113.17',mac:'01:23:45:67:89:fe',password:'canary-password',
  did:'fixture-private-did',uid:'fixture-private-uid',sign:'canary-sign',key:'canary-key',
  token:'canary-token',url:'https://fixture.invalid/signed?token=canary'};
 const error=normalizeError({kind:'videoLegacyUnsupported',message:secrets.url,retryable:false,
  cameraDiagnostic:{...secrets,stage:'transport',protocolId:1,tutkVersion:18,legacyMode:'password',
   network:{...secrets,transport:'udp',route:'punch',phase:'handshake',remoteEligibility:'eligible'}},
  cameraPriorDiagnostic:{...secrets,stage:'negotiation',businessCode:-6}});
 const evidence={...secrets,protocolId:1,transport:'udp',route:'punch' as const,tutkVersion:18,
  legacyMode:'password' as const,firstKeyframeMs:undefined,videoSessionReady:false,reassemblyReordered:2};
 const report=await cameraReport({device:secrets.did},{timings:{requested:0},error,evidence});
 expect(report.summary).toBe('此摄像机的旧版密码鉴权尚未接入。');
 expect(report.negotiation).toMatchObject({branch:'legacy',legacy_auth:'password',miss_business_code:-6,fallback_reason:'noVendor'});
 expect(report.negotiation?.returned_vendor).toBeUndefined();
 expect(report.prior_error).toMatchObject({stage:'negotiation',businessCode:-6});
 expect(report.transport).toMatchObject({tutk_version:18,remote_eligibility:'eligible',video_session_ready:false});
 expect(report.counters.reassembly_reordered).toBe(2);
 expect(report.timeline).toEqual([{stage:'requested',ms:0}]);
 for(const value of Object.values(secrets))expect(JSON.stringify(report)).not.toContain(value);
});

it('reports a verified relay source without accepting arbitrary media endpoint fields',async()=>{
 const evidence={transport:'udp',protocolId:1,route:'relay' as const,tutkVersion:25,
  relayStatus:'allocated' as const,relayNode:'private-canary',relayValidation:'private-canary',
  firstVideoPacketMs:512,firstKeyframeMs:755,videoSessionReady:true};
 const sample=await cameraReport({},{timings:{requested:0},evidence});
 expect(sample.negotiation?.branch).toBe('miss');
 expect(sample.transport).toMatchObject({relay_node:'allocationSource',relay_validation:'accepted',
  relay_status:'allocated',first_video_packet_ms:512,first_keyframe_ms:755});
 expect(JSON.stringify(sample)).not.toContain('private-canary');
 const forged=await cameraReport({},{timings:{requested:0},evidence:{...evidence,route:'lan'}});
 expect(JSON.stringify(forged.transport)).not.toMatch(/relay_node|relay_status|relay_validation/);
});

it('shows gated remote eligibility independently from directory reply failures',()=>{
 for(const [remoteEligibility,expected] of [
  ['firmware','摄像机固件未满足 TUTK 远程连接条件。'],
  ['region','当前账号地区尚未接入 TUTK 远程连接。'],
  ['peerFormat','此摄像机的 TUTK 远程连接格式尚未接入。'],
 ]){
  const issue=normalizeError({kind:'videoTutkRemoteUnavailable',message:'private',retryable:false,
   cameraDiagnostic:{stage:'transport',protocolId:1,
    network:{transport:'udp',route:'lan',path:'crossSubnet',phase:'route',remoteEligibility}}});
  expect(cameraViewMessage(issue,'fallback')).toBe(expected);
 }
});

it('allows only wake phases in the local camera report',async()=>{
 for(const phase of ['profile','submitted','acknowledged','renegotiated','canary']){
  const error=normalizeError({kind:'videoCloudRejected',retryable:false,message:'canary',
   cameraPriorDiagnostic:{stage:'negotiation',businessCode:-3,batteryWake:phase}});
  const report=await cameraReport({},{timings:{requested:0},error});
  if(phase==='canary')expect(report.battery_wake).toBeUndefined();
  else expect(report.battery_wake).toEqual({phase,submitted:phase!=='profile',
    acknowledged:['acknowledged','renegotiated'].includes(phase),renegotiated:phase==='renegotiated'});
 }
});

it('surfaces Windows firewall diagnostics and accepts up to 6 cloudRead attempts',async()=>{
 const blocked=normalizeError({kind:'videoConnectTimeout',retryable:true,message:'raw',
  cameraDiagnostic:{stage:'transport',protocolId:1,network:{transport:'udp',route:'lan',
   phase:'discovery',targetReplies:0,firewallEnabled:true,firewallBlockRule:true,
   inboundDefaultBlocked:true,inboundAllowRule:false}}});
 expect(cameraViewMessage(blocked,'fallback')).toContain('防火墙存在拦截规则');
 const reportBlocked=await cameraReport({},{timings:{requested:0},error:blocked});
 expect(reportBlocked.transport).toMatchObject({
  firewall_enabled:true,firewall_block_rule:true,inbound_default_blocked:true,inbound_allow_rule:false,
 });

 const missingAllow=normalizeError({kind:'videoConnectTimeout',retryable:true,message:'raw',
  cameraDiagnostic:{stage:'transport',protocolId:1,network:{transport:'udp',route:'lan',
   phase:'discovery',targetReplies:0,arpReachable:true,firewallEnabled:true,
   inboundDefaultBlocked:true,inboundAllowRule:false}}});
 expect(cameraViewMessage(missingAllow,'fallback')).toContain('Windows 防火墙');

 const cloudEvidence={transport:'https',route:'cloud',protocolId:1,videoOnly:true,
  cloudRead:{phase:'http',httpStatus:404,attempts:6,elapsedMs:5200}} as const;
 const cloudRep=await cameraReport({},{timings:{requested:0},evidence:cloudEvidence});
 expect(cloudRep.transport).toMatchObject({cloud_read:{phase:'http',http_status:404,attempts:6,elapsed_ms:5200}});
});
