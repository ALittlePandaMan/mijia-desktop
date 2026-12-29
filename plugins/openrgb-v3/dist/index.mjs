// OpenRGB SDK Client + `standard.lighting` Service Seam Provider (Plugin API v3 Benchmark Plugin).
// Connects to OpenRGB SDK Server on `127.0.0.1:6742` (`net.loopback.ports: [6742]`), encodes
// authentic OpenRGB binary frames (`"ORGB"` header + LE u32 fields), and exposes
// `standard.lighting@1.0.0` so downstream plugins can drive unified desktop RGB lighting.

const OPENRGB_MAGIC = [0x4f, 0x52, 0x47, 0x42]; // "ORGB"
const PKT_SET_CLIENT_NAME = 50;
const PKT_UPDATE_LEDS = 1050;
const DEFAULT_PORT = 6742;

let hostCtx = null;
let tcpHandle = null;
let connected = false;
let sdkPort = DEFAULT_PORT;

const state = {
  power: true,
  mode: 'static',
  brightness: 80,
  color: '#0ad2c7',
  packetsSent: 0,
  zones: [
    { id: 'zone-mobo', name: '主板灯带', leds: 12 },
    { id: 'zone-ram', name: '内存灯效', leds: 8 },
    { id: 'zone-desk', name: '桌面氛围灯', leds: 16 },
  ],
};

