/**
 * Frozen Plugin API v3 TypeScript SDK Contracts (Phase 0 Baseline).
 *
 * Paired 1:1 with:
 * - `src-tauri/src/plugin_v3/manifest.rs`
 * - `src-tauri/src/plugin_v3/protocol.rs`
 * - `src-tauri/src/plugin_v3/registry_schema.rs`
 * - `src-tauri/src/plugin_v3/mcp_contract.rs`
 * - `src/plugin-card-snapshot.ts`
 *
 * Zero runtime dependencies.
 */

export type JsonPrimitive = string | number | boolean | null;
export type Json = JsonPrimitive | JsonObject | JsonArray;
export interface JsonObject {
  [key: string]: Json | undefined;
}
export type JsonArray = Json[];

export interface JsonSchemaObject {
  type: 'object';
  additionalProperties: false;
  properties: Record<string, Json>;
  required?: string[];
}

export interface Disposable {
  dispose(): void;
}

// ============================================================================
// Platform, Capabilities, and Manifest (manifest.rs)
// ============================================================================

export type HostOs = 'windows' | 'macos' | 'linux';
export type HostArch = 'x64' | 'arm64';
export type TargetPlatform =
  | 'windows-x64'
  | 'windows-arm64'
  | 'macos-x64'
  | 'macos-arm64'
  | 'linux-x64'
  | 'linux-arm64';
export type PlatformSelector = HostOs | TargetPlatform;
export type PackageKind = 'installer' | 'portable' | 'app' | 'deb' | 'rpm' | 'unknown';

export interface HostPlatform {
  readonly os: HostOs;
  readonly arch: HostArch;
  readonly target: TargetPlatform;
  readonly packageKind: PackageKind;
  readonly hostVersion: string;
}

export type CapabilityKey =
  | 'runtime.js'
  | 'runtime.sidecar'
  | 'net.public'
  | 'net.lan'
  | 'net.loopback'
  | 'crypto'
  | 'mijia'
  | 'notify'
  | 'storage'
  | 'files'
  | 'services'
  | 'ble'
  | 'hid'
  | 'serial'
  | 'hardware.display'
  | 'telemetry'
  | 'telemetry.service'
  | 'hardware.gpu'
  | 'hardware.fans'
  | 'hardware.wmi'
  | 'desktopWidgets';

export interface CapabilityCompatibilityHint {
  capability: CapabilityKey;
  severity: 'info' | 'error';
  code: string;
  message: string;
}

export interface NetPermissions {
  public?: { domains: string[] };
  lan?: boolean | { cidrs: string[] };
  loopback?: { ports: number[] };
}

export interface HidDeviceFilter {
  vendorId: number;
  productId?: number;
  usagePage?: number;
  usage?: number;
}

export interface UsbVidPidFilter {
  vendorId: number;
  productId: number;
}

export interface HardwarePermissions {
  /** L1 main-process user-mode display refresh rate / DDC-CI control. */
  display?: boolean;
  /** L2 hardware-broker GPU control. */
  gpu?: boolean;
  /** L2 hardware-broker motherboard/laptop PWM fan control. */
  fans?: boolean;
  /** L2 hardware-broker OEM WMI channel control. */
  wmi?: boolean;
}

export interface PermissionsSpec {
  net?: NetPermissions;
  crypto?: boolean;
  ble?: boolean | { serviceUuids?: string[]; namePrefixes?: string[] };
  hid?: boolean | { devices: HidDeviceFilter[] };
  serial?: boolean | { devices: UsbVidPidFilter[] };
  hardware?: HardwarePermissions;
  /** Basic user-mode host telemetry (allowed on Windows portable with user-mode sensors). */
  telemetry?: boolean;
  /** Deep LHM/PawnIO telemetry service (`telemetry.service`, Windows x64 installer only). */
  telemetryService?: boolean;
  mijia?: boolean | { read?: boolean; write?: boolean; scenes?: boolean };
  notify?: boolean;
  storage?: boolean;
  files?: boolean | { accept?: string[]; maxBytes?: number };
  services?: { provide?: string[]; use?: string[] };
  desktopWidgets?: boolean;
}

export interface SidecarLibrary {
  path: string;
  sha256: string;
}

