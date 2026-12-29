import { describe, expect, it } from 'vitest';
import {
  computeFormatBitsM,
  computeVersionBits,
  encodeQrCode,
  renderQrToCanvas,
} from './qr-encode';

describe('ISO/IEC 18004 Byte-mode QR Code encoder (V1–V10, EC Level M)', () => {
  it('matches official ISO/IEC 18004 BCH(15,5) format bits for EC Level M and BCH(18,6) version bits', () => {
    // Official ISO/IEC 18004 Table C.1 Format Information strings for EC Level M (00), masks 0..7
    const expectedFormatM = [
      0x5412, 0x5125, 0x5e7c, 0x5b4b, 0x45f9, 0x40ce, 0x4f97, 0x4aa0,
    ];
    for (let mask = 0; mask < 8; mask++) {
      expect(computeFormatBitsM(mask)).toBe(expectedFormatM[mask]);
    }

    // Official ISO/IEC 18004 Annex D Version Information bitstreams for V7–V10
    expect(computeVersionBits(7)).toBe(0x07c94);
    expect(computeVersionBits(8)).toBe(0x085bc);
    expect(computeVersionBits(9)).toBe(0x09a99);
    expect(computeVersionBits(10)).toBe(0x0a4d3);
  });

  it('produces valid finder, separator, timing, dark module, and symmetric format bits across payloads', () => {
    const payloads = [
      'HELLO',
      'X-HM://0023ISYWY1234',
      'https://auth.example.com/oauth2/authorize?client_id=mijia-desktop&scope=read+write&state=xyz789',
      '米家桌面端插件配对二维码-UTF8-测试',
      `https://pairing.example.org/connect?token=${'a'.repeat(145)}`,
    ];

    for (const text of payloads) {
      const qr = encodeQrCode(text);
      const { size, version, mask } = qr;
      expect(size).toBe(17 + version * 4);
      expect(version).toBeGreaterThanOrEqual(1);
      expect(version).toBeLessThanOrEqual(10);

      // Deterministic output
      const qr2 = encodeQrCode(text);
      expect(qr2.mask).toBe(mask);
      expect(Array.from(qr2.modules)).toEqual(Array.from(qr.modules));

      // 3 Finder Patterns (7×7)
      const checkFinder = (top: number, left: number) => {
        for (let dy = 0; dy < 7; dy++) {
          for (let dx = 0; dx < 7; dx++) {
            const border = dy === 0 || dy === 6 || dx === 0 || dx === 6;
            const core = dy >= 2 && dy <= 4 && dx >= 2 && dx <= 4;
            expect(qr.get(top + dy, left + dx)).toBe(border || core);
          }
        }
      };
      checkFinder(0, 0);
      checkFinder(0, size - 7);
      checkFinder(size - 7, 0);

      // 1-module white separators around top-left finder
      for (let i = 0; i < 8; i++) {
        expect(qr.get(7, i)).toBe(false);
        expect(qr.get(i, 7)).toBe(false);
      }

      // Timing patterns (row 6 and col 6, alternating starting dark at index 8)
      for (let i = 8; i < size - 8; i++) {
        expect(qr.get(6, i)).toBe(i % 2 === 0);
        expect(qr.get(i, 6)).toBe(i % 2 === 0);
      }

      // Mandatory dark module at (4*version + 9, 8)
      expect(qr.get(4 * version + 9, 8)).toBe(true);

      // Both Format Information copies match expected BCH(15,5) bits
      const fmt = computeFormatBitsM(mask);
      const tlH = [0, 1, 2, 3, 4, 5, 7, 8];
      for (let i = 0; i < 8; i++) {
        expect(qr.get(8, tlH[i])).toBe(((fmt >>> (14 - i)) & 1) === 1);
      }
      const tlV = [7, 5, 4, 3, 2, 1, 0];
      for (let i = 0; i < 7; i++) {
        expect(qr.get(tlV[i], 8)).toBe(((fmt >>> (6 - i)) & 1) === 1);
      }
      for (let i = 0; i < 7; i++) {
        expect(qr.get(size - 1 - i, 8)).toBe(((fmt >>> (14 - i)) & 1) === 1);
      }
      for (let i = 0; i < 8; i++) {
        expect(qr.get(8, size - 8 + i)).toBe(((fmt >>> (7 - i)) & 1) === 1);
      }

      // V7+ Version Information symmetry across top-right & bottom-left blocks
      if (version >= 7) {
        const vbits = computeVersionBits(version);
        for (let i = 0; i < 18; i++) {
          const expectedBit = ((vbits >>> i) & 1) === 1;
          const row = Math.floor(i / 3);
          const col = size - 11 + (i % 3);
          expect(qr.get(row, col)).toBe(expectedBit);
          expect(qr.get(col, row)).toBe(expectedBit);
        }
      }
    }
  });

  it('renders a mandatory 4-module Quiet Zone on canvas and rejects payloads above V10-M capacity', () => {
    const rects: Array<{ fillStyle: string; x: number; y: number; w: number; h: number }> = [];
    const ctx = {
      fillStyle: '',
      fillRect(x: number, y: number, w: number, h: number) {
        rects.push({ fillStyle: this.fillStyle, x, y, w, h });
      },
    };
    const fakeCanvas = {
      width: 0,
      height: 0,
      getContext: () => ctx,
    } as unknown as HTMLCanvasElement;

    const qr = renderQrToCanvas(fakeCanvas, 'X-HM://0023ISYWY1234', 200);
    const totalModules = qr.size + 8; // 4-module quiet zone on each side
    const scale = Math.max(2, Math.floor(200 / totalModules));
    expect(fakeCanvas.width).toBe(totalModules * scale);
    expect(fakeCanvas.height).toBe(totalModules * scale);

    // Background fill is white, every dark module stays strictly inside the 4-module quiet zone margin
    expect(rects[0]).toEqual({
      fillStyle: '#ffffff',
      x: 0,
      y: 0,
      w: fakeCanvas.width,
      h: fakeCanvas.height,
    });
    const darkRects = rects.slice(1);
    expect(darkRects.length).toBeGreaterThan(50);
    const minCoord = 4 * scale;
    const maxCoord = (qr.size + 4) * scale;
    for (const r of darkRects) {
      expect(r.x).toBeGreaterThanOrEqual(minCoord);
      expect(r.y).toBeGreaterThanOrEqual(minCoord);
      expect(r.x + r.w).toBeLessThanOrEqual(maxCoord);
      expect(r.y + r.h).toBeLessThanOrEqual(maxCoord);
    }

    // Payload exceeding Version 10-M byte capacity (213 bytes) throws cleanly
    expect(() => encodeQrCode('x'.repeat(214))).toThrow(/exceeds Version 10-M/);
  });
});
