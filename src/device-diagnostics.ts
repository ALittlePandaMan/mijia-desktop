import { resolveDeviceCapabilities } from './device-capabilities';
import type { AppError, Device, DevicePanel } from './types';

export type DeviceDiagnosticKind =
  | 'offline'
  | 'permissionDenied'
  | 'noPublishedSpec'
  | 'specFetchFailed'
  | 'specParseFailed'
  | 'communicationFailed'
  | 'proprietaryOnly'
  | 'noUsableCapability';

export interface DeviceDiagnostic {
  kind: DeviceDiagnosticKind;
  summary: string;
}

const PROPRIETARY_SERVICE_PREFIXES = ['ir-', 'p2p-', 'ble-', 'camera-ipc-'];
const PROPRIETARY_SERVICES = new Set([
  'message-router',
  'customized-service-for-ble',
  'customized-wifi-lock',
  'user-management',
  'memory-card-management',
  'nas',
]);

function isProprietaryService(name: string): boolean {
  return PROPRIETARY_SERVICES.has(name) || PROPRIETARY_SERVICE_PREFIXES.some(prefix => name.startsWith(prefix));
}

export function classifyDeviceDiagnostic(input: {
  device: Device;
  panel?: DevicePanel;
  error?: AppError;
}): DeviceDiagnostic {
  const { device, panel, error } = input;
  if (error) {
    if (error.kind === 'permissionDenied' || error.kind === 'forbidden') {
      return { kind: 'permissionDenied', summary: error.message || '此账号没有该设备的访问权限。' };
    }
    if (error.kind === 'specUnavailable') {
      return { kind: 'specFetchFailed', summary: error.message || 'MIoT 规格描述获取失败，请稍后重试。' };
    }
    if (error.kind === 'protocol') {
      return { kind: 'specParseFailed', summary: '设备 MIoT 规格描述解析失败，请稍后重试。' };
    }
    if (error.kind === 'offline') {
      return { kind: 'offline', summary: error.message || '设备离线，恢复在线后可读取和控制。' };
    }
    if (['network', 'cloud', 'deviceError', 'rateLimit', 'timeout', 'noResponse'].includes(error.kind)) {
      return { kind: 'communicationFailed', summary: error.message || '设备通信失败，请稍后重试。' };
    }
  }
  const reason = panel?.unsupportedReason ?? device.unsupportedReason;
  if (reason) {
    if (reason.includes('没有公开的MIoT描述') || reason.includes('描述类型')) {
      return { kind: 'noPublishedSpec', summary: reason };
    }
    if (reason.includes('权限')) {
      return { kind: 'permissionDenied', summary: reason };
    }
    return { kind: 'noUsableCapability', summary: reason };
  }
  if (!device.online && !panel) {
    return { kind: 'offline', summary: '设备离线，恢复在线后可读取和控制。' };
  }
  if (panel) {
    const caps = resolveDeviceCapabilities(panel);
    const irFeature = caps.privateFeatures.find(item => item.feature === 'ir-remote');
    if (irFeature) {
      return { kind: 'proprietaryOnly', summary: irFeature.reason };
    }
    const nonInfoServices = panel.services.filter(service => service.name !== 'device-information');
    const hasReadableOrWritable = nonInfoServices.some(service =>
      service.properties.some(prop => prop.access.includes('read') || prop.access.includes('write')) ||
      service.actions.length > 0,
    );
    const hasEventsOrNotify = nonInfoServices.some(service =>
      (service.events?.length ?? 0) > 0 ||
      service.properties.some(prop => prop.access.includes('notify')),
    );
    if (!hasReadableOrWritable) {
      if (hasEventsOrNotify || nonInfoServices.some(service => isProprietaryService(service.name))) {
        return {
          kind: 'proprietaryOnly',
          summary: '此设备仅通过私有协议或事件上报，暂无可用的 MIoT 读取或控制功能。',
        };
      }
      return {
        kind: 'proprietaryOnly',
        summary: '此设备的 MIoT 描述未声明可读取或控制的属性，需设备专用协议适配。',
      };
    }
    if (caps.privateFeatures.length > 0) {
      return { kind: 'proprietaryOnly', summary: caps.privateFeatures[0].reason };
    }
  }
  return { kind: 'noUsableCapability', summary: '暂无可用的功能' };
}
