import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  DirectError,
  ModStatus,
  NV_DIRECT_EVENT_FLAG_RETAINED,
  NV_RUNTIME_ABI_VERSION,
  NapiRuntimeSession,
  NvServiceRegistry,
  RuntimeRouterTransport,
  WasmServiceRouter,
  disposeDefaultNativeRuntime,
  isNodeApiRuntime,
  loadNapiAddon,
  resolveDefaultTransport,
  resolveRuntimeLibraryPath,
} from '../src/index.ts';

const SVC_TEST = 0x5241;
const METHOD_ECHO = 1;
const METHOD_ASYNC = 2;
const METHOD_DENIED = 3;
const METHOD_ALWAYS_TOO_SMALL = 4;
const METHOD_EMIT_EVENT = 5;
const METHOD_ASYNC_WORKER = 6;

function requireLiveRuntime(t: { skip(msg?: string): void }): { runtimePath: string } | null {
  const addon = loadNapiAddon();
  if (!addon) {
    t.skip('nv_host_napi.node not built; run `node packages/core/host-ts/napi/build.mjs`');
    return null;
  }
  const runtimePath = resolveRuntimeLibraryPath();
  if (!runtimePath) {
    t.skip('libnv_runtime not built; run `cargo build -p nativeview-runtime-cdylib` or set NV_RUNTIME_LIB');
    return null;
  }
  return { runtimePath };
}

test('N-API addon metadata matches generated NV_RUNTIME_ABI_VERSION', (t) => {
  assert.equal(isNodeApiRuntime(), true);
  const addon = loadNapiAddon();
  if (!addon) {
    t.skip('nv_host_napi.node not built');
    return;
  }
  const info = addon.buildInfo();
  assert.equal(info.napiVersion, 8);
  assert.equal(info.abiVersion, NV_RUNTIME_ABI_VERSION);
});

test('NapiRuntimeSession sync echo: 0 B, 128 B, 1 KiB, 16 KiB, 1 MiB, non-zero byteOffset subarrays, and error mapping', (t) => {
  const env = requireLiveRuntime(t);
  if (!env) return;

  const session = NapiRuntimeSession.open(env.runtimePath);
  assert.equal(session.setTestHostBackend(true), 0);
  session.resetStats();
  const tx = session.createTransport(1001n);

  try {
    // 0 B empty payload (cached empty Uint8Array, zero buffer retries).
    const empty = tx.invokeSync(SVC_TEST, METHOD_ECHO, new Uint8Array(0));
    assert.equal(empty.byteLength, 0);
    assert.equal(session.stats().syncBufferRetries, 0);

    // 128 B and 1 KiB payloads (stack fast path, zero retries).
    for (const size of [1, 128, 1024, 4096]) {
      const req = new Uint8Array(size);
      for (let i = 0; i < size; i += 1) req[i] = (i * 31 + 7) & 0xff;
      const reply = tx.invokeSync(SVC_TEST, METHOD_ECHO, req);
      assert.equal(reply.byteLength, size);
      assert.deepEqual(reply, req);
    }
    assert.equal(session.stats().syncBufferRetries, 0);

    // Non-zero byteOffset subarray borrow (verifies zero-copy offset handling in N-API).
    const backing = new Uint8Array(512);
    for (let i = 0; i < backing.length; i += 1) backing[i] = i & 0xff;
    const sub = backing.subarray(19, 19 + 257);
    const subReply = tx.invokeSync(SVC_TEST, METHOD_ECHO, sub);
    assert.deepEqual(subReply, sub);

    // 16 KiB and 1 MiB payloads (BufferTooSmall retry writes directly into V8/JSC ArrayBuffer).
    for (const size of [16 * 1024, 1024 * 1024]) {
      const big = new Uint8Array(size);
      for (let i = 0; i < size; i += 1) big[i] = (i * 131 + 17) & 0xff;
      const reply = tx.invokeSync(SVC_TEST, METHOD_ECHO, big);
      assert.equal(reply.byteLength, size);
      assert.equal(reply[0], big[0]);
      assert.equal(reply[size >> 1], big[size >> 1]);
      assert.equal(reply[size - 1], big[size - 1]);
      assert.deepEqual(reply, big);
    }
    assert.equal(session.stats().syncBufferRetries, 2);

    // PermissionDenied maps accurately; exhausted BufferTooSmall maps to InternalError (not ErrMessage).
    assert.throws(
      () => tx.invokeSync(SVC_TEST, METHOD_DENIED, new Uint8Array([1, 2, 3])),
      (err: unknown) => err instanceof DirectError && err.code === ModStatus.PermissionDenied,
    );
    assert.throws(
      () => tx.invokeSync(SVC_TEST, METHOD_ALWAYS_TOO_SMALL, new Uint8Array([1])),
      (err: unknown) =>
        err instanceof DirectError &&
        err.code === ModStatus.InternalError &&
        (err.code as number) !== ModStatus.ErrMessage,
    );
    assert.throws(
      () => tx.invokeSync(SVC_TEST + 99, METHOD_ECHO, new Uint8Array(0)),
      (err: unknown) => err instanceof DirectError && err.code === ModStatus.Unsupported,
    );
  } finally {
    tx.dispose();
    session.dispose();
  }
});

