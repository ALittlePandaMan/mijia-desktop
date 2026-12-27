/**
 * 飞智 BS2 Pro — Plugin API v3 完整版（纯标准 ESM，零依赖）。
 *
 * 严格遵循经验证的 Flydigi BS2 Pro BLE GATT 0x5A 0xA5 协议：
 * - Service: 0000fff0-0000-1000-8000-00805f9b34fb
 * - Notify : 0000fff1-0000-1000-8000-00805f9b34fb
 * - Write  : 0000fff2-0000-1000-8000-00805f9b34fb (WriteWithResponse)
 *
 * 仅在确认 `variant === '标准版'` 后才允许下发任何写入指令（含挡位、预设转速、
 * 智能温控与 8 点温控曲线、306 字节 RGB 氛围灯效及底座开关）。
 */

const SERVICE_UUID = '0000fff0-0000-1000-8000-00805f9b34fb';
const CHAR_NOTIFY = '0000fff1-0000-1000-8000-00805f9b34fb';
const CHAR_WRITE = '0000fff2-0000-1000-8000-00805f9b34fb';
const DEVICE_ID = 'bs2-pro';

const GEAR_PRESETS = [
  [1300, 1700, 1900],
  [2100, 2400, 2700],
  [2800, 3000, 3300],
  [3500, 3700, 4000],
];

const THERMAL_TEMPS = [30, 40, 50, 60, 70, 80, 90, 100];
const DEFAULT_CUSTOM_CURVE = [1300, 1700, 2100, 2400, 2700, 3000, 3300, 3700];

// Verified profile curves mirrored from plugins/flydigi-cooler/src/thermal.rs
// [mode 0=静音/1=性能][supplyBand 0=2700/1=3300/2=4000][sensor 0=CPU/1=GPU][point 0..7]
const THERMAL_PROFILES = [
  [
    [
      [1300, 1300, 1700, 2100, 2400, 2700, 2700, 2700],
      [1300, 1300, 1700, 2100, 2400, 2700, 2700, 2700],
    ],
    [
      [1300, 1300, 1700, 2100, 2700, 3000, 3300, 3300],
      [1300, 1300, 1700, 2100, 2700, 3000, 3300, 3300],
    ],
    [
      [1300, 1300, 1700, 2100, 2700, 3000, 3300, 3500],
      [1300, 1300, 1700, 2100, 2700, 3000, 3300, 3500],
    ],
  ],
  [
    [
      [1300, 1700, 2100, 2400, 2700, 2700, 2700, 2700],
      [1300, 1700, 2100, 2400, 2700, 2700, 2700, 2700],
    ],
    [
      [1700, 1700, 2100, 2700, 3300, 3300, 3300, 3300],
      [1700, 1700, 2100, 2700, 3300, 3300, 3300, 3300],
    ],
    [
      [1700, 1700, 2100, 2700, 3300, 3500, 4000, 4000],
      [1700, 1700, 2100, 2700, 3300, 3500, 4000, 4000],
    ],
  ],
];

const RGB_PRESETS = ['#0ad2c7', '#558eff', '#ff4d6a', '#ffbc39', '#a855f7', '#22c55e'];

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

function supplyBandForCap(cap) {
  if (cap === 2700) return 0;
  if (cap === 3300) return 1;
  if (cap === 4000) return 2;
  return null;
}

function maxGearForCap(cap) {
  if (cap === 2700) return 2;
  if (cap === 3300) return 3;
  if (cap === 4000) return 4;
  return 2;
}

