import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  NV_BORDER_DOUBLE_MIN_WIDTH,
  NV_BOX_BORDERS_DASH_ALIGN_SHIFT,
  NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS,
  NV_BOX_BORDERS_FLAG_LOGICAL_INLINE,
  NV_BOX_BORDERS_FLAG_RING_COLOR,
  NV_BOX_BORDERS_FLAG_RING_INSET,
  NV_BOX_BORDERS_FLAG_RING_INSET_SET,
  NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR,
  NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH,
  NV_BOX_BORDERS_FLAG_RING_WIDTH,
  NV_BOX_BORDERS_SIDE_COLOR_SHIFT,
  NV_BOX_BORDERS_SIDE_STYLE_SHIFT,
  NV_BOX_BORDERS_SIDE_WIDTH_SHIFT,
  NV_BOX_BORDERS_STYLE_BITS_SHIFT,
  NV_DASH_ALIGN_EVEN,
  NV_DASH_ALIGN_RAW,
  NV_SEMANTIC_COLOR_COUNT,
  NV_STROKE_CAP_BUTT,
  NV_STROKE_CAP_ROUND,
  NV_STROKE_CAP_SQUARE,
  NvBorderStyle,
  NvCornerCurve,
  NvCornerShapeKind,
  decodeBoxBorders,
  resolveBoxBorders,
  resolveDashPattern,
  rrectPerimeter,
  uniformWidth,
} from '../src/index.ts';

function packWords(ws: number[]): Uint8Array {
  const out = new Uint8Array(ws.length * 4);
  const dv = new DataView(out.buffer);
  for (let i = 0; i < ws.length; i++) dv.setUint32(i * 4, ws[i]! >>> 0, true);
  return out;
}

function fbits(v: number): number {
  const buf = new ArrayBuffer(4);
  const dv = new DataView(buf);
  dv.setFloat32(0, v, true);
  return dv.getUint32(0, true);
}

