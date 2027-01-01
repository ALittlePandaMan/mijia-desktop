/**
 * Lightweight Plugin API v3 frontend card delta sync & 30-second sleep self-healing store.
 *
 * Shared cleanly with main window & desktop widgets; strictly zero heavy dependencies
 * (no ECharts, zrender, mpegts, or detail block renderers).
 */
import { PluginCardOperations } from './plugin-card-operations';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import {
  applyCardDelta,
  type PluginCardDelta,
  type PluginCardSnapshot,
} from './plugin-card-snapshot';

export interface PluginV3CardSyncResponse {
  reset: boolean;
  revision: number;
  deltas: PluginCardDelta[];
  cards?: PluginCardSnapshot[];
}

export interface PluginV3LogEntry {
  timestampMs: number;
  level: string;
  message: string;
  fields?: unknown;
}

export interface PluginV3FileHandle {
  handleId: string;
  name: string;
  size: number;
  mime: string;
}

export interface PluginV3HardwareServiceStatus {
  mode: 'service' | 'session' | 'unsupported';
  serviceInstalled: boolean;
  serviceRunning: boolean;
  canInstallService: boolean;
  powerEpoch: number;
  powerSuspended: boolean;
  elevationBanner?: string;
  contentionBanner?: string;
}

export interface PluginV3SidecarInfo {
  executablePath: string;
  executableSha256: string;
  libraryCount: number;
  approvalDigest: string;
  approved: boolean;
  needsReapproval: boolean;
  elevation: 'user' | 'admin';
  hardwareRecoveryHook: boolean;
}

export interface PluginV3StandardServiceCandidate {
  pluginId: string;
  version: string;
  methods: string[];
  active: boolean;
}

export interface PluginV3StandardServiceSummary {
  serviceName: string;
  activeProviderId?: string;
  preferredProviderId?: string;
  candidates: PluginV3StandardServiceCandidate[];
}

export interface PluginV3MijiaGrant {
  allowedHomes: string[];
  allowRead: boolean;
  allowWrite: boolean;
  allowScenes: boolean;
}

export interface PluginV3StoreRelease {
  version: string;
  minHost: string;
  runtimeKind: 'js' | 'sidecar';
  platforms: string[];
  requiredCapabilities: string[];
  optionalCapabilities: string[];
  downloadUrl: string;
  sha256: string;
  sizeBytes: number;
  releaseNotes?: string;
  sidecarTargets?: string[];
}

export interface PluginV3StoreEntry {
  id: string;
  name: string;
  description: string;
  author: string;
  homepage?: string;
  iconUrl?: string;
  runtimeKind: 'js' | 'sidecar';
  categories: string[];
  latestVersion: string;
  platforms: string[];
  platformsLabel: string;
  requiredCapabilities: string[];
  compatible: boolean;
  incompatibleReason?: string;
  installRelease?: PluginV3StoreRelease;
  installedVersion?: string;
  updateAvailable: boolean;
  updateBlockedReason?: string;
}

export interface PluginV3StoreCatalog {
  hostPlatform: string;
  hostVersion: string;
  generatedAt: string;
  plugins: PluginV3StoreEntry[];
}

export interface PluginV3StoreUrlPreview {
  url: string;
  sha256: string;
  sizeBytes: number;
  manifest: Record<string, unknown>;
  platformsLabel: string;
  compatible: boolean;
  incompatibleReason?: string;
  installedVersion?: string;
  updateBlocked: boolean;
}

export interface PluginV3Summary {
  id: string;
  source: { kind: 'installed' } | { kind: 'linked'; path: string };
  enabled: boolean;
  reloadEpoch: number;
  manifest: Record<string, unknown> | null;
  status:
    | { state: 'stopped' }
    | { state: 'running' }
    | { state: 'faulted'; code: string; reason: string; atMs: number }
    | { state: 'incompatiblePlatform'; reason: string };
  compatibilityError?: Record<string, unknown>;
  sidecar?: PluginV3SidecarInfo;
}

