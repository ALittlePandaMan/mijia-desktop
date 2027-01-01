// Home Assistant LAN Bridge — Plugin API v3 Benchmark Plugin (50+ Devices, Cross-Platform).
// Demonstrates zero-host-change integration over `ctx.net.fetch` (net.lan), incremental
// `DeviceStateRegistry` updates, `checklist`/`banner`/`readings`/`brightness` ui-kit blocks,
// and optional capability degradation via `ctx.capabilities.has(...)`.

const DEFAULT_BASE_URL = 'http://192.168.1.50:8123';
const decoder = new TextDecoder();

let hostCtx = null;
let baseUrl = DEFAULT_BASE_URL;
let authToken = null;
let hasTelemetry = false;
let hasDesktopWidgets = false;
let lastSyncStatus = '未同步';
let selectedEntityIds = null;

/** @type {Map<string, { entityId: string; deviceId: string; domain: string; name: string; state: string; attributes: Record<string, any> }>} */
const entities = new Map();

function sanitizeDeviceId(entityId) {
  return 'ha-' + entityId.toLowerCase().replace(/[^a-z0-9_-]+/g, '-').slice(0, 72);
}

function authHeaders(extra = {}) {
  const headers = { Accept: 'application/json', ...extra };
  if (authToken) headers.Authorization = `Bearer ${authToken}`;
  return headers;
}

function entityCategory(domain) {
  if (domain === 'light') return 'light';
  if (domain === 'switch') return 'switch';
  if (domain === 'sensor') return 'sensor';
  if (domain === 'climate') return 'ac';
  return 'other';
}

function decodeJson(bytes) {
  const text = decoder.decode(bytes);
  return text ? JSON.parse(text) : null;
}

function brightnessPercent(raw) {
  return Number.isFinite(raw) && raw >= 0 && raw <= 255
    ? (raw === 0 ? 0 : Math.max(1, Math.round(raw * 100 / 255))) : null;
}

function targetTemperature(raw) {
  return Number.isFinite(raw) && raw >= 16 && raw <= 30 ? raw : null;
}

function numericArgument(value, key, min, max) {
  if (value && typeof value === 'object' && !Array.isArray(value) &&
      Object.keys(value).length === 1 && Object.prototype.hasOwnProperty.call(value, key)) {
    value = value[key];
  }
  if (!Number.isInteger(value) || value < min || value > max) throw new Error('Invalid HA value');
  return value;
}

function binaryState(domain, state) {
  return (domain !== 'light' && domain !== 'switch') ||
    ['on', 'off', 'unavailable', 'unknown'].includes(state);
}

