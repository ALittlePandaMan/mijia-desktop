import type { Device, DeviceContext } from '../types';
import { icon, type IconName } from '../icons';
import { button, element } from './dom';
import { wheelPicker } from '../ui-kit/overlays/wheel';
import { dialogActions, mountModal } from '../ui-kit/overlays/modal';

interface TimerEntry {
  id: string;
  kind: 'point' | 'period';
  time: string;
  endTime?: string;
  action: 'on' | 'off';
  repeat: string;
  enabled: boolean;
}

interface SceneEntry {
  id: string;
  name: string;
  trigger: string;
  targetDid: string;
  targetName: string;
  action: 'on' | 'off';
  enabled: boolean;
}

const timerState = new Map<string, TimerEntry[]>();
const sceneState = new Map<string, SceneEntry[]>();
const cleaningState = new Set<string>();
let nextEntryId = 0;

function scopeKey(device: Device, context?: DeviceContext): string {
  return `${device.did}|${context ? JSON.stringify(context) : ''}`;
}

function featureButton(label: string, className: string, iconName: IconName, onClick: () => void): HTMLButtonElement {
  const node = button('', className, onClick, iconName);
  node.setAttribute('aria-label', label);
  return node;
}

function emptyState(iconName: IconName, label: string): HTMLElement {
  return element('div', 'air-feature-empty', element('span', 'air-feature-empty-icon', icon(iconName)), element('span', '', label));
}

function optionGroup<T extends string>(label: string, options: readonly { value: T; text: string }[], selected: T, choose: (value: T) => void): HTMLElement {
  const row = element('div', 'air-feature-option-row', element('span', 'air-feature-option-label', label));
  const group = element('div', 'air-feature-options');
  const buttons = options.map(option => {
    const node = button(option.text, 'air-feature-option', () => {
      selected = option.value;
      sync();
      choose(option.value);
    });
    return node;
  });
  const sync = () => buttons.forEach((node, index) => {
    const active = options[index].value === selected;
    node.classList.toggle('selected', active);
    node.setAttribute('aria-pressed', String(active));
  });
  group.append(...buttons);
  row.append(group);
  sync();
  return row;
}

function timePicker(initial: string, changed: (value: string) => void) {
  const [initialHour = 7, initialMinute = 0] = initial.split(':').map(Number);
  let hour = initialHour, minute = initialMinute;
  const pad = (value: number) => String(value).padStart(2, '0');
  const read = () => `${pad(hour)}:${pad(minute)}`;
  const hours = wheelPicker('时', Array.from({ length: 24 }, (_, index) => index), hour, value => {
    hour = value;
    changed(read());
  }, value => `${pad(value)}时`);
  const minutes = wheelPicker('分', Array.from({ length: 60 }, (_, index) => index), minute, value => {
    minute = value;
    changed(read());
  }, value => `${pad(value)}分`);
  return { node: element('div', 'air-feature-time', hours.node, minutes.node), read };
}

export function airConditionerLinkCard(
  key: 'timer' | 'scenes' | 'self-clean',
  label: string,
  description: string | undefined,
  iconName: IconName,
  onClick: () => void,
): HTMLElement {
  const node = button('', 'native-card device-row-card air-conditioner-link-card', onClick);
  node.dataset.airFeature = key;
  node.setAttribute('aria-label', description ? `${label}，${description}` : label);
  const copy = element('span', 'air-conditioner-link-copy', element('strong', '', label));
  if (description) copy.append(element('span', '', description));
  node.append(element('span', 'air-conditioner-link-icon', icon(iconName)), copy,
    element('span', 'air-conditioner-link-chevron', icon('chevron')));
  return node;
}

