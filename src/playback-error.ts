import type {AppError} from './types';
import {cameraDiagnosticMessage} from './camera-diagnostic';

export type PlaybackFailure='network'|'format'|'decode'|'unsupported'|'timeout'|'start'|'policy'|'runtime'|'render';
export const DECODER_WAITING='等待视频解码资源…';

export function systemPlaybackFailure(code:number|undefined):PlaybackFailure|undefined{
 switch(code){case 2:return 'network';case 3:return 'decode';case 4:return 'unsupported';}
}

export function playbackMessage(kind:PlaybackFailure):string{
 return {network:'视频连接中断，请重试。',format:'视频数据格式异常，请重试。',decode:'视频数据无法解码，请重试。',unsupported:'当前视频播放组件不可用，请重试。',timeout:'视频加载超时，请重试。',start:'视频播放器无法启动，请重试。',policy:'系统阻止了自动播放，请点击播放。',runtime:'兼容播放需要更新 Microsoft Edge WebView2 Runtime。',render:'视频已解码，但无法显示画面。'}[kind];
}

export function playbackIssue(kind:PlaybackFailure):AppError{
 const transient=kind==='timeout'||kind==='network';
 const kinds:Partial<Record<PlaybackFailure,string>>={
  timeout:'videoPresentationTimeout',network:'videoNetwork',render:'videoRender',
  runtime:'videoRuntime',start:'videoDecoderStart',
 };
 return {kind:kinds[kind]??'videoDecode',message:playbackMessage(kind),retryable:transient};
}

export function cameraViewMessage(issue:AppError|undefined,fallback:string):string{
 if(!issue)return fallback;
 const diagnostic=cameraDiagnosticMessage(issue.kind,issue.cameraDiagnostic);
 if(diagnostic)return diagnostic;
 switch(issue.kind){
  case 'videoUnsupported':return '此设备暂无可用的实时视频协议。';
  case 'videoProtocolUnsupported':return '此摄像机使用的视频传输协议尚未接入。';
  case 'videoNegotiationInvalid':return '小米服务返回的视频连接信息无效。';
  case 'videoCloudNetwork':case 'network':return '无法连接小米服务获取视频。';
  case 'videoCloudService':return '小米视频服务暂时不可用。';
  case 'videoCloudRejected':return '小米服务拒绝了视频请求。';
  case 'videoAuthRejected':return '摄像机拒绝了本次视频会话。';
  case 'videoAuthTimeout':return '摄像机视频鉴权超时。';
  case 'videoCodecUnsupported':return '此镜头的视频编码暂不支持。';
  case 'videoLensChannelUnsupported':return '此镜头的视频通道尚未接入。';
  case 'videoProtocol':case 'videoPacketLoss':return '摄像机视频数据不完整。';
  case 'videoReadTimeout':return '读取摄像机视频超时。';
  case 'cameraInUse':return '摄像机正在另一个窗口播放。';
  case 'videoQualityRestore':return '未收到所选画质的画面。';
  case 'videoTransportUnavailable':return '没有可用的摄像机视频连接。';
  case 'videoConnectTimeout':return '连接摄像机超时。';
  case 'videoDecode':return '视频无法解码。';
  case 'videoRender':return '视频已解码，但无法显示画面。';
  case 'videoRuntime':return playbackMessage('runtime');
  case 'videoDecoderStart':return playbackMessage('start');
  case 'videoInputTimeout':return '等待摄像机首帧超时。';
  case 'videoFrameTimeout':return '暂未收到可播放的视频帧。';
  case 'videoPresentationTimeout':return '收到视频数据，但画面未能显示。';
  case 'videoNetwork':case 'videoDisconnected':case 'videoLensDisconnected':return '摄像机视频连接中断。';
  case 'authExpired':return '登录已失效，请重新扫码登录。';
  case 'forbidden':case 'permission':case 'permissionDenied':case 'readOnly':return '此账号没有观看该摄像机的权限。';
  default:return fallback;
 }
}

export function decoderRuntimeMissing(error:unknown):boolean{return (error as {kind?:string}|undefined)?.kind==='decodeRuntime';}

export function playFailure(error:unknown,code?:number):PlaybackFailure|undefined{
 const name=(error as {name?:string}|null)?.name;
 if(name==='AbortError')return;
 if(name==='NotAllowedError')return 'policy';
 return systemPlaybackFailure(code)??(name==='NotSupportedError'?'unsupported':'start');
}

export function canUseSoftware(kind:PlaybackFailure):boolean{return kind==='decode'||kind==='unsupported';}
