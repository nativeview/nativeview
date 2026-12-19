#!/usr/bin/env node
// Benchmark gate: Node-API (`libnv_runtime` + native cdylibs) vs WASM (`DirectWasmHost` /
// `WasmServiceRouter` + `.wasm`) vs Plain JS on Node and Bun.
//
// Run on Node:
//   node --import packages/core/host-ts/test/resolve_source.mjs packages/core/host-ts/bench/napi_vs_wasm.mjs
// Run on Bun:
//   bun packages/core/host-ts/bench/napi_vs_wasm.mjs
import { existsSync, readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import {
  DirectWasmHost,
  NapiRuntimeSession,
  NvLocalEventHub,
  WasmOut,
  WasmServiceRouter,
  okSink,
} from '../src/index.ts';
import {
  ImageFit,
  MediaFitClient,
  loadMediaFitWasm,
} from '../../../modules/media-fit/js/index.ts';
import {
  StorageClient,
  loadStorageWasm,
} from '../../../modules/storage/js/index.ts';

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(here, '../../../..');
const targetDir = process.env.CARGO_TARGET_DIR || resolve(repoRoot, 'target');
const ext = process.platform === 'darwin' ? 'dylib' : process.platform === 'win32' ? 'dll' : 'so';
const libPrefix = process.platform === 'win32' ? '' : 'lib';

function pickExisting(...paths) {
  for (const p of paths) {
    if (p && existsSync(p)) return p;
  }
  return null;
}

const runtimeLib = pickExisting(
  process.env.NV_RUNTIME_LIB,
  resolve(targetDir, `release/${libPrefix}nv_runtime.${ext}`),
  resolve(targetDir, `debug/${libPrefix}nv_runtime.${ext}`),
);
const mediaFitNative = pickExisting(
  process.env.NV_MEDIA_FIT_LIB,
  resolve(targetDir, `release/${libPrefix}nativeview_media_fit.${ext}`),
  resolve(targetDir, `debug/${libPrefix}nativeview_media_fit.${ext}`),
);
const storageNative = pickExisting(
  process.env.NV_STORAGE_LIB,
  resolve(targetDir, `release/${libPrefix}nativeview_storage.${ext}`),
  resolve(targetDir, `debug/${libPrefix}nativeview_storage.${ext}`),
);
const mediaFitWasm = pickExisting(
  process.env.NV_MEDIA_FIT_WASM,
  resolve(targetDir, 'wasm32-unknown-unknown/wasm-release/nativeview_media_fit.wasm'),
  resolve(targetDir, 'wasm32-unknown-unknown/debug/nativeview_media_fit.wasm'),
);
const storageWasm = pickExisting(
  process.env.NV_STORAGE_WASM,
  resolve(targetDir, 'wasm32-unknown-unknown/wasm-release/nativeview_storage.wasm'),
  resolve(targetDir, 'wasm32-unknown-unknown/debug/nativeview_storage.wasm'),
);

if (!runtimeLib) {
  throw new Error('libnv_runtime not found; run `cargo xtask module build media-fit --release`');
}

const runtimeName =
  typeof process.versions.bun === 'string'
    ? `Bun ${process.versions.bun}`
    : typeof process.versions.deno === 'string'
      ? `Deno ${process.versions.deno}`
      : `Node ${process.versions.node}`;

function nowNs() {
  return process.hrtime.bigint();
}

function benchSync(fn, iters, warmup = Math.min(500, Math.max(20, Math.floor(iters / 10)))) {
  for (let i = 0; i < warmup; i += 1) fn(i);
  const samples = [];
  const rounds = 5;
  const perRound = Math.max(1, Math.floor(iters / rounds));
  for (let r = 0; r < rounds; r += 1) {
    const t0 = nowNs();
    for (let i = 0; i < perRound; i += 1) fn(i);
    const dt = Number(nowNs() - t0);
    samples.push(dt / perRound);
  }
  samples.sort((a, b) => a - b);
  return samples[Math.floor(samples.length / 2)];
}

async function benchAsync(fn, iters, warmup = Math.min(200, Math.max(10, Math.floor(iters / 10)))) {
  for (let i = 0; i < warmup; i += 1) await fn(i);
  const samples = [];
  const rounds = 5;
  const perRound = Math.max(1, Math.floor(iters / rounds));
  for (let r = 0; r < rounds; r += 1) {
    const t0 = nowNs();
    for (let i = 0; i < perRound; i += 1) await fn(i);
    const dt = Number(nowNs() - t0);
    samples.push(dt / perRound);
  }
  samples.sort((a, b) => a - b);
  return samples[Math.floor(samples.length / 2)];
}

// Build a minimal real WebAssembly.Instance echoing bytes via `nv_direct.nv_wasm_bytes_sink` and
// emitting events via `nv_direct.nv_wasm_direct_event_emit` (same ABI as Rust wasm32 modules).
async function buildEchoWasm() {
  const encU = (n) => {
    const out = [];
    let v = n >>> 0;
    do {
      let b = v & 0x7f;
      v >>>= 7;
      if (v !== 0) b |= 0x80;
      out.push(b);
    } while (v !== 0);
    return out;
  };
  const str = (s) => [...encU(s.length), ...Array.from(s, (c) => c.charCodeAt(0))];
  const sec = (id, body) => [id, ...encU(body.length), ...body];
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
  // 40 pages = 2.5 MiB so 1 MiB scratch/spill fits without memory.grow.
  const memSec = sec(5, [1, 0x00, 40]);
  const globalSec = sec(6, [1, I32, 0x01, 0x41, ...encU(1024), 0x0b]);
  const exportSec = sec(7, [
    5,
    ...str('memory'), 0x02, 0,
    ...str('nv_hybrid_alloc'), 0x00, 2,
    ...str('nv_hybrid_free'), 0x00, 3,
    ...str('echo_to_sink'), 0x00, 4,
    ...str('emit_event'), 0x00, 5,
  ]);
  // Bump allocator with reset-on-free for single-spill 1 MiB payloads.
  const bodyAlloc = [
    1, 1, I32,
    0x23, 0, 0x22, 1, 0x20, 0, 0x41, 7, 0x6a, 0x41, 0x78, 0x71, 0x6a, 0x24, 0, 0x20, 1, 0x0b,
  ];
  const bodyFree = [0, 0x20, 0, 0x24, 0, 0x0b];
  const bodyEcho = [0, 0x20, 2, 0x20, 0, 0x20, 1, 0x10, 0, 0x41, 0, 0x0b];
  const bodyEmit = [0, 0x20, 0, 0x20, 1, 0x20, 2, 0x20, 3, 0x20, 4, 0x10, 1, 0x0b];
  const fnBody = (b) => [...encU(b.length), ...b];
  const codeSec = sec(10, [4, ...fnBody(bodyAlloc), ...fnBody(bodyFree), ...fnBody(bodyEcho), ...fnBody(bodyEmit)]);
  const bytes = new Uint8Array([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, ...typeSec, ...importSec, ...funcSec, ...memSec, ...globalSec, ...exportSec, ...codeSec]);

  const host = new DirectWasmHost();
  const { instance } = await WebAssembly.instantiate(bytes, host.imports());
  host.attach(instance.exports);
  return { host, wasm: instance.exports };
}

function jsComputePlacement(dstX, dstY, dstW, dstH, imgW, imgH) {
  if (dstW <= 0 || dstH <= 0 || imgW <= 0 || imgH <= 0) return null;
  const scale = Math.max(dstW / imgW, dstH / imgH);
  const srcW = dstW / scale;
  const srcH = dstH / scale;
  const srcX = (imgW - srcW) * 0.5;
  const srcY = (imgH - srcH) * 0.5;
  return { srcX, srcY, srcW, srcH, dstX, dstY, dstW, dstH };
}

const fmt = (ns) => (ns >= 1000 ? `${(ns / 1000).toFixed(2)} µs` : `${ns.toFixed(1)} ns`);
const ratio = (wasmNs, napiNs) => (wasmNs / napiNs).toFixed(2) + 'x';

const rows = [];

const session = NapiRuntimeSession.open(runtimeLib);
session.setTestHostBackend(true);
const napiTx = session.createTransport(777n);
const echoWasm = await buildEchoWasm();

function wasmEchoBytes(payload) {
  const mark = echoWasm.host.mark();
  const frame = echoWasm.host.enter(WasmOut.Bytes, null);
  try {
    const ptr = echoWasm.host.bytes(payload);
    echoWasm.wasm.echo_to_sink(ptr, echoWasm.host.len, okSink(frame));
    return echoWasm.host.ok(frame);
  } finally {
    echoWasm.host.leave(frame);
    echoWasm.host.release(mark);
  }
}

// 1-4: Echo payloads (0 B, 128 B, 1 KiB, 1 MiB).
const SVC_TEST = 0x5241;
const METHOD_ECHO = 1;
const echoCases = [
  ['Tiny call (0 B echo)', 0, 50000],
  ['Payload 128 B echo', 128, 30000],
  ['Payload 1 KiB echo', 1024, 20000],
  ['Payload 1 MiB echo', 1024 * 1024, 400],
];

for (const [label, size, iters] of echoCases) {
  const buf = new Uint8Array(size);
  for (let i = 0; i < size; i += 1) buf[i] = i & 0xff;
  session.resetStats();
  const napiNs = benchSync(() => napiTx.invokeSync(SVC_TEST, METHOD_ECHO, buf), iters);
  const retries = session.stats().syncBufferRetries;
  const wasmNs = benchSync(() => wasmEchoBytes(buf), iters);
  const jsNs = benchSync(() => (buf.byteLength === 0 ? buf : buf.slice()), iters);
  const copyNote =
    size === 0
      ? 'N-API: 0 copies, 0 allocs'
      : size > 4096
        ? `N-API: 0 req copies + 1 direct-AB write (${retries} retries); WASM: 2 copies`
        : 'N-API: 0 req copies + 1 reply copy; WASM: 2 copies';
  rows.push({ label, napiNs, wasmNs, jsNs, note: copyNote });
}

// 5: Compute-heavy `media-fit` (single + 100-op compute loop).
if (mediaFitNative && mediaFitWasm) {
  const modHandle = session.loadModule(mediaFitNative, {
    reregisterSymbol: 'nv_mod_media_fit_reregister_runtime',
    unregisterSymbol: 'nv_mod_media_fit_unregister_runtime',
  });
  const wasmRouter = new WasmServiceRouter();
  const loadedWasm = await loadMediaFitWasm(readFileSync(mediaFitWasm), wasmRouter);
  const napiClient = MediaFitClient.fromTransport(napiTx);
  const wasmDirect = loadedWasm.client;
  const wasmRouted = MediaFitClient.fromTransport(wasmRouter);
  const framing = {
    fit: ImageFit.Cover,
    position: { x: 0.5, y: 0.5 },
    viewBox: { x: 0, y: 0, w: 1, h: 1 },
  };
  // Prime schema verification once outside timing loop.
  napiClient.computePlacement(0, 0, 100, 100, 200, 100, framing);

  const iters = 20000;
  const napiNs = benchSync(
    () => napiClient.computePlacement(0, 0, 100, 100, 200, 100, framing),
    iters,
  );
  const wasmDirectNs = benchSync(
    () => wasmDirect.computePlacement(0, 0, 100, 100, 200, 100, framing),
    iters,
  );
  const wasmRoutedNs = benchSync(
    () => wasmRouted.computePlacement(0, 0, 100, 100, 200, 100, framing),
    iters,
  );
  const jsNs = benchSync(() => jsComputePlacement(0, 0, 100, 100, 200, 100), iters);

  rows.push({
    label: 'media-fit computePlacement (vs WASM direct)',
    napiNs,
    wasmNs: wasmDirectNs,
    jsNs,
    note: `WASM routed=${fmt(wasmRoutedNs)}`,
  });

  loadedWasm.dispose();
  modHandle.dispose();
}

// 6: Stateful/compute `storage` (put + get 128 B and 64 KiB).
if (storageNative && storageWasm) {
  const modHandle = session.loadModule(storageNative, {
    reregisterSymbol: 'nv_mod_storage_reregister_runtime',
    unregisterSymbol: 'nv_mod_storage_unregister_runtime',
  });
  const wasmRouter = new WasmServiceRouter();
  const loadedWasm = await loadStorageWasm(readFileSync(storageWasm), wasmRouter);
  const napiClient = StorageClient.fromTransport(napiTx);
  const wasmDirect = loadedWasm.client;
  const wasmRouted = StorageClient.fromTransport(wasmRouter);

  const key = new TextEncoder().encode('bench_key');
  for (const [label, size, iters] of [
    ['storage put+get 128 B (vs WASM direct)', 128, 10000],
    ['storage put+get 64 KiB (vs WASM direct)', 64 * 1024, 1500],
  ]) {
    const val = new Uint8Array(size).fill(0x5c);
    napiClient.put('bench', key, val);
    wasmDirect.put('bench', key, val);
    const jsMap = new Map();
    jsMap.set('bench:bench_key', val.slice());

    const napiNs = benchSync(() => {
      napiClient.put('bench', key, val);
      return napiClient.get('bench', key);
    }, iters);
    const wasmDirectNs = benchSync(() => {
      wasmDirect.put('bench', key, val);
      return wasmDirect.get('bench', key);
    }, iters);
    const wasmRoutedNs = benchSync(() => {
      wasmRouted.put('bench', key, val);
      return wasmRouted.get('bench', key);
    }, iters);
    const jsNs = benchSync(() => {
      jsMap.set('bench:bench_key', val.slice());
      return jsMap.get('bench:bench_key').slice();
    }, iters);
    rows.push({
      label,
      napiNs,
      wasmNs: wasmDirectNs,
      jsNs,
      note: `WASM routed=${fmt(wasmRoutedNs)}`,
    });
  }

  loadedWasm.dispose();
  modHandle.dispose();
}

// 7: Push events (128 B and 64 KiB) via DirectEventHub -> NvOwnedBuf external ArrayBuffer.
for (const [label, size, iters] of [
  ['Push event 128 B (NvOwnedBuf ext AB)', 128, 15000],
  ['Push event 64 KiB (NvOwnedBuf ext AB)', 64 * 1024, 3000],
]) {
  const payload = new Uint8Array(size).fill(0x33);

  // N-API zero-copy external ArrayBuffer
  session.resetStats();
  const acNapi = new AbortController();
  const napiIter = napiTx.events(SVC_TEST, acNapi.signal)[Symbol.asyncIterator]();
  const napiNs = await benchAsync(async () => {
    session.directEventEmit(SVC_TEST, 1, 0, payload);
    await napiIter.next();
  }, iters);
  const stZero = session.stats();
  acNapi.abort();

  // Simulated Electron V8 sandbox forced copy
  session.resetStats();
  session.setForceCopyExternalBuffers(true);
  const acElec = new AbortController();
  const elecIter = napiTx.events(SVC_TEST, acElec.signal)[Symbol.asyncIterator]();
  const elecNs = await benchAsync(async () => {
    session.directEventEmit(SVC_TEST, 1, 0, payload);
    await elecIter.next();
  }, iters);
  const stElec = session.stats();
  session.setForceCopyExternalBuffers(false);
  acElec.abort();

  // WASM direct_event_emit
  const acWasm = new AbortController();
  const wasmIter = echoWasm.host.events(SVC_TEST, acWasm.signal)[Symbol.asyncIterator]();
  const wasmNs = await benchAsync(async () => {
    const mark = echoWasm.host.mark();
    try {
      const ptr = echoWasm.host.bytes(payload);
      echoWasm.wasm.emit_event(SVC_TEST, 1, 0, ptr, echoWasm.host.len);
    } finally {
      echoWasm.host.release(mark);
    }
    await wasmIter.next();
  }, iters);
  acWasm.abort();

  // Plain JS NvLocalEventHub
  const hub = new NvLocalEventHub();
  const acJs = new AbortController();
  const jsIter = hub.events(SVC_TEST, acJs.signal)[Symbol.asyncIterator]();
  const jsNs = await benchAsync(async () => {
    hub.emit(SVC_TEST, 1, 0, payload);
    await jsIter.next();
  }, iters);
  acJs.abort();

  rows.push({
    label,
    napiNs,
    wasmNs,
    jsNs,
    note: `extAB=${stZero.externalBuffersCreated}, forcedCopies=${stZero.forcedCopies}; Electron sandbox=${fmt(elecNs)} (forcedCopies=${stElec.forcedCopies})`,
  });
}

napiTx.dispose();
session.dispose();

console.log(`\n### Benchmark Results (${runtimeName}, ${process.platform}/${process.arch})\n`);
console.log('| Benchmark | N-API | WASM | Plain JS | WASM / N-API | Copies / Notes |');
console.log('| :--- | ---: | ---: | ---: | ---: | :--- |');
for (const r of rows) {
  console.log(
    `| ${r.label} | ${fmt(r.napiNs)} | ${fmt(r.wasmNs)} | ${fmt(r.jsNs)} | ${ratio(r.wasmNs, r.napiNs)} | ${r.note} |`,
  );
}
console.log('');
