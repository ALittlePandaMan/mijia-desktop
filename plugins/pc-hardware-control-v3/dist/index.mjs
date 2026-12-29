// PC Hardware Control Plugin (Plugin API v3 benchmark plugin for Phase 3A).
// Demonstrates L2 Hardware Broker control (GPU power/temp/fan curve with lease + heartbeat + restore)
// and L1 Main-Process user-mode Display control (DDC/CI brightness, input source, refresh rate).

const GPU_DEVICE_ID = 'gpu-main';
const DISPLAY_DEVICE_ID = 'display-main';

const INPUT_SOURCE_LABELS = {
  15: 'DP 1',
  16: 'DP 2',
  17: 'HDMI 1',
  18: 'HDMI 2',
  27: 'USB-C',
};

const DEFAULT_FAN_CURVE = [
  { x: 40, y: 30 },
  { x: 50, y: 40 },
  { x: 60, y: 55 },
  { x: 70, y: 70 },
  { x: 80, y: 85 },
  { x: 88, y: 100 },
];

let ctxRef = null;
let heartbeatDisposable = null;
let pollBusy = false;

const state = {
  hwStatus: null,
  gpu: null,
  gpuLeaseId: null,
  gpuPowerW: 260,
  gpuPowerMinW: 100,
  gpuPowerMaxW: 350,
  gpuPowerStepW: 5,
  gpuTempLimitC: 83,
  gpuTempLimitMinC: 65,
  gpuTempLimitMaxC: 90,
  gpuFanMode: 'auto', // 'auto' | 'manual' | 'curve'
  gpuFanPercent: 45,
  gpuFanMin: 25,
  gpuFanMax: 100,
  gpuFanCurve: DEFAULT_FAN_CURVE.map((p) => ({ ...p })),
  gpuTempC: 58,
  gpuHotspotC: 69,
  gpuLivePowerW: 112,
  contentionBanner: null,

  monitor: null,
  brightness: 70,
  brightnessMin: 0,
  brightnessMax: 100,
  refreshRateHz: 144,
  refreshRatesHz: [60, 120, 144],
  inputSource: 15,
  inputSources: [15, 17, 18],
};

function evalCurvePercent(tempC, points) {
  if (!Array.isArray(points) || !points.length) return state.gpuFanPercent;
  const sorted = [...points].sort((a, b) => a.x - b.x);
  if (tempC <= sorted[0].x) return Math.round(sorted[0].y);
  const last = sorted[sorted.length - 1];
  if (tempC >= last.x) return Math.round(last.y);
  for (let i = 0; i < sorted.length - 1; i++) {
    const a = sorted[i];
    const b = sorted[i + 1];
    if (tempC >= a.x && tempC <= b.x) {
      const ratio = b.x === a.x ? 0 : (tempC - a.x) / (b.x - a.x);
      return Math.round(a.y + ratio * (b.y - a.y));
    }
  }
  return Math.round(last.y);
}

function publishGpuState() {
  if (!ctxRef || !state.gpu) return;
  ctxRef.devices.publishState(GPU_DEVICE_ID, {
    connection: 'connected',
    properties: {
      temperatureC: state.gpuTempC,
      powerLimitW: state.gpuPowerW,
      powerMinW: state.gpuPowerMinW,
      powerMaxW: state.gpuPowerMaxW,
      tempLimitC: state.gpuTempLimitC,
      fanMode: state.gpuFanMode,
      fanPercent: state.gpuFanPercent,
    },
  });
}

function publishDisplayState() {
  if (!ctxRef) return;
  ctxRef.devices.publishState(DISPLAY_DEVICE_ID, {
    connection: 'connected',
    properties: {
      brightness: state.brightness,
      refreshRateHz: state.refreshRateHz,
      inputSource: state.inputSource,
    },
  });
}

async function applyFanFromCurve() {
  if (!ctxRef || !state.gpuLeaseId || state.gpuFanMode !== 'curve') return;
  const target = Math.max(
    state.gpuFanMin,
    Math.min(state.gpuFanMax, evalCurvePercent(state.gpuTempC, state.gpuFanCurve))
  );
  const res = await ctxRef.hardware.setGpuFan(state.gpuLeaseId, 0, 'manual', target);
  if (res && res.accepted) {
    state.gpuFanPercent = target;
    state.contentionBanner = null;
  }
}

