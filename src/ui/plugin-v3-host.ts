/**
 * Main-window Plugin API v3 UI host integration:
 * - Home grid card rendering & in-place updates (shared native shortcut & geometry with desktop widgets)
 * - Detail drawer powered by `src/ui/plugin-blocks.ts` inside the native `detailPage` / `product-panel` / `deviceSurfaces` shell
 * - Settings panel section for 「加载本地插件目录 / 热重载 / 插件日志」 (production-boundary safe copy)
 */
import './peripheral-card.css';
import './peripheral-room.css';
import './plugin-controls.css';
import type { BlockNode } from '../../packages/plugin-sdk/index.d.ts';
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
import { controlRegion, detailPage, groupedHeaderMetric } from '../ui-kit/layout/detail';
import { mountModal } from '../ui-kit/overlays/modal';
import type { CardSize } from '../card-size';
import { pluginLargeCardPresentation, updateCardControls } from './card-controls';
import { deviceCardFrame, updateDeviceCaption } from './device-card-view';
import { deviceDetailHeader, deviceLoading } from './device-loading';
import { deviceSurfaces } from './device-surfaces';
import { button, element } from './dom';
import { PluginBlockTreeController, resolvePluginIcon } from './plugin-blocks';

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
const detailTreeCache = new WeakMap<
  PluginV3CardsStore,
  Map<string, { reloadEpoch: number; nodes: BlockNode[] }>
>();

function getDetailCache(store: PluginV3CardsStore): Map<string, { reloadEpoch: number; nodes: BlockNode[] }> {
  let map = detailTreeCache.get(store);
  if (!map) {
    map = new Map();
    detailTreeCache.set(store, map);
  }
  return map;
}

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

type HeaderBlockNode = Extract<BlockNode, { type: 'header' }>;

function isHeroHeaderBlock(node: BlockNode | undefined): node is HeaderBlockNode {
  if (!node || node.type !== 'header') return false;
  return Boolean(
    node.artwork ||
      node.connection ||
      (node.metrics && node.metrics.length > 0) ||
      (node.status && node.status.length > 0)
  );
}

function isProductPanelHeader(node: HeaderBlockNode): boolean {
  return Boolean(
    (node.metrics && node.metrics.length > 0) ||
      node.connection?.transport ||
      (node.status && node.status.some((s) => s.icon !== 'battery'))
  );
}

function peripheralBatteryBadge(value: string): HTMLElement {
  const pctMatch = /^\s*(\d+(?:\.\d+)?)\s*%/.exec(value);
  const pct = pctMatch ? `${Math.max(0, Math.min(100, Number(pctMatch[1])))}%` : undefined;
  const glyph = element('i', 'peripheral-battery-icon');
  glyph.setAttribute('aria-hidden', 'true');
  if (pct !== undefined) glyph.style.setProperty('--battery-fill', pct);
  const label = value || '—';
  const battery = element('span', 'peripheral-battery', glyph, element('span', '', label));
  battery.setAttribute('role', 'img');
  battery.setAttribute('aria-label', `电量 ${label}`);
  return battery;
}

/**
 * Mounts a full Plugin API v3 detail drawer inside the native `detailPage` +
 * `product-panel` + `deviceSurfaces` visual shell, driven by `PluginBlockTreeController`.
 */