test('NapiRuntimeSession async worker completion, 200-iter AbortSignal cancel stress, and dispose rejection', async (t) => {
  const env = requireLiveRuntime(t);
  if (!env) return;

  const session = NapiRuntimeSession.open(env.runtimePath);
  assert.equal(session.setTestHostBackend(true), 0);
  session.resetStats();
  const tx = session.createTransport(2002n);

  try {
    // Real background OS thread completion delivering owned NvOwnedBuf -> external ArrayBuffer.
    const msg = new TextEncoder().encode('cross-thread-napi-async-payload-🚀-'.repeat(8));
    const reply = await tx.invokeAsync(SVC_TEST, METHOD_ASYNC_WORKER, msg);
    assert.deepEqual(reply, msg);
    assert.ok(session.stats().externalBuffersCreated >= 1, 'async reply must use zero-copy external ArrayBuffer');
    assert.equal(session.stats().forcedCopies, 0);

    // 200-iteration AbortSignal cancel-vs-complete race stress against real libnv_runtime + worker threads.
    let completed = 0;
    let cancelled = 0;
    for (let i = 0; i < 200; i += 1) {
      const ac = new AbortController();
      const payload = new Uint8Array(64);
      payload.fill(i & 0xff);
      if (i % 3 === 0) {
        // Pre-aborted signal rejects immediately.
        ac.abort();
        await assert.rejects(
          tx.invokeAsync(SVC_TEST, METHOD_ASYNC_WORKER, payload, { signal: ac.signal }),
          (err: unknown) => err instanceof DirectError && err.code === ModStatus.Cancelled,
        );
        cancelled += 1;
        continue;
      }
      const p = tx.invokeAsync(SVC_TEST, METHOD_ASYNC_WORKER, payload, { signal: ac.signal });
      if (i % 3 === 1) {
        // Race abort synchronously against worker completion.
        ac.abort();
      } else {
        // Race abort on next microtask.
        queueMicrotask(() => ac.abort());
      }
      try {
        const res = await p;
        assert.deepEqual(res, payload);
        completed += 1;
      } catch (err) {
        assert.ok(err instanceof DirectError && err.code === ModStatus.Cancelled);
        cancelled += 1;
      }
    }
    assert.equal(completed + cancelled, 200);
    assert.ok(cancelled > 0, 'at least some iterations must observe cancellation');

    // Pending call cleanly rejects when transport is disposed.
    const hanging = tx.invokeAsync(SVC_TEST, METHOD_ASYNC, new Uint8Array([9, 8, 7]));
    tx.dispose();
    await assert.rejects(
      hanging,
      (err: unknown) => err instanceof DirectError && err.code === ModStatus.Cancelled,
    );
    // Double dispose is idempotent.
    tx.dispose();
  } finally {
    tx.dispose();
    session.dispose();
  }
});

