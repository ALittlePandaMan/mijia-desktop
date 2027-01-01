/**
 * Main-window Plugin API v3 UI host integration:
 * - Home grid card rendering & in-place updates (shared native shortcut & geometry with desktop widgets)
 * - Detail drawer powered by `src/ui/plugin-blocks.ts` inside the native `detailPage` / `product-panel` / `deviceSurfaces` shell
 * - Settings panel section for 「加载本地插件目录 / 热重载 / 插件日志」 (production-boundary safe copy)
 */
import './peripheral-card.css';
import './peripheral-room.css';
import './plugin-controls.css';
import { icon, resolveShortcutIconName } from '../icons';
import { PluginCardOperations } from '../plugin-card-operations';
import { pluginAssetUrl, type PluginCardSnapshot } from '../plugin-card-snapshot';
import {
  pluginV3,
  type PluginV3CardsStore,
  type PluginV3LogEntry,
  type PluginV3Summary,
} from '../plugin-v3';
import { createShortcut, updateShortcut, type ShortcutState } from '../ui-kit/cards/shortcut';
import { controlRegion, detailPage } from '../ui-kit/layout/detail';
import { mountModal } from '../ui-kit/overlays/modal';
import type { CardSize } from '../card-size';
import { pluginLargeCardPresentation, updateCardControls } from './card-controls';
import { deviceCardFrame, updateDeviceCaption } from './device-card-view';
import { deviceDetailHeader, deviceLoading } from './device-loading';
import { deviceSurfaces } from './device-surfaces';
import { button, element } from './dom';

function hostOsName(): 'windows' | 'macos' | 'linux' {
  if (typeof navigator === 'undefined') return 'windows';
  if (/mac/i.test(navigator.platform)) return 'macos';
  if (/linux/i.test(navigator.platform)) return 'linux';
  return 'windows';
}

function artworkKeyFor(snap: PluginCardSnapshot): string {
  return snap.artwork ? `${snap.pluginId}:${snap.artwork}:${snap.reloadEpoch ?? 0}` : '';
}

function createPluginArtwork(snap: PluginCardSnapshot): HTMLElement {
  const art = element('span', 'device-artwork peripheral-artwork');
  art.setAttribute('aria-hidden', 'true');
  art.dataset.artworkKey = artworkKeyFor(snap);
  art.append(icon('device'));
  if (snap.artwork) {
    const img = element('img', 'device-product-image peripheral-product-image');
    img.alt = '';
    img.decoding = 'async';
    img.addEventListener(
      'error',
      () => {
        art.classList.remove('has-product');
        art.replaceChildren(icon('device'));
      },
      { once: true }
    );
    try {
      img.src = pluginAssetUrl(snap.pluginId, snap.artwork, snap.reloadEpoch ?? 0, hostOsName());
      art.classList.add('has-product');
      art.replaceChildren(img);
    } catch {
      // Keep default device icon fallback.
    }
  }
  return art;
}

const cardControls = new WeakMap<HTMLElement, PluginCardOperations>();
const cardSnapshotStore = new WeakMap<HTMLElement, PluginCardSnapshot>();
function rollbackPluginV3Card(card: HTMLElement): void {
  const latest = cardSnapshotStore.get(card);
  if (!latest || !card.isConnected) return;
  const size = (card.dataset.cardSize as CardSize | undefined) ?? 'medium';
  updatePluginV3Card(card, latest, size);
}

function pluginShortcutState(
  snap: PluginCardSnapshot,
  getCard: () => HTMLElement | undefined
): ShortcutState {
  const online = snap.connection === 'connected';
  if (!snap.shortcut?.action && !snap.shortcut?.prop) {
    return { online, placeholder: 'blank' };
  }
  const action = snap.shortcut.action ?? snap.shortcut.prop!;
  const iconName = resolveShortcutIconName(snap.shortcut.icon);
  return {
    online,
    kind: snap.shortcut.kind,
    selected: snap.active,
    on: snap.shortcut.kind === 'power' && snap.active && online,
    enabled: online,
    label: snap.name,
    graphic: () => icon(iconName),
    graphicKey: iconName,
    press: () => {
      const card = getCard();
      const latest = (card ? cardSnapshotStore.get(card) : undefined) ?? snap;
      if (!card || latest.connection !== 'connected') return;
      void cardControls.get(card)?.shortcut(value => pluginV3.cardAction(latest.cardId, action, value));
    },
  };
}

