/**
 * Plugin API v3 settings page («设置 → 插件»), preserving the exact original
 * MiJia Desktop plugins layout:
 * - Pill segmented tabs (`已安装 N` | `商店 M`) + right-aligned search bar
 * - Compact installed rows with `⚙` settings detail sub-page, `🗑` uninstall, and enable switch
 * - Plugin detail sub-page (`← 返回插件列表`) hosting room placement, View Device, hot-reload,
 *   plugin logs, `ctx.mijia` grants, L3 confirmation, and uninstall
 * - Store tab with `收录目录` heading, `本地上传` / `本地目录`, GitHub Release URL preview,
 *   and Gate 1/3 platform compatibility enforcement
 */
import { icon } from '../icons';
import { pluginAssetUrl } from '../plugin-card-snapshot';
import {
  pluginV3,
  type PluginV3HardwareServiceStatus,
  type PluginV3MijiaGrant,
  type PluginV3SidecarInfo,
  type PluginV3StandardServiceSummary,
  type PluginV3StoreCatalog,
  type PluginV3StoreEntry,
  type PluginV3StoreUrlPreview,
  type PluginV3Summary,
} from '../plugin-v3';
import type { Room } from '../types';
import { statusBadge } from '../ui-kit/controls/form';
import { segmentedButtons } from '../ui-kit/controls/segmented-tabs';
import { mountModal } from '../ui-kit/overlays/modal';
import { button, element } from './dom';
import { dropdownSelect } from './dropdown';
import {
  formatStatusLabel,
  openPluginLogsModal,
  pluginHostOsName,
} from './plugin-v3-host';
import {
  settingsContentIcon,
  settingsCopy,
  settingsGroup,
  settingsSwitch,
} from './settings-content';
import { settingsNavigationIcon } from './settings-navigation-icons';
import { showToast } from './toast';
import './plugins-settings.css';

export const LEGACY_PLUGIN_API_MESSAGE =
  '该插件基于已停用的旧版插件协议，请使用 Plugin API v3 版本。';

export interface PluginDeviceRooms {
  choices: readonly Room[];
  homeName?: string;
  selected: (pluginId: string) => string;
  move: (pluginId: string, roomId: string) => void;
  open: (pluginId: string) => void;
}

export interface PluginSettingsApi {
  list: () => Promise<PluginV3Summary[]>;
  pickAndImportZip: () => Promise<PluginV3Summary | null>;
  pickDir: () => Promise<string | null>;
  linkDir: (path: string) => Promise<PluginV3Summary>;
  reload: (pluginId: string) => Promise<number>;
  setEnabled: (pluginId: string, enabled: boolean) => Promise<void>;
  approveSidecar?: (
    pluginId: string,
    confirmedPluginId: string,
    sha256: string
  ) => Promise<PluginV3Summary>;
  uninstall: (pluginId: string) => Promise<void>;
  hardwareServiceStatus?: () => Promise<PluginV3HardwareServiceStatus>;
  installHardwareService?: () => Promise<PluginV3HardwareServiceStatus>;
  standardServices?: () => Promise<PluginV3StandardServiceSummary[]>;
  setStandardServiceProvider?: (
    serviceName: string,
    providerPluginId: string
  ) => Promise<PluginV3StandardServiceSummary[]>;
  getMijiaGrant?: (pluginId: string) => Promise<PluginV3MijiaGrant>;
  setMijiaGrant?: (pluginId: string, grant: PluginV3MijiaGrant) => Promise<PluginV3MijiaGrant>;
  storeIndex?: (registryUrl?: string) => Promise<PluginV3StoreCatalog>;
  storePreviewUrl?: (url: string) => Promise<PluginV3StoreUrlPreview>;
  storeInstallUrl?: (downloadUrl: string, expectedSha256?: string) => Promise<PluginV3Summary>;
}

export interface PluginsSettingsOptions {
  deviceRooms?: PluginDeviceRooms;
  onChanged?: () => void;
  api?: PluginSettingsApi;
  openLogs?: (pluginId: string, name: string) => void;
  initialTab?: 'installed' | 'store';
}

export function formatPluginActionError(error: unknown, fallback: string): string {
  if (error && typeof error === 'object') {
    const record = error as { kind?: unknown; code?: unknown; message?: unknown };
    if (record.kind === 'pluginLegacyApi' || record.code === 'pluginLegacyApi') {
      return LEGACY_PLUGIN_API_MESSAGE;
    }
    if (typeof record.message === 'string' && record.message.trim()) {
      if (record.message.includes('pluginLegacyApi')) {
        return LEGACY_PLUGIN_API_MESSAGE;
      }
      return record.message;
    }
  }
  if (typeof error === 'string' && error.trim()) {
    if (error.includes('pluginLegacyApi')) return LEGACY_PLUGIN_API_MESSAGE;
    return error;
  }
  return fallback;
}

function command(
  label: string,
  key: string,
  run: () => void,
  disabled = false,
  primary = false
): HTMLButtonElement {
  const control = button(
    label,
    'settings-action' + (primary ? ' settings-update-primary ui-panel-primary' : ''),
    run
  );
  control.dataset.focusKey = key;
  control.disabled = disabled;
  return control;
}

function iconAction(
  label: string,
  key: string,
  glyph: SVGSVGElement,
  run: () => void,
  disabled = false
): HTMLButtonElement {
  const control = button('', 'settings-action plugin-icon-action', run);
  control.setAttribute('aria-label', label);
  control.dataset.focusKey = key;
  control.disabled = disabled;
  control.append(glyph);
  return control;
}

function detailRow(label: string, detail: string, ...controls: (HTMLElement | null)[]): HTMLElement {
  const copy = settingsCopy(label);
  if (detail) copy.append(element('span', 'settings-row-description plugin-detail', detail));
  const items = controls.filter((c): c is HTMLElement => c !== null);
  return element(
    'div',
    'settings-row plugin-row',
    copy,
    items.length ? element('div', 'plugin-actions', ...items) : null
  );
}

function pluginTitle(name: string, version: string, detail = false): HTMLElement {
  return element(
    'div',
    'plugin-title',
    element(detail ? 'h1' : 'strong', 'plugin-name', name),
    version ? element('span', 'plugin-version', `v${version}`) : null
  );
}

