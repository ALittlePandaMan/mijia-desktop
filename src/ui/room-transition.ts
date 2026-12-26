const ROOM_TRANSITION_MS = 320;
const ROOM_INDICATOR_MS = 300;
const ROOM_EASING = 'cubic-bezier(0.22, 1, 0.36, 1)';
const TAB_SCROLL_PADDING = 28;

export interface TabIndicatorMetrics {
  left: number;
  width: number;
  fromId?: string;
}

export interface RoomTransitionSnapshot {
  direction: -1 | 1;
  ghost: HTMLElement;
  contentTop: number;
  contentLeft: number;
  contentWidth: number;
  indicatorFrom?: TabIndicatorMetrics;
}

export interface ActiveRoomTransition {
  cancel(): void;
}

const stripObservers = new Map<HTMLElement, ResizeObserver>();
const indicatorAnimations = new WeakMap<HTMLElement, Animation>();
const sheetCache = new WeakMap<CSSStyleSheet, { count: number; sourceText?: string | null; sheet: CSSStyleSheet }>();
let ghostOverrideSheet: CSSStyleSheet | undefined;

function reducedMotion(): boolean {
  return typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
}

function getGhostOverrideSheet(): CSSStyleSheet | undefined {
  if (typeof CSSStyleSheet === 'undefined') return undefined;
  if (!ghostOverrideSheet) {
    ghostOverrideSheet = new CSSStyleSheet();
    ghostOverrideSheet.replaceSync(`
      :host { display: block; pointer-events: none; contain: layout style; }
      .room-ghost-root { width: 100%; height: 100%; }
      .room-ghost-screen {
        position: static !important;
        width: 100% !important;
        height: auto !important;
        min-height: 0 !important;
        overflow: visible !important;
        padding: 0 !important;
        background: none !important;
        color: inherit;
      }
      .room-ghost-screen::before { display: none !important; }
      .room-ghost-content { width: 100%; animation: none !important; }
    `);
  }
  return ghostOverrideSheet;
}

function adoptedDocumentSheets(): CSSStyleSheet[] {
  if (typeof CSSStyleSheet === 'undefined') return [];
  const sheets: CSSStyleSheet[] = [];
  for (const styleSheet of Array.from(document.styleSheets)) {
    if (styleSheet.disabled) continue;
    try {
      const rules = styleSheet.cssRules;
      const sourceText =
        typeof HTMLStyleElement !== 'undefined' && styleSheet.ownerNode instanceof HTMLStyleElement
          ? styleSheet.ownerNode.textContent
          : undefined;
      const cached = sheetCache.get(styleSheet);
      if (cached && cached.count === rules.length && cached.sourceText === sourceText) {
        sheets.push(cached.sheet);
        continue;
      }
      const copy = new CSSStyleSheet();
      let text = '';
      for (let i = 0; i < rules.length; i++) {
        text += rules[i].cssText + '\n';
      }
      copy.replaceSync(text);
      sheetCache.set(styleSheet, { count: rules.length, sourceText, sheet: copy });
      sheets.push(copy);
    } catch {
      // Ignore cross-origin or unreadable stylesheets.
    }
  }
  const override = getGhostOverrideSheet();
  if (override) sheets.push(override);
  return sheets;
}

function pruneStripObservers(): void {
  for (const [el, observer] of stripObservers) {
    if (!el.isConnected) {
      observer.disconnect();
      stripObservers.delete(el);
    }
  }
}

export function disposeRoomTransition(): void {
  for (const observer of stripObservers.values()) {
    observer.disconnect();
  }
  stripObservers.clear();
}

function measureIndicatorTop(tab: HTMLElement): number {
  const style = getComputedStyle(tab);
  const fontSize = parseFloat(style.fontSize) || 17;
  const gap = parseFloat(style.rowGap) || Math.max(7, Math.min(11, fontSize * 0.45));
  return tab.offsetTop + (tab.offsetHeight + fontSize + gap - 2) / 2;
}

function watchStripResize(strip: HTMLElement): void {
  if (typeof ResizeObserver !== 'undefined' && !stripObservers.has(strip)) {
    const observer = new ResizeObserver(() => {
      if (!strip.isConnected) {
        observer.disconnect();
        stripObservers.delete(strip);
        return;
      }
      syncRoomIndicator(strip);
    });
    observer.observe(strip);
    stripObservers.set(strip, observer);
    void document.fonts?.ready.then(() => {
      if (strip.isConnected) syncRoomIndicator(strip);
    });
  }
}

