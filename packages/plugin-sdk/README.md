# `@mijia-desktop/plugin-sdk`

零运行时依赖的 **Mijia Desktop Plugin API v3** TypeScript 类型定义、清单 JSON Schema、图标目录与纯 ESM 详情页积木构建器。

## 包含文件

| 文件 / 导出路径 | 说明 |
| --- | --- |
| `@mijia-desktop/plugin-sdk` (`index.js` + `index.d.ts`) | 完整 `PluginDefinition`、`PluginContext`、`BlockNode`、`PluginManifestV3` 等 TypeScript 契约，并再导出 `blocks` |
| `@mijia-desktop/plugin-sdk/blocks` (`blocks.js` + `blocks.d.ts`) | 23 种详情页积木的纯 ESM 零依赖 Builder，可被 `esbuild` 直接打包进 QuickJS-NG 插件 |
| `@mijia-desktop/plugin-sdk/schema` (`plugin.schema.json`) | `plugin.json` 的 JSON Schema（可在 IDE 中启用自动补全与校验） |
| `@mijia-desktop/plugin-sdk/widget-icons` (`widget-icons.json`) | `mode-card`、`header.status` 与 `card.shortcut` 支持的宿主内置图标名称白名单 |
| [AGENTS.md](AGENTS.md) | 可直接复制到外部插件仓库根目录的 AI Agent 开发规范模板 |

## 独立外部插件工程接入

在外部插件仓库中通过本地路径或 Git 引用安装为开发依赖（构建时会被 `esbuild` 打包内联，运行产物零 `node_modules`）：

```json
{
  "name": "my-mijia-plugin",
  "private": true,
  "type": "module",
  "devDependencies": {
    "@mijia-desktop/plugin-sdk": "file:../mijia-desktop/packages/plugin-sdk",
    "esbuild": "^0.25.0",
    "typescript": "^5.9.0"
  },
  "scripts": {
    "typecheck": "tsc --noEmit",
    "build": "esbuild src/index.ts --bundle --format=esm --platform=neutral --target=es2022 --outfile=stage/dist/index.mjs"
  }
}
```

### TypeScript 最小示例

```ts
import { blocks, type PluginDefinition, type PluginContext } from '@mijia-desktop/plugin-sdk';

let hostCtx: PluginContext | null = null;
let powerOn = false;

const plugin: PluginDefinition = {
  async setup(ctx) {
    hostCtx = ctx;
    ctx.devices.register({
      deviceId: 'demo-lamp',
      name: '桌面灯',
      category: 'light',
      riskTier: 'L1',
      properties: {
        power: { label: '电源', valueType: 'boolean', readable: true, writable: true },
      },
      actions: {
        toggle: {
          label: '开关',
          description: '切换电源状态',
          inputSchema: { type: 'object', additionalProperties: false, properties: {} },
          riskTier: 'L1',
          idempotent: false,
        },
      },
      card: {
        subtitle: [{ prop: 'power' }],
        activeProp: 'power',
        shortcut: { kind: 'power', prop: 'power', action: 'toggle', icon: 'power' },
      },
    });
    ctx.devices.publishState('demo-lamp', {
      connection: 'connected',
      properties: { power: powerOn },
    });
    ctx.onDispose(() => {
      hostCtx = null;
    });
  },

  renderDetail(deviceId) {
    if (deviceId !== 'demo-lamp') return [];
    return [
      blocks.header({ blockId: 'hdr', title: '桌面灯', connection: { label: '已连接', online: true } }),
      blocks.powerCard({ blockId: 'pwr', label: '电源', prop: 'power', on: powerOn, action: 'toggle' }),
    ];
  },

  async onCardAction(event) {
    if (event.deviceId !== 'demo-lamp') return;
    if (event.action === 'toggle') powerOn = !powerOn;
    else if (event.action === 'power') powerOn = Boolean(event.value);
    else return;
    hostCtx?.devices.publishState('demo-lamp', {
      connection: 'connected',
      properties: { power: powerOn },
    });
  },

  async onBlockAction(event) {
    if (event.deviceId === 'demo-lamp' && event.action === 'toggle') {
      powerOn = Boolean(event.value);
      hostCtx?.devices.publishState('demo-lamp', {
        connection: 'connected',
        properties: { power: powerOn },
      });
    }
  },
};

export default plugin;
```

## 干净发布目录与离线验证

宿主挂载本地目录或导入 `.zip` 时**禁止出现 `node_modules`、`.ts` 源码、`.cjs`、符号链接或 `.svg`**：

1. 构建到独立的干净发布目录（如 `stage/`），仅包含 `plugin.json`、`dist/index.mjs`（及可选相对路径 `.mjs` 子模块）与 `assets/*.{png,webp,jpg}`；
2. 使用 [mijia-plugin-cli](../../src-tauri/plugin-cli/README.md) 校验静态边界并在离线模拟夹具上验证 `EffectScope` 零泄漏；
3. 将 `stage/` 内全部文件打包为 `mijia-plugin.zip`（确保 `plugin.json` 位于 ZIP 根目录）。

完整规范请查阅 [插件开发指南](../../docs/PLUGIN_DEVELOPMENT.md) 与 [详情页与卡片规范](../../docs/PLUGIN_CUSTOM_DETAIL.md)。
