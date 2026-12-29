/**
 * Pure Plugin API v3 settings page («设置 → 插件»).
 *
 * - Lists installed and linked local v3 plugins with live status, source badge, room placement,
 *   enable/disable switch, hot-reload, plugin logs modal, and confirmed uninstall.
 * - Supports importing `.zip` packages (with explicit `pluginLegacyApi` error messaging for
 *   retired v1/v2 packages) and linking local plugin directories with production-boundary-safe copy.
 */
import { icon } from '../icons';
import { pluginAssetUrl } from '../plugin-card-snapshot';
import {
  pluginV3,
  type PluginV3HardwareServiceStatus,
  type PluginV3SidecarInfo,
  type PluginV3StandardServiceSummary,
  type PluginV3Summary,
} from '../plugin-v3';
import type { Room } from '../types';
import { statusBadge } from '../ui-kit/controls/form';
import { mountModal } from '../ui-kit/overlays/modal';
import { button, element } from './dom';
import { dropdownSelect } from './dropdown';
import {
  formatStatusLabel,
  openPluginLogsModal,
  pluginHostOsName,
} from './plugin-v3-host';
import { settingsCopy, settingsSwitch } from './settings-content';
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
}

export interface PluginsSettingsOptions {
  deviceRooms?: PluginDeviceRooms;
  onChanged?: () => void;
  api?: PluginSettingsApi;
  openLogs?: (pluginId: string, name: string) => void;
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

function pluginBadge(item: PluginV3Summary): HTMLElement {
  const fallback = () =>
    element(
      'span',
      'settings-panel-symbol settings-panel-symbol-accent',
      settingsNavigationIcon('plugins')
    );
  const iconPath =
    item.manifest && typeof item.manifest.icon === 'string' ? item.manifest.icon : '';
  if (!iconPath) return fallback();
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
    `确定卸载 ${name}？此操作会移除本地插件记录与已安装文件。`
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

export function pluginsSettings(options: PluginsSettingsOptions = {}): HTMLElement {
  const api = options.api ?? pluginV3;
  const openLogs = options.openLogs ?? openPluginLogsModal;
  const deviceRooms = options.deviceRooms;
  const onChanged = options.onChanged;

  const page = element('div', 'settings-groups plugins-panel');
  const errorBox = element('p', 'settings-error');
  errorBox.setAttribute('role', 'alert');
  errorBox.hidden = true;

  const hwBannerCard = element('div', 'settings-card plugin-hw-banner');
  hwBannerCard.hidden = true;
  const securityBannerCard = element('div', 'settings-card plugin-security-banner');
  securityBannerCard.hidden = true;
  const standardServicesCard = element('div', 'settings-card plugin-standard-services');
  standardServicesCard.hidden = true;
  const listCard = element('div', 'settings-card plugin-list');
  const search = element('input');
  search.type = 'search';
  search.className = 'plugin-search-input';
  search.dataset.focusKey = 'plugins-search';
  search.placeholder = '搜索插件';
  search.setAttribute('aria-label', '搜索插件');
  search.maxLength = 256;
  const searchBox = element('label', 'plugin-search', icon('search'), search);

  let busy = false;
  let items: PluginV3Summary[] = [];
  let hwStatus: PluginV3HardwareServiceStatus | null = null;
  let standardServices: PluginV3StandardServiceSummary[] = [];
  let loaded = false;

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

  const importZipBtn = command(
    '导入插件包 (.zip)',
    'plugins-import-zip',
    () => {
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
    },
    false,
    true
  );

  const linkDirBtn = command('加载本地插件目录', 'plugins-link-dir', () => {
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

  function setBusy(next: boolean): void {
    busy = next;
    importZipBtn.disabled = next;
    linkDirBtn.disabled = next;
    renderHardwareBanner();
    renderSecurityBlockedBanner();
    renderStandardServices();
    renderRows();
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
      return element(
        'div',
        'settings-row plugin-row',
        settingsCopy(
          `标准服务：${svc.serviceName}`,
          '检测到多个候选提供方；切换将原子解绑旧提供方并绑定新提供方。'
        ),
        select
      );
    });
    standardServicesCard.hidden = false;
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
    securityBannerCard.hidden = false;
    securityBannerCard.replaceChildren(...rows);
  }

  function renderRows(): void {
    if (!loaded) {
      listCard.replaceChildren(element('p', 'settings-empty plugin-message', '正在读取插件列表…'));
      return;
    }

    const query = search.value.trim().toLocaleLowerCase();
    if (!items.length) {
      listCard.replaceChildren(
        element(
          'div',
          'settings-row plugin-row',
          settingsCopy('暂无已安装插件', '可导入 Plugin API v3 插件包 (.zip) 或加载本地插件目录')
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
        statusBadge(statusText, `plugin-status${st.active ? ' is-enabled' : ''}`),
        element('span', 'plugin-meta-separator', '·'),
        element('span', 'plugin-category', sourceText),
        item.sidecar ? element('span', 'plugin-category', 'L3 原生') : null
      );
      if (detailText) {
        meta.append(
          element('span', 'plugin-meta-separator', '·'),
          element('span', 'plugin-summary', detailText)
        );
      }

      const copy = element(
        'div',
        'plugin-row-copy',
        element(
          'div',
          'plugin-title',
          element('strong', 'plugin-name', name),
          version ? element('span', 'plugin-version', `v${version}`) : null
        ),
        meta
      );

      let roomSelect: HTMLElement | null = null;
      if (deviceRooms && deviceRooms.choices.length > 0 && !incompatible) {
        const select = dropdownSelect({
          label: `${name} 显示房间`,
          className: 'settings-select plugin-room-select',
          options: deviceRooms.choices.map((room) => ({ value: room.id, label: room.name })),
          value: deviceRooms.selected(item.id),
          change: (room) => deviceRooms.move(item.id, room),
        });
        select.dataset.focusKey = `${item.id}-display-room`;
        select.disabled = busy || deviceRooms.choices.length < 2;
        roomSelect = select;
      }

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

      const logsBtn = command(
        '插件日志',
        `${item.id}-logs`,
        () => openLogs(item.id, name),
        busy
      );

      const removeBtn = iconAction(
        `卸载 ${name}`,
        `${item.id}-uninstall`,
        icon('trash'),
        () => {
          if (busy) return;
          openUninstallModal(name, () => {
            setBusy(true);
            setError();
            void api
              .uninstall(item.id)
              .then(async () => {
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
        },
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

      const toggle = settingsSwitch(`启用 ${name}`, item.enabled, (next) => {
        if (busy) return;
        if (next && item.sidecar && !item.sidecar.approved) {
          // Reset checkbox visually until explicit high-risk confirmation completes.
          renderRows();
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

      const rowActions = element(
        'div',
        'plugin-row-actions',
        roomSelect,
        approveBtn,
        reloadBtn,
        logsBtn,
        removeBtn,
        toggle
      );

      const rowNode = element(
        'div',
        'settings-row plugin-list-row plugin-installed-row',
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
    hwBannerCard.hidden = false;
    hwBannerCard.replaceChildren(row);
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
      renderHardwareBanner();
      renderSecurityBlockedBanner();
      renderStandardServices();
      renderRows();
    } catch (err) {
      loaded = true;
      items = [];
      hwStatus = null;
      standardServices = [];
      setError(formatPluginActionError(err, '无法读取已安装插件列表'));
      renderHardwareBanner();
      renderSecurityBlockedBanner();
      renderStandardServices();
      renderRows();
    }
  }

  search.addEventListener('input', () => renderRows());

  const toolbar = element(
    'div',
    'plugin-toolbar',
    searchBox,
    element('div', 'plugin-actions', importZipBtn, linkDirBtn)
  );

  page.append(
    toolbar,
    errorBox,
    hwBannerCard,
    securityBannerCard,
    standardServicesCard,
    listCard
  );
  renderRows();
  void refresh();
  return page;
}