export default {
  async setup(ctx) {
    ctxRef = ctx;

    // 1. L2 GPU Hardware setup (lease + periodic heartbeat + deterministic restore on dispose)
    if (ctx.capabilities.has('hardware.gpu')) {
      state.hwStatus = await ctx.hardware.status();
      const gpus = await ctx.hardware.listGpus();
      if (Array.isArray(gpus) && gpus.length > 0) {
        const gpu = gpus[0];
        state.gpu = gpu;
        if (gpu.powerBounds) {
          state.gpuPowerMinW = gpu.powerBounds.min;
          state.gpuPowerMaxW = gpu.powerBounds.max;
          state.gpuPowerStepW = gpu.powerBounds.step || 5;
          state.gpuPowerW = gpu.powerBounds.current;
        }
        if (gpu.tempLimitBounds) {
          state.gpuTempLimitMinC = gpu.tempLimitBounds.min;
          state.gpuTempLimitMaxC = gpu.tempLimitBounds.max;
          state.gpuTempLimitC = gpu.tempLimitBounds.current;
        }
        if (gpu.fanBounds) {
          state.gpuFanMin = gpu.fanBounds.min;
          state.gpuFanMax = gpu.fanBounds.max;
          state.gpuFanPercent = gpu.fanBounds.current;
        }
        if (typeof gpu.temperatureC === 'number') state.gpuTempC = gpu.temperatureC;
        if (typeof gpu.hotspotC === 'number') state.gpuHotspotC = gpu.hotspotC;
        if (typeof gpu.powerWatts === 'number') state.gpuLivePowerW = gpu.powerWatts;
        if (typeof gpu.fanPercent === 'number') state.gpuFanPercent = gpu.fanPercent;
        state.gpuFanMode = gpu.fanManual ? 'manual' : 'auto';

        const savedCurve = await ctx.storage.get('gpuFanCurve');
        if (Array.isArray(savedCurve) && savedCurve.length >= 2) {
          state.gpuFanCurve = savedCurve;
        }

        const lease = await ctx.hardware.acquireLease('gpu', gpu.physicalId);
        state.gpuLeaseId = lease.leaseId;

        ctx.devices.register({
          deviceId: GPU_DEVICE_ID,
          name: gpu.name || '显卡控制',
          category: 'pc-hardware',
          riskTier: 'L2',
          properties: {
            temperatureC: {
              label: '核心温度',
              valueType: 'integer',
              unit: '°C',
              readable: true,
              writable: false,
            },
            powerLimitW: {
              label: '功耗墙',
              valueType: 'integer',
              unit: 'W',
              min: state.gpuPowerMinW,
              max: state.gpuPowerMaxW,
              step: state.gpuPowerStepW,
              readable: true,
              writable: true,
              riskTier: 'L2',
            },
            powerMinW: {
              label: '最小功耗',
              valueType: 'integer',
              unit: 'W',
              readable: true,
              writable: false,
            },
            powerMaxW: {
              label: '最大功耗',
              valueType: 'integer',
              unit: 'W',
              readable: true,
              writable: false,
            },
            tempLimitC: {
              label: '温度墙',
              valueType: 'integer',
              unit: '°C',
              min: state.gpuTempLimitMinC,
              max: state.gpuTempLimitMaxC,
              step: 1,
              readable: true,
              writable: true,
              riskTier: 'L2',
            },
            fanMode: {
              label: '风扇模式',
              valueType: 'enum',
              enumValues: [
                { value: 'auto', label: '自动' },
                { value: 'manual', label: '手动' },
                { value: 'curve', label: '温控曲线' },
              ],
              readable: true,
              writable: true,
              riskTier: 'L2',
            },
            fanPercent: {
              label: '风扇转速',
              valueType: 'integer',
              unit: '%',
              min: state.gpuFanMin,
              max: state.gpuFanMax,
              step: 1,
              readable: true,
              writable: true,
              riskTier: 'L2',
            },
          },
          actions: {
            setPowerLimit: {
              label: '设置功耗墙',
              description: '调整显卡功耗上限（W）',
              inputSchema: {
                type: 'object',
                additionalProperties: false,
                properties: { watts: { type: 'integer' } },
                required: ['watts'],
              },
              riskTier: 'L2',
              idempotent: true,
            },
          },
          card: {
            artwork: 'assets/pc-hardware.png',
            subtitle: [
              { prop: 'temperatureC', suffix: '°C' },
              { prop: 'powerLimitW', suffix: ' W' },
              { prop: 'fanPercent', suffix: '%' },
            ],
            largePresentation: {
              kind: 'slider',
              prop: 'powerLimitW',
              action: 'setPowerLimit',
              label: '功耗上限',
              unit: 'W',
              min: state.gpuPowerMinW,
              max: state.gpuPowerMaxW,
              minProp: 'powerMinW',
              maxProp: 'powerMaxW',
              step: state.gpuPowerStepW,
            },
          },
        });
        publishGpuState();

        // Keep L2 lease heartbeat alive well within the 5,000ms Watchdog window,
        // refresh live GPU telemetry, and dynamically converge curve-mode fan speed.
        heartbeatDisposable = ctx.scheduler.setInterval(() => {
          if (pollBusy || !state.gpuLeaseId || !ctxRef) return;
          pollBusy = true;
          void (async () => {
            try {
              await ctxRef.hardware.heartbeatLease(state.gpuLeaseId);
              const latestGpus = await ctxRef.hardware.listGpus();
              const matched = Array.isArray(latestGpus)
                ? latestGpus.find((g) => state.gpu && g.physicalId === state.gpu.physicalId) ||
                  latestGpus[0]
                : null;
              let changed = false;
              if (matched) {
                if (typeof matched.temperatureC === 'number' && matched.temperatureC !== state.gpuTempC) {
                  state.gpuTempC = matched.temperatureC;
                  changed = true;
                }
                if (typeof matched.hotspotC === 'number' && matched.hotspotC !== state.gpuHotspotC) {
                  state.gpuHotspotC = matched.hotspotC;
                  changed = true;
                }
                if (typeof matched.powerWatts === 'number' && matched.powerWatts !== state.gpuLivePowerW) {
                  state.gpuLivePowerW = matched.powerWatts;
                  changed = true;
                }
                if (
                  state.gpuFanMode !== 'curve' &&
                  typeof matched.fanPercent === 'number' &&
                  matched.fanPercent !== state.gpuFanPercent
                ) {
                  state.gpuFanPercent = matched.fanPercent;
                  changed = true;
                }
              }
              if (state.gpuFanMode === 'curve') {
                const prevFan = state.gpuFanPercent;
                await applyFanFromCurve();
                if (state.gpuFanPercent !== prevFan) {
                  changed = true;
                }
              }
              if (changed) {
                publishGpuState();
              }
            } catch (err) {
              if (err && err.code === 'BUS_CONTENTION') {
                state.contentionBanner = err.message || '硬件总线并发冲突，已安全退避。';
              }
              ctx.log.warn('L2 hardware lease heartbeat/telemetry poll failed', {
                error: String(err),
              });
            } finally {
              pollBusy = false;
            }
          })();
        }, 2000);
      }
    }

    // 2. L1 Main-Process User-Mode Display setup (zero UAC, zero Session 0)
    if (ctx.capabilities.has('hardware.display')) {
      try {
        const refresh = await ctx.display.getRefreshRates();
        if (refresh && typeof refresh.currentHz === 'number') {
          state.refreshRateHz = refresh.currentHz;
          if (Array.isArray(refresh.ratesHz) && refresh.ratesHz.length > 0) {
            state.refreshRatesHz = refresh.ratesHz;
          }
        }
      } catch (err) {
        ctx.log.warn('Display refresh rate query failed', { error: String(err) });
      }
      try {
        const monitors = await ctx.display.listMonitors();
        if (Array.isArray(monitors) && monitors.length > 0) {
          const mon = monitors.find((m) => m.primary) || monitors[0];
          state.monitor = mon;
          if (mon.brightness) {
            state.brightness = mon.brightness.current;
            state.brightnessMin = mon.brightness.min;
            state.brightnessMax = mon.brightness.max;
          }
          if (mon.inputSource) {
            state.inputSource = mon.inputSource.current;
            if (Array.isArray(mon.inputSource.supported) && mon.inputSource.supported.length) {
              state.inputSources = mon.inputSource.supported;
            }
          }
        }
      } catch (err) {
        ctx.log.warn('Display monitor enumeration failed', { error: String(err) });
      }

      ctx.devices.register({
        deviceId: DISPLAY_DEVICE_ID,
        name: (state.monitor && state.monitor.name) || '主显示器',
        category: 'pc-hardware',
        riskTier: 'L1',
        properties: {
          brightness: {
            label: '显示器亮度',
            valueType: 'integer',
            unit: '%',
            min: state.brightnessMin,
            max: state.brightnessMax,
            step: 1,
            readable: true,
            writable: true,
            riskTier: 'L1',
          },
          refreshRateHz: {
            label: '刷新率',
            valueType: 'integer',
            unit: 'Hz',
            readable: true,
            writable: true,
            riskTier: 'L1',
          },
          inputSource: {
            label: '输入源',
            valueType: 'integer',
            readable: true,
            writable: true,
            riskTier: 'L1',
          },
        },
        actions: {
          setBrightness: {
            label: '调节亮度',
            description: '通过 L1 DDC/CI 调节物理显示器亮度',
            inputSchema: {
              type: 'object',
              additionalProperties: false,
              properties: { value: { type: 'integer' } },
              required: ['value'],
            },
            riskTier: 'L1',
            idempotent: true,
          },
        },
        card: {
          artwork: 'assets/pc-hardware.png',
          subtitle: [
            { prop: 'brightness', prefix: '亮度 ', suffix: '%' },
            { prop: 'refreshRateHz', suffix: ' Hz' },
          ],
          largePresentation: {
            kind: 'slider',
            prop: 'brightness',
            action: 'setBrightness',
            label: '亮度',
            unit: '%',
            min: state.brightnessMin,
            max: state.brightnessMax,
            step: 1,
          },
        },
      });
      publishDisplayState();
    }

    ctx.onDispose(() => {
      if (heartbeatDisposable) {
        heartbeatDisposable.dispose();
        heartbeatDisposable = null;
      }
      if (state.gpuLeaseId && ctxRef) {
        const leaseId = state.gpuLeaseId;
        state.gpuLeaseId = null;
        void ctxRef.hardware.releaseLease(leaseId).catch(() => {});
      }
    });
  },

  async renderDetail(deviceId) {
    if (deviceId === GPU_DEVICE_ID && state.gpu) {
      const blocks = [
        {
          type: 'header',
          blockId: 'gpu-header',
          title: state.gpu.name || '显卡控制',
          subtitle: `${state.gpu.pci} · L2 受控硬件`,
          artwork: 'assets/pc-hardware.png',
          connection: { label: '已连接', online: true, transport: '硬件代理' },
          metrics: [
            { label: '核心温度', value: `${state.gpuTempC}°C` },
            { label: '热点温度', value: `${state.gpuHotspotC}°C` },
            { label: '实时功耗', value: `${state.gpuLivePowerW} W` },
          ],
          status: [
            { label: '风扇转速', value: `${state.gpuFanPercent}%`, icon: 'fan' },
            { label: '功耗墙', value: `${state.gpuPowerW} W`, icon: 'bolt' },
          ],
        },
      ];

      const bannerMsg =
        state.contentionBanner ||
        (state.hwStatus && (state.hwStatus.contentionBanner || state.hwStatus.elevationBanner));
      if (bannerMsg) {
        blocks.push({
          type: 'banner',
          blockId: 'gpu-banner',
          tone: state.contentionBanner ? 'warning' : 'info',
          title: state.contentionBanner ? '总线并发退避' : '硬件代理权限说明',
          message: bannerMsg,
        });
      }

      blocks.push(
        { type: 'section', blockId: 'sec-power', title: '功耗与温度限制' },
        {
          type: 'slider',
          blockId: 'gpu-power-slider',
          title: 'GPU 功耗上限',
          value: state.gpuPowerW,
          min: state.gpuPowerMinW,
          max: state.gpuPowerMaxW,
          step: state.gpuPowerStepW,
          unit: 'W',
          action: 'setPowerLimit',
        },
        {
          type: 'slider',
          blockId: 'gpu-temp-slider',
          title: 'GPU 温度上限',
          value: state.gpuTempLimitC,
          min: state.gpuTempLimitMinC,
          max: state.gpuTempLimitMaxC,
          step: 1,
          unit: '°C',
          action: 'setTempLimit',
        },
        { type: 'section', blockId: 'sec-fan', title: '散热风扇控制' },
        {
          type: 'mode-card',
          blockId: 'gpu-fan-mode',
          title: '风扇策略',
          selected: state.gpuFanMode,
          options: [
            { value: 'auto', label: '自动', icon: 'fan' },
            { value: 'manual', label: '固定转速', icon: 'gauge' },
            { value: 'curve', label: '温控曲线', icon: 'thermometer' },
          ],
          action: 'setFanMode',
        }
      );

      if (state.gpuFanMode === 'manual') {
        blocks.push({
          type: 'slider',
          blockId: 'gpu-fan-percent',
          title: '手动风扇转速',
          value: state.gpuFanPercent,
          min: state.gpuFanMin,
          max: state.gpuFanMax,
          step: 1,
          unit: '%',
          action: 'setFanPercent',
        });
      } else if (state.gpuFanMode === 'curve') {
        blocks.push({
          type: 'curve',
          blockId: 'gpu-fan-curve',
          title: 'GPU 温控风扇曲线',
          xLabel: '°C',
          yLabel: '%',
          xMin: 30,
          xMax: 90,
          yMin: state.gpuFanMin,
          yMax: state.gpuFanMax,
          yStep: 1,
          points: state.gpuFanCurve,
          action: 'setFanCurve',
        });
      }

      return blocks;
    }

    if (deviceId === DISPLAY_DEVICE_ID) {
      const blocks = [
        {
          type: 'header',
          blockId: 'display-header',
          title: (state.monitor && state.monitor.name) || '主显示器',
          subtitle: 'L1 用户态显示与 DDC/CI 控制',
          artwork: 'assets/pc-hardware.png',
          connection: { label: '已连接', online: true, transport: 'DDC/CI' },
          status: [
            { label: '亮度', value: `${state.brightness}%`, icon: 'sun' },
            { label: '刷新率', value: `${state.refreshRateHz} Hz`, icon: 'gauge' },
          ],
        },
        { type: 'section', blockId: 'sec-display', title: '显示参数' },
        {
          type: 'brightness',
          blockId: 'display-brightness',
          title: '显示器亮度',
          value: state.brightness,
          min: state.brightnessMin,
          max: state.brightnessMax,
          step: 1,
          action: 'setBrightness',
        },
        {
          type: 'mode-card',
          blockId: 'display-refresh',
          title: '刷新率',
          variant: 'segments',
          selected: state.refreshRateHz,
          options: state.refreshRatesHz.map((hz) => ({ value: hz, label: `${hz} Hz` })),
          action: 'setRefreshRate',
        },
        {
          type: 'segmented',
          blockId: 'display-input',
          title: '信号输入源',
          selected: String(state.inputSource),
          options: state.inputSources.map((code) => ({
            value: String(code),
            label: INPUT_SOURCE_LABELS[code] || `输入 ${code}`,
          })),
          action: 'setInputSource',
        },
      ];
      return blocks;
    }

    return [];
  },

  async onCardAction(event) {
    if (event.deviceId === GPU_DEVICE_ID) {
      if (event.action === 'setPowerLimit' || event.action === 'powerLimitW') {
        const watts = Number(
          typeof event.value === 'object' && event.value !== null ? event.value.watts : event.value
        );
        await this.onBlockAction({
          deviceId: GPU_DEVICE_ID,
          blockId: 'gpu-power-slider',
          action: 'setPowerLimit',
          value: watts,
        });
        return;
      }
      if (event.action === 'setTempLimit' || event.action === 'tempLimitC') {
        await this.onBlockAction({
          deviceId: GPU_DEVICE_ID,
          blockId: 'gpu-temp-slider',
          action: 'setTempLimit',
          value: Number(event.value),
        });
        return;
      }
      if (event.action === 'setFanMode' || event.action === 'fanMode') {
        await this.onBlockAction({
          deviceId: GPU_DEVICE_ID,
          blockId: 'gpu-fan-mode',
          action: 'setFanMode',
          value: String(event.value),
        });
        return;
      }
      if (event.action === 'setFanPercent' || event.action === 'fanPercent') {
        await this.onBlockAction({
          deviceId: GPU_DEVICE_ID,
          blockId: 'gpu-fan-percent',
          action: 'setFanPercent',
          value: Number(event.value),
        });
        return;
      }
      throw new Error(`Unknown GPU card action: ${event.action}`);
    }
    if (event.deviceId === DISPLAY_DEVICE_ID) {
      if (event.action === 'setBrightness' || event.action === 'brightness') {
        const value = Number(
          typeof event.value === 'object' && event.value !== null ? event.value.value : event.value
        );
        await this.onBlockAction({
          deviceId: DISPLAY_DEVICE_ID,
          blockId: 'display-brightness',
          action: 'setBrightness',
          value,
        });
        return;
      }
      if (event.action === 'setRefreshRate' || event.action === 'refreshRateHz') {
        await this.onBlockAction({
          deviceId: DISPLAY_DEVICE_ID,
          blockId: 'display-refresh',
          action: 'setRefreshRate',
          value: Number(event.value),
        });
        return;
      }
      if (event.action === 'setInputSource' || event.action === 'inputSource') {
        await this.onBlockAction({
          deviceId: DISPLAY_DEVICE_ID,
          blockId: 'display-input',
          action: 'setInputSource',
          value: Number(event.value),
        });
        return;
      }
      throw new Error(`Unknown display card action: ${event.action}`);
    }
    throw new Error(`Unknown deviceId: ${event.deviceId}`);
  },

  async onBlockAction(event) {
    if (!ctxRef) throw new Error('Plugin context is not initialized.');

    if (event.deviceId === GPU_DEVICE_ID) {
      if (!state.gpuLeaseId) throw new Error('GPU hardware lease is not active.');
      try {
        switch (event.action) {
          case 'setPowerLimit': {
            const watts = Math.round(Number(event.value));
            const res = await ctxRef.hardware.setGpuPower(state.gpuLeaseId, watts);
            if (!res || !res.accepted) throw new Error('GPU power limit write rejected.');
            state.gpuPowerW = watts;
            state.contentionBanner = null;
            publishGpuState();
            return;
          }
          case 'setTempLimit': {
            const celsius = Math.round(Number(event.value));
            const res = await ctxRef.hardware.setGpuTempLimit(state.gpuLeaseId, celsius);
            if (!res || !res.accepted) throw new Error('GPU temp limit write rejected.');
            state.gpuTempLimitC = celsius;
            publishGpuState();
            return;
          }
          case 'setFanMode': {
            const mode = String(event.value);
            if (mode === 'auto') {
              const res = await ctxRef.hardware.setGpuFan(state.gpuLeaseId, 0, 'auto', null);
              if (!res || !res.accepted) throw new Error('Failed to restore GPU auto fan.');
              state.gpuFanMode = 'auto';
            } else if (mode === 'manual') {
              const res = await ctxRef.hardware.setGpuFan(
                state.gpuLeaseId,
                0,
                'manual',
                state.gpuFanPercent
              );
              if (!res || !res.accepted) throw new Error('Failed to enter manual GPU fan mode.');
              state.gpuFanMode = 'manual';
            } else if (mode === 'curve') {
              state.gpuFanMode = 'curve';
              await applyFanFromCurve();
            } else {
              throw new Error(`Unsupported fan mode: ${mode}`);
            }
            state.contentionBanner = null;
            publishGpuState();
            return;
          }
          case 'setFanPercent': {
            const pct = Math.round(Number(event.value));
            const res = await ctxRef.hardware.setGpuFan(state.gpuLeaseId, 0, 'manual', pct);
            if (!res || !res.accepted) throw new Error('GPU fan percent write rejected.');
            state.gpuFanMode = 'manual';
            state.gpuFanPercent = pct;
            state.contentionBanner = null;
            publishGpuState();
            return;
          }
          case 'setFanCurve': {
            if (!Array.isArray(event.value) || event.value.length < 2) {
              throw new Error('Invalid fan curve points.');
            }
            state.gpuFanCurve = event.value.map((p) => ({
              x: Math.round(Number(p.x)),
              y: Math.round(Number(p.y)),
            }));
            await ctxRef.storage.set('gpuFanCurve', state.gpuFanCurve);
            if (state.gpuFanMode === 'curve') {
              await applyFanFromCurve();
            }
            publishGpuState();
            return;
          }
          default:
            throw new Error(`Unknown GPU action: ${event.action}`);
        }
      } catch (err) {
        if (err && err.code === 'BUS_CONTENTION') {
          state.contentionBanner = err.message || '硬件总线并发冲突，已安全退避。';
        }
        throw err;
      }
    }

    if (event.deviceId === DISPLAY_DEVICE_ID) {
      switch (event.action) {
        case 'setBrightness': {
          const val = Math.round(Number(event.value));
          const monId = (state.monitor && state.monitor.id) || 'display-1';
          await ctxRef.display.setBrightness(monId, val);
          state.brightness = val;
          publishDisplayState();
          return;
        }
        case 'setRefreshRate': {
          const hz = Math.round(Number(event.value));
          await ctxRef.display.setRefreshRate(hz);
          state.refreshRateHz = hz;
          publishDisplayState();
          return;
        }
        case 'setInputSource': {
          const code = Math.round(Number(event.value));
          const monId = (state.monitor && state.monitor.id) || 'display-1';
          await ctxRef.display.setInputSource(monId, code);
          state.inputSource = code;
          publishDisplayState();
          return;
        }
        default:
          throw new Error(`Unknown display action: ${event.action}`);
      }
    }
  },
};