export function updatePluginV3Card(
  card: HTMLElement,
  snap: PluginCardSnapshot,
  size: CardSize = 'medium',
  controls = cardControls.get(card) ?? new PluginCardOperations(() => rollbackPluginV3Card(card))
): void {
  cardControls.set(card, controls);
  cardSnapshotStore.set(card, snap);
  controls.accept(snap);
  snap = controls.display(snap);
  const heading = card.querySelector('h3');
  if (heading && heading.textContent !== snap.name) heading.textContent = snap.name;
  updateDeviceCaption(card, snap.subtitle);
  const online = snap.connection === 'connected';
  card.dataset.cardSize = size;
  card.classList.toggle('is-active', snap.active && online);
  card.classList.toggle('offline', snap.connection === 'disconnected');

  const existingArt = card.querySelector<HTMLElement>('.device-artwork');
  const nextArtKey = artworkKeyFor(snap);
  if (existingArt && existingArt.dataset.artworkKey !== nextArtKey) {
    existingArt.replaceWith(createPluginArtwork(snap));
  }

  const sc = card.querySelector('.device-status');
  if (sc) {
    updateShortcut(sc, pluginShortcutState(snap, () => card));
  }

  const largePres = size === 'large' ? pluginLargeCardPresentation(snap, value => {
    const raw = cardSnapshotStore.get(card);
    if (raw) updateDeviceCaption(card, controls.display(raw, value).subtitle);
  }) : undefined;
  updateCardControls(
    card,
    largePres,
    (id, value) => {
      const latest = cardSnapshotStore.get(card) ?? snap;
      if (latest.connection !== 'connected') return;
      if (typeof value === 'number') void controls.write('value', value, v => pluginV3.cardAction(latest.cardId, id, v));
    },
    online
  );
}

export function renderPluginV3Card(
  snap: PluginCardSnapshot,
  open: (snap: PluginCardSnapshot) => void,
  size: CardSize = 'medium',
  controls?: PluginCardOperations
): HTMLElement {
  let card!: HTMLElement;
  card = deviceCardFrame({
    id: snap.cardId,
    name: snap.name,
    caption: snap.subtitle,
    artwork: createPluginArtwork(snap),
    entranceLabel: `${snap.name}，查看设备`,
    entranceFocusKey: `plugin-v3-card-${snap.cardId}`,
    open: () => open(cardSnapshotStore.get(card) ?? snap),
    size,
    shortcut: createShortcut(pluginShortcutState(snap, () => card)),
  });
  card.classList.add('peripheral-card');
  card.dataset.pluginV3Card = 'true';
  card.dataset.layoutId = snap.cardId;
  updatePluginV3Card(card, snap, size, controls);
  return card;
}

export interface PluginV3DetailStageHandle {
  stage: HTMLElement;
  refresh: () => void;
  dispose: () => void;
}

function detailShell(cardId: string, initialSnap: PluginCardSnapshot | undefined, close: () => void) {
  const header = deviceDetailHeader(
    initialSnap?.name ?? '插件设备',
    close,
    '返回设备',
    'plugin-v3-back'
  );
  header.classList.add('peripheral-detail-header');
  const hero = element('div', 'peripheral-product-hero');
  hero.hidden = true;

  const statusHint = element('p', 'settings-error');
  statusHint.hidden = true;
  const loadingIndicator = deviceLoading(initialSnap?.name ?? '插件设备');

  const controls = controlRegion(statusHint, loadingIndicator);
  const page = detailPage(
    'peripheral-page declared-peripheral-detail-layout declared-peripheral-detail plugin-v3-detail-page',
    header,
    hero,
    controls
  );
  page.setAttribute('aria-label', initialSnap?.name ?? '插件设备');
  deviceSurfaces(page);

  const stage = element('div', 'device-stage', page);
  stage.dataset.pluginV3Detail = cardId;

  return { stage, header, hero, page, controls, statusHint, loadingIndicator };
}

export type PluginDetailShell = ReturnType<typeof detailShell>;
let detailRenderer: typeof import('./plugin-v3-detail') | undefined;