function buildDescriptor(entry) {
  const { deviceId, domain, name, attributes } = entry;
  const artwork = 'assets/home-assistant.png';
  if (domain === 'light') {
    const supportsBrightness = entry.brightnessCapable;
    const descriptor = {
      deviceId,
      name,
      category: 'light',
      riskTier: 'L1',
      properties: {
        power: { label: '电源', valueType: 'boolean', readable: true, writable: true },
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
      },
      actions: {
        toggle: {
          label: '开关',
          description: '切换灯光电源状态',
          inputSchema: { type: 'object', properties: {}, additionalProperties: false },
          riskTier: 'L1',
          idempotent: false,
        },
        setBrightness: {
          label: '调整亮度',
          description: '设置灯光亮度百分比',
          inputSchema: {
            type: 'object',
            required: ['brightness'],
            properties: { brightness: { type: 'integer', minimum: 1, maximum: 100 } },
            additionalProperties: false,
          },
          riskTier: 'L1',
          idempotent: true,
        },
      },
      card: {
        artwork,
        subtitle: supportsBrightness
          ? [{ prop: 'power' }, { prop: 'brightness', suffix: '%' }]
          : [{ prop: 'power' }],
        activeProp: 'power',
        shortcut: { kind: 'power', prop: 'power', action: 'toggle' },
        largePresentation: supportsBrightness
          ? {
              kind: 'brightness',
              prop: 'brightness',
              action: 'setBrightness',
              label: '亮度',
              min: 1,
              max: 100,
              step: 1,
              unit: '%',
            }
          : undefined,
      },
    };
    if (!supportsBrightness) {
      delete descriptor.properties.brightness;
      delete descriptor.actions.setBrightness;
    }
    return descriptor;
  }

  if (domain === 'switch') {
    return {
      deviceId,
      name,
      category: 'switch',
      riskTier: 'L1',
      properties: {
        power: { label: '电源', valueType: 'boolean', readable: true, writable: true },
      },
      actions: {
        toggle: {
          label: '开关',
          description: '切换插座或开关电源',
          inputSchema: { type: 'object', properties: {}, additionalProperties: false },
          riskTier: 'L1',
          idempotent: false,
        },
      },
      card: {
        artwork,
        subtitle: [{ prop: 'power' }],
        activeProp: 'power',
        shortcut: { kind: 'power', prop: 'power', action: 'toggle' },
      },
    };
  }

  if (domain === 'climate') {
    return {
      deviceId,
      name,
      category: 'ac',
      riskTier: 'L1',
      properties: {
        power: { label: '电源', valueType: 'boolean', readable: true, writable: true },
        targetTemp: {
          label: '目标温度',
          valueType: 'number',
          readable: true,
          writable: true,
          min: 16,
          max: 30,
          step: 1,
          unit: '°C',
        },
        currentTemp: {
          label: '室温',
          valueType: 'number',
          readable: true,
          writable: false,
          unit: '°C',
        },
      },
      actions: {
        toggle: {
          label: '开关',
          description: '切换空调电源状态',
          inputSchema: { type: 'object', properties: {}, additionalProperties: false },
          riskTier: 'L1',
          idempotent: false,
        },
        setTargetTemp: {
          label: '设置温度',
          description: '设定空调目标温度',
          inputSchema: {
            type: 'object',
            required: ['temperature'],
            properties: { temperature: { type: 'integer', minimum: 16, maximum: 30 } },
            additionalProperties: false,
          },
          riskTier: 'L1',
          idempotent: true,
        },
      },
      card: {
        artwork,
        subtitle: [
          { prop: 'power' },
          { prop: 'targetTemp', suffix: '°C' },
        ],
        activeProp: 'power',
        shortcut: { kind: 'power', prop: 'power', action: 'toggle' },
        largePresentation: {
          kind: 'stepper',
          prop: 'targetTemp',
          action: 'setTargetTemp',
          label: '目标温度',
          min: 16,
          max: 30,
          step: 1,
          unit: '°C',
        },
      },
    };
  }

  // Sensor / read-only entity
  const unit = typeof attributes.unit_of_measurement === 'string' ? attributes.unit_of_measurement : '';
  return {
    deviceId,
    name,
    category: entityCategory(domain),
    riskTier: 'L1',
    properties: {
      reading: {
        label: '当前读数',
        valueType: 'string',
        readable: true,
        writable: false,
        unit: unit || undefined,
      },
    },
    actions: {},
    card: {
      artwork,
      subtitle: [{ prop: 'reading' }],
    },
  };
}

function publishEntityState(entry) {
  const { deviceId, domain, state, attributes } = entry;
  const unavailable = state === 'unavailable' || state === 'unknown';
  const connection = unavailable ? 'disconnected' : 'connected';

  if (domain === 'light') {
    const on = state === 'on';
    const properties = { power: unavailable ? null : on };
    if (entry.brightnessCapable) {
      const pct = brightnessPercent(attributes.brightness);
      // A zero is off, not a writable 1% minimum.
      properties.brightness = unavailable || pct === 0 ? null : pct;
    }
    hostCtx.devices.publishState(deviceId, { connection, properties });
    return;
  }
  if (domain === 'switch') {
    hostCtx.devices.publishState(deviceId, {
      connection,
      properties: { power: unavailable ? null : state === 'on' },
    });
    return;
  }
  if (domain === 'climate') {
    const on = state !== 'off' && !unavailable;
    const targetTemp = unavailable ? null : targetTemperature(attributes.temperature);
    const currentTemp = !unavailable && Number.isFinite(attributes.current_temperature)
      ? attributes.current_temperature : null;
    hostCtx.devices.publishState(deviceId, {
      connection,
      properties: { power: unavailable ? null : on, targetTemp, currentTemp },
    });
    return;
  }
  const unit = typeof attributes.unit_of_measurement === 'string' ? attributes.unit_of_measurement : '';
  const reading = unavailable ? '—' : unit ? `${state} ${unit}` : String(state);
  hostCtx.devices.publishState(deviceId, {
    connection,
    properties: { reading },
  });
}

