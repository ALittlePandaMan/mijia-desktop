import {readFileSync} from 'node:fs';
import path from 'node:path';
import snapshot from '../data/github-stats.json';

// English highlights follow the same public release list and dates as the Chinese notes.
const highlights: Record<string, string[]> = {
  '0.1.11': [
    'Select the server region used by the Xiaomi Home mobile app before scanning the QR code. Camera and doorbell history now handles local dates across daylight saving changes.',
    'See current power on supported outlet cards. Room transitions, temperature and humidity charts, and energy comparisons now handle changes in rooms and missing readings more consistently.',
    'Improved local network discovery and playback on supported older cameras, reduced preview work for multiple streams, and refined H.265 fallback decoding and doorbell wake-up.',
    'Plugin API v3 replaces v1 and v2. Install matching v3 packages in Settings → Plugins. With MCP enabled, assistants can list, read and control devices from enabled plugins.',
    'Official macOS and Linux packages now support signed in-app updates. Experimental features include desktop widgets, notifications while the app is running, fullscreen keep-awake and FFmpeg software decoding.',
  ],
  '0.1.10': [
    'Added clickable energy and water detail dialogs with week/month switching, date pickers and full device rankings. Refined responsive scene cards, split temperature and humidity sections, and added disposable-only battery classification and dot pagination for consumables.',
    'Expanded MIoT spec parsing, device capability coverage, tiered generic fallback panels and diagnostics. Restored live-first reads for online Bluetooth devices, preserved verified gateway reports for offline security devices, and unified numeric precision across fine units.',
    'Restored transparent desktop large-card control styles, added cover/contain fit switching on desktop camera cards, and improved compatibility playback for legacy TUTK cameras and Windows 10 software decoding.',
    'Fixed delayed home and desktop card refreshes after Smart Home MCP commands, and moved official Linux builds to an Ubuntu 22.04 (glibc 2.35) baseline for Deepin 25 and Debian 12 compatibility.',
  ],
  '0.1.9': [
    'Added experimental packages for Windows ARM64, Linux x64 and ARM64, and Intel and Apple silicon Macs. Linux and macOS require manual updates and omit Windows widgets, native notifications and the bundled FFmpeg fallback.',
    'Added Windows device notifications and home insights for energy, water and consumables. Improved temperature and humidity history loading.',
    'Added keyboard pan and tilt in full screen on supported cameras. Recording now saves consecutive segments without overwriting old files. Improved mini player recovery after occlusion.',
    'Improved sensor reports, light group brightness, switch checks and AC readings. Some legacy AC power and camera relay features remain limited.',
    'Improved QR sign-in, session renewal and Windows update handoff.',
  ],
  '0.1.8': ['Improved sign-in and cloud error recovery. Added independent camera mini players and touch and pen controls. Smoothed card resizing and desktop recovery. Reduced redundant smart home assistant queries.'],
  '0.1.7': ['Added in-app device feedback and a public issue tracker. Expanded appliance support, refined camera wake behavior and added proxy settings.'],
  '0.1.6': ['Improved camera playback and diagnostics, appliance controls, energy readings, desktop layouts and plugin support.'],
  '0.1.5': ['Expanded plugin controls, Bluetooth support and hardware telemetry. Improved camera monitoring and device cards.'],
  '0.1.4': ['Introduced plugin API v2, permission checks and separate secret storage. Added access to the plugin catalog.'],
  '0.1.3': ['Introduced the plugin store. Added camera zoom and room sorting, and improved startup and background recovery.'],
  '0.1.2': ['Added grouped cameras and split views for supported dual-lens cameras. Improved startup options and device readings.'],
  '0.1.1': ['Added independent monitoring windows, automatic update checks and more scale readings. Fixed secondary feeds on supported dual-lens cameras.'],
  '0.1.0': ['First Windows installer and portable release with QR sign-in, room controls, desktop widgets, camera monitoring and smart home MCP.'],
};

export function releaseNotes(en: boolean) {
  const log = readFileSync(path.resolve(process.cwd(), '../CHANGELOG.md'), 'utf8');
  return log.split(/^## /m).flatMap(block => {
    const [heading, ...lines] = block.split(/\r?\n/);
    const match = /^(\d+\.\d+\.\d+) — (\d{4}-\d\d-\d\d)$/.exec(heading.trim());
    if (!match || !snapshot.published.includes('v' + match[1])) return [];
    const [,version,date] = match;
    const notes = en ? highlights[version] ?? [] : lines
      .map(line => line.trim().replaceAll('**', '').replace(/\[([^\]]+)\]\([^)]+\)/g, '$1'))
      .filter(Boolean);
    return [{version,date,notes}];
  });
}
