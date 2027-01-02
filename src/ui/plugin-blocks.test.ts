import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { blocks } from '../../packages/plugin-sdk/blocks';
import type { BlockNode } from '../../packages/plugin-sdk/index.d.ts';
import type { PluginCardSnapshot } from '../plugin-card-snapshot';
import { PluginV3CardsStore, pluginV3 } from '../plugin-v3';
import { PluginBlockTreeController, resolveCurveYStep } from './plugin-blocks';
import {
  createPluginV3DetailStage,
  formatPluginNotifyToast,
  renderPluginV3Card,
  updatePluginV3Card,
} from './plugin-v3-host';
import { clearToast } from './toast';
import {
  LEGACY_PLUGIN_API_MESSAGE,
  formatPluginActionError,
  pluginsSettings,
  type PluginSettingsApi,
} from './plugins-settings';
import type { PluginV3Summary } from '../plugin-v3';

class MiniNode extends EventTarget {
  readonly tagName: string;
  readonly namespaceURI = 'http://www.w3.org/1999/xhtml';
  readonly attributes = new Map<string, string>();
  readonly dataset: Record<string, string> = {};
  readonly style: Record<string, unknown> = {
    setProperty(k: string, v: string) {
      (this as Record<string, unknown>)[k] = v;
    },
  };
  readonly children: MiniNode[] = [];
  readonly childNodes: MiniNode[] = [];
  parentElement: MiniNode | null = null;
  parentNode: MiniNode | null = null;
  className = '';
  type = '';
  value = '';
  checked = false;
  disabled = false;
  hidden = false;
  tabIndex = 0;
  placeholder = '';
  min = '';
  max = '';
  step = '';
  src = '';
  alt = '';
  decoding = '';
  loading = '';
  width = 0;
  height = 0;
  isConnected = true;
  private _text = '';

  readonly classList = {
    add: (...names: string[]) => {
      const set = new Set(this.className.split(/\s+/).filter(Boolean));
      for (const n of names) set.add(n);
      this.className = [...set].join(' ');
    },
    remove: (...names: string[]) => {
      const set = new Set(this.className.split(/\s+/).filter(Boolean));
      for (const n of names) set.delete(n);
      this.className = [...set].join(' ');
    },
    toggle: (name: string, force?: boolean) => {
      const set = new Set(this.className.split(/\s+/).filter(Boolean));
      const has = set.has(name);
      const next = force ?? !has;
      if (next) set.add(name);
      else set.delete(name);
      this.className = [...set].join(' ');
      return next;
    },
    contains: (name: string) => this.className.split(/\s+/).includes(name),
    [Symbol.iterator]: () => this.className.split(/\s+/).filter(Boolean)[Symbol.iterator](),
  };

  constructor(tag: string) {
    super();
    this.tagName = tag.toUpperCase();
  }

  get valueAsNumber(): number {
    return Number(this.value);
  }

  get ownerDocument(): Document {
    return globalThis.document;
  }

  getClientRects(): unknown[] {
    return this.hidden ? [] : [{}];
  }

  get firstChild(): MiniNode | null {
    return this.childNodes[0] ?? null;
  }

  get lastElementChild(): MiniNode | null {
    return this.children[this.children.length - 1] ?? null;
  }

  get textContent(): string {
    if (this.childNodes.length === 0) return this._text;
    return this.childNodes.map((c) => c.textContent).join('');
  }

  set textContent(val: string) {
    this._text = String(val ?? '');
    this.children.length = 0;
    this.childNodes.length = 0;
  }

  private wrap(item: unknown): MiniNode | null {
    if (item === null || item === undefined || item === false) return null;
    if (item instanceof MiniNode) return item;
    const txt = new MiniNode('#text');
    txt._text = String(item);
    return txt;
  }

  private detach(node: MiniNode): void {
    if (node.parentNode) {
      const p = node.parentNode;
      const idx = p.childNodes.indexOf(node);
      if (idx >= 0) p.childNodes.splice(idx, 1);
      const eidx = p.children.indexOf(node);
      if (eidx >= 0) p.children.splice(eidx, 1);
    }
    node.parentElement = this;
    node.parentNode = this;
  }

  append(...items: unknown[]): void {
    for (const raw of items) {
      const node = this.wrap(raw);
      if (!node) continue;
      this.detach(node);
      this.childNodes.push(node);
      if (node.tagName !== '#TEXT') this.children.push(node);
    }
  }

  prepend(...items: unknown[]): void {
    const wrapped = items.map((i) => this.wrap(i)).filter((n): n is MiniNode => n !== null);
    for (let i = wrapped.length - 1; i >= 0; i--) {
      const node = wrapped[i];
      this.detach(node);
      this.childNodes.unshift(node);
      if (node.tagName !== '#TEXT') this.children.unshift(node);
    }
  }

  insertBefore(node: MiniNode, ref: MiniNode | null): MiniNode {
    this.detach(node);
    if (!ref) {
      this.childNodes.push(node);
      if (node.tagName !== '#TEXT') this.children.push(node);
      return node;
    }
    const ci = this.childNodes.indexOf(ref);
    if (ci >= 0) this.childNodes.splice(ci, 0, node);
    else this.childNodes.push(node);
    if (node.tagName !== '#TEXT') {
      const ei = this.children.indexOf(ref);
      if (ei >= 0) this.children.splice(ei, 0, node);
      else this.children.push(node);
    }
    return node;
  }

  after(...items: unknown[]): void {
    const parent = this.parentNode;
    if (!parent) return;
    const nextIdx = parent.childNodes.indexOf(this) + 1;
    const ref = parent.childNodes[nextIdx] ?? null;
    for (const raw of items) {
      const node = this.wrap(raw);
      if (node) parent.insertBefore(node, ref);
    }
  }

  replaceChildren(...items: unknown[]): void {
    for (const c of this.childNodes) {
      c.parentElement = null;
      c.parentNode = null;
    }
    this.childNodes.length = 0;
    this.children.length = 0;
    this._text = '';
    this.append(...items);
  }

  replaceWith(...items: unknown[]): void {
    const parent = this.parentNode;
    if (!parent) return;
    for (const raw of items) {
      const node = this.wrap(raw);
      if (node) parent.insertBefore(node, this);
    }
    this.remove();
  }

  matches(selector: string): boolean {
    return selector
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean)
      .some((part) => this.matchesSimple(part));
  }

  closest(selector: string): MiniNode | null {
    let cur: MiniNode | null = this;
    while (cur) {
      if (cur.matches(selector)) return cur;
      cur = cur.parentElement;
    }
    return null;
  }

  remove(): void {
    if (!this.parentNode) return;
    const p = this.parentNode;
    const ci = p.childNodes.indexOf(this);
    if (ci >= 0) p.childNodes.splice(ci, 1);
    const ei = p.children.indexOf(this);
    if (ei >= 0) p.children.splice(ei, 1);
    this.parentElement = null;
    this.parentNode = null;
  }

  contains(other: unknown): boolean {
    if (other === this) return true;
    return this.childNodes.some((c) => c.contains(other));
  }

  isEqualNode(other: unknown): boolean {
    return other === this;
  }

  setAttribute(name: string, value: string): void {
    this.attributes.set(name, String(value));
  }

  getAttribute(name: string): string | null {
    return this.attributes.get(name) ?? null;
  }

  removeAttribute(name: string): void {
    this.attributes.delete(name);
  }

  click(): void {
    if (!this.disabled) this.dispatchEvent(new Event('click'));
  }

  focus(): void {}

  showModal(): void {
    this.setAttribute('open', '');
  }

  close(): void {
    this.removeAttribute('open');
  }

  getContext(): Record<string, unknown> {
    return {
      fillStyle: '',
      fillRect: () => {},
    };
  }

  private matchesSimple(sel: string): boolean {
    const parts = sel.trim().split(/\s+/);
    const tail = parts[parts.length - 1];
    if (tail === '[title]') return this.attributes.has('title');
    const attrEq = tail.match(/^([a-z0-9-]*)?\[([a-z0-9-]+)(?:="([^"]*)")?\]$/i);
    if (attrEq) {
      const [, tag, attr, val] = attrEq;
      if (tag && this.tagName !== tag.toUpperCase()) return false;
      if (attr.startsWith('data-')) {
        const camel = attr
          .slice(5)
          .replace(/-([a-z])/g, (_, ch: string) => ch.toUpperCase());
        const actual = this.dataset[camel];
        return val === undefined ? actual !== undefined : actual === val;
      }
      const actual = this.attributes.get(attr);
      return val === undefined ? actual !== undefined : actual === val;
    }
    if (tail.startsWith('.')) {
      return tail
        .slice(1)
        .split('.')
        .every((c) => this.classList.contains(c));
    }
    if (tail.includes('.')) {
      const [tag, ...cls] = tail.split('.');
      if (tag && this.tagName !== tag.toUpperCase()) return false;
      return cls.every((c) => this.classList.contains(c));
    }
    return this.tagName === tail.toUpperCase();
  }

  querySelectorAll(selector: string): MiniNode[] {
    const out: MiniNode[] = [];
    const tokens = selector.trim().split(/\s+/);
    const walk = (node: MiniNode) => {
      for (const child of node.children) {
        if (tokens.length === 1) {
          if (child.matchesSimple(tokens[0])) out.push(child);
        } else {
          // 2-token descendant selector `[data-block-id="x"] input`
          if (child.matchesSimple(tokens[0])) {
            out.push(...child.querySelectorAll(tokens.slice(1).join(' ')));
          }
        }
        walk(child);
      }
    };
    walk(this);
    return out;
  }

  querySelector(selector: string): MiniNode | null {
    return this.querySelectorAll(selector)[0] ?? null;
  }
}

