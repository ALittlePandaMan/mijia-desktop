import rules from './device-icons.json';
import glyphs from './device-glyphs.json';

type CategoryIcon = keyof typeof glyphs;

function lookup<T>(table: Record<string, T>, key: string): T | undefined {
  return Object.hasOwn(table, key) ? table[key] : undefined;
}

function iconFor(model: string, product: string, stored?: string): CategoryIcon {
  if (stored && Object.hasOwn(glyphs, stored)) return stored as CategoryIcon;
  const parts = model.toLowerCase().split('.');
  const family = parts.length === 3 ? parts[1] : '';
  const mapped = lookup(rules.exceptions, family) ?? lookup(rules.modelFamilies, family)
    ?? lookup(rules.categories, family);
  if (mapped) return mapped as CategoryIcon;

  const name = product.toLowerCase();
  for (const [icon, keywords] of Object.entries(rules.keywords)) {
    if (keywords.some(keyword => {
      if (/[^\x00-\x7f]/.test(keyword)) return name.includes(keyword);
      return new RegExp('(?<![a-z0-9])' + keyword + '(?![a-z0-9])').test(name);
    })) return icon as CategoryIcon;
  }
  return 'device';
}

export function DeviceCategoryIcon({model, product, icon}: {model: string; product: string; icon?: string}) {
  const kind = iconFor(model, product, icon);
  return <span className="device-glyph" data-device-icon={kind} aria-hidden="true">
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75"
      strokeLinecap="round" strokeLinejoin="round">
      <path d={glyphs[kind]}/>
    </svg>
  </span>;
}
