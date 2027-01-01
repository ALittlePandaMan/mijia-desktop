import { defineConfig } from 'vite';
import {assetFileNames} from './scripts/asset-names';
import {widgetBoundary} from './scripts/widget-boundary.mjs';

export default defineConfig({
  plugins:[widgetBoundary()],
  clearScreen: false,
  envPrefix: ['VITE_', 'TAURI_ENV_PLATFORM'],
  optimizeDeps: {
    // Historical extracted delivery folders are not application entry points.
    entries: ['index.html', 'monitor.html', 'camera-mini.html', 'scripts/*-fixture.html'],
    // Late discovery of lazy playback and chart imports can reload an active fixture on cold starts.
    include: [
      '@tauri-apps/api/core', '@tauri-apps/api/event', '@tauri-apps/api/window',
      'mpegts.js',
      'echarts/core', 'echarts/charts', 'echarts/components',
      'echarts/renderers', 'echarts/features', 'echarts/theme/v5',
    ],
  },
  server: {
    port: 1420,
    strictPort: true,
    host: '127.0.0.1',
    watch: { ignored: ['**/src-tauri/**', '**/plugins/target/**', '**/plugins/dist/**', '**/research/**', '**/.tools/**', '**/deliverables/**', '**/licenses/**', '**/*.apk'] },
  },
  build: {
    target: 'es2022',
    rollupOptions: {
      input: {main:'index.html',widget:'widget.html',monitor:'monitor.html',cameraMini:'camera-mini.html'},
      output: {
        assetFileNames,
        // Keep shared dependencies in Rollup's own chunks so the widget and monitor
        // never import main-window device logic or the lazy chart renderer.
        onlyExplicitManualChunks: true,
        manualChunks(id) {
          if (id.includes('/node_modules/zrender/')) return 'chart-renderer';
          if (/\/src\/(airer|bathroom|cooking|dispenser|fridge|fryer|kitchen-controls|vacuum|washer)(-[\w-]+)?\.(ts|json)$/.test(id))
            return 'appliance-models';
        },
      },
    },
  },
});
