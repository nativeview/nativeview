// Hybrid TypeScript/WASM call-cost benchmark: time per call and JS heap + ArrayBuffer bytes
// allocated per call for every crossing shape, both directions. Run by `hybrid_ts_wasm_bench.rs`
// with `--expose-gc` and a large semi-space, so a measured window normally holds no scavenge;
// GCs that still happen inside a window are counted and reported.
import { readFileSync } from 'node:fs';
import { PerformanceObserver } from 'node:perf_hooks';
import * as _nv from '@nativeview/host';
import {
  BenchRustDirectWasmClient,
  BenchSvcWireClient,
  createBenchSvcHostWireDispatcher,
  type BenchPod,
  type BenchRustDirectWasmExports,
  type HybridBenchSvcHost,
} from './hybrid_bench_hybrid.generated.ts';

declare const gc: () => void;

const SCALE = Number(process.env.NV_BENCH_SCALE ?? '1');
const FILTER = process.env.NV_BENCH_FILTER ?? '';

let gcCount = 0;
new PerformanceObserver((list) => {
  gcCount += list.getEntries().length;
}).observe({ entryTypes: ['gc'] });
const flushGcEntries = (): Promise<void> => new Promise((r) => setImmediate(r));

function check(cond: boolean, msg: string): void {
  if (!cond) throw new Error(`bench check failed: ${msg}`);
}

function ascii(units: number): string {
  return 'a'.repeat(units);
}

/** `units` UTF-16 units of 2-, 3- and 4-byte UTF-8 code points (never a split surrogate pair). */
function nonAscii(units: number): string {
  const pattern = 'ä€🚀';
  let s = pattern.repeat(Math.ceil(units / pattern.length)).slice(0, units);
  if (/[\uD800-\uDBFF]$/.test(s)) s = `${s.slice(0, -1)}x`;
  return s;
}

function utf8Len(s: string): number {
  return new TextEncoder().encode(s).byteLength;
}

interface Case {
  name: string;
  payload: number;
  run: () => unknown;
  verify: () => void;
}

const cases: Case[] = [];
function add(name: string, payload: number, run: () => unknown, verify: () => void): void {
  if (FILTER === '' || name.includes(FILTER)) cases.push({ name, payload, run, verify });
}

// ---- impl = "rust": JS -> Rust wasm exports ------------------------------------------------
const sinks = new _nv.DirectWasmHost();
const wasmBytes = readFileSync(new URL('./bench.wasm', import.meta.url));
const { instance } = await WebAssembly.instantiate(wasmBytes, sinks.imports());
const rawExports = instance.exports as unknown as BenchRustDirectWasmExports;
let wasmAllocs = 0;
const rust = new BenchRustDirectWasmClient(
  {
    ...rawExports,
    nv_hybrid_alloc: (n: number): number => {
      wasmAllocs += 1;
      return rawExports.nv_hybrid_alloc(n);
    },
  },
  sinks,
);

const pod: BenchPod = { a: 7, b: 1.5, c: 9 };
add('rust/bool', 0, () => rust.isReady(), () => check(rust.isReady() === true, 'isReady'));
add('rust/fallible_bool', 0, () => rust.hasText(), () => check(rust.hasText() === true, 'hasText'));
add('rust/i32_args', 0, () => rust.addI32(40, 2), () => check(rust.addI32(40, 2) === 42, 'addI32'));
for (const units of [16, 1024, 65536]) {
  for (const [kind, s] of [['ascii', ascii(units)], ['utf8', nonAscii(units)]] as const) {
    const len = utf8Len(s);
    add(`rust/str_in/${kind}/${units}`, len, () => rust.strIn(s), () => check(rust.strIn(s) === len, 'strIn'));
    add(
      `rust/str_out/${kind}/${units}`,
      len,
      () => rust.strOut(),
      () => {
        rust.setStrOut(s);
        check(rust.strOut() === s, 'strOut');
      },
    );
  }
}
for (const size of [1024, 1 << 20]) {
  const b = new Uint8Array(size).fill(7);
  add(`rust/bytes_in/${size}`, size, () => rust.bytesIn(b), () => check(rust.bytesIn(b) === size, 'bytesIn'));
  add(
    `rust/bytes_out/${size}`,
    size,
    () => rust.bytesOut(),
    () => {
      rust.setBytesOut(b);
      const out = rust.bytesOut();
      check(out.byteLength === size && out[size - 1] === 7, 'bytesOut');
    },
  );
}
add('rust/opt_str_in/none', 0, () => rust.optStrIn(null), () => check(rust.optStrIn(null) === 0xffff_ffff, 'optStrIn none'));
add('rust/opt_str_in/empty', 0, () => rust.optStrIn(''), () => check(rust.optStrIn('') === 0, 'optStrIn empty'));
add('rust/opt_str_out/none', 0, () => rust.optStrNone(), () => check(rust.optStrNone() === null, 'optStrNone'));
add('rust/struct', 12, () => rust.echoPod(pod), () => check(rust.echoPod(pod).c === 9, 'echoPod'));

