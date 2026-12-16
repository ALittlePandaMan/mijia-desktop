import { FeedbackGuideState, type GuideContext, type GuideStep } from '../feedback-guide-state';
import { button, element } from './dom';
import './feedback-guide.css';

const steps = [
  { selector: '.home-screen .home-account', title: '如何反馈设备问题？', text: '点击右上角的头像，打开账号菜单。' },
  { selector: '.account-menu [data-focus-key="account-menu-settings"]', title: '打开设置', text: '点击账号菜单中的「设置」。' },
  { selector: '#settings-nav-about', title: '进入关于页', text: '点击左侧导航栏中的「关于」。' },
  { selector: '[data-focus-key="device-feedback"]', title: '设备问题反馈', text: '点这里选择设备，描述你遇到的问题。' },
] as const;

interface GuideHost {
  root: HTMLElement;
  context(): GuideContext;
  closeAccountMenu(): void;
  read(): Promise<boolean>;
  write(): Promise<void>;
}

type Rect = { left: number; top: number; right: number; bottom: number };
const width = (rect: Rect) => rect.right - rect.left;
const height = (rect: Rect) => rect.bottom - rect.top;
const clamp = (value: number, low: number, high: number) => Math.max(low, Math.min(value, high));

// Keep the cue offset toward the middle of the window, with room for the curve.
function placeBubble(target: Rect, viewport: Rect, w: number, h: number) {
  const cx = (target.left + target.right) / 2;
  const cy = (target.top + target.bottom) / 2;
  const dx = cx > (viewport.left + viewport.right) / 2 ? -1 : 1;
  const dy = cy > (viewport.top + viewport.bottom) / 2 ? -1 : 1;
  const below = viewport.bottom - target.bottom - h;
  const above = target.top - viewport.top - h;
  const right = viewport.right - target.right - w;
  const left = target.left - viewport.left - w;
  const vertical = Math.max(above, below);
  const horizontal = Math.max(left, right);
  if ((vertical >= 84 && target.left > viewport.left + 24) || vertical >= horizontal) {
    if (vertical < 32) return;
    const gap = Math.min(104, vertical);
    const x = clamp(cx + dx * 174 - w / 2, viewport.left, viewport.right - w);
    const y = below >= above ? target.bottom + gap : target.top - gap - h;
    return { x, y, side: below >= above ? 'below' : 'above' } as const;
  }
  if (horizontal < 32) return;
  const gap = Math.min(106, horizontal);
  const x = right >= left ? target.right + gap : target.left - gap - w;
  const y = clamp(cy + dy * 96 - h / 2, viewport.top, viewport.bottom - h);
  return { x, y, side: right >= left ? 'right' : 'left' } as const;
}

// One continuous cutout also handles hit testing, including at fractional display scales.
function cutout(w: number, h: number, rect: Rect, radius: number): string {
  const { left, top, right, bottom } = rect;
  const r = Math.min(radius, width(rect) / 2, height(rect) / 2);
  const arc = `A ${r} ${r} 0 0 1`;
  return `path(evenodd, "M 0 0 H ${w} V ${h} H 0 Z M ${left + r} ${top} `
    + `H ${right - r} ${arc} ${right} ${top + r} V ${bottom - r} ${arc} ${right - r} ${bottom} `
    + `H ${left + r} ${arc} ${left} ${bottom - r} V ${top + r} ${arc} ${left + r} ${top} Z")`;
}

function drawArrow(path: SVGPathElement, target: Rect, cue: Rect, side: 'above' | 'below' | 'left' | 'right'): void {
  // Place the tip at the origin and mirror the curve to point at the highlighted control.
  const vertical = side === 'below' || side === 'above';
  const sign = side === 'below' || side === 'right' ? 1 : -1;
  const cx = (target.left + target.right) / 2;
  const cy = (target.top + target.bottom) / 2;
  const tipX = vertical ? cx : cx + sign * (width(target) / 2 + 10);
  const tipY = vertical ? cy + sign * (height(target) / 2 + 10) : cy;
  const offset = vertical ? (cue.left + cue.right) / 2 - cx : (cue.top + cue.bottom) / 2 - cy;
  const x = Math.sign(offset || 1) * clamp(Math.abs(offset), 58, 148);
  const y = vertical ? (sign > 0 ? cue.top - tipY : tipY - cue.bottom) - 10
    : (sign > 0 ? cue.left - tipX : tipX - cue.right) - 6;
  path.setAttribute('transform', `translate(${tipX} ${tipY}) `
    + (vertical ? `scale(1 ${sign})` : `matrix(0 1 ${sign} 0 0 0)`));
  // The head follows the last tangent even when a short window flattens the arc.
  const dx = x * .18, dy = y * .84;
  const length = Math.hypot(dx, dy);
  const u = dx / length, v = dy / length;
  path.setAttribute('d', `M ${x} ${y} C ${x * .54} ${y} ${dx} ${dy} 0 0 `
    + `M ${15 * u - 9 * v} ${15 * v + 9 * u} L 0 0 L ${15 * u + 9 * v} ${15 * v - 9 * u}`);
}