export const pluginV3 = {
  status: () => invoke<Record<string, unknown>>('plugin_v3_host_status'),
  list: () => invoke<PluginV3Summary[]>('plugin_v3_list'),
  /** 加载本地插件目录 */
  pickDir: () => invoke<string | null>('plugin_v3_pick_dir'),
  /** 宿主安全文件选择器：仅返回随机作用域句柄与文件名元数据，绝不暴露磁盘路径 */
  pickFile: (cardId: string, accept: readonly string[], maxBytes: number) =>
    invoke<PluginV3FileHandle | null>('plugin_v3_pick_file', {
      cardId,
      accept: [...accept],
      maxBytes: Math.max(0, Math.trunc(maxBytes)),
    }),
  linkDir: (path: string) => invoke<PluginV3Summary>('plugin_v3_link_dir', { path }),
  /** 导入本地插件压缩包（.zip） */
  pickAndImportZip: () => invoke<PluginV3Summary | null>('plugin_v3_pick_and_import_zip'),
  importZip: (bytes: Uint8Array) =>
    invoke<PluginV3Summary>('plugin_v3_import_zip', { bytes: Array.from(bytes) }),
  /** 热重载 */
  reload: (pluginId: string) => invoke<number>('plugin_v3_reload', { pluginId }),
  setEnabled: (pluginId: string, enabled: boolean) =>
    invoke<void>('plugin_v3_set_enabled', { pluginId, enabled }),
  /** L3 原生 Sidecar 高危二次确认并启用（需在后端精确复核完整 pluginId 与 SHA-256） */
  approveSidecar: (pluginId: string, confirmedPluginId: string, sha256: string) =>
    invoke<PluginV3Summary>('plugin_v3_approve_sidecar', {
      pluginId,
      confirmedPluginId,
      sha256,
    }),
  uninstall: (pluginId: string) => invoke<void>('plugin_v3_uninstall', { pluginId }),
  /** 插件日志 */
  logs: (pluginId: string) => invoke<PluginV3LogEntry[]>('plugin_v3_logs', { pluginId }),
  cardsSync: (lastRevision: number) =>
    invoke<PluginV3CardSyncResponse>('plugin_v3_cards_sync', { lastRevision }),
  cardAction: (cardId: string, action: string, value?: unknown) =>
    invoke<void>('plugin_v3_card_action', { cardId, action, value: value ?? null }),
  renderDetail: (cardId: string) =>
    invoke<unknown[]>('plugin_v3_render_detail', { cardId }),
  blockAction: (
    cardId: string,
    blockId: string,
    action: string,
    value?: unknown,
    fileHandle?: PluginV3FileHandle
  ) =>
    invoke<void>('plugin_v3_block_action', {
      cardId,
      blockId,
      action,
      value: value ?? null,
      fileHandle: fileHandle ?? null,
    }),
  hardwareServiceStatus: () =>
    invoke<PluginV3HardwareServiceStatus>('plugin_v3_hardware_service_status'),
  installHardwareService: () =>
    invoke<PluginV3HardwareServiceStatus>('plugin_v3_install_hardware_service'),
  standardServices: () =>
    invoke<PluginV3StandardServiceSummary[]>('plugin_v3_standard_services'),
  setStandardServiceProvider: (serviceName: string, providerPluginId: string) =>
    invoke<PluginV3StandardServiceSummary[]>('plugin_v3_set_standard_service_provider', {
      serviceName,
      providerPluginId,
    }),
  getMijiaGrant: (pluginId: string) =>
    invoke<PluginV3MijiaGrant>('plugin_v3_get_mijia_grant', { pluginId }),
  setMijiaGrant: (pluginId: string, grant: PluginV3MijiaGrant) =>
    invoke<PluginV3MijiaGrant>('plugin_v3_set_mijia_grant', { pluginId, grant }),
  storeIndex: (registryUrl?: string) =>
    invoke<PluginV3StoreCatalog>('plugin_v3_store_index', {
      registryUrl: registryUrl ?? null,
    }),
  storePreviewUrl: (url: string) =>
    invoke<PluginV3StoreUrlPreview>('plugin_v3_store_preview_url', { url }),
  storeInstallUrl: (downloadUrl: string, expectedSha256?: string) =>
    invoke<PluginV3Summary>('plugin_v3_store_install_url', {
      downloadUrl,
      expectedSha256: expectedSha256 ?? null,
    }),
};