export interface SidecarBinary {
  path: string;
  sha256: string;
  libraries?: SidecarLibrary[];
}

export type RuntimeSpec =
  | { kind: 'js'; entry: string }
  | {
      kind: 'sidecar';
      executable: Partial<Record<TargetPlatform, SidecarBinary>>;
      elevation?: 'user' | 'admin';
      hardwareRecoveryHook?: boolean;
    };

export interface PluginManifestV3 {
  apiVersion: 3;
  id: string;
  name: string;
  version: string;
  description?: string;
  author?: string;
  homepage?: string;
  license?: string;
  minHost: string;
  icon?: string;
  platforms: PlatformSelector[];
  runtime: RuntimeSpec;
  permissions?: PermissionsSpec;
  optionalPermissions?: PermissionsSpec;
}

// ============================================================================
// Standard Error Codes, Device Single Source of Truth, Cards & Deltas
// ============================================================================

export type PluginV3ErrorCode =
  | 'pluginUnsupportedPlatform'
  | 'pluginHostTooOld'
  | 'pluginLegacyApi'
  | 'INVALID_SERVICE_NAMESPACE'
  | 'SERVICE_ALREADY_PROVIDED'
  | 'SERVICE_SUSPENDED'
  | 'SERVICE_CYCLE_DETECTED'
  | 'CAUSAL_LOOP_DETECTED'
  | 'BUS_CONTENTION'
  | 'FORBIDDEN_HOST_PORT'
  | 'RATE_LIMITED'
  | 'TOO_MANY_INFLIGHT'
  | 'sidecarBlockedBySecuritySoftware'
  | 'pluginMcpDisabled'
  | 'hardwareWriteBlockedByMcp'
  | 'RuntimeInterrupted'
  | 'OutOfMemory'
  | 'INVALID_PARAMS'
  | 'PERMISSION_DENIED'
  | 'DEVICE_NOT_FOUND'
  | 'CIRCUIT_OPEN';

export type RiskTier = 'L1' | 'L2' | 'L3';

export type DeviceCategory =
  | 'cooler'
  | 'light'
  | 'ac'
  | 'curtain'
  | 'switch'
  | 'sensor'
  | 'pc-hardware'
  | 'peripheral'
  | 'other';

export interface EnumOption {
  value: string | number;
  label: string;
}

export interface DevicePropertySchema {
  label: string;
  valueType: 'boolean' | 'number' | 'integer' | 'string' | 'enum' | 'array';
  unit?: string;
  min?: number;
  max?: number;
  step?: number;
  enumValues?: EnumOption[];
  readable: boolean;
  writable: boolean;
  riskTier?: RiskTier;
}

export interface DeviceActionSchema {
  label: string;
  description: string;
  inputSchema: JsonSchemaObject;
  riskTier: RiskTier;
  idempotent: boolean;
}

/**
 * Subtitle fragment in `CardTemplateBinding.subtitle`.
 * Rust host evaluation is the authoritative source of truth:
 * - Enum properties default to their matching `enumValues[i].label`.
 * - Boolean values default to `'开'` / `'关'`.
 * - Numeric properties round to `decimals` (clamped 0..=6).
 * - Missing/null values render `fallback` or `'—'` (keeping `0` distinct from missing).
 */
export type CardTextPart =
  | { literal: string }
  | {
      prop: string;
      prefix?: string;
      suffix?: string;
      fallback?: string;
      decimals?: number;
    };

export interface CardShortcutBinding {
  kind: 'power' | 'action';
  prop?: string;
  action?: string;
  icon?: string;
}

export interface CardLargePresentationBinding {
  kind: 'slider' | 'stepper' | 'brightness' | 'curtain' | 'readings';
  prop?: string;
  action?: string;
  label?: string;
  unit?: string;
  min?: number;
  max?: number;
  minProp?: string;
  maxProp?: string;
  step?: number;
  readingProps?: string[];
}

export interface PluginLargeReadingItem {
  id: string;
  label: string;
  text: string;
}

export interface PluginLargeCardState {
  value?: Json;
  min?: number;
  max?: number;
  step?: number;
  unit?: string;
  readings?: PluginLargeReadingItem[];
}

