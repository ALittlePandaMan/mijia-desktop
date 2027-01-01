export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };

export interface SessionView {
  loggedIn: boolean;
  userId?: string;
  region: string;
}

export interface AccountProfile {displayName:string|null;avatarUrl:string|null;fetchedAt:number}

export interface QrView {
  attemptId: string;
  qrDataUrl: string;
  expiresAt: number;
}

export interface LoginPoll {
  status: 'pending' | 'success' | 'expired';
  session?: SessionView;
}

export interface Room { id: string; name: string }
export const SHARED_DEVICES_HOME_ID = '@shared';
export const SHARED_DEVICES_ROOM_ID = '@shared-devices';
export const SHARED_DEVICES_ROOM_NAME = '共享设备';
export type MonitorHome=Pick<Home,'id'|'name'|'shared'|'virtualShared'>;
export interface MonitorOrderUpdate {
  scope:string;generation:number;homeId:string|null;deviceIds:string[];revision:number;saved:boolean;
}
export interface Home {
  id: string;
  name: string;
  ownerId: string;
  rooms: Room[];
  shared: boolean;
  virtualShared?: boolean;
}

export interface Device {
  cameraProfileEligible?: boolean;
  splitDisplayAvailable?:boolean;
  did: string;
  name: string;
  model: string;
  online: boolean;
  sharedReadOnly?: boolean;
  hiddenOnHome?:boolean;
  roomId: string;
  roomName: string;
  icon?: string | null;
  customIcon?: string | null;
  productIcon?: string | null;
  specType?: string | null;
  unsupportedReason?: string | null;
  controlGroup?: string | null;
  controlGroupName?: string | null;
  controlServiceId?: number | null;
  groupMembers?: string[] | null;
}

export interface HomeSnapshot {
  homeId: string;
  generation: number;
  devices: Device[];
  order?: { roomIds: string[]; roomDevices: Record<string, string[]>; frontDevices: string[] } | null;
  orderNotice?: string | null;
  cloudPause?: AppError;
}

