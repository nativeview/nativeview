import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  NV_BORDER_DOUBLE_MIN_WIDTH,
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
  NV_SEMANTIC_COLOR_COUNT,
  NvBorderStyle,
  NvCornerShapeKind,
  decodeBoxBorders,
  resolveBoxBorders,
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
