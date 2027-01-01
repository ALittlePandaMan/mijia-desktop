import type { BlockNode } from '../../packages/plugin-sdk/index.d.ts';
import type { Component } from '../ui-kit/component';
import { inlineSwitch } from '../ui-kit/controls/inline-switch';
import { mountRange, rangeCardShell, rangeInput, type RangeState } from '../ui-kit/controls/range-card';
import { element } from '../ui-kit/dom';
import { settingRow } from '../ui-kit/layout/detail';
import { missingReadingText } from '../ui-kit/layout/readings';
import type { PluginBlockRenderContext } from './plugin-blocks';
import {
  brightnessSurface,
  curtainSliderSurface,
  setRangeReadout,
  temperatureSurface,
} from './adjustment-surfaces';
import type { CurtainOpening } from '../ui-kit/controls/adjustment-surfaces';

const curtainOpening: Record<'left' | 'right' | 'double', CurtainOpening> = {
  left: 'single-left', right: 'single-right', double: 'double',
};

function percent(value: number | null, min: number, max: number): number {
  if (value === null || !Number.isFinite(value) || !(max > min)) return 0;
  return Math.max(0, Math.min(100, ((value - min) / (max - min)) * 100));
}

function rangeState(
  node: { value: number | null; disabled?: boolean },
  bounds: RangeState['bounds'],
  paint: RangeState['paint'],
  commit: RangeState['commit']
): RangeState {
  return { bounds, position: node.value ?? undefined, blocked: !!node.disabled || node.value === null, paint, commit };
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

export function mountContinuousRangeBlock(
  initial: Extract<BlockNode, { type: 'slider' | 'brightness' | 'color-temp' | 'curtain' }>,
  ctx: PluginBlockRenderContext
): Component<BlockNode> {
  let current = initial;
  const shellClass = `native-slider-card device-slider-card peripheral-range plugin-range-card plugin-range-${initial.type}`;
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
    trackWrap = curtainSliderSurface(
      input,
      () => !current.disabled,
      curtainOpening[initial.opening]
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
    const pct = percent(val, min, max);
    const fill = `${pct}%`;
    el.style.setProperty('--fill', fill);
    trackWrap.style.setProperty('--fill', fill);
    if (current.type === 'curtain') {
      trackWrap.style.setProperty('--curtain-progress', fill);
    }
    const text = formatSliderValue(current, val);
    heading.setValue(text);
    setRangeReadout(el, val === null ? undefined : text);
  };

  const commit = (value: number) => {
    void ctx.onAction(current.blockId, current.action ?? current.prop ?? 'set', value);
  };
  const state = () => rangeState(current, boundsOf(current), paint, commit);
  const rangeComp = mountRange(root, input, state());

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
        trackWrap.dataset.curtainOpening = curtainOpening[current.opening];
      }
      rangeComp.update(state());
    },
    destroy() {
      rangeComp.destroy();
    },
  };
}

export function mountStepperBlock(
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
  const commit = (value: number) => {
    void ctx.onAction(current.blockId, current.action ?? current.prop ?? 'step', value);
  };
  const surface = temperatureSurface(
    slider,
    output,
    (dir) => {
      if (current.disabled || current.value === null) return;
      const step = current.step > 0 ? current.step : 1;
      const next = Math.max(current.min, Math.min(current.max, current.value + dir * step));
      if (next !== current.value) commit(next);
    },
    [`降低 ${initial.title}`, `提高 ${initial.title}`]
  );
  const outputTrack = output.parentElement;
  root.append(surface.root);

  const paint = (el: HTMLInputElement, preview: boolean) => {
    const val = preview ? el.valueAsNumber : current.value;
    const pct = percent(val, current.min, current.max);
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

  const state = () => rangeState(current, [current.min, current.max, current.step > 0 ? current.step : 1], paint, commit);
  const rangeComp = mountRange(root, slider, state());

  return {
    root,
    update(node) {
      if (node.type !== 'stepper') return;
      current = node;
      heading.setTitle(node.title);
      rangeComp.update(state());
    },
    destroy() {
      rangeComp.destroy();
    },
  };
}
