import type {CameraDiagnostic} from './types';

const labels:Record<CameraDiagnostic['stage'], string> = {
 spec:'摄像机描述读取失败',
 power:'摄像机休眠状态读取失败',
 homeInventory:'家庭摄像机目录读取失败',
 sharedInventory:'共享摄像机目录读取失败',
 negotiation:'小米视频协商失败',
 transport:'摄像机视频传输连接失败',
 mediaPacket:'摄像机视频包格式无效',
};

export function parseCameraDiagnostic(value:unknown):CameraDiagnostic|undefined {
 if(!value||typeof value!=='object')return;
 const {stage,businessCode,protocolId}=value as Record<string,unknown>;
 if(typeof stage!=='string'||!Object.hasOwn(labels,stage))return;
 const result:CameraDiagnostic={stage:stage as CameraDiagnostic['stage']};
 if(typeof businessCode==='number'&&Number.isSafeInteger(businessCode)&&businessCode!==0)result.businessCode=businessCode;
 if(stage==='negotiation'&&typeof protocolId==='number'&&Number.isInteger(protocolId)&&protocolId>=1&&protocolId<=255)result.protocolId=protocolId;
 return result;
}

export function cameraDiagnosticMessage(kind:string,value:unknown):string|undefined {
 const diagnostic=parseCameraDiagnostic(value);
 if(!diagnostic)return;
 const {stage,businessCode,protocolId}=diagnostic;
 if(protocolId!==undefined)return `视频传输协议尚未接入（协议 ${protocolId}）。`;
 const title=stage==='negotiation'&&kind==='videoCloudRejected'?'视频协商被拒绝'
  :stage==='negotiation'&&kind==='videoNegotiationInvalid'?'小米服务返回的视频连接信息无效'
  :labels[stage];
 return businessCode===undefined?`${title}。`:`${title}（代码 ${businessCode}）。`;
}