export type HomeCardIntent = 'on'|'off'|'open'|'close'|'pause';
export type CurtainOpening='single-left'|'single-right'|'double';
export interface CardControl {absoluteInput?:boolean;fieldId?:string;id:string;kind:'toggle'|'action'|'choices'|'stepper'|'slider'|'reading';appearance?:'temperature'|'white-brightness'|'rgb-brightness'|'curtain-position'|'sensor-reading';curtainOpening?:CurtainOpening;label:string;value:Json|null;state?:string|null;readingUnit?:string;hourlyReading?:{time:number;low:number;high:number};enabled:boolean;readBlocked?:boolean;reason:string|null;options:{label:string;value:Json}[];range:{min:number;max:number;step:number;unit:string}|null;pending?:'sending'|'uncertain';message?:string;error?:string}
export interface HomeCardPresentation {did:string;templateId:string;revision:number;observedAt?:number;headerControl:string|null;rows:string[][];controls:CardControl[];projections?:{controlId:string;value:Json;effects?:{fieldId:string;value:Json}[];controls:{id:string;enabled:boolean;value:Json|null;label:string}[]}[]}
export interface PresentationUpdate {did:string;revision:number;presentation:HomeCardPresentation|null}
export interface CardConfirmation {templateId:string;revision:number;observedAt:number;control:CardControl;reading:Json}
export interface CardControlChange {expiresAt?:number;templateId:string;controlId:string;value:Json;requestId:string;confirmOnly?:boolean}
export interface CardControlResult {confirmationPolicy?:'submitOnly'|'readback'|null;expiresAt?:number|null;homeId:string;did:string;controlId:string;requestId:string;sequence?:number;submitted?:boolean;target?:Json|null;verified:boolean;actual:Json|null;message:string;presentation:HomeCardPresentation|null;confirmation?:CardConfirmation|null;card:HomeCardEntry|null;status:HomeCardStatus|null}
export interface HomeCardEntry {
    group?:{id:string;revision:number;readStartedAt?:number;members:{id:string;selected:boolean|null}[]}|null;
  did:string;kind:'power'|'curtain';selected:boolean|null;enabled:boolean;reason:string|null;
  visible:boolean;highlight:boolean;
  modeAllowed?:boolean|null;
  binding:{siid:number;piid:number};action:HomeCardIntent;cardType:number;
}
export interface HomeCardStatus {did:string;text:string;outletPower?:string;revision?:number;readStartedAt?:number;fields?:HomeCardStatusField[]}
export interface HomeCardStatusField {id:string;value:Json|null;text:string;writable:boolean;visible:boolean;live:boolean;liveAt?:number;format:{kind:'boolean'|'enum'|'number'|'position'|'raw';label:string;options:{value:Json;text:string}[];unit:string;precision:number|null;min:number|null;max:number|null;integral:boolean;percentage:boolean;divisor?:number;binding?:string;routerMetric?:'count'|'download'|'upload'};gates:{enable:{field:string;value:Json|null}[]|null;disable:{field:string;value:Json|null}[]|null;unknown:boolean}[]}
export interface RouterRate { value: number; unit: string | null }
export interface RouterReport {connectedDeviceCount?:number|null;did:string;model:string;fetchedAt:number;network:'ok'|'unknown';upload:RouterRate|null;download:RouterRate|null;wifi7:boolean|null}
export interface HomeCardReport {homeId:string;generation:number;cards:HomeCardEntry[];statuses?:HomeCardStatus[];presentations?:HomeCardPresentation[]}
export interface HomeCardResult {verified:boolean;message:string;card:HomeCardEntry|null;status?:HomeCardStatus|null;actual:HomeCardIntent|null}
export interface SwitchGroupResult {readback?:boolean;homeId:string;requestId:string;sequence:number;target:boolean;card:HomeCardEntry;failed:string[]}

export interface Property {
  pending?:'sending'|'uncertain';
  siid: number;
  piid: number;
  name: string;
  description: string;
  format: string;
  access: string[];
  unit?: string | null;
  value?: Json;
  code?: number | null;
  lastReported?: { value: Json; updatedAt: number | null; retrievedAt: number } | null;
  recentObservation?: { value: Json; expiresAt: number };
  unsupportedReason?: string | null;
  valueList?: { value: Json; description: string; localizedDescription?:string }[] | null;
  valueRange?: number[] | null;
}

export interface HistoryPoint { time: number; low: number; high: number; gateway: boolean; source?: string; bucketTime?: number; state?: 'measured' }
export interface HistoryChannel { name: 'temperature' | 'humidity'; unit: string; points: HistoryPoint[]; error: string | null; complete: boolean; sources?: string[]; completeness?: 'complete'|'partial'|'failed'; retryable?: boolean }
export type EnergyPeriod='week'|'month'|'year'|'currentMonth';
export interface EnergySelection {period:EnergyPeriod;date:string}
export interface EnergySummary {today:number|null;yesterday:number|null;month:number|null;switches:number|null;switchesMore:boolean;complete:boolean}
export interface EnergyReport {did:string;model:string;fetchedAt:number;selection:EnergySelection;start:number;end:number;points:{time:number;value:number}[];summary:EnergySummary;complete:boolean;error:AppError|null;warnings:string[]}
export interface SensorHistory {
  did: string;
  model: string;
  fetchedAt: number;
  start: number;
  end: number;
  channels: HistoryChannel[];
  warnings: string[];
}

export interface Action {
  siid: number;
  aiid: number;
  name: string;
  description: string;
  in: number[];
  out: number[];
  unsupportedReason?: string | null;
}

export type DirectCommand={property:Property;value:Json}|{action:Action;inputs:Json[]};

export interface Service {
  siid: number;
  name: string;
  description: string;
  properties: Property[];
  actions: Action[];
  events?: DeviceEvent[];
}

