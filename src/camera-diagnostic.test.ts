import {expect,it} from 'vitest';
import {normalizeError} from './logic';
import {cameraViewMessage} from './playback-error';

it.each([
 ['cloud',{stage:'power',businessCode:-6},'摄像机休眠状态读取失败（代码 -6）。'],
 ['videoCloudRejected',{stage:'negotiation',businessCode:-6},'视频协商被拒绝（代码 -6）。'],
 ['videoProtocolUnsupported',{stage:'negotiation',protocolId:6},'视频传输协议尚未接入（协议 6）。'],
 ['protocol',{stage:'mediaPacket'},'摄像机视频包格式无效。'],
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