// Keep the return button and loading surface synchronous. Only an open drawer
// may subscribe to the store or request a block tree after the first import.
export function createPluginV3DetailStage(
  cardId: string,
  cardsStore: PluginV3CardsStore,
  close: () => void
): PluginV3DetailStageHandle {
  const shell = detailShell(cardId, cardsStore.get(cardId), close);
  let disposed = false;
  let binding: Omit<PluginV3DetailStageHandle, 'stage'> | undefined;
  const mount = (renderer: typeof import('./plugin-v3-detail')) => {
    detailRenderer = renderer;
    if (disposed) return;
    if (!cardsStore.get(cardId)) return close();
    binding = renderer.bindPluginDetail(shell, cardId, cardsStore, close, hostOsName());
  };
  // A panel may be dismissed in the same turn even when the module is already cached.
  const renderer = detailRenderer ? Promise.resolve(detailRenderer) : import('./plugin-v3-detail');
  void renderer.then(mount).catch(() => {
    if (disposed) return;
    shell.loadingIndicator.hidden = true;
    shell.statusHint.textContent = '无法读取插件详情';
    shell.statusHint.hidden = false;
  });
  return {
    stage: shell.stage,
    refresh: () => binding?.refresh(),
    dispose: () => {
      disposed = true;
      binding?.dispose();
    },
  };
}

export function formatStatusLabel(status: PluginV3Summary['status']): { text: string; active: boolean; detail?: string } {
  switch (status.state) {
    case 'running':
      return { text: '运行中', active: true };
    case 'stopped':
      return { text: '已停用', active: false };
    case 'faulted':
      if (status.code === 'sidecarBlockedBySecuritySoftware') {
        return { text: '安全软件已拦截', active: false, detail: status.reason };
      }
      return { text: '已熔断', active: false, detail: `${status.code}: ${status.reason}` };
    case 'incompatiblePlatform':
      return { text: '平台不兼容', active: false, detail: status.reason };
  }
}

export function openPluginLogsModal(
  pluginId: string,
  name: string,
  host: HTMLElement = document.body
): void {
  const pre = element('div', 'plugin-logs-list');
  const load = () => {
    pre.replaceChildren(element('p', 'plugin-dialog-secondary', '正在读取插件日志…'));
    void pluginV3
      .logs(pluginId)
      .then((entries: PluginV3LogEntry[]) => {
        if (!entries.length) {
          pre.replaceChildren(element('p', 'plugin-dialog-secondary', '暂无运行日志'));
          return;
        }
        pre.replaceChildren(
          ...entries.slice(-80).reverse().map((e) => {
            const time = new Date(e.timestampMs).toLocaleTimeString('zh-CN', { hour12: false });
            return element(
              'div',
              'plugin-log-entry',
              element('span', 'plugin-dialog-secondary', `${time} [${e.level}] `),
              element('span', '', e.message)
            );
          })
        );
      })
      .catch((err) => {
        pre.replaceChildren(
          element('p', 'settings-error', (err as { message?: string })?.message ?? '无法读取日志')
        );
      });
  };

  let close = () => {};
  const dismissBtn = button('', 'settings-action plugin-icon-action', () => close());
  dismissBtn.setAttribute('aria-label', '关闭');
  dismissBtn.dataset.focusKey = 'plugin-logs-close';
  dismissBtn.append(icon('close'));

  const refreshBtn = button('刷新', 'settings-action', load);
  refreshBtn.dataset.focusKey = 'plugin-logs-refresh';
  const doneBtn = button('关闭', 'settings-action settings-update-primary ui-panel-primary', () => close());
  doneBtn.dataset.focusKey = 'plugin-logs-done';
  const title = element('h2', 'plugin-dialog-title', `${name} · 插件日志`);
  title.id = `plugin-v3-logs-${pluginId}`;

  const dialog = element(
    'dialog',
    'plugin-dialog plugin-logs-dialog',
    element('header', 'plugin-dialog-header', title, dismissBtn),
    element('div', 'plugin-dialog-body', pre),
    element('footer', 'plugin-dialog-footer', refreshBtn, doneBtn)
  );
  dialog.setAttribute('aria-labelledby', title.id);
  host.append(dialog);
  close = () => {
    dialog.remove();
  };
  mountModal({ dialog, close, dismissible: () => true, initial: () => doneBtn });
  load();
}

export function pluginHostOsName(): 'windows' | 'macos' | 'linux' {
  return hostOsName();
}

export interface PluginV3NotifyPayload {
  pluginId?: string;
  title?: string;
  body?: string;
}

/** Formats a bounded, non-intrusive toast line for `plugin-v3-notify` events. */
export function formatPluginNotifyToast(payload: PluginV3NotifyPayload | null | undefined): string | null {
  if (!payload || typeof payload !== 'object') return null;
  const title = typeof payload.title === 'string' ? payload.title.trim() : '';
  const body = typeof payload.body === 'string' ? payload.body.trim() : '';
  if (!title && !body) return null;
  const joined = title && body ? `${title}：${body}` : title || body;
  return joined.length > 220 ? `${joined.slice(0, 219)}…` : joined;
}