class MiniDialogNode extends MiniNode {
  open = false;

  override showModal(): void {
    this.open = true;
    super.showModal();
  }

  override close(): void {
    this.open = false;
    super.close();
  }
}

class MiniMutationObserver {
  observe(): void {}
  disconnect(): void {}
}

function all23Blocks(): BlockNode[] {
  return [
    blocks.header({ blockId: 'hdr', title: '飞智 BS2 Pro', subtitle: '已连接', artwork: 'assets/bs2-pro.webp', badge: '标准版' }),
    blocks.section({ blockId: 'sec', title: 'RGB 灯光' }),
    blocks.powerCard({ blockId: 'pwr', label: '电源', on: true, action: 'togglePower' }),
    blocks.switches({
      blockId: 'sw',
      title: '基础开关',
      items: [
        { id: 'rgb', label: 'RGB 氛围灯', checked: true, action: 'setRgbEnabled' },
        { id: 'auto', label: '通电自启', checked: false, action: 'setAutoPowerOn' },
      ],
    }),
    blocks.modeCard({
      blockId: 'gear',
      title: '手动档位',
      selected: 2,
      options: [
        { value: 1, label: '静音' },
        { value: 2, label: '标准' },
        { value: 3, label: '超频' },
      ],
      action: 'setGear',
    }),
    blocks.segmented({
      blockId: 'mode',
      title: '散热模式',
      selected: 'manual',
      options: [
        { value: 'manual', label: '手动档位' },
        { value: 'smart', label: '智能温控' },
      ],
      action: 'setCoolingMode',
    }),
    blocks.slider({ blockId: 'rpm', title: '目标转速', value: 2400, min: 1300, max: 4000, step: 50, unit: 'rpm', action: 'setSmartRpm' }),
    blocks.stepper({ blockId: 'temp', title: '目标温度', value: 24, min: 16, max: 30, step: 1, unit: '°C', action: 'setTemp' }),
    blocks.brightness({ blockId: 'bri', title: '亮度', value: 80, min: 1, max: 100, step: 1, action: 'setBrightness' }),
    blocks.colorTemp({ blockId: 'ct', title: '色温', value: 4500, min: 2700, max: 6500, step: 100, action: 'setColorTemp' }),
    blocks.curtain({ blockId: 'curt', title: '窗帘开合', value: 50, opening: 'double', action: 'setCurtain' }),
    blocks.curve({
      blockId: 'curve',
      title: '温控曲线',
      xLabel: '°C',
      yLabel: 'rpm',
      xMin: 30,
      xMax: 100,
      yMin: 1300,
      yMax: 4000,
      points: [
        { x: 30, y: 1300 },
        { x: 40, y: 1700 },
        { x: 50, y: 2100 },
        { x: 60, y: 2400 },
        { x: 70, y: 2700 },
        { x: 80, y: 3000 },
        { x: 90, y: 3300 },
        { x: 100, y: 3700 },
      ],
      action: 'setThermalCurve',
    }),
    blocks.color({ blockId: 'col', title: '主色调', hex: '#558eff', presets: ['#558eff', '#0ad2c7', '#ff3b30'], action: 'setRgbColor' }),
    blocks.readings({
      blockId: 'rd',
      title: '实时读数',
      items: [
        { id: 'actual', label: '实时转速', value: '2400', unit: 'rpm' },
        { id: 'zero', label: '待机转速', value: '0', unit: 'rpm' },
        { id: 'gpu', label: 'GPU 温度', value: '—', unit: '°C' },
      ],
    }),
    blocks.dropdown({
      blockId: 'dd',
      title: '智能启停',
      selected: '1',
      options: [
        { value: '0', label: '关闭' },
        { value: '1', label: '常规停转' },
        { value: '2', label: '抬起停转' },
      ],
      action: 'setStartStop',
    }),
    blocks.input({ blockId: 'inp', title: '设备备注', value: '书桌底座', inputKind: 'text', action: 'setNote' }),
    blocks.actionFooter({
      blockId: 'ftr',
      primary: { label: '应用灯效', action: 'applyRgb' },
      secondary: { label: '重置', action: 'resetRgb' },
    }),
    blocks.chart({
      blockId: 'cht',
      title: '转速历史',
      chartKind: 'line',
      unit: 'rpm',
      xLabels: ['10:00', '10:05', '10:10'],
      series: [{ id: 'rpm', label: '转速', values: [1700, 2400, 3000] }],
    }),
    blocks.wizard({
      blockId: 'wiz',
      title: '设备配对',
      stepIndex: 0,
      steps: [
        { id: 'scan', title: '扫码绑定', description: '请扫描下方二维码' },
        { id: 'done', title: '完成', description: '配对成功' },
      ],
      qrPayload: 'mijia-v3://pair-demo',
      canBack: false,
      canNext: true,
      nextLabel: '继续',
      action: 'wizardNext',
    }),
    blocks.checklist({
      blockId: 'chk',
      title: '导入设备',
      searchable: true,
      items: [
        { id: 'd1', label: '书桌台灯', subtitle: '客厅', group: '照明', checked: true },
        { id: 'd2', label: '床头风扇', subtitle: '卧室', group: '环境', checked: false },
      ],
      submitLabel: '导入所选',
      action: 'importSelected',
    }),
    blocks.filePicker({
      blockId: 'fp',
      title: '固件升级包',
      description: '仅读取所选文件，不暴露原始路径',
      accept: ['.bin'],
      maxBytes: 4 * 1024 * 1024,
      selectedName: 'bs2-pro.bin',
      action: 'pickFirmware',
    }),
    blocks.banner({
      blockId: 'bn',
      tone: 'warning',
      title: '供电受限',
      message: '当前 5V 供电上限为 2700 rpm',
      actionLabel: '重新检测',
      action: 'refreshSupply',
    }),
    blocks.progress({
      blockId: 'prg',
      title: '灯效同步',
      value: 60,
      max: 100,
      indeterminate: false,
      detail: '已传输 18 / 31 帧',
    }),
  ];
}

beforeEach(() => {
  const body = new MiniNode('body');
  const docTarget = new EventTarget();
  const doc = {
    body,
    documentElement: new MiniNode('html'),
    activeElement: null,
    fullscreenElement: null,
    addEventListener: docTarget.addEventListener.bind(docTarget),
    removeEventListener: docTarget.removeEventListener.bind(docTarget),
    dispatchEvent: docTarget.dispatchEvent.bind(docTarget),
    querySelectorAll: (sel: string) => body.querySelectorAll(sel),
    querySelector: (sel: string) => body.querySelector(sel),
    createElement: (tag: string) =>
      tag.toLowerCase() === 'dialog' ? new MiniDialogNode(tag) : new MiniNode(tag),
    createElementNS: (_ns: string, tag: string) => new MiniNode(tag),
    createTextNode: (text: string) => {
      const n = new MiniNode('#text');
      n.textContent = text;
      return n;
    },
  };
  const win = new EventTarget();
  vi.stubGlobal('document', doc);
  vi.stubGlobal('window', win);
  vi.stubGlobal('HTMLElement', MiniNode);
  vi.stubGlobal('HTMLDialogElement', MiniDialogNode);
  vi.stubGlobal('HTMLButtonElement', MiniNode);
  vi.stubGlobal('HTMLInputElement', MiniNode);
  vi.stubGlobal('HTMLCanvasElement', MiniNode);
  vi.stubGlobal('Node', MiniNode);
  vi.stubGlobal('MutationObserver', MiniMutationObserver);
  vi.stubGlobal('cancelAnimationFrame', () => {});
  vi.stubGlobal('requestAnimationFrame', (cb: () => void) => {
    cb();
    return 1;
  });
});

