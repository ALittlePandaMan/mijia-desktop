import { describe, expect, it, vi } from 'vitest';
import { routerPageEligible, routerSpeedReading, RouterState } from './router';
import type { Device, DeviceContext, RouterReport } from './types';

const context: DeviceContext = { homeId: 'home', generation: 1, did: 'router-fixture' };
const report: RouterReport = {
  did: context.did, model: 'xiaomi.router.rd08', fetchedAt: 1, network: 'unknown',
  upload: { value: 0, unit: 'B/s' }, download: { value: 1918, unit: 'B/s' }, wifi7: null,
};

describe('router speeds', () => {
  it('recognizes router families and keeps repeaters on their own page', () => {
    const device: Device = { did: context.did, name: 'router', model: 'xiaomi.router.r1350', online: true, roomId: 'room', roomName: 'room' };
    expect(routerPageEligible(device)).toBe(true);
    expect(routerPageEligible({ ...device, model: 'isa.router.mr01hl' })).toBe(true);
    expect(routerPageEligible({ ...device, model: 'xiaomi.plc.v1' })).toBe(false);
  });

  it.each([
    [120, 'KByte/s', '120', 'KB/S'],
    [8, 'kbps', '1', 'KB/S'],
    [8, 'Mbps', '1', 'MB/S'],
    [8, 'MBps', '8', 'MB/S'],
    [8, 'b/s', '1', 'B/S'],
    [8, 'B/s', '8', 'B/S'],
    [1, 'MiB/s', '1', 'MB/S'],
    [1918, 'B/s', '2', 'KB/S'],
    [1e9, 'B/s', '1', 'GB/S'],
    [0, 'B/s', '0', 'KB/S'],
    [1, 'bit/s', '<1', 'B/S'],
    [2.5, null, '—', ''],
    [0, 'none', '—', ''],
  ])('formats %s %s without decimals', (value, unit, expected, expectedUnit) => {
    expect(routerSpeedReading({ value, unit })).toEqual({ value: expected, unit: expectedUnit });
  });

  it('keeps unavailable and out-of-range samples empty', () => {
    expect(routerSpeedReading(null)).toEqual({ value: '—', unit: '' });
    for (const value of [-1, Infinity, NaN, Number.MAX_SAFE_INTEGER + 1]) {
      expect(routerSpeedReading({ value, unit: 'B/s' })).toEqual({ value: '—', unit: '' });
    }
  });
});

describe('router read lifecycle', () => {
  it('serializes refreshes and ignores a pending reply after switching account', async () => {
    let finish!: (value: RouterReport) => void;
    const read = vi.fn(() => new Promise<RouterReport>(resolve => { finish = resolve; }));
    const state = new RouterState(read, vi.fn(), vi.fn());
    state.bind(context, report.model, 'first-account');
    const pending = state.load(context);
    await state.load(context);
    expect(read).toHaveBeenCalledTimes(1);
    state.bind(context, report.model, 'second-account');
    finish(report);
    await pending;
    expect(state.report).toBeUndefined();
    expect(state.loading).toBe(false);
  });

  it('accepts the bound model and drops a previous reading on a newer failure', async () => {
    const failure = { kind: 'permissionDenied', message: 'Denied', retryable: false };
    const read = vi.fn<() => Promise<RouterReport>>().mockResolvedValueOnce(report).mockRejectedValueOnce(failure);
    const failed = vi.fn();
    const state = new RouterState(read, vi.fn(), failed);
    state.bind(context, report.model, 'account');
    await state.load(context);
    expect(state.report).toBe(report);
    await state.load(context);
    expect(state.report).toBeUndefined();
    expect(failed).toHaveBeenCalledWith(failure);
    state.close();
    await state.load(context);
    expect(read).toHaveBeenCalledTimes(2);
  });

  it('never accepts a reply for a different model or device', async () => {
    for (const reply of [{ ...report, did: 'other' }, { ...report, model: 'xiaomi.router.r4ac' }]) {
      const state = new RouterState(async () => reply, vi.fn(), vi.fn());
      state.bind(context, report.model, 'account');
      await state.load(context);
      expect(state.error?.kind).toBe('protocol');
      expect(state.report).toBeUndefined();
    }
  });
});