function pluginBadge(item?: PluginV3Summary): HTMLElement {
  const fallback = () =>
    element(
      'span',
      'settings-panel-symbol settings-panel-symbol-accent',
      settingsNavigationIcon('plugins')
    );
  const iconPath =
    item?.manifest && typeof item.manifest.icon === 'string' ? item.manifest.icon : '';
  if (!item || !iconPath) return fallback();
  try {
    const src = pluginAssetUrl(item.id, iconPath, item.reloadEpoch, pluginHostOsName());
    const img = element('img', 'settings-panel-symbol plugin-brand-icon');
    img.alt = '';
    img.draggable = false;
    img.addEventListener(
      'error',
      () => {
        img.replaceWith(fallback());
      },
      { once: true }
    );
    img.src = src;
    return img;
  } catch {
    return fallback();
  }
}

function openUninstallModal(name: string, onConfirm: () => void): void {
  let close = () => {};
  const dismiss = iconAction('关闭', 'plugins-dialog-close', icon('close'), () => close());
  const cancel = command('取消', 'plugins-cancel', () => close());
  const confirm = command(
    '卸载',
    'plugins-confirm',
    () => {
      close();
      onConfirm();
    },
    false,
    true
  );
  confirm.classList.add('plugin-danger-action');

  const title = element('h2', 'plugin-dialog-title', '卸载插件');
  title.id = 'plugin-v3-uninstall-title';
  const summary = element(
    'p',
    'plugin-dialog-summary',
    `确定卸载 ${name}？此操作会移除本地插件包和安装记录。`
  );
  summary.id = 'plugin-v3-uninstall-summary';

  const dialog = element(
    'dialog',
    'plugin-dialog',
    element('header', 'plugin-dialog-header', title, dismiss),
    element('div', 'plugin-dialog-body', summary),
    element('footer', 'plugin-dialog-footer', cancel, confirm)
  );
  dialog.setAttribute('aria-labelledby', title.id);
  dialog.setAttribute('aria-describedby', summary.id);
  document.body.append(dialog);
  close = () => {
    dialog.remove();
  };
  mountModal({ dialog, close, dismissible: () => true, initial: () => cancel });
}

export function openSidecarApprovalModal(
  item: PluginV3Summary,
  name: string,
  sidecar: PluginV3SidecarInfo,
  onConfirm: (confirmedPluginId: string, approvalDigest: string) => void
): void {
  let close = () => {};
  const dismiss = iconAction('关闭', 'sidecar-dialog-close', icon('close'), () => close());
  const cancel = command('取消', 'sidecar-cancel', () => close());

  const input = element('input', 'plugin-install-input');
  input.type = 'text';
  input.autocomplete = 'off';
  input.spellcheck = false;
  input.placeholder = item.id;
  input.setAttribute('aria-label', `输入完整插件 ID（${item.id}）以确认启用`);

  const confirm = command(
    '确认启用',
    'sidecar-confirm',
    () => {
      if (input.value.trim() !== item.id) return;
      const typed = input.value.trim();
      close();
      onConfirm(typed, sidecar.approvalDigest);
    },
    true,
    true
  );
  confirm.classList.add('plugin-danger-action');

  input.addEventListener('input', () => {
    confirm.disabled = input.value.trim() !== item.id;
  });

  const title = element(
    'h2',
    'plugin-dialog-title',
    sidecar.needsReapproval ? '重新确认 L3 原生插件授权' : '高危确认：启用 L3 原生插件'
  );
  title.id = `plugin-v3-sidecar-approve-${item.id}`;

  const warningText = sidecar.needsReapproval
    ? `检测到 ${name} 的可执行文件或伴随库 SHA-256 已变化，旧授权已自动吊销，请重新核验后再启用。`
    : `启用 ${name}（L3 原生 Sidecar）等同于以当前操作系统用户身份运行本地可执行程序。`;
  const warning = element('div', 'plugin-install-warning', element('span', '', warningText));

  const recoveryNotice = sidecar.hardwareRecoveryHook
    ? '硬件恢复钩子：已声明 hardwareRecoveryHook（停用/退出前限时 2 秒通知插件自恢复），但默认仍不享有 L2 防烧卡看门狗兜底。'
    : '硬件恢复钩子：未声明 hardwareRecoveryHook，且不享有 L2 防烧卡看门狗兜底。';

  const risks = element(
    'ul',
    'plugin-install-risks',
    element(
      'li',
      '',
      '安全边界：L3 原生进程可自行发起系统网络与文件调用，不受 QuickJS 沙箱的 ctx.net 回环与域名白名单约束。'
    ),
    element('li', '', recoveryNotice),
    element(
      'li',
      '',
      `可执行文件：${sidecar.executablePath}${sidecar.libraryCount > 0 ? `（含 ${sidecar.libraryCount} 个伴随依赖库）` : ''}`
    )
  );

  const shaBlock = element(
    'div',
    'plugin-dialog-secondary plugin-sha-box',
    element('strong', '', '可执行文件 SHA-256：'),
    element('code', 'plugin-sha-code', sidecar.executableSha256)
  );

  const label = element(
    'label',
    'plugin-install-label',
    element('span', '', `请输入完整插件 ID「${item.id}」以解锁启用：`),
    input
  );

  const dialog = element(
    'dialog',
    'plugin-dialog',
    element('header', 'plugin-dialog-header', title, dismiss),
    element('div', 'plugin-dialog-body', warning, risks, shaBlock, label),
    element('footer', 'plugin-dialog-footer', cancel, confirm)
  );
  dialog.setAttribute('aria-labelledby', title.id);
  dialog.dataset.sidecarApprovalDialog = item.id;
  document.body.append(dialog);
  close = () => {
    dialog.remove();
  };
  mountModal({ dialog, close, dismissible: () => true, initial: () => input });
}

function hasMijiaPermissions(item: PluginV3Summary): boolean {
  const m = item.manifest;
  if (!m) return false;
  for (const field of ['permissions', 'optionalPermissions'] as const) {
    const perm = m[field] as
      | { mijia?: boolean | { read?: boolean; write?: boolean; scenes?: boolean } }
      | undefined;
    if (perm?.mijia === true) return true;
    if (perm?.mijia && typeof perm.mijia === 'object') {
      if (perm.mijia.read || perm.mijia.write || perm.mijia.scenes) return true;
    }
  }
  return false;
}

