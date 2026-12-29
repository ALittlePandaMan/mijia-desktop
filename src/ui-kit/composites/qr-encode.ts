/**
 * Pure TypeScript ISO/IEC 18004 Byte-mode QR Code Encoder (Zero external dependencies).
 *
 * Supports:
 * - Versions 1–10 (21×21 through 57×57 modules), Error Correction Level M (up to 213 UTF-8 bytes)
 * - GF(256) Reed-Solomon error correction (primitive polynomial 0x11D) with exact block interleaving
 * - Finder, Separator, Alignment, Timing, Dark Module, BCH(15,5) Format Info, BCH(18,6) Version Info
 * - All 8 mask patterns evaluated against the full ISO/IEC 18004 4-rule penalty score
 * - 4-module Quiet Zone on all sides for reliable mobile camera scanning
 */

export interface QrMatrix {
  readonly version: number;
  readonly size: number;
  readonly mask: number;
  /** Row-major boolean grid (`size * size`), `true` = dark module. */
  readonly modules: Uint8Array;
  get(row: number, col: number): boolean;
}

interface VersionSpecM {
  readonly version: number;
  readonly totalDataCodewords: number;
  readonly ecPerBlock: number;
  /** `[count, dataCodewordsPerBlock]` tuples for group 1 (and optional group 2). */
  readonly groups: readonly (readonly [number, number])[];
  readonly alignmentCenters: readonly number[];
}

// Verified ISO/IEC 18004 Table 9 (EC Level M) & Annex E alignment pattern centers for V1–V10.
const VERSION_SPECS_M: readonly VersionSpecM[] = [
  { version: 1, totalDataCodewords: 16, ecPerBlock: 10, groups: [[1, 16]], alignmentCenters: [] },
  { version: 2, totalDataCodewords: 28, ecPerBlock: 16, groups: [[1, 28]], alignmentCenters: [6, 18] },
  { version: 3, totalDataCodewords: 44, ecPerBlock: 26, groups: [[1, 44]], alignmentCenters: [6, 22] },
  { version: 4, totalDataCodewords: 64, ecPerBlock: 18, groups: [[2, 32]], alignmentCenters: [6, 26] },
  { version: 5, totalDataCodewords: 86, ecPerBlock: 24, groups: [[2, 43]], alignmentCenters: [6, 30] },
  { version: 6, totalDataCodewords: 108, ecPerBlock: 16, groups: [[4, 27]], alignmentCenters: [6, 34] },
  { version: 7, totalDataCodewords: 124, ecPerBlock: 18, groups: [[4, 31]], alignmentCenters: [6, 22, 38] },
  { version: 8, totalDataCodewords: 154, ecPerBlock: 22, groups: [[2, 38], [2, 39]], alignmentCenters: [6, 24, 42] },
  { version: 9, totalDataCodewords: 182, ecPerBlock: 22, groups: [[3, 36], [2, 37]], alignmentCenters: [6, 26, 46] },
  { version: 10, totalDataCodewords: 216, ecPerBlock: 26, groups: [[4, 43], [1, 44]], alignmentCenters: [6, 28, 50] },
];

// GF(256) lookup tables for primitive polynomial x^8 + x^4 + x^3 + x^2 + 1 (0x11D).
const GF_EXP = new Uint8Array(512);
const GF_LOG = new Uint8Array(256);
{
  let x = 1;
  for (let i = 0; i < 255; i++) {
    GF_EXP[i] = x;
    GF_LOG[x] = i;
    x <<= 1;
    if (x & 0x100) x ^= 0x11d;
  }
  for (let i = 255; i < 512; i++) {
    GF_EXP[i] = GF_EXP[i - 255];
  }
}

function gfMul(a: number, b: number): number {
  if (a === 0 || b === 0) return 0;
  return GF_EXP[GF_LOG[a] + GF_LOG[b]];
}

function rsGeneratorPoly(degree: number): Uint8Array {
  let poly = new Uint8Array([1]);
  for (let i = 0; i < degree; i++) {
    const next = new Uint8Array(poly.length + 1);
    const factor = GF_EXP[i];
    for (let j = 0; j < poly.length; j++) {
      next[j] ^= poly[j];
      next[j + 1] ^= gfMul(poly[j], factor);
    }
    poly = next;
  }
  return poly;
}

