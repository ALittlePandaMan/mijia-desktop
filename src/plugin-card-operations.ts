import { deriveCardSubtitle, type PluginCardSnapshot } from './plugin-card-snapshot';
import { PropertyOperations } from './property-operations';

type Field = 'power' | 'value';
type Submit = (value: boolean | number | undefined) => Promise<void>;
const noTransport = async () => { throw new Error('Plugin state is push-only'); };

/** One queue per plugin device. Only a fresh plugin snapshot can confirm a target. */
export class PluginCardOperations {
  private readonly intents = new PropertyOperations(noTransport, noTransport, () => {
    if (!this.receiving) this.changed();
  });
  private receiving = false;
  private raw?: PluginCardSnapshot;
  private generation = 0;
  private order = 0;
  private queue = Promise.resolve();
  private readonly sent = new Map<Field, { revision: number; after: number }>();
  private actionPending = false;

  constructor(private readonly changed: () => void) {}

  reset(): void {
    ++this.generation;
    this.queue = Promise.resolve();
    this.actionPending = false;
    this.raw = undefined;
    this.sent.clear();
    this.intents.reset();
  }

  accept(next?: PluginCardSnapshot): void {
    const prev = this.raw;
    if (!next || next.connection !== 'connected' || prev && (
      next.cardId !== prev.cardId || next.reloadEpoch !== prev.reloadEpoch ||
      JSON.stringify(next.shortcut) !== JSON.stringify(prev.shortcut) ||
      JSON.stringify(next.largePresentation) !== JSON.stringify(prev.largePresentation)
    )) this.reset();
    if (!next || this.raw && next.revision <= this.raw.revision) return;
    this.raw = next;
    this.receiving = true;
    try {
      this.observe('power');
      this.observe('value');
    } finally {
      this.receiving = false;
    }
  }

  private observe(key: Field): void {
    const raw = this.raw;
    const ticket = this.sent.get(key);
    if (!raw || !ticket || raw.revision <= ticket.after ||
        ticket.revision !== this.intents.get(key)?.revision) return;
    if (key === 'power') this.intents.observe(key, raw.active);
    else if (typeof raw.largeState?.value === 'number') this.intents.observe(key, raw.largeState.value);
  }

  pending(key: Field): boolean {
    return this.intents.get(key)?.pending === true;
  }

  display(raw: PluginCardSnapshot, preview?: number): PluginCardSnapshot {
    const power = this.intents.get('power');
    const numeric = this.intents.get('value');
    if (!power?.pending && !numeric?.pending && preview === undefined) return raw;
    const active = power?.pending ? power.target === true : raw.active;
    const value = preview ?? (numeric?.pending ? numeric.target : raw.largeState?.value);
    const props: Record<string, unknown> = Object.create(null);
    if (raw.shortcut?.prop) props[raw.shortcut.prop] = active;
    if (raw.largePresentation?.prop) props[raw.largePresentation.prop] = value;
    const subtitle = raw.projectionParts?.length
      ? deriveCardSubtitle(raw.projectionParts, props) : raw.subtitle;
    return { ...raw, subtitle, active, largeState: raw.largeState && { ...raw.largeState, value } };
  }

  shortcut(send: Submit): Promise<void> {
    const raw = this.raw;
    if (!raw || raw.connection !== 'connected' || !raw.shortcut) return Promise.resolve();
    if (raw.shortcut.kind === 'power' && raw.shortcut.prop) {
      return this.write('power', !this.display(raw).active, send);
    }
    // Action-only bindings have no absolute state. Never replay a toggle.
    if (this.actionPending) return Promise.resolve();
    this.actionPending = true;
    const epoch = this.generation;
    return this.enqueue(async () => {
      try { await send(undefined); } catch { this.changed(); }
      finally { if (epoch === this.generation) this.actionPending = false; }
    });
  }

  private enqueue(submit: () => Promise<void>): Promise<void> {
    const epoch = this.generation;
    this.queue = this.queue.then(() => epoch === this.generation ? submit() : undefined);
    return this.queue;
  }

  write(key: Field, value: boolean | number, send: Submit): Promise<void> {
    const raw = this.raw;
    if (!raw || raw.connection !== 'connected') return Promise.resolve();
    const prev = this.intents.get(key);
    if (prev?.pending && prev.target === value) return this.queue;
    const power = this.intents.get('power');
    const dependencies = key === 'value' && power?.pending && power.target === true
      ? [{ key: 'power', revision: power.revision }] : [];
    const baseline = key === 'power' ? raw.active :
      typeof raw.largeState?.value === 'number' ? raw.largeState.value : null;
    this.intents.reflect(key, value, baseline, ++this.order, dependencies, { confirmationPolicy: 'submitOnly' });
    const intent = this.intents.get(key)!;
    const epoch = this.generation;
    return this.enqueue(async () => {
      if (!intent.pending || this.intents.get(key) !== intent) return;
      if (dependencies.length && (power !== this.intents.get('power') || power?.outcome === 'rejected')) {
        this.intents.reject(key, intent.revision);
        return;
      }
      const after = this.raw!.revision;
      try {
        await send(value);
      } catch {
        if (epoch === this.generation) this.intents.reject(key, intent.revision);
        return;
      }
      if (epoch !== this.generation || this.intents.get(key) !== intent) return;
      this.sent.set(key, { revision: intent.revision, after });
      this.observe(key);
    });
  }
}