export function openMijiaGrantModal(
  pluginId: string,
  name: string,
  initial: PluginV3MijiaGrant,
  onSave: (next: PluginV3MijiaGrant) => void
): void {
  let close = () => {};
  const dismiss = iconAction('关闭', 'mijia-grant-close', icon('close'), () => close());
  const cancel = command('取消', 'mijia-grant-cancel', () => close());
  const draft: PluginV3MijiaGrant = {
    allowedHomes: [...initial.allowedHomes],
    allowRead: initial.allowRead,
    allowWrite: initial.allowWrite,
    allowScenes: initial.allowScenes,
  };

  const homesInput = element('input', 'plugin-install-input');
  homesInput.type = 'text';
  homesInput.placeholder = '输入授权家庭 ID（多个用逗号分隔，留空表示不授权）';
  homesInput.value = draft.allowedHomes.join(', ');
  homesInput.setAttribute('aria-label', '授权的家庭 ID');

  const switchesBox = element(
    'div',
    'plugin-mijia-switches',
    element(
      'div',
      'plugin-mijia-switch-row',
      settingsCopy('允许读取设备状态', '单插件上限 20 次/分钟；云端限流时自动快速失败。'),
      settingsSwitch('允许读取设备状态', draft.allowRead, (v) => {
        draft.allowRead = v;
      })
    ),
    element(
      'div',
      'plugin-mijia-switch-row',
      settingsCopy('允许控制米家设备', '单插件上限 10 次/分钟，全局合计 30 次/分钟。'),
      settingsSwitch('允许控制米家设备', draft.allowWrite, (v) => {
        draft.allowWrite = v;
      })
    ),
    element(
      'div',
      'plugin-mijia-switch-row',
      settingsCopy('允许触发米家场景', '受 3 跳因果环路防死循环守卫保护。'),
      settingsSwitch('允许触发米家场景', draft.allowScenes, (v) => {
        draft.allowScenes = v;
      })
    )
  );

  const confirm = command(
    '保存授权',
    'mijia-grant-save',
    () => {
      draft.allowedHomes = homesInput.value
        .split(/[,，\s]+/)
        .map((s) => s.trim())
        .filter(Boolean);
      close();
      onSave(draft);
    },
    false,
    true
  );

  const title = element('h2', 'plugin-dialog-title', `米家生态联动授权 · ${name}`);
  title.id = `plugin-mijia-grant-${pluginId}`;
  const homesLabel = element(
    'label',
    'plugin-install-label',
    element('span', '', '允许访问的家庭 ID（默认全关）'),
    homesInput
  );

  const dialog = element(
    'dialog',
    'plugin-dialog',
    element('header', 'plugin-dialog-header', title, dismiss),
    element('div', 'plugin-dialog-body', homesLabel, switchesBox),
    element('footer', 'plugin-dialog-footer', cancel, confirm)
  );
  dialog.setAttribute('aria-labelledby', title.id);
  dialog.dataset.mijiaGrantDialog = pluginId;
  document.body.append(dialog);
  close = () => {
    dialog.remove();
  };
  mountModal({ dialog, close, dismissible: () => true, initial: () => homesInput });
}

function hasL2HardwarePermissions(item: PluginV3Summary): boolean {
  const m = item.manifest;
  if (!m) return false;
  for (const field of ['permissions', 'optionalPermissions'] as const) {
    const perm = m[field] as
      | { hardware?: { gpu?: boolean; fans?: boolean; wmi?: boolean } }
      | undefined;
    if (perm?.hardware?.gpu || perm?.hardware?.fans || perm?.hardware?.wmi) {
      return true;
    }
  }
  return false;
}

const directPackageLink = /^https:\/\/[^\s]+$/i;

