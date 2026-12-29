import type { Component } from '../component';
import { controlHeading } from '../controls/control-heading';
import { button, element } from '../dom';
import { missingReadingText } from '../layout/readings';
import './plugin-blocks.css';

export type BannerTone = 'info' | 'warning' | 'error';

export interface StatusBannerState {
  tone: BannerTone;
  title: string;
  message: string;
  actionLabel?: string;
  onAction?: () => void;
}

/** Inline status banner (`banner`: info | warning | error) with optional explicit single action. */
export function statusBanner(initial: StatusBannerState): Component<StatusBannerState> {
  let state = initial;
  const titleEl = element('strong', 'plugin-status-banner-title');
  const msgEl = element('p', 'plugin-status-banner-message');
  const copy = element('div', 'plugin-status-banner-copy', titleEl, msgEl);
  const actionBtn = button('', 'plugin-pill-button', () => {
    state.onAction?.();
  });
  const root = element('section', 'native-card plugin-status-banner', copy, actionBtn);
  root.setAttribute('role', 'status');

  const update = (next: StatusBannerState) => {
    state = next;
    root.dataset.tone = next.tone;
    titleEl.textContent = next.title;
    msgEl.textContent = next.message;
    if (next.actionLabel && next.onAction) {
      actionBtn.textContent = next.actionLabel;
      actionBtn.hidden = false;
    } else {
      actionBtn.hidden = true;
    }
  };

  update(initial);
  return { root, update };
}

export interface ProgressCardState {
  title: string;
  value: number | null;
  max: number;
  indeterminate: boolean;
  detail?: string;
}

/** Inline determinate/indeterminate progress card (`progress`). */
export function progressCard(initial: ProgressCardState): Component<ProgressCardState> {
  const heading = controlHeading(initial.title, { tag: 'h3' });
  const fill = element('div', 'plugin-progress-fill');
  const track = element('div', 'plugin-progress-track', fill);
  track.setAttribute('role', 'progressbar');
  const detailEl = element('p', 'plugin-progress-detail');
  const root = element(
    'section',
    'native-card plugin-block-card plugin-progress-card',
    heading.root,
    track,
    detailEl
  );

  const update = (next: ProgressCardState) => {
    heading.setTitle(next.title);
    const max = next.max > 0 ? next.max : 100;
    if (next.indeterminate) {
      heading.setValue('进行中');
      fill.classList.add('is-indeterminate');
      fill.style.width = '';
      track.removeAttribute('aria-valuenow');
      track.setAttribute('aria-valuemax', String(max));
    } else {
      fill.classList.remove('is-indeterminate');
      if (next.value === null || !Number.isFinite(next.value)) {
        heading.setValue(missingReadingText);
        fill.style.width = '0%';
        track.removeAttribute('aria-valuenow');
      } else {
        const clamped = Math.max(0, Math.min(max, next.value));
        const pct = Math.round((clamped / max) * 100);
        heading.setValue(`${pct}%`);
        fill.style.width = `${pct}%`;
        track.setAttribute('aria-valuemin', '0');
        track.setAttribute('aria-valuemax', String(max));
        track.setAttribute('aria-valuenow', String(clamped));
      }
    }
    if (next.detail) {
      detailEl.textContent = next.detail;
      detailEl.hidden = false;
    } else {
      detailEl.hidden = true;
    }
  };

  update(initial);
  return { root, update };
}
