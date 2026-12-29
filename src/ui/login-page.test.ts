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
  readonly children: FakeEl[] = [];
  readonly attributes = new Map<string, string>();
  constructor(tag: string) {
    super();
    this.tagName = tag.toUpperCase();
  }
  get classList(): string[] {
    return this.className.split(/\s+/).filter(Boolean);
  }
  get options(): FakeEl[] {
    return this.children.filter(c => c.tagName === 'OPTION');
  }
  setAttribute(name: string, value: string): void {
    this.attributes.set(name, value);
    if (name === 'class') this.className = value;
  }
  append(...nodes: Array<FakeEl | string>): void {
    for (const node of nodes) {
      if (typeof node === 'string') this.textContent += node;
      else this.children.push(node);
    }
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
  beforeEach(() => {
    (globalThis as unknown as {document: unknown}).document = {
      createElement: (tag: string) => new FakeEl(tag),
      createElementNS: (_ns: string, tag: string) => new FakeEl(tag),
    };
  });
  afterEach(() => {
    (globalThis as unknown as {document: unknown}).document = prevDoc;
  });

  it('renders available regions, reflects active selection, and notifies on change', () => {
    const changeRegion = vi.fn();
    const view = loginPage({
      qrState: 'idle',
      region: 'sg',
      regions: REGIONS,
      changeRegion,
      startQr: vi.fn(),
      cancelQr: vi.fn(),
    }) as unknown as FakeEl;
    const select = view.find(el => el.className === 'account-region-select')!;
    expect(select).toBeTruthy();
    expect(select.value).toBe('sg');
    expect(select.options.map(o => [o.value, o.textContent])).toEqual([
      ['cn', '中国大陆'],
      ['de', '欧洲'],
      ['us', '美国'],
      ['sg', '新加坡'],
    ]);
    select.value = 'de';
    select.dispatchEvent(new Event('change'));
    expect(changeRegion).toHaveBeenCalledWith('de');
  });

  it('disables region selection while a QR request is loading', () => {
    const view = loginPage({
      qrState: 'loading',
      region: 'cn',
      regions: REGIONS,
      changeRegion: vi.fn(),
      startQr: vi.fn(),
      cancelQr: vi.fn(),
    }) as unknown as FakeEl;
    const select = view.find(el => el.className === 'account-region-select')!;
    expect(select.disabled).toBe(true);
  });
});
