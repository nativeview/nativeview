import assert from 'node:assert/strict';
import test from 'node:test';
import {
  DirectError,
  DirectWasmHost,
  Key64,
  ModStatus,
  RuntimeRouterTransport,
  WasmOut,
  WireCodecError,
  decodeOptRawBytes,
  decodeOptRawStr,
  decodeRawStr,
  encodeOptRawBytes,
  encodeOptRawStr,
  okSink,
  type HybridWasmExports,
  type NvRouterCompleteFn,
  type NvRouterEventFn,
  type NvRuntimeRouterBridge,
} from '../src/index.ts';

const SVC_TEST = 0x5241;
const SVC_NESTED = 0x5242;
const METHOD_ECHO = 1;
const METHOD_ASYNC = 2;
const METHOD_DENIED = 3;
const METHOD_ALWAYS_TOO_SMALL = 4;
const METHOD_REENTRANT = 5;

const HOST_OK = 0;
const HOST_PENDING = 1;
const HOST_BUFFER_TOO_SMALL = -1;
const HOST_CANCELLED = ModStatus.Cancelled;
const HOST_PERMISSION_DENIED = ModStatus.PermissionDenied;

interface PendingEntry {
  ownerTag: bigint;
  onComplete: NvRouterCompleteFn;
}

/** In-memory bridge mirroring `NvRuntimeApi` host-router C ABI contract (sync/resize/async/cancel/events). */
function createMockRouterBridge() {
  let nextReqId = 1n;
  const pending = new Map<bigint, PendingEntry>();
  let eventCb: NvRouterEventFn | null = null;
  let transportRef: RuntimeRouterTransport | null = null;
  let nestedCalls = 0;

  const bridge: NvRuntimeRouterBridge = {
    invokeHostService(ownerTag, serviceId, methodId, request, outCap, onComplete) {
      if (serviceId === SVC_NESTED && methodId === METHOD_ECHO) {
        nestedCalls++;
        if (request.byteLength > outCap) {
          return { status: HOST_BUFFER_TOO_SMALL, needed: request.byteLength };
        }
        return { status: HOST_OK, payload: request.slice() };
      }
      if (serviceId !== SVC_TEST) return { status: -4 };
      if (methodId === METHOD_ECHO) {
        if (request.byteLength > outCap) {
          return { status: HOST_BUFFER_TOO_SMALL, needed: request.byteLength };
        }
        return { status: HOST_OK, payload: request.slice() };
      }
      if (methodId === METHOD_ASYNC) {
        const reqId = nextReqId++;
        if (onComplete) {
          pending.set(reqId, { ownerTag, onComplete });
        }
        return { status: HOST_PENDING, requestId: reqId };
      }
      if (methodId === METHOD_DENIED) {
        return { status: HOST_PERMISSION_DENIED };
      }
      if (methodId === METHOD_ALWAYS_TOO_SMALL) {
        return { status: HOST_BUFFER_TOO_SMALL, needed: outCap + 64 };
      }
      if (methodId === METHOD_REENTRANT) {
        const ping = new TextEncoder().encode('ts-nested-ping');
        const reply = transportRef!.invokeSync(SVC_NESTED, METHOD_ECHO, ping);
        if (reply.byteLength > outCap) {
          return { status: HOST_BUFFER_TOO_SMALL, needed: reply.byteLength };
        }
        return { status: HOST_OK, payload: reply };
      }
      return { status: -4 };
    },
    cancelHostRequest(ownerTag, requestId) {
      let count = 0;
      for (const [id, entry] of Array.from(pending.entries())) {
        if (entry.ownerTag !== ownerTag) continue;
        if (requestId !== 0n && id !== requestId) continue;
        pending.delete(id);
        count++;
        entry.onComplete(id, HOST_CANCELLED, new Uint8Array(0));
      }
      return count;
    },
    setHostEventCallback(cb) {
      eventCb = cb;
      return HOST_OK;
    },
  };

  return {
    bridge,
    setTransport(tx: RuntimeRouterTransport) {
      transportRef = tx;
    },
    complete(reqId: bigint, status: number, payload: Uint8Array) {
      const entry = pending.get(reqId);
      if (!entry) return false;
      pending.delete(reqId);
      entry.onComplete(reqId, status, payload);
      return true;
    },
    pendingIds() {
      return Array.from(pending.keys());
    },
    pushEvent(serviceId: number, eventId: number, flags: number, payload: Uint8Array) {
      eventCb?.(serviceId, eventId, flags, payload);
    },
    get nestedCalls() {
      return nestedCalls;
    },
  };
}

