import {afterEach, beforeEach, describe, expect, it, vi} from 'vitest';
import {loginPage} from './login-page';

class FakeEl extends EventTarget {
  readonly tagName: string;
  className = '';
  type = '';
  value = '';
  disabled = false;
  textContent = '';
  innerHTML = '';
  tabIndex = 0;
  id = '';
  isConnected = true;
  offsetWidth = 160;
  offsetHeight = 160;
  readonly dataset: Record<string, string> = {};
  readonly style: Record<string, string> = {};
  readonly children: FakeEl[] = [];
  readonly attributes = new Map<string, string>();
  parentNode: FakeEl | null = null;
  constructor(tag: string) {
    super();
    this.tagName = tag.toUpperCase();
  }
  get classList() {
    const tokens = () => this.className.split(/\s+/).filter(Boolean);
    return {
      add: (...names: string[]) => {
        const set = new Set(tokens());
        for (const n of names) set.add(n);
        this.className = [...set].join(' ');
      },
      remove: (...names: string[]) => {
        const set = new Set(tokens());
        for (const n of names) set.delete(n);
        this.className = [...set].join(' ');
      },
      toggle: (name: string, force?: boolean) => {
        const set = new Set(tokens());
        const next = force ?? !set.has(name);
        if (next) set.add(name);
        else set.delete(name);
        this.className = [...set].join(' ');
        return next;
      },
      contains: (name: string) => tokens().includes(name),
      [Symbol.iterator]: () => tokens()[Symbol.iterator](),
    };
  }
  setAttribute(name: string, value: string): void {
    this.attributes.set(name, value);
    if (name === 'class') this.className = value;
  }
  removeAttribute(name: string): void {
    this.attributes.delete(name);
  }
  append(...nodes: Array<FakeEl | string>): void {
    for (const node of nodes) {
      if (typeof node === 'string') this.textContent += node;
      else {
        node.parentNode = this;
        this.children.push(node);
      }
    }
  }
  remove(): void {
    if (!this.parentNode) return;
    const idx = this.parentNode.children.indexOf(this);
    if (idx >= 0) this.parentNode.children.splice(idx, 1);
    this.parentNode = null;
  }
  closest(): null {
    return null;
  }
  contains(target: unknown): boolean {
    if (target === this) return true;
    return this.children.some(child => child.contains(target));
  }
  getBoundingClientRect() {
    return {left: 40, top: 80, right: 200, bottom: 116, width: 160, height: 36};
  }
  scrollIntoView(): void {}
  focus(): void {}
  click(): void {
    this.dispatchEvent(new Event('click'));
  }
  querySelectorAll(selector: string): FakeEl[] {
    const classMatch = selector.match(/\.([a-zA-Z0-9_-]+)/);
    const wanted = classMatch?.[1];
    const results: FakeEl[] = [];
    const walk = (node: FakeEl) => {
      for (const child of node.children) {
        if (!wanted || child.classList.contains(wanted)) results.push(child);
        walk(child);
      }
    };
    walk(this);
    return results;
  }
  find(predicate: (el: FakeEl) => boolean): FakeEl | undefined {
    if (predicate(this)) return this;
    for (const child of this.children) {
      const hit = child.find(predicate);
      if (hit) return hit;
    }
    return undefined;
  }
}

const REGIONS = [
  ['cn', '中国大陆'],
  ['de', '欧洲'],
  ['us', '美国'],
  ['sg', '新加坡'],
] as const;

describe('loginPage region selector', () => {
  const prevDoc = globalThis.document;
  const prevWin = globalThis.window;
  const prevMutation = globalThis.MutationObserver;
  const prevResize = globalThis.ResizeObserver;
  let body: FakeEl;

  beforeEach(() => {
    body = new FakeEl('body');
    const docTarget = new EventTarget();
    (globalThis as unknown as {document: unknown}).document = Object.assign(docTarget, {
      body,
      createElement: (tag: string) => new FakeEl(tag),
      createElementNS: (_ns: string, tag: string) => new FakeEl(tag),
    });
    const winTarget = new EventTarget();
    (globalThis as unknown as {window: unknown}).window = Object.assign(winTarget, {
      innerWidth: 1280,
      innerHeight: 720,
    });
    (globalThis as unknown as {innerWidth: number}).innerWidth = 1280;
    (globalThis as unknown as {innerHeight: number}).innerHeight = 720;
    (globalThis as unknown as {MutationObserver: unknown}).MutationObserver = class {
      observe() {}
      disconnect() {}
    };
    (globalThis as unknown as {ResizeObserver: unknown}).ResizeObserver = class {
      observe() {}
      disconnect() {}
    };
  });

  afterEach(() => {
    (globalThis as unknown as {document: unknown}).document = prevDoc;
    (globalThis as unknown as {window: unknown}).window = prevWin;
    (globalThis as unknown as {MutationObserver: unknown}).MutationObserver = prevMutation;
    (globalThis as unknown as {ResizeObserver: unknown}).ResizeObserver = prevResize;
  });

  it('uses the shared dropdownSelect control, shows active region, and updates on selection', () => {
    const changeRegion = vi.fn();
    const view = loginPage({
      qrState: 'idle',
      region: 'sg',
      regions: REGIONS,
      changeRegion,
      startQr: vi.fn(),
      cancelQr: vi.fn(),
    }) as unknown as FakeEl;
    const regionBox = view.find(el => el.classList.contains('account-region'))!;
    expect(regionBox.parentNode?.classList.contains('account-layout')).toBe(true);
    expect(regionBox.children).toHaveLength(1);
    const trigger = view.find(el => el.classList.contains('account-region-select'))!;
    expect(trigger).toBeTruthy();
    expect(trigger.tagName).toBe('BUTTON');
    expect(trigger.classList.contains('dropdown-select')).toBe(true);
    expect(trigger.attributes.get('role')).toBe('combobox');
    expect(trigger.value).toBe('sg');
    expect(trigger.find(el => el.classList.contains('dropdown-value'))?.textContent).toBe('新加坡');

    trigger.click();
    const popup = body.find(el => el.classList.contains('dropdown-popup'))!;
    expect(popup).toBeTruthy();
    const items = popup.querySelectorAll('.dropdown-item');
    expect(items.map(i => [i.value, i.find(el => el.classList.contains('dropdown-item-label'))?.textContent])).toEqual([
      ['cn', '中国大陆'],
      ['de', '欧洲'],
      ['us', '美国'],
      ['sg', '新加坡'],
    ]);

    items[1].click();
    expect(changeRegion).toHaveBeenCalledWith('de');
    expect(trigger.value).toBe('de');
  });

  it('disables the shared dropdown trigger while a QR request is loading', () => {
    const view = loginPage({
      qrState: 'loading',
      region: 'cn',
      regions: REGIONS,
      changeRegion: vi.fn(),
      startQr: vi.fn(),
      cancelQr: vi.fn(),
    }) as unknown as FakeEl;
    const trigger = view.find(el => el.classList.contains('account-region-select'))!;
    expect(trigger.disabled).toBe(true);
  });
});