function parseHexColor(hex) {
  if (typeof hex !== 'string' || !/^#[0-9a-fA-F]{6}$/.test(hex)) return null;
  return [
    parseInt(hex.slice(1, 3), 16),
    parseInt(hex.slice(3, 5), 16),
    parseInt(hex.slice(5, 7), 16),
  ];
}

function encodeRgb306({ effect, brightness, speed, color }) {
  const bright = Math.max(0, Math.min(100, Math.round(Number(brightness) || 0)));
  const spd = speed === 5 || speed === 10 || speed === 15 ? speed : 10;
  const mode = Number.isInteger(effect) && effect >= 0 && effect <= 4 ? effect : 0;
  const primary = parseHexColor(color) ?? [10, 210, 199];

  let colors;
  if (mode === 0) {
    colors = [primary];
  } else if (mode === 1) {
    colors = [primary, [85, 142, 255], [168, 85, 247]];
  } else if (mode === 2) {
    colors = [primary, [0, 180, 255], [85, 142, 255], [168, 85, 247], [255, 77, 106], [255, 188, 57]];
  } else if (mode === 3) {
    colors = [primary, [85, 142, 255]];
  } else {
    colors = [
      [0, 0, 255],
      [0, 127, 127],
      [0, 255, 0],
      [127, 127, 0],
      [255, 0, 0],
      [127, 0, 127],
    ];
  }

  const loopEnd = mode === 0 || mode === 1 ? 0 : mode === 2 || mode === 4 ? 5 : colors.length * 2 - 1;
  const data = new Uint8Array(306);
  data[0] = 0;
  data[1] = 2;
  data[2] = 0;
  data[3] = loopEnd;
  data[4] = spd;
  data[5] = bright;

  for (let led = 0; led < 6; led++) {
    for (let index = 0; index <= loopEnd; index++) {
      let rgb = [0, 0, 0];
      if (mode === 0) {
        rgb = colors[0];
      } else if (mode === 1) {
        rgb = colors[led % colors.length];
      } else if (mode === 2) {
        rgb = colors[(led + index) % colors.length] ?? [0, 0, 0];
      } else if (mode === 3) {
        rgb = index % 2 === 1 ? colors[Math.floor(index / 2)] : [0, 0, 0];
      } else if (mode === 4) {
        rgb = colors[(index + (led % 3)) % 6];
      }
      const offset = 6 + (led * 10 + index) * 3;
      data[offset] = rgb[0];
      data[offset + 1] = rgb[1];
      data[offset + 2] = rgb[2];
    }
  }
  return data;
}

function clampRpm(rpm, cap) {
  const ceiling = cap ?? 4000;
  const stepped = Math.floor(Number(rpm) / 50) * 50;
  return Math.max(1300, Math.min(ceiling, stepped));
}

function normalizeCustomCurve(raw) {
  if (!Array.isArray(raw) || raw.length !== 8) {
    return [...DEFAULT_CUSTOM_CURVE];
  }
  return raw.map((v, i) => {
    const n = Number(v);
    if (!Number.isFinite(n)) return DEFAULT_CUSTOM_CURVE[i];
    return Math.max(1300, Math.min(4000, Math.round(n / 50) * 50));
  });
}

let hostCtx = null;
let bleConn = null;
let notifyHandle = null;
let telemetryTimer = null;
let speedPollInFlight = false;
let lastSpeedPollMs = -Infinity;

let state = createInitialState();

function createInitialState() {
  return {
    connected: false,
    variant: null,
    running: false,
    smart: false,
    gear: 1,
    supplyCap: null,
    actualRpm: null,
    targetRpm: null,
    autoStart: null,
    smartStopMode: null,
    gearLight: null,
    rgbEnabled: null,
    cpuTemp: null,
    gpuTemp: null,
    thermalMode: 0,
    thermalCurve: [...DEFAULT_CUSTOM_CURVE],
    rgbEffect: 0,
    rgbBrightness: 80,
    rgbSpeed: 10,
    rgbColor: '#0ad2c7',
  };
}

function assertWritable() {
  if (!bleConn || !state.connected) {
    throw new Error('飞智 BS2 Pro 未连接。');
  }
  if (state.variant !== '标准版') {
    throw new Error(
      state.variant === null
        ? '尚未确认设备版本，暂不可写入。'
        : '仅 BS2 Pro 标准版支持写入控制。'
    );
  }
}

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

function publishCurrentState(connection = state.connected ? 'connected' : 'disconnected') {
  if (!hostCtx) return;
  const props = {
    gear: state.gear,
    smart: state.smart,
    actualRpm: state.actualRpm,
    targetRpm: state.targetRpm,
  };
  if (state.supplyCap !== null) props.supplyCap = state.supplyCap;
  if (state.autoStart !== null) props.autoStart = state.autoStart;
  if (state.smartStopMode !== null) props.smartStopMode = state.smartStopMode;
  if (state.gearLight !== null) props.gearLight = state.gearLight;
  if (state.rgbEnabled !== null) props.rgbEnabled = state.rgbEnabled;
  if (state.cpuTemp !== null) props.cpuTemp = state.cpuTemp;
  if (state.gpuTemp !== null) props.gpuTemp = state.gpuTemp;
  hostCtx.devices.publishState(DEVICE_ID, {
    connection,
    properties: props,
  });
}

function handleNotifyFrame(bytes) {
  const parsed = parseFrame(bytes);
  if (!parsed) return;
  const { command, payload } = parsed;

  if (command === 0x07 && payload.length >= 1) {
    if (payload[0] === 1) state.supplyCap = 2700;
    else if (payload[0] === 2) state.supplyCap = 3300;
    else if (payload[0] === 3) state.supplyCap = 4000;
    if (state.connected) publishCurrentState('connected');
    return;
  }

  if (command === 0x09 && payload.length >= 1) {
    if (payload[0] === 0xff) state.variant = '标准版';
    else if (payload[0] === 0x02) state.variant = 'EVA';
    return;
  }

  if (command === 0x45 && payload.length >= 1) {
    if (payload[0] === 0) state.rgbEnabled = false;
    else if (payload[0] === 1) state.rgbEnabled = true;
    if (state.connected) publishCurrentState('connected');
    return;
  }

  if (command === 0x22 && payload.length >= 4) {
    state.actualRpm = payload[0] | (payload[1] << 8);
    state.targetRpm = payload[2] | (payload[3] << 8);
    state.connected = true;
    publishCurrentState('connected');
    return;
  }

  if (command === 0xef && payload.length >= 7) {
    state.connected = true;
    state.running = (payload[0] & 1) === 0;
    state.gear = ((payload[0] >> 1) & 3) + 1;
    state.supplyCap = decodeSupplyCap(payload[0]);
    state.smart = (payload[1] & 1) !== 0;
    state.autoStart = (payload[1] & 2) !== 0;
    const stopBits = (payload[1] >> 2) & 3;
    if (stopBits <= 2) state.smartStopMode = stopBits;
    state.gearLight = (payload[2] & 1) !== 0;
    state.actualRpm = payload[3] | (payload[4] << 8);
    state.targetRpm = payload[5] | (payload[6] << 8);
    publishCurrentState('connected');
    if (Math.abs(state.actualRpm - state.targetRpm) > 100) {
      requestLiveSpeedPoll();
    }
  }
}

function computeThermalRpm(temp, sensorIndex) {
  const cap = state.supplyCap;
  const band = supplyBandForCap(cap);
  if (cap === null || band === null) return null;
  const pos = Math.max(0, Math.min(7, Math.floor((temp - 30) / 10)));
  let raw;
  if (state.thermalMode === 2) {
    raw = state.thermalCurve[pos];
  } else {
    const profile = THERMAL_PROFILES[state.thermalMode];
    if (!profile) return null;
    raw = profile[band][sensorIndex][pos];
  }
  return clampRpm(raw, cap);
}

async function applyThermalAutoTick() {
  if (
    !bleConn ||
    !state.connected ||
    state.variant !== '标准版' ||
    !state.smart ||
    !state.running ||
    !(state.actualRpm > 0) ||
    state.supplyCap === null
  ) {
    return;
  }
  const candidates = [];
  if (typeof state.cpuTemp === 'number' && state.cpuTemp >= 1 && state.cpuTemp <= 125) {
    candidates.push([0, state.cpuTemp]);
  }
  if (typeof state.gpuTemp === 'number' && state.gpuTemp >= 1 && state.gpuTemp <= 125) {
    candidates.push([1, state.gpuTemp]);
  }
  if (candidates.length === 0) return;
  candidates.sort((a, b) => (b[1] !== a[1] ? b[1] - a[1] : b[0] - a[0]));
  const [sensorIndex, temp] = candidates[0];
  const target = computeThermalRpm(temp, sensorIndex);
  if (target === null) return;
  const current = state.targetRpm;
  if (current !== null && target === current) return;
  // Verified 2°C hysteresis when ramping down to avoid fan hunting.
  if (current !== null && target < current && current <= state.supplyCap) {
    const hold = computeThermalRpm(temp + 2, sensorIndex);
    if (hold !== null && hold >= current) return;
  }
  await bleConn.write(SERVICE_UUID, CHAR_WRITE, buildFrame(0x21, [target & 0xff, (target >> 8) & 0xff]));
}

async function sampleTelemetry() {
  if (!hostCtx || !hostCtx.capabilities.has('telemetry')) return;
  try {
    const samples = await hostCtx.telemetry.read(['cpuTemperature', 'gpuTemperature']);
    let updated = false;
    if (samples?.cpuTemperature && typeof samples.cpuTemperature.value === 'number') {
      state.cpuTemp = samples.cpuTemperature.value;
      updated = true;
    }
    if (samples?.gpuTemperature && typeof samples.gpuTemperature.value === 'number') {
      state.gpuTemp = samples.gpuTemperature.value;
      updated = true;
    }
    if (updated && state.connected && state.actualRpm !== null) {
      publishCurrentState('connected');
      await applyThermalAutoTick();
    }
  } catch (err) {
    hostCtx.log.warn('Telemetry sample skipped', { error: String(err) });
  }
}

async function writeManualGear(gear) {
  assertWritable();
  const maxGear = maxGearForCap(state.supplyCap);
  const clamped = Math.max(1, Math.min(maxGear, Math.trunc(gear)));
  if (state.smart) {
    await bleConn.write(SERVICE_UUID, CHAR_WRITE, buildFrame(0x24, []));
  }
  await bleConn.write(SERVICE_UUID, CHAR_WRITE, buildFrame(0x08, [clamped]));
  if (hostCtx) {
    await hostCtx.storage.set('lastGear', clamped);
  }
}

async function writeGearPresetSpeed(rpm) {
  assertWritable();
  const cap = state.supplyCap;
  const presets = GEAR_PRESETS[state.gear - 1] ?? [];
  const target = Math.trunc(Number(rpm));
  if (cap === null || target > cap || !presets.includes(target)) {
    throw new Error('所选预设转速超出当前档位或供电上限。');
  }
  if (state.smart) {
    await bleConn.write(SERVICE_UUID, CHAR_WRITE, buildFrame(0x24, []));
  }
  await bleConn.write(
    SERVICE_UUID,
    CHAR_WRITE,
    buildFrame(0x26, [state.gear - 1, target & 0xff, (target >> 8) & 0xff])
  );
}

async function writeCoolingMode(mode) {
  assertWritable();
  if (mode === 'manual') {
    if (state.smart) {
      await bleConn.write(SERVICE_UUID, CHAR_WRITE, buildFrame(0x24, []));
      state.smart = false;
      publishCurrentState('connected');
    }
    return;
  }
  if (mode === 'smart') {
    if (!state.running || !(state.actualRpm > 0) || state.supplyCap === null) {
      throw new Error('风扇运行中且已识别供电上限时才可开启智能温控。');
    }
    if (!state.smart) {
      await bleConn.write(SERVICE_UUID, CHAR_WRITE, buildFrame(0x23, []));
      state.smart = true;
      publishCurrentState('connected');
    }
  }
}

async function writeSmartTargetRpm(rawRpm) {
  assertWritable();
  if (!state.running || !(state.actualRpm > 0) || state.supplyCap === null) {
    throw new Error('风扇运行中且已识别供电上限时才可设置目标转速。');
  }
  const rpm = clampRpm(rawRpm, state.supplyCap);
  if (!state.smart) {
    await bleConn.write(SERVICE_UUID, CHAR_WRITE, buildFrame(0x23, []));
    state.smart = true;
  }
  await bleConn.write(SERVICE_UUID, CHAR_WRITE, buildFrame(0x21, [rpm & 0xff, (rpm >> 8) & 0xff]));
  state.targetRpm = rpm;
  publishCurrentState('connected');
}

async function writeRgbEnabled(enabled) {
  assertWritable();
  const next = Boolean(enabled);
  await bleConn.write(SERVICE_UUID, CHAR_WRITE, buildFrame(0x46, [next ? 1 : 0]));
  state.rgbEnabled = next;
  publishCurrentState('connected');
}

async function applyRgbLighting() {
  assertWritable();
  if (state.rgbEnabled === false) {
    throw new Error('请先开启 RGB 氛围灯开关。');
  }
  const payload306 = encodeRgb306({
    effect: state.rgbEffect,
    brightness: state.rgbBrightness,
    speed: state.rgbSpeed,
    color: state.rgbColor,
  });
  await bleConn.write(SERVICE_UUID, CHAR_WRITE, buildFrame(0x41, []));
  for (let chunkIndex = 0; chunkIndex < 31; chunkIndex++) {
    const start = chunkIndex * 10;
    const chunk = new Uint8Array(11);
    chunk[0] = chunkIndex;
    const slice = payload306.subarray(start, Math.min(start + 10, payload306.length));
    chunk.set(slice, 1);
    await bleConn.write(SERVICE_UUID, CHAR_WRITE, buildFrame(0x47, chunk));
  }
  await bleConn.write(SERVICE_UUID, CHAR_WRITE, buildFrame(0x43, []));
}

function activeCurvePoints() {
  const cap = state.supplyCap ?? 4000;
  const band = supplyBandForCap(state.supplyCap) ?? 2;
  const values =
    state.thermalMode === 2
      ? state.thermalCurve
      : THERMAL_PROFILES[state.thermalMode]?.[band]?.[0] ?? DEFAULT_CUSTOM_CURVE;
  return THERMAL_TEMPS.map((temp, index) => ({
    x: temp,
    y: Math.min(cap, values[index] ?? 1300),
  }));
}

function buildDetailBlocks() {
  const cap = state.supplyCap ?? 4000;
  const maxGear = maxGearForCap(state.supplyCap);
  const writable = state.connected && state.variant === '标准版';
  const smartAllowed = writable && state.running && (state.actualRpm ?? 0) > 0 && state.supplyCap !== null;
  const fmt = (val) => (val === null || val === undefined ? '—' : String(val));

  const subtitleParts = [state.connected ? '已连接' : '未连接'];
  if (state.variant) subtitleParts.push(state.variant);
  if (state.supplyCap !== null) subtitleParts.push(`上限 ${state.supplyCap} rpm`);

  const nodes = [
    {
      type: 'header',
      blockId: 'bs2-header',
      title: '飞智 BS2 Pro',
      subtitle: subtitleParts.join(' · '),
      artwork: 'assets/bs2-pro.webp',
      badge: state.variant ?? (state.connected ? '识别中' : '离线'),
    },
  ];

  if (!state.connected) {
    nodes.push({
      type: 'banner',
      blockId: 'bs2-notice',
      tone: 'warning',
      title: '设备未连接',
      message: '请确认飞智 BS2 Pro 已通电并在系统蓝牙中完成配对。',
    });
  } else if (state.variant === 'EVA') {
    nodes.push({
      type: 'banner',
      blockId: 'bs2-notice',
      tone: 'info',
      title: 'EVA 版只读模式',
      message: '当前已识别为 EVA 版本，为保护硬件仅展示实时读数，不开放写入控制。',
    });
  } else if (state.variant === null) {
    nodes.push({
      type: 'banner',
      blockId: 'bs2-notice',
      tone: 'info',
      title: '正在确认设备版本',
      message: '确认标准版身份后将解锁控制项。',
    });
  }

  nodes.push(
    {
      type: 'readings',
      blockId: 'bs2-readings',
      title: '实时状态',
      items: [
        { id: 'actual-rpm', label: '实时转速', value: fmt(state.actualRpm), unit: 'rpm' },
        { id: 'target-rpm', label: '目标转速', value: fmt(state.targetRpm), unit: 'rpm' },
        { id: 'supply-cap', label: '供电上限', value: fmt(state.supplyCap), unit: 'rpm' },
        { id: 'cpu-temp', label: 'CPU 温度', value: fmt(state.cpuTemp), unit: '°C' },
        { id: 'gpu-temp', label: 'GPU 温度', value: fmt(state.gpuTemp), unit: '°C' },
      ],
    },
    {
      type: 'segmented',
      blockId: 'bs2-cooling-mode',
      title: '散热模式',
      prop: 'smart',
      selected: state.smart ? 'smart' : 'manual',
      options: [
        { value: 'manual', label: '手动档位' },
        { value: 'smart', label: '智能温控' },
      ],
      disabled: !writable,
      action: 'setCoolingMode',
    },
    {
      type: 'mode-card',
      blockId: 'bs2-manual-gear',
      title: '手动档位',
      subtitle: state.supplyCap ? `当前供电最高支持 ${maxGear} 档` : '等待供电上限',
      prop: 'gear',
      selected: state.gear,
      options: [
        { value: 1, label: '静音', disabled: 1 > maxGear },
        { value: 2, label: '标准', disabled: 2 > maxGear },
        { value: 3, label: '超频', disabled: 3 > maxGear },
        { value: 4, label: '狂暴', disabled: 4 > maxGear },
      ],
      disabled: !writable,
      action: 'setGear',
    },
    {
      type: 'mode-card',
      blockId: 'bs2-gear-speed',
      title: '当前档位预设转速',
      subtitle: '写入后切换至对应档位预设值',
      selected: state.targetRpm ?? (GEAR_PRESETS[state.gear - 1]?.[0] ?? 1300),
      options: (GEAR_PRESETS[state.gear - 1] ?? GEAR_PRESETS[0]).map((rpm) => ({
        value: rpm,
        label: `${rpm} rpm`,
        disabled: state.supplyCap !== null && rpm > state.supplyCap,
      })),
      disabled: !writable || state.supplyCap === null,
      action: 'setGearSpeed',
    },
    {
      type: 'slider',
      blockId: 'bs2-target-rpm',
      title: '智能目标转速',
      prop: 'targetRpm',
      value: state.targetRpm,
      min: 1300,
      max: cap,
      step: 50,
      unit: ' rpm',
      decimals: 0,
      disabled: !smartAllowed,
      action: 'setTargetRpm',
    },
    {
      type: 'segmented',
      blockId: 'bs2-thermal-mode',
      title: '温控曲线策略',
      selected: String(state.thermalMode),
      options: [
        { value: '0', label: '静音曲线' },
        { value: '1', label: '性能曲线' },
        { value: '2', label: '自定义 8 点' },
      ],
      disabled: !writable,
      action: 'setThermalMode',
    },
    {
      type: 'curve',
      blockId: 'bs2-thermal-curve',
      title: '8 点温控曲线',
      points: activeCurvePoints(),
      xLabel: '温度 (°C)',
      yLabel: '转速 (rpm)',
      xMin: 30,
      xMax: 100,
      yMin: 1300,
      yMax: cap,
      disabled: !writable || state.thermalMode !== 2,
      action: 'setThermalCurve',
    },
    {
      type: 'switches',
      blockId: 'bs2-rgb-switch',
      title: 'RGB 氛围灯',
      items: [
        {
          id: 'rgb-enabled',
          label: '氛围灯开关',
          prop: 'rgbEnabled',
          checked: state.rgbEnabled === true,
          disabled: !writable,
          action: 'setRgbEnabled',
        },
      ],
    },
    {
      type: 'mode-card',
      blockId: 'bs2-rgb-effect',
      title: '灯效模式',
      selected: state.rgbEffect,
      options: [
        { value: 0, label: '单色常亮' },
        { value: 1, label: '多色分区' },
        { value: 2, label: '流光旋转' },
        { value: 3, label: '呼吸灯' },
        { value: 4, label: '幻彩律动' },
      ],
      disabled: !writable,
      action: 'setRgbEffect',
    },
    {
      type: 'slider',
      blockId: 'bs2-rgb-brightness',
      title: '灯效亮度',
      value: state.rgbBrightness,
      min: 0,
      max: 100,
      step: 5,
      unit: '%',
      decimals: 0,
      disabled: !writable,
      action: 'setRgbBrightness',
    },
    {
      type: 'segmented',
      blockId: 'bs2-rgb-speed',
      title: '灯效速度',
      selected: String(state.rgbSpeed),
      options: [
        { value: '5', label: '慢' },
        { value: '10', label: '中' },
        { value: '15', label: '快' },
      ],
      disabled: !writable,
      action: 'setRgbSpeed',
    },
    {
      type: 'color',
      blockId: 'bs2-rgb-color',
      title: '主色调',
      hex: state.rgbColor,
      presets: RGB_PRESETS,
      disabled: !writable || state.rgbEffect === 4,
      action: 'setRgbColor',
    },
    {
      type: 'action-footer',
      blockId: 'bs2-rgb-apply',
      primary: {
        label: '应用灯效',
        action: 'applyRgb',
        disabled: !writable || state.rgbEnabled === false,
      },
    },
    {
      type: 'switches',
      blockId: 'bs2-base-switches',
      title: '底座开关',
      items: [
        {
          id: 'auto-start',
          label: '通电自启',
          prop: 'autoStart',
          checked: state.autoStart === true,
          disabled: !writable,
          action: 'setAutoStart',
        },
        {
          id: 'gear-light',
          label: '档位指示灯',
          prop: 'gearLight',
          checked: state.gearLight === true,
          disabled: !writable,
          action: 'setGearLight',
        },
      ],
    },
    {
      type: 'dropdown',
      blockId: 'bs2-smart-stop',
      title: '智能启停',
      prop: 'smartStopMode',
      selected: state.smartStopMode === null ? '0' : String(state.smartStopMode),
      options: [
        { value: '0', label: '关闭' },
        { value: '1', label: '常规停转' },
        { value: '2', label: '抬起停转' },
      ],
      disabled: !writable,
      action: 'setSmartStopMode',
    }
  );

  return nodes;
}

export default {
  async setup(ctx) {
    hostCtx = ctx;
    state = createInitialState();

    // Restore persisted curve & RGB settings (safe defaults on cold start).
    try {
      const savedMode = await ctx.storage.get('thermalMode');
      if (savedMode === 0 || savedMode === 1 || savedMode === 2) state.thermalMode = savedMode;
      const savedCurve = await ctx.storage.get('thermalCurve');
      if (savedCurve) state.thermalCurve = normalizeCustomCurve(savedCurve);
      const savedEffect = await ctx.storage.get('rgbEffect');
      if (Number.isInteger(savedEffect) && savedEffect >= 0 && savedEffect <= 4) {
        state.rgbEffect = savedEffect;
      }
      const savedBright = await ctx.storage.get('rgbBrightness');
      if (typeof savedBright === 'number' && savedBright >= 0 && savedBright <= 100) {
        state.rgbBrightness = savedBright;
      }
      const savedSpeed = await ctx.storage.get('rgbSpeed');
      if (savedSpeed === 5 || savedSpeed === 10 || savedSpeed === 15) {
        state.rgbSpeed = savedSpeed;
      }
      const savedColor = await ctx.storage.get('rgbColor');
      if (parseHexColor(savedColor)) state.rgbColor = savedColor;
    } catch {
      // Keep default settings on storage read error.
    }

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
        supplyCap: {
          label: '供电上限',
          valueType: 'integer',
          unit: 'rpm',
          min: 0,
          max: 4000,
          readable: true,
          writable: false,
        },
        autoStart: {
          label: '通电自启',
          valueType: 'boolean',
          readable: true,
          writable: true,
        },
        smartStopMode: {
          label: '智能启停',
          valueType: 'enum',
          enumValues: [
            { value: 0, label: '关闭' },
            { value: 1, label: '常规停转' },
            { value: 2, label: '抬起停转' },
          ],
          readable: true,
          writable: true,
        },
        gearLight: {
          label: '档位指示灯',
          valueType: 'boolean',
          readable: true,
          writable: true,
        },
        rgbEnabled: {
          label: 'RGB 氛围灯',
          valueType: 'boolean',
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
        gpuTemp: {
          label: '主机 GPU 温度',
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
        setTargetRpm: {
          label: '设置目标转速',
          description: '开启智能温控并设置目标转速（1300-4000 rpm，步长 50）。',
          inputSchema: {
            type: 'object',
            additionalProperties: false,
            properties: {
              rpm: { type: 'integer', minimum: 1300, maximum: 4000 },
            },
            required: ['rpm'],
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
        largePresentation: {
          kind: 'slider',
          prop: 'targetRpm',
          action: 'setTargetRpm',
          label: '目标转速',
          unit: ' rpm',
          min: 1300,
          max: 4000,
          step: 50,
        },
      },
    });

    await sampleTelemetry();

    const devices = await ctx.ble.scan({ includeUnpaired: false });
    const target = devices.find(
      (d) => typeof d.name === 'string' && d.name.toLowerCase().includes('bs2pro')
    );
    if (!target) {
      state.connected = false;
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

  renderDetail(deviceId) {
    if (deviceId !== DEVICE_ID) return [];
    return buildDetailBlocks();
  },

  async onCardAction(event) {
    if (!bleConn || event.deviceId !== DEVICE_ID) return;
    if (event.action === 'cycleGear') {
      const maxGear = maxGearForCap(state.supplyCap);
      const nextGear = state.gear >= maxGear ? 1 : state.gear + 1;
      await writeManualGear(nextGear);
      return;
    }
    if (event.action === 'setGear') {
      const gearVal =
        typeof event.value === 'number'
          ? event.value
          : event.value && typeof event.value.gear === 'number'
            ? event.value.gear
            : null;
      if (gearVal !== null) await writeManualGear(gearVal);
      return;
    }
    if (event.action === 'setTargetRpm') {
      const rpmVal =
        typeof event.value === 'number'
          ? event.value
          : event.value && typeof event.value.rpm === 'number'
            ? event.value.rpm
            : null;
      if (rpmVal !== null) await writeSmartTargetRpm(rpmVal);
    }
  },

  async onBlockAction(event) {
    if (event.deviceId !== DEVICE_ID) return;
    const { action, value } = event;

    if (action === 'setCoolingMode') {
      await writeCoolingMode(String(value));
      return;
    }
    if (action === 'setGear') {
      await writeManualGear(Number(value));
      return;
    }
    if (action === 'setGearSpeed') {
      await writeGearPresetSpeed(Number(value));
      return;
    }
    if (action === 'setTargetRpm') {
      await writeSmartTargetRpm(Number(value));
      return;
    }
    if (action === 'setThermalMode') {
      const mode = Number(value);
      if (mode === 0 || mode === 1 || mode === 2) {
        state.thermalMode = mode;
        if (hostCtx) await hostCtx.storage.set('thermalMode', mode);
        await applyThermalAutoTick();
      }
      return;
    }
    if (action === 'setThermalCurve') {
      const points = Array.isArray(value) ? value : [];
      if (points.length === 8) {
        const nextCurve = points.map((pt, i) => {
          const y = typeof pt === 'number' ? pt : Number(pt?.y);
          return Number.isFinite(y) ? clampRpm(y, 4000) : state.thermalCurve[i];
        });
        state.thermalCurve = nextCurve;
        state.thermalMode = 2;
        if (hostCtx) {
          await hostCtx.storage.set('thermalMode', 2);
          await hostCtx.storage.set('thermalCurve', nextCurve);
        }
        await applyThermalAutoTick();
      }
      return;
    }
    if (action === 'setRgbEnabled') {
      await writeRgbEnabled(Boolean(value));
      return;
    }
    if (action === 'setRgbEffect') {
      const eff = Number(value);
      if (Number.isInteger(eff) && eff >= 0 && eff <= 4) {
        state.rgbEffect = eff;
        if (hostCtx) await hostCtx.storage.set('rgbEffect', eff);
      }
      return;
    }
    if (action === 'setRgbBrightness') {
      const b = Math.max(0, Math.min(100, Math.round(Number(value) || 0)));
      state.rgbBrightness = b;
      if (hostCtx) await hostCtx.storage.set('rgbBrightness', b);
      return;
    }
    if (action === 'setRgbSpeed') {
      const spd = Number(value);
      if (spd === 5 || spd === 10 || spd === 15) {
        state.rgbSpeed = spd;
        if (hostCtx) await hostCtx.storage.set('rgbSpeed', spd);
      }
      return;
    }
    if (action === 'setRgbColor') {
      if (parseHexColor(value)) {
        state.rgbColor = value;
        if (hostCtx) await hostCtx.storage.set('rgbColor', value);
      }
      return;
    }
    if (action === 'applyRgb') {
      await applyRgbLighting();
      return;
    }
    if (action === 'setAutoStart') {
      assertWritable();
      const on = Boolean(value);
      await bleConn.write(SERVICE_UUID, CHAR_WRITE, buildFrame(0x0c, [on ? 1 : 2]));
      state.autoStart = on;
      publishCurrentState('connected');
      return;
    }
    if (action === 'setGearLight') {
      assertWritable();
      const on = Boolean(value);
      await bleConn.write(SERVICE_UUID, CHAR_WRITE, buildFrame(0x48, [on ? 1 : 0]));
      state.gearLight = on;
      publishCurrentState('connected');
      return;
    }
    if (action === 'setSmartStopMode') {
      assertWritable();
      const mode = Number(value);
      if (mode === 0 || mode === 1 || mode === 2) {
        await bleConn.write(SERVICE_UUID, CHAR_WRITE, buildFrame(0x0d, [mode]));
        state.smartStopMode = mode;
        publishCurrentState('connected');
      }
    }
  },
};
