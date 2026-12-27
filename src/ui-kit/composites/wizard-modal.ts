import type { Component } from '../component';
import { controlHeading } from '../controls/control-heading';
import { element } from '../dom';
import { actionFooter, footerButton } from '../layout/action-footer';
import { renderQrToCanvas } from './qr-encode';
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
      try {
        renderQrToCanvas(qrCanvas, next.qrPayload, 200);
      } catch {
        qrCanvas.hidden = true;
      }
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