export interface CardTemplateBinding {
  artwork?: string;
  connectionProp?: string;
  subtitle: CardTextPart[];
  activeProp?: string;
  shortcut?: CardShortcutBinding;
  largePresentation?: CardLargePresentationBinding;
}

export interface DeviceCapabilityDescriptor {
  deviceId: string;
  name: string;
  category: DeviceCategory;
  riskTier: RiskTier;
  properties: Record<string, DevicePropertySchema>;
  actions: Record<string, DeviceActionSchema>;
  card?: CardTemplateBinding;
}

export type CardConnectionState = 'reading' | 'connected' | 'disconnected';

export interface CardRenderOverride {
  name?: string;
  artwork?: string;
  subtitle?: string;
  active?: boolean;
}

export interface PublishStatePayload {
  connection?: CardConnectionState;
  properties?: Record<string, Json>;
  cardOverride?: CardRenderOverride;
}

export interface PluginCardSnapshot {
  cardId: string;
  pluginId: string;
  deviceId: string;
  name: string;
  category: DeviceCategory;
  artwork?: string;
  connection: CardConnectionState;
  subtitle: string;
  active: boolean;
  shortcut?: CardShortcutBinding;
  largePresentation?: CardLargePresentationBinding;
  largeState?: PluginLargeCardState;
  reloadEpoch?: number;
  revision: number;
}

export interface PluginCardPatch {
  cardId: string;
  name?: string;
  artwork?: string | null;
  connection?: CardConnectionState;
  subtitle?: string;
  active?: boolean;
  shortcut?: CardShortcutBinding | null;
  largePresentation?: CardLargePresentationBinding | null;
  largeState?: PluginLargeCardState | null;
  reloadEpoch?: number;
}

export type CardOp =
  | { op: 'upsert'; card: PluginCardSnapshot }
  | { op: 'patch'; patch: PluginCardPatch }
  | { op: 'remove'; cardId: string };

export interface PluginCardDelta {
  fromRevision?: number;
  revision: number;
  pluginId: string;
  ops: CardOp[];
}

// ============================================================================
// BlockNode Detail UI Tree (Existing ui-kit + 5 New General Blocks)
// ============================================================================

export interface SwitchBlockItem {
  id: string;
  label: string;
  prop?: string;
  checked: boolean;
  disabled?: boolean;
  action?: string;
}

export interface ModeBlockOption {
  value: Json;
  label: string;
  icon?: string;
  disabled?: boolean;
}

export interface SegmentedOption {
  value: string;
  label: string;
}

export type CurtainOpeningKind = 'left' | 'right' | 'double';

export interface CurvePoint {
  x: number;
  y: number;
}

export interface ReadingBlockItem {
  id: string;
  label: string;
  value: string;
  unit?: string;
  icon?: string;
}

export interface DropdownOption {
  value: string;
  label: string;
}

export type InputFieldKind = 'text' | 'number' | 'password';

export interface FooterButton {
  label: string;
  action: string;
  disabled?: boolean;
}

export type ChartKind = 'line' | 'bar';

export interface ChartSeries {
  id: string;
  label: string;
  values: (number | null)[];
  color?: string;
}

export interface WizardStep {
  id: string;
  title: string;
  description: string;
}

export interface ChecklistItem {
  id: string;
  label: string;
  subtitle?: string;
  group?: string;
  checked: boolean;
  disabled?: boolean;
}

export type BannerTone = 'info' | 'warning' | 'error';

export interface HeaderConnectionInfo {
  label: string;
  online: boolean;
  transport?: string;
}

export interface HeaderMetricItem {
  label: string;
  value: string;
}

export interface HeaderStatusItem {
  label: string;
  value: string;
  icon?: string;
}

export type ModeCardVariant = 'icons' | 'segments';

export interface ModeHeaderSwitch {
  id: string;
  label: string;
  checked: boolean;
  disabled?: boolean;
  action: string;
}

