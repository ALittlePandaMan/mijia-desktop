import type { Component } from '../component';
import { controlHeading } from '../controls/control-heading';
import { checkbox } from '../controls/form';
import { button, element } from '../dom';
import './plugin-blocks.css';

export interface ChecklistCardItem {
  id: string;
  label: string;
  subtitle?: string;
  group?: string;
  checked: boolean;
  disabled?: boolean;
}

export interface ChecklistCardState {
  blockId: string;
  title: string;
  searchable: boolean;
  items: readonly ChecklistCardItem[];
  submitLabel?: string;
  onToggle: (itemId: string, checked: boolean, selectedIds: string[]) => void;
  onSubmit?: (selectedIds: string[]) => void;
}

/** Searchable & grouped multi-device selection checklist block (`checklist`). */
export function checklistCard(initial: ChecklistCardState): Component<ChecklistCardState> {
  let state = initial;
  let query = '';
  let dirty = false;
  let knownItemIds = new Set<string>(initial.items.map((item) => item.id));
  const localSelection = new Set<string>(
    initial.items.filter((item) => item.checked).map((item) => item.id)
  );

  const isBatchMode = (s: ChecklistCardState) => Boolean(s.submitLabel && s.onSubmit);

  const heading = controlHeading(initial.title, { tag: 'h3' });
  const searchInput = element('input', 'plugin-checklist-search');
  searchInput.type = 'search';
  searchInput.placeholder = '搜索项目';
  searchInput.setAttribute('aria-label', `搜索 ${initial.title}`);

  const listWrap = element('div', 'plugin-checklist-groups');
  const submitBtn = button(initial.submitLabel ?? '确认', 'plugin-pill-button is-primary', () => {
    dirty = false;
    state.onSubmit?.([...localSelection]);
  });
  const footerWrap = element('div', 'plugin-file-picker-row', element('span'), submitBtn);

  const root = element(
    'section',
    'native-card plugin-block-card plugin-checklist-card',
    heading.root,
    searchInput,
    listWrap,
    footerWrap
  );

  const renderRows = () => {
    const q = query.trim().toLocaleLowerCase();
    const filtered = state.items.filter(
      (item) =>
        !q ||
        item.label.toLocaleLowerCase().includes(q) ||
        (item.subtitle?.toLocaleLowerCase().includes(q) ?? false) ||
        (item.group?.toLocaleLowerCase().includes(q) ?? false)
    );
    heading.setValue(`${localSelection.size} / ${state.items.length}`);

    if (!filtered.length) {
      listWrap.replaceChildren(element('p', 'plugin-checklist-empty', '没有匹配项'));
      return;
    }

    const byGroup = new Map<string, ChecklistCardItem[]>();
    for (const item of filtered) {
      const key = item.group ?? '';
      const arr = byGroup.get(key) ?? [];
      arr.push(item);
      byGroup.set(key, arr);
    }

    const sections: HTMLElement[] = [];
    for (const [groupName, items] of byGroup) {
      const rows = items.map((item) => {
        const cb = checkbox(
          item.label,
          localSelection.has(item.id),
          `plugin-checklist-${state.blockId}-${item.id}`,
          (checked) => {
            if (isBatchMode(state)) dirty = true;
            if (checked) localSelection.add(item.id);
            else localSelection.delete(item.id);
            heading.setValue(`${localSelection.size} / ${state.items.length}`);
            state.onToggle(item.id, checked, [...localSelection]);
          },
          !!item.disabled
        );
        const copy = element(
          'div',
          'plugin-checklist-copy',
          element('span', 'plugin-checklist-label', item.label),
          item.subtitle ? element('span', 'plugin-checklist-subtitle', item.subtitle) : null
        );
        return element('label', 'plugin-checklist-row', cb, copy);
      });
      sections.push(
        element(
          'div',
          'plugin-checklist-group',
          groupName ? element('p', 'plugin-checklist-group-title', groupName) : null,
          ...rows
        )
      );
    }
    listWrap.replaceChildren(...sections);
  };

  searchInput.addEventListener('input', () => {
    query = searchInput.value;
    renderRows();
  });

  const update = (next: ChecklistCardState) => {
    state = next;
    heading.setTitle(next.title);
    searchInput.hidden = !next.searchable;

    const nextIds = new Set(next.items.map((item) => item.id));
    const baseSetReplaced = next.items.some((item) => !knownItemIds.has(item.id));
    const batch = isBatchMode(next);

    if (batch && dirty && !baseSetReplaced) {
      // Preserve uncommitted local selection across background refreshes; prune only removed IDs.
      for (const id of [...localSelection]) {
        if (!nextIds.has(id)) localSelection.delete(id);
      }
    } else {
      dirty = false;
      localSelection.clear();
      for (const item of next.items) {
        if (item.checked) localSelection.add(item.id);
      }
    }
    knownItemIds = nextIds;

    if (batch) {
      submitBtn.textContent = next.submitLabel!;
      footerWrap.hidden = false;
    } else {
      footerWrap.hidden = true;
    }
    renderRows();
  };

  update(initial);
  return { root, update };
}