export function pluginsSettings(options: PluginsSettingsOptions = {}): HTMLElement {
  const api = options.api ?? pluginV3;
  const openLogs = options.openLogs ?? openPluginLogsModal;
  const deviceRooms = options.deviceRooms;
  const onChanged = options.onChanged;

  const page = element('div', 'settings-groups plugins-panel');
  const errorBox = element('p', 'settings-error');
  errorBox.setAttribute('role', 'alert');
  errorBox.hidden = true;

  const listShell = element('div', 'settings-groups');
  const detailShell = element('div', 'settings-groups');
  detailShell.hidden = true;

  const hwBannerCard = element('div', 'settings-card plugin-hw-banner');
  hwBannerCard.hidden = true;
  const securityBannerCard = element('div', 'settings-card plugin-security-banner');
  securityBannerCard.hidden = true;
  const standardServicesCard = element('div', 'settings-card plugin-standard-services');
  standardServicesCard.hidden = true;
  const listCard = element('div', 'settings-card plugin-list');
  const storeSection = element('section', 'settings-group plugin-store');
  const storePreviewCard = element('div', 'settings-card plugin-store-preview');
  storePreviewCard.hidden = true;
  const storeListCard = element('div', 'settings-card plugin-list plugin-store-list');
  const storeEmptyEl = element('p', 'settings-empty plugin-message', '');
  storeEmptyEl.hidden = true;
  const storeRetryEl = element('div', 'settings-error plugin-message');
  storeRetryEl.hidden = true;

  const search = element('input');
  search.type = 'search';
  search.className = 'plugin-search-input';
  search.dataset.focusKey = 'plugins-search';
  search.placeholder = '搜索插件';
  search.setAttribute('aria-label', '搜索插件');
  search.maxLength = 512;
  const searchBox = element('label', 'plugin-search', icon('search'), search);

  const installedCountEl = element('span', 'plugin-tab-count', '0');
  const storeCountEl = element('span', 'plugin-tab-count', '—');

  let activeTab: 'installed' | 'store' = options.initialTab ?? 'installed';
  let selectedPluginId: string | null = null;
  let busy = false;
  let items: PluginV3Summary[] = [];
  let hwStatus: PluginV3HardwareServiceStatus | null = null;
  let standardServices: PluginV3StandardServiceSummary[] = [];
  let loaded = false;
  let storeCatalog: PluginV3StoreCatalog | null = null;
  let storeLoading = false;
  let storeError = '';
  let showAllPlatforms = false;
  let urlPreview: PluginV3StoreUrlPreview | null = null;
  let previewLoading = false;
  const searchByTab: Record<'installed' | 'store', string> = { installed: '', store: '' };

  const tabsComp = segmentedButtons<'installed' | 'store'>(
    [
      {
        value: 'installed',
        label: '已安装',
        focusKey: 'plugins-tab-installed',
        suffix: installedCountEl,
      },
      {
        value: 'store',
        label: '商店',
        focusKey: 'plugins-tab-store',
        suffix: storeCountEl,
      },
    ],
    { label: '插件列表', className: 'plugin-tabs', buttonClass: 'plugin-tab', role: 'group' },
    {
      value: activeTab,
      disabled: false,
      select: (next) => switchTab(next),
    }
  );

  const setError = (msg?: string) => {
    errorBox.textContent = msg ?? '';
    errorBox.hidden = !msg;
  };

  const approveL3 = (item: PluginV3Summary, name: string) => {
    const sidecar = item.sidecar;
    if (!sidecar || !api.approveSidecar) return;
    openSidecarApprovalModal(item, name, sidecar, (confirmedId, digest) => {
      if (busy) return;
      setBusy(true);
      setError();
      void api
        .approveSidecar!(item.id, confirmedId, digest)
        .then(async () => {
          showToast(document.body, `已高危确认并启用 ${name}`, true);
          onChanged?.();
          await refresh();
        })
        .catch(async (err) => {
          const msg = formatPluginActionError(err, 'L3 原生插件授权启动失败');
          setError(msg);
          showToast(document.body, msg, false);
          await refresh();
        })
        .finally(() => {
          setBusy(false);
        });
    });
  };

  const importZipBtn = command('本地上传', 'plugins-import-zip', () => {
    if (busy) return;
    setBusy(true);
    setError();
    void api
      .pickAndImportZip()
      .then(async (imported) => {
        if (!imported) return;
        const name =
          (imported.manifest && typeof imported.manifest.name === 'string'
            ? imported.manifest.name
            : null) ?? imported.id;
        if (imported.sidecar && !imported.sidecar.approved) {
          showToast(document.body, `已导入 L3 原生插件 ${name}，请完成高危确认后启用`, true);
        } else {
          showToast(document.body, `已导入插件 ${name}`, true);
        }
        onChanged?.();
        await refresh();
      })
      .catch((err) => {
        const msg = formatPluginActionError(err, '导入插件包失败');
        setError(msg);
        showToast(document.body, msg, false);
      })
      .finally(() => {
        setBusy(false);
      });
  });
  importZipBtn.prepend(settingsContentIcon('folder-open'));

  const linkDirBtn = command('本地目录', 'plugins-link-dir', () => {
    if (busy) return;
    setBusy(true);
    setError();
    void api
      .pickDir()
      .then(async (picked) => {
        if (!picked) return;
        const linked = await api.linkDir(picked);
        const name =
          (linked.manifest && typeof linked.manifest.name === 'string'
            ? linked.manifest.name
            : null) ?? linked.id;
        if (linked.sidecar && !linked.sidecar.approved) {
          showToast(document.body, `已加载本地 L3 插件 ${name}，请完成高危确认后启用`, true);
        } else {
          showToast(document.body, `已加载本地插件 ${name}`, true);
        }
        onChanged?.();
        await refresh();
      })
      .catch((err) => {
        const msg = formatPluginActionError(err, '加载本地插件目录失败');
        setError(msg);
        showToast(document.body, msg, false);
      })
      .finally(() => {
        setBusy(false);
      });
  });
  linkDirBtn.prepend(settingsContentIcon('folder-open'));

  const allPlatformsSwitch = settingsSwitch('显示全部平台插件', showAllPlatforms, (next) => {
    showAllPlatforms = next;
    renderStore();
  });
  allPlatformsSwitch.dataset.focusKey = 'plugins-show-all-platforms';

  const checkUrlBtn = command('查看插件', 'plugins-check-url', () => {
    void previewReleaseUrl();
  });
  const directSourceCard = element(
    'div',
    'settings-card plugin-direct-source',
    detailRow('GitHub 插件', '', checkUrlBtn)
  );
  directSourceCard.hidden = true;

  const storeHeader = element(
    'header',
    'plugin-store-heading',
    element('h2', 'settings-group-title', '收录目录'),
    element(
      'div',
      'plugin-actions',
      element(
        'span',
        'plugin-store-filter-toggle',
        element('span', '', '全部平台'),
        allPlatformsSwitch
      ),
      importZipBtn,
      linkDirBtn
    )
  );

  storeSection.append(
    storeHeader,
    directSourceCard,
    storeRetryEl,
    storePreviewCard,
    storeListCard,
    storeEmptyEl
  );

  function updateTabBar(): void {
    installedCountEl.textContent = String(items.length);
    storeCountEl.textContent = storeCatalog
      ? String(storeCatalog.plugins.length)
      : storeLoading || storeError
        ? '—'
        : '0';
    tabsComp.update({
      value: activeTab,
      disabled: busy,
      select: (next) => switchTab(next),
    });
  }

  function switchTab(next: 'installed' | 'store'): void {
    activeTab = next;
    selectedPluginId = null;
    search.value = searchByTab[activeTab];
    search.setAttribute(
      'aria-label',
      activeTab === 'store' ? '搜索插件或粘贴 GitHub 链接' : '搜索插件'
    );
    updateTabBar();
    renderView();
    if (activeTab === 'store' && !storeCatalog && !storeLoading) {
      void loadStore(false);
    }
  }

  function openDetail(pluginId: string | null): void {
    selectedPluginId = pluginId;
    renderView();
  }

  function setBusy(next: boolean): void {
    busy = next;
    importZipBtn.disabled = next;
    linkDirBtn.disabled = next;
    checkUrlBtn.disabled = next || previewLoading;
    updateTabBar();
    renderView();
  }

  async function loadStore(force: boolean): Promise<void> {
    if (!api.storeIndex) {
      storeError = '当前环境未配置插件商店源。';
      updateTabBar();
      renderStore();
      return;
    }
    if (storeLoading && !force) return;
    storeLoading = true;
    storeError = '';
    updateTabBar();
    renderStore();
    try {
      storeCatalog = await api.storeIndex();
    } catch (err) {
      storeError = formatPluginActionError(err, '无法加载插件商店索引');
    } finally {
      storeLoading = false;
      updateTabBar();
      renderStore();
    }
  }

  async function previewReleaseUrl(): Promise<void> {
    const url = searchByTab.store.trim();
    if (!url || !api.storePreviewUrl || previewLoading || busy) return;
    previewLoading = true;
    checkUrlBtn.disabled = true;
    setError();
    try {
      urlPreview = await api.storePreviewUrl(url);
      renderStore();
    } catch (err) {
      urlPreview = null;
      const msg = formatPluginActionError(err, '检查插件链接失败');
      setError(msg);
      showToast(document.body, msg, false);
      renderStore();
    } finally {
      previewLoading = false;
      checkUrlBtn.disabled = busy;
    }
  }

  function installFromStore(
    downloadUrl: string,
    expectedSha256: string | undefined,
    name: string
  ): void {
    if (!api.storeInstallUrl || busy) return;
    setBusy(true);
    setError();
    void api
      .storeInstallUrl(downloadUrl, expectedSha256)
      .then(async (installed) => {
        if (installed.sidecar && !installed.sidecar.approved) {
          showToast(
            document.body,
            `已安装 L3 原生插件 ${name}，请切回「已安装」完成高危确认后启用`,
            true
          );
        } else {
          showToast(document.body, `已安装插件 ${name}`, true);
        }
        urlPreview = null;
        onChanged?.();
        await refresh();
        if (api.storeIndex) {
          await loadStore(true);
        }
      })
      .catch((err) => {
        const msg = formatPluginActionError(err, '安装插件失败');
        setError(msg);
        showToast(document.body, msg, false);
      })
      .finally(() => {
        setBusy(false);
      });
  }

  function renderStorePreview(): void {
    if (!urlPreview) {
      storePreviewCard.hidden = true;
      storePreviewCard.replaceChildren();
      return;
    }
    const preview = urlPreview;
    const m = preview.manifest;
    const name = typeof m.name === 'string' ? m.name : String(m.id ?? '未知插件');
    const version = typeof m.version === 'string' ? m.version : '';
    const desc = typeof m.description === 'string' ? m.description : '';
    const installLabel = preview.installedVersion
      ? preview.updateBlocked
        ? '无法更新'
        : '更新'
      : '安装';
    const installBtn = command(
      installLabel,
      'store-preview-install',
      () => installFromStore(preview.url, preview.sha256, name),
      busy || !preview.compatible,
      false
    );
    installBtn.classList.add('plugin-catalog-pill');
    installBtn.dataset.storeInstallButton = String(m.id ?? 'preview');
    const inlineReason =
      !preview.compatible && preview.incompatibleReason
        ? element('span', 'plugin-inline-reason', preview.incompatibleReason)
        : null;
    if (inlineReason) inlineReason.dataset.inlineIncompatReason = 'preview';
    const dismissBtn = iconAction('关闭预览', 'store-preview-dismiss', icon('close'), () => {
      urlPreview = null;
      renderStorePreview();
    });
    const meta = element(
      'div',
      'plugin-catalog-meta',
      element('span', 'plugin-category', preview.platformsLabel),
      preview.installedVersion
        ? element('span', 'plugin-version', `已安装 v${preview.installedVersion}`)
        : null
    );
    const copy = element(
      'div',
      'plugin-row-copy',
      pluginTitle(name, version),
      desc ? element('div', 'settings-row-description plugin-catalog-description', desc) : null,
      meta
    );
    storePreviewCard.hidden = false;
    storePreviewCard.replaceChildren(
      element(
        'div',
        'settings-row plugin-list-row plugin-catalog-row',
        pluginBadge(),
        copy,
        element('div', 'plugin-row-actions', inlineReason, installBtn, dismissBtn)
      )
    );
  }

  function renderStoreRow(entry: PluginV3StoreEntry): HTMLElement {
    const isInstalledCurrent =
      Boolean(entry.installedVersion) && !entry.updateAvailable && !entry.updateBlockedReason;
    let actionControl: HTMLElement;
    let inlineReason: HTMLElement | null = null;

    if (entry.updateBlockedReason) {
      const btn = command('无法更新', `store-install-${entry.id}`, () => {}, true, false);
      btn.classList.add('plugin-catalog-pill');
      btn.dataset.storeInstallButton = entry.id;
      actionControl = btn;
      inlineReason = element('span', 'plugin-inline-reason', entry.updateBlockedReason);
      inlineReason.dataset.inlineIncompatReason = entry.id;
    } else if (!entry.compatible) {
      const btn = command('安装', `store-install-${entry.id}`, () => {}, true, false);
      btn.classList.add('plugin-catalog-pill');
      btn.dataset.storeInstallButton = entry.id;
      actionControl = btn;
      if (entry.incompatibleReason) {
        inlineReason = element('span', 'plugin-inline-reason', entry.incompatibleReason);
        inlineReason.dataset.inlineIncompatReason = entry.id;
      }
    } else if (isInstalledCurrent) {
      actionControl = element('span', 'plugin-catalog-pill plugin-installed-pill', '已安装');
    } else {
      const release = entry.installRelease;
      const btn = command(
        entry.updateAvailable ? '更新' : '安装',
        `store-install-${entry.id}`,
        () => {
          if (release) {
            installFromStore(release.downloadUrl, release.sha256, entry.name);
          }
        },
        busy || !release,
        false
      );
      btn.classList.add('plugin-catalog-pill');
      btn.setAttribute('aria-label', `${entry.updateAvailable ? '更新' : '安装'} ${entry.name}`);
      btn.dataset.storeInstallButton = entry.id;
      actionControl = btn;
    }

    const meta = element(
      'div',
      'plugin-catalog-meta',
      element(
        'span',
        'plugin-catalog-origin',
        element('span', 'plugin-catalog-repo', entry.author),
        element('span', 'plugin-catalog-release', 'GitHub Release')
      ),
      element('span', 'plugin-category', entry.platformsLabel),
      entry.runtimeKind === 'sidecar' ? element('span', 'plugin-category', 'L3 原生') : null,
      entry.installedVersion
        ? element('span', 'plugin-version', `已安装 v${entry.installedVersion}`)
        : null
    );
    const copy = element(
      'div',
      'plugin-row-copy',
      pluginTitle(entry.name, entry.latestVersion),
      entry.description
        ? element('div', 'settings-row-description plugin-catalog-description', entry.description)
        : null,
      meta
    );
    const installedMatch = items.find((i) => i.id === entry.id);
    const row = element(
      'div',
      `settings-row plugin-list-row plugin-catalog-row${!entry.compatible ? ' plugin-row-incompatible' : ''}`,
      pluginBadge(installedMatch),
      copy,
      element('div', 'plugin-row-actions', inlineReason, actionControl)
    );
    row.dataset.storePluginId = entry.id;
    return row;
  }

  function renderStore(): void {
    renderStorePreview();
    const rawQuery = searchByTab.store.trim();
    const isLink = directPackageLink.test(rawQuery);
    directSourceCard.hidden = !isLink;

    if (storeError) {
      storeRetryEl.hidden = false;
      storeRetryEl.replaceChildren(
        element('span', '', storeError),
        command('重试', 'plugins-refresh-store', () => void loadStore(true), busy)
      );
    } else {
      storeRetryEl.hidden = true;
      storeRetryEl.replaceChildren();
    }

    const plugins = storeCatalog?.plugins ?? [];
    const query = rawQuery.toLocaleLowerCase();
    const visible = plugins.filter((entry) => {
      const matchesQuery =
        !query ||
        [entry.name, entry.id, entry.description, entry.author, entry.platformsLabel]
          .join(' ')
          .toLocaleLowerCase()
          .includes(query);
      if (!matchesQuery) return false;
      if (!showAllPlatforms && !query && !entry.compatible && !entry.updateBlockedReason) {
        return false;
      }
      return true;
    });

    if (visible.length) {
      storeListCard.hidden = false;
      storeListCard.replaceChildren(...visible.map(renderStoreRow));
      storeEmptyEl.hidden = true;
      storeEmptyEl.classList.remove('plugin-store-empty');
      return;
    }

    storeListCard.hidden = true;
    storeListCard.replaceChildren();
    if (isLink) {
      storeEmptyEl.hidden = true;
      storeEmptyEl.classList.remove('plugin-store-empty');
      return;
    }
    storeEmptyEl.hidden = false;
    storeEmptyEl.textContent = storeLoading
      ? '正在读取目录'
      : plugins.length
        ? '没有匹配的插件'
        : '暂无已收录插件';
    storeEmptyEl.classList.toggle('plugin-store-empty', !storeLoading && !plugins.length);
  }

  function renderStandardServices(): void {
    const multi = standardServices.filter((svc) => svc.candidates.length >= 2);
    if (!multi.length) {
      standardServicesCard.hidden = true;
      standardServicesCard.replaceChildren();
      return;
    }
    const nameOf = (pluginId: string): string => {
      const found = items.find((i) => i.id === pluginId);
      const manifestName =
        found?.manifest && typeof found.manifest.name === 'string' ? found.manifest.name : null;
      return manifestName ? `${manifestName} (${pluginId})` : pluginId;
    };
    const rows = multi.map((svc) => {
      const select = dropdownSelect({
        label: `${svc.serviceName} 默认提供方`,
        className: 'settings-select plugin-service-provider-select',
        options: svc.candidates.map((cand) => ({
          value: cand.pluginId,
          label: `${nameOf(cand.pluginId)} v${cand.version}`,
        })),
        value: svc.activeProviderId ?? svc.preferredProviderId ?? svc.candidates[0].pluginId,
        change: (nextProvider) => {
          if (busy || !api.setStandardServiceProvider) return;
          setBusy(true);
          setError();
          void api
            .setStandardServiceProvider(svc.serviceName, nextProvider)
            .then((updated) => {
              standardServices = updated;
              showToast(document.body, `已切换 ${svc.serviceName} 默认提供方`, true);
              renderStandardServices();
            })
            .catch((err) => {
              const msg = formatPluginActionError(err, '切换标准服务提供方失败');
              setError(msg);
              showToast(document.body, msg, false);
              renderStandardServices();
            })
            .finally(() => {
              setBusy(false);
            });
        },
      });
      select.dataset.focusKey = `standard-service-${svc.serviceName}`;
      select.disabled = busy;
      return detailRow(
        `标准服务：${svc.serviceName}`,
        '检测到多个候选提供方；切换将原子解绑旧提供方并绑定新提供方。',
        select
      );
    });
    standardServicesCard.hidden = activeTab !== 'installed';
    standardServicesCard.replaceChildren(...rows);
  }

  function renderSecurityBlockedBanner(): void {
    const blocked = items.filter(
      (item) =>
        item.status.state === 'faulted' &&
        item.status.code === 'sidecarBlockedBySecuritySoftware'
    );
    if (!blocked.length) {
      securityBannerCard.hidden = true;
      securityBannerCard.replaceChildren();
      return;
    }
    const rows = blocked.map((item) => {
      const name =
        (item.manifest && typeof item.manifest.name === 'string' ? item.manifest.name : null) ??
        item.id;
      const reason =
        item.status.state === 'faulted' ? item.status.reason : '安全软件拦截了该原生插件。';
      return element(
        'div',
        'settings-row plugin-row',
        element(
          'div',
          'plugin-row-copy',
          element('strong', 'plugin-name plugin-destructive', `安全软件已拦截：${name}`),
          element('p', 'plugin-dialog-secondary plugin-detail', reason)
        )
      );
    });
    securityBannerCard.hidden = activeTab !== 'installed';
    securityBannerCard.replaceChildren(...rows);
  }

  function renderHardwareBanner(): void {
    const needsL2 = items.some(hasL2HardwarePermissions);
    if (!needsL2 || !hwStatus) {
      hwBannerCard.hidden = true;
      hwBannerCard.replaceChildren();
      return;
    }
    const text = hwStatus.contentionBanner || hwStatus.elevationBanner;
    if (!text && !hwStatus.canInstallService) {
      hwBannerCard.hidden = true;
      hwBannerCard.replaceChildren();
      return;
    }
    const title = hwStatus.canInstallService
      ? '硬件控制后台服务（可选）'
      : hwStatus.mode === 'session'
        ? '便携/开发模式硬件控制授权'
        : '硬件控制状态提示';
    const row = element(
      'div',
      'settings-row plugin-row',
      settingsCopy(
        title,
        text ?? '按需注册 MijiaDesktopHardwareControl 服务后可免弹窗执行 L2 硬件控制。'
      )
    );
    if (hwStatus.canInstallService && api.installHardwareService) {
      const installBtn = command(
        '安装硬件控制服务',
        'plugins-install-hw-service',
        () => {
          if (busy) return;
          setBusy(true);
          setError();
          void api
            .installHardwareService!()
            .then((next) => {
              hwStatus = next;
              showToast(document.body, '硬件控制后台服务已安装并就绪', true);
              renderHardwareBanner();
            })
            .catch((err) => {
              const msg = formatPluginActionError(err, '安装硬件控制后台服务失败');
              setError(msg);
              showToast(document.body, msg, false);
            })
            .finally(() => {
              setBusy(false);
            });
        },
        busy,
        true
      );
      row.append(installBtn);
    }
    hwBannerCard.hidden = activeTab !== 'installed';
    hwBannerCard.replaceChildren(row);
  }

  function makeEnableSwitch(item: PluginV3Summary, name: string, incompatible: boolean): HTMLButtonElement {
    const toggle = settingsSwitch(`启用 ${name}`, item.enabled, (next) => {
      if (busy) return;
      if (next && item.sidecar && !item.sidecar.approved) {
        renderView();
        approveL3(item, name);
        return;
      }
      setBusy(true);
      setError();
      void api
        .setEnabled(item.id, next)
        .then(async () => {
          onChanged?.();
          await refresh();
        })
        .catch(async (err) => {
          const msg = formatPluginActionError(err, '切换插件状态失败');
          setError(msg);
          showToast(document.body, msg, false);
          await refresh();
        })
        .finally(() => {
          setBusy(false);
        });
    });
    toggle.dataset.focusKey = `${item.id}-enable`;
    toggle.disabled = busy || incompatible;
    return toggle;
  }

  function triggerUninstall(item: PluginV3Summary, name: string): void {
    if (busy) return;
    openUninstallModal(name, () => {
      setBusy(true);
      setError();
      void api
        .uninstall(item.id)
        .then(async () => {
          if (selectedPluginId === item.id) selectedPluginId = null;
          showToast(document.body, `已卸载 ${name}`, true);
          onChanged?.();
          await refresh();
        })
        .catch((err) => {
          const msg = formatPluginActionError(err, '卸载失败');
          setError(msg);
          showToast(document.body, msg, false);
        })
        .finally(() => {
          setBusy(false);
        });
    });
  }

  function renderDetailView(item: PluginV3Summary): void {
    const name =
      (item.manifest && typeof item.manifest.name === 'string' ? item.manifest.name : null) ??
      item.id;
    const version =
      item.manifest && typeof item.manifest.version === 'string' ? item.manifest.version : '';
    const description =
      item.manifest && typeof item.manifest.description === 'string'
        ? item.manifest.description
        : '';
    const st = formatStatusLabel(item.status);
    const incompatible = item.status.state === 'incompatiblePlatform';
    const unapprovedSidecar = Boolean(item.sidecar && !item.sidecar.approved);
    const statusText = unapprovedSidecar
      ? item.sidecar?.needsReapproval
        ? '需重新确认'
        : '待高危确认'
      : st.text;

    const back = command('返回插件列表', 'plugins-detail-back', () => openDetail(null), busy);
    back.classList.add('plugin-detail-back');
    back.prepend(icon('back'));

    const header = element(
      'div',
      'settings-row plugin-list-row plugin-detail-header',
      pluginBadge(item),
      element('div', 'plugin-row-copy', pluginTitle(name, version, true)),
      element(
        'div',
        'plugin-row-actions',
        statusBadge(statusText, `plugin-status${st.active ? ' is-enabled' : ''}`),
        incompatible ? null : makeEnableSwitch(item, name, incompatible)
      )
    );
    const summaryCard = element(
      'div',
      'settings-card',
      header,
      description ? element('p', 'settings-row-description plugin-detail-summary', description) : null
    );

    const sections: HTMLElement[] = [back, summaryCard];

    if (deviceRooms && deviceRooms.choices.length > 0 && !incompatible) {
      const roomSelect = dropdownSelect({
        label: '设备显示房间',
        className: 'settings-select plugin-room-select',
        options: deviceRooms.choices.map((room) => ({ value: room.id, label: room.name })),
        value: deviceRooms.selected(item.id),
        change: (room) => deviceRooms.move(item.id, room),
      });
      roomSelect.dataset.focusKey = `${item.id}-display-room`;
      roomSelect.disabled = busy || deviceRooms.choices.length < 2;
      sections.push(
        settingsGroup(
          '设备管理',
          element(
            'div',
            'settings-card',
            detailRow('设备显示房间', deviceRooms.homeName ?? '', roomSelect),
            detailRow(
              '设备',
              '查看连接状态和可调节的设备功能',
              command(
                '查看设备',
                `${item.id}-room`,
                () => deviceRooms.open(item.id),
                !item.enabled || busy,
                true
              )
            )
          )
        )
      );
    }

    const permissionRows: HTMLElement[] = [];
    if (!incompatible && hasMijiaPermissions(item) && api.getMijiaGrant && api.setMijiaGrant) {
      permissionRows.push(
        detailRow(
          '米家生态联动',
          '按家庭与读写范围细粒度授权该插件访问米家设备与场景',
          command(
            '米家授权',
            `${item.id}-mijia-grant`,
            () => {
              if (busy) return;
              void api
                .getMijiaGrant!(item.id)
                .then((current) => {
                  openMijiaGrantModal(item.id, name, current, (nextGrant) => {
                    setBusy(true);
                    setError();
                    void api
                      .setMijiaGrant!(item.id, nextGrant)
                      .then(() => {
                        showToast(document.body, `已更新 ${name} 的米家联动授权`, true);
                      })
                      .catch((err) => {
                        const msg = formatPluginActionError(err, '保存米家联动授权失败');
                        setError(msg);
                        showToast(document.body, msg, false);
                      })
                      .finally(() => {
                        setBusy(false);
                      });
                  });
                })
                .catch((err) => {
                  const msg = formatPluginActionError(err, '读取米家联动授权失败');
                  setError(msg);
                  showToast(document.body, msg, false);
                });
            },
            busy
          )
        )
      );
    }
    if (unapprovedSidecar && !incompatible && api.approveSidecar) {
      permissionRows.push(
        detailRow(
          'L3 原生权限确认',
          item.sidecar?.needsReapproval
            ? '检测到可执行文件指纹变化，需重新确认后方可启用'
            : '启用 L3 原生插件前需完成高危确认',
          command(
            item.sidecar?.needsReapproval ? '重新确认' : '高危确认并启用',
            `${item.id}-approve-sidecar`,
            () => approveL3(item, name),
            busy,
            true
          )
        )
      );
    }
    if (permissionRows.length) {
      sections.push(settingsGroup('权限与联动', element('div', 'settings-card', ...permissionRows)));
    }

    const sourceDetail =
      item.source.kind === 'linked' ? `本地目录 · ${item.source.path}` : '已安装包';
    const reloadBtn = command(
      '热重载',
      `${item.id}-reload`,
      () => {
        if (busy) return;
        setBusy(true);
        setError();
        void api
          .reload(item.id)
          .then(async () => {
            showToast(document.body, `${name} 已热重载`, true);
            onChanged?.();
            await refresh();
          })
          .catch((err) => {
            const msg = formatPluginActionError(err, '热重载失败');
            setError(msg);
            showToast(document.body, msg, false);
          })
          .finally(() => {
            setBusy(false);
          });
      },
      busy || incompatible
    );
    const logsBtn = command('查看日志', `${item.id}-logs`, () => openLogs(item.id, name), busy);
    const uninstallBtn = command(
      '卸载',
      `${item.id}-detail-uninstall`,
      () => triggerUninstall(item, name),
      busy
    );
    uninstallBtn.classList.add('plugin-destructive');

    sections.push(
      settingsGroup(
        '插件管理',
        element(
          'div',
          'settings-card',
          detailRow('插件来源', sourceDetail),
          incompatible ? null : detailRow('热重载', '重新加载插件代码与设备状态', reloadBtn),
          detailRow('插件日志', '查看插件运行输出与诊断记录', logsBtn),
          detailRow('卸载插件', '', uninstallBtn)
        )
      )
    );

    detailShell.replaceChildren(...sections);
  }

  function renderRows(): void {
    if (!loaded) {
      listCard.replaceChildren(element('p', 'settings-empty plugin-message', '正在读取插件列表…'));
      return;
    }

    const query = searchByTab.installed.trim().toLocaleLowerCase();
    if (!items.length) {
      listCard.replaceChildren(
        detailRow(
          '还没有安装插件',
          '',
          command('打开商店', 'plugins-find', () => switchTab('store'), busy)
        )
      );
      return;
    }

    const rows: HTMLElement[] = [];
    for (const item of items) {
      const name =
        (item.manifest && typeof item.manifest.name === 'string' ? item.manifest.name : null) ??
        item.id;
      const version =
        item.manifest && typeof item.manifest.version === 'string' ? item.manifest.version : '';
      const description =
        item.manifest && typeof item.manifest.description === 'string'
          ? item.manifest.description
          : '';
      const st = formatStatusLabel(item.status);
      const sourceText = item.source.kind === 'linked' ? '本地目录' : '已安装';
      const detailText = st.detail ?? description;

      const haystack = [name, item.id, version, sourceText, st.text, detailText]
        .join(' ')
        .toLocaleLowerCase();
      if (query && !haystack.includes(query)) continue;

      const incompatible = item.status.state === 'incompatiblePlatform';
      const unapprovedSidecar = Boolean(item.sidecar && !item.sidecar.approved);
      const statusText = unapprovedSidecar
        ? item.sidecar?.needsReapproval
          ? '需重新确认'
          : '待高危确认'
        : st.text;

      const meta = element(
        'div',
        'plugin-installed-meta',
        statusBadge(statusText, `plugin-status${st.active ? ' is-enabled' : ''}`)
      );
      if (detailText) {
        meta.append(
          element('span', 'plugin-meta-separator', '·'),
          element('span', 'plugin-summary', detailText)
        );
      }

      const copy = element('div', 'plugin-row-copy', pluginTitle(name, version), meta);

      const settingsBtn = incompatible
        ? null
        : iconAction(
            `设置 ${name}`,
            `${item.id}-settings`,
            icon('settings'),
            () => openDetail(item.id),
            busy
          );

      const removeBtn = iconAction(
        `卸载 ${name}`,
        `${item.id}-uninstall`,
        icon('trash'),
        () => triggerUninstall(item, name),
        busy
      );

      const approveBtn =
        unapprovedSidecar && !incompatible && api.approveSidecar
          ? command(
              item.sidecar?.needsReapproval ? '重新确认' : '高危确认并启用',
              `${item.id}-approve-sidecar`,
              () => approveL3(item, name),
              busy,
              true
            )
          : null;
      approveBtn?.classList.add('plugin-update-action');

      // Gate 3: IncompatiblePlatform plugins are dimmed and only expose Uninstall.
      const rowActions = incompatible
        ? element('div', 'plugin-row-actions', element('div', 'plugin-icon-actions', removeBtn))
        : element(
            'div',
            'plugin-row-actions',
            approveBtn,
            element('div', 'plugin-icon-actions', settingsBtn, removeBtn),
            makeEnableSwitch(item, name, incompatible)
          );

      const rowNode = element(
        'div',
        `settings-row plugin-list-row plugin-installed-row${incompatible ? ' plugin-row-incompatible' : ''}`,
        pluginBadge(item),
        copy,
        rowActions
      );
      rowNode.dataset.pluginId = item.id;
      rows.push(rowNode);
    }

    if (!rows.length) {
      listCard.replaceChildren(element('p', 'settings-empty plugin-message', '没有匹配的插件'));
      return;
    }

    listCard.replaceChildren(...rows);
  }

  function renderView(): void {
    const selected = selectedPluginId ? items.find((i) => i.id === selectedPluginId) ?? null : null;
    if (selected) {
      listShell.hidden = true;
      detailShell.hidden = false;
      renderDetailView(selected);
      return;
    }
    selectedPluginId = null;
    detailShell.hidden = true;
    listShell.hidden = false;
    hwBannerCard.hidden = activeTab !== 'installed' || !hwBannerCard.childElementCount;
    securityBannerCard.hidden = activeTab !== 'installed' || !securityBannerCard.childElementCount;
    standardServicesCard.hidden =
      activeTab !== 'installed' || !standardServicesCard.childElementCount;
    listCard.hidden = activeTab !== 'installed';
    storeSection.hidden = activeTab !== 'store';
    if (activeTab === 'store') {
      renderStore();
    } else {
      renderHardwareBanner();
      renderSecurityBlockedBanner();
      renderStandardServices();
      renderRows();
    }
  }

  async function refresh(): Promise<void> {
    try {
      items = await api.list();
      if (items.some(hasL2HardwarePermissions) && api.hardwareServiceStatus) {
        hwStatus = await api.hardwareServiceStatus().catch(() => null);
      } else {
        hwStatus = null;
      }
      if (api.standardServices) {
        standardServices = await api.standardServices().catch(() => []);
      } else {
        standardServices = [];
      }
      loaded = true;
      updateTabBar();
      renderView();
    } catch (err) {
      loaded = true;
      items = [];
      hwStatus = null;
      standardServices = [];
      setError(formatPluginActionError(err, '无法读取已安装插件列表'));
      updateTabBar();
      renderView();
    }
  }

  search.addEventListener('input', () => {
    searchByTab[activeTab] = search.value;
    if (activeTab === 'store') renderStore();
    else renderRows();
  });

  page.addEventListener('keydown', (event) => {
    if (event.key === 'Escape' && selectedPluginId && !busy) {
      event.stopPropagation();
      openDetail(null);
    }
  });

  const toolbar = element('div', 'plugin-toolbar', tabsComp.root, searchBox);
  listShell.append(
    toolbar,
    hwBannerCard,
    securityBannerCard,
    standardServicesCard,
    listCard,
    storeSection
  );

  page.append(errorBox, listShell, detailShell);
  updateTabBar();
  renderView();
  if (activeTab === 'store' && !storeCatalog && !storeLoading) {
    void loadStore(false);
  }
  void refresh();
  return page;
}
