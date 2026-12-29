/**
 * Cross-language Golden JSON Fixture contract verification for Plugin API v3 (Phase 0).
 *
 * Ensures 100% alignment between:
 * - Rust `src-tauri/src/plugin_v3/{manifest,protocol,registry_schema,mcp_contract}.rs`
 * - JSON Schema `packages/plugin-sdk/plugin.schema.json`
 * - TypeScript SDK `packages/plugin-sdk/{index.d.ts,blocks.ts}`
 * - Lightweight card layer `src/plugin-card-snapshot.ts`
 */
import { describe, expect, it } from 'vitest';
import manifestSchema from '../packages/plugin-sdk/plugin.schema.json';
import manifestJsFixture from '../packages/plugin-sdk/fixtures/manifest-js-cross-platform.json';
import manifestPortableTelemetryFixture from '../packages/plugin-sdk/fixtures/manifest-windows-portable-telemetry.json';
import manifestSidecarFixture from '../packages/plugin-sdk/fixtures/manifest-sidecar-multiarch.json';
import deviceAndCardFixture from '../packages/plugin-sdk/fixtures/device-and-card.json';
import blocksTreeFixture from '../packages/plugin-sdk/fixtures/blocks-tree.json';
import serviceCausalFixture from '../packages/plugin-sdk/fixtures/service-seam-and-causal.json';
import registryV3Fixture from '../packages/plugin-sdk/fixtures/registry-v3.json';
import mcpContractFixture from '../packages/plugin-sdk/fixtures/mcp-contract.json';
import sdkDtsRaw from '../packages/plugin-sdk/index.d.ts?raw';
import customDetailDocRaw from '../docs/PLUGIN_CUSTOM_DETAIL.md?raw';
import pluginDevDocRaw from '../docs/PLUGIN_DEVELOPMENT.md?raw';
import pluginAgentGuideRaw from '../docs/PLUGIN_AGENT_GUIDE.md?raw';
import sdkAgentsRaw from '../packages/plugin-sdk/AGENTS.md?raw';
import sdkReadmeRaw from '../packages/plugin-sdk/README.md?raw';
import cliReadmeRaw from '../src-tauri/plugin-cli/README.md?raw';
import skillDocRaw from '../docs/skills/mijia-desktop-plugin-development/SKILL.md?raw';
import runtimeRefDocRaw from '../docs/skills/mijia-desktop-plugin-development/references/runtime-and-manifest-v3.md?raw';
import blocksRefDocRaw from '../docs/skills/mijia-desktop-plugin-development/references/blocks-and-capabilities-v3.md?raw';
import { blocks } from '../packages/plugin-sdk/blocks';
import { blocks as sdkRootBlocks } from '../packages/plugin-sdk/index.js';
import type {
  BlockNode,
  CausalContext,
  DeviceCapabilityDescriptor,
  PluginManifestV3,
  PluginV3ErrorCode,
  PublishStatePayload,
  ServiceCallMeta,
  ServiceHandleState,
} from '../packages/plugin-sdk/index.d.ts';
import {
  PLUGIN_CARD_PREFIX,
  PERIPHERAL_CARD_PREFIX,
  applyCardDelta,
  deriveCardSubtitle,
  formatCardPropertyValue,
  formatPluginCardId,
  isPluginCardId,
  isPluginV3CardId,
  parsePluginCardId,
  pluginAssetUrl,
  type PluginCardDelta,
  type PluginCardSnapshot,
} from './plugin-card-snapshot';

function assertManifestMatchesSchema(manifest: PluginManifestV3) {
  for (const key of manifestSchema.required) {
    expect(manifest).toHaveProperty(key);
  }
  expect(manifest.apiVersion).toBe(manifestSchema.properties.apiVersion.const);
  expect(new RegExp(manifestSchema.properties.id.pattern).test(manifest.id)).toBe(true);
  expect(new RegExp(manifestSchema.properties.version.pattern).test(manifest.version)).toBe(true);
  expect(new RegExp(manifestSchema.properties.minHost.pattern).test(manifest.minHost)).toBe(true);
  if (manifest.icon) {
    expect(new RegExp(manifestSchema.properties.icon.pattern).test(manifest.icon)).toBe(true);
    expect(manifest.icon.toLowerCase().endsWith('.svg')).toBe(false);
  }
  expect(manifest.platforms.length).toBeGreaterThanOrEqual(manifestSchema.properties.platforms.minItems);
  const allowedPlatforms = new Set(manifestSchema.$defs.platformSelector.enum);
  for (const p of manifest.platforms) {
    expect(allowedPlatforms.has(p)).toBe(true);
  }
  const shaPattern = new RegExp(manifestSchema.$defs.sha256Hex.pattern);
  if (manifest.runtime.kind === 'js') {
    expect(manifest.runtime.entry.endsWith('.mjs') || manifest.runtime.entry.endsWith('.js')).toBe(true);
  } else {
    const entries = Object.entries(manifest.runtime.executable);
    expect(entries.length).toBeGreaterThan(0);
    for (const [, bin] of entries) {
      expect(bin).toBeDefined();
      expect(shaPattern.test(bin!.sha256)).toBe(true);
      for (const lib of bin!.libraries ?? []) {
        expect(shaPattern.test(lib.sha256)).toBe(true);
      }
    }
  }
}

