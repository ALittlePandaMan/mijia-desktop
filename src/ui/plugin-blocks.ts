/**
 * Plugin API v3 Block Detail Renderer Engine (`src/ui/plugin-blocks.ts`).
 *
 * Strictly confined to the main-window chunk (NEVER imported by `src/widget.ts` or `src/plugin-v3.ts`).
 * - Reuses 100% of `src/ui-kit` shared device components + 5 new general composites.
 * - Shares the native `declaredPeripheralDetail` / `product-panel` visual hierarchy & CSS tokens.
 * - Performs in-place diffing by `(blockId, type)` to preserve DOM identity & keyboard focus.
 * - Honors `data-interacting="true"` / `deferDuringGesture` overwrite locks during active drag or text input.
 * - Zero explanatory hover tooltips or disabled-reason prose (per `AGENTS.md`).
 */
import './peripheral-room.css';
import './plugin-controls.css';
import '../ui-kit/composites/plugin-blocks.css';
import widgetIcons from '../../packages/plugin-sdk/widget-icons.json';
import type { BlockNode, CurvePoint } from '../../packages/plugin-sdk/index.d.ts';
import { deferDuringGesture, type Component } from '../ui-kit/component';
import {
  brightnessSurface,
  curtainSliderSurface,
  setRangeReadout,
  temperatureSurface,
} from './adjustment-surfaces';
import type { CurtainOpening } from '../ui-kit/controls/adjustment-surfaces';
import { controlHeading } from '../ui-kit/controls/control-heading';
import { dropdownSelect } from '../ui-kit/controls/dropdown';
import { inlineSwitch } from '../ui-kit/controls/inline-switch';
import { mountModeCard, type ModeOption } from '../ui-kit/controls/mode-card';
import { mountRoundPowerButton, powerCard } from '../ui-kit/controls/power-button';
import { mountRange, rangeCardShell, rangeInput } from '../ui-kit/controls/range-card';
import { segmentedButtons } from '../ui-kit/controls/segmented-tabs';
import { chartCard, type ChartCardState, type ExternalChartMount } from '../ui-kit/composites/chart-card';
import { checklistCard } from '../ui-kit/composites/checklist-card';
import { colorSwatchCard } from '../ui-kit/composites/color-swatch-card';
import { curveCard } from '../ui-kit/composites/curve-card';
import { filePickerCard } from '../ui-kit/composites/file-picker-card';
import { progressCard, statusBanner } from '../ui-kit/composites/status-banner';
import { wizardCard } from '../ui-kit/composites/wizard-modal';
import { button, element } from '../ui-kit/dom';
import { actionFooter, footerButton } from '../ui-kit/layout/action-footer';
import { settingRow } from '../ui-kit/layout/detail';
import { productHeader } from '../ui-kit/layout/product-header';
import { missingReadingText, readingSummary } from '../ui-kit/layout/readings';
import { icon, productIcon, type IconName } from '../icons';
import { pluginAssetUrl } from '../plugin-card-snapshot';

export type PluginBlockActionHandler = (
  blockId: string,
  action: string,
  value?: unknown,
  fileHandle?: PluginPickedFileHandle
) => void | Promise<void>;

export interface PluginPickedFileHandle {
  handleId: string;
  name: string;
  size: number;
  mime: string;
}

export interface PluginBlockRenderContext {
  pluginId: string;
  reloadEpoch?: number;
  hostOs?: 'windows' | 'macos' | 'linux';
  /** Enables native `.product-panel` outline icons and swatch layout. */
  productPanel?: boolean;
  onAction: PluginBlockActionHandler;
  /** Host-mediated scoped file picker for `file-picker` blocks (returns null on user cancel). */
  onPickFile?: (
    accept: readonly string[],
    maxBytes: number
  ) => Promise<PluginPickedFileHandle | null>;
  /** Optional hook allowing callers to mount ECharts lazily into `chart` blocks. */
  mountChart?: ExternalChartMount;
}

interface MountedBlock {
  type: BlockNode['type'];
  component: Component<BlockNode>;
  lastNode: BlockNode;
}

const allowedOptionIcons = new Set<string>(widgetIcons);

function systemMark(mac: boolean): SVGSVGElement {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  const path = document.createElementNS(svg.namespaceURI, 'path');
  svg.setAttribute('viewBox', mac ? '0 0 16 16' : '0 0 24 24');
  svg.setAttribute('class', 'icon peripheral-system-mark');
  svg.setAttribute('aria-hidden', 'true');
  path.setAttribute('fill', 'currentColor');
  path.setAttribute(
    'd',
    mac
      ? 'M11.182.008C11.148-.03 9.923.023 8.857 1.18c-1.066 1.156-.902 2.482-.878 2.516s1.52.087 2.475-1.258.762-2.391.728-2.43m3.314 11.733c-.048-.096-2.325-1.234-2.113-3.422s1.675-2.789 1.698-2.854-.597-.79-1.254-1.157a3.7 3.7 0 0 0-1.563-.434c-.108-.003-.483-.095-1.254.116-.508.139-1.653.589-1.968.607-.316.018-1.256-.522-2.267-.665-.647-.125-1.333.131-1.824.328-.49.196-1.422.754-2.074 2.237-.652 1.482-.311 3.83-.067 4.56s.625 1.924 1.273 2.796c.576.984 1.34 1.667 1.659 1.899s1.219.386 1.843.067c.502-.308 1.408-.485 1.766-.472.357.013 1.061.154 1.782.539.571.197 1.111.115 1.652-.105.541-.221 1.324-1.059 2.238-2.758q.52-1.185.473-1.282'
      : 'M1 1h10v10H1zm12 0h10v10H13zM1 13h10v10H1zm12 0h10v10H13z'
  );
  svg.append(path);
  return svg;
}