export interface CardsSyncTransport {
  sync(lastRevision: number): Promise<PluginV3CardSyncResponse>;
  listenDelta(handler: (delta: PluginCardDelta) => void): Promise<() => void>;
}

const defaultTransport: CardsSyncTransport = {
  sync: (lastRevision) => pluginV3.cardsSync(lastRevision),
  listenDelta: (handler) => listen<PluginCardDelta>('plugin-v3-card-delta', (ev) => handler(ev.payload)),
};

/**
 * Revision-tracked card store with automatic gap detection and 30s background-sleep self-healing.
 */
export class PluginV3CardsStore {
  private map = new Map<string, PluginCardSnapshot>();
  private rev = 0;
  private syncing = false;
  private disposed = false;
  private resyncPending = false;
  private listeners = new Set<() => void>();
  private unlisten?: () => void;

  constructor(private readonly transport: CardsSyncTransport = defaultTransport) {}

  get revision(): number {
    return this.rev;
  }

  cards(): PluginCardSnapshot[] {
    return [...this.map.values()];
  }

  get(cardId: string): PluginCardSnapshot | undefined {
    return this.map.get(cardId);
  }

  subscribe(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  private readonly operations = new Map<string, PluginCardOperations>();

  controls(snap: PluginCardSnapshot): PluginCardOperations {
    let controls = this.operations.get(snap.cardId);
    if (!controls) {
      controls = new PluginCardOperations(() => this.notify());
      this.operations.set(snap.cardId, controls);
      controls.accept(snap);
    }
    return controls;
  }

  resetControls(): void {
    for (const controls of this.operations.values()) controls.reset();
    this.operations.clear();
  }

  private emit(): void {
    for (const [id, controls] of this.operations) {
      controls.accept(this.map.get(id));
      if (!this.map.has(id)) this.operations.delete(id);
    }
    this.notify();
  }

  private notify(): void {
    for (const listener of this.listeners) listener();
  }

  async start(): Promise<void> {
    if (this.disposed) return;
    if (!this.unlisten) {
      const unlisten = await this.transport.listenDelta((delta) => this.acceptDelta(delta));
      if (this.disposed || this.unlisten) return unlisten();
      this.unlisten = unlisten;
    }
    await this.sync();
  }

  dispose(): void {
    this.disposed = true;
    this.unlisten?.();
    this.unlisten = undefined;
    this.resetControls();
    this.listeners.clear();
  }

  /** Accepts a live pushed (possibly coalesced) delta; triggers `sync()` only on true revision gaps. */
  acceptDelta(delta: PluginCardDelta): void {
    if (this.disposed || delta.revision <= this.rev) return;
    const fromRev =
      delta.fromRevision !== undefined
        ? Math.min(delta.fromRevision, delta.revision)
        : delta.revision;
    // A first delta may race the initial snapshot. A patch cannot create an unseen card.
    if (fromRev > this.rev + 1) {
      void this.sync().catch(() => {});
      return;
    }
    this.map = applyCardDelta(this.map, delta);
    this.rev = delta.revision;
    this.emit();
  }

  /** Called on startup, revision gap, or waking from 30s background idle/sleep. */
  async sync(): Promise<void> {
    if (this.disposed) return;
    if (this.syncing) {
      this.resyncPending = true;
      return;
    }
    this.syncing = true;
    try {
      const response = await this.transport.sync(this.rev);
      if (this.disposed || response.revision < this.rev) return;
      if (response.reset) {
        this.map = new Map((response.cards ?? []).map((card) => [card.cardId, card]));
        this.rev = response.revision;
        this.emit();
      } else if (response.deltas.length > 0) {
        let next = this.map;
        for (const delta of response.deltas) {
          if (delta.revision > this.rev) {
            next = applyCardDelta(next, delta);
            this.rev = delta.revision;
          }
        }
        this.map = next;
        this.rev = Math.max(this.rev, response.revision);
        this.emit();
      } else if (response.revision > this.rev) {
        this.rev = response.revision;
      }
    } finally {
      this.syncing = false;
      if (this.resyncPending) {
        this.resyncPending = false;
        void this.sync().catch(() => {});
      }
    }
  }
}