export function createPluginV3DetailStage(
  cardId: string,
  cardsStore: PluginV3CardsStore,
  close: () => void
): PluginV3DetailStageHandle {
  const initialSnap = cardsStore.get(cardId);
  const pluginId = initialSnap?.pluginId ?? cardId.slice('@plugin:'.length).split(':')[0] ?? '';
  const hostOs = hostOsName();
  let disposed = false;
  let lastRevision = -1;
  let pendingFetch = false;
  let fetchAgain = false;
  let currentReloadEpoch = initialSnap?.reloadEpoch ?? 0;
  let lastHeroNode: HeaderBlockNode | null = null;
  let lastHeroArtKey = '';

  const header = deviceDetailHeader(
    initialSnap?.name ?? '插件设备',
    close,
    '返回设备',
    'plugin-v3-back'
  );
  header.classList.add('peripheral-detail-header');
  const headerTitle = header.querySelector('h2');

  const heroArtwork = element('span', 'device-artwork peripheral-artwork');
  heroArtwork.setAttribute('aria-hidden', 'true');
  heroArtwork.append(icon('device'));
  const heroMetrics = element('div', 'product-temperatures');
  const heroLeftStats = element('div', 'product-stats');
  const heroRightStats = element('div', 'product-stats');
  const heroStatusBar = element('div', 'product-status-bar', heroLeftStats, heroRightStats);
  const heroSummary = element('div', 'peripheral-summary');
  heroSummary.hidden = true;
  const hero = element(
    'div',
    'peripheral-product-hero',
    heroArtwork,
    heroMetrics,
    heroStatusBar,
    heroSummary
  );
  hero.hidden = true;

  const statusHint = element('p', 'settings-error');
  statusHint.hidden = true;
  const loadingIndicator = deviceLoading(initialSnap?.name ?? '插件设备');

  let sourceNodes: BlockNode[] = [];
  const binding = (node: BlockNode, snap: PluginCardSnapshot) => {
    if (node.type === 'power-card' && node.prop && node.prop === snap.shortcut?.prop &&
        snap.shortcut.kind === 'power' && (node.action ?? node.prop) === (snap.shortcut.action ?? snap.shortcut.prop)) return 'power';
    if ((node.type === 'brightness' || node.type === 'slider' || node.type === 'curtain' || node.type === 'stepper') &&
        node.prop && node.prop === snap.largePresentation?.prop &&
        (node.action ?? node.prop) === (snap.largePresentation.action ?? snap.largePresentation.prop)) return 'value';
  };

  const tree = new PluginBlockTreeController({
    pluginId,
    reloadEpoch: currentReloadEpoch,
    hostOs,
    onPickFile: (accept, maxBytes) => pluginV3.pickFile(cardId, accept, maxBytes),
    onAction: async (blockId, action, value, fileHandle) => {
      try {
        const raw = cardsStore.get(cardId);
        const node = sourceNodes.find(n => n.blockId === blockId);
        const field = raw && node && binding(node, raw);
        if (raw && node && field && !fileHandle && 'prop' in node &&
            action === (('action' in node ? node.action : undefined) ?? node.prop) &&
            (field === 'power' && typeof value === 'boolean' || field === 'value' && typeof value === 'number')) {
          await cardsStore.controls(raw).write(field, value, v => pluginV3.blockAction(cardId, blockId, action, v));
        } else {
          await pluginV3.blockAction(cardId, blockId, action, value, fileHandle);
        }
      } catch {
        // Per AGENTS.md: device control failures roll back silently to confirmed state.
      } finally {
        scheduleFetch(true);
      }
    },
  });

  const controls = controlRegion(statusHint, loadingIndicator, tree.root);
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

  const syncHeroArtwork = (artwork?: string) => {
    const nextKey = artwork ? `${pluginId}:${artwork}:${currentReloadEpoch}` : '';
    if (nextKey === lastHeroArtKey) return;
    lastHeroArtKey = nextKey;
    heroArtwork.classList.remove('has-product');
    heroArtwork.replaceChildren(icon('device'));
    if (!artwork) return;
    const img = element('img', 'device-product-image peripheral-product-image');
    img.alt = '';
    img.decoding = 'async';
    img.addEventListener(
      'error',
      () => {
        heroArtwork.classList.remove('has-product');
        heroArtwork.replaceChildren(icon('device'));
      },
      { once: true }
    );
    try {
      img.src = pluginAssetUrl(pluginId, artwork, currentReloadEpoch, hostOs);
      heroArtwork.classList.add('has-product');
      heroArtwork.replaceChildren(img);
    } catch {
      // Keep default device icon fallback.
    }
  };

  const applyHeroHeader = (heroNode: HeaderBlockNode | null) => {
    lastHeroNode = heroNode;
    const active = heroNode !== null;
    const productPanel = active && isProductPanelHeader(heroNode);
    page.classList.toggle('product-panel', productPanel);
    tree.setProductPanel(productPanel);
    hero.hidden = !active;

    if (!active) {
      delete page.dataset.peripheralType;
      if (header.parentElement !== page) {
        page.prepend(header);
      }
      return;
    }

    if (headerTitle && headerTitle.textContent !== heroNode.title) {
      headerTitle.textContent = heroNode.title;
    }
    page.setAttribute('aria-label', heroNode.title);
    if (heroNode.badge === '键盘') {
      page.dataset.peripheralType = 'keyboard';
    } else {
      delete page.dataset.peripheralType;
    }

    syncHeroArtwork(heroNode.artwork);

    if (!productPanel) {
      // Standard declared-peripheral-detail hero: header above hero, centered artwork + `.peripheral-summary` bar.
      if (header.parentElement !== page) {
        page.prepend(header);
      }
      heroMetrics.hidden = true;
      heroMetrics.replaceChildren();
      heroStatusBar.hidden = true;
      heroLeftStats.replaceChildren();
      heroRightStats.replaceChildren();

      const summaryNodes: HTMLElement[] = [];
      if (heroNode.connection) {
        const link = element('span', 'peripheral-link-status', heroNode.connection.label);
        link.dataset.online = String(heroNode.connection.online);
        summaryNodes.push(link);
      }
      const batteryItem = heroNode.status?.find((s) => s.icon === 'battery');
      if (batteryItem) {
        summaryNodes.push(peripheralBatteryBadge(batteryItem.value));
      }
      heroSummary.replaceChildren(...summaryNodes);
      heroSummary.hidden = summaryNodes.length === 0;
      return;
    }

    // Product-panel hero (e.g. Flydigi BS2 Pro): header inside hero + metrics + status bar.
    heroSummary.hidden = true;
    heroSummary.replaceChildren();
    if (header.parentElement !== hero) {
      hero.prepend(header);
    }

    if (heroNode.metrics && heroNode.metrics.length > 0) {
      heroMetrics.hidden = false;
      heroMetrics.replaceChildren(
        ...heroNode.metrics.map((m) => groupedHeaderMetric(m.label, m.value, m.label))
      );
    } else {
      heroMetrics.hidden = true;
      heroMetrics.replaceChildren();
    }

    const leftNodes: HTMLElement[] = [];
    if (heroNode.connection) {
      const link = element('span', 'peripheral-link-status', heroNode.connection.label);
      link.dataset.online = String(heroNode.connection.online);
      leftNodes.push(link);
      if (heroNode.connection.online && heroNode.connection.transport) {
        leftNodes.push(element('span', 'product-stat', heroNode.connection.transport));
      }
    } else if (heroNode.badge || heroNode.subtitle) {
      if (heroNode.badge) {
        const badge = element('span', 'peripheral-link-status', heroNode.badge);
        badge.dataset.online = String(cardsStore.get(cardId)?.connection === 'connected');
        leftNodes.push(badge);
      }
      if (heroNode.subtitle) {
        leftNodes.push(element('span', 'product-stat', heroNode.subtitle));
      }
    }
    heroLeftStats.replaceChildren(...leftNodes);

    const rightNodes: HTMLElement[] = (heroNode.status ?? []).map((item) => {
      const glyph = resolvePluginIcon(item.icon, true);
      return groupedHeaderMetric(item.label, item.value, glyph ?? item.label);
    });
    heroRightStats.replaceChildren(...rightNodes);
    heroStatusBar.hidden = leftNodes.length === 0 && rightNodes.length === 0;
  };

  const applyBlockNodes = (nodes: BlockNode[]) => {
    sourceNodes = nodes;
    const raw = cardsStore.get(cardId);
    const controls = raw && cardsStore.controls(raw);
    const display = raw && controls?.display(raw);
    const allNodes = raw && controls && display && display !== raw ? nodes.map((node): BlockNode => {
      const field = binding(node, raw);
      if (!field || !controls.pending(field)) return node;
      if (field === 'power' && node.type === 'power-card') return { ...node, on: display.active };
      if (field === 'value' && (node.type === 'brightness' || node.type === 'slider' ||
          node.type === 'curtain' || node.type === 'stepper')) {
        const target = display.largeState?.value;
        if (typeof target === 'number') return { ...node, value: target };
      }
      return node;
    }) : nodes;
    loadingIndicator.hidden = true;
    if (isHeroHeaderBlock(allNodes[0])) {
      applyHeroHeader(allNodes[0]);
      tree.update(allNodes.slice(1));
    } else {
      applyHeroHeader(null);
      tree.update(allNodes);
    }
  };

  const storeCache = getDetailCache(cardsStore);
  const cached = storeCache.get(cardId);
  if (cached && cached.reloadEpoch === currentReloadEpoch && cached.nodes.length > 0) {
    applyBlockNodes(cached.nodes);
  }

  const scheduleFetch = (force = false) => {
    if (disposed) return;
    const snap = cardsStore.get(cardId);
    if (snap) {
      currentReloadEpoch = snap.reloadEpoch ?? 0;
      if (tree.setReloadEpoch(currentReloadEpoch) && lastHeroNode) {
        syncHeroArtwork(lastHeroNode.artwork);
      }
    }
    if (!force && snap && snap.revision === lastRevision) return;
    if (pendingFetch) {
      fetchAgain = true;
      return;
    }
    pendingFetch = true;
    void pluginV3
      .renderDetail(cardId)
      .then((raw) => {
        if (disposed) return;
        statusHint.hidden = true;
        const latest = cardsStore.get(cardId);
        if (!latest || snap?.reloadEpoch !== latest.reloadEpoch || snap?.revision !== latest.revision) {
          fetchAgain = !!latest;
          return;
        }
        if (latest) {
          lastRevision = latest.revision;
          currentReloadEpoch = latest.reloadEpoch ?? 0;
          tree.setReloadEpoch(currentReloadEpoch);
        }
        if (Array.isArray(raw)) {
          const allNodes = raw as BlockNode[];
          storeCache.set(cardId, { reloadEpoch: currentReloadEpoch, nodes: allNodes });
          applyBlockNodes(allNodes);
        } else {
          loadingIndicator.hidden = true;
        }
      })
      .catch((err) => {
        if (disposed) return;
        loadingIndicator.hidden = true;
        const record = err as { kind?: string; code?: string; message?: string } | null;
        const code = record?.kind ?? record?.code ?? '';
        const message = record?.message ?? '无法读取插件详情';
        if (code === 'sidecarBlockedBySecuritySoftware' || message.includes('sidecarBlockedBySecuritySoftware')) {
          statusHint.hidden = true;
          tree.update([
            {
              type: 'banner',
              blockId: 'sidecar-blocked-banner',
              tone: 'error',
              title: '安全软件已拦截 L3 原生插件',
              message,
            },
          ]);
        } else {
          statusHint.textContent = message;
          statusHint.hidden = false;
        }
      })
      .finally(() => {
        pendingFetch = false;
        if (fetchAgain && !disposed) {
          fetchAgain = false;
          scheduleFetch(true);
        }
      });
  };

  const unsubscribe = cardsStore.subscribe(() => {
    const latest = cardsStore.get(cardId);
    if (!latest) {
      close();
      return;
    }
    currentReloadEpoch = latest.reloadEpoch ?? 0;
    const epochChanged = tree.setReloadEpoch(currentReloadEpoch);
    if (epochChanged && lastHeroNode) {
      syncHeroArtwork(lastHeroNode.artwork);
    }
    if (epochChanged) sourceNodes = [];
    else if (sourceNodes.length) applyBlockNodes(sourceNodes);
    scheduleFetch(epochChanged);
  });

  scheduleFetch(true);

  return {
    stage,
    refresh: () => scheduleFetch(true),
    dispose: () => {
      if (disposed) return;
      disposed = true;
      unsubscribe();
      tree.destroy();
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