export type BlockNode =
  | {
      type: 'header';
      blockId: string;
      title: string;
      subtitle?: string;
      artwork?: string;
      badge?: string;
      connection?: HeaderConnectionInfo;
      metrics?: HeaderMetricItem[];
      status?: HeaderStatusItem[];
    }
  | {
      type: 'section';
      blockId: string;
      title: string;
    }
  | {
      type: 'power-card';
      blockId: string;
      label: string;
      prop?: string;
      on: boolean;
      disabled?: boolean;
      action?: string;
    }
  | {
      type: 'switches';
      blockId: string;
      title?: string;
      items: SwitchBlockItem[];
    }
  | {
      type: 'mode-card';
      blockId: string;
      title: string;
      subtitle?: string;
      prop?: string;
      selected: Json;
      options: ModeBlockOption[];
      variant?: ModeCardVariant;
      headerSwitch?: ModeHeaderSwitch;
      disabled?: boolean;
      action?: string;
    }
  | {
      type: 'segmented';
      blockId: string;
      title?: string;
      prop?: string;
      selected: string;
      options: SegmentedOption[];
      disabled?: boolean;
      action?: string;
    }
  | {
      type: 'slider';
      blockId: string;
      title: string;
      prop?: string;
      value: number | null;
      min: number;
      max: number;
      step: number;
      unit?: string;
      decimals?: number;
      discrete?: boolean;
      valueLabels?: string[];
      footerSwitch?: SwitchBlockItem;
      disabled?: boolean;
      action?: string;
    }
  | {
      type: 'stepper';
      blockId: string;
      title: string;
      prop?: string;
      value: number | null;
      min: number;
      max: number;
      step: number;
      unit?: string;
      decimals?: number;
      disabled?: boolean;
      action?: string;
    }
  | {
      type: 'brightness';
      blockId: string;
      title: string;
      prop?: string;
      value: number | null;
      min: number;
      max: number;
      step: number;
      disabled?: boolean;
      action?: string;
    }
  | {
      type: 'color-temp';
      blockId: string;
      title: string;
      prop?: string;
      value: number | null;
      min: number;
      max: number;
      step: number;
      disabled?: boolean;
      action?: string;
    }
  | {
      type: 'curtain';
      blockId: string;
      title: string;
      prop?: string;
      value: number | null;
      opening: CurtainOpeningKind;
      disabled?: boolean;
      action?: string;
    }
  | {
      type: 'curve';
      blockId: string;
      title: string;
      points: CurvePoint[];
      xLabel: string;
      yLabel: string;
      xMin: number;
      xMax: number;
      yMin: number;
      yMax: number;
      yStep?: number;
      disabled?: boolean;
      action?: string;
    }
  | {
      type: 'color';
      blockId: string;
      title: string;
      prop?: string;
      hex?: string | null;
      colors?: string[];
      minColors?: number;
      maxColors?: number;
      presets?: string[];
      disabled?: boolean;
      action?: string;
    }
  | {
      type: 'readings';
      blockId: string;
      title?: string;
      items: ReadingBlockItem[];
    }
  | {
      type: 'dropdown';
      blockId: string;
      title: string;
      prop?: string;
      selected: string | null;
      options: DropdownOption[];
      disabled?: boolean;
      action?: string;
    }
  | {
      type: 'input';
      blockId: string;
      title: string;
      prop?: string;
      value: string;
      placeholder?: string;
      inputKind: InputFieldKind;
      disabled?: boolean;
      action?: string;
    }
  | {
      type: 'action-footer';
      blockId: string;
      primary: FooterButton;
      secondary?: FooterButton;
    }
  | {
      type: 'chart';
      blockId: string;
      title: string;
      chartKind: ChartKind;
      unit?: string;
      xLabels: string[];
      series: ChartSeries[];
    }
  | {
      type: 'wizard';
      blockId: string;
      title: string;
      stepIndex: number;
      steps: WizardStep[];
      qrPayload?: string;
      canBack: boolean;
      canNext: boolean;
      nextLabel?: string;
      action?: string;
    }
  | {
      type: 'checklist';
      blockId: string;
      title: string;
      searchable: boolean;
      items: ChecklistItem[];
      submitLabel?: string;
      action?: string;
    }
  | {
      type: 'file-picker';
      blockId: string;
      title: string;
      description?: string;
      accept: string[];
      maxBytes: number;
      selectedName?: string;
      action?: string;
    }
  | {
      type: 'banner';
      blockId: string;
      tone: BannerTone;
      title: string;
      message: string;
      actionLabel?: string;
      action?: string;
    }
  | {
      type: 'progress';
      blockId: string;
      title: string;
      value: number | null;
      max: number;
      indeterminate: boolean;
      detail?: string;
    };

