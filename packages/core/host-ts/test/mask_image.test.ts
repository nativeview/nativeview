import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  NV_MASK_IMAGE_IMAGE_HDR_WORDS,
  NV_MASK_IMAGE_MODE_MASK,
  NV_MASK_IMAGE_MODE_SHIFT,
  NV_MASK_IMAGE_TAG_CONIC,
  NV_MASK_IMAGE_TAG_IMAGE,
  NV_MASK_IMAGE_TAG_LINEAR,
  NV_MASK_IMAGE_TAG_MASK,
  NV_MASK_IMAGE_TAG_RADIAL,
  NV_MASK_MODE_ALPHA,
  NV_MASK_MODE_LUMINANCE,
  NV_OVERRIDE_MIX_BLEND_MODE_MAX,
  decodeMaskImage,
  isValidBlendMode,
} from '../src/index.ts';

function fbits(v: number): number {
  const buf = new ArrayBuffer(4);
  const dv = new DataView(buf);
  dv.setFloat32(0, v, true);
  return dv.getUint32(0, true);
}

function hdr(tag: number, mode: number): number {
  return ((tag & NV_MASK_IMAGE_TAG_MASK) | ((mode << NV_MASK_IMAGE_MODE_SHIFT) & NV_MASK_IMAGE_MODE_MASK)) >>> 0;
}

function words(ws: number[]): Uint8Array {
  const out = new Uint8Array(ws.length * 4);
  const dv = new DataView(out.buffer);
  for (let i = 0; i < ws.length; i++) dv.setUint32(i * 4, ws[i]! >>> 0, true);
  return out;
}

function encodeImage(mode: number, uri: string, padByte = 0): Uint8Array {
  const utf8 = new TextEncoder().encode(uri);
  const uriWords = (utf8.byteLength + 3) >>> 2;
  const out = new Uint8Array((NV_MASK_IMAGE_IMAGE_HDR_WORDS + uriWords) * 4);
  out.fill(padByte);
  const dv = new DataView(out.buffer);
  dv.setUint32(0, hdr(NV_MASK_IMAGE_TAG_IMAGE, mode), true);
  dv.setUint32(4, utf8.byteLength, true);
  out.set(utf8, 8);
  return out;
}