export function openAirConditionerTimers(device: Device, context?: DeviceContext): void {
  const key = scopeKey(device, context);
  const entries = timerState.get(key) ?? [];
  timerState.set(key, entries);
  let stage: 'list' | 'add' | 'point' | 'period' = 'list';
  let editing = false;
  let overlay: HTMLElement;
  const close = () => overlay?.remove();
  const dialog = element('section', 'air-feature-dialog air-timer-dialog');
  const back = featureButton('返回', 'air-feature-back', 'chevron', () => {
    if (stage === 'list') close();
    else { stage = 'list'; render(); }
  });
  const edit = featureButton('编辑', 'air-feature-edit', 'edit', () => { editing = !editing; render(); });
  const title = element('h2', 'air-feature-title', '定时开关');
  const body = element('div', 'air-feature-body');
  const footer = element('div', 'air-feature-footer');
  dialog.append(element('header', 'air-feature-header', back, edit), title, body, footer);
  const modal = mountModal({ dialog, label: '定时开关', backdropClass: 'air-feature-backdrop', close, initial: () => back });
  overlay = modal.root;
  document.body.append(overlay);

  const toggleEntry = (entry: TimerEntry) => {
    entry.enabled = !entry.enabled;
    render();
  };
  const entryRow = (entry: TimerEntry) => {
    const row = element('div', 'air-feature-entry');
    const main = button('', 'air-feature-entry-main', () => toggleEntry(entry));
    main.setAttribute('role', 'switch');
    main.setAttribute('aria-checked', String(entry.enabled));
    main.setAttribute('aria-label', `${entry.time} ${entry.action === 'on' ? '开启' : '关闭'}`);
    const detail = entry.kind === 'point' ? `定点 · ${entry.repeat}` : `定时段 · ${entry.time}-${entry.endTime ?? ''}`;
    main.append(element('span', 'air-feature-entry-icon', icon('clock')),
      element('span', 'air-feature-entry-copy', element('strong', '', entry.time), element('span', '', detail)),
      element('span', `air-feature-switch${entry.enabled ? ' on' : ''}`));
    row.append(main);
    if (editing) row.append(featureButton('删除定时', 'air-feature-delete', 'trash', () => {
      const index = entries.indexOf(entry);
      if (index >= 0) entries.splice(index, 1);
      render();
    }));
    return row;
  };
  const timeForm = (kind: 'point' | 'period') => {
    let time = '07:00', endTime = '22:00', action: 'on' | 'off' = 'on', repeat = '每天';
    const first = timePicker(time, value => { time = value; });
    const content = element('div', 'air-feature-form',
      element('div', 'air-feature-field', element('span', 'air-feature-field-label', kind === 'point' ? '开关时间' : '开始时间'), first.node));
    if (kind === 'period') {
      const second = timePicker(endTime, value => { endTime = value; });
      content.append(element('div', 'air-feature-field', element('span', 'air-feature-field-label', '结束时间'), second.node));
    }
    content.append(optionGroup('动作', [{ value: 'on' as const, text: '开启' }, { value: 'off' as const, text: '关闭' }], action, value => { action = value; }),
      optionGroup('重复', [
        { value: '一次', text: '一次' }, { value: '每天', text: '每天' },
        { value: '工作日', text: '工作日' }, { value: '周末', text: '周末' },
      ], repeat, value => { repeat = value; }));
    return { content, save: () => entries.push({ id: `timer-${++nextEntryId}`, kind, time, endTime: kind === 'period' ? endTime : undefined, action, repeat, enabled: true }) };
  };

  function render() {
    edit.hidden = stage !== 'list';
    edit.setAttribute('aria-label', editing ? '完成' : '编辑');
    title.textContent = stage === 'add' ? '添加定时' : stage === 'point' ? '定点开关设备'
      : stage === 'period' ? '定时段开关设备' : '定时开关';
    body.replaceChildren();
    footer.replaceChildren();
    if (stage === 'list') {
      body.append(entries.length ? element('div', 'air-feature-entries', ...entries.map(entryRow)) : emptyState('clock', '定时列表为空'));
      footer.append(featureButton('添加定时', 'air-feature-add', 'plus', () => { stage = 'add'; render(); }));
      return;
    }
    if (stage === 'add') {
      body.append(element('div', 'air-feature-sheet',
        element('strong', '', '添加定时'),
        button('定点开关设备', 'air-feature-sheet-item', () => { stage = 'point'; render(); }),
        button('定时段开关设备', 'air-feature-sheet-item', () => { stage = 'period'; render(); })));
      footer.append(button('取消', 'air-feature-cancel', () => { stage = 'list'; render(); }));
      return;
    }
    const form = timeForm(stage === 'point' ? 'point' : 'period');
    body.append(form.content);
    footer.append(dialogActions([
      button('取消', 'air-feature-cancel', () => { stage = 'list'; render(); }),
      button('保存', 'air-feature-save primary', () => { form.save(); stage = 'list'; editing = false; render(); }),
    ], 'air-feature-actions', 'div'));
  }
  render();
}