// ============================================================================
// Service Seam & CausalContext (ADR-07 / Section 5.2)
// ============================================================================

export type ServiceHandleState = 'available' | 'suspended';

export interface CausalContext {
  traceId: string;
  originPluginId: string;
  hop: number;
  visited: string[];
}

export interface ServiceCallMeta {
  callerPluginId: string;
  causal: CausalContext;
}

export interface ServiceHandle<
  T extends Record<string, (params: Json) => Promise<Json>> = Record<
    string,
    (params: Json) => Promise<Json>
  >,
> {
  readonly name: string;
  readonly providerPluginId: string | null;
  readonly state: ServiceHandleState;
  call<K extends keyof T>(
    method: K,
    params: Parameters<T[K]>[0],
    opts?: { timeoutMs?: number; callStack?: string[]; causal?: CausalContext }
  ): ReturnType<T[K]>;
  onStateChange(listener: (state: ServiceHandleState) => void): Disposable;
  dispose(): void;
}

export interface ServicesApi {
  provide(
    name: string,
    version: string,
    methods: Record<string, (params: Json, meta: ServiceCallMeta) => Promise<Json>>
  ): Disposable;
  use<T extends Record<string, (params: Json) => Promise<Json>>>(
    name: string,
    versionReq: string
  ): ServiceHandle<T>;
}

// ============================================================================
// Runtime Host API Surface (`PluginContext`)
// ============================================================================

export interface CapabilitiesApi {
  has(capability: CapabilityKey): boolean;
  list(): CapabilityKey[];
  hints(): CapabilityCompatibilityHint[];
}

export interface DevicesApi {
  register(descriptor: DeviceCapabilityDescriptor): Disposable;
  publishState(deviceId: string, payload: PublishStatePayload): void;
  remove(deviceId: string): void;
}

export interface BleDeviceInfo {
  id: string;
  name: string;
  connected: boolean;
  paired: boolean;
  lowEnergy?: boolean;
  battery?: number | null;
}

export interface BleConnection {
  readonly deviceId: string;
  read(serviceUuid: string, characteristicUuid: string): Promise<Uint8Array>;
  write(
    serviceUuid: string,
    characteristicUuid: string,
    data: Uint8Array,
    opts?: { withoutResponse?: boolean }
  ): Promise<void>;
  onNotify(
    serviceUuid: string,
    characteristicUuid: string,
    listener: (data: Uint8Array) => void
  ): Promise<Disposable>;
  close(): Promise<void>;
}

export interface BleApi {
  scan(opts?: { includeUnpaired?: boolean }): Promise<BleDeviceInfo[]>;
  connect(deviceId: string): Promise<BleConnection>;
}

export interface HidDeviceInfo {
  path: string;
  vendorId: number;
  productId: number;
  usagePage: number;
  usage: number;
  productName?: string;
}

export interface HidConnection {
  read(timeoutMs?: number): Promise<Uint8Array>;
  write(report: Uint8Array): Promise<void>;
  getFeatureReport(reportId: number, length: number): Promise<Uint8Array>;
  sendFeatureReport(report: Uint8Array): Promise<void>;
  close(): Promise<void>;
}

export interface HidApi {
  enumerate(): Promise<HidDeviceInfo[]>;
  open(path: string, opts?: { writable?: boolean }): Promise<HidConnection>;
}

export interface SerialPortInfo {
  id: string;
  vendorId: number;
  productId: number;
}

export interface SerialConnection {
  read(length: number, timeoutMs?: number): Promise<Uint8Array>;
  write(data: Uint8Array): Promise<void>;
  close(): Promise<void>;
}

export interface SerialApi {
  enumerate(): Promise<SerialPortInfo[]>;
  open(id: string, opts: { baudRate: number }): Promise<SerialConnection>;
}

export interface DisplayRefreshSnapshot {
  currentHz: number;
  ratesHz: number[];
}

export interface DisplayBrightnessInfo {
  current: number;
  min: number;
  max: number;
}

