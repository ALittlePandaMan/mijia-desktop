import { describe, expect, it } from 'vitest';
import { PluginV3CardsStore, type CardsSyncTransport } from './plugin-v3';
import type { PluginCardDelta, PluginCardSnapshot } from './plugin-card-snapshot';

function sampleCard(rev: number, subtitle: string): PluginCardSnapshot {
  return {
    cardId: '@plugin:flydigi.bs2-pro:bs2-pro',
    pluginId: 'flydigi.bs2-pro',
    deviceId: 'bs2-pro',
    name: '飞智 BS2 Pro',
    category: 'cooler',
    artwork: 'assets/bs2-pro.webp',
    connection: 'connected',
    subtitle,
    active: true,
    revision: rev,
  };
}

describe('PluginV3CardsStore', () => {
  it('applies incremental deltas and self-heals revision gaps after 30s sleep', async () => {
    let listener: ((d: PluginCardDelta) => void) | undefined;
    let syncCalls: number[] = [];
    let nextSyncResponse = {
      reset: true,
      revision: 1,
      deltas: [] as PluginCardDelta[],
      cards: [sampleCard(1, '已连接 | 均衡 | 2400 rpm')],
    };

    const transport: CardsSyncTransport = {
      sync: async (lastRev) => {
        syncCalls.push(lastRev);
        return nextSyncResponse;
      },
      listenDelta: async (handler) => {
        listener = handler;
        return () => {
          listener = undefined;
        };
      },
    };

    const store = new PluginV3CardsStore(transport);
    let changes = 0;
    store.subscribe(() => {
      changes++;
    });

    await store.start();
    expect(syncCalls).toEqual([0]);
    expect(store.revision).toBe(1);
    expect(store.get('@plugin:flydigi.bs2-pro:bs2-pro')?.subtitle).toBe('已连接 | 均衡 | 2400 rpm');

    // Contiguous revision 2 applies directly without extra sync.
    listener!({
      revision: 2,
      pluginId: 'flydigi.bs2-pro',
      ops: [
        {
          op: 'patch',
          patch: {
            cardId: '@plugin:flydigi.bs2-pro:bs2-pro',
            subtitle: '已连接 | 超频 | 3000 rpm',
          },
        },
      ],
    });
    expect(store.revision).toBe(2);
    expect(store.get('@plugin:flydigi.bs2-pro:bs2-pro')?.subtitle).toBe('已连接 | 超频 | 3000 rpm');
    expect(syncCalls).toEqual([0]);

    // Simulate 30s sleep gap: revision jumps from 2 to 5 -> triggers self-healing sync(2).
    nextSyncResponse = {
      reset: false,
      revision: 5,
      deltas: [
        {
          revision: 5,
          pluginId: 'flydigi.bs2-pro',
          ops: [
            {
              op: 'patch',
              patch: {
                cardId: '@plugin:flydigi.bs2-pro:bs2-pro',
                subtitle: '已连接 | 狂暴 | 3700 rpm',
              },
            },
          ],
        },
      ],
      cards: undefined as unknown as PluginCardSnapshot[],
    };
    listener!({
      revision: 5,
      pluginId: 'flydigi.bs2-pro',
      ops: [],
    });
    await new Promise((r) => setTimeout(r, 10));
    expect(syncCalls).toEqual([0, 2]);
    expect(store.revision).toBe(5);
    expect(store.get('@plugin:flydigi.bs2-pro:bs2-pro')?.subtitle).toBe('已连接 | 狂暴 | 3700 rpm');
    expect(changes).toBeGreaterThanOrEqual(3);

    store.dispose();
    expect(listener).toBeUndefined();
  });

  it('accepts multi-plugin coalesced batches without dropping updates or triggering spurious sync', async () => {
    let listener: ((d: PluginCardDelta) => void) | undefined;
    const syncCalls: number[] = [];
    const transport: CardsSyncTransport = {
      sync: async (lastRev) => {
        syncCalls.push(lastRev);
        return {
          reset: true,
          revision: 1,
          deltas: [],
          cards: [sampleCard(1, '已连接 | 静音 | 1700 rpm')],
        };
      },
      listenDelta: async (handler) => {
        listener = handler;
        return () => {
          listener = undefined;
        };
      },
    };

    const store = new PluginV3CardsStore(transport);
    await store.start();
    expect(syncCalls).toEqual([0]);

    // Same 100ms coalesced batch covering revisions 2..=4 across two distinct plugins.
    listener!({
      fromRevision: 2,
      revision: 4,
      pluginId: '*',
      ops: [
        {
          op: 'patch',
          patch: {
            cardId: '@plugin:flydigi.bs2-pro:bs2-pro',
            subtitle: '已连接 | 超频 | 3000 rpm',
            reloadEpoch: 2,
          },
        },
        {
          op: 'upsert',
          card: {
            cardId: '@plugin:demo.sensor:temp-1',
            pluginId: 'demo.sensor',
            deviceId: 'temp-1',
            name: '桌面温湿度',
            category: 'sensor',
            connection: 'connected',
            subtitle: '24.5 °C',
            active: true,
            reloadEpoch: 0,
            revision: 4,
          },
        },
      ],
    });

    expect(syncCalls).toEqual([0]);
    expect(store.revision).toBe(4);
    expect(store.get('@plugin:flydigi.bs2-pro:bs2-pro')?.subtitle).toBe('已连接 | 超频 | 3000 rpm');
    expect(store.get('@plugin:flydigi.bs2-pro:bs2-pro')?.reloadEpoch).toBe(2);
    expect(store.get('@plugin:demo.sensor:temp-1')?.subtitle).toBe('24.5 °C');
    store.dispose();
  });
});