test('BoxBorders decodes per-side logical borders, RTL swap, decoupled ring, and rejects malformed payloads', () => {
  const flags =
    ((0x0b << NV_BOX_BORDERS_SIDE_WIDTH_SHIFT) |
      (0x0d << NV_BOX_BORDERS_SIDE_COLOR_SHIFT) |
      (0x0e << NV_BOX_BORDERS_SIDE_STYLE_SHIFT) |
      NV_BOX_BORDERS_FLAG_LOGICAL_INLINE |
      (NvBorderStyle.NONE << (NV_BOX_BORDERS_STYLE_BITS_SHIFT + 3)) |
      (NvBorderStyle.DASHED << (NV_BOX_BORDERS_STYLE_BITS_SHIFT + 6)) |
      (NvBorderStyle.DOTTED << (NV_BOX_BORDERS_STYLE_BITS_SHIFT + 9))) >>>
    0;
  const dec = decodeBoxBorders(
    packWords([
      flags,
      fbits(2), fbits(3), 0, fbits(6),
      0xff0000ff, 0, 0xff00ff00, 0xffff0000,
    ]),
  );
  assert.ok(dec !== null);
  const ltr = resolveBoxBorders(1, 0xffffffff, NvBorderStyle.SOLID, dec, false);
  assert.equal(ltr.sides[0].width, 2);
  assert.equal(ltr.sides[1].width, 0);
  assert.equal(ltr.sides[1].style, NvBorderStyle.NONE);
  assert.equal(ltr.sides[2].width, 1);
  assert.equal(ltr.sides[2].style, NvBorderStyle.DASHED);
  assert.equal(ltr.sides[3].width, 6);
  assert.equal(ltr.sides[3].style, NvBorderStyle.DOTTED);

  const rtl = resolveBoxBorders(1, 0xffffffff, NvBorderStyle.SOLID, dec, true);
  assert.equal(rtl.sides[1].width, 6);
  assert.equal(rtl.sides[1].style, NvBorderStyle.DOTTED);
  assert.equal(rtl.sides[3].width, 0);

  const rFlags =
    (NV_BOX_BORDERS_FLAG_RING_WIDTH |
      NV_BOX_BORDERS_FLAG_RING_COLOR |
      NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH |
      NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR |
      NV_BOX_BORDERS_FLAG_RING_INSET_SET |
      NV_BOX_BORDERS_FLAG_RING_INSET |
      NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS) >>>
    0;
  const ringDec = decodeBoxBorders(
    packWords([rFlags, fbits(3), 0xff3b82f6, fbits(2), 0xffffffff, 0x007f007f, 0x007f007f, 0x00010000]),
  );
  assert.ok(ringDec !== null);
  const rRes = resolveBoxBorders(0, 0, NvBorderStyle.SOLID, ringDec, false);
  assert.ok(rRes.ring !== null);
  assert.equal(rRes.ring.width, 3);
  assert.equal(rRes.ring.color, 0xff3b82f6);
  assert.equal(rRes.ring.offsetWidth, 2);
  assert.equal(rRes.ring.offsetColor, 0xffffffff);
  assert.equal(rRes.ring.inset, true);

  assert.equal(decodeBoxBorders(new Uint8Array(0)), null);
  assert.equal(decodeBoxBorders(new Uint8Array(5)), null);
  assert.equal(decodeBoxBorders(packWords([0])), null);
  assert.equal(decodeBoxBorders(packWords([NV_BOX_BORDERS_FLAG_RING_WIDTH | NV_BOX_BORDERS_FLAG_RING_INSET, fbits(2), 0, 0, 0])), null);
  assert.equal(decodeBoxBorders(packWords([NV_BOX_BORDERS_FLAG_RING_WIDTH | NV_BOX_BORDERS_FLAG_LOGICAL_INLINE, fbits(2), 0, 0, 0])), null);
  assert.equal(decodeBoxBorders(packWords([(1 << NV_BOX_BORDERS_SIDE_STYLE_SHIFT) | (5 << NV_BOX_BORDERS_STYLE_BITS_SHIFT), 0, 0, 0, 0, 0, 0, 0, 0])), null);
  assert.equal(decodeBoxBorders(packWords([NV_BOX_BORDERS_FLAG_RING_WIDTH, fbits(Number.NaN), 0, 0, 0])), null);
  assert.equal(decodeBoxBorders(packWords([NV_BOX_BORDERS_FLAG_RING_WIDTH, fbits(-1), 0, 0, 0])), null);
  assert.equal(decodeBoxBorders(packWords([NV_BOX_BORDERS_FLAG_RING_WIDTH, 0x80000000, 0, 0, 0])), null);
  assert.equal(decodeBoxBorders(packWords([NV_BOX_BORDERS_FLAG_RING_WIDTH, fbits(2), 0, 0, 0, 0])), null);
  assert.equal(decodeBoxBorders(packWords([NV_BOX_BORDERS_FLAG_RING_WIDTH | NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS, fbits(2), 0, 0, 0, 0x007f007f, 0x007f007f, 0x007f007f])), null);
  assert.equal(decodeBoxBorders(packWords([NV_BOX_BORDERS_FLAG_RING_WIDTH | NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS, fbits(2), 0, 0, 0, 0x007f007f, 0x007f007f, 0x007f0000])), null);
  assert.equal(decodeBoxBorders(packWords([NV_BOX_BORDERS_FLAG_RING_WIDTH | NV_BOX_BORDERS_FLAG_RING_COLOR | NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS, fbits(2), 0xff3b82f6, 0, 0, 0x007f007f, 0x007f007f, 0x007f0000 | NV_SEMANTIC_COLOR_COUNT])), null);
  assert.equal(decodeBoxBorders(packWords([NV_BOX_BORDERS_FLAG_RING_WIDTH | NV_BOX_BORDERS_FLAG_RING_COLOR | NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS, fbits(2), 0xff3b82f6, 0, 0, 0x007f007f, 0x007f007f, 0x007f8002])), null);
  assert.ok(decodeBoxBorders(packWords([NV_BOX_BORDERS_FLAG_RING_WIDTH | NV_BOX_BORDERS_FLAG_RING_COLOR | NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS, fbits(2), 0xff3b82f6, 0, 0, 0x007f007f, 0x007f007f, 0x007f8082])) !== null);
  assert.equal(NvCornerShapeKind.SQUIRCLE, 1);
  assert.ok(Math.abs(NV_BORDER_DOUBLE_MIN_WIDTH - 1.5) < 1e-6);
});

