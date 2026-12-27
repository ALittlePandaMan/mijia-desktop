import type { Component } from '../component';
import { controlHeading } from '../controls/control-heading';
import { button, element } from '../dom';
import './plugin-blocks.css';

export interface FilePickerCardState {
  title: string;
  description?: string;
  accept: readonly string[];
  maxBytes: number;
  selectedName?: string;
  disabled?: boolean;
  onPick: () => void;
}

function formatByteLimit(bytes: number): string {
  if (bytes >= 1024 * 1024) {
    const mb = bytes / (1024 * 1024);
    return `${Number.isInteger(mb) ? mb : mb.toFixed(1)} MiB`;
  }
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KiB`;
  return `${bytes} B`;
}

/**
 * Scoped file-picker block (`file-picker`).
 * Displays only the file basename (never raw disk path) and delegates selection to host dialog.
 */
export function filePickerCard(initial: FilePickerCardState): Component<FilePickerCardState> {
  let state = initial;
  const heading = controlHeading(initial.title, { tag: 'h3' });
  const desc = element('p', 'plugin-file-picker-meta');
  const selectedName = element('span', 'plugin-file-picker-name');
  const pickBtn = button('选择文件', 'plugin-pill-button is-primary', () => {
    if (!pickBtn.disabled) state.onPick();
  });
  const row = element('div', 'plugin-file-picker-row', selectedName, pickBtn);
  const root = element(
    'section',
    'native-card plugin-block-card plugin-file-picker-card',
    heading.root,
    desc,
    row
  );

  const update = (next: FilePickerCardState) => {
    state = next;
    heading.setTitle(next.title);
    const metaParts: string[] = [];
    if (next.description) metaParts.push(next.description);
    if (next.accept.length) metaParts.push(`格式：${next.accept.join(' / ')}`);
    if (next.maxBytes > 0) metaParts.push(`上限：${formatByteLimit(next.maxBytes)}`);
    desc.textContent = metaParts.join(' · ');
    desc.hidden = metaParts.length === 0;
    selectedName.textContent = next.selectedName ? next.selectedName : '未选择文件';
    pickBtn.disabled = !!next.disabled;
  };

  update(initial);
  return { root, update };
}
