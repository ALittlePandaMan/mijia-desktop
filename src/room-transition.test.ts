import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  captureRoomIndicator,
  disposeRoomTransition,
  freezeMediaInClone,
  roomSlideDirection,
  syncRoomIndicator,
} from './ui/room-transition';

function makeFakeStrip(tabs: { id: string; left: number; width: number; active?: boolean }[]) {
  const children: FakeNode[] = [];
  const classes = new Set<string>();
  const styleProps = new Map<string, string>();
  const scrollTo = vi.fn();
  const stripAnimate = vi.fn((_frames?: Keyframe[], _options?: KeyframeAnimationOptions) => ({
    cancel: vi.fn(),
    finished: Promise.resolve(),
  }));

  class FakeNode {
    className = '';
    dataset: Record<string, string> = {};
    offsetLeft = 0;
    offsetTop = 0;
    offsetWidth = 0;
    offsetHeight = 52;
    isConnected = true;
    animate = vi.fn((_frames?: Keyframe[], _options?: KeyframeAnimationOptions) => ({
      cancel: vi.fn(),
      finished: Promise.resolve(),
    }));
  }

  for (const spec of tabs) {
    const node = new FakeNode();
    node.className = spec.active ? 'room-tab active' : 'room-tab';
    node.dataset.roomId = spec.id;
    node.offsetLeft = spec.left;
    node.offsetWidth = spec.width;
    children.push(node);
  }

  const strip = {
    scrollLeft: 0,
    clientLeft: 0,
    clientWidth: 260,
    isConnected: true,
    scrollTo,
    animate: stripAnimate,
    style: {
      setProperty: (name: string, value: string) => styleProps.set(name, value),
      getPropertyValue: (name: string) => styleProps.get(name) ?? '',
      removeProperty: (name: string) => { styleProps.delete(name); },
    },
    classList: {
      add: (c: string) => classes.add(c),
      remove: (c: string) => classes.delete(c),
      contains: (c: string) => classes.has(c),
    },
    querySelectorAll: (sel: string) => {
      if (sel === ':scope > .room-tab') return children;
      return [];
    },
    querySelector: (sel: string) => {
      if (sel === ':scope > .room-tab.active') return children.find(c => c.className.includes('active')) ?? null;
      const match = sel.match(/data-room-id="([^"]+)"/);
      if (match) return children.find(c => c.dataset.roomId === match[1]) ?? null;
      return null;
    },
  };

  return { strip: strip as unknown as HTMLElement, children, classes, styleProps, scrollTo, stripAnimate };
}