export interface DisplayInputSourceInfo {
  current: number;
  supported: number[];
}

export interface DisplayMonitorInfo {
  id: string;
  name: string;
  primary: boolean;
  supportsBrightness: boolean;
  brightness?: DisplayBrightnessInfo;
  inputSource?: DisplayInputSourceInfo;
}

/** L1 main-process user-mode display control (`hardware.display`, ADR-05). */
export interface DisplayApi {
  getRefreshRates(): Promise<DisplayRefreshSnapshot>;
  setRefreshRate(hz: number): Promise<void>;
  listMonitors(): Promise<DisplayMonitorInfo[]>;
  getBrightness(monitorId: string): Promise<DisplayBrightnessInfo>;
  setBrightness(monitorId: string, value: number): Promise<void>;
  getInputSource(monitorId: string): Promise<DisplayInputSourceInfo>;
  setInputSource(monitorId: string, code: number): Promise<void>;
}

export interface HardwareBounds {
  min: number;
  max: number;
  step: number;
  current: number;
}

export interface HardwareGpuInfo {
  physicalId: string;
  vendor: string;
  pci: string;
  uuid: string;
  name: string;
  powerBounds?: HardwareBounds;
  tempLimitBounds?: HardwareBounds;
  fanCount: number;
  fanBounds?: HardwareBounds;
  temperatureC?: number;
  hotspotC?: number;
  powerWatts?: number;
  fanPercent?: number;
  fanManual?: boolean;
}

export interface HardwareServiceStatus {
  mode: 'service' | 'session' | 'unsupported';
  serviceInstalled: boolean;
  serviceRunning: boolean;
  canInstallService: boolean;
  powerEpoch: number;
  powerSuspended: boolean;
  elevationBanner?: string;
  contentionBanner?: string;
}

export interface HardwareLeaseReceipt {
  leaseId: string;
  bus: string;
  physicalId: string;
  powerEpoch: number;
}

export interface HardwareWriteOutcome {
  accepted: boolean;
  value?: Json;
  errorCode?: string;
  contentionBanner?: string;
}

export interface HardwareApi {
  display: DisplayApi;
  status(): Promise<HardwareServiceStatus>;
  listGpus(): Promise<HardwareGpuInfo[]>;
  acquireLease(
    bus: 'gpu' | 'motherboard-pwm' | 'wmi' | 'ec' | 'smbus',
    physicalId: string
  ): Promise<HardwareLeaseReceipt>;
  heartbeatLease(leaseId: string): Promise<{ ok: boolean; powerEpoch: number }>;
  releaseLease(leaseId: string): Promise<void>;
  setGpuPower(leaseId: string, watts: number): Promise<HardwareWriteOutcome>;
  setGpuTempLimit(leaseId: string, celsius: number): Promise<HardwareWriteOutcome>;
  setGpuFan(
    leaseId: string,
    fan: number,
    mode: 'auto' | 'manual',
    percent?: number | null
  ): Promise<HardwareWriteOutcome>;
  setMotherboardPwm(
    leaseId: string,
    chipId: string,
    channel: number,
    percent: number
  ): Promise<HardwareWriteOutcome>;
  wmiWrite(
    leaseId: string,
    namespace: string,
    channel: string,
    value: Json
  ): Promise<HardwareWriteOutcome>;
}

export type TelemetryMetricKey =
  | 'cpuTemperature'
  | 'cpuUtilization'
  | 'gpuTemperature'
  | 'gpuUtilization'
  | 'memoryUtilization'
  | 'gpuPower'
  | 'gpuFanSpeed'
  | 'cpuPower'
  | 'cpuFrequency'
  | 'cpuFanSpeed'
  | 'systemFanSpeed'
  | 'gpuHotspotTemperature'
  | 'gpuFrequency'
  | 'gpuFanRpm'
  | 'diskTemperature';

export type TelemetryHostInfoKey =
  | 'cpuName'
  | 'cpuSpecs'
  | 'motherboardName'
  | 'biosVersion'
  | 'memorySummary'
  | 'gpuSummary'
  | 'storageSummary'
  | 'osVersion'
  | 'batterySummary';

export interface TelemetrySample {
  metric: TelemetryMetricKey | (string & {});
  value: number;
  source: string;
}

