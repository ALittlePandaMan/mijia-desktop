import type { Component } from '../component';
import { controlHeading } from '../controls/control-heading';
import { element } from '../dom';
import { missingReadingText } from '../layout/readings';
import './plugin-blocks.css';

export interface ChartCardSeries {
  id: string;
  label: string;
  values: readonly (number | null)[];
  color?: string;
}

export interface ChartCardState {
  title: string;
  chartKind: 'line' | 'bar';
  unit?: string;
  xLabels: readonly string[];
  series: readonly ChartCardSeries[];
}

export interface ExternalChartHandle {
  update(next: ChartCardState): void;
  dispose(): void;
}

export type ExternalChartMount = (
  container: HTMLElement,
  initial: ChartCardState
) => ExternalChartHandle | undefined;

const PALETTE = ['#558eff', '#0ad2c7', '#ffbc39', '#a46bff', '#eb5757'];

function renderSvgChart(stage: HTMLElement, state: ChartCardState): void {
  const nums: number[] = [];
  for (const s of state.series) {
    for (const v of s.values) {
      if (typeof v === 'number' && Number.isFinite(v)) nums.push(v);
    }
  }
  if (!state.xLabels.length || !state.series.length || !nums.length) {
    stage.replaceChildren(element('p', 'plugin-checklist-empty', missingReadingText));
    return;
  }

  const width = 320;
  const height = 160;
  const padLeft = 36;
  const padRight = 12;
  const padTop = 12;
  const padBottom = 24;
  const plotW = width - padLeft - padRight;
  const plotH = height - padTop - padBottom;

  const rawMin = Math.min(...nums);
  const rawMax = Math.max(...nums);
  const min = state.chartKind === 'bar' ? Math.min(0, rawMin) : rawMin;
  const max = rawMax === min ? min + 1 : rawMax;
  const span = max - min;

  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg');
  svg.setAttribute('viewBox', `0 0 ${width} ${height}`);
  svg.setAttribute('class', 'plugin-chart-svg');
  svg.setAttribute('role', 'img');
  svg.setAttribute('aria-label', state.title);

  // Horizontal grid lines + y labels
  for (let step = 0; step <= 3; step++) {
    const ratio = step / 3;
    const y = padTop + plotH * (1 - ratio);
    const val = min + span * ratio;
    const line = document.createElementNS(ns, 'line');
    line.setAttribute('x1', String(padLeft));
    line.setAttribute('x2', String(width - padRight));
    line.setAttribute('y1', y.toFixed(1));
    line.setAttribute('y2', y.toFixed(1));
    line.setAttribute('class', 'plugin-chart-grid');
    svg.append(line);

    const text = document.createElementNS(ns, 'text');
    text.setAttribute('x', String(padLeft - 6));
    text.setAttribute('y', (y + 4).toFixed(1));
    text.setAttribute('text-anchor', 'end');
    text.setAttribute('class', 'plugin-chart-axis-text');
    text.textContent = Number.isInteger(val) ? String(val) : val.toFixed(1);
    svg.append(text);
  }

  const count = state.xLabels.length;
  const xFor = (idx: number) =>
    count <= 1 ? padLeft + plotW / 2 : padLeft + (plotW * idx) / (count - 1);
  const yFor = (v: number) => padTop + plotH * (1 - (v - min) / span);

  if (state.chartKind === 'bar') {
    const groupW = plotW / Math.max(1, count);
    const barW = Math.max(4, Math.min(18, (groupW * 0.72) / Math.max(1, state.series.length)));
    const baseline = yFor(Math.max(min, 0));
    state.series.forEach((series, sIdx) => {
      const color = series.color ?? PALETTE[sIdx % PALETTE.length];
      series.values.forEach((v, i) => {
        if (typeof v !== 'number' || !Number.isFinite(v)) return;
        const cx = padLeft + groupW * (i + 0.5);
        const offset = (sIdx - (state.series.length - 1) / 2) * (barW + 2);
        const y = yFor(v);
        const rect = document.createElementNS(ns, 'rect');
        rect.setAttribute('x', (cx + offset - barW / 2).toFixed(1));
        rect.setAttribute('y', Math.min(y, baseline).toFixed(1));
        rect.setAttribute('width', barW.toFixed(1));
        rect.setAttribute('height', Math.max(2, Math.abs(baseline - y)).toFixed(1));
        rect.setAttribute('rx', '3');
        rect.setAttribute('fill', color);
        svg.append(rect);
      });
    });
  } else {
    state.series.forEach((series, sIdx) => {
      const color = series.color ?? PALETTE[sIdx % PALETTE.length];
      let d = '';
      series.values.forEach((v, i) => {
        if (typeof v !== 'number' || !Number.isFinite(v)) return;
        const x = xFor(i).toFixed(1);
        const y = yFor(v).toFixed(1);
        d += d && typeof series.values[i - 1] === 'number' ? ` L ${x} ${y}` : ` M ${x} ${y}`;
      });
      if (d) {
        const path = document.createElementNS(ns, 'path');
        path.setAttribute('d', d.trim());
        path.setAttribute('fill', 'none');
        path.setAttribute('stroke', color);
        path.setAttribute('stroke-width', '2.2');
        path.setAttribute('stroke-linecap', 'round');
        path.setAttribute('stroke-linejoin', 'round');
        svg.append(path);
      }
    });
  }

  // X axis labels (first, middle, last)
  const labelIndices = new Set<number>([0, count - 1]);
  if (count >= 3) labelIndices.add(Math.floor((count - 1) / 2));
  for (const idx of labelIndices) {
    const tx = document.createElementNS(ns, 'text');
    const x = state.chartKind === 'bar' ? padLeft + (plotW / count) * (idx + 0.5) : xFor(idx);
    tx.setAttribute('x', x.toFixed(1));
    tx.setAttribute('y', String(height - 4));
    tx.setAttribute('text-anchor', idx === 0 ? 'start' : idx === count - 1 ? 'end' : 'middle');
    tx.setAttribute('class', 'plugin-chart-axis-text');
    tx.textContent = state.xLabels[idx];
    svg.append(tx);
  }

  stage.replaceChildren(svg);
}