/** Resolves a validated plugin widget icon glyph using the host's native icon set. */
export function resolvePluginIcon(
  name: string | undefined,
  product = false
): Node | undefined {
  if (!name) return undefined;
  if (name === 'windows' || name === 'macos') return systemMark(name === 'macos');
  if (name === 'plus' || name === 'minus') {
    return element('span', 'peripheral-stage-number', icon(name));
  }
  if (/^digit:\d+$/.test(name)) {
    return element('span', 'peripheral-stage-number', name.slice('digit:'.length));
  }
  if (/^rate-bars:[1-4]$/.test(name)) {
    const strength = Number(name.slice('rate-bars:'.length));
    const bars = element('span', 'peripheral-rate-bars');
    bars.setAttribute('aria-hidden', 'true');
    for (let index = 0; index < 4; index++) {
      bars.append(element('i', index < strength ? 'active' : ''));
    }
    return bars;
  }
  if (!allowedOptionIcons.has(name)) return undefined;
  const glyph = name as IconName;
  return product ? productIcon(glyph) : icon(glyph);
}

function detectHostOs(): 'windows' | 'macos' | 'linux' {
  if (typeof navigator === 'undefined') return 'windows';
  if (/mac/i.test(navigator.platform)) return 'macos';
  if (/linux/i.test(navigator.platform)) return 'linux';
  return 'windows';
}

function formatNumeric(value: number | null, unit?: string, decimals?: number): string {
  if (value === null || !Number.isFinite(value)) return missingReadingText;
  const text =
    decimals !== undefined
      ? value.toFixed(Math.max(0, Math.min(6, Math.trunc(decimals))))
      : Number.isInteger(value)
        ? String(value)
        : value.toFixed(1).replace(/\.?0+$/, '');
  const trimmedUnit = unit?.trim();
  if (!trimmedUnit) return text;
  if (trimmedUnit === '%' || trimmedUnit === '°C') return `${text}${trimmedUnit}`;
  return `${text} ${trimmedUnit}`;
}

/** Applies `deviceSurfaces` structural classes onto dynamically mounted blocks. */
function markSurfaceElement(el: HTMLElement): void {
  if (el.classList.contains('native-card')) {
    el.classList.add('device-control-unit');
  }
  for (const card of el.querySelectorAll<HTMLElement>('.native-card')) {
    card.classList.add('device-control-unit');
  }
  for (const opt of el.querySelectorAll<HTMLElement>('.air-choice')) {
    opt.classList.add('device-option');
  }
  for (const row of el.querySelectorAll<HTMLElement>('.device-setting-row')) {
    if (!row.dataset.surfaceRow) row.dataset.surfaceRow = 'text';
  }
}

function mountHeaderBlock(
  initial: Extract<BlockNode, { type: 'header' }>,
  ctx: PluginBlockRenderContext
): Component<BlockNode> {
  const art = element('span', 'device-artwork peripheral-artwork');
  art.setAttribute('aria-hidden', 'true');
  const hostOs = ctx.hostOs ?? detectHostOs();
  let lastArtKey = '';

  const root = productHeader(art, initial.title, 'plugin-block-header');
  const titleEl = root.querySelector('h1')!;
  const metaRow = element('div', 'plugin-header-meta');
  const badgeEl = element('span', 'plugin-header-badge');
  const subEl = element('span', 'plugin-header-subtitle');
  metaRow.append(badgeEl, subEl);
  root.append(metaRow);

  const update = (node: BlockNode) => {
    if (node.type !== 'header') return;
    titleEl.textContent = node.title;
    const artKey = node.artwork ? `${ctx.pluginId}:${node.artwork}:${ctx.reloadEpoch ?? 0}` : '';
    if (artKey !== lastArtKey) {
      lastArtKey = artKey;
      art.classList.remove('has-product');
      art.replaceChildren(icon('device'));
      if (node.artwork) {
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
          img.src = pluginAssetUrl(ctx.pluginId, node.artwork, ctx.reloadEpoch ?? 0, hostOs);
          art.classList.add('has-product');
          art.replaceChildren(img);
        } catch {
          // Keep default device glyph fallback.
        }
      }
    }
    badgeEl.textContent = node.badge ?? '';
    badgeEl.hidden = !node.badge;
    subEl.textContent = node.subtitle ?? '';
    subEl.hidden = !node.subtitle;
    metaRow.hidden = !node.badge && !node.subtitle;
  };

  update(initial);
  return { root, update };
}

function mountSectionBlock(
  initial: Extract<BlockNode, { type: 'section' }>
): Component<BlockNode> {
  const root = element('h3', 'device-section-title', initial.title);
  return {
    root,
    update(node) {
      if (node.type !== 'section') return;
      if (root.textContent !== node.title) root.textContent = node.title;
    },
  };
}

function mountPowerBlock(
  initial: Extract<BlockNode, { type: 'power-card' }>,
  ctx: PluginBlockRenderContext
): Component<BlockNode> {
  let current = initial;
  const btnComp = mountRoundPowerButton({
    label: initial.label,
    graphic: icon('power'),
    on: initial.on,
    pressed: initial.on,
    press: initial.disabled
      ? undefined
      : () => {
          const act = current.action ?? current.prop ?? 'toggle';
          void ctx.onAction(current.blockId, act, !current.on);
        },
  });
  const root = powerCard(initial.label, btnComp.root);
  const captionEl = root.querySelector('.detail-power-label')!;

  const update = (node: BlockNode) => {
    if (node.type !== 'power-card') return;
    current = node;
    captionEl.textContent = node.label;
    btnComp.update({
      label: node.label,
      graphic: icon('power'),
      on: node.on,
      pressed: node.on,
      press: node.disabled
        ? undefined
        : () => {
            const act = current.action ?? current.prop ?? 'toggle';
            void ctx.onAction(current.blockId, act, !current.on);
          },
    });
  };
  return { root, update };
}

