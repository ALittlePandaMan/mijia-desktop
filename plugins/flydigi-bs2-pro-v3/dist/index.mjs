/**
 * 飞智 BS2 Pro — Plugin API v3 卡片版（纯标准 ESM，零依赖）。
 *
 * 严格遵循经验证的 Flydigi BS2 Pro BLE GATT 0x5A 0xA5 协议：
 * - Service: 0000fff0-0000-1000-8000-00805f9b34fb
 * - Notify : 0000fff1-0000-1000-8000-00805f9b34fb (0x09 型号 / 0xEF 心跳 / 0x08 切挡回复)
 * - Write  : 0000fff2-0000-1000-8000-00805f9b34fb (WriteWithResponse)
 */

const SERVICE_UUID = '0000fff0-0000-1000-8000-00805f9b34fb';
const CHAR_NOTIFY = '0000fff1-0000-1000-8000-00805f9b34fb';
const CHAR_WRITE = '0000fff2-0000-1000-8000-00805f9b34fb';
const DEVICE_ID = 'bs2-pro';

function buildFrame(command, data = []) {
  const frame = new Uint8Array(5 + data.length);
  frame[0] = 0x5a;
  frame[1] = 0xa5;
  frame[2] = command & 0xff;
  frame[3] = (data.length + 2) & 0xff;
  for (let i = 0; i < data.length; i++) {
    frame[4 + i] = data[i] & 0xff;
  }
  let sum = 0;
  for (let i = 2; i < frame.length - 1; i++) {
    sum = (sum + frame[i]) & 0xff;
  }
  frame[frame.length - 1] = sum;
  return frame;
}

function parseFrame(bytes) {
  if (!(bytes instanceof Uint8Array) || bytes.length < 5) return null;
  if (bytes[0] !== 0x5a || bytes[1] !== 0xa5) return null;
  const command = bytes[2];
  const length = bytes[3];
  if (length < 2) return null;
  const checksumIndex = length + 2;
  // Native Windows BLE notifications may carry trailing zero padding up to 255 bytes.
  if (bytes.length < checksumIndex + 1) return null;
  let sum = 0;
  for (let i = 2; i < checksumIndex; i++) {
    sum = (sum + bytes[i]) & 0xff;
  }
  if (bytes[checksumIndex] !== sum) return null;
  return { command, payload: bytes.subarray(4, checksumIndex) };
}

function decodeSupplyCap(byte0) {
  const cls = (byte0 >> 5) & 3;
  if (cls === 1) return 2700;
  if (cls === 2) return 3300;
  if (cls === 3) return 4000;
  return null;
}

function maxGearForCap(cap) {
  if (cap === 2700) return 2;
  if (cap === 3300) return 3;
  if (cap === 4000) return 4;
  return 2;
}

let hostCtx = null;
let bleConn = null;
let notifyHandle = null;
let telemetryTimer = null;
let speedPollInFlight = false;
let lastSpeedPollMs = -Infinity;
let state = {
  variant: null,
  running: false,
  smart: false,
  gear: 1,
  supplyCap: null,
  actualRpm: null,
  targetRpm: null,
  cpuTemp: null,
};

function requestLiveSpeedPoll() {
  if (!bleConn || speedPollInFlight) return;
  const now = typeof performance !== 'undefined' ? performance.now() : Date.now();
  if (now - lastSpeedPollMs < 400) return;
  speedPollInFlight = true;
  lastSpeedPollMs = now;
  void bleConn
    .write(SERVICE_UUID, CHAR_WRITE, buildFrame(0x22, []))
    .catch(() => {})
    .finally(() => {
      speedPollInFlight = false;
    });
}

function publishCurrentState(connection = 'connected') {
  if (!hostCtx) return;
  const props = {
    gear: state.gear,
    smart: state.smart,
    actualRpm: state.actualRpm,
    targetRpm: state.targetRpm,
  };
  if (state.cpuTemp !== null) {
    props.cpuTemp = state.cpuTemp;
  }
  hostCtx.devices.publishState(DEVICE_ID, {
    connection,
    properties: props,
  });
}

function handleNotifyFrame(bytes) {
  const parsed = parseFrame(bytes);
  if (!parsed) return;
  const { command, payload } = parsed;

  if (command === 0x09 && payload.length >= 1) {
    if (payload[0] === 0xff) state.variant = '标准版';
    else if (payload[0] === 0x02) state.variant = 'EVA';
    return;
  }

  if (command === 0x22 && payload.length >= 4) {
    state.actualRpm = payload[0] | (payload[1] << 8);
    state.targetRpm = payload[2] | (payload[3] << 8);
    publishCurrentState('connected');
    return;
  }

  if (command === 0xef && payload.length >= 7) {
    state.running = (payload[0] & 1) === 0;
    state.gear = ((payload[0] >> 1) & 3) + 1;
    state.supplyCap = decodeSupplyCap(payload[0]);
    state.smart = (payload[1] & 1) !== 0;
    state.actualRpm = payload[3] | (payload[4] << 8);
    state.targetRpm = payload[5] | (payload[6] << 8);
    publishCurrentState('connected');
    if (Math.abs(state.actualRpm - state.targetRpm) > 100) {
      requestLiveSpeedPoll();
    }
  }
}