describe('room transition direction and sliding ::after tab indicator', () => {
  afterEach(() => {
    disposeRoomTransition();
    vi.unstubAllGlobals();
  });

  it('derives slide direction from rendered tab order', () => {
    const { strip } = makeFakeStrip([
      { id: '@scenes', left: 8, width: 34 },
      { id: '*', left: 66, width: 34, active: true },
      { id: 'r1', left: 124, width: 34 },
      { id: 'r2', left: 182, width: 85 },
    ]);
    expect(roomSlideDirection(strip, '*', 'r2')).toBe(1);
    expect(roomSlideDirection(strip, 'r2', '@scenes')).toBe(-1);
    expect(roomSlideDirection(strip, '*', '*')).toBeUndefined();
    expect(roomSlideDirection(strip, '*', 'missing')).toBeUndefined();
  });

  it('positions, animates ::after and scrolls without inserting extra child elements into .room-tabs', () => {
    const { strip, children, classes, styleProps, scrollTo, stripAnimate } = makeFakeStrip([
      { id: '@scenes', left: 8, width: 34 },
      { id: '*', left: 66, width: 34, active: true },
      { id: 'r2', left: 260, width: 90 },
    ]);
    vi.stubGlobal('document', { fonts: undefined });
    vi.stubGlobal('getComputedStyle', (el: { className?: string }) => ({
      fontSize: '17px',
      rowGap: '8px',
      color: el?.className?.includes('active') ? 'rgb(255, 255, 255)' : 'rgba(255, 255, 255, 0.4)',
      transform: 'none',
    }));
    vi.stubGlobal('matchMedia', () => ({ matches: false }));

    syncRoomIndicator(strip);
    expect(classes.has('has-indicator')).toBe(true);
    expect(children.length).toBe(3);
    expect(styleProps.get('--room-indicator-width')).toBe('34px');
    expect(styleProps.get('--room-indicator-x')).toBe('66px');

    const previous = captureRoomIndicator(strip);
    expect(previous).toEqual({ left: 66, width: 34, fromId: '*' });

    // Switch active tab to r2 (partially beyond the 260px viewport)
    children[1].className = 'room-tab';
    children[2].className = 'room-tab active';
    syncRoomIndicator(strip, previous, true);

    expect(children.length).toBe(3);
    expect(styleProps.get('--room-indicator-width')).toBe('90px');
    expect(styleProps.get('--room-indicator-x')).toBe('260px');
    expect(stripAnimate).toHaveBeenCalledTimes(1);
    const keyframes = stripAnimate.mock.calls[0]?.[0] as Keyframe[];
    const options = stripAnimate.mock.calls[0]?.[1] as KeyframeAnimationOptions;
    expect(options.pseudoElement).toBe('::after');
    expect(String(keyframes[0].transform)).toContain('translate3d(66px, 0, 0) scaleX(');
    expect(keyframes[1].transform).toBe('translate3d(260px, 0, 0) scaleX(1)');
    expect(scrollTo).toHaveBeenCalledWith({ left: 118, behavior: 'smooth' });
  });

  it('skips animation when prefers-reduced-motion is enabled', () => {
    const { strip, scrollTo, stripAnimate } = makeFakeStrip([
      { id: '*', left: 66, width: 34 },
      { id: 'r2', left: 260, width: 90, active: true },
    ]);
    vi.stubGlobal('document', { fonts: undefined });
    vi.stubGlobal('getComputedStyle', () => ({ fontSize: '17px', rowGap: '8px', color: 'rgb(255, 255, 255)', transform: 'none' }));
    vi.stubGlobal('matchMedia', () => ({ matches: true }));

    syncRoomIndicator(strip, { left: 66, width: 34, fromId: '*' }, true);
    expect(stripAnimate).not.toHaveBeenCalled();
    expect(scrollTo).toHaveBeenCalledWith({ left: 118, behavior: 'instant' });
  });

  it('prunes detached strip ResizeObservers and cancels stale indicator animations only on real geometry changes', () => {
    const observers: { target?: Element; disconnect: ReturnType<typeof vi.fn>; cb: ResizeObserverCallback }[] = [];
    class FakeResizeObserver {
      disconnect = vi.fn();
      target?: Element;
      constructor(cb: ResizeObserverCallback) {
        observers.push({ disconnect: this.disconnect, cb });
      }
      observe(target: Element) {
        this.target = target;
        observers[observers.length - 1].target = target;
      }
      unobserve() {}
    }
    vi.stubGlobal('ResizeObserver', FakeResizeObserver);
    vi.stubGlobal('document', { fonts: undefined });
    vi.stubGlobal('getComputedStyle', (el: { className?: string }) => ({
      fontSize: '17px',
      rowGap: '8px',
      color: el?.className?.includes('active') ? 'rgb(255, 255, 255)' : 'rgba(255, 255, 255, 0.4)',
      transform: 'none',
    }));
    vi.stubGlobal('matchMedia', () => ({ matches: false }));

    const first = makeFakeStrip([
      { id: '*', left: 10, width: 34 },
      { id: 'r1', left: 70, width: 50, active: true },
    ]);
    syncRoomIndicator(first.strip, { left: 10, width: 34, fromId: '*' }, true);
    const anim = first.stripAnimate.mock.results[0]?.value as { cancel: ReturnType<typeof vi.fn> };
    expect(observers.length).toBe(1);

    // Initial ResizeObserver tick with unchanged geometry must NOT cancel the running animation.
    observers[0].cb([], {} as ResizeObserver);
    expect(anim.cancel).not.toHaveBeenCalled();

    // Actual resize shifts active tab position -> stale animation IS cancelled.
    first.children[1].offsetLeft = 95;
    observers[0].cb([], {} as ResizeObserver);
    expect(anim.cancel).toHaveBeenCalledTimes(1);

    // Detach first strip and render a new one -> first observer is disconnected immediately.
    (first.strip as unknown as { isConnected: boolean }).isConnected = false;
    const second = makeFakeStrip([{ id: '*', left: 10, width: 34, active: true }]);
    syncRoomIndicator(second.strip);
    expect(observers[0].disconnect).toHaveBeenCalledTimes(1);
    expect(observers.length).toBe(2);
    expect(observers[1].disconnect).not.toHaveBeenCalled();

    // Navigating away from home (null strip) prunes detached second strip too.
    (second.strip as unknown as { isConnected: boolean }).isConnected = false;
    syncRoomIndicator(null);
    expect(observers[1].disconnect).toHaveBeenCalledTimes(1);
  });

  it('freezes existing canvases before replacing videos so canvas indices never shift', () => {
    const drawLog: { target: string; source: unknown }[] = [];
    const makeCanvas = (name: string, width = 0, height = 0) => ({
      tagName: 'CANVAS',
      width,
      height,
      className: '',
      style: { cssText: '', objectFit: '' },
      getContext: () => ({
        drawImage: (source: unknown) => drawLog.push({ target: name, source }),
      }),
    });
    const srcVideo = { tagName: 'VIDEO', videoWidth: 320, videoHeight: 180 };
    const srcCanvas = makeCanvas('src-chart', 200, 100);
    const dstCanvas = makeCanvas('dst-chart', 0, 0);
    const cloneNodes: unknown[] = [];
    const cloneVideo = {
      tagName: 'VIDEO',
      className: 'camera-video',
      style: { cssText: '' },
      replaceWith: (replacement: unknown) => { cloneNodes.unshift(replacement); },
      remove: vi.fn(),
    };
    cloneNodes.push(dstCanvas);

    vi.stubGlobal('document', {
      createElement: (tag: string) => (tag === 'canvas' ? makeCanvas('frozen-video') : {}),
    });
    vi.stubGlobal('getComputedStyle', () => ({ objectFit: 'contain' }));

    const source = {
      querySelectorAll: (sel: string) =>
        sel === 'video' ? [srcVideo] : sel === 'canvas' ? [srcCanvas] : [],
    } as unknown as HTMLElement;
    const clone = {
      querySelectorAll: (sel: string) =>
        sel === 'video'
          ? [cloneVideo]
          : sel === 'canvas'
            ? cloneNodes.filter((n): n is { tagName: string } => (n as { tagName?: string }).tagName === 'CANVAS')
            : [],
    } as unknown as HTMLElement;

    freezeMediaInClone(source, clone);
    expect(drawLog).toEqual([
      { target: 'dst-chart', source: srcCanvas },
      { target: 'frozen-video', source: srcVideo },
    ]);
    expect(dstCanvas.width).toBe(200);
    expect(dstCanvas.height).toBe(100);
  });
});