function rsRemainder(data: Uint8Array, ecCount: number): Uint8Array {
  const gen = rsGeneratorPoly(ecCount);
  const rem = new Uint8Array(ecCount);
  for (let i = 0; i < data.length; i++) {
    const factor = data[i] ^ rem[0];
    rem.copyWithin(0, 1);
    rem[ecCount - 1] = 0;
    if (factor !== 0) {
      for (let j = 0; j < ecCount; j++) {
        rem[j] ^= gfMul(gen[j + 1], factor);
      }
    }
  }
  return rem;
}

function encodeUtf8(text: string): Uint8Array {
  if (typeof TextEncoder !== 'undefined') {
    return new TextEncoder().encode(text);
  }
  const out: number[] = [];
  for (let i = 0; i < text.length; i++) {
    let cp = text.charCodeAt(i);
    if (cp >= 0xd800 && cp <= 0xdbff && i + 1 < text.length) {
      const lo = text.charCodeAt(i + 1);
      if (lo >= 0xdc00 && lo <= 0xdfff) {
        cp = 0x10000 + ((cp - 0xd800) << 10) + (lo - 0xdc00);
        i++;
      }
    }
    if (cp < 0x80) out.push(cp);
    else if (cp < 0x800) out.push(0xc0 | (cp >> 6), 0x80 | (cp & 0x3f));
    else if (cp < 0x10000) out.push(0xe0 | (cp >> 12), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
    else out.push(0xf0 | (cp >> 18), 0x80 | ((cp >> 12) & 0x3f), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
  }
  return new Uint8Array(out);
}

function selectVersionM(byteLen: number): VersionSpecM {
  for (const spec of VERSION_SPECS_M) {
    const countBits = spec.version <= 9 ? 8 : 16;
    const totalBitsNeeded = 4 + countBits + byteLen * 8;
    if (totalBitsNeeded <= spec.totalDataCodewords * 8) {
      return spec;
    }
  }
  throw new Error(`QR payload (${byteLen} bytes) exceeds Version 10-M capacity (213 bytes).`);
}

function buildDataCodewords(bytes: Uint8Array, spec: VersionSpecM): Uint8Array {
  const capacityBits = spec.totalDataCodewords * 8;
  const bits: number[] = [];
  const pushBits = (val: number, len: number) => {
    for (let i = len - 1; i >= 0; i--) {
      bits.push((val >>> i) & 1);
    }
  };

  // Mode indicator: 0100 (Byte mode)
  pushBits(0b0100, 4);
  // Character count indicator: 8 bits for V1–9, 16 bits for V10+
  pushBits(bytes.length, spec.version <= 9 ? 8 : 16);
  for (const b of bytes) pushBits(b, 8);

  // Terminator: up to 4 zero bits
  const termLen = Math.min(4, capacityBits - bits.length);
  for (let i = 0; i < termLen; i++) bits.push(0);

  // Pad to 8-bit byte boundary
  while (bits.length % 8 !== 0) bits.push(0);

  const out = new Uint8Array(spec.totalDataCodewords);
  const byteCount = bits.length / 8;
  for (let i = 0; i < byteCount; i++) {
    let byte = 0;
    for (let b = 0; b < 8; b++) {
      byte = (byte << 1) | bits[i * 8 + b];
    }
    out[i] = byte;
  }

  // Alternating pad codewords 0xEC, 0x11
  let padToggle = 0;
  for (let i = byteCount; i < spec.totalDataCodewords; i++) {
    out[i] = padToggle === 0 ? 0xec : 0x11;
    padToggle ^= 1;
  }
  return out;
}

function interleaveBlocks(data: Uint8Array, spec: VersionSpecM): Uint8Array {
  const dataBlocks: Uint8Array[] = [];
  const ecBlocks: Uint8Array[] = [];
  let offset = 0;
  let maxDataLen = 0;

  for (const [count, blockDataLen] of spec.groups) {
    maxDataLen = Math.max(maxDataLen, blockDataLen);
    for (let i = 0; i < count; i++) {
      const slice = data.subarray(offset, offset + blockDataLen);
      offset += blockDataLen;
      dataBlocks.push(slice);
      ecBlocks.push(rsRemainder(slice, spec.ecPerBlock));
    }
  }

  const totalBytes = spec.totalDataCodewords + dataBlocks.length * spec.ecPerBlock;
  const finalCodewords = new Uint8Array(totalBytes);
  let pos = 0;

  for (let i = 0; i < maxDataLen; i++) {
    for (const block of dataBlocks) {
      if (i < block.length) finalCodewords[pos++] = block[i];
    }
  }
  for (let i = 0; i < spec.ecPerBlock; i++) {
    for (const block of ecBlocks) {
      finalCodewords[pos++] = block[i];
    }
  }
  return finalCodewords;
}

/** Computes exact 15-bit BCH(15,5) format bits for EC Level M (0b00) and mask (0..7). */
export function computeFormatBitsM(mask: number): number {
  // ISO/IEC 18004 Table 25: EC Level M indicator is 00 (L=01, M=00, Q=11, H=10).
  const data = (0b00 << 3) | (mask & 0x7);
  let rem = data << 10;
  for (let i = 14; i >= 10; i--) {
    if ((rem >>> i) & 1) {
      rem ^= 0x537 << (i - 10);
    }
  }
  return ((data << 10) | rem) ^ 0x5412;
}

/** Computes exact 18-bit BCH(18,6) version info bits for Versions >= 7. */
export function computeVersionBits(version: number): number {
  let rem = version << 12;
  for (let i = 17; i >= 12; i--) {
    if ((rem >>> i) & 1) {
      rem ^= 0x1f25 << (i - 12);
    }
  }
  return (version << 12) | rem;
}

function maskBit(mask: number, row: number, col: number): boolean {
  switch (mask) {
    case 0: return (row + col) % 2 === 0;
    case 1: return row % 2 === 0;
    case 2: return col % 3 === 0;
    case 3: return (row + col) % 3 === 0;
    case 4: return (Math.floor(row / 2) + Math.floor(col / 3)) % 2 === 0;
    case 5: return ((row * col) % 2) + ((row * col) % 3) === 0;
    case 6: return ((((row * col) % 2) + ((row * col) % 3)) % 2) === 0;
    case 7: return ((((row + col) % 2) + ((row * col) % 3)) % 2) === 0;
    default: return false;
  }
}

function buildBaseFunctionMatrix(spec: VersionSpecM): {
  size: number;
  modules: Uint8Array;
  isFunction: Uint8Array;
} {
  const size = 17 + spec.version * 4;
  const modules = new Uint8Array(size * size);
  const isFunction = new Uint8Array(size * size);

  const setFunc = (r: number, c: number, dark: boolean) => {
    if (r < 0 || c < 0 || r >= size || c >= size) return;
    const idx = r * size + c;
    modules[idx] = dark ? 1 : 0;
    isFunction[idx] = 1;
  };

  // 1. Finder patterns (7×7) + 1-module white separators
  const drawFinder = (top: number, left: number) => {
    for (let dy = -1; dy <= 7; dy++) {
      for (let dx = -1; dx <= 7; dx++) {
        const r = top + dy;
        const c = left + dx;
        if (r < 0 || c < 0 || r >= size || c >= size) continue;
        const inOuter = dy >= 0 && dy <= 6 && dx >= 0 && dx <= 6;
        const border = dy === 0 || dy === 6 || dx === 0 || dx === 6;
        const core = dy >= 2 && dy <= 4 && dx >= 2 && dx <= 4;
        setFunc(r, c, inOuter && (border || core));
      }
    }
  };
  drawFinder(0, 0);
  drawFinder(0, size - 7);
  drawFinder(size - 7, 0);

  // 2. Alignment patterns (5×5), skipping the 3 finder corners
  const centers = spec.alignmentCenters;
  for (let i = 0; i < centers.length; i++) {
    for (let j = 0; j < centers.length; j++) {
      const isTopLeft = i === 0 && j === 0;
      const isTopRight = i === 0 && j === centers.length - 1;
      const isBottomLeft = i === centers.length - 1 && j === 0;
      if (isTopLeft || isTopRight || isBottomLeft) continue;
      const cr = centers[i];
      const cc = centers[j];
      for (let dy = -2; dy <= 2; dy++) {
        for (let dx = -2; dx <= 2; dx++) {
          const dist = Math.max(Math.abs(dy), Math.abs(dx));
          setFunc(cr + dy, cc + dx, dist !== 1);
        }
      }
    }
  }

  // 3. Timing patterns on row 6 and col 6 (only where not already set by finder/alignment)
  for (let i = 8; i < size - 8; i++) {
    if (!isFunction[6 * size + i]) setFunc(6, i, i % 2 === 0);
    if (!isFunction[i * size + 6]) setFunc(i, 6, i % 2 === 0);
  }

  // 4. Reserve format information modules + dark module (4*V + 9, 8)
  for (let i = 0; i <= 8; i++) {
    if (i !== 6) {
      setFunc(8, i, false);
      setFunc(i, 8, false);
    }
  }
  for (let i = 0; i < 8; i++) {
    setFunc(8, size - 1 - i, false);
  }
  for (let i = 0; i < 7; i++) {
    setFunc(size - 1 - i, 8, false);
  }
  setFunc(4 * spec.version + 9, 8, true);

  // 5. Version information blocks (3×6 & 6×3) for V7–V10
  if (spec.version >= 7) {
    const vbits = computeVersionBits(spec.version);
    for (let i = 0; i < 18; i++) {
      const bit = ((vbits >>> i) & 1) === 1;
      const row = Math.floor(i / 3);
      const col = size - 11 + (i % 3);
      setFunc(row, col, bit);
      setFunc(col, row, bit);
    }
  }

  return { size, modules, isFunction };
}

function writeFormatInfo(modules: Uint8Array, size: number, formatBits: number): void {
  // Bit 14 = MSB, bit 0 = LSB
  const bitAt = (i: number) => ((formatBits >>> i) & 1);
  // Copy 1 (top-left): horizontal row 8 cols 0..5, 7, 8 -> bits 14..7; vertical col 8 rows 7, 5..0 -> bits 6..0
  const tlHorizontal = [0, 1, 2, 3, 4, 5, 7, 8];
  for (let i = 0; i < 8; i++) {
    modules[8 * size + tlHorizontal[i]] = bitAt(14 - i);
  }
  const tlVertical = [7, 5, 4, 3, 2, 1, 0];
  for (let i = 0; i < 7; i++) {
    modules[tlVertical[i] * size + 8] = bitAt(6 - i);
  }
  // Copy 2: bottom-left vertical col 8 rows size-1..size-7 -> bits 14..8; top-right horizontal row 8 cols size-8..size-1 -> bits 7..0
  for (let i = 0; i < 7; i++) {
    modules[(size - 1 - i) * size + 8] = bitAt(14 - i);
  }
  for (let i = 0; i < 8; i++) {
    modules[8 * size + (size - 8 + i)] = bitAt(7 - i);
  }
}

function placeDataCodewords(
  modules: Uint8Array,
  isFunction: Uint8Array,
  size: number,
  codewords: Uint8Array
): void {
  let bitIdx = 0;
  const totalBits = codewords.length * 8;
  let upward = true;

  for (let right = size - 1; right >= 1; right -= 2) {
    if (right === 6) right = 5; // Skip vertical timing column
    for (let step = 0; step < size; step++) {
      const row = upward ? size - 1 - step : step;
      for (let dx = 0; dx < 2; dx++) {
        const col = right - dx;
        const idx = row * size + col;
        if (isFunction[idx]) continue;
        let bit = 0;
        if (bitIdx < totalBits) {
          bit = (codewords[bitIdx >>> 3] >>> (7 - (bitIdx & 7))) & 1;
          bitIdx++;
        }
        modules[idx] = bit;
      }
    }
    upward = !upward;
  }
}

function evaluatePenalty(modules: Uint8Array, size: number): number {
  let penalty = 0;

  // Rule 1: Runs of >= 5 same-colored modules in rows and columns
  for (let r = 0; r < size; r++) {
    let runColor = modules[r * size];
    let runLen = 1;
    for (let c = 1; c < size; c++) {
      const v = modules[r * size + c];
      if (v === runColor) {
        runLen++;
      } else {
        if (runLen >= 5) penalty += 3 + (runLen - 5);
        runColor = v;
        runLen = 1;
      }
    }
    if (runLen >= 5) penalty += 3 + (runLen - 5);
  }
  for (let c = 0; c < size; c++) {
    let runColor = modules[c];
    let runLen = 1;
    for (let r = 1; r < size; r++) {
      const v = modules[r * size + c];
      if (v === runColor) {
        runLen++;
      } else {
        if (runLen >= 5) penalty += 3 + (runLen - 5);
        runColor = v;
        runLen = 1;
      }
    }
    if (runLen >= 5) penalty += 3 + (runLen - 5);
  }

  // Rule 2: 2×2 blocks of same-colored modules
  for (let r = 0; r < size - 1; r++) {
    for (let c = 0; c < size - 1; c++) {
      const v = modules[r * size + c];
      if (
        v === modules[r * size + c + 1] &&
        v === modules[(r + 1) * size + c] &&
        v === modules[(r + 1) * size + c + 1]
      ) {
        penalty += 3;
      }
    }
  }

  // Rule 3: Finder-like 1:1:3:1:1 patterns preceded or followed by 4 light modules
  const isPatternA = (get: (i: number) => number, start: number) =>
    get(start) === 1 &&
    get(start + 1) === 0 &&
    get(start + 2) === 1 &&
    get(start + 3) === 1 &&
    get(start + 4) === 1 &&
    get(start + 5) === 0 &&
    get(start + 6) === 1 &&
    get(start + 7) === 0 &&
    get(start + 8) === 0 &&
    get(start + 9) === 0 &&
    get(start + 10) === 0;
  const isPatternB = (get: (i: number) => number, start: number) =>
    get(start) === 0 &&
    get(start + 1) === 0 &&
    get(start + 2) === 0 &&
    get(start + 3) === 0 &&
    get(start + 4) === 1 &&
    get(start + 5) === 0 &&
    get(start + 6) === 1 &&
    get(start + 7) === 1 &&
    get(start + 8) === 1 &&
    get(start + 9) === 0 &&
    get(start + 10) === 1;

  for (let r = 0; r < size; r++) {
    const rowGet = (c: number) => modules[r * size + c];
    for (let c = 0; c <= size - 11; c++) {
      if (isPatternA(rowGet, c) || isPatternB(rowGet, c)) penalty += 40;
    }
  }
  for (let c = 0; c < size; c++) {
    const colGet = (r: number) => modules[r * size + c];
    for (let r = 0; r <= size - 11; r++) {
      if (isPatternA(colGet, r) || isPatternB(colGet, r)) penalty += 40;
    }
  }

  // Rule 4: Dark/light balance deviation from 50%
  let dark = 0;
  for (let i = 0; i < modules.length; i++) dark += modules[i];
  const total = size * size;
  const k = Math.floor(Math.abs(dark * 20 - total * 10) / total);
  penalty += k * 10;

  return penalty;
}

/** Encodes a UTF-8 string into a standard ISO/IEC 18004 Byte-mode QR matrix (V1–V10, EC Level M). */
export function encodeQrCode(payload: string): QrMatrix {
  const bytes = encodeUtf8(payload);
  const spec = selectVersionM(bytes.length);
  const data = buildDataCodewords(bytes, spec);
  const finalCodewords = interleaveBlocks(data, spec);
  const { size, modules: base, isFunction } = buildBaseFunctionMatrix(spec);
  placeDataCodewords(base, isFunction, size, finalCodewords);

  let bestMask = 0;
  let bestScore = Infinity;
  let bestModules = base;

  for (let mask = 0; mask < 8; mask++) {
    const candidate = new Uint8Array(base);
    for (let r = 0; r < size; r++) {
      for (let c = 0; c < size; c++) {
        const idx = r * size + c;
        if (!isFunction[idx] && maskBit(mask, r, c)) {
          candidate[idx] ^= 1;
        }
      }
    }
    writeFormatInfo(candidate, size, computeFormatBitsM(mask));
    const score = evaluatePenalty(candidate, size);
    if (score < bestScore) {
      bestScore = score;
      bestMask = mask;
      bestModules = candidate;
    }
  }

  return {
    version: spec.version,
    size,
    mask: bestMask,
    modules: bestModules,
    get(row: number, col: number): boolean {
      return bestModules[row * size + col] === 1;
    },
  };
}

/** Renders an ISO/IEC 18004 QR Code onto a Canvas with a mandatory 4-module Quiet Zone. */
export function renderQrToCanvas(
  canvas: HTMLCanvasElement,
  payload: string,
  targetPixels = 200
): QrMatrix {
  const qr = encodeQrCode(payload);
  const quietZone = 4;
  const totalModules = qr.size + quietZone * 2;
  const scale = Math.max(2, Math.floor(targetPixels / totalModules));
  canvas.width = totalModules * scale;
  canvas.height = totalModules * scale;

  const ctx = canvas.getContext('2d');
  if (!ctx) return qr;

  ctx.fillStyle = '#ffffff';
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.fillStyle = '#111827';

  for (let r = 0; r < qr.size; r++) {
    for (let c = 0; c < qr.size; c++) {
      if (qr.get(r, c)) {
        ctx.fillRect((c + quietZone) * scale, (r + quietZone) * scale, scale, scale);
      }
    }
  }
  return qr;
}
