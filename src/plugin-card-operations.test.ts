import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { PluginCardOperations } from './plugin-card-operations';
import type { PluginCardSnapshot } from './plugin-card-snapshot';

const raw: PluginCardSnapshot = {
  cardId: '@plugin:mock.light:desk', pluginId: 'mock.light', deviceId: 'desk',
  name: '灯', category: 'light', active: false, connection: 'connected', revision: 1,
  subtitle: '关 | 0% | 12 W',
  projectionParts: [{ prop: 'on' }, { prop: 'level', suffix: '%' }, { literal: '12 W' }],
  shortcut: { kind: 'power', prop: 'on', action: 'toggle' },
  largePresentation: { kind: 'brightness', prop: 'level' }, largeState: { value: 0 },
};
const controls = new PluginCardOperations(() => {});
beforeEach(() => { vi.useFakeTimers(); controls.accept(raw); });
afterEach(() => { controls.reset(); vi.useRealTimers(); });

it('projects power, caption and latest dependent edit without modifying plugin data', async () => {
  const submit = vi.fn(async () => {});
  const power = controls.shortcut(submit);
  expect(controls.display(raw).active).toBe(true);
  expect(controls.pending('power')).toBe(true);
  expect(controls.pending('value')).toBe(false);
  expect(controls.display(raw, 12).subtitle).toBe('开 | 12% | 12 W');
  expect(controls.display(raw).subtitle).toBe('开 | 0% | 12 W');
  const edits = [20, 60].map(n => controls.write('value', n, submit));
  expect(controls.display(raw).subtitle).toBe('开 | 60% | 12 W');
  await Promise.all([power, ...edits]);
  expect(submit.mock.calls).toEqual([[true], [60]]);
  expect(raw.largeState?.value).toBe(0);
  const mismatch = { ...raw, revision: 2, active: true, subtitle: '开 | 10% | 12 W', largeState: { value: 10 } };
  controls.accept(mismatch);
  vi.advanceTimersByTime(29999);
  expect(controls.display(mismatch).largeState?.value).toBe(60);
  vi.advanceTimersByTime(1);
  expect(controls.display(mismatch)).toBe(mismatch);
});

it('rejects dependent writes on failure, without undoing a newer reversal', async () => {
  let fail!: () => void;
  const power = controls.shortcut(() => new Promise<void>((_, reject) => { fail = reject; }));
  await Promise.resolve();
  const send = vi.fn(async () => {});
  const pending = controls.write('value', 44, send);
  fail();
  await Promise.all([power, pending]);
  expect(send).not.toHaveBeenCalled();
  expect(controls.display(raw)).toBe(raw);
  const older = controls.write('value', 80, () => new Promise<void>((_, reject) => { fail = reject; }));
  await Promise.resolve();
  const newer = controls.write('value', 0, send);
  fail();
  await Promise.all([older, newer]);
  expect(send.mock.calls).toEqual([[0]]);
  expect(controls.display(raw).largeState?.value).toBe(0);
});

it('confirms only from newer snapshots and resets unsent work on account change', async () => {
  const send = vi.fn(async () => {});
  await controls.write('value', 12, send);
  controls.accept({ ...raw, largeState: { value: 12 } });
  expect(controls.display(raw)).not.toBe(raw);
  const confirmed = { ...raw, largeState: { value: 12 }, revision: 2 };
  controls.accept(confirmed);
  expect(controls.display(confirmed)).toBe(confirmed);
  const queued = controls.write('value', 77, send);
  controls.reset();
  controls.accept(raw);
  await queued;
  expect(send).toHaveBeenCalledTimes(1);
  expect(controls.display(raw)).toBe(raw);
});

it('deduplicates action-only shortcuts without inventing a power state', async () => {
  const action = { ...raw, shortcut: { kind: 'action' as const, action: 'ping' } };
  controls.accept(action);
  const send = vi.fn(async () => {});
  await Promise.all([controls.shortcut(send), controls.shortcut(send)]);
  expect(send.mock.calls).toEqual([[undefined]]);
  expect(controls.display(action)).toBe(action);
});