export interface DeviceEvent {siid:number;eiid:number;name:string;description:string;arguments:number[]}

export interface DevicePanel {
  did: string;
  model: string;
  specType?: string | null;
  services: Service[];
  capabilities?: import('./device-capabilities').DeviceCapabilities | null;
  unsupportedReason?: string | null;
  washerRuntime?:import('./washer-runtime').WasherRuntimeSnapshot|null;
  washerDrums?:import('./washer-runtime').WasherRuntimeSnapshot[];
  purifier?:import('./purifier').PurifierSnapshot|null;
  dispenser?:import('./dispenser').DispenserSnapshot|null;
}

export interface ControlResult {
  confirmationPolicy?:'submitOnly'|'readback'|null;
  verified: boolean;
  message: string;
  panel: DevicePanel;
}

export interface AppError {
  retryAfterSeconds?: number;
  kind: string;
  message: string;
  retryable: boolean;
  cameraDiagnostic?: CameraDiagnostic;
  cameraPriorDiagnostic?: CameraDiagnostic;
}

export type CameraLegacyMode = 'signed' | 'password' | 'unknown';
export type CameraTutkRemote = 'eligible' | 'region' | 'firmware' | 'peerFormat';

export interface CameraDiagnostic {
  batteryWake?:'profile'|'submitted'|'acknowledged'|'renegotiated';
  legacyMode?: CameraLegacyMode;
  initialVendor?: 1 | 3 | 6;
  stage: 'spec' | 'power' | 'wake' | 'homeInventory' | 'sharedInventory' | 'negotiation' | 'transport' | 'mediaPacket'
    | 'legacyCredentials' | 'cloudStart' | 'cloudReceipt' | 'cloudPlaylist' | 'cloudSegment';
  businessCode?: number;
  protocolId?: number;
  tutkVersion?: number;
  network?: CameraNetworkDiagnostic;
}

export interface CameraNetworkDiagnostic {
  transport: 'udp';
  route: 'lan' | 'punch' | 'relay';
  directorySource?: 'dns' | 'dnsFiltered' | 'dnsTimeout' | 'dnsError';
  directoryCount?: number;
  directPhase?: 'rendezvous' | 'punch';
  remoteEligibility?: CameraTutkRemote;
  relayStatus?: 'pending' | 'granted' | 'allocated' | 'unsupported' | 'unavailable' | 'timeout' | 'denied';
  path?: 'missingHost' | 'crossSubnet' | 'onLink' | 'ambiguous' | 'noOnLink' | 'unknown';
  phase?: 'route' | 'discovery' | 'directory' | 'rendezvous' | 'punch' | 'relayRequest' | 'relaySession' | 'handshake' | 'authentication';
  sameSubnet?: boolean;
  candidatesCount?: number;
  targetReplies?: number;
  unrecognizedReplies?: number;
  unrecognizedLengths?: number[];
  unidentifiedHeaders?: number;
  tutkHeaders?: number;
  udpPortUnreachable?: boolean;
  remoteProbe?: {
    sent: number;
    sendErrors: number;
    receiveErrors: number;
    otherSources: number;
    changedPorts: number;
    prefixReplies: number;
    matchingReplies: number;
    elapsedMs: number;
    setupError?: 'peerFormat' | 'session' | 'socket';
    ioError?: 'permissionDenied' | 'unreachable' | 'portUnreachable' | 'timeout' | 'other';
  };
  arpReachable?: boolean;
  firewallEnabled?: boolean;
  firewallBlockRule?: boolean;
  outboundDefaultBlocked?: boolean;
  inboundDefaultBlocked?: boolean;
  inboundAllowRule?: boolean;
}

export interface DeviceContext {
  homeId: string;
  generation: number;
  did: string;
  /** Main-window camera gallery lease, bound to one authorized member. */
  galleryId?: string;
}