function mountSwitchesBlock(
  initial: Extract<BlockNode, { type: 'switches' }>,
  ctx: PluginBlockRenderContext
): Component<BlockNode> {
  const heading = controlHeading(initial.title ?? '', { tag: 'h3' });
  const root = element('section', 'native-card peripheral-switch-card plugin-switches-card');
  const rowMap = new Map<
    string,
    {
      row: HTMLElement;
      labelEl: HTMLElement;
      toggle: ReturnType<typeof inlineSwitch>;
      item: Extract<BlockNode, { type: 'switches' }>['items'][number];
    }
  >();

  const update = (node: BlockNode) => {
    if (node.type !== 'switches') return;
    const hasTitle = Boolean(node.title);
    heading.setTitle(node.title ?? '');
    root.classList.toggle('plugin-switches-titled', hasTitle);
    const seen = new Set<string>();
    const ordered: HTMLElement[] = [];
    if (hasTitle) ordered.push(heading.root);

    for (const item of node.items) {
      seen.add(item.id);
      let entry = rowMap.get(item.id);
      if (!entry) {
        const toggle = inlineSwitch({
          label: item.label,
          checked: item.checked,
          blocked: !!item.disabled,
          focusKey: `plugin-switch-${node.blockId}-${item.id}`,
          change: (checked) => {
            const cur = rowMap.get(item.id)?.item ?? item;
            const act = cur.action ?? cur.prop ?? cur.id;
            void ctx.onAction(node.blockId, act, checked);
          },
        });
        const row = settingRow(item.label, toggle.root, 'peripheral-setting-row');
        row.dataset.surfaceRow = 'text';
        const labelEl = row.querySelector<HTMLElement>('span')!;
        entry = { row, labelEl, toggle, item };
        rowMap.set(item.id, entry);
      } else {
        entry.item = item;
        entry.labelEl.textContent = item.label;
        entry.toggle.update({
          label: item.label,
          checked: item.checked,
          blocked: !!item.disabled,
          focusKey: `plugin-switch-${node.blockId}-${item.id}`,
          change: (checked) => {
            const cur = rowMap.get(item.id)?.item ?? item;
            const act = cur.action ?? cur.prop ?? cur.id;
            void ctx.onAction(node.blockId, act, checked);
          },
        });
      }
      ordered.push(entry.row);
    }

    if (!hasTitle && heading.root.parentElement === root) {
      heading.root.remove();
    }
    for (const [id, entry] of rowMap) {
      if (!seen.has(id)) {
        entry.row.remove();
        rowMap.delete(id);
      }
    }
    ordered.forEach((el, idx) => {
      if (root.children[idx] !== el) {
        root.insertBefore(el, root.children[idx] ?? null);
      }
    });
  };

  update(initial);
  return { root, update };
}

function mountModeBlock(
  initial: Extract<BlockNode, { type: 'mode-card' }>,
  ctx: PluginBlockRenderContext
): Component<BlockNode> {
  let current = initial;
  const toState = (node: Extract<BlockNode, { type: 'mode-card' }>) => {
    const isSegments = node.variant === 'segments';
    const options: ModeOption[] = node.options.map((opt) => ({
      label: opt.label,
      graphic: isSegments ? undefined : resolvePluginIcon(opt.icon, !!ctx.productPanel),
      selected: JSON.stringify(node.selected) === JSON.stringify(opt.value),
      focusKey: `plugin-mode-${node.blockId}-${String(opt.value)}`,
      decorate: (btn) => btn.classList.add('device-option'),
      press:
        node.disabled || opt.disabled
          ? undefined
          : () => {
              const act = current.action ?? current.prop ?? 'select';
              void ctx.onAction(current.blockId, act, opt.value);
            },
    }));
    return {
      current: node.subtitle !== undefined ? node.subtitle : undefined,
      options,
    };
  };

  const comp = mountModeCard(initial.title, toState(initial));
  const titleNode = comp.root.querySelector<HTMLElement>('.air-choices-title');
  const headingNode = comp.root.querySelector<HTMLElement>('.control-heading');
  let headerToggle: ReturnType<typeof inlineSwitch> | undefined;

  const syncDecoration = (node: Extract<BlockNode, { type: 'mode-card' }>) => {
    const isSegments = node.variant === 'segments';
    comp.root.classList.toggle('peripheral-options', isSegments);
    comp.root.classList.toggle('product-segments', isSegments);
    comp.root.classList.toggle('product-six-choices', node.options.length === 6);

    if (headingNode) {
      const sw = node.headerSwitch;
      headingNode.classList.toggle('plugin-header-switch', Boolean(sw));
      if (sw) {
        const swState = {
          label: sw.label,
          checked: sw.checked,
          blocked: !!sw.disabled,
          focusKey: `plugin-mode-switch-${node.blockId}-${sw.id}`,
          change: (checked: boolean) => {
            const latestSw = current.headerSwitch ?? sw;
            void ctx.onAction(current.blockId, latestSw.action, checked);
          },
        };
        if (!headerToggle) {
          headerToggle = inlineSwitch(swState);
          headingNode.append(headerToggle.root);
        } else {
          headerToggle.update(swState);
          if (headerToggle.root.parentElement !== headingNode) {
            headingNode.append(headerToggle.root);
          }
        }
      } else if (headerToggle) {
        headerToggle.root.remove();
        headerToggle = undefined;
      }
    }
    markSurfaceElement(comp.root);
  };

  syncDecoration(initial);

  return {
    root: comp.root,
    update(node) {
      if (node.type !== 'mode-card') return;
      current = node;
      if (titleNode) titleNode.textContent = node.title;
      comp.update(toState(node));
      syncDecoration(node);
    },
  };
}

