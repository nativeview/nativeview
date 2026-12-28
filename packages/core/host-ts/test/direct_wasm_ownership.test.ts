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

test('emitHostEvent delivers payloads without copying and tracks active listeners', async () => {
  const host = new DirectWasmHost();
  const svc = 0x23;
  assert.equal(host.hasEventListeners(svc), false);

  const ac = new AbortController();
  const iter = host.events(svc, ac.signal)[Symbol.asyncIterator]();
  assert.equal(host.hasEventListeners(svc), true);

  const payload = Uint8Array.from([10, 20, 30, 40]);
  const origSlice = Uint8Array.prototype.slice;
  let sliceCalls = 0;
  Uint8Array.prototype.slice = function (this: Uint8Array, start?: number, end?: number): Uint8Array<ArrayBuffer> {
    sliceCalls += 1;
    return origSlice.call(this, start, end);
  };
  try {
    host.emitHostEvent(svc, 2, 0, payload);
  } finally {
    Uint8Array.prototype.slice = origSlice;
  }
  assert.equal(sliceCalls, 0, 'emitHostEvent must never slice or copy the event payload');

  const next = await iter.next();
  assert.equal(next.done, false);
  assert.equal(next.value.payload.buffer, payload.buffer);
  assert.deepEqual(next.value.payload, payload);

  ac.abort();
  assert.equal(host.hasEventListeners(svc), false);

  // Retained event replays to a late subscriber.
  const retained = Uint8Array.from([7, 8]);
  host.emitHostEvent(svc, 9, 1, retained);
  const ac2 = new AbortController();
  const late = host.events(svc, ac2.signal)[Symbol.asyncIterator]();
  const got = await late.next();
  assert.equal(got.done, false);
  assert.equal(got.value.eventId, 9);
  assert.equal(got.value.payload.buffer, retained.buffer);
  ac2.abort();
});
