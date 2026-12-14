import type { Json } from './types';

export const integerBounds: Record<string, [number, number]> = {
  uint8: [0, 255], uint16: [0, 65535], uint32: [0, 4294967295],
  uint64: [0, Number.MAX_SAFE_INTEGER], int8: [-128, 127], int16: [-32768, 32767],
  int32: [-2147483648, 2147483647], int64: [Number.MIN_SAFE_INTEGER, Number.MAX_SAFE_INTEGER],
};

export function validNumericValue(value: number, format: string): boolean {
  if (!Number.isFinite(value)) return false;
  if (format === 'float' || format === 'double') return true;
  if (!Object.hasOwn(integerBounds, format)) return false;
  const [min,max] = integerBounds[format];
  return Number.isSafeInteger(value) && value >= min && value <= max;
}

export function validScalar(value: Json, format: string): boolean {
  if (format === 'bool') return typeof value === 'boolean';
  if (format === 'string') return typeof value === 'string' && new TextEncoder().encode(value).length <= 16384;
  return typeof value === 'number' && validNumericValue(value,format);
}
