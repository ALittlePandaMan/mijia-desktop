import { FeedbackGuideState, type GuideContext, type GuideStep } from '../feedback-guide-state';
import { button, element } from './dom';
import './feedback-guide.css';

const steps = [
  { selector: '.home-screen .home-account', title: '设备问题反馈', text: '设备控制异常或未适配？点这里打开菜单。' },
  { selector: '.account-menu [data-focus-key="account-menu-settings"]', title: '打开设置', text: '点击「设置」，进入应用设置页面。' },
  { selector: '#settings-nav-about', title: '进入关于', text: '在设置中找到「关于」。' },
  { selector: '[data-focus-key="device-feedback"]', title: '问题反馈', text: '遇到设备显示或控制异常时，点这里选择设备即可反馈。' },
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

function placeBubble(target: Rect, viewport: Rect, w: number, h: number) {
  const gap = 10;
  const x = clamp((target.left + target.right - w) / 2, viewport.left, viewport.right - w);
  const y = clamp((target.top + target.bottom - h) / 2, viewport.top, viewport.bottom - h);
  if (target.bottom + gap + h <= viewport.bottom) return { x, y: target.bottom + gap };
  if (target.right + gap + w <= viewport.right) return { x: target.right + gap, y };
  if (target.left - gap - w >= viewport.left) return { x: target.left - gap - w, y };
  if (target.top - gap - h >= viewport.top) return { x, y: target.top - gap - h };
}

interface GuideView {
  portal: HTMLElement;
  lifetime: AbortController;
  resize: ResizeObserver;
  bubble: HTMLElement;
  border: HTMLElement;
  shades: HTMLElement[];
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
    const shades = Array.from({ length: 4 }, () => element('div', 'feedback-guide-shade'));
    const border = element('div', 'feedback-guide-outline');
    const bubble = element('section', 'feedback-guide-bubble');
    bubble.setAttribute('role', 'region');
    bubble.setAttribute('aria-labelledby', 'feedback-guide-title');
    bubble.setAttribute('aria-describedby', 'feedback-guide-description');
    const portal = element('div', 'feedback-guide', ...shades, border, bubble);
    portal.tabIndex = -1;
    const view: GuideView = { portal, lifetime, resize, bubble, border, shades, settlingUntil: 0, openedAccountMenu: false };
    this.view = view;
    portal.addEventListener('click', event => event.stopPropagation(), { signal });
    for (const shade of shades) {
      shade.setAttribute('aria-hidden', 'true');
      shade.addEventListener('pointerdown', event => event.preventDefault(), { signal });
    }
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
    view.bubble.replaceChildren(element('div', 'feedback-guide-progress', (step + 1) + ' / 4'),
      title, summary, element('div', 'feedback-guide-actions', view.skip, view.primary));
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
        target.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' });
        view.settlingUntil = performance.now() + 320;
      }
    }
    const frame = view.portal.getBoundingClientRect();
    if (target && this.layout(view, target, frame)) {
      clearTimeout(view.targetDeadline);
      view.targetDeadline = undefined;
      if (newStep || replaced || document.activeElement === view.portal) this.focusCurrent(view);
    } else {
      this.cover(view, frame);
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
    const hole = { left: Math.max(frame.left, area.left - 6), top: Math.max(frame.top, area.top - 6),
      right: Math.min(frame.right, area.right + 6), bottom: Math.min(frame.bottom, area.bottom + 6) };
    const bounds = { left: frame.left + 12, top: frame.top + 12, right: frame.right - 12, bottom: frame.bottom - 12 };
    view.bubble.hidden = false;
    view.bubble.style.removeProperty('max-height');
    const bubbleWidth = view.bubble.offsetWidth;
    let location = placeBubble(hole, bounds, bubbleWidth, view.bubble.offsetHeight);
    if (!location) {
      const verticalSpace = Math.floor(Math.max(bounds.bottom - hole.bottom, hole.top - bounds.top) - 10);
      if (verticalSpace >= 96) {
        view.bubble.style.maxHeight = verticalSpace + 'px';
        location = placeBubble(hole, bounds, bubbleWidth, view.bubble.offsetHeight);
      }
    }
    if (!location) return false;
    view.border.hidden = false;
    view.bubble.style.left = (location.x - frame.left) + 'px';
    view.bubble.style.top = (location.y - frame.top) + 'px';
    this.draw(view, frame, hole);
    return true;
  }

  private draw(view: GuideView, frame: Rect, hole: Rect): void {
    const shades = [
      { ...frame, bottom: hole.top },
      { ...frame, top: hole.top, bottom: hole.bottom, right: hole.left },
      { ...frame, top: hole.top, bottom: hole.bottom, left: hole.right },
      { ...frame, top: hole.bottom },
    ];
    const setRect = (node: HTMLElement, rect: Rect) => {
      node.style.left = (rect.left - frame.left) + 'px';
      node.style.top = (rect.top - frame.top) + 'px';
      node.style.width = width(rect) + 'px';
      node.style.height = height(rect) + 'px';
    };
    view.shades.forEach((shade, index) => setRect(shade, shades[index]));
    setRect(view.border, hole);
  }

  private cover(view: GuideView, frame = view.portal.getBoundingClientRect()): void {
    view.bubble.hidden = true;
    view.border.hidden = true;
    this.draw(view, frame, { ...frame, bottom: frame.top, right: frame.left });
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
