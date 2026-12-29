/**
 * Zero-dependency pure builders for Plugin API v3 BlockNode trees.
 * Paired 1:1 with `src-tauri/src/plugin_v3/protocol.rs::BlockNode`.
 */
import type {
  BannerTone,
  BlockNode,
  ChartKind,
  ChartSeries,
  ChecklistItem,
  CurtainOpeningKind,
  CurvePoint,
  DropdownOption,
  FooterButton,
  HeaderConnectionInfo,
  HeaderMetricItem,
  HeaderStatusItem,
  InputFieldKind,
  Json,
  ModeBlockOption,
  ModeCardVariant,
  ModeHeaderSwitch,
  ReadingBlockItem,
  SegmentedOption,
  SwitchBlockItem,
  WizardStep,
} from './index.d.ts';

function omitUndefined<T extends Record<string, unknown>>(obj: T): T {
  const out: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(obj)) {
    if (value !== undefined) out[key] = value;
  }
  return out as T;
}

export const blocks = {
  header(opts: {
    blockId: string;
    title: string;
    subtitle?: string;
    artwork?: string;
    badge?: string;
    connection?: HeaderConnectionInfo;
    metrics?: HeaderMetricItem[];
    status?: HeaderStatusItem[];
  }): Extract<BlockNode, { type: 'header' }> {
    return omitUndefined({
      type: 'header' as const,
      blockId: opts.blockId,
      title: opts.title,
      subtitle: opts.subtitle,
      artwork: opts.artwork,
      badge: opts.badge,
      connection: opts.connection ? omitUndefined({ ...opts.connection }) : undefined,
      metrics: opts.metrics?.map((m) => omitUndefined({ ...m })),
      status: opts.status?.map((s) => omitUndefined({ ...s })),
    });
  },

  section(opts: {
    blockId: string;
    title: string;
  }): Extract<BlockNode, { type: 'section' }> {
    return {
      type: 'section' as const,
      blockId: opts.blockId,
      title: opts.title,
    };
  },

  powerCard(opts: {
    blockId: string;
    label: string;
    prop?: string;
    on: boolean;
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'power-card' }> {
    return omitUndefined({
      type: 'power-card' as const,
      blockId: opts.blockId,
      label: opts.label,
      prop: opts.prop,
      on: opts.on,
      disabled: opts.disabled ? true : undefined,
      action: opts.action,
    });
  },

  switches(opts: {
    blockId: string;
    title?: string;
    items: SwitchBlockItem[];
  }): Extract<BlockNode, { type: 'switches' }> {
    return omitUndefined({
      type: 'switches' as const,
      blockId: opts.blockId,
      title: opts.title,
      items: opts.items.map((item) =>
        omitUndefined({
          id: item.id,
          label: item.label,
          prop: item.prop,
          checked: item.checked,
          disabled: item.disabled ? true : undefined,
          action: item.action,
        })
      ),
    });
  },

  modeCard(opts: {
    blockId: string;
    title: string;
    subtitle?: string;
    prop?: string;
    selected: Json;
    options: ModeBlockOption[];
    variant?: ModeCardVariant;
    headerSwitch?: ModeHeaderSwitch;
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'mode-card' }> {
    return omitUndefined({
      type: 'mode-card' as const,
      blockId: opts.blockId,
      title: opts.title,
      subtitle: opts.subtitle,
      prop: opts.prop,
      selected: opts.selected,
      options: opts.options.map((opt) =>
        omitUndefined({
          value: opt.value,
          label: opt.label,
          icon: opt.icon,
          disabled: opt.disabled ? true : undefined,
        })
      ),
      variant: opts.variant,
      headerSwitch: opts.headerSwitch
        ? omitUndefined({
            id: opts.headerSwitch.id,
            label: opts.headerSwitch.label,
            checked: opts.headerSwitch.checked,
            disabled: opts.headerSwitch.disabled ? true : undefined,
            action: opts.headerSwitch.action,
          })
        : undefined,
      disabled: opts.disabled ? true : undefined,
      action: opts.action,
    });
  },

  segmented(opts: {
    blockId: string;
    title?: string;
    prop?: string;
    selected: string;
    options: SegmentedOption[];
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'segmented' }> {
    return omitUndefined({
      type: 'segmented' as const,
      blockId: opts.blockId,
      title: opts.title,
      prop: opts.prop,
      selected: opts.selected,
      options: opts.options,
      disabled: opts.disabled ? true : undefined,
      action: opts.action,
    });
  },

  slider(opts: {
    blockId: string;
    title: string;
    prop?: string;
    value: number | null;
    min: number;
    max: number;
    step: number;
    unit?: string;
    decimals?: number;
    discrete?: boolean;
    valueLabels?: string[];
    footerSwitch?: SwitchBlockItem;
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'slider' }> {
    return omitUndefined({
      type: 'slider' as const,
      blockId: opts.blockId,
      title: opts.title,
      prop: opts.prop,
      value: opts.value,
      min: opts.min,
      max: opts.max,
      step: opts.step,
      unit: opts.unit,
      decimals: opts.decimals,
      discrete: opts.discrete ? true : undefined,
      valueLabels: opts.valueLabels,
      footerSwitch: opts.footerSwitch,
      disabled: opts.disabled ? true : undefined,
      action: opts.action,
    });
  },

  stepper(opts: {
    blockId: string;
    title: string;
    prop?: string;
    value: number | null;
    min: number;
    max: number;
    step: number;
    unit?: string;
    decimals?: number;
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'stepper' }> {
    return omitUndefined({
      type: 'stepper' as const,
      blockId: opts.blockId,
      title: opts.title,
      prop: opts.prop,
      value: opts.value,
      min: opts.min,
      max: opts.max,
      step: opts.step,
      unit: opts.unit,
      decimals: opts.decimals,
      disabled: opts.disabled ? true : undefined,
      action: opts.action,
    });
  },

  brightness(opts: {
    blockId: string;
    title: string;
    prop?: string;
    value: number | null;
    min: number;
    max: number;
    step: number;
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'brightness' }> {
    return omitUndefined({
      type: 'brightness' as const,
      blockId: opts.blockId,
      title: opts.title,
      prop: opts.prop,
      value: opts.value,
      min: opts.min,
      max: opts.max,
      step: opts.step,
      disabled: opts.disabled ? true : undefined,
      action: opts.action,
    });
  },

  colorTemp(opts: {
    blockId: string;
    title: string;
    prop?: string;
    value: number | null;
    min: number;
    max: number;
    step: number;
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'color-temp' }> {
    return omitUndefined({
      type: 'color-temp' as const,
      blockId: opts.blockId,
      title: opts.title,
      prop: opts.prop,
      value: opts.value,
      min: opts.min,
      max: opts.max,
      step: opts.step,
      disabled: opts.disabled ? true : undefined,
      action: opts.action,
    });
  },

  curtain(opts: {
    blockId: string;
    title: string;
    prop?: string;
    value: number | null;
    opening: CurtainOpeningKind;
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'curtain' }> {
    return omitUndefined({
      type: 'curtain' as const,
      blockId: opts.blockId,
      title: opts.title,
      prop: opts.prop,
      value: opts.value,
      opening: opts.opening,
      disabled: opts.disabled ? true : undefined,
      action: opts.action,
    });
  },

  curve(opts: {
    blockId: string;
    title: string;
    points: CurvePoint[];
    xLabel: string;
    yLabel: string;
    xMin: number;
    xMax: number;
    yMin: number;
    yMax: number;
    yStep?: number;
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'curve' }> {
    return omitUndefined({
      type: 'curve' as const,
      blockId: opts.blockId,
      title: opts.title,
      points: opts.points,
      xLabel: opts.xLabel,
      yLabel: opts.yLabel,
      xMin: opts.xMin,
      xMax: opts.xMax,
      yMin: opts.yMin,
      yMax: opts.yMax,
      yStep: opts.yStep,
      disabled: opts.disabled ? true : undefined,
      action: opts.action,
    });
  },

  color(opts: {
    blockId: string;
    title: string;
    prop?: string;
    hex?: string | null;
    colors?: string[];
    minColors?: number;
    maxColors?: number;
    presets?: string[];
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'color' }> {
    return omitUndefined({
      type: 'color' as const,
      blockId: opts.blockId,
      title: opts.title,
      prop: opts.prop,
      hex: opts.hex,
      colors: opts.colors,
      minColors: opts.minColors,
      maxColors: opts.maxColors,
      presets: opts.presets,
      disabled: opts.disabled ? true : undefined,
      action: opts.action,
    });
  },

  readings(opts: {
    blockId: string;
    title?: string;
    items: ReadingBlockItem[];
  }): Extract<BlockNode, { type: 'readings' }> {
    return omitUndefined({
      type: 'readings' as const,
      blockId: opts.blockId,
      title: opts.title,
      items: opts.items.map((item) => omitUndefined({ ...item })),
    });
  },

  dropdown(opts: {
    blockId: string;
    title: string;
    prop?: string;
    selected: string | null;
    options: DropdownOption[];
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'dropdown' }> {
    return omitUndefined({
      type: 'dropdown' as const,
      blockId: opts.blockId,
      title: opts.title,
      prop: opts.prop,
      selected: opts.selected,
      options: opts.options,
      disabled: opts.disabled ? true : undefined,
      action: opts.action,
    });
  },

  input(opts: {
    blockId: string;
    title: string;
    prop?: string;
    value: string;
    placeholder?: string;
    inputKind: InputFieldKind;
    disabled?: boolean;
    action?: string;
  }): Extract<BlockNode, { type: 'input' }> {
    return omitUndefined({
      type: 'input' as const,
      blockId: opts.blockId,
      title: opts.title,
      prop: opts.prop,
      value: opts.value,
      placeholder: opts.placeholder,
      inputKind: opts.inputKind,
      disabled: opts.disabled ? true : undefined,
      action: opts.action,
    });
  },

  actionFooter(opts: {
    blockId: string;
    primary: FooterButton;
    secondary?: FooterButton;
  }): Extract<BlockNode, { type: 'action-footer' }> {
    const cleanBtn = (btn: FooterButton): FooterButton =>
      omitUndefined({
        label: btn.label,
        action: btn.action,
        disabled: btn.disabled ? true : undefined,
      });
    return omitUndefined({
      type: 'action-footer' as const,
      blockId: opts.blockId,
      primary: cleanBtn(opts.primary),
      secondary: opts.secondary ? cleanBtn(opts.secondary) : undefined,
    });
  },

  chart(opts: {
    blockId: string;
    title: string;
    chartKind: ChartKind;
    unit?: string;
    xLabels: string[];
    series: ChartSeries[];
  }): Extract<BlockNode, { type: 'chart' }> {
    return omitUndefined({
      type: 'chart' as const,
      blockId: opts.blockId,
      title: opts.title,
      chartKind: opts.chartKind,
      unit: opts.unit,
      xLabels: opts.xLabels,
      series: opts.series.map((s) => omitUndefined({ ...s })),
    });
  },

  wizard(opts: {
    blockId: string;
    title: string;
    stepIndex: number;
    steps: WizardStep[];
    qrPayload?: string;
    canBack: boolean;
    canNext: boolean;
    nextLabel?: string;
    action?: string;
  }): Extract<BlockNode, { type: 'wizard' }> {
    return omitUndefined({ type: 'wizard' as const, ...opts });
  },

  checklist(opts: {
    blockId: string;
    title: string;
    searchable: boolean;
    items: ChecklistItem[];
    submitLabel?: string;
    action?: string;
  }): Extract<BlockNode, { type: 'checklist' }> {
    return omitUndefined({
      type: 'checklist' as const,
      blockId: opts.blockId,
      title: opts.title,
      searchable: opts.searchable,
      items: opts.items.map((item) =>
        omitUndefined({
          id: item.id,
          label: item.label,
          subtitle: item.subtitle,
          group: item.group,
          checked: item.checked,
          disabled: item.disabled ? true : undefined,
        })
      ),
      submitLabel: opts.submitLabel,
      action: opts.action,
    });
  },

  filePicker(opts: {
    blockId: string;
    title: string;
    description?: string;
    accept: string[];
    maxBytes: number;
    selectedName?: string;
    action?: string;
  }): Extract<BlockNode, { type: 'file-picker' }> {
    return omitUndefined({ type: 'file-picker' as const, ...opts });
  },

  banner(opts: {
    blockId: string;
    tone: BannerTone;
    title: string;
    message: string;
    actionLabel?: string;
    action?: string;
  }): Extract<BlockNode, { type: 'banner' }> {
    return omitUndefined({ type: 'banner' as const, ...opts });
  },

  progress(opts: {
    blockId: string;
    title: string;
    value: number | null;
    max: number;
    indeterminate: boolean;
    detail?: string;
  }): Extract<BlockNode, { type: 'progress' }> {
    return omitUndefined({ type: 'progress' as const, ...opts });
  },
};