export function captureRoomIndicator(strip: HTMLElement | null | undefined): TabIndicatorMetrics | undefined {
  if (!strip) return undefined;
  const active = strip.querySelector<HTMLElement>(':scope > .room-tab.active');
  const fromId = active?.dataset.roomId;
  if (strip.classList.contains('has-indicator')) {
    const baseWidth = parseFloat(strip.style.getPropertyValue('--room-indicator-width'));
    if (baseWidth > 0 && typeof getComputedStyle === 'function' && typeof DOMMatrixReadOnly !== 'undefined') {
      const transform = getComputedStyle(strip, '::after').transform;
      if (transform && transform !== 'none') {
        try {
          const matrix = new DOMMatrixReadOnly(transform);
          if (Number.isFinite(matrix.m41) && Number.isFinite(matrix.a) && matrix.a > 0) {
            return { left: matrix.m41, width: baseWidth * matrix.a, fromId };
          }
        } catch {
          // Fall through to layout properties.
        }
      }
    }
    const left = parseFloat(strip.style.getPropertyValue('--room-indicator-x'));
    if (Number.isFinite(left) && Number.isFinite(baseWidth) && baseWidth > 0) {
      return { left, width: baseWidth, fromId };
    }
  }
  if (!active || active.offsetWidth <= 0) return undefined;
  return { left: active.offsetLeft, width: active.offsetWidth, fromId };
}

export function syncRoomIndicator(
  strip: HTMLElement | null | undefined,
  previous?: TabIndicatorMetrics,
  animate = false,
): void {
  pruneStripObservers();
  if (!strip) return;
  const active = strip.querySelector<HTMLElement>(':scope > .room-tab.active');
  if (!active || active.offsetWidth <= 0) {
    indicatorAnimations.get(strip)?.cancel();
    indicatorAnimations.delete(strip);
    strip.classList.remove('has-indicator');
    strip.style.removeProperty('--room-indicator-top');
    strip.style.removeProperty('--room-indicator-width');
    strip.style.removeProperty('--room-indicator-x');
    return;
  }
  watchStripResize(strip);
  strip.classList.add('has-indicator');
  const toLeft = active.offsetLeft;
  const toWidth = active.offsetWidth;
  const top = measureIndicatorTop(active);
  const prevX = strip.style.getPropertyValue('--room-indicator-x');
  const prevWidth = strip.style.getPropertyValue('--room-indicator-width');
  const nextX = `${toLeft}px`;
  const nextWidth = `${toWidth}px`;
  strip.style.setProperty('--room-indicator-top', `${top}px`);
  strip.style.setProperty('--room-indicator-width', nextWidth);
  strip.style.setProperty('--room-indicator-x', nextX);

  if (animate && previous && previous.width > 0 && !reducedMotion() && typeof strip.animate === 'function') {
    const distance = Math.abs(previous.left - toLeft) + Math.abs(previous.width - toWidth);
    indicatorAnimations.get(strip)?.cancel();
    indicatorAnimations.delete(strip);
    if (distance >= 0.5) {
      const scaleX = previous.width / toWidth;
      try {
        const animation = strip.animate(
          [
            { transform: `translate3d(${previous.left}px, 0, 0) scaleX(${scaleX})` },
            { transform: `translate3d(${toLeft}px, 0, 0) scaleX(1)` },
          ],
          { pseudoElement: '::after', duration: ROOM_INDICATOR_MS, easing: ROOM_EASING },
        );
        indicatorAnimations.set(strip, animation);
        const cleanup = () => {
          if (indicatorAnimations.get(strip) === animation) indicatorAnimations.delete(strip);
        };
        void animation.finished.then(cleanup, cleanup);
      } catch {
        // Pseudo-element animations unavailable; CSS target position already applied.
      }
    }
    if (previous.fromId && previous.fromId !== active.dataset.roomId && typeof active.animate === 'function') {
      const prevTab = Array.from(strip.querySelectorAll<HTMLElement>(':scope > .room-tab'))
        .find(tab => tab.dataset.roomId === previous.fromId);
      const inactiveColor = (prevTab && getComputedStyle(prevTab).color) || 'rgba(255, 255, 255, 0.4)';
      const activeColor = getComputedStyle(active).color || '#ffffff';
      if (inactiveColor !== activeColor) {
        active.animate([{ color: inactiveColor }, { color: activeColor }], { duration: 220, easing: ROOM_EASING });
        if (prevTab && typeof prevTab.animate === 'function') {
          prevTab.animate([{ color: activeColor }, { color: inactiveColor }], { duration: 220, easing: ROOM_EASING });
        }
      }
    }
  } else if (animate || (prevX !== '' && prevX !== nextX) || (prevWidth !== '' && prevWidth !== nextWidth)) {
    indicatorAnimations.get(strip)?.cancel();
    indicatorAnimations.delete(strip);
  }

  if (animate) {
    const visibleLeft = strip.scrollLeft;
    const visibleRight = visibleLeft + strip.clientWidth;
    const targetLeft = toLeft;
    const targetRight = toLeft + toWidth;
    let nextScroll = visibleLeft;
    if (targetLeft - TAB_SCROLL_PADDING < visibleLeft) {
      nextScroll = Math.max(0, targetLeft - TAB_SCROLL_PADDING);
    } else if (targetRight + TAB_SCROLL_PADDING > visibleRight) {
      nextScroll = targetRight + TAB_SCROLL_PADDING - strip.clientWidth;
    }
    if (Math.abs(nextScroll - visibleLeft) > 1 && typeof strip.scrollTo === 'function') {
      strip.scrollTo({ left: nextScroll, behavior: reducedMotion() ? 'instant' : 'smooth' });
    }
  }
}

