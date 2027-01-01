import type { BlockNode } from '../../packages/plugin-sdk/index.d.ts';
import { icon } from '../icons';
import { pluginAssetUrl, type PluginCardSnapshot } from '../plugin-card-snapshot';
import { pluginV3, type PluginV3CardsStore } from '../plugin-v3';
import { groupedHeaderMetric } from '../ui-kit/layout/detail';
import { element } from './dom';
import { PluginBlockTreeController, resolvePluginIcon } from './plugin-blocks';
import type { PluginDetailShell, PluginV3DetailStageHandle } from './plugin-v3-host';

// The controller is retired on account changes and removal. A reopened drawer
// can reuse blocks only for the exact snapshot that produced them.
const detailTreeCache = new WeakMap<
  ReturnType<PluginV3CardsStore['controls']>,
  { snapshot: PluginCardSnapshot; nodes: BlockNode[] }
>();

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

export function bindPluginDetail(
  shell: PluginDetailShell,
  cardId: string,
  cardsStore: PluginV3CardsStore,
  close: () => void,
  hostOs: 'windows' | 'macos' | 'linux'
): Omit<PluginV3DetailStageHandle, 'stage'> {
  const { header, hero, page, controls, statusHint, loadingIndicator } = shell;
  const initialSnap = cardsStore.get(cardId);
  const pluginId = initialSnap?.pluginId ?? cardId.slice('@plugin:'.length).split(':')[0] ?? '';
  let disposed = false;
  let lastRevision = -1;
  let pendingFetch = false;
  let fetchAgain = false;
  let currentReloadEpoch = initialSnap?.reloadEpoch ?? 0;
  let lastHeroNode: HeaderBlockNode | null = null;
  let lastHeroArtKey = '';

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
  hero.append(heroArtwork, heroMetrics, heroStatusBar, heroSummary);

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
        if (disposed || !raw || (raw.reloadEpoch ?? 0) !== currentReloadEpoch) return;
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

  controls.append(tree.root);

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

  const cached = initialSnap && detailTreeCache.get(cardsStore.controls(initialSnap));
  if (cached && cached.snapshot === initialSnap && cached.nodes.length > 0) {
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
          detailTreeCache.set(cardsStore.controls(latest), { snapshot: latest, nodes: allNodes });
          applyBlockNodes(allNodes);
        } else {
          loadingIndicator.hidden = true;
        }
      })
      .catch((err) => {
        if (disposed || cardsStore.get(cardId) !== snap) return;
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
    if (epochChanged) {
      // Never leave a previous plugin generation's actionable controls mounted.
      applyBlockNodes([]);
      statusHint.hidden = true;
      loadingIndicator.hidden = false;
      if (headerTitle) headerTitle.textContent = latest.name;
      page.setAttribute('aria-label', latest.name);
    } else if (sourceNodes.length) applyBlockNodes(sourceNodes);
    scheduleFetch(epochChanged);
  });

  scheduleFetch(true);

  return {
    refresh: () => scheduleFetch(true),
    dispose: () => {
      if (disposed) return;
      disposed = true;
      unsubscribe();
      tree.destroy();
    },
  };
}
