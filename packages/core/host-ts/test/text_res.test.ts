import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  NV_RES_TEXT_MAX_BYTES,
  NV_TEXT_RES_KIND,
  TypographyTable,
  decodeTextRes,
  decodeTextResBytes,
  encodeTextRes,
} from '../src/index.ts';

test('TextRes round-trip, zero-copy view, and strict validation', () => {
  assert.ok(NV_TEXT_RES_KIND.equals(TypographyTable.resourceKinds.listMarker));
  for (const s of ['', 'a', 'ab', 'abc', 'abcd', 'JetBrains Mono, monospace', '日本語🚀']) {
    const enc = encodeTextRes(s);
    assert.ok(enc !== null && (enc.byteLength & 3) === 0);
    const slice = decodeTextResBytes(enc);
    assert.ok(slice !== null && slice.buffer === enc.buffer && slice.byteOffset === enc.byteOffset + 4);
    assert.equal(decodeTextRes(enc), s);
  }
  assert.equal(decodeTextRes(new Uint8Array(0)), null);
  assert.equal(decodeTextRes(new Uint8Array([1, 0, 0, 0, 0x61])), null);
  assert.equal(decodeTextRes(new Uint8Array([8, 0, 0, 0, 0x61, 0x62, 0x63, 0x64])), null);
  assert.equal(decodeTextRes(new Uint8Array([0, 0, 0, 0, 0, 0, 0, 0])), null);
  assert.equal(decodeTextRes(new Uint8Array([1, 0, 0, 0, 0x61, 0xff, 0, 0])), null);
  assert.equal(decodeTextRes(new Uint8Array([1, 0, 0, 0, 0x80, 0, 0, 0])), null);
  assert.equal(decodeTextRes(new Uint8Array([2, 0, 0, 0, 0xc0, 0xaf, 0, 0])), null);
  const huge = new Uint8Array(4 + NV_RES_TEXT_MAX_BYTES + 4);
  new DataView(huge.buffer).setUint32(0, NV_RES_TEXT_MAX_BYTES + 1, true);
  assert.equal(decodeTextRes(huge), null);
});
