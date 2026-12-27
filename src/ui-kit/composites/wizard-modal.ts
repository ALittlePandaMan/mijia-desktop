import type { Component } from '../component';
import { controlHeading } from '../controls/control-heading';
import { element } from '../dom';
import { actionFooter, footerButton } from '../layout/action-footer';
import './plugin-blocks.css';

export interface WizardStepItem {
  id: string;
  title: string;
  description: string;
}

export interface WizardCardState {
  title: string;
  stepIndex: number;
  steps: readonly WizardStepItem[];
  qrPayload?: string;
  canBack: boolean;
  canNext: boolean;
  nextLabel?: string;
  onAction: (direction: 'back' | 'next', stepId: string) => void;
}

/** Deterministic local Canvas matrix preview for pairing / OAuth payloads (zero external deps). */
function drawLocalQrMatrix(canvas: HTMLCanvasElement, payload: string): void {
  const size = 21;
  const scale = 8;
  canvas.width = size * scale;
  canvas.height = size * scale;
  const ctx = canvas.getContext('2d');
  if (!ctx) return;

  ctx.fillStyle = '#ffffff';
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.fillStyle = '#111827';

  const drawFinder = (ox: number, oy: number) => {
    for (let y = 0; y < 7; y++) {
      for (let x = 0; x < 7; x++) {
        const border = x === 0 || y === 0 || x === 6 || y === 6;
        const inner = x >= 2 && x <= 4 && y >= 2 && y <= 4;
        if (border || inner) {
          ctx.fillRect((ox + x) * scale, (oy + y) * scale, scale, scale);
        }
      }
    }
  };
  drawFinder(0, 0);
  drawFinder(size - 7, 0);
  drawFinder(0, size - 7);

  let hash = 2166136261;
  for (let i = 0; i < payload.length; i++) {
    hash ^= payload.charCodeAt(i);
    hash = Math.imul(hash, 16777619) >>> 0;
  }
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const inFinder =
        (x < 8 && y < 8) || (x >= size - 8 && y < 8) || (x < 8 && y >= size - 8);
      if (inFinder) continue;
      hash ^= (x * 31 + y * 17) & 0xff;
      hash = Math.imul(hash, 16777619) >>> 0;
      if ((hash & 1) === 1) {
        ctx.fillRect(x * scale, y * scale, scale, scale);
      }
    }
  }
}

/** Multi-step pairing / QR / OAuth wizard block (`wizard`). */
export function wizardCard(initial: WizardCardState): Component<WizardCardState> {
  let state = initial;
  const heading = controlHeading(initial.title, { tag: 'h3' });
  const stepsBar = element('div', 'plugin-wizard-steps');
  const stepTitle = element('h4', 'plugin-wizard-step-title');
  const stepDesc = element('p', 'plugin-wizard-step-desc');
  const qrCanvas = document.createElement('canvas');
  qrCanvas.className = 'plugin-wizard-qr';
  qrCanvas.setAttribute('role', 'img');
  const body = element('div', 'plugin-wizard-body', stepTitle, stepDesc, qrCanvas);

  const currentStep = () =>
    state.steps[Math.max(0, Math.min(state.stepIndex, Math.max(0, state.steps.length - 1)))];

  const backBtn = footerButton('上一步', () => {
    const step = currentStep();
    if (step) state.onAction('back', step.id);
  }, 'secondary');
  const nextBtn = footerButton(initial.nextLabel ?? '下一步', () => {
    const step = currentStep();
    if (step) state.onAction('next', step.id);
  }, 'primary');
  const footer = actionFooter('plugin-wizard-footer', backBtn, nextBtn);

  const root = element('section', 'native-card plugin-block-card plugin-wizard-card', heading.root, stepsBar, body, footer);

  const update = (next: WizardCardState) => {
    state = next;
    heading.setTitle(next.title);
    const total = Math.max(1, next.steps.length);
    const idx = Math.max(0, Math.min(next.stepIndex, total - 1));
    heading.setValue(`${idx + 1} / ${total}`);

    stepsBar.replaceChildren(
      ...next.steps.map((_, i) => {
        const pill = element(
          'span',
          `plugin-wizard-step${i < idx ? ' is-done' : i === idx ? ' is-current' : ''}`
        );
        pill.setAttribute('aria-hidden', 'true');
        return pill;
      })
    );

    const step = currentStep();
    stepTitle.textContent = step?.title ?? '';
    stepDesc.textContent = step?.description ?? '';

    if (next.qrPayload) {
      qrCanvas.hidden = false;
      qrCanvas.setAttribute('aria-label', `${next.title} 二维码`);
      drawLocalQrMatrix(qrCanvas, next.qrPayload);
    } else {
      qrCanvas.hidden = true;
    }

    backBtn.disabled = !next.canBack;
    nextBtn.disabled = !next.canNext;
    nextBtn.textContent = next.nextLabel ?? '下一步';
  };

  update(initial);
  return { root, update };
}