function mountSegmentedBlock(
  initial: Extract<BlockNode, { type: 'segmented' }>,
  ctx: PluginBlockRenderContext
): Component<BlockNode> {
  const heading = controlHeading(initial.title ?? '', { tag: 'h3' });
  const root = element('section', 'native-card plugin-block-card plugin-segmented-card', heading.root);
  let optionSig = '';
  let tabsComp: ReturnType<typeof segmentedButtons<string>> | undefined;

  const update = (node: BlockNode) => {
    if (node.type !== 'segmented') return;
    heading.setTitle(node.title ?? '');
    heading.root.hidden = !node.title;
    const nextSig = JSON.stringify(node.options);
    const state = {
      value: node.selected,
      disabled: !!node.disabled,
      select: (value: string) => {
        const act = node.action ?? node.prop ?? 'select';
        void ctx.onAction(node.blockId, act, value);
      },
    };
    if (!tabsComp || optionSig !== nextSig) {
      optionSig = nextSig;
      tabsComp?.root.remove();
      tabsComp = segmentedButtons(
        node.options.map((opt) => ({
          value: opt.value,
          label: opt.label,
          focusKey: `plugin-seg-${node.blockId}-${opt.value}`,
        })),
        {
          label: node.title ?? node.blockId,
          className: 'plugin-segmented-group',
          buttonClass: 'plugin-segmented-tab',
          role: 'tabs',
        },
        state
      );
      root.append(tabsComp.root);
    } else {
      tabsComp.update(state);
    }
  };

  update(initial);
  return { root, update };
}

function mountContinuousRangeBlock(
  initial: Extract<BlockNode, { type: 'slider' | 'brightness' | 'color-temp' | 'curtain' }>,
  ctx: PluginBlockRenderContext
): Component<BlockNode> {
  let current = initial;
  const shellClass =
    initial.type === 'brightness'
      ? 'native-slider-card device-slider-card peripheral-range plugin-range-card plugin-range-brightness'
      : `native-slider-card device-slider-card peripheral-range plugin-range-card plugin-range-${initial.type}`;
  const { heading, root } = rangeCardShell(shellClass, initial.title, {
    tag: 'h3',
    className: 'native-slider-heading',
  });
  const isDiscrete = (n: typeof current): boolean => n.type === 'slider' && Boolean(n.discrete);
  const input = rangeInput(
    initial.type === 'brightness'
      ? ''
      : initial.type === 'color-temp'
        ? 'native-slider color-temp-slider'
        : isDiscrete(initial)
          ? 'native-slider native-discrete-slider'
          : 'native-slider',
    initial.title,
    `plugin-range-${initial.blockId}`
  );

  let trackWrap: HTMLElement;
  if (initial.type === 'brightness') {
    trackWrap = brightnessSurface(input, 'white');
  } else if (initial.type === 'curtain') {
    const openingMap: Record<'left' | 'right' | 'double', CurtainOpening> = {
      left: 'single-left',
      right: 'single-right',
      double: 'double',
    };
    trackWrap = curtainSliderSurface(
      input,
      () => !current.disabled,
      openingMap[initial.opening]
    );
  } else {
    trackWrap = element('div', 'native-slider-track', input);
  }
  root.append(trackWrap);

  let footerRow: HTMLElement | undefined;
  let footerToggle: ReturnType<typeof inlineSwitch> | undefined;
  let footerLabelEl: HTMLElement | undefined;

  const syncFooterSwitch = (n: typeof current) => {
    const sw = n.type === 'slider' ? n.footerSwitch : undefined;
    root.classList.toggle('peripheral-sleep-card', Boolean(sw));
    if (!sw) {
      footerRow?.remove();
      footerRow = undefined;
      footerToggle = undefined;
      footerLabelEl = undefined;
      return;
    }
    const toggleState = {
      label: sw.label,
      checked: sw.checked,
      blocked: !!sw.disabled,
      focusKey: `plugin-slider-switch-${n.blockId}-${sw.id}`,
      change: (checked: boolean) => {
        const latestSw = current.type === 'slider' ? current.footerSwitch ?? sw : sw;
        const act = latestSw.action ?? latestSw.prop ?? latestSw.id;
        void ctx.onAction(current.blockId, act, checked);
      },
    };
    if (!footerToggle || !footerRow) {
      footerToggle = inlineSwitch(toggleState);
      footerRow = settingRow(sw.label, footerToggle.root, 'peripheral-setting-row');
      footerRow.dataset.surfaceRow = 'text';
      footerLabelEl = footerRow.querySelector<HTMLElement>('span') ?? undefined;
      root.append(footerRow);
    } else {
      if (footerLabelEl) footerLabelEl.textContent = sw.label;
      footerToggle.update(toggleState);
      if (footerRow.parentElement !== root) root.append(footerRow);
    }
  };
  syncFooterSwitch(initial);

  const unitOf = (n: typeof current): string | undefined => {
    if (n.type === 'slider') return n.unit;
    if (n.type === 'brightness' || n.type === 'curtain') return '%';
    return 'K';
  };
  const decimalsOf = (n: typeof current): number | undefined =>
    n.type === 'slider' ? n.decimals : 0;
  const boundsOf = (n: typeof current): readonly [number, number, number] =>
    n.type === 'curtain' ? [0, 100, 1] : [n.min, n.max, n.step > 0 ? n.step : 1];

  const formatSliderValue = (n: typeof current, val: number | null): string => {
    if (val === null || !Number.isFinite(val)) return missingReadingText;
    if (n.type === 'slider' && Array.isArray(n.valueLabels) && n.valueLabels.length > 0) {
      const idx = Math.round((val - n.min) / (n.step > 0 ? n.step : 1));
      if (idx >= 0 && idx < n.valueLabels.length) {
        return n.valueLabels[idx];
      }
    }
    return formatNumeric(val, unitOf(n), decimalsOf(n));
  };

  const paint = (el: HTMLInputElement, preview: boolean) => {
    const [min, max] = boundsOf(current);
    const val = preview ? el.valueAsNumber : current.value;
    const pct =
      val !== null && Number.isFinite(val) && max > min
        ? Math.max(0, Math.min(100, ((val - min) / (max - min)) * 100))
        : 0;
    const fill = val === null ? '0%' : `${pct}%`;
    el.style.setProperty('--fill', fill);
    trackWrap.style.setProperty('--fill', fill);
    if (current.type === 'curtain') {
      trackWrap.style.setProperty('--curtain-progress', fill);
    }
    const text = formatSliderValue(current, val);
    heading.setValue(text);
    setRangeReadout(el, val === null ? undefined : text);
  };

  const rangeComp = mountRange(root, input, {
    bounds: boundsOf(initial),
    position: initial.value ?? undefined,
    blocked: !!initial.disabled || initial.value === null,
    paint,
    commit: (val) => {
      const act = current.action ?? current.prop ?? 'set';
      void ctx.onAction(current.blockId, act, val);
    },
  });

  return {
    root,
    update(node) {
      if (node.type !== current.type) return;
      current = node as typeof current;
      heading.setTitle(current.title);
      input.setAttribute('aria-label', current.title);
      if (current.type === 'slider') {
        input.classList.toggle('native-discrete-slider', Boolean(current.discrete));
      }
      syncFooterSwitch(current);
      if (current.type === 'curtain') {
        const openingMap: Record<'left' | 'right' | 'double', CurtainOpening> = {
          left: 'single-left',
          right: 'single-right',
          double: 'double',
        };
        trackWrap.dataset.curtainOpening = openingMap[current.opening];
      }
      rangeComp.update({
        bounds: boundsOf(current),
        position: current.value ?? undefined,
        blocked: !!current.disabled || current.value === null,
        paint,
        commit: (val) => {
          const act = current.action ?? current.prop ?? 'set';
          void ctx.onAction(current.blockId, act, val);
        },
      });
    },
    destroy() {
      rangeComp.destroy();
    },
  };
}

