export const cardResizeTiming = { duration: 300, easing: 'cubic-bezier(.25,.1,.25,1)' };

/** Keep the header continuous when a large template replaces the medium card layout. */
export function captureCardHeader(card: HTMLElement) {
  const media = matchMedia('(prefers-reduced-motion: reduce)');
  if (media.matches || !card.isConnected) return;
  const width = card.offsetWidth;
  const scale = width && card.getBoundingClientRect().width / width;
  if (!scale) return;
  const parts = Array.from(card.querySelectorAll<HTMLElement>(
    '.device-card-content > .device-card-label,.device-card-top > .device-artwork'
  ), node => ({ node, before: node.getBoundingClientRect() }));

  return (controls: HTMLElement) => {
    for (const { node } of parts) {
      for (const effect of node.getAnimations()) if (effect.id === 'card-header-move') effect.cancel();
    }
    const moves = parts.map(({ node, before }) => {
      const after = node.getBoundingClientRect();
      return { node, x: (before.left - after.left) / scale, y: (before.top - after.top) / scale };
    });
    const animations: Animation[] = [];
    for (const { node, x, y } of moves) {
      if (Math.abs(x) + Math.abs(y) < .5) continue;
      const effect = node.animate([{ translate: `${x}px ${y}px` }, { translate: 'none' }], cardResizeTiming);
      effect.id = 'card-header-move';
      animations.push(effect);
    }
    if (!controls.hidden) animations.push(controls.animate([{ opacity: 0 }, { opacity: 1 }], cardResizeTiming));
    if (animations.length) {
      const stop = () => { if (media.matches) for (const animation of animations) animation.cancel(); };
      media.addEventListener('change', stop);
      void Promise.allSettled(animations.map(a => a.finished)).then(() => media.removeEventListener('change', stop));
    }
  };
}