test('MaskImage decodes linear, radial, conic, and image masks and rejects adversarial inputs', () => {
  const lin = decodeMaskImage(
    words([
      hdr(NV_MASK_IMAGE_TAG_LINEAR, NV_MASK_MODE_ALPHA),
      fbits(180),
      2,
      fbits(0.25),
      0xff000000,
      fbits(1),
      0,
    ]),
  );
  assert.ok(lin !== null);
  assert.equal(lin.tag, NV_MASK_IMAGE_TAG_LINEAR);
  assert.equal(lin.isLuminance, false);
  assert.equal(lin.stopCount, 2);
  assert.ok(Math.abs(lin.stopOffset(0) - 0.25) < 1e-6);
  assert.equal(lin.stopColor(0), 0xff000000);
  assert.equal(lin.stopColor(1), 0);

  const rad = decodeMaskImage(
    words([
      hdr(NV_MASK_IMAGE_TAG_RADIAL, NV_MASK_MODE_LUMINANCE),
      fbits(0.5),
      fbits(0.25),
      fbits(1.2),
      fbits(0.8),
      2,
      fbits(0),
      0xffffffff,
      fbits(1),
      0xff000000,
    ]),
  );
  assert.ok(rad !== null && rad.isLuminance);

  const con = decodeMaskImage(
    words([
      hdr(NV_MASK_IMAGE_TAG_CONIC, NV_MASK_MODE_ALPHA),
      fbits(-0.25),
      fbits(1.5),
      fbits(1.57),
      2,
      fbits(0),
      0xff000000,
      fbits(0.5),
      0,
    ]),
  );
  assert.ok(con !== null && con.tag === NV_MASK_IMAGE_TAG_CONIC);

  const img = decodeMaskImage(encodeImage(NV_MASK_MODE_LUMINANCE, 'data:image/svg+xml;base64,PHN2Zz4='));
  assert.ok(img !== null && img.isLuminance && img.uri === 'data:image/svg+xml;base64,PHN2Zz4=');

  assert.equal(isValidBlendMode(0), true);
  assert.equal(isValidBlendMode(NV_OVERRIDE_MIX_BLEND_MODE_MAX), true);
  assert.equal(isValidBlendMode(NV_OVERRIDE_MIX_BLEND_MODE_MAX + 1), false);
  assert.equal(isValidBlendMode(-1), false);

  // Adversarial rejections
  assert.equal(decodeMaskImage(new Uint8Array(0)), null);
  assert.equal(decodeMaskImage(new Uint8Array(5)), null);
  assert.equal(decodeMaskImage(words([0x00010000 | hdr(NV_MASK_IMAGE_TAG_LINEAR, 0), 0, 2, 0, 0, fbits(1), 0])), null);
  assert.equal(decodeMaskImage(words([hdr(NV_MASK_IMAGE_TAG_LINEAR, 2), 0, 2, 0, 0, fbits(1), 0])), null);
  assert.equal(decodeMaskImage(words([hdr(5, 0), 0, 2, 0, 0, fbits(1), 0])), null);
  assert.equal(decodeMaskImage(words([hdr(NV_MASK_IMAGE_TAG_LINEAR, 0), fbits(Number.NaN), 2, 0, 0, fbits(1), 0])), null);
  assert.equal(decodeMaskImage(words([hdr(NV_MASK_IMAGE_TAG_RADIAL, 0), fbits(0.5), fbits(0.5), fbits(-0.1), fbits(1), 2, 0, 0, fbits(1), 0])), null);
  assert.equal(decodeMaskImage(words([hdr(NV_MASK_IMAGE_TAG_LINEAR, 0), 0, 1, 0, 0])), null);
  assert.equal(decodeMaskImage(words([hdr(NV_MASK_IMAGE_TAG_LINEAR, 0), 0, 4097])), null);
  assert.equal(decodeMaskImage(words([hdr(NV_MASK_IMAGE_TAG_LINEAR, 0), 0, 2, fbits(0.7), 0, fbits(0.3), 0])), null);
  assert.equal(decodeMaskImage(words([hdr(NV_MASK_IMAGE_TAG_LINEAR, 0), 0, 2, 0, 0, fbits(1), 0, 0])), null);
  assert.equal(decodeMaskImage(encodeImage(0, 'abc', 0xff)), null);
  const badUtf8 = encodeImage(0, 'abcd');
  badUtf8[8] = 0xff;
  assert.equal(decodeMaskImage(badUtf8), null);
  assert.equal(decodeMaskImage(encodeImage(0, '/a)b.svg')), null);
  assert.equal(decodeMaskImage(encodeImage(0, '  JaVaScRiPt:alert(1)')), null);
  assert.equal(decodeMaskImage(encodeImage(0, '</style>')), null);
  assert.equal(decodeMaskImage(encodeImage(0, '\uFEFFjavascript:alert(1)')), null);
  assert.equal(decodeMaskImage(encodeImage(0, '  \uFEFF/mask.png')), null);
  assert.equal(decodeMaskImage(encodeImage(0, '\u00A0javascript:alert(1)')), null);
  assert.equal(decodeMaskImage(encodeImage(0, '   ')), null);
  assert.equal(decodeMaskImage(encodeImage(0, 'data:text/html,<script>alert(1)</script>')), null);
  assert.equal(decodeMaskImage(encodeImage(0, '  DATA: text/html;base64,PHNjcmlwdD4=')), null);
  assert.equal(decodeMaskImage(encodeImage(0, 'data:application/xhtml+xml,<svg/>')), null);
});