function mountStepperBlock(
  initial: Extract<BlockNode, { type: 'stepper' }>,
  ctx: PluginBlockRenderContext
): Component<BlockNode> {
  let current = initial;
  const { heading, root } = rangeCardShell(
    'air-temperature-card peripheral-dpi plugin-stepper-card',
    initial.title,
    { tag: 'h3', className: 'air-temperature-heading' }
  );
  const slider = rangeInput('', initial.title, `plugin-stepper-${initial.blockId}`);
  const output = element('span');
  const surface = temperatureSurface(
    slider,
    output,
    (dir) => {
      if (current.disabled || current.value === null) return;
      const step = current.step > 0 ? current.step : 1;
      const next = Math.max(current.min, Math.min(current.max, current.value + dir * step));
      if (next !== current.value) {
        const act = current.action ?? current.prop ?? 'step';
        void ctx.onAction(current.blockId, act, next);
      }
    },
    [`降低 ${initial.title}`, `提高 ${initial.title}`]
  );
  const outputTrack = output.parentElement;
  root.append(surface.root);

  const paint = (el: HTMLInputElement, preview: boolean) => {
    const val = preview ? el.valueAsNumber : current.value;
    const pct =
      val !== null && Number.isFinite(val) && current.max > current.min
        ? Math.max(0, Math.min(100, ((val - current.min) / (current.max - current.min)) * 100))
        : 0;
    surface.setFill(pct);
    const text = formatNumeric(val, current.unit, current.decimals);
    heading.setValue(text);
    if (val !== null && Number.isFinite(val)) {
      if (!output.parentElement && outputTrack) outputTrack.append(output);
      output.textContent = text;
    } else {
      output.remove();
    }
    setRangeReadout(el, val === null ? undefined : text);
    const blocked = !!current.disabled || current.value === null;
    surface.buttons[0].disabled = blocked || (current.value !== null && current.value <= current.min);
    surface.buttons[1].disabled = blocked || (current.value !== null && current.value >= current.max);
  };

  const rangeComp = mountRange(root, slider, {
    bounds: [initial.min, initial.max, initial.step > 0 ? initial.step : 1],
    position: initial.value ?? undefined,
    blocked: !!initial.disabled || initial.value === null,
    paint,
    commit: (val) => {
      const act = current.action ?? current.prop ?? 'step';
      void ctx.onAction(current.blockId, act, val);
    },
  });

  return {
    root,
    update(node) {
      if (node.type !== 'stepper') return;
      current = node;
      heading.setTitle(node.title);
      rangeComp.update({
        bounds: [node.min, node.max, node.step > 0 ? node.step : 1],
        position: node.value ?? undefined,
        blocked: !!node.disabled || node.value === null,
        paint,
        commit: (val) => {
          const act = current.action ?? current.prop ?? 'step';
          void ctx.onAction(current.blockId, act, val);
        },
      });
    },
    destroy() {
      rangeComp.destroy();
    },
  };
}

export function resolveCurveYStep(yMin: number, yMax: number, yStep?: number): number {
  if (typeof yStep === 'number' && Number.isFinite(yStep) && yStep > 0) {
    return yStep;
  }
  const span = Math.abs(yMax - yMin);
  if (span <= 200) return 1;
  if (span <= 1000) return 5;
  return Math.max(1, Math.round(span / 54 / 50) * 50 || 50);
}

function mountCurveBlock(
  initial: Extract<BlockNode, { type: 'curve' }>,
  ctx: PluginBlockRenderContext
): Component<BlockNode> {
  let current = initial;
  const toSpec = (node: Extract<BlockNode, { type: 'curve' }>) => {
    const step = resolveCurveYStep(node.yMin, node.yMax, node.yStep);
    return {
      id: node.blockId,
      label: node.title,
      unit: node.yLabel,
      axis: {
        x: node.points.map((p) => p.x),
        xUnit: node.xLabel,
        y: { min: node.yMin, max: node.yMax, step },
        monotonic: 'increasing' as const,
      },
    };
  };
  const toState = (node: Extract<BlockNode, { type: 'curve' }>) => ({
    points: node.points.map((p) => p.y),
    blocked: !!node.disabled,
    maximum: node.yMax,
    commit: (ys: number[]) => {
      const updated: CurvePoint[] = current.points.map((p, idx) => ({
        x: p.x,
        y: ys[idx] ?? p.y,
      }));
      const act = current.action ?? 'setCurve';
      void ctx.onAction(current.blockId, act, updated);
    },
  });

  let comp = curveCard(toSpec(initial), toState(initial));
  const wrapper = element('div', 'plugin-curve-host', comp.root);
  markSurfaceElement(wrapper);
  let shapeKey = JSON.stringify([
    initial.title,
    initial.points.map((p) => p.x),
    initial.yMin,
    initial.yMax,
    initial.yStep ?? null,
  ]);

  return {
    root: wrapper,
    update(node) {
      if (node.type !== 'curve') return;
      current = node;
      const nextShape = JSON.stringify([
        node.title,
        node.points.map((p) => p.x),
        node.yMin,
        node.yMax,
        node.yStep ?? null,
      ]);
      if (nextShape !== shapeKey) {
        if (wrapper.querySelector('[data-interacting="true"]')) return;
        shapeKey = nextShape;
        comp.destroy?.();
        comp = curveCard(toSpec(node), toState(node));
        wrapper.replaceChildren(comp.root);
        markSurfaceElement(wrapper);
      } else {
        comp.update(toState(node));
      }
    },
    destroy() {
      comp.destroy?.();
    },
  };
}