test('NapiRuntimeSession push events, retained replay, external ArrayBuffer GC safety, and Electron V8 sandbox fallback', async (t) => {
  const env = requireLiveRuntime(t);
  if (!env) return;

  const session = NapiRuntimeSession.open(env.runtimePath);
  assert.equal(session.setTestHostBackend(true), 0);
  session.resetStats();
  const tx = session.createTransport(3003n);

  try {
    // 1. Seed a retained >64B event into DirectEventHub (`NvSharedBytes` -> `NvOwnedBuf`).
    const retainedPayload = new Uint8Array(256);
    for (let i = 0; i < retainedPayload.length; i += 1) retainedPayload[i] = (i * 13) & 0xff;
    assert.equal(
      session.directEventEmit(SVC_TEST, 7, NV_DIRECT_EVENT_FLAG_RETAINED, retainedPayload),
      0,
    );

    const ac = new AbortController();
    const iter = tx.events(SVC_TEST, ac.signal)[Symbol.asyncIterator]();

    // First item must be the retained snapshot replayed by DirectEventHub!
    const first = await iter.next();
    assert.equal(first.done, false);
    assert.equal(first.value.eventId, 7);
    assert.equal((first.value.flags & NV_DIRECT_EVENT_FLAG_RETAINED) !== 0, true);
    assert.deepEqual(first.value.payload, retainedPayload);

    // 2. Live push events via both `directEventEmit` (DirectEventHub) and `pushHostEvent` (router).
    const livePayload = new Uint8Array(4096);
    for (let i = 0; i < livePayload.length; i += 1) livePayload[i] = (i * 5 + 3) & 0xff;
    assert.equal(session.directEventEmit(SVC_TEST, 8, 0, livePayload), 0);
    const second = await iter.next();
    assert.equal(second.done, false);
    assert.equal(second.value.eventId, 8);
    assert.deepEqual(second.value.payload, livePayload);

    const routerPayload = new TextEncoder().encode('router-push-event-128b-'.repeat(6));
    assert.equal(session.pushHostEvent(SVC_TEST, 9, routerPayload), 0);
    const third = await iter.next();
    assert.equal(third.done, false);
    assert.equal(third.value.eventId, 9);
    assert.deepEqual(third.value.payload, routerPayload);

    // Also emit from inside `invoke_host_service` (`METHOD_EMIT_EVENT`).
    const nestedEvPayload = new Uint8Array(512).fill(0xab);
    tx.invokeSync(SVC_TEST, METHOD_EMIT_EVENT, nestedEvPayload);
    const fourth = await iter.next();
    assert.equal(fourth.done, false);
    assert.equal(fourth.value.eventId, 42);
    assert.deepEqual(fourth.value.payload, nestedEvPayload);

    const statsZeroCopy = session.stats();
    assert.ok(
      statsZeroCopy.externalBuffersCreated >= 4,
      `expected >=4 zero-copy external ArrayBuffers, got ${statsZeroCopy.externalBuffersCreated}`,
    );
    assert.equal(statsZeroCopy.forcedCopies, 0);

    // 3. Simulated Electron V8 sandbox fallback (`napi_no_external_buffers_allowed`):
    //    must copy once, release NvOwnedBuf immediately, and increment `forcedCopies`.
    session.setForceCopyExternalBuffers(true);
    try {
      const beforeCopies = session.stats().forcedCopies;
      const sandboxPayload = new Uint8Array(2048);
      for (let i = 0; i < sandboxPayload.length; i += 1) sandboxPayload[i] = (i * 29) & 0xff;
      assert.equal(session.directEventEmit(SVC_TEST, 10, 0, sandboxPayload), 0);
      const ev = await iter.next();
      assert.equal(ev.done, false);
      assert.equal(ev.value.eventId, 10);
      assert.deepEqual(ev.value.payload, sandboxPayload);
      assert.equal(session.stats().forcedCopies, beforeCopies + 1);
    } finally {
      session.setForceCopyExternalBuffers(false);
    }

    // 4. External ArrayBuffer GC release + post-dispose lifetime safety.
    let survivingRef: Uint8Array | null = null;
    {
      const keepPayload = new Uint8Array(1024).fill(0x5a);
      assert.equal(session.directEventEmit(SVC_TEST, 11, 0, keepPayload), 0);
      const ev = await iter.next();
      assert.equal(ev.done, false);
      survivingRef = ev.value.payload;
    }
    ac.abort();
    tx.dispose();
    session.dispose();

    // External ArrayBuffer MUST remain safely readable even after session.dispose()!
    assert.ok(survivingRef !== null);
    assert.equal(survivingRef.byteLength, 1024);
    assert.equal(survivingRef[0], 0x5a);
    assert.equal(survivingRef[1023], 0x5a);
    survivingRef = null;

    // Trigger GC when running with `--expose-gc` to verify finalizers release NvOwnedBufs cleanly.
    const gcFn = (globalThis as { gc?: () => void }).gc;
    if (typeof gcFn === 'function') {
      for (let i = 0; i < 5; i += 1) {
        gcFn();
        await new Promise((r) => setTimeout(r, 10));
      }
      assert.ok(
        session.stats().externalBuffersReleased > 0,
        `expected external buffer finalizers to run after GC, got ${JSON.stringify(session.stats())}`,
      );
    }
  } finally {
    tx.dispose();
    session.dispose();
  }
});

test('resolveDefaultTransport honors preference (wasm vs auto) cleanly', (t) => {
  const env = requireLiveRuntime(t);
  if (!env) return;

  NvServiceRegistry.clear();
  disposeDefaultNativeRuntime();
  try {
    const wasmTx = resolveDefaultTransport({ preference: 'wasm' });
    assert.ok(wasmTx instanceof WasmServiceRouter);

    NvServiceRegistry.clear();
    const nativeTx = resolveDefaultTransport({ preference: 'auto', runtimePath: env.runtimePath });
    assert.ok(nativeTx instanceof RuntimeRouterTransport);
  } finally {
    disposeDefaultNativeRuntime();
    NvServiceRegistry.clear();
    NvServiceRegistry.restoreDefaults();
  }
});