afterEach(() => {
  clearToast(document.body);
  vi.unstubAllGlobals();
});

describe('PluginBlockTreeController', () => {
  it('renders all 23 BlockNode types via ui-kit without explanatory hover tooltips', () => {
    const onAction = vi.fn();
    const controller = new PluginBlockTreeController({
      pluginId: 'flydigi.bs2-pro',
      reloadEpoch: 3,
      hostOs: 'windows',
      productPanel: true,
      onAction,
    });
    controller.update(all23Blocks());

    const root = controller.root as unknown as MiniNode;
    expect(root.children.length).toBe(23);
    // Zero explanatory `title` hover tooltips (AGENTS.md rule).
    expect(root.querySelectorAll('[title]').length).toBe(0);

    // Section block renders native device-section-title heading.
    const secEl = root.querySelector('[data-block-id="sec"]');
    expect(secEl?.classList.contains('device-section-title')).toBe(true);
    expect(secEl?.textContent).toBe('RGB 灯光');

    // Header uses reloadEpoch=3 in plugin-asset URL.
    const img = root.querySelector('img.device-product-image');
    expect(img?.src).toContain('v=3');

    // Readings keep `0` distinct from `—`.
    const readingText = root.querySelector('[data-block-id="rd"]')?.textContent ?? '';
    expect(readingText).toContain('0');
    expect(readingText).toContain('—');

    // Action footer triggers plugin action cleanly.
    const primaryBtn = root.querySelector('[data-block-id="ftr"] button.primary');
    primaryBtn?.click();
    expect(onAction).toHaveBeenCalledWith('ftr', 'applyRgb');

    // Checklist submits selected IDs cleanly.
    const submitChecklist = root.querySelector('[data-block-id="chk"] button.is-primary');
    submitChecklist?.click();
    expect(onAction).toHaveBeenCalledWith('chk', 'importSelected', { selectedIds: ['d1'] });

    controller.destroy();
  });

  it('performs in-place blockId diffing preserving DOM node identity and defers overwrite during interaction', () => {
    const onAction = vi.fn();
    const controller = new PluginBlockTreeController({
      pluginId: 'flydigi.bs2-pro',
      reloadEpoch: 1,
      hostOs: 'windows',
      onAction,
    });

    controller.update([
      blocks.input({ blockId: 'note', title: '备注', value: '初始值', inputKind: 'text', action: 'setNote' }),
      blocks.progress({ blockId: 'sync', title: '同步进度', value: 20, max: 100, indeterminate: false }),
    ]);

    const root = controller.root as unknown as MiniNode;
    const noteCardBefore = root.querySelector('[data-block-id="note"]');
    const inputEl = root.querySelector('[data-block-id="note"] input')!;
    expect(inputEl.value).toBe('初始值');

    // Begin editing -> interaction lock active.
    inputEl.dispatchEvent(new Event('focus'));
    inputEl.value = '正在输入';

    // Remote refresh while editing must NOT overwrite active draft and MUST keep DOM identity.
    controller.update([
      blocks.input({ blockId: 'note', title: '备注', value: '远端新值', inputKind: 'text', action: 'setNote' }),
      blocks.progress({ blockId: 'sync', title: '同步进度', value: 80, max: 100, indeterminate: false }),
    ]);
    expect(root.querySelector('[data-block-id="note"]')).toBe(noteCardBefore);
    expect(inputEl.value).toBe('正在输入');
    expect(root.querySelector('[data-block-id="sync"]')?.textContent).toContain('80%');

    // End editing -> deferred latest state flushes cleanly.
    inputEl.dispatchEvent(new Event('blur'));
    expect(inputEl.value).toBe('远端新值');

    controller.destroy();
  });

  it('refreshes header artwork cache-buster live on setReloadEpoch without remounting DOM', () => {
    const controller = new PluginBlockTreeController({
      pluginId: 'flydigi.bs2-pro',
      reloadEpoch: 1,
      hostOs: 'windows',
      onAction: vi.fn(),
    });
    controller.update([
      blocks.header({ blockId: 'hdr', title: '飞智 BS2 Pro', artwork: 'assets/bs2-pro.webp' }),
    ]);
    const root = controller.root as unknown as MiniNode;
    const hdrEl = root.querySelector('[data-block-id="hdr"]');
    expect(root.querySelector('img.device-product-image')?.src).toContain('v=1');

    // Hot-reload bumps reloadEpoch to 2 -> header artwork URL updates in-place.
    expect(controller.setReloadEpoch(2)).toBe(true);
    expect(controller.setReloadEpoch(2)).toBe(false);
    expect(root.querySelector('[data-block-id="hdr"]')).toBe(hdrEl);
    expect(root.querySelector('img.device-product-image')?.src).toContain('v=2');

    controller.destroy();
  });

  it('routes file-picker through host onPickFile, ignores cancel, and forwards opaque handle metadata', async () => {
    const onAction = vi.fn();
    const onPickFile = vi
      .fn()
      .mockResolvedValueOnce(null)
      .mockResolvedValueOnce({
        handleId: 'fh_abc123',
        name: 'firmware.bin',
        size: 4096,
        mime: 'application/octet-stream',
      });

    const controller = new PluginBlockTreeController({
      pluginId: 'demo.ota',
      reloadEpoch: 1,
      hostOs: 'windows',
      onAction,
      onPickFile,
    });
    controller.update([
      blocks.filePicker({
        blockId: 'fp',
        title: '选择固件',
        accept: ['.bin'],
        maxBytes: 1024 * 1024,
        action: 'uploadFirmware',
      }),
    ]);

    const root = controller.root as unknown as MiniNode;
    const pickBtn = root.querySelector('[data-block-id="fp"] button.is-primary')!;

    // First click: user cancels -> onAction must NOT be invoked.
    pickBtn.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(onPickFile).toHaveBeenCalledTimes(1);
    expect(onAction).not.toHaveBeenCalled();

    // Second click: user picks file -> forwards opaque { handleId, name, size, mime } as both value and 4th fileHandle arg.
    const expectedHandle = {
      handleId: 'fh_abc123',
      name: 'firmware.bin',
      size: 4096,
      mime: 'application/octet-stream',
    };
    pickBtn.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(onPickFile).toHaveBeenCalledTimes(2);
    expect(onAction).toHaveBeenCalledWith('fp', 'uploadFirmware', expectedHandle, expectedHandle);

    controller.destroy();
  });

  it('protects uncommitted batch checklist selections across background updates and prunes removed IDs', () => {
    const onAction = vi.fn();
    const controller = new PluginBlockTreeController({
      pluginId: 'demo.bridge',
      reloadEpoch: 1,
      hostOs: 'windows',
      onAction,
    });
    const baseItems = [
      { id: 'd1', label: '客厅灯', checked: true },
      { id: 'd2', label: '书房灯', checked: false },
      { id: 'd3', label: '阳台灯', checked: false },
    ];
    controller.update([
      blocks.checklist({
        blockId: 'chk',
        title: '导入设备',
        searchable: false,
        items: baseItems,
        submitLabel: '确认导入',
        action: 'importSelected',
      }),
    ]);

    const root = controller.root as unknown as MiniNode;
    // User checks d2 and d3 (batch mode -> dirty = true, no immediate onAction)
    const inputs1 = root.querySelectorAll('[data-block-id="chk"] input');
    inputs1[1].checked = true;
    inputs1[1].dispatchEvent(new Event('change'));
    inputs1[2].checked = true;
    inputs1[2].dispatchEvent(new Event('change'));
    expect(onAction).not.toHaveBeenCalled();

    // Background telemetry push refreshes items with old server checked flags -> MUST NOT clobber d2/d3!
    controller.update([
      blocks.checklist({
        blockId: 'chk',
        title: '导入设备',
        searchable: false,
        items: [
          { id: 'd1', label: '客厅灯 (在线)', checked: true },
          { id: 'd2', label: '书房灯 (在线)', checked: false },
          { id: 'd3', label: '阳台灯 (在线)', checked: false },
        ],
        submitLabel: '确认导入',
        action: 'importSelected',
      }),
    ]);

    // If d3 disappears from the server list, d3 is pruned while d2 stays selected.
    controller.update([
      blocks.checklist({
        blockId: 'chk',
        title: '导入设备',
        searchable: false,
        items: [
          { id: 'd1', label: '客厅灯', checked: true },
          { id: 'd2', label: '书房灯', checked: false },
        ],
        submitLabel: '确认导入',
        action: 'importSelected',
      }),
    ]);

    // Submit sends ['d1', 'd2'] and clears dirty state.
    root.querySelector('[data-block-id="chk"] button.is-primary')!.click();
    expect(onAction).toHaveBeenCalledWith('chk', 'importSelected', { selectedIds: ['d1', 'd2'] });

    // After submit, server refresh cleanly synchronizes checked baseline again.
    controller.update([
      blocks.checklist({
        blockId: 'chk',
        title: '导入设备',
        searchable: false,
        items: [
          { id: 'd1', label: '客厅灯', checked: false },
          { id: 'd2', label: '书房灯', checked: true },
        ],
        submitLabel: '确认导入',
        action: 'importSelected',
      }),
    ]);
    root.querySelector('[data-block-id="chk"] button.is-primary')!.click();
    expect(onAction).toHaveBeenLastCalledWith('chk', 'importSelected', { selectedIds: ['d2'] });

    controller.destroy();
  });

  it('supports silent rollback of device controls after action failure without error prose', async () => {
    const confirmedOn = { current: false };
    const controller = new PluginBlockTreeController({
      pluginId: 'flydigi.bs2-pro',
      reloadEpoch: 1,
      hostOs: 'windows',
      onAction: async () => {
        // Simulate hardware NAK: silently re-render confirmed state without adding error text.
        controller.update([
          blocks.switches({
            blockId: 'sw',
            title: '底座开关',
            items: [{ id: 'auto', label: '通电自启', checked: confirmedOn.current, action: 'setAutoStart' }],
          }),
        ]);
      },
    });
    controller.update([
      blocks.switches({
        blockId: 'sw',
        title: '底座开关',
        items: [{ id: 'auto', label: '通电自启', checked: false, action: 'setAutoStart' }],
      }),
    ]);

    const root = controller.root as unknown as MiniNode;
    const swBtn = root.querySelector('[data-block-id="sw"] button')!;
    swBtn.click();
    await Promise.resolve();
    expect(swBtn.getAttribute('aria-checked')).toBe('false');
    expect(root.querySelector('.settings-error')).toBeNull();

    controller.destroy();
  });

  it('renders mode-card icons, segments, 6-choice grid, headerSwitch, multi-color palette, and 5-item wrapping readings', () => {
    const onAction = vi.fn();
    const controller = new PluginBlockTreeController({
      pluginId: 'flydigi.bs2-pro',
      reloadEpoch: 1,
      hostOs: 'windows',
      productPanel: true,
      onAction,
    });

    controller.update([
      blocks.modeCard({
        blockId: 'gear-seg',
        title: '当前档位转速',
        variant: 'segments',
        selected: 1700,
        options: [
          { value: 1300, label: '1,300 rpm' },
          { value: 1700, label: '1,700 rpm' },
          { value: 1900, label: '1,900 rpm' },
        ],
        action: 'setGearSpeed',
      }),
      blocks.modeCard({
        blockId: 'rgb-fx',
        title: '灯效模式',
        selected: 1,
        headerSwitch: {
          id: 'rgb-en',
          label: '灯光开关',
          checked: true,
          action: 'setRgbEnabled',
        },
        options: [
          { value: 0, label: '单色常亮', icon: 'color-circle' },
          { value: 1, label: '多色分区', icon: 'palette' },
          { value: 2, label: '流光旋转', icon: 'rotate-cw' },
          { value: 3, label: '呼吸灯', icon: 'wind' },
          { value: 4, label: '幻彩律动', icon: 'waves' },
          { value: 5, label: '温度联动', icon: 'sparkles' },
        ],
        action: 'setRgbEffect',
      }),
      blocks.color({
        blockId: 'rgb-pal',
        title: '颜色',
        colors: ['#4477ff', '#ff5599', '#00bb88'],
        minColors: 1,
        maxColors: 3,
        action: 'setRgbColors',
      }),
      blocks.readings({
        blockId: 'rd-5',
        title: '实时状态',
        items: [
          { id: 'a', label: 'A', value: '1' },
          { id: 'b', label: 'B', value: '2' },
          { id: 'c', label: 'C', value: '3' },
          { id: 'd', label: 'D', value: '4' },
          { id: 'e', label: 'E', value: '5' },
        ],
      }),
      blocks.switches({
        blockId: 'base-sw',
        items: [
          { id: 'gl', label: '档位指示灯', checked: true, action: 'setGearLight' },
          { id: 'as', label: '通电自启', checked: false, action: 'setAutoStart' },
        ],
      }),
    ]);

    const root = controller.root as unknown as MiniNode;

    // 1. Segments mode-card applies native peripheral-options + product-segments and omits icons.
    const segCard = root.querySelector('[data-block-id="gear-seg"]')!;
    expect(segCard.classList.contains('peripheral-options')).toBe(true);
    expect(segCard.classList.contains('product-segments')).toBe(true);
    expect(segCard.querySelectorAll('.air-choice-symbol').length).toBe(0);

    // 2. 6-choice mode-card applies product-six-choices + embedded headerSwitch + icons.
    const fxCard = root.querySelector('[data-block-id="rgb-fx"]')!;
    expect(fxCard.classList.contains('product-six-choices')).toBe(true);
    expect(fxCard.querySelector('.control-heading')?.classList.contains('plugin-header-switch')).toBe(true);
    expect(fxCard.querySelectorAll('.air-choice-symbol').length).toBe(6);
    const headerToggle = fxCard.querySelector('button.device-inline-switch')!;
    headerToggle.click();
    expect(onAction).toHaveBeenCalledWith('rgb-fx', 'setRgbEnabled', false);

    // 3. Multi-color palette reuses colorSwatchCard with count selector & 3 color inputs.
    const palHost = root.querySelector('[data-block-id="rgb-pal"]')!;
    expect(palHost.querySelector('.plugin-palette-card')).not.toBeNull();
    const countSelect = palHost.querySelector('select.plugin-color-count')!;
    expect(countSelect.value).toBe('3');
    countSelect.value = '2';
    countSelect.dispatchEvent(new Event('change'));
    expect(onAction).toHaveBeenCalledWith('rgb-pal', 'setRgbColors', ['#4477ff', '#ff5599']);

    // 4. 5-item readings caps --reading-columns at 3 so items wrap instead of clipping.
    const grid = root.querySelector('[data-block-id="rd-5"] .reading-summary-grid')!;
    expect(grid.style['--reading-columns']).toBe('3');

    // 5. Switches without title reuse native peripheral-switch-card + peripheral-setting-row.
    const swCard = root.querySelector('[data-block-id="base-sw"]')!;
    expect(swCard.classList.contains('peripheral-switch-card')).toBe(true);
    expect(swCard.querySelectorAll('.peripheral-setting-row').length).toBe(2);

    controller.destroy();
  });

  it('uses native createShortcut / updateShortcut on Plugin v3 cards (blank placeholder vs circular shortcut)', () => {
    const baseSnap: PluginCardSnapshot = {
      cardId: '@plugin:flydigi.bs2-pro:bs2-pro',
      pluginId: 'flydigi.bs2-pro',
      deviceId: 'bs2-pro',
      name: '飞智 BS2 Pro',
      category: 'cooler',
      artwork: 'assets/bs2-pro.webp',
      connection: 'connected',
      subtitle: '已连接 | 1300 rpm',
      active: true,
      reloadEpoch: 1,
      revision: 1,
    };

    // Without shortcut: renders blank placeholder span.device-status.no-shortcut (NO nested button!).
    const card = renderPluginV3Card(baseSnap, vi.fn(), 'medium') as unknown as MiniNode;
    const blankStatus = card.querySelector('.device-status')!;
    expect(blankStatus.tagName).toBe('SPAN');
    expect(blankStatus.classList.contains('no-shortcut')).toBe(true);
    expect(card.querySelector('button.device-shortcut')).toBeNull();

    // Upgrading snapshot to declare a power shortcut swaps cleanly to native button.device-status.device-shortcut.
    updatePluginV3Card(
      card as unknown as HTMLElement,
      {
        ...baseSnap,
        shortcut: { kind: 'power', action: 'toggle' },
        revision: 2,
      },
      'medium'
    );
    const shortcutBtn = card.querySelector('.device-status')!;
    expect(shortcutBtn.tagName).toBe('BUTTON');
    expect(shortcutBtn.classList.contains('device-shortcut')).toBe(true);
    expect(shortcutBtn.classList.contains('is-on')).toBe(true);
    expect(shortcutBtn.disabled).toBe(false);
    const writes = vi.spyOn(shortcutBtn, 'setAttribute');
    const removals = vi.spyOn(shortcutBtn, 'removeAttribute');
    updatePluginV3Card(card as unknown as HTMLElement, {
      ...baseSnap, shortcut: { kind: 'power', action: 'toggle' }, revision: 3,
    }, 'medium');
    expect(card.querySelector('.device-status')).toBe(shortcutBtn);
    expect(writes).not.toHaveBeenCalled();
    expect(removals).not.toHaveBeenCalled();
  });

  it('projects the card shortcut immediately and silently restores the reported state on rejection', async () => {
    const snap: PluginCardSnapshot = {
      cardId: '@plugin:sample.light:lamp', pluginId: 'sample.light', deviceId: 'lamp',
      name: '灯', category: 'light', connection: 'connected', subtitle: '关', active: false,
      shortcut: { kind: 'power', prop: 'power', action: 'toggle' },
      projectionParts: [{ prop: 'power' }], revision: 1,
    };
    const spy = vi.spyOn(pluginV3, 'cardAction').mockRejectedValue(new Error('offline'));
    try {
      const card = renderPluginV3Card(snap, vi.fn()) as unknown as MiniNode;
      card.querySelector('.device-status')!.click();
      expect(card.classList.contains('is-active')).toBe(true);
      expect(card.querySelector('.device-status')!.classList.contains('is-on')).toBe(true);
      await new Promise(resolve => setTimeout(resolve, 0));
      expect(spy).toHaveBeenCalledWith(snap.cardId, 'toggle', true);
      expect(card.classList.contains('is-active')).toBe(false);
      expect(snap.active).toBe(false);
    } finally { spy.mockRestore(); }
  });

  it('shares property-only detail projections with the card and leaves unedited readings intact', async () => {
    const snap: PluginCardSnapshot = {
      cardId: '@plugin:sample.light:room', pluginId: 'sample.light', deviceId: 'room',
      name: '灯', category: 'light', connection: 'connected', subtitle: '关', active: false,
      shortcut: { kind: 'power', prop: 'power' }, revision: 1,
    };
    const store = new PluginV3CardsStore();
    store.acceptDelta({ revision: 1, pluginId: snap.pluginId, ops: [{ op: 'upsert', card: snap }] });
    const render = vi.spyOn(pluginV3, 'renderDetail').mockResolvedValue([
      blocks.powerCard({ blockId: 'pwr', prop: 'power', label: '电源', on: false }),
      blocks.powerCard({ blockId: 'aux', prop: 'indicator', label: '指示灯', on: true }),
    ]);
    const send = vi.spyOn(pluginV3, 'blockAction').mockRejectedValue(new Error('rejected'));
    const handle = createPluginV3DetailStage(snap.cardId, store, vi.fn());
    try {
      const stage = handle.stage as unknown as MiniNode;
      await vi.waitFor(() => expect(stage.querySelector('[data-block-id="pwr"] button')).not.toBeNull());
      const power = stage.querySelector('[data-block-id="pwr"] button')!;
      const aux = stage.querySelector('[data-block-id="aux"] button')!;
      power.click();
      expect(store.controls(snap).display(snap).active).toBe(true);
      expect(power.classList.contains('is-on')).toBe(true);
      await new Promise(resolve => setTimeout(resolve, 0));
      expect(send).toHaveBeenCalledExactlyOnceWith(snap.cardId, 'pwr', 'power', true);
      expect(power.classList.contains('is-on')).toBe(false);
      expect(aux.classList.contains('is-on')).toBe(true);
      expect(stage.querySelector('.settings-error')?.hidden).toBe(true);
    } finally {
      handle.dispose();
      store.dispose();
      render.mockRestore();
      send.mockRestore();
    }
  });

  it('retires old controls immediately on reload and ignores a late failed render', async () => {
    const snap: PluginCardSnapshot = {
      cardId: '@plugin:sample.light:room', pluginId: 'sample.light', deviceId: 'room',
      name: '灯', category: 'light', connection: 'connected', subtitle: '关', active: false,
      reloadEpoch: 1, revision: 1,
    };
    const store = new PluginV3CardsStore();
    const push = (revision: number) => store.acceptDelta({ revision, pluginId: snap.pluginId,
      ops: [{ op: 'upsert', card: { ...snap, revision, reloadEpoch: revision } }] });
    push(1);
    let fail: (err: Error) => void = () => {};
    const render = vi.spyOn(pluginV3, 'renderDetail')
      .mockResolvedValueOnce([blocks.powerCard({ blockId: 'old', prop: 'power', label: '电源', on: false })])
      .mockImplementationOnce(() => new Promise((_, reject) => { fail = reject; }))
      .mockResolvedValue([blocks.section({ blockId: 'new', title: '新设置' })]);
    const handle = createPluginV3DetailStage(snap.cardId, store, vi.fn());
    try {
      const stage = handle.stage as unknown as MiniNode;
      await vi.waitFor(() => expect(stage.querySelector('[data-block-id="old"]')).not.toBeNull());
      handle.refresh();
      push(2);
      expect(stage.querySelector('[data-block-id="old"]')).toBeNull();
      fail(new Error('stale'));
      await vi.waitFor(() => expect(stage.querySelector('[data-block-id="new"]')).not.toBeNull());
      expect(stage.querySelector('.settings-error')?.textContent).not.toContain('stale');
    } finally {
      handle.dispose();
      store.dispose();
      render.mockRestore();
    }
  });

  it('mounts hero header blocks inside native product-panel shell without duplicate titles', async () => {
    const snap: PluginCardSnapshot = {
      cardId: '@plugin:flydigi.bs2-pro:bs2-pro',
      pluginId: 'flydigi.bs2-pro',
      deviceId: 'bs2-pro',
      name: '飞智 BS2 Pro',
      category: 'cooler',
      artwork: 'assets/bs2-pro.webp',
      connection: 'connected',
      subtitle: '已连接 | 1300 rpm',
      active: true,
      reloadEpoch: 1,
      revision: 1,
    };
    const store = new PluginV3CardsStore();
    store.acceptDelta({
      fromRevision: 1,
      revision: 1,
      pluginId: 'flydigi.bs2-pro',
      ops: [{ op: 'upsert', card: snap }],
    });

    const spy = vi.spyOn(pluginV3, 'renderDetail').mockResolvedValue([
      blocks.header({
        blockId: 'bs2-header',
        title: '飞智 BS2 Pro',
        artwork: 'assets/bs2-pro.webp',
        connection: { label: '已连接', online: true, transport: '蓝牙' },
        metrics: [
          { label: 'CPU 温度', value: '62 °C' },
          { label: 'GPU 温度', value: '47 °C' },
        ],
        status: [
          { label: '实际转速', value: '1,300 rpm', icon: 'fan' },
          { label: '输入电压', value: '20 V', icon: 'bolt' },
        ],
      }),
      blocks.section({ blockId: 'sec-rgb', title: 'RGB 灯光' }),
    ]);

    const abandoned = createPluginV3DetailStage(snap.cardId, store, vi.fn());
    abandoned.dispose();
    const handle = createPluginV3DetailStage(snap.cardId, store, vi.fn());
    await vi.waitFor(() => expect(spy).toHaveBeenCalledTimes(1));

    const stage = handle.stage as unknown as MiniNode;
    const page = stage.querySelector('.device-page')!;
    expect(page.classList.contains('product-panel')).toBe(true);
    expect(page.classList.contains('device-surfaces')).toBe(true);
    expect(page.classList.contains('declared-peripheral-detail')).toBe(true);

    // Single title inside `.peripheral-product-hero > .peripheral-detail-header` (ZERO duplicate `<h1>`).
    const hero = stage.querySelector('.peripheral-product-hero')!;
    expect(hero.hidden).toBe(false);
    expect(hero.querySelector('.peripheral-detail-header h2')?.textContent).toBe('飞智 BS2 Pro');
    expect(stage.querySelectorAll('h1').length).toBe(0);
    expect(stage.querySelectorAll('h2').length).toBe(1);
    expect(hero.querySelector('.product-temperatures')?.textContent).toContain('62 °C');
    expect(hero.querySelector('.product-status-bar')?.textContent).toContain('1,300 rpm');
    expect(hero.querySelector('.product-status-bar')?.textContent).toContain('20 V');

    handle.dispose();
    spy.mockRestore();
  });

  it('pure v3 pluginsSettings renders statuses, room placement, pluginLegacyApi guidance, and confirmed uninstall', async () => {
    const makeSummary = (overrides: Partial<PluginV3Summary> = {}): PluginV3Summary => ({
      id: 'flydigi.bs2-pro',
      source: { kind: 'linked', path: '/mock/flydigi' },
      enabled: true,
      reloadEpoch: 1,
      manifest: {
        apiVersion: 3,
        id: 'flydigi.bs2-pro',
        name: '飞智 BS2 Pro',
        version: '0.2.0',
        description: '笔记本散热底座控制',
      },
      status: { state: 'running' },
      ...overrides,
    });

    let items: PluginV3Summary[] = [
      makeSummary(),
      makeSummary({
        id: 'faulted.demo',
        source: { kind: 'installed' },
        enabled: true,
        manifest: { name: '异常插件', version: '0.1.0' },
        status: { state: 'faulted', code: 'OOM', reason: '内存超过上限', atMs: 1234 },
      }),
      makeSummary({
        id: 'mac.unsupported',
        source: { kind: 'installed' },
        enabled: false,
        manifest: { name: '不兼容插件', version: '0.1.0' },
        status: { state: 'incompatiblePlatform', reason: '当前系统不支持 BLE GATT' },
      }),
    ];

    const api: PluginSettingsApi = {
      list: vi.fn(async () => items.map((item) => ({ ...item }))),
      pickAndImportZip: vi.fn(async () => {
        throw { kind: 'pluginLegacyApi', message: LEGACY_PLUGIN_API_MESSAGE };
      }),
      pickDir: vi.fn(async () => '/mock/local-dir'),
      linkDir: vi.fn(async () => {
        const added = makeSummary({
          id: 'local.new',
          manifest: { name: '新本地插件', version: '1.0.0' },
        });
        items = [...items, added];
        return added;
      }),
      reload: vi.fn(async () => 2),
      setEnabled: vi.fn(async () => {}),
      uninstall: vi.fn(async (id: string) => {
        items = items.filter((item) => item.id !== id);
      }),
    };

    const openLogs = vi.fn();
    const onChanged = vi.fn();
    const panel = pluginsSettings({
      api,
      openLogs,
      onChanged,
      deviceRooms: {
        choices: [
          { id: '@devices', name: '设备' },
          { id: 'r1', name: '书房' },
        ],
        selected: () => '@devices',
        move: vi.fn(),
        open: vi.fn(),
      },
    }) as unknown as MiniNode;
    (document.body as unknown as MiniNode).append(panel);
    await new Promise((resolve) => setTimeout(resolve, 0));

    const rows = panel.querySelectorAll('.plugin-installed-row');
    expect(rows.length).toBe(3);
    expect(rows[0].textContent).toContain('飞智 BS2 Pro');
    expect(rows[0].textContent).toContain('运行中');
    expect(rows[0].querySelector('[data-focus-key="flydigi.bs2-pro-settings"]')).not.toBeNull();

    expect(rows[1].textContent).toContain('已熔断');
    expect(rows[1].textContent).toContain('内存超过上限');

    expect(rows[2].textContent).toContain('平台不兼容');
    expect(rows[2].textContent).toContain('当前系统不支持 BLE GATT');
    expect(rows[2].classList.contains('plugin-row-incompatible')).toBe(true);
    // Gate 3: IncompatiblePlatform installed rows only expose Uninstall (no enable/settings/reload/room).
    expect(rows[2].querySelector('[data-focus-key="mac.unsupported-uninstall"]')).not.toBeNull();
    expect(rows[2].querySelector('[data-focus-key="mac.unsupported-enable"]')).toBeNull();
    expect(rows[2].querySelector('[data-focus-key="mac.unsupported-settings"]')).toBeNull();

    // Open plugin detail sub-page via settings gear for room placement, source, logs & reload
    rows[0].querySelector('[data-focus-key="flydigi.bs2-pro-settings"]')?.click();
    expect(panel.querySelector('.plugin-room-select')).not.toBeNull();
    expect(panel.textContent).toContain('本地目录');
    panel.querySelector('[data-focus-key="flydigi.bs2-pro-logs"]')?.click();
    expect(openLogs).toHaveBeenCalledWith('flydigi.bs2-pro', '飞智 BS2 Pro');
    panel.querySelector('[data-focus-key="flydigi.bs2-pro-reload"]')?.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(api.reload).toHaveBeenCalledWith('flydigi.bs2-pro');
    panel.querySelector('[data-focus-key="plugins-detail-back"]')?.click();

    // Switch to Store tab for local ZIP import & local directory linking
    panel.querySelector('[data-focus-key="plugins-tab-store"]')?.click();
    panel.querySelector('[data-focus-key="plugins-import-zip"]')?.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    const alert = panel.querySelector('[role="alert"]');
    expect(alert?.hidden).toBe(false);
    expect(alert?.textContent).toBe(LEGACY_PLUGIN_API_MESSAGE);
    expect(formatPluginActionError({ code: 'pluginLegacyApi' }, 'fallback')).toBe(
      LEGACY_PLUGIN_API_MESSAGE
    );

    // Local dir link
    panel.querySelector('[data-focus-key="plugins-link-dir"]')?.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(api.linkDir).toHaveBeenCalledWith('/mock/local-dir');
    expect(onChanged).toHaveBeenCalled();

    // Return to Installed tab for confirmed uninstall modal & search
    panel.querySelector('[data-focus-key="plugins-tab-installed"]')?.click();
    panel.querySelector('[data-focus-key="flydigi.bs2-pro-uninstall"]')?.click();
    const dialog = (document.body as unknown as MiniNode).querySelector('dialog.plugin-dialog');
    expect(dialog).not.toBeNull();
    expect(api.uninstall).not.toHaveBeenCalled();
    dialog?.querySelector('[data-focus-key="plugins-confirm"]')?.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(api.uninstall).toHaveBeenCalledWith('flydigi.bs2-pro');

    // Search filters rows
    const search = panel.querySelector('[data-focus-key="plugins-search"]')!;
    search.value = '异常插件';
    search.dispatchEvent(new Event('input'));
    expect(panel.querySelectorAll('.plugin-installed-row').length).toBe(1);
  });

  it('shows L2 hardware service registration action for installer when an L2 plugin is present', async () => {
    const installHardwareService = vi.fn(async () => ({
      mode: 'service' as const,
      serviceInstalled: true,
      serviceRunning: true,
      canInstallService: false,
      powerEpoch: 0,
      powerSuspended: false,
    }));
    const api: PluginSettingsApi = {
      list: vi.fn(async () => [
        {
          id: 'mijia.pc-hardware-control',
          source: { kind: 'installed' as const },
          enabled: true,
          reloadEpoch: 1,
          manifest: {
            apiVersion: 3,
            id: 'mijia.pc-hardware-control',
            name: 'PC 硬件控制',
            version: '0.1.0',
            permissions: { hardware: { gpu: true, display: true } },
          },
          status: { state: 'running' as const },
        },
      ]),
      pickAndImportZip: vi.fn(async () => null),
      pickDir: vi.fn(async () => null),
      linkDir: vi.fn(async () => {
        throw new Error('unused');
      }),
      reload: vi.fn(async () => 2),
      setEnabled: vi.fn(async () => {}),
      uninstall: vi.fn(async () => {}),
      hardwareServiceStatus: vi.fn(async () => ({
        mode: 'service' as const,
        serviceInstalled: false,
        serviceRunning: false,
        canInstallService: true,
        powerEpoch: 0,
        powerSuspended: false,
        elevationBanner: '硬件控制后台服务尚未安装，请先注册。',
      })),
      installHardwareService,
    };

    const panel = pluginsSettings({ api }) as unknown as MiniNode;
    (document.body as unknown as MiniNode).append(panel);
    await new Promise((resolve) => setTimeout(resolve, 0));

    const banner = panel.querySelector('.plugin-hw-banner');
    expect(banner?.hidden).toBe(false);
    expect(banner?.textContent).toContain('硬件控制后台服务');
    const btn = panel.querySelector('[data-focus-key="plugins-install-hw-service"]');
    expect(btn).not.toBeNull();
    btn?.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(installHardwareService).toHaveBeenCalledTimes(1);
    expect(panel.querySelector('.plugin-hw-banner')?.hidden).toBe(true);
  });

  it('requires typing exact pluginId to unlock L3 Sidecar high-risk modal and displays security-blocked banner', async () => {
    const sha = 'a'.repeat(64);
    const blockedSha = 'b'.repeat(64);
    const sidecarPlugin: PluginV3Summary = {
      id: 'mijia.sidecar-rgb-screen',
      source: { kind: 'linked', path: 'plugins/sidecar-rgb-screen-v3' },
      enabled: false,
      reloadEpoch: 1,
      manifest: {
        name: '水冷副屏与灯效 (L3 Sidecar)',
        version: '1.0.0',
        description: 'L3 native sidecar benchmark',
      },
      status: { state: 'stopped' },
      sidecar: {
        executablePath: 'bin/mijia-sidecar-rgb-screen-windows-x64.exe',
        executableSha256: sha,
        libraryCount: 0,
        approvalDigest: sha,
        approved: false,
        needsReapproval: false,
        elevation: 'user',
        hardwareRecoveryHook: true,
      },
    };
    const blockedPlugin: PluginV3Summary = {
      id: 'vendor.blocked-sidecar',
      source: { kind: 'installed' },
      enabled: false,
      reloadEpoch: 1,
      manifest: { name: '受拦截原生插件', version: '1.0.0' },
      status: {
        state: 'faulted',
        code: 'sidecarBlockedBySecuritySoftware',
        reason: `安全软件或系统策略拦截了 L3 原生插件进程启动（路径：bin/helper.exe，SHA-256：${blockedSha}）。`,
        atMs: Date.now(),
      },
    };

    const approveSidecar = vi.fn(async () => ({
      ...sidecarPlugin,
      enabled: true,
      status: { state: 'running' as const },
      sidecar: { ...sidecarPlugin.sidecar!, approved: true },
    }));

    const api: PluginSettingsApi = {
      list: vi.fn(async () => [sidecarPlugin, blockedPlugin]),
      pickAndImportZip: vi.fn(async () => null),
      pickDir: vi.fn(async () => null),
      linkDir: vi.fn(async () => sidecarPlugin),
      reload: vi.fn(async () => 2),
      setEnabled: vi.fn(async () => {}),
      approveSidecar,
      uninstall: vi.fn(async () => {}),
    };

    const panel = pluginsSettings({ api }) as unknown as MiniNode;
    (document.body as unknown as MiniNode).append(panel);
    await new Promise((resolve) => setTimeout(resolve, 0));

    // Security-software-blocked banner is rendered prominently with path & SHA-256.
    const secBanner = panel.querySelector('.plugin-security-banner');
    expect(secBanner?.hidden).toBe(false);
    expect(secBanner?.textContent).toContain('安全软件已拦截');
    expect(secBanner?.textContent).toContain('bin/helper.exe');
    expect(secBanner?.textContent).toContain(blockedSha);

    // Unapproved L3 row displays "待高危确认" and "高危确认并启用" button.
    expect(panel.textContent).toContain('待高危确认');
    const approveBtn = panel.querySelector(
      '[data-focus-key="mijia.sidecar-rgb-screen-approve-sidecar"]'
    );
    expect(approveBtn).not.toBeNull();
    approveBtn?.click();

    const dialog = (document.body as unknown as MiniNode).querySelector('dialog.plugin-dialog');
    expect(dialog).not.toBeNull();
    expect(dialog?.textContent).toContain('ctx.net');
    expect(dialog?.textContent).toContain('hardwareRecoveryHook');
    expect(dialog?.textContent).toContain('不享有 L2 防烧卡看门狗兜底');
    expect(dialog?.textContent).toContain(sha);

    const input = dialog?.querySelector('input.plugin-install-input')!;
    const confirmBtn = dialog?.querySelector('[data-focus-key="sidecar-confirm"]')!;
    expect(confirmBtn.disabled).toBe(true);

    // Partial/wrong ID keeps confirm button locked.
    input.value = 'mijia.sidecar-rgb';
    input.dispatchEvent(new Event('input'));
    expect(confirmBtn.disabled).toBe(true);

    // Exact pluginId unlocks confirm button and submits approval with approvalDigest.
    input.value = 'mijia.sidecar-rgb-screen';
    input.dispatchEvent(new Event('input'));
    expect(confirmBtn.disabled).toBe(false);

    confirmBtn.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(approveSidecar).toHaveBeenCalledTimes(1);
    expect(approveSidecar).toHaveBeenCalledWith(
      'mijia.sidecar-rgb-screen',
      'mijia.sidecar-rgb-screen',
      sha
    );
  });

  it('Store Gate 1 filters platforms, disables incompatible/update-blocked installs with inline reason, previews Release URL, and keeps detail settings free of manual mijia grant modals', async () => {
    const installed: PluginV3Summary[] = [
      {
        id: 'homeassistant.bridge',
        source: { kind: 'installed' },
        enabled: true,
        reloadEpoch: 1,
        manifest: {
          id: 'homeassistant.bridge',
          name: 'Home Assistant',
          version: '1.0.0',
          permissions: { mijia: { read: true, write: true, scenes: true } },
        },
        status: { state: 'running' },
      },
    ];
    const api: PluginSettingsApi = {
      list: vi.fn(async () => installed),
      pickAndImportZip: vi.fn(async () => null),
      pickDir: vi.fn(async () => null),
      linkDir: vi.fn(),
      reload: vi.fn(async () => 2),
      setEnabled: vi.fn(async () => {}),
      uninstall: vi.fn(async () => {}),
      storeIndex: vi.fn(async () => ({
        hostPlatform: 'macos-arm64',
        hostVersion: '0.1.10',
        generatedAt: '2026-12-29T00:00:00Z',
        plugins: [
          {
            id: 'homeassistant.bridge',
            name: 'Home Assistant',
            description: '跨平台局域网桥接',
            author: 'community',
            iconUrl:
              'https://raw.githubusercontent.com/example/homeassistant/v1/assets/icon.png',
            runtimeKind: 'js' as const,
            categories: ['bridge'],
            latestVersion: '1.0.0',
            platforms: ['windows', 'macos', 'linux'],
            platformsLabel: 'Windows / macOS / Linux',
            requiredCapabilities: ['net.lan'],
            compatible: true,
            installedVersion: '1.0.0',
            updateAvailable: false,
          },
          {
            id: 'flydigi.bs2-pro',
            name: '飞智 BS2 Pro',
            description: '仅 Windows BLE 散热器',
            author: 'community',
            runtimeKind: 'js' as const,
            categories: ['cooler'],
            latestVersion: '3.0.0',
            platforms: ['windows'],
            platformsLabel: 'Windows (x64 / ARM64)',
            requiredCapabilities: ['ble'],
            compatible: false,
            incompatibleReason: '仅支持 Windows (x64 / ARM64)',
            updateAvailable: false,
          },
          {
            id: 'cross.downgrade',
            name: '版本倒退测试插件',
            description: 'v2 移除了 macOS',
            author: 'community',
            runtimeKind: 'js' as const,
            categories: ['other'],
            latestVersion: '2.0.0',
            platforms: ['windows'],
            platformsLabel: 'Windows (x64 / ARM64)',
            requiredCapabilities: ['ble'],
            compatible: false,
            incompatibleReason: '仅支持 Windows (x64 / ARM64)',
            installedVersion: '1.0.0',
            updateAvailable: false,
            updateBlockedReason:
              '新版本 v2.0.0 与当前系统不兼容（仅支持 Windows (x64 / ARM64)），已阻止更新并保留当前 v1.0.0。',
          },
        ],
      })),
      storePreviewUrl: vi.fn(async () => ({
        url: 'https://github.com/example/flydigi/releases/download/v3.0.0/flydigi.zip',
        sha256: 'b'.repeat(64),
        sizeBytes: 50_000,
        manifest: {
          id: 'flydigi.bs2-pro',
          name: '飞智 BS2 Pro',
          version: '3.0.0',
          description: '仅支持 Windows',
        },
        platformsLabel: 'Windows (x64 / ARM64)',
        compatible: false,
        incompatibleReason: '当前系统暂不支持该插件必需的能力：蓝牙 BLE',
        updateBlocked: false,
      })),
      storeInstallUrl: vi.fn(),
    };

    const panel = pluginsSettings({ api, initialTab: 'store' }) as unknown as MiniNode;
    (document.body as unknown as MiniNode).append(panel);
    await new Promise((resolve) => setTimeout(resolve, 0));

    // Store strictly hides plugins incompatible with current platform (no "all platforms" toggle),
    // while showing compatible plugins and update-blocked warnings for already-installed plugins.
    expect(panel.querySelector('[data-focus-key="plugins-show-all-platforms"]')).toBeNull();
    expect(panel.querySelector('[data-store-plugin-id="homeassistant.bridge"]')).not.toBeNull();
    expect(
      panel.querySelector('[data-store-plugin-id="homeassistant.bridge"] .plugin-brand-icon')?.getAttribute('src')
    ).toBe('https://raw.githubusercontent.com/example/homeassistant/v1/assets/icon.png');
    expect(panel.querySelector('[data-store-plugin-id="flydigi.bs2-pro"]')).toBeNull();

    const blockedRow = panel.querySelector('[data-store-plugin-id="cross.downgrade"]')!;
    expect(blockedRow.querySelector('[data-store-install-button]')?.disabled).toBe(true);
    expect(blockedRow.querySelector('[data-inline-incompat-reason]')?.textContent).toContain(
      '已阻止更新并保留当前 v1.0.0'
    );

    // Paste GitHub Release URL into Store search bar and click "查看插件" -> preview card disables install button + inline reason.
    const urlInput = panel.querySelector('[data-focus-key="plugins-search"]')!;
    urlInput.value = 'https://github.com/example/flydigi/releases/download/v3.0.0/flydigi.zip';
    urlInput.dispatchEvent(new Event('input'));
    panel.querySelector('[data-focus-key="plugins-check-url"]')?.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(panel.querySelector('[data-focus-key="store-preview-install"]')?.disabled).toBe(true);
    expect(panel.querySelector('[data-inline-incompat-reason="preview"]')?.textContent).toContain(
      '蓝牙 BLE'
    );

    // Switch back to Installed tab and verify detail sub-page does NOT require manual ctx.mijia grant modal.
    panel.querySelector('[data-focus-key="plugins-tab-installed"]')?.click();
    panel.querySelector('[data-focus-key="homeassistant.bridge-settings"]')?.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(panel.querySelector('[data-focus-key="homeassistant.bridge-mijia-grant"]')).toBeNull();
  });

  it('formatPluginNotifyToast formats plugin-v3-notify payloads cleanly and bounds length', () => {
    expect(formatPluginNotifyToast(null)).toBeNull();
    expect(formatPluginNotifyToast({ title: '  ', body: '' })).toBeNull();
    expect(formatPluginNotifyToast({ title: '温度警告', body: '显卡温度已达 85°C' })).toBe(
      '温度警告：显卡温度已达 85°C'
    );
    expect(formatPluginNotifyToast({ title: '同步完成' })).toBe('同步完成');
    const longBody = 'x'.repeat(300);
    const formatted = formatPluginNotifyToast({ title: 'A', body: longBody })!;
    expect(formatted.length).toBeLessThanOrEqual(220);
    expect(formatted.endsWith('…')).toBe(true);
  });

  it('curve block computes small-range yStep accurately and honors explicit yStep so 25..100 reaches 100', () => {
    expect(resolveCurveYStep(25, 100)).toBe(1);
    expect(resolveCurveYStep(0, 500)).toBe(5);
    expect(resolveCurveYStep(1300, 4000)).toBe(50);
    expect(resolveCurveYStep(25, 100, 5)).toBe(5);

    const onAction = vi.fn();
    const controller = new PluginBlockTreeController({
      pluginId: 'mijia.pc-hardware-control',
      reloadEpoch: 1,
      hostOs: 'windows',
      onAction,
    });
    controller.update([
      blocks.curve({
        blockId: 'gpu-fan-curve',
        title: 'GPU 温控风扇曲线',
        xLabel: '°C',
        yLabel: '%',
        xMin: 30,
        xMax: 90,
        yMin: 25,
        yMax: 100,
        yStep: 1,
        points: [
          { x: 40, y: 30 },
          { x: 60, y: 55 },
          { x: 88, y: 95 },
        ],
        action: 'setFanCurve',
      }),
    ]);

    const root = controller.root as unknown as MiniNode;
    const dots = root.querySelectorAll('button.plugin-curve-point');
    expect(dots.length).toBe(3);
    // Pressing End on the last point must reach exact 100 (previously clamped to 75 when step was 50!).
    const endEv = new Event('keydown') as Event & { key: string };
    endEv.key = 'End';
    dots[2].dispatchEvent(endEv);
    expect(onAction).toHaveBeenCalledWith('gpu-fan-curve', 'setFanCurve', [
      { x: 40, y: 30 },
      { x: 60, y: 55 },
      { x: 88, y: 100 },
    ]);

    controller.destroy();
  });

  it('renderPluginV3Card renders declared shortcut.icon and falls back safely to power', () => {
    const snap: PluginCardSnapshot = {
      cardId: '@plugin:demo.fan:fan1',
      pluginId: 'demo.fan',
      deviceId: 'fan1',
      name: '桌面风扇',
      category: 'cooler',
      connection: 'connected',
      subtitle: '已连接',
      active: true,
      shortcut: { kind: 'action', action: 'cycle', icon: 'fan' },
      reloadEpoch: 1,
      revision: 1,
    };
    const card = renderPluginV3Card(snap, vi.fn(), 'medium') as unknown as MiniNode;
    const svg = card.querySelector('.device-shortcut svg');
    expect(svg?.dataset.iconName).toBe('fan');

    updatePluginV3Card(
      card as unknown as HTMLElement,
      {
        ...snap,
        shortcut: { kind: 'power', action: 'toggle', icon: 'nonexistent-icon' },
        revision: 2,
      },
      'medium'
    );
    expect(card.querySelector('.device-shortcut svg')?.dataset.iconName).toBe('power');
  });

  it('pluginsSettings refreshes plugin status automatically on plugin-v3-fault window event', async () => {
    let faulted = false;
    const list = vi.fn(async (): Promise<PluginV3Summary[]> => [
      {
        id: 'demo.fault',
        source: { kind: 'installed' },
        enabled: true,
        reloadEpoch: 1,
        manifest: { name: '状态测试插件', version: '1.0.0' },
        status: faulted
          ? { state: 'faulted', code: 'OOM', reason: '内存超限', atMs: 123 }
          : { state: 'running' },
      },
    ]);
    const panel = pluginsSettings({
      api: {
        list,
        pickAndImportZip: vi.fn(async () => null),
        pickDir: vi.fn(async () => null),
        linkDir: vi.fn(),
        reload: vi.fn(async () => 2),
        setEnabled: vi.fn(async () => {}),
        uninstall: vi.fn(async () => {}),
      },
    }) as unknown as MiniNode;
    (document.body as unknown as MiniNode).append(panel);
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(panel.textContent).toContain('运行中');

    faulted = true;
    window.dispatchEvent(new Event('plugin-v3-fault'));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(list).toHaveBeenCalledTimes(2);
    expect(panel.textContent).toContain('已熔断');
    expect(panel.textContent).toContain('内存超限');
  });
});