/**
 * Trend line/bar chart block (`chart`).
 * Keeps `src/ui-kit/` free of heavy dependencies while allowing main-window `plugin-blocks.ts`
 * to optionally mount ECharts into the chart container via `mountExternalChart`.
 */
export function chartCard(
  initial: ChartCardState,
  mountExternalChart?: ExternalChartMount
): Component<ChartCardState> {
  const heading = controlHeading(initial.title, { tag: 'h3' });
  const stage = element('div', 'plugin-chart-stage');
  const legend = element('div', 'plugin-chart-legend');
  const root = element('section', 'native-card plugin-block-card plugin-chart-card', heading.root, stage, legend);

  let external: ExternalChartHandle | undefined;

  const paintLegend = (state: ChartCardState) => {
    const items = state.series.map((s, idx) => {
      const dot = element('span', 'plugin-chart-legend-dot');
      dot.style.backgroundColor = s.color ?? PALETTE[idx % PALETTE.length];
      return element('span', 'plugin-chart-legend-item', dot, s.label);
    });
    legend.replaceChildren(...items);
    legend.hidden = items.length <= 1;
  };

  const update = (next: ChartCardState) => {
    heading.setTitle(next.title);
    heading.setValue(next.unit ?? undefined);
    paintLegend(next);
    if (external) {
      external.update(next);
    } else if (mountExternalChart) {
      external = mountExternalChart(stage, next);
      if (!external) renderSvgChart(stage, next);
    } else {
      renderSvgChart(stage, next);
    }
  };

  update(initial);
  return {
    root,
    update,
    destroy() {
      external?.dispose();
      external = undefined;
    },
  };
}