export function roomSlideDirection(strip: HTMLElement | null | undefined, fromId: string, toId: string): -1 | 1 | undefined {
  if (!strip || fromId === toId) return undefined;
  const tabs = Array.from(strip.querySelectorAll<HTMLElement>(':scope > .room-tab'));
  const fromIndex = tabs.findIndex(tab => tab.dataset.roomId === fromId);
  const toIndex = tabs.findIndex(tab => tab.dataset.roomId === toId);
  if (fromIndex < 0 || toIndex < 0 || fromIndex === toIndex) return undefined;
  return toIndex > fromIndex ? 1 : -1;
}

export function freezeMediaInClone(source: HTMLElement, clone: HTMLElement): void {
  // Copy existing canvases BEFORE replacing <video> elements with new <canvas>
  // nodes, otherwise inserted canvases shift the querySelectorAll('canvas') indices.
  const sourceCanvases = source.querySelectorAll('canvas');
  const cloneCanvases = clone.querySelectorAll('canvas');
  for (let i = 0; i < cloneCanvases.length && i < sourceCanvases.length; i++) {
    const src = sourceCanvases[i];
    const dst = cloneCanvases[i];
    if (src.width <= 0 || src.height <= 0) continue;
    try {
      dst.width = src.width;
      dst.height = src.height;
      dst.getContext('2d')?.drawImage(src, 0, 0);
    } catch {
      // Ignore tainted canvas.
    }
  }

  const sourceVideos = source.querySelectorAll('video');
  const cloneVideos = clone.querySelectorAll('video');
  for (let i = 0; i < cloneVideos.length; i++) {
    const cloneVideo = cloneVideos[i];
    const sourceVideo = sourceVideos[i];
    if (sourceVideo && sourceVideo.videoWidth > 0 && sourceVideo.videoHeight > 0) {
      try {
        const canvas = document.createElement('canvas');
        canvas.width = sourceVideo.videoWidth;
        canvas.height = sourceVideo.videoHeight;
        canvas.className = cloneVideo.className;
        canvas.style.cssText = cloneVideo.style.cssText;
        canvas.style.objectFit = getComputedStyle(sourceVideo).objectFit || 'cover';
        const ctx = canvas.getContext('2d');
        if (ctx) {
          ctx.drawImage(sourceVideo, 0, 0, canvas.width, canvas.height);
          cloneVideo.replaceWith(canvas);
          continue;
        }
      } catch {
        // Fall through and remove video element.
      }
    }
    cloneVideo.remove();
  }

  for (const node of clone.querySelectorAll<HTMLElement>('[id],[tabindex],[autofocus]')) {
    node.removeAttribute('id');
    node.removeAttribute('tabindex');
    node.removeAttribute('autofocus');
  }
}