describe('Plugin API v3 Phase 0 Golden Fixtures', () => {
  it('validates all manifest fixtures against plugin.schema.json and PluginManifestV3', () => {
    const jsManifest = manifestJsFixture as PluginManifestV3;
    const portableManifest = manifestPortableTelemetryFixture as PluginManifestV3;
    const sidecarManifest = manifestSidecarFixture as PluginManifestV3;

    assertManifestMatchesSchema(jsManifest);
    assertManifestMatchesSchema(portableManifest);
    assertManifestMatchesSchema(sidecarManifest);

    // Explicitly distinguishes basic `telemetry` from installer-only `telemetryService`.
    expect(manifestSchema.$defs.permissionsSpec.properties).toHaveProperty('telemetry');
    expect(manifestSchema.$defs.permissionsSpec.properties).toHaveProperty('telemetryService');
    expect(portableManifest.permissions?.telemetry).toBe(true);
    expect(portableManifest.permissions?.telemetryService).toBeUndefined();
    expect(portableManifest.optionalPermissions?.telemetryService).toBe(true);

    // L1 display belongs under hardware.display in permissions.
    expect(sidecarManifest.permissions?.hardware?.display).toBe(true);
  });

  it('derives identical subtitle with decimals, enum label default mapping, zero vs missing, and applies deltas', () => {
    const descriptor = deviceAndCardFixture.descriptor as DeviceCapabilityDescriptor;
    const publishState = deviceAndCardFixture.publishState as PublishStatePayload;
    const snapshot = deviceAndCardFixture.snapshot as PluginCardSnapshot;
    const delta = deviceAndCardFixture.delta as PluginCardDelta;

    expect(descriptor.card).toBeDefined();
    const subtitle = deriveCardSubtitle(
      descriptor.card!.subtitle,
      publishState.properties ?? {},
      descriptor.properties
    );
    expect(subtitle).toBe(deviceAndCardFixture.expectedSubtitle);
    expect(subtitle).toBe('超频 | 36.3°C | 0 rpm | —');
    expect(snapshot.subtitle).toBe(subtitle);

    // Explicit edge checks: zero != missing, boolean 开/关, enum fallback, decimals rounding.
    expect(formatCardPropertyValue(0, descriptor.properties.rpm)).toBe('0');
    expect(formatCardPropertyValue(null, descriptor.properties.rpm)).toBe('—');
    expect(formatCardPropertyValue(true)).toBe('开');
    expect(formatCardPropertyValue(false)).toBe('关');
    expect(formatCardPropertyValue('silent', descriptor.properties.mode)).toBe('静音');
    expect(formatCardPropertyValue(36.26, descriptor.properties.temp, 1)).toBe('36.3');
    expect(formatCardPropertyValue(36.26, descriptor.properties.temp, 2)).toBe('36.26');

    // Delta upsert + patch + remove.
    const initial = new Map<string, PluginCardSnapshot>([
      [
        '@plugin:flydigi.bs2-pro:obsolete',
        { ...snapshot, cardId: '@plugin:flydigi.bs2-pro:obsolete', deviceId: 'obsolete' },
      ],
    ]);
    const next = applyCardDelta(initial, delta);
    expect(next.has('@plugin:flydigi.bs2-pro:obsolete')).toBe(false);
    const updated = next.get('@plugin:flydigi.bs2-pro:bs2-pro-main');
    expect(updated?.revision).toBe(8);
    expect(updated?.subtitle).toBe('静音 | 34.0°C | 1200 rpm | —');
  });

  it('reconstructs the exact Golden BlockNode tree via zero-dependency blocks builders', () => {
    const built: BlockNode[] = [
      blocks.header({
        blockId: 'hdr-main',
        title: '飞智 BS2 Pro',
        subtitle: '超频 | 36.3°C',
        artwork: 'assets/cooler.webp',
        badge: '已连接',
        connection: { label: '已连接', online: true, transport: '蓝牙' },
        metrics: [{ label: 'CPU 温度', value: '62 °C' }],
        status: [{ label: '实际转速', value: '1,300 rpm', icon: 'fan' }],
      }),
      blocks.section({
        blockId: 'sec-cooling',
        title: '散热设置',
      }),
      blocks.powerCard({
        blockId: 'pwr-main',
        label: '散热器开关',
        prop: 'power',
        on: true,
        action: 'togglePower',
      }),
      blocks.modeCard({
        blockId: 'mode-gear',
        title: '散热档位',
        prop: 'mode',
        selected: 'overclock',
        variant: 'icons',
        headerSwitch: {
          id: 'rgb-enabled',
          label: '灯光开关',
          checked: true,
          action: 'setRgbEnabled',
        },
        options: [
          { value: 'silent', label: '静音', icon: 'moon' },
          { value: 'balance', label: '均衡', icon: 'fan' },
          { value: 'overclock', label: '超频', icon: 'bolt' },
        ],
        action: 'setGear',
      }),
      blocks.color({
        blockId: 'rgb-palette',
        title: '颜色',
        colors: ['#4477ff', '#ff5599', '#00bb88'],
        minColors: 1,
        maxColors: 3,
        action: 'setRgbColors',
      }),
      blocks.slider({
        blockId: 'fan-target',
        title: '目标转速',
        prop: 'targetRpm',
        value: 2400,
        min: 800,
        max: 4000,
        step: 100,
        unit: 'rpm',
        decimals: 0,
        action: 'setRpm',
      }),
      blocks.curve({
        blockId: 'fan-curve',
        title: '温控曲线',
        points: [
          { x: 40, y: 30 },
          { x: 65, y: 60 },
          { x: 85, y: 100 },
        ],
        xLabel: 'CPU 温度 (°C)',
        yLabel: '转速 (%)',
        xMin: 20,
        xMax: 100,
        yMin: 0,
        yMax: 100,
        action: 'saveCurve',
      }),
      blocks.chart({
        blockId: 'temp-history',
        title: '温度趋势',
        chartKind: 'line',
        unit: '°C',
        xLabels: ['10:00', '10:05', '10:10'],
        series: [{ id: 'cpu', label: 'CPU', values: [52.4, 58.1, null], color: '#558eff' }],
      }),
      blocks.wizard({
        blockId: 'pair-wizard',
        title: '桥接配对',
        stepIndex: 1,
        steps: [
          { id: 'discover', title: '发现服务', description: '扫描局域网服务' },
          { id: 'authorize', title: '扫码授权', description: '确认访问令牌' },
        ],
        qrPayload: 'mijia-plugin://pair/demo',
        canBack: true,
        canNext: true,
        nextLabel: '下一步',
        action: 'wizardNext',
      }),
      blocks.checklist({
        blockId: 'import-list',
        title: '选择要导入的设备',
        searchable: true,
        items: [
          {
            id: 'light.desk',
            label: '书桌灯',
            subtitle: '客厅',
            group: '照明',
            checked: true,
          },
        ],
        submitLabel: '导入已选',
        action: 'importSelected',
      }),
      blocks.filePicker({
        blockId: 'screen-bg',
        title: '上传副屏图片',
        description: '仅通过作用域只读句柄读取，不暴露本机路径。',
        accept: ['.png', '.webp', '.jpg'],
        maxBytes: 16777216,
        action: 'uploadImage',
      }),
      blocks.banner({
        blockId: 'portable-hint',
        tone: 'info',
        title: '基础遥测模式',
        message: '便携版使用用户态基础传感器。',
        actionLabel: '查看详情',
        action: 'openLogs',
      }),
      blocks.progress({
        blockId: 'sync-progress',
        title: '同步进度',
        value: 60,
        max: 100,
        indeterminate: false,
        detail: '正在同步设备状态',
      }),
    ];

    expect(built).toEqual(blocksTreeFixture);
  });

  it('validates card ID helpers, cross-platform pluginAssetUrl, service seam, registry, and MCP fixtures', () => {
    const id = formatPluginCardId('flydigi.bs2-pro', 'bs2-pro-main');
    expect(id).toBe(`${PLUGIN_CARD_PREFIX}flydigi.bs2-pro:bs2-pro-main`);
    expect(isPluginCardId(id)).toBe(true);
    expect(isPluginCardId(`${PERIPHERAL_CARD_PREFIX}legacy`)).toBe(true);
    expect(isPluginV3CardId(id)).toBe(true);
    expect(isPluginV3CardId(`${PERIPHERAL_CARD_PREFIX}legacy`)).toBe(false);
    expect(parsePluginCardId(id)).toEqual({
      pluginId: 'flydigi.bs2-pro',
      deviceId: 'bs2-pro-main',
    });

    expect(pluginAssetUrl('flydigi.bs2-pro', 'assets/cooler.webp', 'rev1', 'windows')).toBe(
      'http://plugin-asset.localhost/flydigi.bs2-pro/cooler.webp?v=rev1'
    );
    expect(pluginAssetUrl('flydigi.bs2-pro', 'cooler.webp', 2, 'macos')).toBe(
      'plugin-asset://localhost/flydigi.bs2-pro/cooler.webp?v=2'
    );
    expect(() => pluginAssetUrl('flydigi.bs2-pro', '../secret.png', 1, 'windows')).toThrow();

    const meta = serviceCausalFixture.meta as ServiceCallMeta;
    const causal: CausalContext = meta.causal;
    const state = serviceCausalFixture.state as ServiceHandleState;
    const codes = serviceCausalFixture.errorCodes as PluginV3ErrorCode[];
    expect(state).toBe('available');
    expect(causal.hop).toBe(1);
    expect(codes).toContain('BUS_CONTENTION');
    expect(codes).toContain('pluginUnsupportedPlatform');

    expect(registryV3Fixture.schemaVersion).toBe(3);
    expect(registryV3Fixture.apiVersion).toBe(3);
    expect(mcpContractFixture.settings.exposePlugins).toBe(true);
    expect(mcpContractFixture.controlArgs.operation).toBe('setProperty');
    expect(sdkRootBlocks).toBe(blocks);
  });

  it('keeps Plugin API v3 documentation 100% aligned with SDK BlockNode & telemetry unions without hallucinated tokens', () => {
    // Parse every `type: '...'` variant directly from `export type BlockNode = ...;`
    const blockUnionMatch = sdkDtsRaw.match(/export type BlockNode =([\s\S]*?);\r?\n\r?\n/);
    expect(blockUnionMatch).not.toBeNull();
    const blockTypes = [...blockUnionMatch![1].matchAll(/\btype:\s*'([^']+)'/g)].map((m) => m[1]);
    expect(blockTypes.length).toBe(23);
    expect(new Set(blockTypes).size).toBe(23);

    // Parse every TelemetryMetricKey (15) and TelemetryHostInfoKey (9) from SDK ground truth.
    const metricUnion = sdkDtsRaw.match(/export type TelemetryMetricKey =([\s\S]*?);/);
    const hostInfoUnion = sdkDtsRaw.match(/export type TelemetryHostInfoKey =([\s\S]*?);/);
    expect(metricUnion).not.toBeNull();
    expect(hostInfoUnion).not.toBeNull();
    const telemetryMetrics = [...metricUnion![1].matchAll(/'([^']+)'/g)].map((m) => m[1]);
    const telemetryHostInfos = [...hostInfoUnion![1].matchAll(/'([^']+)'/g)].map((m) => m[1]);
    expect(telemetryMetrics.length).toBe(15);
    expect(telemetryHostInfos.length).toBe(9);

    // 100% coverage of all 23 real BlockNode types in both normative docs.
    for (const blockType of blockTypes) {
      expect(customDetailDocRaw, `PLUGIN_CUSTOM_DETAIL.md missing block '${blockType}'`).toContain(
        `\`${blockType}\``
      );
      expect(blocksRefDocRaw, `blocks-and-capabilities-v3.md missing block '${blockType}'`).toContain(
        `\`${blockType}\``
      );
    }

    // 100% coverage of all 15 telemetry metric keys + 9 hostInfo keys in blocks-and-capabilities-v3.md.
    for (const key of [...telemetryMetrics, ...telemetryHostInfos]) {
      expect(blocksRefDocRaw, `blocks-and-capabilities-v3.md missing telemetry key '${key}'`).toContain(
        `\`${key}\``
      );
    }

    // Zero hallucinated or retired tokens across all Plugin API v3 docs & agent templates.
    const forbiddenTokens = [
      'reading-row',
      'reading-grid',
      'kv-list',
      'color-swatch',
      'button-group',
      'deviceStatus',
      'readonly: true',
      'export default { dispose',
      'dispose?()',
      'publishState(deviceId, { connection, properties, active',
    ];
    const docsToCheck: Array<[string, string]> = [
      ['docs/PLUGIN_CUSTOM_DETAIL.md', customDetailDocRaw],
      ['docs/PLUGIN_DEVELOPMENT.md', pluginDevDocRaw],
      ['docs/PLUGIN_AGENT_GUIDE.md', pluginAgentGuideRaw],
      ['packages/plugin-sdk/AGENTS.md', sdkAgentsRaw],
      ['packages/plugin-sdk/README.md', sdkReadmeRaw],
      ['src-tauri/plugin-cli/README.md', cliReadmeRaw],
      ['docs/skills/mijia-desktop-plugin-development/SKILL.md', skillDocRaw],
      ['docs/skills/mijia-desktop-plugin-development/references/runtime-and-manifest-v3.md', runtimeRefDocRaw],
      ['docs/skills/mijia-desktop-plugin-development/references/blocks-and-capabilities-v3.md', blocksRefDocRaw],
    ];
    for (const [rel, text] of docsToCheck) {
      for (const token of forbiddenTokens) {
        expect(text, `${rel} must not contain hallucinated/retired token '${token}'`).not.toContain(
          token
        );
      }
    }
  });
});