test('RuntimeRouterTransport over mock router bridge: sync echo, 16 KiB resize, exhausted BufferTooSmall, re-entrancy', () => {
  const h = createMockRouterBridge();
  const tx = new RuntimeRouterTransport(h.bridge, 101n);
  h.setTransport(tx);

  assert.deepEqual(tx.invokeSync(SVC_TEST, METHOD_ECHO, new Uint8Array(0)), new Uint8Array(0));
  const msg15 = new TextEncoder().encode('ts-router-hello');
  assert.deepEqual(tx.invokeSync(SVC_TEST, METHOD_ECHO, msg15), msg15);

  const msg16k = new Uint8Array(16 * 1024);
  for (let i = 0; i < msg16k.length; i++) msg16k[i] = (i * 37 + 11) & 0xff;
  assert.deepEqual(tx.invokeSync(SVC_TEST, METHOD_ECHO, msg16k), msg16k);

  assert.throws(
    () => tx.invokeSync(SVC_TEST, METHOD_DENIED, msg15),
    (err: unknown) => err instanceof DirectError && err.code === ModStatus.PermissionDenied,
  );
  // Finding 8 regression: exhausted BufferTooSmall (-1) maps to InternalError, never ErrMessage (-1).
  assert.throws(
    () => tx.invokeSync(SVC_TEST, METHOD_ALWAYS_TOO_SMALL, msg15),
    (err: unknown) =>
      err instanceof DirectError &&
      err.code === ModStatus.InternalError &&
      (err.code as number) !== ModStatus.ErrMessage,
  );

  // Re-entrant host callback invoking nested service.
  const nestedReply = tx.invokeSync(SVC_TEST, METHOD_REENTRANT, new Uint8Array(0));
  assert.equal(new TextDecoder().decode(nestedReply), 'ts-nested-ping');
  assert.equal(h.nestedCalls, 1);

  tx.dispose();
});

test('RuntimeRouterTransport over mock router bridge: async completion, 200-iter AbortSignal cancel stress, and events', async () => {
  const h = createMockRouterBridge();
  const tx = new RuntimeRouterTransport(h.bridge, 202n);
  h.setTransport(tx);

  // Async Pending + deferred completion
  const replyPayload = new TextEncoder().encode('ts-async-ok');
  const p = tx.invokeAsync(SVC_TEST, METHOD_ASYNC, new Uint8Array(0));
  const [reqId] = h.pendingIds();
  assert.ok(reqId !== undefined && reqId > 0n);
  queueMicrotask(() => h.complete(reqId, HOST_OK, replyPayload));
  assert.deepEqual(await p, replyPayload);

  // 200-iteration AbortSignal cancel-vs-complete stress loop
  for (let i = 0; i < 200; i++) {
    const ac = new AbortController();
    const call = tx.invokeAsync(SVC_TEST, METHOD_ASYNC, new Uint8Array(0), { signal: ac.signal });
    const [rid] = h.pendingIds();
    assert.ok(rid !== undefined);
    if (i % 2 === 0) {
      ac.abort();
      h.complete(rid, HOST_OK, replyPayload);
    } else {
      h.complete(rid, HOST_OK, replyPayload);
      ac.abort();
    }
    try {
      const out = await call;
      assert.deepEqual(out, replyPayload);
    } catch (err) {
      assert.ok(err instanceof DirectError && err.code === ModStatus.Cancelled);
    }
  }
  assert.equal(h.pendingIds().length, 0);

  // Push events + AbortSignal teardown
  const evAc = new AbortController();
  const received: string[] = [];
  const consumer = (async () => {
    for await (const ev of tx.events(SVC_TEST, evAc.signal)) {
      received.push(`${ev.eventId}:${new TextDecoder().decode(ev.payload)}`);
      if (received.length === 2) evAc.abort();
    }
  })();
  await Promise.resolve();
  h.pushEvent(SVC_TEST, 7, 0, new TextEncoder().encode('ev-1'));
  h.pushEvent(SVC_TEST + 1, 9, 0, new TextEncoder().encode('ignored'));
  h.pushEvent(SVC_TEST, 8, 0, new TextEncoder().encode('ev-2'));
  await consumer;
  assert.deepEqual(received, ['7:ev-1', '8:ev-2']);

  tx.dispose();
});