function buildOutgoingGhost(content: HTMLElement, scrollTop: number): HTMLElement | undefined {
  if (typeof content.attachShadow !== 'function') return undefined;
  const host = document.createElement('div');
  host.className = 'room-transition-ghost';
  host.setAttribute('aria-hidden', 'true');

  const shadow = host.attachShadow({ mode: 'closed' });
  const sheets = adoptedDocumentSheets();
  if (sheets.length) {
    shadow.adoptedStyleSheets = sheets;
  }

  const clonedContent = content.cloneNode(true) as HTMLElement;
  clonedContent.classList.add('room-ghost-content');
  freezeMediaInClone(content, clonedContent);
  if (content.offsetHeight > 0) {
    clonedContent.style.minHeight = `${content.offsetHeight}px`;
  }
  if (scrollTop > 0) {
    clonedContent.style.marginTop = `${-scrollTop}px`;
  }

  const screen = document.createElement('div');
  screen.className = 'home-screen room-ghost-screen';
  screen.append(clonedContent);

  const root = document.createElement('div');
  root.className = 'room-ghost-root';
  const theme = document.documentElement.dataset.theme;
  if (theme) root.dataset.theme = theme;
  root.append(screen);

  shadow.append(root);
  return host;
}

export function captureRoomTransition(
  home: HTMLElement | null | undefined,
  fromId: string,
  toId: string,
): RoomTransitionSnapshot | undefined {
  if (!home || fromId === toId) return undefined;
  const strip = home.querySelector<HTMLElement>(':scope > .room-tabs');
  const direction = roomSlideDirection(strip, fromId, toId);
  if (!direction) return undefined;
  const indicatorFrom = captureRoomIndicator(strip);
  if (reducedMotion()) {
    return undefined;
  }
  const content = home.querySelector<HTMLElement>(':scope > .home-content');
  if (!content || content.offsetWidth <= 0) return undefined;
  const ghost = buildOutgoingGhost(content, home.scrollTop);
  if (!ghost) return undefined;
  return {
    direction,
    ghost,
    contentTop: content.offsetTop,
    contentLeft: content.offsetLeft,
    contentWidth: content.offsetWidth,
    indicatorFrom,
  };
}

export function playRoomTransition(
  home: HTMLElement | null | undefined,
  snapshot: RoomTransitionSnapshot,
): ActiveRoomTransition | undefined {
  if (!home || reducedMotion()) return undefined;
  const incoming = home.querySelector<HTMLElement>(':scope > .home-content');
  if (!incoming || typeof incoming.animate !== 'function') return undefined;

  const contentTop = incoming.offsetTop || snapshot.contentTop;
  const contentLeft = incoming.offsetLeft || snapshot.contentLeft;
  const contentWidth = incoming.offsetWidth || snapshot.contentWidth;
  const stride = Math.max(contentWidth + 32, Math.round(home.clientWidth));
  const clipHeight = Math.max(home.clientHeight - contentTop, incoming.offsetHeight, 0);

  const ghost = snapshot.ghost;
  ghost.style.position = 'absolute';
  ghost.style.top = `${contentTop}px`;
  ghost.style.left = `${contentLeft}px`;
  ghost.style.width = `${contentWidth}px`;
  if (clipHeight > 0) ghost.style.height = `${clipHeight}px`;
  ghost.style.overflow = 'hidden';
  ghost.style.pointerEvents = 'none';
  ghost.style.zIndex = '2';
  ghost.style.willChange = 'transform';

  home.append(ghost);

  incoming.style.willChange = 'transform';
  const offset = snapshot.direction * stride;
  const timing: KeyframeAnimationOptions = { duration: ROOM_TRANSITION_MS, easing: ROOM_EASING };

  const outAnimation = ghost.animate(
    [
      { transform: 'translate3d(0, 0, 0)' },
      { transform: `translate3d(${-offset}px, 0, 0)` },
    ],
    timing,
  );
  const inAnimation = incoming.animate(
    [
      { transform: `translate3d(${offset}px, 0, 0)` },
      { transform: 'translate3d(0, 0, 0)' },
    ],
    timing,
  );

  let finished = false;
  const motion = typeof matchMedia === 'function' ? matchMedia('(prefers-reduced-motion: reduce)') : undefined;
  const cleanup = () => {
    if (finished) return;
    finished = true;
    motion?.removeEventListener('change', onReduce);
    outAnimation.cancel();
    inAnimation.cancel();
    ghost.remove();
    incoming.style.removeProperty('will-change');
  };
  const onReduce = () => {
    if (motion?.matches) cleanup();
  };
  motion?.addEventListener('change', onReduce);
  void Promise.allSettled([outAnimation.finished, inAnimation.finished]).then(cleanup);

  return { cancel: cleanup };
}
