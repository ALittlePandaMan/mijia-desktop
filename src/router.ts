import {missingReadingText} from './logic';
import type { AppError, Device, DeviceContext, DevicePanel, RouterRate, RouterReport } from './types';
import { normalizeError, sameContext } from './logic';
import { capabilityCategory } from './device-capabilities';

export const routerRefreshInterval = 10_000;

// Keep the case of B/b in abbreviations. The named byte/bit units are
// case-insensitive and some MIoT models spell them KByte/s.
const shortRateUnits = new Map([
  ['B/s', 1], ['Bps', 1], ['KB/s', 1_000], ['kB/s', 1_000], ['KBps', 1_000], ['kBps', 1_000],
  ['MB/s', 1_000_000], ['MBps', 1_000_000], ['GB/s', 1_000_000_000], ['GBps', 1_000_000_000],
  ['KiB/s', 1024], ['MiB/s', 1024 ** 2], ['GiB/s', 1024 ** 3],
]);
const rateUnits = new Map([
  ['byte/s', 1], ['bytes/s', 1], ['kbyte/s', 1_000], ['mbyte/s', 1_000_000], ['gbyte/s', 1_000_000_000],
  ['b/s', 1/8], ['bit/s', 1/8], ['bps', 1/8], ['kb/s', 125], ['kbit/s', 125], ['kbps', 125],
  ['mb/s', 125_000], ['mbit/s', 125_000], ['mbps', 125_000], ['gb/s', 125_000_000], ['gbit/s', 125_000_000], ['gbps', 125_000_000],
]);
const displayUnits = [[1e12, 'TB/S'], [1e9, 'GB/S'], [1e6, 'MB/S'], [1e3, 'KB/S']] as const;
const unknownRate = { value: missingReadingText, unit: '' };

export function routerPageEligible(device: Device | undefined, panel?: DevicePanel): boolean {
  if (!device) return false;
  const type = panel?.did === device.did && panel.model === device.model ? panel.specType : undefined;
  return capabilityCategory(type ?? device.specType) === 'router' || /^[^.]+\.router\.[^.]+$/.test(device.model);
}

export function routerSpeedReading(rate?: RouterRate | null): { value: string; unit: string } {
  if (!rate || typeof rate.value !== 'number' || !Number.isFinite(rate.value) || rate.value < 0 || rate.value > Number.MAX_SAFE_INTEGER) {
    return unknownRate;
  }
  const unit = typeof rate.unit === 'string' ? rate.unit.trim() : '';
  const normalized = unit.replace(/\s*\/\s*[sS]$/, '/s');
  const multiplier = shortRateUnits.get(normalized) ?? rateUnits.get(normalized.toLowerCase());
  if (multiplier === undefined) return unknownRate;
  const bytes = rate.value * multiplier;
  if (bytes > Number.MAX_SAFE_INTEGER) return unknownRate;
  const [divisor, displayUnit] = displayUnits.find(([divisor]) => bytes >= divisor)
    ?? [1, rate.value === 0 ? 'KB/S' : 'B/S'];
  const rounded = Math.round(bytes / divisor);
  return { value: rounded === 0 && rate.value > 0 ? '<1' : String(rounded), unit: displayUnit };
}

export class RouterState {
  report?: RouterReport;
  error?: AppError;
  loading = false;
  readAt = 0;
  private epoch = 0;
  private context?: DeviceContext;
  private model?: string;
  private scope = '';

  constructor(private read: (context: DeviceContext) => Promise<RouterReport>,
    private changed: () => void, private failed: (error: AppError) => void) {}

  bind(context: DeviceContext, model: string, scope: string): void {
    if (sameContext(context, this.context) && model === this.model && scope === this.scope) return;
    this.close();
    this.context = { ...context };
    this.model = model;
    this.scope = scope;
  }

  close(): void {
    ++this.epoch;
    this.context = undefined;
    this.model = undefined;
    this.scope = '';
    this.report = undefined;
    this.error = undefined;
    this.loading = false;
    this.readAt = 0;
  }

  async load(context: DeviceContext): Promise<void> {
    if (this.loading || !sameContext(context, this.context)) return;
    const epoch = this.epoch;
    const current = () => epoch === this.epoch && sameContext(context, this.context);
    this.loading = true;
    if (!this.report) this.changed();
    try {
      const report = await this.read({ ...context });
      if (!current()) return;
      if (report.did !== context.did || report.model !== this.model) {
        throw { kind: 'protocol', message: '路由器状态与当前设备不匹配。', retryable: false } satisfies AppError;
      }
      this.report = report;
      this.error = undefined;
    } catch (error) {
      if (!current()) return;
      this.report = undefined;
      this.error = normalizeError(error);
      this.failed(this.error);
    } finally {
      if (current()) {
        this.loading = false;
        this.readAt = Date.now();
        this.changed();
      }
    }
  }
}