function mountColorBlock(
  initial: Extract<BlockNode, { type: 'color' }>,
  ctx: PluginBlockRenderContext
): Component<BlockNode> {
  let current = initial;
  const host = element('div', 'plugin-color-host');
  let comp: ReturnType<typeof colorSwatchCard> | undefined;
  let presetsRow: HTMLElement | undefined;
  let shapeKey = '';

  const colorListOf = (node: Extract<BlockNode, { type: 'color' }>): string[] => {
    if (Array.isArray(node.colors)) return node.colors.filter((c) => typeof c === 'string');
    return typeof node.hex === 'string' && node.hex ? [node.hex] : [];
  };

  const isPaletteNode = (node: Extract<BlockNode, { type: 'color' }>): boolean =>
    Array.isArray(node.colors);

  const shapeOf = (node: Extract<BlockNode, { type: 'color' }>): string =>
    JSON.stringify([
      node.title,
      isPaletteNode(node),
      colorListOf(node).length,
      node.minColors ?? null,
      node.maxColors ?? null,
      !!ctx.productPanel,
    ]);

  const toState = (node: Extract<BlockNode, { type: 'color' }>) => ({
    colors: colorListOf(node),
    blocked: !!node.disabled,
    commit: (nextColors: string[]) => {
      const act = current.action ?? current.prop ?? (isPaletteNode(current) ? 'setColors' : 'setColor');
      void ctx.onAction(current.blockId, act, isPaletteNode(current) ? nextColors : nextColors[0]);
    },
  });

  const syncPresets = (node: Extract<BlockNode, { type: 'color' }>) => {
    if (!comp) return;
    if (!node.presets?.length) {
      presetsRow?.remove();
      presetsRow = undefined;
      return;
    }
    if (!presetsRow) {
      presetsRow = element('div', 'plugin-color-presets');
      comp.root.append(presetsRow);
    } else if (presetsRow.parentElement !== comp.root) {
      comp.root.append(presetsRow);
    }
    const activeHex = colorListOf(node)[0]?.toLowerCase();
    presetsRow.replaceChildren(
      ...node.presets.map((hex) => {
        const swatch = button('', 'plugin-color-preset', () => {
          if (current.disabled) return;
          const act = current.action ?? current.prop ?? 'setColor';
          void ctx.onAction(
            current.blockId,
            act,
            isPaletteNode(current) ? [hex, ...colorListOf(current).slice(1)] : hex
          );
        });
        swatch.style.backgroundColor = hex;
        swatch.disabled = !!node.disabled;
        swatch.setAttribute('aria-label', `${node.title} ${hex}`);
        swatch.classList.toggle('is-selected', Boolean(activeHex && activeHex === hex.toLowerCase()));
        return swatch;
      })
    );
  };

  const mountInner = (node: Extract<BlockNode, { type: 'color' }>) => {
    comp?.destroy?.();
    presetsRow = undefined;
    const palette = isPaletteNode(node)
      ? {
          minColors: node.minColors ?? 1,
          maxColors: node.maxColors ?? Math.max(1, colorListOf(node).length),
        }
      : undefined;
    comp = colorSwatchCard(
      {
        id: node.blockId,
        label: node.title,
        palette,
        product: !!ctx.productPanel,
        icon: (glyph) => icon(glyph),
      },
      toState(node)
    );
    host.replaceChildren(comp.root);
    syncPresets(node);
    markSurfaceElement(host);
  };

  const update = (node: BlockNode) => {
    if (node.type !== 'color') return;
    current = node;
    const nextShape = shapeOf(node);
    if (!comp || nextShape !== shapeKey) {
      if (comp && host.querySelector('[data-interacting="true"]')) return;
      shapeKey = nextShape;
      mountInner(node);
    } else {
      comp.update(toState(node));
      syncPresets(node);
    }
  };

  update(initial);
  return {
    root: host,
    update,
    destroy() {
      comp?.destroy?.();
    },
  };
}

function mountReadingsBlock(initial: Extract<BlockNode, { type: 'readings' }>): Component<BlockNode> {
  const host = element('div', 'plugin-readings-host');
  const paint = (node: Extract<BlockNode, { type: 'readings' }>) => {
    const heading = controlHeading(node.title ?? '实时读数', { tag: 'h3' });
    const card = readingSummary(
      heading.root,
      node.items.map((item) => ({
        label: item.label,
        value: item.value === missingReadingText || item.value === '' ? null : item.value,
        unit: item.unit,
      }))
    );
    // Cap columns to 3 so 4+ readings wrap cleanly without horizontal clipping.
    const grid = card.querySelector<HTMLElement>('.reading-summary-grid');
    if (grid) {
      grid.style.setProperty('--reading-columns', String(Math.max(1, Math.min(3, node.items.length))));
    }
    host.replaceChildren(card);
    markSurfaceElement(host);
  };
  paint(initial);
  return {
    root: host,
    update(node) {
      if (node.type !== 'readings') return;
      paint(node);
    },
  };
}