export function openAirConditionerScenes(device: Device, context: DeviceContext | undefined, devices: readonly Device[]): void {
  const key = scopeKey(device, context);
  const entries = sceneState.get(key) ?? [];
  sceneState.set(key, entries);
  const targets = devices.filter(candidate => candidate.did !== device.did);
  let stage: 'list' | 'add' = 'list';
  let editing = false;
  let overlay: HTMLElement;
  const close = () => overlay?.remove();
  const dialog = element('section', 'air-feature-dialog air-scene-dialog');
  const back = featureButton('返回', 'air-feature-back', 'chevron', () => {
    if (stage === 'list') close();
    else { stage = 'list'; render(); }
  });
  const edit = featureButton('编辑', 'air-feature-edit', 'edit', () => { editing = !editing; render(); });
  const title = element('h2', 'air-feature-title', '智能场景');
  const body = element('div', 'air-feature-body');
  const footer = element('div', 'air-feature-footer');
  dialog.append(element('header', 'air-feature-header', back, edit), title, body, footer);
  const modal = mountModal({ dialog, label: '智能场景', backdropClass: 'air-feature-backdrop', close, initial: () => back });
  overlay = modal.root;
  document.body.append(overlay);

  const entryRow = (entry: SceneEntry) => {
    const row = element('div', 'air-feature-entry');
    const main = button('', 'air-feature-entry-main', () => { entry.enabled = !entry.enabled; render(); });
    main.setAttribute('role', 'switch');
    main.setAttribute('aria-checked', String(entry.enabled));
    main.setAttribute('aria-label', entry.name);
    main.append(element('span', 'air-feature-entry-icon', icon('device')),
      element('span', 'air-feature-entry-copy', element('strong', '', entry.name),
        element('span', '', `${entry.trigger} · ${entry.targetName}${entry.action === 'on' ? '开启' : '关闭'}`)),
      element('span', `air-feature-switch${entry.enabled ? ' on' : ''}`));
    row.append(main);
    if (editing) row.append(featureButton('删除场景', 'air-feature-delete', 'trash', () => {
      const index = entries.indexOf(entry);
      if (index >= 0) entries.splice(index, 1);
      render();
    }));
    return row;
  };

  function render() {
    edit.hidden = stage !== 'list';
    edit.setAttribute('aria-label', editing ? '完成' : '编辑');
    title.textContent = stage === 'list' ? '智能场景' : '添加场景';
    body.replaceChildren();
    footer.replaceChildren();
    if (stage === 'list') {
      body.append(entries.length ? element('div', 'air-feature-entries', ...entries.map(entryRow))
        : emptyState('device', '暂无联动场景'));
      footer.append(featureButton('添加场景', 'air-feature-add', 'plus', () => { stage = 'add'; render(); }));
      return;
    }
    let name = `${device.name}联动`;
    let trigger = '开启时';
    let targetDid = targets[0]?.did ?? '';
    let action: 'on' | 'off' = 'on';
    const nameInput = element('input', 'air-feature-input') as HTMLInputElement;
    nameInput.type = 'text';
    nameInput.value = name;
    nameInput.setAttribute('aria-label', '场景名称');
    nameInput.addEventListener('input', () => { name = nameInput.value.trim(); });
    const targetSelect = element('select', 'air-feature-select') as HTMLSelectElement;
    targetSelect.setAttribute('aria-label', '联动设备');
    for (const target of targets) {
      const option = element('option', '', target.name) as HTMLOptionElement;
      option.value = target.did;
      targetSelect.append(option);
    }
    if (targetDid) targetSelect.value = targetDid;
    targetSelect.disabled = !targets.length;
    targetSelect.addEventListener('change', () => { targetDid = targetSelect.value; });
    const form = element('div', 'air-feature-form',
      element('label', 'air-feature-field', element('span', 'air-feature-field-label', '场景名称'), nameInput),
      optionGroup('触发条件', [
        { value: '开启时', text: '开启时' }, { value: '关闭时', text: '关闭时' },
        { value: '制冷时', text: '制冷时' }, { value: '制热时', text: '制热时' },
      ], trigger, value => { trigger = value; }),
      element('label', 'air-feature-field', element('span', 'air-feature-field-label', '联动设备'), targetSelect),
      optionGroup('联动动作', [{ value: 'on' as const, text: '开启' }, { value: 'off' as const, text: '关闭' }], action, value => { action = value; }));
    body.append(form);
    const save = button('保存', 'air-feature-save primary', () => {
      if (!targetDid) return;
      const target = targets.find(candidate => candidate.did === targetDid);
      entries.push({ id: `scene-${++nextEntryId}`, name: name || `${device.name}联动`, trigger, targetDid,
        targetName: target?.name ?? '其他设备', action, enabled: true });
      stage = 'list';
      editing = false;
      render();
    });
    save.disabled = !targets.length;
    footer.append(dialogActions([button('取消', 'air-feature-cancel', () => { stage = 'list'; render(); }), save], 'air-feature-actions', 'div'));
  }
  render();
}

export function openAirConditionerSelfClean(device: Device, context?: DeviceContext): void {
  const key = scopeKey(device, context);
  let overlay: HTMLElement;
  const close = () => overlay?.remove();
  const dialog = element('section', 'air-feature-dialog air-clean-dialog');
  const back = featureButton('返回', 'air-feature-back', 'chevron', close);
  const title = element('h2', 'air-feature-title', '自清洁');
  const body = element('div', 'air-feature-body');
  const footer = element('div', 'air-feature-footer');
  dialog.append(element('header', 'air-feature-header', back), title, body, footer);
  const modal = mountModal({ dialog, label: '自清洁', backdropClass: 'air-feature-backdrop', close, initial: () => back });
  overlay = modal.root;
  document.body.append(overlay);

  const render = () => {
    const running = cleaningState.has(key);
    body.replaceChildren(element('div', 'air-clean-art', icon('droplet')),
      element('div', `air-clean-progress${running ? ' running' : ''}`));
    footer.replaceChildren(button(running ? '停止' : '开始', running ? 'air-feature-cancel' : 'air-feature-save primary', () => {
      if (running) cleaningState.delete(key);
      else cleaningState.add(key);
      render();
    }));
  };
  render();
}