function registerBridgeDevice() {
  hostCtx.devices.register({
    deviceId: 'ha-bridge',
    name: 'Home Assistant 网关',
    category: 'other',
    riskTier: 'L1',
    properties: {
      entityCount: { label: '已同步实体', valueType: 'number', readable: true, writable: false },
      statusText: { label: '同步状态', valueType: 'string', readable: true, writable: false },
    },
    actions: {
      syncNow: {
        label: '立即同步',
        description: '从 Home Assistant 拉取最新实体状态',
        inputSchema: { type: 'object', properties: {}, additionalProperties: false },
        riskTier: 'L1',
        idempotent: true,
      },
    },
    card: {
      artwork: 'assets/home-assistant.png',
      subtitle: [
        { literal: '已同步 ' },
        { prop: 'entityCount', suffix: ' 台设备' },
      ],
    },
  });
}

function publishBridgeSummary(online) {
  hostCtx.devices.publishState('ha-bridge', {
    connection: online ? 'connected' : 'disconnected',
    properties: {
      entityCount: entities.size,
      statusText: lastSyncStatus,
    },
  });
}

function sleepMs(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

let generation = 0;
let syncId = 0;
async function syncEntitiesFromLan() {
  const request = ++syncId;
  const started = generation;
  const resp = await hostCtx.net.fetch(`${baseUrl}/api/states`, {
    method: 'GET',
    headers: authHeaders(),
    timeoutMs: 5000,
  });
  if (resp.status < 200 || resp.status >= 300) {
    lastSyncStatus = `HTTP ${resp.status}`;
    publishBridgeSummary(false);
    throw new Error(`Home Assistant /api/states returned HTTP ${resp.status}`);
  }
  if (request !== syncId) return;
  const list = decodeJson(resp.body);
  if (!Array.isArray(list)) {
    throw new Error('Home Assistant /api/states did not return an array');
  }
  const activeDeviceIds = new Set();
  // Respect the host's 60-burst / 30-per-second control-plane token bucket by pacing
  // large initial discoveries (50+ entities) in smooth micro-batches without tripping rate limits.
  let opsInWindow = 0;
  let burstRemaining = 44;
  for (const raw of list) {
    if (!raw || typeof raw.entity_id !== 'string') continue;
    const entityId = raw.entity_id;
    const dot = entityId.indexOf('.');
    if (dot <= 0 || !/^[a-z]+\.[a-z0-9_]+$/.test(entityId)) continue;
    const domain = entityId.slice(0, dot);
    if (!['light', 'switch', 'sensor', 'climate'].includes(domain)) continue;
    if (selectedEntityIds && !selectedEntityIds.has(entityId)) continue;

    const deviceId = sanitizeDeviceId(entityId);
    const attributes = raw.attributes && typeof raw.attributes === 'object' ? raw.attributes : {};
    const name =
      typeof attributes.friendly_name === 'string' && attributes.friendly_name.trim()
        ? attributes.friendly_name.trim()
        : entityId;
    const prev = entities.get(deviceId);
    if (prev && prev.entityId !== entityId) throw new Error('Duplicate HA device ID');
    const entry = {
      generation: started,
      brightnessCapable: domain === 'light' && (brightnessPercent(attributes.brightness) !== null ||
        (!!prev?.brightnessCapable && ['off', 'unavailable', 'unknown'].includes(raw.state))),
      entityId,
      deviceId,
      domain,
      name,
      state: binaryState(domain, raw.state) ? String(raw.state ?? 'unknown') : 'unknown',
      attributes: { ...attributes },
    };
    activeDeviceIds.add(deviceId);

    const neededOps = prev ? 1 : 2;
    if (burstRemaining >= neededOps) {
      burstRemaining -= neededOps;
    } else {
      if (opsInWindow === 0 || opsInWindow + neededOps > 10) {
        await sleepMs(380);
        opsInWindow = 0;
      }
      opsInWindow += neededOps;
    }

    if (request !== syncId) return;
    if (prev && (prev.pendingWrite || prev.generation > started)) continue;
    if (!prev || prev.brightnessCapable !== entry.brightnessCapable) {
      hostCtx.devices.register(buildDescriptor(entry));
    }
    entities.set(deviceId, entry);
    publishEntityState(entry);
  }
  for (const existingId of [...entities.keys()]) {
    const existing = entities.get(existingId);
    if (!activeDeviceIds.has(existingId) && !existing.pendingWrite && existing.generation <= started) {
      entities.delete(existingId);
      hostCtx.devices.remove(existingId);
    }
  }
  lastSyncStatus = `已同步 ${entities.size} 个实体`;
  publishBridgeSummary(true);
}

async function callHaService(entry, service, args = {}) {
  const domain = entry.domain;
  const payload = { ...args, entity_id: entry.entityId };
  const request = entry.generation = ++generation;
  entry.pendingWrite = request;
  let resp;
  try {
    resp = await hostCtx.net.fetch(`${baseUrl}/api/services/${domain}/${service}`, {
      method: 'POST',
      headers: authHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify(payload),
      timeoutMs: 5000,
    });
    if (resp.status < 200 || resp.status >= 300) {
      throw new Error(`HA service ${domain}.${service} failed with HTTP ${resp.status}`);
    }
  } finally {
    if (entry.pendingWrite === request) entry.pendingWrite = undefined;
  }
  // HTTP 2xx acknowledges the service call. Only a matching HA state report
  // can change the registry. Empty responses wait for the next regular sync.
  if (entities.get(entry.deviceId) !== entry || request !== entry.generation) return;
  entry.generation = ++generation;
  const rows = decodeJson(resp.body);
  if (!Array.isArray(rows)) return;
  const matches = rows.filter(row => row && row.entity_id === entry.entityId);
  if (matches.length !== 1 || typeof matches[0].state !== 'string') return;
  const row = matches[0];
  if (!binaryState(domain, row.state)) return;
  entry.state = row.state;
  entry.attributes = row.attributes || {};
  publishEntityState(entry);
}

export default {
  async setup(ctx) {
    hostCtx = ctx;
    hasTelemetry = ctx.capabilities.has('telemetry');
    hasDesktopWidgets = ctx.capabilities.has('desktopWidgets');
    const savedUrl = await ctx.storage.get('baseUrl');
    if (typeof savedUrl === 'string' && savedUrl.trim()) {
      baseUrl = savedUrl.trim().replace(/\/+$/, '');
    }
    authToken = await ctx.storage.getSecret('token');
    const savedSelection = await ctx.storage.get('selectedEntities');
    if (Array.isArray(savedSelection) && savedSelection.length > 0) {
      selectedEntityIds = new Set(savedSelection.map(String));
    }

    registerBridgeDevice();
    await syncEntitiesFromLan();

    ctx.scheduler.setInterval(() => {
      void syncEntitiesFromLan().catch((err) => {
        ctx.log.warn('HA periodic sync failed', { error: String(err) });
      });
    }, 30000);
  },

  renderDetail(deviceId) {
    if (deviceId === 'ha-bridge') {
      const checklistItems = [...entities.values()].slice(0, 60).map((e) => ({
        id: e.entityId,
        label: e.name,
        subtitle: `${e.entityId} · ${e.state}`,
        group: e.domain,
        checked: !selectedEntityIds || selectedEntityIds.has(e.entityId),
      }));
      return [
        {
          type: 'header',
          blockId: 'ha-bridge-header',
          title: 'Home Assistant 网关',
          artwork: 'assets/home-assistant.png',
          connection: {
            label: lastSyncStatus,
            online: entities.size > 0,
            transport: '局域网 HTTP',
          },
          status: [
            { label: '同步设备', value: `${entities.size} 台`, icon: 'sliders' },
            { label: '桌面卡片', value: hasDesktopWidgets ? '支持' : '当前系统不可用', icon: 'gauge' },
          ],
        },
        {
          type: 'banner',
          blockId: 'ha-platform-banner',
          tone: 'info',
          title: '跨平台运行状态',
          message: `运行平台：${hostCtx.platform.target}；可选能力遥测=${hasTelemetry ? '可用' : '已降级'}，桌面卡片=${hasDesktopWidgets ? '可用' : '已降级'}。`,
          actionLabel: '立即同步',
          action: 'syncNow',
        },
        {
          type: 'readings',
          blockId: 'ha-summary',
          title: '实例概览',
          items: [
            { id: 'url', label: '局域网地址', value: baseUrl },
            { id: 'count', label: '已纳管实体', value: String(entities.size), unit: '个' },
          ],
        },
        {
          type: 'checklist',
          blockId: 'ha-entities',
          title: '实体筛选导入',
          searchable: true,
          items: checklistItems,
          submitLabel: '应用筛选',
          action: 'updateEntityFilter',
        },
      ];
    }

    const entry = entities.get(deviceId);
    if (!entry) return [];
    const blocks = [
      {
        type: 'header',
        blockId: `${deviceId}-header`,
        title: entry.name,
        artwork: 'assets/home-assistant.png',
        connection: {
          label: ['unknown','unavailable'].includes(entry.state) ? '离线' : '已连接',
          online: !['unknown','unavailable'].includes(entry.state),
          transport: 'Home Assistant',
        },
      },
    ];
    if (entry.domain === 'light') {
      const on = entry.state === 'on';
      const pct = brightnessPercent(entry.attributes.brightness);
      blocks.push(
        {
          type: 'power-card',
          blockId: `${deviceId}-power`,
          label: '开关',
          prop: 'power',
          on,
          action: 'toggle',
        }
      );
      if (entry.brightnessCapable) blocks.push({
          type: 'brightness',
          blockId: `${deviceId}-brightness`,
          title: '亮度',
          prop: 'brightness',
          value: pct === 0 ? null : pct,
          min: 1,
          max: 100,
          step: 1,
          // The brightness service is turn_on with an absolute level.
          disabled: ['unknown', 'unavailable'].includes(entry.state),
          action: 'setBrightness',
        }
      );
    } else if (entry.domain === 'switch') {
      blocks.push({
        type: 'power-card',
        blockId: `${deviceId}-power`,
        label: '电源',
        prop: 'power',
        on: entry.state === 'on',
        action: 'toggle',
      });
    } else if (entry.domain === 'climate') {
      blocks.push(
        {
          type: 'power-card',
          blockId: `${deviceId}-power`,
          label: '电源',
          prop: 'power',
          on: !['unknown','unavailable','off'].includes(entry.state),
          action: 'toggle',
        },
        {
          type: 'stepper',
          blockId: `${deviceId}-temp`,
          title: '目标温度',
          prop: 'targetTemp',
          value: targetTemperature(entry.attributes.temperature),
          min: 16,
          max: 30,
          step: 1,
          unit: '°C',
          action: 'setTargetTemp',
        }
      );
    } else {
      blocks.push({
        type: 'readings',
        blockId: `${deviceId}-readings`,
        title: '传感器状态',
        items: [
          {
            id: 'state',
            label: entry.name,
            value: String(entry.state),
            unit: typeof entry.attributes.unit_of_measurement === 'string'
              ? entry.attributes.unit_of_measurement
              : undefined,
          },
        ],
      });
    }
    if (['unknown','unavailable'].includes(entry.state)) {
      for (const block of blocks) if (block.action) block.disabled = true;
    }
    return blocks;
  },

  async onCardAction({ deviceId, action, value }) {
    if (deviceId === 'ha-bridge' && action === 'syncNow') {
      await syncEntitiesFromLan();
      return;
    }
    const entry = entities.get(deviceId);
    if (!entry) throw new Error(`Unknown HA entity device: ${deviceId}`);

    if (!['light','switch','climate'].includes(entry.domain) ||
        ['unavailable','unknown'].includes(entry.state)) throw new Error('HA device unavailable');
    if (action === 'toggle' || action === 'power') {
      if (typeof value === 'boolean') return callHaService(entry, value ? 'turn_on' : 'turn_off');
      if (action === 'toggle' && (value == null ||
          (typeof value === 'object' && !Array.isArray(value) && Object.keys(value).length === 0))) {
        return callHaService(entry, 'toggle');
      }
      throw new Error('Invalid HA power');
    }
    if ((action === 'setBrightness' || action === 'brightness') && entry.brightnessCapable) {
      const pct = numericArgument(value, 'brightness', 1, 100);
      return callHaService(entry, 'turn_on', { brightness: Math.round(pct * 255 / 100) });
    }
    if ((action === 'setTargetTemp' || action === 'targetTemp') && entry.domain === 'climate') {
      const temperature = numericArgument(value, 'temperature', 16, 30);
      return callHaService(entry, 'set_temperature', { temperature });
    }
    throw new Error('Unsupported HA operation');
  },

  async onBlockAction({ deviceId, action, value }) {
    if (deviceId === 'ha-bridge' && action === 'updateEntityFilter' && Array.isArray(value)) {
      selectedEntityIds = value.length > 0 ? new Set(value.map(String)) : null;
      await hostCtx.storage.set('selectedEntities', value.map(String));
      await syncEntitiesFromLan();
      return;
    }
    await this.onCardAction({ deviceId, action, value });
  },
};