test('Shared OptRawStr / OptRawBytes / RawStr wire helpers reject malformed tags, trailing bytes, and invalid UTF-8', () => {
  assert.equal(decodeOptRawStr(encodeOptRawStr(null)), null);
  assert.equal(decodeOptRawStr(encodeOptRawStr('hello 🚀')), 'hello 🚀');
  assert.equal(decodeOptRawBytes(encodeOptRawBytes(null)), null);
  assert.deepEqual(decodeOptRawBytes(encodeOptRawBytes(new Uint8Array([1, 2, 3]))), new Uint8Array([1, 2, 3]));
  assert.equal(decodeRawStr(new TextEncoder().encode('ok')), 'ok');

  assert.throws(() => decodeOptRawStr(new Uint8Array(0)), WireCodecError);
  assert.throws(() => decodeOptRawStr(new Uint8Array([0, 99])), WireCodecError);
  assert.throws(() => decodeOptRawStr(new Uint8Array([2])), WireCodecError);
  assert.throws(() => decodeOptRawStr(new Uint8Array([1, 0xff, 0xfe])), WireCodecError);
  assert.throws(() => decodeOptRawBytes(new Uint8Array(0)), WireCodecError);
  assert.throws(() => decodeOptRawBytes(new Uint8Array([0, 1])), WireCodecError);
  assert.throws(() => decodeOptRawBytes(new Uint8Array([9])), WireCodecError);

  // Zero-copy view check: decodeOptRawBytes shares backing ArrayBuffer with input (0 memcpy).
  const owned = new Uint8Array([1, 10, 20, 30]);
  const view = decodeOptRawBytes(owned)!;
  assert.equal(view.buffer, owned.buffer);
  assert.equal(view.byteOffset, 1);
  assert.equal(view.byteLength, 3);
});