test('BoxBorders decodes trailing DashPattern, resolves cap compensation/even wrap, and computes rrectPerimeter', () => {
  const meta = NV_STROKE_CAP_ROUND | (NV_DASH_ALIGN_EVEN << NV_BOX_BORDERS_DASH_ALIGN_SHIFT);
  const dashOnly = decodeBoxBorders(packWords([0, fbits(12), fbits(6), meta]));
  assert.ok(dashOnly !== null && dashOnly.dash !== null);
  assert.equal(dashOnly.dash.on, 12);
  assert.equal(dashOnly.dash.off, 6);
  assert.equal(dashOnly.dash.cap, NV_STROKE_CAP_ROUND);
  assert.equal(dashOnly.dash.align, NV_DASH_ALIGN_EVEN);

  const resolved = resolveBoxBorders(2, 0xff112233, NvBorderStyle.DASHED, dashOnly, false);
  assert.deepEqual(resolved.dash, dashOnly.dash);

  // Strict validation rejects malformed dash sections.
  assert.equal(decodeBoxBorders(packWords([0, 0x80000000, fbits(4), 0])), null);
  assert.equal(decodeBoxBorders(packWords([0, fbits(4), 0x80000000, 0])), null);
  assert.equal(decodeBoxBorders(packWords([0, fbits(Number.NaN), fbits(4), 0])), null);
  assert.equal(decodeBoxBorders(packWords([0, fbits(-1), fbits(4), 0])), null);
  assert.equal(decodeBoxBorders(packWords([0, fbits(0), fbits(0), 0])), null);
  assert.equal(decodeBoxBorders(packWords([0, fbits(4), fbits(4), 0x8])), null);
  assert.equal(decodeBoxBorders(packWords([0, fbits(4), fbits(4), 3])), null);

  // resolveDashPattern parity: round/square cap compensation & even alignment.
  assert.equal(resolveDashPattern(NvBorderStyle.SOLID, 2, 400, null), null);
  assert.equal(resolveDashPattern(NvBorderStyle.DASHED, 0, 400, null), null);
  const defDash = resolveDashPattern(NvBorderStyle.DASHED, 2, 400, null);
  assert.deepEqual(defDash, { on: 6, off: 4, cap: NV_STROKE_CAP_BUTT });
  const roundDash = resolveDashPattern(NvBorderStyle.DASHED, 3, 500, {
    on: 10, off: 6, cap: NV_STROKE_CAP_ROUND, align: NV_DASH_ALIGN_RAW,
  });
  assert.ok(roundDash !== null);
  assert.ok(Math.abs(roundDash.on - 7) < 1e-5 && Math.abs(roundDash.off - 9) < 1e-5);
  assert.ok(Math.abs(roundDash.on + roundDash.off - 16) < 1e-5);
  const sqDash = resolveDashPattern(NvBorderStyle.DASHED, 4, 200, {
    on: 1.5, off: 6.5, cap: NV_STROKE_CAP_SQUARE, align: NV_DASH_ALIGN_RAW,
  });
  assert.ok(sqDash !== null && sqDash.on === 0 && Math.abs(sqDash.off - 8) < 1e-5);
  const perim = 317.5;
  const evenDash = resolveDashPattern(NvBorderStyle.DASHED, 2, perim, {
    on: 12, off: 6, cap: NV_STROKE_CAP_ROUND, align: NV_DASH_ALIGN_EVEN,
  });
  assert.ok(evenDash !== null);
  const period = evenDash.on + evenDash.off;
  assert.ok(Math.abs(Math.round(perim / period) * period - perim) < 1e-3);
  assert.equal(
    resolveDashPattern(NvBorderStyle.DASHED, 2, 200, { on: 8, off: 0, cap: NV_STROKE_CAP_BUTT, align: NV_DASH_ALIGN_RAW }),
    null,
  );

  // rrectPerimeter: sharp, circle, continuous.
  assert.ok(Math.abs(rrectPerimeter(100, 50, 0, NvCornerCurve.CIRCULAR) - 300) < 1e-4);
  assert.ok(Math.abs(rrectPerimeter(100, 100, 50, NvCornerCurve.CIRCULAR) - 2 * Math.PI * 50) < 1e-3);
  const cont = rrectPerimeter(120, 80, 16, NvCornerCurve.CONTINUOUS);
  const circ = rrectPerimeter(120, 80, 16, NvCornerCurve.CIRCULAR);
  assert.ok(cont > circ - 5 && cont < 400);
  assert.equal(rrectPerimeter(0, 50, 10, NvCornerCurve.CONTINUOUS), 0);

  // uniformWidth parity: uniform solid, transparent solid, NONE -> 0, non-uniform -> min, mixed NONE -> 0.
  assert.equal(uniformWidth(resolved), 2);
  const transparent = resolveBoxBorders(4, 0, NvBorderStyle.SOLID, null, false);
  assert.equal(uniformWidth(transparent), 4);
  const noneStyle = resolveBoxBorders(4, 0xffffffff, NvBorderStyle.NONE, null, false);
  assert.equal(uniformWidth(noneStyle), 0);
  assert.equal(
    uniformWidth({
      sides: [
        { width: 6, color: 0xff0000ff, style: NvBorderStyle.SOLID },
        { width: 2, color: 0, style: NvBorderStyle.SOLID },
        { width: 4, color: 0xff00ff00, style: NvBorderStyle.DASHED },
        { width: 8, color: 0xffff0000, style: NvBorderStyle.DOTTED },
      ],
      ring: null,
      dash: null,
    }),
    2,
  );
  assert.equal(
    uniformWidth({
      sides: [
        { width: 6, color: 0xff0000ff, style: NvBorderStyle.SOLID },
        { width: 3, color: 0xffffffff, style: NvBorderStyle.NONE },
        { width: 4, color: 0xff00ff00, style: NvBorderStyle.SOLID },
        { width: 8, color: 0xffff0000, style: NvBorderStyle.SOLID },
      ],
      ring: null,
      dash: null,
    }),
    0,
  );
  assert.equal(
    uniformWidth({
      sides: [
        { width: Number.NaN, color: 0xffffffff, style: NvBorderStyle.SOLID },
        { width: 4, color: 0xffffffff, style: NvBorderStyle.SOLID },
        { width: 4, color: 0xffffffff, style: NvBorderStyle.SOLID },
        { width: 4, color: 0xffffffff, style: NvBorderStyle.SOLID },
      ],
      ring: null,
      dash: null,
    }),
    0,
  );
});
