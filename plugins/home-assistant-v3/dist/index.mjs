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

function buildDescriptor(entry) {
  const { deviceId, domain, name, attributes } = entry;
  const artwork = 'assets/home-assistant.png';
  if (domain === 'light') {
    const supportsBrightness = typeof attributes.brightness === 'number';
    return {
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
            properties: { brightness: { type: 'number', minimum: 1, maximum: 100 } },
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
            properties: { temperature: { type: 'number', minimum: 16, maximum: 30 } },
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
    const rawBri = typeof attributes.brightness === 'number' ? attributes.brightness : on ? 255 : 0;
    const pct = Math.max(1, Math.min(100, Math.round((rawBri / 255) * 100)));
    hostCtx.devices.publishState(deviceId, {
      connection,
      properties: { power: on, brightness: pct },
    });
    return;
  }
  if (domain === 'switch') {
    hostCtx.devices.publishState(deviceId, {
      connection,
      properties: { power: state === 'on' },
    });
    return;
  }
  if (domain === 'climate') {
    const on = state !== 'off' && !unavailable;
    const targetTemp = Number(attributes.temperature ?? 24);
    const currentTemp = Number(attributes.current_temperature ?? targetTemp);
    hostCtx.devices.publishState(deviceId, {
      connection,
      properties: { power: on, targetTemp, currentTemp },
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

async function syncEntitiesFromLan() {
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
    if (dot <= 0) continue;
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
    const entry = {
      entityId,
      deviceId,
      domain,
      name,
      state: String(raw.state ?? 'unknown'),
      attributes: { ...attributes },
    };
    entities.set(deviceId, entry);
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

    if (!prev) {
      hostCtx.devices.register(buildDescriptor(entry));
    }
    publishEntityState(entry);
  }
  for (const existingId of [...entities.keys()]) {
    if (!activeDeviceIds.has(existingId)) {
      entities.delete(existingId);
      hostCtx.devices.remove(existingId);
    }
  }
  lastSyncStatus = `已同步 ${entities.size} 个实体`;
  publishBridgeSummary(true);
}

async function callHaService(domain, service, payload) {
  const resp = await hostCtx.net.fetch(`${baseUrl}/api/services/${domain}/${service}`, {
    method: 'POST',
    headers: authHeaders({ 'Content-Type': 'application/json' }),
    body: JSON.stringify(payload),
    timeoutMs: 5000,
  });
  if (resp.status < 200 || resp.status >= 300) {
    throw new Error(`HA service ${domain}.${service} failed with HTTP ${resp.status}`);
  }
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
          label: entry.state === 'unavailable' ? '离线' : '已连接',
          online: entry.state !== 'unavailable',
          transport: 'Home Assistant',
        },
      },
    ];
    if (entry.domain === 'light') {
      const on = entry.state === 'on';
      const rawBri = typeof entry.attributes.brightness === 'number' ? entry.attributes.brightness : 255;
      const pct = Math.max(1, Math.min(100, Math.round((rawBri / 255) * 100)));
      blocks.push(
        {
          type: 'power-card',
          blockId: `${deviceId}-power`,
          label: '开关',
          prop: 'power',
          on,
          action: 'toggle',
        },
        {
          type: 'brightness',
          blockId: `${deviceId}-brightness`,
          title: '亮度',
          prop: 'brightness',
          value: pct,
          min: 1,
          max: 100,
          step: 1,
          disabled: !on,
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
          on: entry.state !== 'off',
          action: 'toggle',
        },
        {
          type: 'stepper',
          blockId: `${deviceId}-temp`,
          title: '目标温度',
          prop: 'targetTemp',
          value: Number(entry.attributes.temperature ?? 24),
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
    return blocks;
  },

  async onCardAction({ deviceId, action, value }) {
    if (deviceId === 'ha-bridge' && action === 'syncNow') {
      await syncEntitiesFromLan();
      return;
    }
    const entry = entities.get(deviceId);
    if (!entry) throw new Error(`Unknown HA entity device: ${deviceId}`);

    if (action === 'toggle') {
      const nextOn = entry.domain === 'climate' ? entry.state === 'off' : entry.state !== 'on';
      const service = nextOn ? 'turn_on' : 'turn_off';
      await callHaService(entry.domain, service, { entity_id: entry.entityId });
      entry.state = nextOn ? (entry.domain === 'climate' ? 'cool' : 'on') : 'off';
      publishEntityState(entry);
      return;
    }
    if (action === 'setBrightness' && entry.domain === 'light') {
      const pct = Math.max(1, Math.min(100, Math.round(Number(value))));
      const bri255 = Math.max(1, Math.min(255, Math.round((pct / 100) * 255)));
      await callHaService('light', 'turn_on', {
        entity_id: entry.entityId,
        brightness: bri255,
      });
      entry.state = 'on';
      entry.attributes.brightness = bri255;
      publishEntityState(entry);
      return;
    }
    if (action === 'setTargetTemp' && entry.domain === 'climate') {
      const temp = Math.max(16, Math.min(30, Math.round(Number(value))));
      await callHaService('climate', 'set_temperature', {
        entity_id: entry.entityId,
        temperature: temp,
      });
      entry.attributes.temperature = temp;
      publishEntityState(entry);
    }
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