test('RuntimeRouterTransport replays retained events to late subscribers and rejects pending Promises on dispose', async () => {
  // Bridge that intentionally ignores cancelHostRequest callbacks to prove dispose() never hangs.
  let eventCb: NvRouterEventFn | null = null;
  const silentBridge: NvRuntimeRouterBridge = {
    invokeHostService() {
      return { status: HOST_PENDING, requestId: 42n };
    },
    cancelHostRequest() {
      return 0;
    },
    setHostEventCallback(cb) {
      eventCb = cb;
      return HOST_OK;
    },
  };
  const emitEvent = (svc: number, ev: number, flags: number, payload: Uint8Array): void => {
    eventCb?.(svc, ev, flags, payload);
  };
  const tx = new RuntimeRouterTransport(silentBridge, 303n);
  const ac1 = new AbortController();
  const ac2 = new AbortController();
  const seen1: string[] = [];
  const seen2: string[] = [];

  const sub1 = tx.events(SVC_TEST, ac1.signal);
  const it1 = sub1[Symbol.asyncIterator]();
  emitEvent(SVC_TEST, 5, 1 /* RETAINED */, new TextEncoder().encode('retained-v1'));
  const first = await it1.next();
  assert.equal(first.done, false);
  seen1.push(new TextDecoder().decode(first.value.payload));

  // Second subscriber joins after retained emit -> must immediately receive cached retained event.
  const sub2 = tx.events(SVC_TEST, ac2.signal);
  const it2 = sub2[Symbol.asyncIterator]();
  const replayed = await it2.next();
  assert.equal(replayed.done, false);
  seen2.push(new TextDecoder().decode(replayed.value.payload));
  assert.deepEqual(seen1, ['retained-v1']);
  assert.deepEqual(seen2, ['retained-v1']);

  // Pending invokeAsync Promise must reject cleanly on dispose() even when bridge stays silent.
  const pendingCall = tx.invokeAsync(SVC_TEST, METHOD_ASYNC, new Uint8Array(0));
  tx.dispose();
  await assert.rejects(
    pendingCall,
    (err: unknown) => err instanceof DirectError && err.code === ModStatus.Cancelled,
  );
  ac1.abort();
  ac2.abort();
});

test('RuntimeRouterTransport verifySchema caches OK and throws SchemaMismatch with diagnostic message', () => {
  let verifyCalls = 0;
  const diag = "schema mismatch for service 'Storage': client=0x1, runtime=0x2";
  const tx = new RuntimeRouterTransport({
    invokeHostService(_owner, serviceId, methodId, request) {
      if (methodId === 0) {
        verifyCalls += 1;
        assert.ok(request.length >= 8);
        if (serviceId === 0x1000_0001) {
          return { status: HOST_OK, payload: new Uint8Array(0) };
        }
        return { status: ModStatus.SchemaMismatch, payload: new TextEncoder().encode(diag) };
      }
      return { status: HOST_OK, payload: new Uint8Array(0) };
    },
    cancelHostRequest: () => 0,
    setHostEventCallback: () => 0,
  });

  // OK result is cached so repeat verifySchema calls make zero extra bridge hops.
  const hash = new Key64(0x1122_3344, 0x5566_7788);
  tx.verifySchema(0x1000_0001, hash, 'Storage');
  tx.verifySchema(0x1000_0001, hash, 'Storage');
  assert.equal(verifyCalls, 1);

  // SchemaMismatch fails loudly with the runtime diagnostic message.
  assert.throws(
    () => tx.verifySchema(0x0018, hash, 'Storage'),
    (err: unknown) =>
      err instanceof DirectError &&
      err.code === ModStatus.SchemaMismatch &&
      err.message.includes('Storage') &&
      err.message.includes('0x1') &&
      err.message.includes('0x2'),
  );
  tx.dispose();
});

