export const cardResizeTiming = { duration: 300, easing: 'cubic-bezier(.25,.1,.25,1)' };

const active = new WeakMap<HTMLElement, Animation[]>();
const reduce = () => matchMedia('(prefers-reduced-motion: reduce)');

export function cancelCardMotion(card: HTMLElement) {
  const animations = active.get(card);
  if (!animations) return;
  active.delete(card);
  for (const effect of animations) effect.cancel();
  card.classList.remove('card-resizing', 'card-controls-leaving');
}

export function pauseCardMotion(card: HTMLElement) {
  for (const effect of active.get(card) ?? []) effect.pause();
}

/** Measure in local CSS pixels, including a desktop host's content scale. */
export function captureCardHeader(card: HTMLElement) {
  const content = card.querySelector<HTMLElement>(':scope > .device-card-content');
  const title = content?.querySelector<HTMLElement>(':scope > .device-card-label');
  const artwork = content?.querySelector<HTMLElement>('.device-card-top > .device-artwork');
  if (!content || !title || !artwork || !card.isConnected) return;
  const box = card.getBoundingClientRect();
  const scale = box.width / parseFloat(getComputedStyle(card).width);
  if (!scale || !Number.isFinite(scale)) return;
  const local = (node: HTMLElement) => {
    const r = node.getBoundingClientRect();
    return { x: (r.left - box.left) / scale, y: (r.top - box.top) / scale, width: r.width / scale };
  };
  const fonts = [title.querySelector('h3'), title.querySelector('.device-room')].map(node =>
    node ? getComputedStyle(node).fontSize : undefined);
  const body = content.querySelector<HTMLElement>('.card-template-controls');
  const visible = body && (!body.hidden || card.classList.contains('card-controls-leaving'));
  const opacity = visible ? Number(getComputedStyle(body).opacity) : 0;
  const rect = visible ? body.getBoundingClientRect() : undefined;
  const exit = rect ? { left: `${(rect.left - box.left) / scale}px`, width: `${rect.width / scale}px`,
    bottom: `${(box.bottom - rect.bottom) / scale}px` } : {};
  return { content, title, artwork, label: local(title), art: local(artwork), fonts, body, opacity, exit };
}

type Header = NonNullable<ReturnType<typeof captureCardHeader>>;
const position = ({ x, y, width }: Header['label']) => ({ translate: `${x}px ${y}px`, width: `${width}px` });

/** Read all destinations before the grid writes the first animation. During the
 * transition the two parts use the card origin, independent of flex/grid reflow. */
export function measureCardMotion(card: HTMLElement, from: Header, duration = cardResizeTiming.duration) {
  const to = captureCardHeader(card);
  if (!to || from.title !== to.title || from.artwork !== to.artwork) return;
  return () => {
    const media = reduce();
    if (media.matches) return;
    const effects: Animation[] = [];
    const play = (node: Element, frames: Keyframe[]) => {
      const animation = node.animate(frames, { ...cardResizeTiming, duration, fill: 'both' });
      effects.push(animation);
      return animation;
    };
    card.classList.add('card-resizing');
    play(to.title, [position(from.label), position(to.label)]).id = 'card-header-move';
    play(to.artwork, [from.art, to.art].map(part => ({ ...position(part), height: `${part.width}px` })));
    [to.title.querySelector('h3'), to.title.querySelector('.device-room')].forEach((node, i) => {
      if (node && from.fonts[i] && from.fonts[i] !== to.fonts[i])
        play(node, [{ fontSize: from.fonts[i] }, { fontSize: to.fonts[i] }]);
    });
    if (to.body && from.opacity !== to.opacity) {
      const leaving = to.body.hidden;
      card.classList.toggle('card-controls-leaving', leaving);
      // Make room for the moving label before the controls become visible.
      const box = leaving ? from.exit : {};
      play(to.body, [
        { ...box, opacity: from.opacity }, { ...box, opacity: leaving ? 0 : from.opacity, offset: leaving ? .45 : .55 },
        { ...box, opacity: to.opacity },
      ]);
    }
    active.set(card, effects);
    const stop = () => { if (active.get(card) === effects) cancelCardMotion(card); };
    media.addEventListener('change', stop);
    void Promise.allSettled(effects.map(a => a.finished)).then(() => {
      media.removeEventListener('change', stop);
      stop();
    });
  };
}

/** A first presentation may arrive while the outer width is still interpolating.
 * Measure against its final size, then use only the remaining part of the resize. */
export function captureLateTemplate(card: HTMLElement, bounds: {width: number; height: number}) {
  if (reduce().matches) return;
  const from = captureCardHeader(card);
  if (!from) return;
  const elapsed = Number(active.get(card)?.[0]?.currentTime ?? cardResizeTiming.duration);
  cancelCardMotion(card);
  return () => {
    const { style } = from.content;
    const { width, height } = style;
    let play;
    try {
      style.width = `${bounds.width}px`;
      style.height = `${bounds.height}px`;
      play = measureCardMotion(card, from, Math.max(100, cardResizeTiming.duration - elapsed));
    } finally {
      style.width = width;
      style.height = height;
    }
    play?.();
  };
}