interface GuideView {
  portal: HTMLElement;
  lifetime: AbortController;
  resize: ResizeObserver;
  bubble: HTMLElement;
  border: HTMLElement;
  shade: HTMLElement;
  arrow: SVGPathElement;
  skip?: HTMLButtonElement;
  primary?: HTMLButtonElement;
  step?: GuideStep;
  target?: HTMLButtonElement;
  targetDescription?: string | null;
  targetDeadline?: ReturnType<typeof setTimeout>;
  settlingUntil: number;
  openedAccountMenu: boolean;
}

export class FeedbackGuideController {
  private readonly state = new FeedbackGuideState();
  private disposed = false;
  private startTimer?: ReturnType<typeof setTimeout>;
  private retryTimer?: ReturnType<typeof setTimeout>;
  private frame = 0;
  private view?: GuideView;

  constructor(private readonly host: GuideHost) {
    void host.read().then(completed => {
      if (!this.disposed && typeof completed === 'boolean') {
        this.state.read(completed);
        this.refresh();
      }
    }).catch(() => {});
  }

  contains(node: Node): boolean {
    return this.view?.portal.contains(node) ?? false;
  }

  refresh(): void {
    if (this.disposed || this.state.completed === true || this.frame) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = 0;
      this.update();
    });
  }

  private update(): void {
    const context = this.host.context();
    const active = this.state.active;
    if (active) {
      if (this.state.current(context)) this.position(active.step);
      else this.interrupt();
      return;
    }
    if (this.state.canStart(context) && this.findTarget(0)) {
      this.startTimer ??= setTimeout(() => {
        this.startTimer = undefined;
        if (!this.findTarget(0) || !this.state.start(this.host.context())) return;
        this.mount();
        this.update();
      }, 350);
    } else {
      clearTimeout(this.startTimer);
      this.startTimer = undefined;
    }
  }

  private findTarget(step: GuideStep): HTMLButtonElement | undefined {
    const node = this.host.root.querySelector<HTMLButtonElement>(steps[step].selector);
    if (node && !node.disabled && !node.closest('[inert],[hidden]') && node.getClientRects().length
      && getComputedStyle(node).visibility === 'visible') return node;
  }

  private mount(): void {
    const lifetime = new AbortController();
    const { signal } = lifetime;
    const resize = new ResizeObserver(() => this.refresh());
    const shade = element('div', 'feedback-guide-shade');
    shade.setAttribute('aria-hidden', 'true');
    const border = element('div', 'feedback-guide-outline');
    const ns = 'http://www.w3.org/2000/svg';
    const svg = document.createElementNS(ns, 'svg');
    svg.setAttribute('class', 'feedback-guide-arrow');
    svg.setAttribute('aria-hidden', 'true');
    const arrow = document.createElementNS(ns, 'path');
    svg.append(arrow);
    const bubble = element('section', 'feedback-guide-bubble');
    bubble.setAttribute('role', 'region');
    bubble.setAttribute('aria-labelledby', 'feedback-guide-title');
    bubble.setAttribute('aria-describedby', 'feedback-guide-description');
    const portal = element('div', 'feedback-guide', shade, border, svg, bubble);
    portal.tabIndex = -1;
    const view: GuideView = { portal, lifetime, resize, bubble, border, shade, arrow, settlingUntil: 0, openedAccountMenu: false };
    this.view = view;
    portal.addEventListener('click', event => event.stopPropagation(), { signal });
    shade.addEventListener('pointerdown', event => event.preventDefault(), { signal });
    portal.addEventListener('contextmenu', event => event.preventDefault(), { signal });
    document.body.append(portal);
    resize.observe(bubble);
    const changes = new MutationObserver(() => this.refresh());
    changes.observe(this.host.root, { childList: true, subtree: true });
    signal.addEventListener('abort', () => changes.disconnect(), { once: true });
    document.addEventListener('click', this.handleClick, { capture: true, signal });
    const blockOutsideTarget = (event: Event) => {
      if (!(event.target instanceof Node) || !this.host.root.contains(event.target)
        || !this.state.current(this.host.context()) || view.target?.contains(event.target)) return;
      event.preventDefault();
      event.stopImmediatePropagation();
    };
    document.addEventListener('pointerdown', blockOutsideTarget, { capture: true, signal });
    document.addEventListener('contextmenu', blockOutsideTarget, { capture: true, signal });
    window.addEventListener('keydown', this.handleKey, { capture: true, signal });
    document.addEventListener('focusin', event => {
      const view = this.view;
      if (!view || !this.state.current(this.host.context()) || !(event.target instanceof Node)
        || view.target?.contains(event.target) || portal.contains(event.target)) return;
      this.focusCurrent(view);
    }, { capture: true, signal });
    document.addEventListener('scroll', () => this.refresh(), { capture: true, passive: true, signal });
    window.addEventListener('resize', () => this.refresh(), { signal });
    window.visualViewport?.addEventListener('resize', () => this.refresh(), { signal });
    window.visualViewport?.addEventListener('scroll', () => this.refresh(), { signal });
  }

  private renderBubble(view: GuideView, step: GuideStep): void {
    clearTimeout(view.targetDeadline);
    view.targetDeadline = undefined;
    view.step = step;
    view.portal.dataset.step = String(step + 1);
    const title = element('h2', '', steps[step].title);
    title.id = 'feedback-guide-title';
    const summary = element('p', '', steps[step].text);
    summary.id = 'feedback-guide-description';
    view.primary = button(step === 3 ? '完成' : '下一步', 'feedback-guide-primary', () => {
      if (!this.state.current(this.host.context()) || view.bubble.hidden) return;
      if (step === 3) this.complete();
      else if (view.target?.isConnected) view.target.click();
    });
    view.skip = step === 3 ? undefined : button('跳过', 'feedback-guide-skip', () => {
      if (this.state.current(this.host.context())) this.complete();
    });
    const progress = element('div', 'feedback-guide-progress', (step + 1) + ' / 4');
    view.bubble.replaceChildren(element('div', 'feedback-guide-heading', progress, title),
      summary, element('div', 'feedback-guide-actions', view.skip, view.primary));
  }

  private position(step: GuideStep): void {
    const view = this.view;
    if (!view) return;
    const newStep = view.step !== step;
    if (newStep) this.renderBubble(view, step);
    const target = this.findTarget(step);
    const replaced = target !== view.target;
    if (replaced) {
      this.releaseTarget(view);
      view.target = target;
      if (target) {
        view.targetDescription = target.getAttribute('aria-describedby');
        target.setAttribute('aria-describedby', [view.targetDescription, 'feedback-guide-description'].filter(Boolean).join(' '));
        view.resize.observe(target);
        target.scrollIntoView({ block: step === 2 ? 'center' : 'nearest', inline: 'nearest', behavior: 'instant' });
        view.settlingUntil = performance.now() + 320;
      }
    }
    const frame = view.portal.getBoundingClientRect();
    if (target && this.layout(view, target, frame)) {
      clearTimeout(view.targetDeadline);
      view.targetDeadline = undefined;
      if (newStep || replaced || document.activeElement === view.portal) this.focusCurrent(view);
    } else {
      this.cover(view);
      view.targetDeadline ??= setTimeout(() => this.interrupt(), 5000);
    }
    if (performance.now() < view.settlingUntil) this.refresh();
  }

  private layout(view: GuideView, target: HTMLElement, frame: Rect): boolean {
    const rect = target.getBoundingClientRect();
    const clip = target.closest('.settings-sidebar,.settings-scroll')?.getBoundingClientRect() ?? frame;
    const area = {
      left: Math.max(frame.left, clip.left, rect.left),
      top: Math.max(frame.top, clip.top, rect.top),
      right: Math.min(frame.right, clip.right, rect.right),
      bottom: Math.min(frame.bottom, clip.bottom, rect.bottom),
    };
    if (width(area) <= 4 || height(area) <= 4) return false;
    const hole = { left: Math.max(1, area.left - frame.left - 5), top: Math.max(1, area.top - frame.top - 5),
      right: Math.min(width(frame) - 1, area.right - frame.left + 5), bottom: Math.min(height(frame) - 1, area.bottom - frame.top + 5) };
    const bounds = { left: 12, top: 12, right: width(frame) - 12, bottom: height(frame) - 12 };
    view.bubble.hidden = false;
    view.bubble.style.removeProperty('max-height');
    const w = view.bubble.offsetWidth;
    let h = view.bubble.offsetHeight;
    let location = placeBubble(hole, bounds, w, h);
    if (!location) {
      const verticalSpace = Math.floor(Math.max(bounds.bottom - hole.bottom, hole.top - bounds.top) - 32);
      if (verticalSpace >= 96) {
        view.bubble.style.maxHeight = verticalSpace + 'px';
        h = view.bubble.offsetHeight;
        location = placeBubble(hole, bounds, w, h);
      }
    }
    if (!location) return false;
    const { x, y, side } = location;
    const radius = view.step === 0 ? width(hole) / 2 : 13;
    view.shade.style.clipPath = cutout(width(frame), height(frame), hole, radius);
    view.border.hidden = false;
    view.border.style.left = hole.left + 'px';
    view.border.style.top = hole.top + 'px';
    view.border.style.width = width(hole) + 'px';
    view.border.style.height = height(hole) + 'px';
    view.border.style.borderRadius = radius + 'px';
    view.bubble.style.left = x + 'px';
    view.bubble.style.top = y + 'px';
    drawArrow(view.arrow, hole, { left: x, top: y, right: x + w, bottom: y + h }, side);
    return true;
  }

  private cover(view: GuideView): void {
    view.bubble.hidden = true;
    view.border.hidden = true;
    view.shade.style.removeProperty('clip-path');
    view.arrow.removeAttribute('d');
  }

  private focusCurrent(view: GuideView): void {
    const target = !view.bubble.hidden && view.target?.isConnected ? view.target : view.portal;
    target.focus({ preventScroll: true });
  }

  private releaseTarget(view: GuideView): void {
    const target = view.target;
    if (!target) return;
    view.resize.unobserve(target);
    if (view.targetDescription == null) target.removeAttribute('aria-describedby');
    else target.setAttribute('aria-describedby', view.targetDescription);
    view.target = undefined;
  }

  private handleClick = (event: MouseEvent): void => {
    const active = this.state.active;
    const view = this.view;
    if (!active || !view || !(event.target instanceof Node)) return;
    if (!this.state.current(this.host.context())) {
      this.interrupt();
      return;
    }
    if (this.contains(event.target)) return;
    if (!view.bubble.hidden && view.target?.contains(event.target)) {
      if (active.step === 3) this.complete(false);
      else {
        if (active.step === 0) view.openedAccountMenu = true;
        this.state.advance();
        this.cover(view);
        this.focusCurrent(view);
        this.refresh();
      }
      return;
    }
    if (this.host.root.contains(event.target)) {
      event.preventDefault();
      event.stopImmediatePropagation();
    }
  };

  private handleKey = (event: KeyboardEvent): void => {
    if (!this.state.current(this.host.context())) {
      this.interrupt();
      return;
    }
    const view = this.view;
    if (!view) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopImmediatePropagation();
      this.complete();
    } else if (event.key === 'Tab') {
      event.preventDefault();
      event.stopImmediatePropagation();
      if (view.bubble.hidden) return;
      const items = [view.target, view.skip, view.primary].filter((node): node is HTMLButtonElement => !!node?.isConnected);
      const index = items.findIndex(node => node === document.activeElement);
      const next = index < 0 ? (event.shiftKey ? items.length - 1 : 0)
        : (index + (event.shiftKey ? items.length - 1 : 1)) % items.length;
      items[next]?.focus({ preventScroll: true });
    } else if (view.target === document.activeElement && ['ArrowDown', 'ArrowUp', 'ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) {
      event.preventDefault();
      event.stopImmediatePropagation();
    }
  };

  complete(restoreFocus = true): void {
    if (this.disposed) return;
    const first = this.state.complete();
    this.close(restoreFocus);
    if (first) this.persist(0);
  }

  private persist(attempt: number): void {
    void this.host.write().catch(() => {
      if (!this.disposed && attempt < 2) {
        this.retryTimer = setTimeout(() => this.persist(attempt + 1), 400 * (attempt + 1));
      }
    });
  }

  interrupt(): void {
    this.state.interrupt();
    this.close(false);
  }

  private close(restoreFocus: boolean): void {
    cancelAnimationFrame(this.frame);
    this.frame = 0;
    clearTimeout(this.startTimer);
    this.startTimer = undefined;
    const view = this.view;
    if (!view) return;
    clearTimeout(view.targetDeadline);
    view.lifetime.abort();
    this.releaseTarget(view);
    view.resize.disconnect();
    view.portal.remove();
    this.view = undefined;
    if (view.openedAccountMenu) this.host.closeAccountMenu();
    if (restoreFocus && this.host.context().foreground) {
      const selector = steps[view.step === 1 ? 0 : view.step ?? 0].selector;
      this.host.root.querySelector<HTMLElement>(selector)?.focus({ preventScroll: true });
    }
  }

  dispose(): void {
    this.disposed = true;
    clearTimeout(this.retryTimer);
    this.interrupt();
  }
}
