/**
 * Lightweight Plugin API v3 card snapshot & incremental delta contracts.
 *
 * STRICT ZERO HEAVY DEPENDENCIES:
 * Shared between `src/main.ts` and `src/widget.ts` (desktop widgets).
 * Must NEVER import `echarts`, `zrender`, `mpegts.js`, detail blocks, or main-window modules.
 */

export const PLUGIN_CARD_PREFIX = '@plugin:';
export const PERIPHERAL_CARD_PREFIX = '@peripheral:';

const PLUGIN_ID_PATTERN = /^[a-z0-9][a-z0-9._-]{1,63}$/;
const DEVICE_ID_PATTERN = /^[a-z0-9][a-z0-9._-]{0,63}$/;
const MAX_PLUGIN_CARD_ID_LEN = 160;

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

export type CardConnectionState = 'reading' | 'connected' | 'disconnected';

export interface EnumOption {
  value: string | number;
  label: string;
}

export interface DevicePropertyDisplayMeta {
  valueType: 'boolean' | 'number' | 'integer' | 'string' | 'enum' | 'array';
  unit?: string;
  enumValues?: readonly EnumOption[];
}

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

export interface CardTemplateBinding {
  artwork?: string;
  connectionProp?: string;
  subtitle: CardTextPart[];
  activeProp?: string;
  shortcut?: CardShortcutBinding;
  largePresentation?: CardLargePresentationBinding;
}

export interface PluginLargeReadingItem {
  id: string;
  label: string;
  text: string;
}

