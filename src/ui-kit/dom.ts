export type Child = Node | string | null | undefined | false;

export function element<K extends keyof HTMLElementTagNameMap>(tag: K, className = '', ...children: Child[]): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) node.className = className;
  for (const child of children) if (child !== null && child !== undefined && child !== false) node.append(child);
  return node;
}

export function button(label: string, className: string, press: () => void, graphic?: Node): HTMLButtonElement {
  const node = element('button', className, graphic, label ? element('span', '', label) : null);
  node.type = 'button';
  node.addEventListener('click', press);
  return node;
}