function mountDropdownBlock(
  initial: Extract<BlockNode, { type: 'dropdown' }>,
  ctx: PluginBlockRenderContext
): Component<BlockNode> {
  const heading = controlHeading(initial.title, { tag: 'h3' });
  const root = element('section', 'native-card plugin-block-card plugin-dropdown-card', heading.root);
  let selectBtn: HTMLButtonElement | undefined;
  let optionSig = '';

  const update = (node: BlockNode) => {
    if (node.type !== 'dropdown') return;
    heading.setTitle(node.title);
    const nextSig = JSON.stringify(node.options);
    if (!selectBtn || nextSig !== optionSig) {
      optionSig = nextSig;
      selectBtn?.remove();
      selectBtn = dropdownSelect(
        {
          label: node.title,
          value: node.selected ?? undefined,
          options: node.options.map((o) => ({ value: o.value, label: o.label })),
          change: (val) => {
            const act = node.action ?? node.prop ?? 'select';
            void ctx.onAction(node.blockId, act, val);
          },
        },
        icon('chevron', 'dropdown-chevron dropdown-chevron-original')
      );
      selectBtn.dataset.focusKey = `plugin-dropdown-${node.blockId}`;
      root.append(selectBtn);
    } else if (selectBtn.getAttribute('aria-expanded') !== 'true') {
      selectBtn.value = node.selected ?? '';
    }
    selectBtn.disabled = !!node.disabled;
  };

  update(initial);
  return { root, update };
}

function mountInputBlock(
  initial: Extract<BlockNode, { type: 'input' }>,
  ctx: PluginBlockRenderContext
): Component<BlockNode> {
  let current = initial;
  const heading = controlHeading(initial.title, { tag: 'h3' });
  const input = element('input', 'plugin-text-input');
  input.dataset.focusKey = `plugin-input-${initial.blockId}`;
  const root = element('section', 'native-card plugin-block-card plugin-input-card', heading.root, input);

  const pending = deferDuringGesture((node: Extract<BlockNode, { type: 'input' }>) => {
    current = node;
    heading.setTitle(node.title);
    input.type = node.inputKind;
    input.placeholder = node.placeholder ?? '';
    input.value = node.value;
    input.disabled = !!node.disabled;
    input.setAttribute('aria-label', node.title);
  });

  input.addEventListener('focus', () => {
    root.dataset.interacting = 'true';
    pending.begin();
  });
  input.addEventListener('blur', () => {
    delete root.dataset.interacting;
    pending.end();
  });
  input.addEventListener('change', () => {
    const act = current.action ?? current.prop ?? 'input';
    const val = current.inputKind === 'number' ? input.valueAsNumber : input.value;
    void ctx.onAction(current.blockId, act, val);
  });

  pending.update(initial);
  return {
    root,
    update(node) {
      if (node.type !== 'input') return;
      pending.update(node);
    },
  };
}

function mountActionFooterBlock(
  initial: Extract<BlockNode, { type: 'action-footer' }>,
  ctx: PluginBlockRenderContext
): Component<BlockNode> {
  let current = initial;
  const primary = footerButton(
    initial.primary.label,
    () => {
      if (!primary.disabled) void ctx.onAction(current.blockId, current.primary.action);
    },
    'primary'
  );
  const secondary = footerButton(
    initial.secondary?.label ?? '',
    () => {
      if (!secondary.disabled && current.secondary) {
        void ctx.onAction(current.blockId, current.secondary.action);
      }
    },
    'secondary'
  );
  const root = actionFooter('plugin-block-footer', secondary, primary);

  const update = (node: BlockNode) => {
    if (node.type !== 'action-footer') return;
    current = node;
    primary.textContent = node.primary.label;
    primary.disabled = !!node.primary.disabled;
    if (node.secondary) {
      secondary.hidden = false;
      secondary.textContent = node.secondary.label;
      secondary.disabled = !!node.secondary.disabled;
    } else {
      secondary.hidden = true;
    }
  };
  update(initial);
  return { root, update };
}

