/**
 * Main-window Plugin API v3 UI host integration:
 * - Home grid card rendering & in-place updates (shared geometry with desktop widgets)
 * - Detail drawer powered by `src/ui/plugin-blocks.ts` (in-place `blockId` diff + interaction lock)
 * - Settings panel section for 「加载本地插件目录 / 热重载 / 插件日志」 (production-boundary safe copy)
 */
import type { BlockNode } from '../../packages/plugin-sdk/index.d.ts';
import { icon } from '../icons';
import { pluginAssetUrl, type PluginCardSnapshot } from '../plugin-card-snapshot';
import {
  pluginV3,
  type PluginV3CardsStore,
  type PluginV3LogEntry,
  type PluginV3Summary,
} from '../plugin-v3';
import { statusBadge } from '../ui-kit/controls/form';
import { mountModal } from '../ui-kit/overlays/modal';
import type { CardSize } from '../card-size';
import { pluginLargeCardPresentation, updateCardControls } from './card-controls';
import { deviceCardFrame, updateDeviceCaption } from './device-card-view';
import { deviceDetailHeader } from './device-loading';
import { button, element } from './dom';
import { PluginBlockTreeController } from './plugin-blocks';
import { settingsCopy, settingsGroup, settingsSwitch } from './settings-content';
import { showToast } from './toast';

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

const cardSnapshotStore = new WeakMap<HTMLElement, PluginCardSnapshot>();

function rollbackPluginV3Card(card: HTMLElement): void {
  const latest = cardSnapshotStore.get(card);
  if (!latest || !card.isConnected) return;
  const size = (card.dataset.cardSize as CardSize | undefined) ?? 'medium';
  updatePluginV3Card(card, latest, size);
}

export function updatePluginV3Card(
  card: HTMLElement,
  snap: PluginCardSnapshot,
  size: CardSize = 'medium'
): void {
  cardSnapshotStore.set(card, snap);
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

  const sc = card.querySelector<HTMLButtonElement>('.device-shortcut');
  if (sc) {
    sc.disabled = !online;
    sc.classList.toggle('active', snap.active && online);
  }

  const largePres = size === 'large' ? pluginLargeCardPresentation(snap) : undefined;
  updateCardControls(
    card,
    largePres,
    (id, value) => {
      const latest = cardSnapshotStore.get(card) ?? snap;
      if (latest.connection !== 'connected') return;
      // Per AGENTS.md: device control failures roll back silently to confirmed state.
      void pluginV3.cardAction(latest.cardId, id, value).catch(() => rollbackPluginV3Card(card));
    },
    online
  );
}

export function renderPluginV3Card(
  snap: PluginCardSnapshot,
  open: (snap: PluginCardSnapshot) => void,
  size: CardSize = 'medium'
): HTMLElement {
  const online = snap.connection === 'connected';
  const makeShortcut = () => {
    if (!snap.shortcut?.action && !snap.shortcut?.prop) {
      const empty = element('span', 'device-status no-shortcut');
      empty.setAttribute('aria-hidden', 'true');
      return empty;
    }
    const action = snap.shortcut.action ?? snap.shortcut.prop!;
    const btn = button(
      '',
      snap.active && online ? 'device-shortcut active' : 'device-shortcut',
      () => {
        const latest = cardSnapshotStore.get(card) ?? snap;
        if (latest.connection !== 'connected') return;
        // Per AGENTS.md: device control failures roll back silently to confirmed state.
        void pluginV3.cardAction(latest.cardId, action).catch(() => rollbackPluginV3Card(card));
      }
    );
    btn.disabled = !online;
    btn.setAttribute('aria-label', snap.name);
    btn.append(icon('power'));
    return element('span', 'device-status', btn);
  };

  const card = deviceCardFrame({
    id: snap.cardId,
    name: snap.name,
    caption: snap.subtitle,
    artwork: createPluginArtwork(snap),
    entranceLabel: `${snap.name}，查看设备`,
    entranceFocusKey: `plugin-v3-card-${snap.cardId}`,
    open: () => open(cardSnapshotStore.get(card) ?? snap),
    size,
    shortcut: makeShortcut(),
  });
  card.classList.add('peripheral-card');
  card.dataset.pluginV3Card = 'true';
  card.dataset.layoutId = snap.cardId;
  card.dataset.cardSize = size;
  card.classList.toggle('is-active', snap.active && online);
  card.classList.toggle('offline', snap.connection === 'disconnected');
  cardSnapshotStore.set(card, snap);

  const largePres = size === 'large' ? pluginLargeCardPresentation(snap) : undefined;
  updateCardControls(
    card,
    largePres,
    (id, value) => {
      const latest = cardSnapshotStore.get(card) ?? snap;
      if (latest.connection !== 'connected') return;
      void pluginV3.cardAction(latest.cardId, id, value).catch(() => rollbackPluginV3Card(card));
    },
    online
  );
  return card;
}

