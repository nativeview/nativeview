import assert from 'node:assert/strict';
import { test } from 'node:test';

import { WireReader, WireWriter } from '../src/index.ts';
import { DirectWasmHost } from '../src/index.ts';

const REPLY_PTR = 4096;

function hostWithReply(body: Uint8Array, memory: WebAssembly.Memory): { host: DirectWasmHost; len: number } {
  const w = new WireWriter(64);
  w.putBytes(body);
  w.putStr('text/plain');
  const reply = w.toBytes();
  new Uint8Array(memory.buffer).set(reply, REPLY_PTR);
  const host = new DirectWasmHost();
  host.attach({ memory } as unknown as Parameters<DirectWasmHost['attach']>[0]);
  return { host, len: reply.byteLength };
}

test('bytes decoded from wasm memory survive reuse and growth of that memory', () => {
  const memory = new WebAssembly.Memory({ initial: 1, maximum: 4 });
  const body = Uint8Array.from([1, 2, 3, 4]);
  const { host, len } = hostWithReply(body, memory);
  const reader = host.readAt(REPLY_PTR, len);
  const kept = reader.readBytes();
  assert.equal(reader.readStr(), 'text/plain');
  reader.requireEnd();

  new Uint8Array(memory.buffer).fill(0xff, REPLY_PTR, REPLY_PTR + len);
  assert.deepEqual(kept, body);
  memory.grow(1);
  assert.deepEqual(kept, body);
});

test('shared wasm memory is snapshotted once, so its fields are not copied again', () => {
  const memory = new WebAssembly.Memory({ initial: 1, maximum: 4, shared: true });
  const body = Uint8Array.from([5, 6, 7]);
  const { host, len } = hostWithReply(body, memory);
  const kept = host.readAt(REPLY_PTR, len).readBytes();
  assert.equal(kept.buffer.byteLength, len);
  new Uint8Array(memory.buffer).fill(0xff, REPLY_PTR, REPLY_PTR + len);
  assert.deepEqual(kept, body);
});

test('an owned buffer and a transient view are decoded without copying', () => {
  const w = new WireWriter(64);
  w.putBytes(Uint8Array.from([8, 9]));
  const owned = w.toBytes();
  assert.equal(new WireReader(owned).readBytes().buffer, owned.buffer);

  const memory = new WebAssembly.Memory({ initial: 1 });
  const { host, len } = hostWithReply(Uint8Array.from([1]), memory);
  assert.equal(host.readAt(REPLY_PTR, len).readBytesView().buffer, memory.buffer);
});