// ---- impl = "host": JS client -> wire transport -> JS host dispatcher ----------------------
let hostStr = '';
let hostBytes = new Uint8Array(0);
const host: HybridBenchSvcHost = {
  hasText: () => true,
  addI32: (a, b) => (a + b) | 0,
  strIn: (s) => s.length,
  strOut: () => hostStr,
  bytesIn: (b) => b.byteLength,
  bytesOut: () => hostBytes,
  optStrNone: () => null,
  echoPod: (p) => p,
};
const dispatcher = createBenchSvcHostWireDispatcher(host);
const svc = new BenchSvcWireClient({
  callSync: (_service: number, method: number, request: Uint8Array): Uint8Array => dispatcher.dispatchSync(method, request),
});
add('host/fallible_bool', 0, () => svc.hasText(), () => check(svc.hasText() === true, 'host hasText'));
add('host/i32_args', 0, () => svc.addI32(40, 2), () => check(svc.addI32(40, 2) === 42, 'host addI32'));
for (const units of [16, 1024, 65536]) {
  for (const [kind, s] of [['ascii', ascii(units)], ['utf8', nonAscii(units)]] as const) {
    const len = utf8Len(s);
    add(`host/str_in/${kind}/${units}`, len, () => svc.strIn(s), () => check(svc.strIn(s) === s.length, 'host strIn'));
    add(
      `host/str_out/${kind}/${units}`,
      len,
      () => svc.strOut(),
      () => {
        hostStr = s;
        check(svc.strOut() === s, 'host strOut');
      },
    );
  }
}
for (const size of [1024, 1 << 20]) {
  const b = new Uint8Array(size).fill(7);
  add(`host/bytes_in/${size}`, size, () => svc.bytesIn(b), () => check(svc.bytesIn(b) === size, 'host bytesIn'));
  add(
    `host/bytes_out/${size}`,
    size,
    () => svc.bytesOut(),
    () => {
      hostBytes = b;
      check(svc.bytesOut().byteLength === size, 'host bytesOut');
    },
  );
}
add('host/opt_str_out/none', 0, () => svc.optStrNone(), () => check(svc.optStrNone() === null, 'host optStrNone'));
add('host/struct', 12, () => svc.echoPod(pod), () => check(svc.echoPod(pod).c === 9, 'host echoPod'));

// ---- measurement ---------------------------------------------------------------------------
/** Iterations so one window moves ~`budget` payload bytes, clamped to `[lo, hi]`. */
function iterations(payload: number, budget: number, lo: number, hi: number): number {
  return Math.max(lo, Math.min(hi, Math.floor((budget * SCALE) / Math.max(payload, 64))));
}

let blackhole: unknown;
const results: {
  name: string;
  nsPerCall: number;
  bytesPerCall: number;
  wasmAllocsPerCall: number;
  gcs: number;
  iters: number;
}[] = [];
for (const c of cases) {
  c.verify();
  const timeIters = iterations(c.payload, 256 << 20, 200, 1_000_000);
  const allocIters = iterations(c.payload, 64 << 20, 50, 100_000);
  for (let i = 0; i < Math.min(timeIters, 20_000); i += 1) blackhole = c.run();

  gc();
  const t0 = process.hrtime.bigint();
  for (let i = 0; i < timeIters; i += 1) blackhole = c.run();
  const nsPerCall = Number(process.hrtime.bigint() - t0) / timeIters;

  gc();
  await flushGcEntries();
  await flushGcEntries();
  const gcBefore = gcCount;
  const allocsBefore = wasmAllocs;
  const m0 = process.memoryUsage();
  for (let i = 0; i < allocIters; i += 1) blackhole = c.run();
  const m1 = process.memoryUsage();
  const wasmAllocsPerCall = (wasmAllocs - allocsBefore) / allocIters;
  await flushGcEntries();
  await flushGcEntries();
  const bytes = m1.heapUsed - m0.heapUsed + (m1.arrayBuffers - m0.arrayBuffers);
  results.push({
    name: c.name,
    nsPerCall,
    bytesPerCall: bytes / allocIters,
    wasmAllocsPerCall,
    gcs: gcCount - gcBefore,
    iters: allocIters,
  });
}
void blackhole;
check(sinks.liveCount === 0, 'no leaked sink callbacks');
console.log(`NV_BENCH_JSON ${JSON.stringify(results)}`);