export interface PluginV3DetailStageHandle {
  stage: HTMLElement;
  refresh: () => void;
  dispose: () => void;
}

/**
 * Mounts a full Plugin API v3 detail drawer driven by `PluginBlockTreeController`.
 * Refreshes blocks in-place whenever `cardsStore` receives a new revision for `cardId`.
 */
export function createPluginV3DetailStage(
  cardId: string,
  cardsStore: PluginV3CardsStore,
  close: () => void
): PluginV3DetailStageHandle {
  const initialSnap = cardsStore.get(cardId);
  const pluginId = initialSnap?.pluginId ?? cardId.slice('@plugin:'.length).split(':')[0] ?? '';
  let disposed = false;
  let lastRevision = -1;
  let pendingFetch = false;
  let fetchAgain = false;

  const header = deviceDetailHeader(initialSnap?.name ?? '插件设备', close, '返回首页');
  const statusHint = element('p', 'settings-error');
  statusHint.hidden = true;

  const tree = new PluginBlockTreeController({
    pluginId,
    reloadEpoch: initialSnap?.reloadEpoch ?? 0,
    hostOs: hostOsName(),
    onPickFile: (accept, maxBytes) => pluginV3.pickFile(cardId, accept, maxBytes),
    onAction: async (blockId, action, value) => {
      try {
        await pluginV3.blockAction(cardId, blockId, action, value);
      } catch {
        // Per AGENTS.md: device control failures roll back silently to confirmed state.
      } finally {
        scheduleFetch(true);
      }
    },
  });

  const scroll = element('div', 'device-page-scroll', statusHint, tree.root);
  const page = element('section', 'device-page plugin-v3-detail-page', header, scroll);
  page.setAttribute('role', 'dialog');
  page.setAttribute('aria-modal', 'true');
  page.setAttribute('aria-label', initialSnap?.name ?? '插件设备');

  const stage = element('div', 'device-stage', page);
  stage.dataset.pluginV3Detail = cardId;

  const scheduleFetch = (force = false) => {
    if (disposed) return;
    const snap = cardsStore.get(cardId);
    if (snap) {
      tree.setReloadEpoch(snap.reloadEpoch ?? 0);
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
        if (latest) {
          lastRevision = latest.revision;
          tree.setReloadEpoch(latest.reloadEpoch ?? 0);
        }
        if (Array.isArray(raw)) {
          tree.update(raw as BlockNode[]);
        }
      })
      .catch((err) => {
        if (disposed) return;
        const message = (err as { message?: string })?.message ?? '无法读取插件详情';
        statusHint.textContent = message;
        statusHint.hidden = false;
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
    const epochChanged = tree.setReloadEpoch(latest.reloadEpoch ?? 0);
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

function formatStatusLabel(status: PluginV3Summary['status']): { text: string; active: boolean; detail?: string } {
  switch (status.state) {
    case 'running':
      return { text: '运行中', active: true };
    case 'stopped':
      return { text: '已停用', active: false };
    case 'faulted':
      return { text: '已熔断', active: false, detail: `${status.code}: ${status.reason}` };
    case 'incompatiblePlatform':
      return { text: '平台不兼容', active: false, detail: status.reason };
  }
}

function openPluginLogsModal(pluginId: string, name: string): void {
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
  dismissBtn.append(icon('close'));

  const refreshBtn = button('刷新', 'settings-action', load);
  const doneBtn = button('关闭', 'settings-action settings-update-primary ui-panel-primary', () => close());
  const title = element('h2', 'plugin-dialog-title', `${name} · 插件日志`);
  title.id = `plugin-v3-logs-${pluginId}`;

  const dialog = element(
    'dialog',
    'plugin-dialog',
    element('header', 'plugin-dialog-header', title, dismissBtn),
    element('div', 'plugin-dialog-body', pre),
    element('footer', 'plugin-dialog-footer', refreshBtn, doneBtn)
  );
  dialog.setAttribute('aria-labelledby', title.id);
  document.body.append(dialog);
  close = () => {
    dialog.remove();
  };
  mountModal({ dialog, close, dismissible: () => true, initial: () => doneBtn });
  load();
}

/**
 * Neutral settings section for Plugin API v3 management:
 * 「加载本地插件目录」「热重载」「插件日志」 + 启停 / 卸载（严格合规生产边界）。
 */
export function pluginV3SettingsSection(onChanged?: () => void): HTMLElement {
  const listHost = element('div', 'settings-card plugin-list');
  const errorBox = element('p', 'settings-error');
  errorBox.hidden = true;

  let busy = false;
  const setError = (msg?: string) => {
    errorBox.textContent = msg ?? '';
    errorBox.hidden = !msg;
  };

  const linkBtn = button('加载本地插件目录', 'settings-action settings-update-primary ui-panel-primary', () => {
    if (busy) return;
    busy = true;
    linkBtn.disabled = true;
    setError();
    void pluginV3
      .pickDir()
      .then(async (picked) => {
        if (!picked) return;
        await pluginV3.linkDir(picked);
        showToast(document.body, '已加载本地插件目录', true);
        onChanged?.();
        await refresh();
      })
      .catch((err) => {
        const msg = (err as { message?: string })?.message ?? '加载本地插件目录失败';
        setError(msg);
        showToast(document.body, msg, false);
      })
      .finally(() => {
        busy = false;
        linkBtn.disabled = false;
      });
  });

  const refresh = async () => {
    try {
      const items = await pluginV3.list();
      if (!items.length) {
        listHost.replaceChildren(
          element(
            'div',
            'settings-row plugin-row',
            settingsCopy('暂无已加载的本地或扩展插件'),
            element('div', 'plugin-actions', linkBtn)
          )
        );
        return;
      }

      const rows = items.map((item) => {
        const manifestName =
          (item.manifest && typeof item.manifest.name === 'string' ? item.manifest.name : null) ??
          item.id;
        const manifestVersion =
          item.manifest && typeof item.manifest.version === 'string' ? item.manifest.version : '';
        const st = formatStatusLabel(item.status);
        const sourceText = item.source.kind === 'linked' ? '本地目录' : '已安装';
        const metaParts = [sourceText];
        if (st.detail) metaParts.push(st.detail);

        const reloadBtn = button('热重载', 'settings-action', () => {
          void pluginV3
            .reload(item.id)
            .then(() => {
              showToast(document.body, `${manifestName} 已热重载`, true);
              onChanged?.();
              return refresh();
            })
            .catch((err) => {
              const msg = (err as { message?: string })?.message ?? '热重载失败';
              setError(msg);
              showToast(document.body, msg, false);
            });
        });
        const logsBtn = button('插件日志', 'settings-action', () => {
          openPluginLogsModal(item.id, manifestName);
        });
        const removeBtn = button('', 'settings-action plugin-icon-action', () => {
          void pluginV3
            .uninstall(item.id)
            .then(() => {
              onChanged?.();
              return refresh();
            })
            .catch((err) => {
              setError((err as { message?: string })?.message ?? '卸载失败');
            });
        });
        removeBtn.setAttribute('aria-label', `卸载 ${manifestName}`);
        removeBtn.append(icon('trash'));

        const toggle = settingsSwitch(`启用 ${manifestName}`, item.enabled, (next) => {
          void pluginV3
            .setEnabled(item.id, next)
            .then(() => {
              onChanged?.();
              return refresh();
            })
            .catch((err) => {
              const msg = (err as { message?: string })?.message ?? '状态切换失败';
              setError(msg);
              showToast(document.body, msg, false);
              return refresh();
            });
        });

        return element(
          'div',
          'settings-row plugin-list-row plugin-installed-row',
          element(
            'div',
            'plugin-row-copy',
            element(
              'div',
              'plugin-title',
              element('strong', 'plugin-name', manifestName),
              manifestVersion ? element('span', 'plugin-version', `v${manifestVersion}`) : null
            ),
            element(
              'div',
              'plugin-installed-meta',
              statusBadge(st.text, `plugin-status${st.active ? ' is-enabled' : ''}`),
              element('span', 'plugin-meta-separator', '·'),
              element('span', 'plugin-summary', metaParts.join(' · '))
            )
          ),
          element('div', 'plugin-row-actions', reloadBtn, logsBtn, removeBtn, toggle)
        );
      });

      listHost.replaceChildren(
        element(
          'div',
          'settings-row plugin-row',
          settingsCopy('本地插件目录与热重载'),
          element('div', 'plugin-actions', linkBtn)
        ),
        ...rows
      );
    } catch {
      listHost.replaceChildren(
        element(
          'div',
          'settings-row plugin-row',
          settingsCopy('加载本地插件目录'),
          element('div', 'plugin-actions', linkBtn)
        )
      );
    }
  };

  void refresh();
  return settingsGroup('扩展插件', element('div', 'plugin-v3-settings-body', errorBox, listHost));
}