export interface TelemetryApi {
  read(metrics: (TelemetryMetricKey | (string & {}))[]): Promise<Record<string, TelemetrySample>>;
  hostInfo(key: TelemetryHostInfoKey | (string & {})): Promise<string | null>;
}

export interface EncryptedStreamHandle {
  send(plaintext: Uint8Array): Promise<void>;
  onFrame(listener: (plaintext: Uint8Array) => void): Disposable;
  close(): Promise<void>;
}

export interface TcpSocketHandle {
  send(data: Uint8Array): Promise<void>;
  onData(listener: (data: Uint8Array) => void): Disposable;
  upgradeAead(opts: {
    cipher: 'chacha20-poly1305';
    txKey: Uint8Array;
    rxKey: Uint8Array;
    framing: 'hap-1024';
  }): Promise<EncryptedStreamHandle>;
  close(): Promise<void>;
}

export interface MdnsServiceRecord {
  serviceType: string;
  instanceName: string;
  host: string;
  port: number;
  addresses: string[];
  txt: Record<string, string>;
}

export interface MqttClientHandle {
  subscribe(topic: string): Promise<void>;
  publish(topic: string, payload: string | Uint8Array, opts?: { retain?: boolean }): Promise<void>;
  onMessage(listener: (topic: string, payload: Uint8Array) => void): Disposable;
  close(): Promise<void>;
}

export interface NetApi {
  fetch(
    url: string,
    init?: {
      method?: string;
      headers?: Record<string, string>;
      body?: string | Uint8Array;
      timeoutMs?: number;
    }
  ): Promise<{ status: number; headers: Record<string, string>; body: Uint8Array }>;
  connectTcp(host: string, port: number, opts?: { timeoutMs?: number }): Promise<TcpSocketHandle>;
  mdnsBrowse(serviceType: string, opts?: { timeoutMs?: number }): Promise<MdnsServiceRecord[]>;
  connectMqtt(opts: {
    host: string;
    port?: number;
    clientId?: string;
    username?: string;
    password?: string;
  }): Promise<MqttClientHandle>;
}

export interface CryptoApi {
  sha256(data: Uint8Array): Promise<Uint8Array>;
  sha512(data: Uint8Array): Promise<Uint8Array>;
  hmacSha256(key: Uint8Array, data: Uint8Array): Promise<Uint8Array>;
  randomBytes(length: number): Promise<Uint8Array>;
  ed25519: {
    generateKeypair(): Promise<{ publicKey: Uint8Array; privateKey: Uint8Array }>;
    sign(privateKey: Uint8Array, message: Uint8Array): Promise<Uint8Array>;
    verify(publicKey: Uint8Array, message: Uint8Array, signature: Uint8Array): Promise<boolean>;
  };
  x25519: {
    generateKeypair(): Promise<{ publicKey: Uint8Array; privateKey: Uint8Array }>;
    diffieHellman(privateKey: Uint8Array, peerPublicKey: Uint8Array): Promise<Uint8Array>;
  };
  aead: {
    seal(
      cipher: 'chacha20-poly1305' | 'aes-256-gcm',
      key: Uint8Array,
      nonce: Uint8Array,
      aad: Uint8Array,
      plaintext: Uint8Array
    ): Promise<Uint8Array>;
    open(
      cipher: 'chacha20-poly1305' | 'aes-256-gcm',
      key: Uint8Array,
      nonce: Uint8Array,
      aad: Uint8Array,
      ciphertext: Uint8Array
    ): Promise<Uint8Array>;
  };
  srp6a: {
    start(username: string, password: string): Promise<{ sessionId: string; publicA: Uint8Array }>;
    computeProof(
      sessionId: string,
      salt: Uint8Array,
      serverPublicB: Uint8Array
    ): Promise<{
      sessionKey: Uint8Array;
      clientProof: Uint8Array;
      expectedServerProof: Uint8Array;
    }>;
    verifyServerProof(sessionId: string, serverProof: Uint8Array): Promise<boolean>;
  };
}

export interface StorageApi {
  get<T extends Json = Json>(key: string): Promise<T | null>;
  set(key: string, value: Json): Promise<void>;
  delete(key: string): Promise<void>;
  getSecret(key: string): Promise<string | null>;
  setSecret(key: string, value: string): Promise<void>;
  deleteSecret(key: string): Promise<void>;
}

