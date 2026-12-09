import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  BinReader,
  BinTag,
  BinWriter,
  Key64,
  decodeJsValue,
  readJsValue,
  writeJsValue,
} from '../src/codecs.ts';

test('codecs subpath exports full web-pkg runtime without generated ABI files', () => {
  assert.equal(typeof BinReader, 'function');
  assert.equal(typeof BinWriter, 'function');
  assert.equal(typeof Key64.fromSafeInteger, 'function');
  assert.equal(typeof decodeJsValue, 'function');
  assert.equal(typeof readJsValue, 'function');
  assert.equal(typeof writeJsValue, 'function');
  assert.equal(typeof BinTag.Map, 'number');

  const w = new BinWriter();
  const m = w.beginMap(4);
  w.writeMapKey('title');
  w.writeStr('Primary Embed Card');
  w.writeMapKey('count');
  w.writeI64Bits(Key64.fromSafeInteger(3));
  w.writeMapKey('tags');
  const arr = w.beginArray(2);
  w.writeStr('rust');
  w.writeStr('wasm');
  w.end(arr);
  w.writeMapKey('badge');
  writeJsValue(w, { label: 'LIVE', highlighted: true });
  w.end(m);

  const bytes = w.toBytes();
  const decoded = decodeJsValue(bytes);
  assert.deepEqual(decoded, {
    title: 'Primary Embed Card',
    count: 3,
    tags: ['rust', 'wasm'],
    badge: { label: 'LIVE', highlighted: true },
  });

  const r = new BinReader(bytes);
  assert.equal(r.peekTag(), BinTag.Map);
  assert.deepEqual(readJsValue(r), decoded);
  r.requireEnd();
});

test('utf8ByteLen matches TextEncoder across ASCII, BMP, surrogate pairs, and lone surrogates', async () => {
  const { utf8ByteLen } = await import('../src/codec/utf8.ts');
  const enc = new TextEncoder();
  for (const s of ['', 'hello', 'café', '日本語', '😀🚀', 'a\uD800b', 'a\uDC00b', '\uD83D\uDE00\uD83D']) {
    assert.equal(utf8ByteLen(s), enc.encode(s).byteLength, `mismatch for ${JSON.stringify(s)}`);
  }
});