function mountBlock(node: BlockNode, ctx: PluginBlockRenderContext): Component<BlockNode> {
  switch (node.type) {
    case 'header':
      return mountHeaderBlock(node, ctx);
    case 'section':
      return mountSectionBlock(node);
    case 'power-card':
      return mountPowerBlock(node, ctx);
    case 'switches':
      return mountSwitchesBlock(node, ctx);
    case 'mode-card':
      return mountModeBlock(node, ctx);
    case 'segmented':
      return mountSegmentedBlock(node, ctx);
    case 'slider':
    case 'brightness':
    case 'color-temp':
    case 'curtain':
      return mountContinuousRangeBlock(node, ctx);
    case 'stepper':
      return mountStepperBlock(node, ctx);
    case 'curve':
      return mountCurveBlock(node, ctx);
    case 'color':
      return mountColorBlock(node, ctx);
    case 'readings':
      return mountReadingsBlock(node);
    case 'dropdown':
      return mountDropdownBlock(node, ctx);
    case 'input':
      return mountInputBlock(node, ctx);
    case 'action-footer':
      return mountActionFooterBlock(node, ctx);
    case 'chart': {
      const toChart = (n: Extract<BlockNode, { type: 'chart' }>): ChartCardState => ({
        title: n.title,
        chartKind: n.chartKind,
        unit: n.unit,
        xLabels: n.xLabels,
        series: n.series,
      });
      const comp = chartCard(toChart(node), ctx.mountChart);
      return {
        root: comp.root,
        update(next) {
          if (next.type === 'chart') comp.update(toChart(next));
        },
        destroy: () => comp.destroy?.(),
      };
    }
    case 'wizard': {
      const toWizard = (n: Extract<BlockNode, { type: 'wizard' }>) => ({
        title: n.title,
        stepIndex: n.stepIndex,
        steps: n.steps,
        qrPayload: n.qrPayload,
        canBack: n.canBack,
        canNext: n.canNext,
        nextLabel: n.nextLabel,
        onAction: (direction: 'back' | 'next', stepId: string) => {
          void ctx.onAction(n.blockId, n.action ?? 'wizardStep', { direction, stepId });
        },
      });
      const comp = wizardCard(toWizard(node));
      return {
        root: comp.root,
        update(next) {
          if (next.type === 'wizard') comp.update(toWizard(next));
        },
      };
    }
    case 'checklist': {
      const toChecklist = (n: Extract<BlockNode, { type: 'checklist' }>) => ({
        blockId: n.blockId,
        title: n.title,
        searchable: n.searchable,
        items: n.items,
        submitLabel: n.submitLabel,
        onToggle: (itemId: string, checked: boolean, selectedIds: string[]) => {
          if (!n.submitLabel) {
            void ctx.onAction(n.blockId, n.action ?? 'toggleItem', { itemId, checked, selectedIds });
          }
        },
        onSubmit: n.submitLabel
          ? (selectedIds: string[]) => {
              void ctx.onAction(n.blockId, n.action ?? 'submitChecklist', { selectedIds });
            }
          : undefined,
      });
      const comp = checklistCard(toChecklist(node));
      return {
        root: comp.root,
        update(next) {
          if (next.type === 'checklist') comp.update(toChecklist(next));
        },
      };
    }
    case 'file-picker': {
      let current = node;
      let picking = false;
      const toPicker = (n: Extract<BlockNode, { type: 'file-picker' }>) => ({
        title: n.title,
        description: n.description,
        accept: n.accept,
        maxBytes: n.maxBytes,
        selectedName: n.selectedName,
        disabled: picking,
        onPick: () => {
          if (picking) return;
          if (!ctx.onPickFile) {
            void ctx.onAction(current.blockId, current.action ?? 'pickFile', {
              accept: current.accept,
              maxBytes: current.maxBytes,
            });
            return;
          }
          picking = true;
          comp.update(toPicker(current));
          void ctx
            .onPickFile(current.accept, current.maxBytes)
            .then((picked) => {
              if (!picked) return;
              return ctx.onAction(current.blockId, current.action ?? 'pickFile', picked, picked);
            })
            .catch(() => {})
            .finally(() => {
              picking = false;
              comp.update(toPicker(current));
            });
        },
      });
      const comp = filePickerCard(toPicker(node));
      return {
        root: comp.root,
        update(next) {
          if (next.type === 'file-picker') {
            current = next;
            comp.update(toPicker(next));
          }
        },
      };
    }
    case 'banner': {
      const toBanner = (n: Extract<BlockNode, { type: 'banner' }>) => ({
        tone: n.tone,
        title: n.title,
        message: n.message,
        actionLabel: n.actionLabel,
        onAction:
          n.actionLabel && n.action
            ? () => {
                void ctx.onAction(n.blockId, n.action!);
              }
            : undefined,
      });
      const comp = statusBanner(toBanner(node));
      return {
        root: comp.root,
        update(next) {
          if (next.type === 'banner') comp.update(toBanner(next));
        },
      };
    }
    case 'progress': {
      const toProgress = (n: Extract<BlockNode, { type: 'progress' }>) => ({
        title: n.title,
        value: n.value,
        max: n.max,
        indeterminate: n.indeterminate,
        detail: n.detail,
      });
      const comp = progressCard(toProgress(node));
      return {
        root: comp.root,
        update(next) {
          if (next.type === 'progress') comp.update(toProgress(next));
        },
      };
    }
  }
}

/**
 * Stateful block-tree renderer performing in-place `(blockId, type)` diffing.
 * Preserves DOM nodes, focus, and active drag/input gestures across live device state refreshes.
 */
export class PluginBlockTreeController {
  readonly root: HTMLElement;
  private mounted = new Map<string, MountedBlock>();

  constructor(private readonly ctx: PluginBlockRenderContext) {
    this.root = element('div', 'device-card-stack peripheral-controls plugin-block-stack');
  }

  /** Enables or disables native product-panel icon & palette styling and refreshes affected blocks. */
  setProductPanel(enabled: boolean): void {
    const next = Boolean(enabled);
    if (Boolean(this.ctx.productPanel) === next) return;
    this.ctx.productPanel = next;
    for (const entry of this.mounted.values()) {
      if (entry.type === 'mode-card' || entry.type === 'color') {
        entry.component.update(entry.lastNode);
      }
    }
  }

  /**
   * Synchronizes the live plugin `reloadEpoch` into the render context and immediately
   * refreshes mounted `header` blocks so `?v=<reloadEpoch>` artwork URLs update on hot-reload.
   */
  setReloadEpoch(epoch: number): boolean {
    const normalized = Number.isFinite(epoch) ? epoch : 0;
    if ((this.ctx.reloadEpoch ?? 0) === normalized) return false;
    this.ctx.reloadEpoch = normalized;
    for (const entry of this.mounted.values()) {
      if (entry.type === 'header') {
        entry.component.update(entry.lastNode);
      }
    }
    return true;
  }

  update(nodes: readonly BlockNode[]): void {
    const nextIds = new Set<string>();
    const ordered: HTMLElement[] = [];

    for (const node of nodes) {
      if (!node || typeof node.blockId !== 'string' || !node.blockId) continue;
      nextIds.add(node.blockId);
      const existing = this.mounted.get(node.blockId);
      if (existing && existing.type === node.type) {
        existing.lastNode = node;
        existing.component.update(node);
        markSurfaceElement(existing.component.root);
        ordered.push(existing.component.root);
      } else {
        if (existing) {
          existing.component.destroy?.();
          existing.component.root.remove();
        }
        const comp = mountBlock(node, this.ctx);
        comp.root.dataset.blockId = node.blockId;
        comp.root.dataset.blockType = node.type;
        markSurfaceElement(comp.root);
        this.mounted.set(node.blockId, { type: node.type, component: comp, lastNode: node });
        ordered.push(comp.root);
      }
    }

    for (const [id, entry] of this.mounted) {
      if (!nextIds.has(id)) {
        entry.component.destroy?.();
        entry.component.root.remove();
        this.mounted.delete(id);
      }
    }

    ordered.forEach((el, idx) => {
      if (this.root.children[idx] !== el) {
        this.root.insertBefore(el, this.root.children[idx] ?? null);
      }
    });
  }

  destroy(): void {
    for (const entry of this.mounted.values()) {
      entry.component.destroy?.();
      entry.component.root.remove();
    }
    this.mounted.clear();
  }
}