function parseHexRgb(hex) {
  const clean = String(hex ?? '#0ad2c7').replace(/^#/, '').trim();
  const norm = clean.length === 3
    ? clean.split('').map((c) => c + c).join('')
    : clean.padEnd(6, '0').slice(0, 6);
  const r = parseInt(norm.slice(0, 2), 16) || 0;
  const g = parseInt(norm.slice(2, 4), 16) || 0;
  const b = parseInt(norm.slice(4, 6), 16) || 0;
  return [r, g, b];
}

function encodeOpenRgbPacket(devIdx, pktId, payloadBytes) {
  const payload = payloadBytes instanceof Uint8Array ? payloadBytes : new Uint8Array(0);
  const buf = new Uint8Array(16 + payload.length);
  const view = new DataView(buf.buffer);
  buf.set(OPENRGB_MAGIC, 0);
  view.setUint32(4, devIdx >>> 0, true);
  view.setUint32(8, pktId >>> 0, true);
  view.setUint32(12, payload.length >>> 0, true);
  buf.set(payload, 16);
  return buf;
}

function encodeUpdateLedsPayload(hexColor, brightness, power) {
  const [r0, g0, b0] = parseHexRgb(hexColor);
  const scale = power ? Math.max(0, Math.min(100, brightness)) / 100 : 0;
  const r = Math.round(r0 * scale);
  const g = Math.round(g0 * scale);
  const b = Math.round(b0 * scale);
  const ledCount = state.zones.reduce((sum, z) => sum + z.leds, 0);
  // OpenRGB UpdateLEDs payload: [data_size: u32][led_count: u16][R,G,B,0 * led_count]
  const totalBytes = 6 + ledCount * 4;
  const out = new Uint8Array(totalBytes);
  const view = new DataView(out.buffer);
  view.setUint32(0, totalBytes, true);
  view.setUint16(4, ledCount, true);
  for (let i = 0; i < ledCount; i++) {
    const off = 6 + i * 4;
    out[off] = r;
    out[off + 1] = g;
    out[off + 2] = b;
    out[off + 3] = 0;
  }
  return out;
}

async function sendLightingFrame() {
  const payload = encodeUpdateLedsPayload(state.color, state.brightness, state.power);
  const pkt = encodeOpenRgbPacket(0, PKT_UPDATE_LEDS, payload);
  if (tcpHandle) {
    await tcpHandle.send(pkt);
  }
  state.packetsSent += 1;
}

function publishState() {
  hostCtx.devices.publishState('openrgb-main', {
    connection: connected ? 'connected' : 'disconnected',
    properties: {
      power: state.power,
      mode: state.mode,
      brightness: state.brightness,
      color: state.color,
      packetsSent: state.packetsSent,
    },
  });
}

async function connectOpenRgbIfAvailable() {
  const offlineMock = (await hostCtx.storage.get('offlineMock')) === true;
  if (offlineMock) {
    connected = true;
    return;
  }
  try {
    tcpHandle = await hostCtx.net.connectTcp('127.0.0.1', sdkPort, { timeoutMs: 800 });
    connected = true;
    tcpHandle.onData(() => {
      // Acknowledge server replies; state stays synchronized locally.
    });
    const nameBytes = new TextEncoder().encode('MijiaDesktop\0');
    await tcpHandle.send(encodeOpenRgbPacket(0, PKT_SET_CLIENT_NAME, nameBytes));
    state.packetsSent += 1;
  } catch (err) {
    tcpHandle = null;
    connected = false;
    hostCtx.log.info('OpenRGB loopback SDK server not reachable yet', {
      port: sdkPort,
      error: String(err),
    });
  }
}

export default {
  async setup(ctx) {
    hostCtx = ctx;
    const savedPort = await ctx.storage.get('port');
    if (typeof savedPort === 'number' && savedPort >= 1 && savedPort <= 65535) {
      sdkPort = Math.trunc(savedPort);
    }

    ctx.devices.register({
      deviceId: 'openrgb-main',
      name: 'OpenRGB 桌搭灯效',
      category: 'light',
      riskTier: 'L1',
      properties: {
        power: { label: '电源', valueType: 'boolean', readable: true, writable: true },
        mode: {
          label: '灯效模式',
          valueType: 'enum',
          readable: true,
          writable: true,
          enumValues: [
            { value: 'static', label: '静态单色' },
            { value: 'breathing', label: '呼吸灯' },
            { value: 'spectrum', label: '幻彩循环' },
          ],
        },
        brightness: {
          label: '亮度',
          valueType: 'number',
          readable: true,
          writable: true,
          min: 1,
          max: 100,
          step: 1,
          unit: '%',
        },
        color: { label: '主色', valueType: 'string', readable: true, writable: true },
        packetsSent: { label: '已发送帧', valueType: 'number', readable: true, writable: false },
      },
      actions: {
        toggle: {
          label: '开关',
          description: '切换 OpenRGB 灯光电源',
          inputSchema: { type: 'object', properties: {}, additionalProperties: false },
          riskTier: 'L1',
          idempotent: false,
        },
        setBrightness: {
          label: '调整亮度',
          description: '调整 OpenRGB 灯光亮度百分比',
          inputSchema: {
            type: 'object',
            properties: { brightness: { type: 'number', minimum: 1, maximum: 100 } },
            additionalProperties: false,
          },
          riskTier: 'L1',
          idempotent: true,
        },
        setColor: {
          label: '设置颜色',
          description: '设置 OpenRGB 主色十六进制色值',
          inputSchema: {
            type: 'object',
            properties: { color: { type: 'string' } },
            additionalProperties: false,
          },
          riskTier: 'L1',
          idempotent: true,
        },
        setMode: {
          label: '切换灯效',
          description: '切换 OpenRGB 灯光模式',
          inputSchema: {
            type: 'object',
            properties: { mode: { type: 'string' } },
            additionalProperties: false,
          },
          riskTier: 'L1',
          idempotent: true,
        },
      },
      card: {
        artwork: 'assets/openrgb.png',
        subtitle: [
          { prop: 'power' },
          { prop: 'mode' },
          { prop: 'brightness', suffix: '%' },
        ],
        activeProp: 'power',
        shortcut: { kind: 'power', prop: 'power', action: 'toggle' },
        largePresentation: {
          kind: 'brightness',
          prop: 'brightness',
          action: 'setBrightness',
          label: '亮度',
          min: 1,
          max: 100,
          step: 1,
          unit: '%',
        },
      },
    });

    await connectOpenRgbIfAvailable();
    publishState();

    // Provide `standard.lighting@1.0.0` via cross-plugin Service Seam.
    ctx.services.provide('standard.lighting', '1.0.0', {
      async setColor(params, meta) {
        if (!params || typeof params.hex !== 'string') {
          throw new Error('hex color string is required');
        }
        state.color = params.hex;
        state.power = true;
        await sendLightingFrame();
        publishState();
        return {
          ok: true,
          color: state.color,
          brightness: state.brightness,
          packetsSent: state.packetsSent,
          caller: meta.callerPluginId,
          hop: meta.causal.hop,
        };
      },
      async setBrightness(params) {
        const next = Math.max(1, Math.min(100, Math.round(Number(params?.brightness ?? 80))));
        state.brightness = next;
        await sendLightingFrame();
        publishState();
        return { ok: true, brightness: state.brightness, packetsSent: state.packetsSent };
      },
      async listZones() {
        return { zones: state.zones, connected };
      },
    });

    ctx.onDispose(async () => {
      if (tcpHandle) {
        const h = tcpHandle;
        tcpHandle = null;
        await h.close().catch(() => {});
      }
    });
  },

  renderDetail(deviceId) {
    if (deviceId !== 'openrgb-main') return [];
    const blocks = [
      {
        type: 'header',
        blockId: 'openrgb-header',
        title: 'OpenRGB 桌搭灯效',
        artwork: 'assets/openrgb.png',
        connection: {
          label: connected ? '已连接 OpenRGB SDK' : '未检测到 OpenRGB 服务',
          online: connected,
          transport: `127.0.0.1:${sdkPort}`,
        },
        status: [
          { label: '亮度', value: `${state.brightness}%`, icon: 'sliders' },
          { label: '已发帧', value: String(state.packetsSent), icon: 'bolt' },
        ],
      },
    ];
    if (!connected) {
      blocks.push({
        type: 'banner',
        blockId: 'openrgb-offline-banner',
        tone: 'warning',
        title: '请先启动 OpenRGB SDK Server',
        message: `请在 OpenRGB 客户端开启本机 SDK 服务器（127.0.0.1:${sdkPort}）后点击重试。`,
        actionLabel: '重新连接',
        action: 'reconnect',
      });
    }
    blocks.push(
      {
        type: 'power-card',
        blockId: 'openrgb-power',
        label: '灯光电源',
        prop: 'power',
        on: state.power,
        action: 'toggle',
      },
      {
        type: 'mode-card',
        blockId: 'openrgb-mode',
        title: '灯效模式',
        prop: 'mode',
        selected: state.mode,
        options: [
          { value: 'static', label: '静态单色', icon: 'color-circle' },
          { value: 'breathing', label: '呼吸灯', icon: 'waves' },
          { value: 'spectrum', label: '幻彩循环', icon: 'sparkles' },
        ],
        action: 'setMode',
      },
      {
        type: 'brightness',
        blockId: 'openrgb-brightness',
        title: '亮度',
        prop: 'brightness',
        value: state.brightness,
        min: 1,
        max: 100,
        step: 1,
        disabled: !state.power,
        action: 'setBrightness',
      },
      {
        type: 'color',
        blockId: 'openrgb-color',
        title: '灯效颜色',
        prop: 'color',
        hex: state.color,
        disabled: !state.power,
        action: 'setColor',
      }
    );
    return blocks;
  },

  async onCardAction({ action, value }) {
    if (action === 'reconnect') {
      await connectOpenRgbIfAvailable();
      publishState();
      return;
    }
    if (action === 'toggle') {
      state.power = !state.power;
      await sendLightingFrame();
      publishState();
      return;
    }
    if (action === 'setBrightness') {
      state.brightness = Math.max(1, Math.min(100, Math.round(Number(value))));
      state.power = true;
      await sendLightingFrame();
      publishState();
      return;
    }
    if (action === 'setMode' && typeof value === 'string') {
      state.mode = value;
      await sendLightingFrame();
      publishState();
      return;
    }
    if (action === 'setColor' && typeof value === 'string') {
      state.color = value;
      state.power = true;
      await sendLightingFrame();
      publishState();
    }
  },

  async onBlockAction({ action, value }) {
    await this.onCardAction({ deviceId: 'openrgb-main', action, value });
  },
};