test('DirectWasmHost over real WebAssembly.Instance: zero-copy scratch encodeInto, sink decode, and event emit', async () => {
  const encU = (n: number): number[] => {
    const out: number[] = [];
    let v = n >>> 0;
    do {
      let b = v & 0x7f;
      v >>>= 7;
      if (v !== 0) b |= 0x80;
      out.push(b);
    } while (v !== 0);
    return out;
  };
  const str = (s: string): number[] => [...encU(s.length), ...Array.from(s, (c) => c.charCodeAt(0))];
  const sec = (id: number, body: number[]): number[] => [id, ...encU(body.length), ...body];
  const I32 = 0x7f;
  const FUNC = 0x60;

  const typeSec = sec(1, [
    5,
    FUNC, 3, I32, I32, I32, 0,
    FUNC, 5, I32, I32, I32, I32, I32, 1, I32,
    FUNC, 1, I32, 1, I32,
    FUNC, 2, I32, I32, 0,
    FUNC, 3, I32, I32, I32, 1, I32,
  ]);
  const importSec = sec(2, [
    2,
    ...str('nv_direct'), ...str('nv_wasm_bytes_sink'), 0x00, 0,
    ...str('nv_direct'), ...str('nv_wasm_direct_event_emit'), 0x00, 1,
  ]);
  const funcSec = sec(3, [4, 2, 3, 4, 1]);
  const memSec = sec(5, [1, 0x00, 2]);
  const globalSec = sec(6, [1, I32, 0x01, 0x41, ...encU(1024), 0x0b]);
  const exportSec = sec(7, [
    5,
    ...str('memory'), 0x02, 0,
    ...str('nv_hybrid_alloc'), 0x00, 2,
    ...str('nv_hybrid_free'), 0x00, 3,
    ...str('echo_to_sink'), 0x00, 4,
    ...str('emit_event'), 0x00, 5,
  ]);
  const bodyAlloc = [
    1, 1, I32,
    0x23, 0, 0x22, 1, 0x20, 0, 0x41, 7, 0x6a, 0x41, 0x78, 0x71, 0x6a, 0x24, 0, 0x20, 1, 0x0b,
  ];
  const bodyFree = [0, 0x0b];
  const bodyEcho = [0, 0x20, 2, 0x20, 0, 0x20, 1, 0x10, 0, 0x41, 0, 0x0b];
  const bodyEmit = [0, 0x20, 0, 0x20, 1, 0x20, 2, 0x20, 3, 0x20, 4, 0x10, 1, 0x0b];
  const fnBody = (b: number[]): number[] => [...encU(b.length), ...b];
  const codeSec = sec(10, [4, ...fnBody(bodyAlloc), ...fnBody(bodyFree), ...fnBody(bodyEcho), ...fnBody(bodyEmit)]);
  const wasmBytes = new Uint8Array([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, ...typeSec, ...importSec, ...funcSec, ...memSec, ...globalSec, ...exportSec, ...codeSec]);

  const host = new DirectWasmHost();
  const { instance } = await WebAssembly.instantiate(wasmBytes, host.imports());
  interface EchoWasm extends HybridWasmExports {
    echo_to_sink(ptr: number, len: number, cbId: number): number;
    emit_event(svc: number, ev: number, flags: number, ptr: number, len: number): number;
  }
  const wasm = instance.exports as unknown as EchoWasm;
  host.attach(wasm);

  const mark = host.mark();
  const frame = host.enter(WasmOut.Str, null);
  try {
    const ptr = host.str('hello-real-wasm-🚀');
    const rc = wasm.echo_to_sink(ptr, host.len, okSink(frame));
    assert.equal(rc, 0);
    host.checkFrame(frame);
    assert.equal(host.okCalled(frame), true);
    assert.equal(host.ok(frame), 'hello-real-wasm-🚀');
  } finally {
    host.leave(frame);
    host.release(mark);
  }
  assert.equal(host.liveCount, 0);

  const mark2 = host.mark();
  try {
    const p = host.claim(4);
    const view = host.bytesView().subarray(p, p + 4);
    view.set([10, 20, 30, 40]);
    const passedPtr = host.bytes(view);
    assert.equal(passedPtr, p, 'in-memory subarray must be passed by pointer with zero copy');
    assert.equal(host.len, 4);
  } finally {
    host.release(mark2);
  }

  const ac = new AbortController();
  const evIter = host.events(SVC_TEST, ac.signal)[Symbol.asyncIterator]();
  const mark3 = host.mark();
  try {
    const ptr = host.str('wasm-live-event');
    assert.equal(wasm.emit_event(SVC_TEST, 42, 1 /* RETAINED */, ptr, host.len), 0);
  } finally {
    host.release(mark3);
  }
  const nextEv = await evIter.next();
  assert.equal(nextEv.done, false);
  assert.equal(nextEv.value.eventId, 42);
  assert.equal(decodeRawStr(nextEv.value.payload), 'wasm-live-event');
  ac.abort();
});