export interface PluginLargeCardState {
  value?: unknown;
  min?: number;
  max?: number;
  step?: number;
  unit?: string;
  readings?: PluginLargeReadingItem[];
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
  projectionParts?: CardTextPart[];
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

/** Recognizes both v3 `@plugin:` cards and transitional v2 `@peripheral:` cards. */
export function isPluginCardId(did: string): boolean {
  return did.startsWith(PLUGIN_CARD_PREFIX) || did.startsWith(PERIPHERAL_CARD_PREFIX);
}

/** Strictly validates a v3 `@plugin:<pluginId>:<deviceId>` card identifier. */
export function isPluginV3CardId(did: string): boolean {
  return parsePluginCardId(did) !== null;
}

export function formatPluginCardId(pluginId: string, deviceId: string): string {
  if (!PLUGIN_ID_PATTERN.test(pluginId) || !DEVICE_ID_PATTERN.test(deviceId)) {
    throw new Error(`Invalid plugin card identity: ${pluginId}:${deviceId}`);
  }
  const cardId = `${PLUGIN_CARD_PREFIX}${pluginId}:${deviceId}`;
  if (cardId.length > MAX_PLUGIN_CARD_ID_LEN) {
    throw new Error(`Plugin card ID exceeds ${MAX_PLUGIN_CARD_ID_LEN} chars`);
  }
  return cardId;
}

export function parsePluginCardId(cardId: string): { pluginId: string; deviceId: string } | null {
  if (!cardId.startsWith(PLUGIN_CARD_PREFIX) || cardId.length > MAX_PLUGIN_CARD_ID_LEN) {
    return null;
  }
  const rest = cardId.slice(PLUGIN_CARD_PREFIX.length);
  const sep = rest.indexOf(':');
  if (sep <= 0 || sep !== rest.lastIndexOf(':')) return null;
  const pluginId = rest.slice(0, sep);
  const deviceId = rest.slice(sep + 1);
  if (!PLUGIN_ID_PATTERN.test(pluginId) || !DEVICE_ID_PATTERN.test(deviceId)) return null;
  return { pluginId, deviceId };
}

/**
 * Formats a property reading mirroring Rust `src-tauri/src/plugin_v3/protocol.rs#format_card_property_value`.
 * Note: Rust host subtitle output is the authoritative source of truth.
 * - Missing / null values return `fallback ?? '—'` while keeping `0` and `false` distinct.
 * - Enum properties resolve by default to the matching `enumValues[i].label`.
 * - Boolean values render `'开'` / `'关'` (matching existing Chinese cards).
 * - Numeric values round to `decimals` (clamped 0..=6) via `toFixed`.
 */
export function formatCardPropertyValue(
  value: unknown,
  meta?: DevicePropertyDisplayMeta,
  decimals?: number,
  fallback?: string
): string {
  if (value === null || value === undefined) {
    return fallback ?? '—';
  }
  if (meta?.enumValues) {
    const matched = meta.enumValues.find((option) => option.value === value);
    if (matched) return matched.label;
  }
  if (typeof value === 'number') {
    if (!Number.isFinite(value)) return fallback ?? '—';
    if (decimals !== undefined) {
      const clamped = Math.max(0, Math.min(6, Math.trunc(decimals)));
      return value.toFixed(clamped);
    }
    return String(value);
  }
  if (typeof value === 'string') return value;
  if (typeof value === 'boolean') return value ? '开' : '关';
  return JSON.stringify(value);
}

/** Evaluates `CardTemplateBinding.subtitle` identically to Rust `protocol::derive_card_subtitle`. */
export function deriveCardSubtitle(
  parts: readonly CardTextPart[],
  properties: Readonly<Record<string, unknown>>,
  schemas?: Readonly<Record<string, DevicePropertyDisplayMeta>>
): string {
  const rendered: string[] = [];
  for (const part of parts) {
    if ('literal' in part) {
      if (part.literal.length > 0) rendered.push(part.literal);
      continue;
    }
    const raw = properties[part.prop];
    const text = formatCardPropertyValue(raw, schemas?.[part.prop], part.decimals, part.fallback);
    if (raw === null || raw === undefined) {
      rendered.push(text);
    } else {
      rendered.push(`${part.prefix ?? ''}${text}${part.suffix ?? ''}`);
    }
  }
  return rendered.join(' | ');
}

/** Applies an ordered `PluginCardDelta` to an immutable map of active card snapshots. */
export function applyCardDelta(
  current: ReadonlyMap<string, PluginCardSnapshot>,
  delta: PluginCardDelta
): Map<string, PluginCardSnapshot> {
  const next = new Map(current);
  for (const op of delta.ops) {
    if (op.op === 'upsert') {
      next.set(op.card.cardId, { ...op.card, revision: delta.revision });
    } else if (op.op === 'remove') {
      next.delete(op.cardId);
    } else if (op.op === 'patch') {
      const existing = next.get(op.patch.cardId);
      if (!existing) continue;
      const updated: PluginCardSnapshot = {
        ...existing,
        revision: delta.revision,
      };
      if (op.patch.name !== undefined) updated.name = op.patch.name;
      if (op.patch.artwork !== undefined) {
        if (op.patch.artwork === null) delete updated.artwork;
        else updated.artwork = op.patch.artwork;
      }
      if (op.patch.connection !== undefined) updated.connection = op.patch.connection;
      if (op.patch.subtitle !== undefined) updated.subtitle = op.patch.subtitle;
      if (op.patch.active !== undefined) updated.active = op.patch.active;
      if (op.patch.shortcut !== undefined) {
        if (op.patch.shortcut === null) delete updated.shortcut;
        else updated.shortcut = op.patch.shortcut;
      }
      if (op.patch.largePresentation !== undefined) {
        if (op.patch.largePresentation === null) delete updated.largePresentation;
        else updated.largePresentation = op.patch.largePresentation;
      }
      if (op.patch.largeState !== undefined) {
        if (op.patch.largeState === null) delete updated.largeState;
        else updated.largeState = op.patch.largeState;
      }
      if (op.patch.reloadEpoch !== undefined) {
        updated.reloadEpoch = op.patch.reloadEpoch;
      }
      next.set(updated.cardId, updated);
    }
  }
  return next;
}

/** Cross-platform `plugin-asset` URL builder matching Tauri WebView2 vs WKWebView/WebKitGTK mapping. */
export function pluginAssetUrl(
  pluginId: string,
  relPath: string,
  revision: string | number,
  os: 'windows' | 'macos' | 'linux'
): string {
  if (!PLUGIN_ID_PATTERN.test(pluginId)) {
    throw new Error(`Invalid pluginId for asset URL: ${pluginId}`);
  }
  const normalized = relPath.replace(/^assets\//, '');
  if (
    !normalized ||
    normalized.startsWith('/') ||
    normalized.includes('\\') ||
    normalized.includes(':') ||
    normalized.split('/').some((seg) => !seg || seg === '.' || seg === '..')
  ) {
    throw new Error(`Unsafe plugin asset path: ${relPath}`);
  }
  const encodedPath = normalized
    .split('/')
    .map((seg) => encodeURIComponent(seg))
    .join('/');
  const query = `?v=${encodeURIComponent(String(revision))}`;
  if (os === 'windows') {
    return `http://plugin-asset.localhost/${encodeURIComponent(pluginId)}/${encodedPath}${query}`;
  }
  return `plugin-asset://localhost/${encodeURIComponent(pluginId)}/${encodedPath}${query}`;
}
