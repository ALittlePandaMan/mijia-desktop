/**
 * Zero-dependency pure ESM builders for Plugin API v3 BlockNode trees.
 * Paired 1:1 with `src-tauri/src/plugin_v3/protocol.rs::BlockNode` and `./blocks.d.ts`.
 */

function omitUndefined(obj) {
  const out = {};
  for (const [key, value] of Object.entries(obj)) {
    if (value !== undefined) out[key] = value;
  }
  return out;
}

export const blocks = {
  header(opts) {
    return omitUndefined({
      type: 'header',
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

  section(opts) {
    return {
      type: 'section',
      blockId: opts.blockId,
      title: opts.title,
    };
  },

  powerCard(opts) {
    return omitUndefined({
      type: 'power-card',
      blockId: opts.blockId,
      label: opts.label,
      prop: opts.prop,
      on: opts.on,
      disabled: opts.disabled ? true : undefined,
      action: opts.action,
    });
  },

  switches(opts) {
    return omitUndefined({
      type: 'switches',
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

  modeCard(opts) {
    return omitUndefined({
      type: 'mode-card',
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

  segmented(opts) {
    return omitUndefined({
      type: 'segmented',
      blockId: opts.blockId,
      title: opts.title,
      prop: opts.prop,
      selected: opts.selected,
      options: opts.options,
      disabled: opts.disabled ? true : undefined,
      action: opts.action,
    });
  },

  slider(opts) {
    return omitUndefined({
      type: 'slider',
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

  stepper(opts) {
    return omitUndefined({
      type: 'stepper',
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

  brightness(opts) {
    return omitUndefined({
      type: 'brightness',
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

  colorTemp(opts) {
    return omitUndefined({
      type: 'color-temp',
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

  curtain(opts) {
    return omitUndefined({
      type: 'curtain',
      blockId: opts.blockId,
      title: opts.title,
      prop: opts.prop,
      value: opts.value,
      opening: opts.opening,
      disabled: opts.disabled ? true : undefined,
      action: opts.action,
    });
  },

  curve(opts) {
    return omitUndefined({
      type: 'curve',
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

  color(opts) {
    return omitUndefined({
      type: 'color',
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

  readings(opts) {
    return omitUndefined({
      type: 'readings',
      blockId: opts.blockId,
      title: opts.title,
      items: opts.items.map((item) => omitUndefined({ ...item })),
    });
  },

  dropdown(opts) {
    return omitUndefined({
      type: 'dropdown',
      blockId: opts.blockId,
      title: opts.title,
      prop: opts.prop,
      selected: opts.selected,
      options: opts.options,
      disabled: opts.disabled ? true : undefined,
      action: opts.action,
    });
  },

  input(opts) {
    return omitUndefined({
      type: 'input',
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

  actionFooter(opts) {
    const cleanBtn = (btn) =>
      omitUndefined({
        label: btn.label,
        action: btn.action,
        disabled: btn.disabled ? true : undefined,
      });
    return omitUndefined({
      type: 'action-footer',
      blockId: opts.blockId,
      primary: cleanBtn(opts.primary),
      secondary: opts.secondary ? cleanBtn(opts.secondary) : undefined,
    });
  },

  chart(opts) {
    return omitUndefined({
      type: 'chart',
      blockId: opts.blockId,
      title: opts.title,
      chartKind: opts.chartKind,
      unit: opts.unit,
      xLabels: opts.xLabels,
      series: opts.series.map((s) => omitUndefined({ ...s })),
    });
  },

  wizard(opts) {
    return omitUndefined({ type: 'wizard', ...opts });
  },

  checklist(opts) {
    return omitUndefined({
      type: 'checklist',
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

  filePicker(opts) {
    return omitUndefined({ type: 'file-picker', ...opts });
  },

  banner(opts) {
    return omitUndefined({ type: 'banner', ...opts });
  },

  progress(opts) {
    return omitUndefined({ type: 'progress', ...opts });
  },
};