async function sampleTelemetry() {
  if (!hostCtx || !hostCtx.capabilities.has('telemetry')) return;
  try {
    const samples = await hostCtx.telemetry.read(['cpuTemperature']);
    if (samples && samples.cpuTemperature && typeof samples.cpuTemperature.value === 'number') {
      state.cpuTemp = samples.cpuTemperature.value;
      if (state.actualRpm !== null) {
        publishCurrentState('connected');
      }
    }
  } catch (err) {
    hostCtx.log.warn('Telemetry sample skipped', { error: String(err) });
  }
}

export default {
  async setup(ctx) {
    hostCtx = ctx;
    state = {
      variant: null,
      running: false,
      smart: false,
      gear: 1,
      supplyCap: null,
      actualRpm: null,
      targetRpm: null,
      cpuTemp: null,
    };

    ctx.devices.register({
      deviceId: DEVICE_ID,
      name: '飞智 BS2 Pro',
      category: 'cooler',
      riskTier: 'L1',
      properties: {
        gear: {
          label: '散热档位',
          valueType: 'enum',
          enumValues: [
            { value: 1, label: '静音' },
            { value: 2, label: '标准' },
            { value: 3, label: '超频' },
            { value: 4, label: '狂暴' },
          ],
          readable: true,
          writable: true,
        },
        smart: {
          label: '智能温控',
          valueType: 'boolean',
          readable: true,
          writable: true,
        },
        actualRpm: {
          label: '实时转速',
          valueType: 'integer',
          unit: 'rpm',
          min: 0,
          max: 5000,
          step: 10,
          readable: true,
          writable: false,
        },
        targetRpm: {
          label: '目标转速',
          valueType: 'integer',
          unit: 'rpm',
          min: 0,
          max: 5000,
          step: 50,
          readable: true,
          writable: true,
        },
        cpuTemp: {
          label: '主机 CPU 温度',
          valueType: 'integer',
          unit: '°C',
          min: 0,
          max: 130,
          readable: true,
          writable: false,
        },
      },
      actions: {
        cycleGear: {
          label: '切换散热档位',
          description: '在当前供电上限允许的档位间顺序切换。',
          inputSchema: {
            type: 'object',
            additionalProperties: false,
            properties: {},
          },
          riskTier: 'L1',
          idempotent: false,
        },
        setGear: {
          label: '指定散热档位',
          description: '切换到指定手动档位（1-4）。',
          inputSchema: {
            type: 'object',
            additionalProperties: false,
            properties: {
              gear: { type: 'integer', minimum: 1, maximum: 4 },
            },
            required: ['gear'],
          },
          riskTier: 'L1',
          idempotent: true,
        },
      },
      card: {
        artwork: 'assets/bs2-pro.webp',
        subtitle: [
          { literal: '已连接' },
          { prop: 'gear' },
          { prop: 'actualRpm', suffix: ' rpm' },
        ],
        activeProp: 'actualRpm',
        shortcut: {
          kind: 'action',
          action: 'cycleGear',
        },
      },
    });

    await sampleTelemetry();

    const devices = await ctx.ble.scan({ includeUnpaired: false });
    const target = devices.find(
      (d) => typeof d.name === 'string' && d.name.toLowerCase().includes('bs2pro')
    );
    if (!target) {
      ctx.devices.publishState(DEVICE_ID, { connection: 'disconnected' });
      return;
    }

    bleConn = await ctx.ble.connect(target.id);
    notifyHandle = await bleConn.onNotify(SERVICE_UUID, CHAR_NOTIFY, handleNotifyFrame);
    await bleConn.write(SERVICE_UUID, CHAR_WRITE, buildFrame(0x09, []));

    telemetryTimer = ctx.scheduler.setInterval(() => {
      void sampleTelemetry();
    }, 5000);

    ctx.onDispose(() => {
      if (telemetryTimer) {
        telemetryTimer.dispose();
        telemetryTimer = null;
      }
      if (notifyHandle) {
        notifyHandle.dispose();
        notifyHandle = null;
      }
      if (bleConn) {
        const conn = bleConn;
        bleConn = null;
        void conn.close().catch(() => {});
      }
    });
  },

  async onCardAction(event) {
    if (!bleConn || event.deviceId !== DEVICE_ID) return;
    if (state.variant !== '标准版') {
      throw new Error(
        state.variant === null
          ? '尚未确认设备版本，暂不可写入。'
          : '仅 BS2 Pro 标准版支持手动切挡。'
      );
    }

    const maxGear = maxGearForCap(state.supplyCap);
    let nextGear;
    if (event.action === 'setGear' && event.value && typeof event.value.gear === 'number') {
      nextGear = Math.max(1, Math.min(maxGear, Math.trunc(event.value.gear)));
    } else if (event.action === 'cycleGear') {
      nextGear = state.gear >= maxGear ? 1 : state.gear + 1;
    } else {
      return;
    }

    if (state.smart) {
      await bleConn.write(SERVICE_UUID, CHAR_WRITE, buildFrame(0x24, []));
    }
    await bleConn.write(SERVICE_UUID, CHAR_WRITE, buildFrame(0x08, [nextGear]));
    if (hostCtx) {
      await hostCtx.storage.set('lastGear', nextGear);
    }
  },
};