export interface FileHandle {
  readonly handleId: string;
  readonly name: string;
  readonly size: number;
  readonly mime: string;
}

export interface FilesApi {
  readChunk(handleId: string, offset: number, length: number): Promise<Uint8Array>;
  close(handleId: string): Promise<void>;
  release?(handleId: string): Promise<void>;
}

export interface MijiaWriteOutcome {
  accepted: boolean;
  retryAfterSeconds?: number;
  causal?: CausalContext;
}

export interface MijiaApi {
  readProperties(
    homeId: string,
    requests: { did: string; siid: number; piid: number }[]
  ): Promise<{ did: string; siid: number; piid: number; value: Json; code: number }[]>;
  setProperty(
    homeId: string,
    did: string,
    siid: number,
    piid: number,
    value: Json,
    causal?: CausalContext
  ): Promise<MijiaWriteOutcome>;
  runScene(
    homeId: string,
    sceneId: string,
    causal?: CausalContext
  ): Promise<MijiaWriteOutcome>;
}

export interface NotifyApi {
  send(opts: { title: string; body: string }): Promise<void>;
}

export interface SchedulerApi {
  setInterval(fn: () => void | Promise<void>, intervalMs: number): Disposable;
  setTimeout(fn: () => void | Promise<void>, delayMs: number): Disposable;
}

export interface PluginLogger {
  debug(message: string, fields?: JsonObject): void;
  info(message: string, fields?: JsonObject): void;
  warn(message: string, fields?: JsonObject): void;
  error(message: string, fields?: JsonObject): void;
}

export interface PluginContext {
  readonly pluginId: string;
  readonly platform: HostPlatform;
  readonly capabilities: CapabilitiesApi;
  readonly devices: DevicesApi;
  readonly services: ServicesApi;
  readonly ble: BleApi;
  readonly hid: HidApi;
  readonly serial: SerialApi;
  readonly display: DisplayApi;
  readonly hardware: HardwareApi;
  readonly telemetry: TelemetryApi;
  readonly net: NetApi;
  readonly crypto: CryptoApi;
  readonly storage: StorageApi;
  readonly files: FilesApi;
  readonly mijia: MijiaApi;
  readonly notify: NotifyApi;
  readonly scheduler: SchedulerApi;
  readonly log: PluginLogger;
  onDispose(cleanup: () => void | Promise<void>): Disposable;
}

export interface CardActionEvent {
  deviceId: string;
  action: string;
  value?: Json;
}

export interface BlockActionEvent {
  deviceId: string;
  blockId: string;
  action: string;
  value?: Json;
  fileHandle?: FileHandle;
}

export interface PluginDefinition {
  setup(ctx: PluginContext): void | Promise<void>;
  renderDetail?(deviceId: string): BlockNode[] | Promise<BlockNode[]>;
  onCardAction?(event: CardActionEvent): void | Promise<void>;
  onBlockAction?(event: BlockActionEvent): void | Promise<void>;
}

// ============================================================================
// Frozen QuickJS-NG Polyfill Globals Contract (Section 3.1)
// ============================================================================

export interface QuickJsPolyfillGlobals {
  readonly console: Pick<Console, 'debug' | 'info' | 'log' | 'warn' | 'error'>;
  readonly TextEncoder: typeof TextEncoder;
  readonly TextDecoder: typeof TextDecoder;
  readonly URL: typeof URL;
  readonly URLSearchParams: typeof URLSearchParams;
  readonly AbortController: typeof AbortController;
  readonly AbortSignal: typeof AbortSignal;
  readonly atob: (encoded: string) => string;
  readonly btoa: (raw: string) => string;
  readonly structuredClone: <T>(value: T) => T;
  readonly queueMicrotask: (callback: () => void) => void;
  readonly performance: { now(): number };
  readonly setTimeout: (handler: () => void, timeoutMs?: number) => number;
  readonly clearTimeout: (id: number) => void;
  readonly setInterval: (handler: () => void, intervalMs?: number) => number;
  readonly clearInterval: (id: number) => void;
}

export { blocks } from './blocks.js';
