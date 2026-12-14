import { element } from '../dom';

export interface ControlHeadingAction {
  button: HTMLButtonElement;
  text?: string;
}

interface HeadingOptions {
  tag?: 'div' | 'h3';
  className?: string;
  titleClass?: string;
  valueClass?: string;
  separator?: boolean;
  inputCard?: boolean;
}

export function controlHeading(title: string, options: HeadingOptions = {}) {
  const name = element('strong', options.titleClass, title);
  const classes = ['control-heading', options.inputCard && 'input-card-heading', options.className].filter(Boolean).join(' ');
  const root = element(options.tag ?? 'div', classes, name);
  const divider = options.separator === false ? undefined : controlHeadingDivider();
  const value = element('span', ['control-heading-value', options.valueClass].filter(Boolean).join(' '));
  let action: HTMLElement | undefined;
  let actionLabel: HTMLElement | undefined;

  function setValue(content?: string | HTMLElement): void {
    if (content === undefined || content === '') {
      divider?.remove();
      value.remove();
      return;
    }
    if (typeof content === 'string') value.textContent = content;
    else if (value.firstChild !== content) value.replaceChildren(content);
    if (!value.parentElement) name.after(...(divider ? [divider, value] : [value]));
  }

  function setAction(next?: ControlHeadingAction): void {
    if (!next) {
      action?.remove();
      action = actionLabel = undefined;
      return;
    }
    if (!action || !actionLabel) {
      actionLabel = element('span', 'control-heading-action-label');
      action = element('span', 'control-heading-action', actionLabel, next.button);
      root.append(action);
    } else if (action.lastElementChild !== next.button) {
      action.lastElementChild?.replaceWith(next.button);
    }
    actionLabel.textContent = next.text ?? '';
    actionLabel.hidden = !next.text;
  }

  return { root, setValue, setAction, setTitle: (title: string) => { name.textContent = title; } };
}

export function controlHeadingDivider(): HTMLElement {
  const divider = element('span', 'control-heading-divider', '|');
  divider.setAttribute('aria-hidden', 'true');
  return divider;
}
