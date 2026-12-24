// Hybrid TypeScript/WASM call-cost benchmark: time per call and JS heap + ArrayBuffer bytes
// allocated per call for every crossing shape, both directions. Run by `hybrid_ts_wasm_bench.rs`
// with `--expose-gc` and a large semi-space, so a measured window normally holds no scavenge;
// GCs that still happen inside a window are counted and reported.
import { readFileSync } from 'node:fs';
import { PerformanceObserver } from 'node:perf_hooks';
import * as _nv from '@nativeview/host';
import {
  BenchRustClient,
  type BenchPod,
  type BenchRustDirectWasmExports,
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
const rawExports = instance.exports as unknown as BenchRustDirectWasmExports & { nv_bench_rust_allocs(): bigint };
let wasmAllocs = 0;
const rust = BenchRustClient.fromWasm(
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
  rustAllocsPerCall: number;
  gcs: number;
  iters: number;
}[] = [];
for (const c of cases) {
  c.verify();
  const timeIters = iterations(c.payload, 256 << 20, 200, 1_000_000);
  // V8 collects on its own once 32 MiB of `ArrayBuffer`s arrived since the last collection, however
  // large the semi-space is: a window stays below that.
  const allocIters = iterations(c.payload, 16 << 20, 16, 100_000);
  for (let i = 0; i < Math.min(timeIters, 20_000); i += 1) blackhole = c.run();

  // Median of 5 timed windows: one scheduler hiccup does not move the result.
  const windows: number[] = [];
  const perWindow = Math.max(1, Math.floor(timeIters / 5));
  for (let w = 0; w < 5; w += 1) {
    gc();
    const t0 = process.hrtime.bigint();
    for (let i = 0; i < perWindow; i += 1) blackhole = c.run();
    windows.push(Number(process.hrtime.bigint() - t0) / perWindow);
  }
  windows.sort((a, b) => a - b);
  const nsPerCall = windows[2]!;

  for (let attempt = 1; ; attempt += 1) {
    gc();
    await flushGcEntries();
    await flushGcEntries();
    const gcBefore = gcCount;
    const allocsBefore = wasmAllocs;
    const rustBefore = rawExports.nv_bench_rust_allocs();
    const m0 = process.memoryUsage();
    for (let i = 0; i < allocIters; i += 1) blackhole = c.run();
    const m1 = process.memoryUsage();
    const wasmAllocsPerCall = (wasmAllocs - allocsBefore) / allocIters;
    const rustAllocsPerCall = Number(rawExports.nv_bench_rust_allocs() - rustBefore) / allocIters;
    await flushGcEntries();
    await flushGcEntries();
    const bytes = m1.heapUsed - m0.heapUsed + (m1.arrayBuffers - m0.arrayBuffers);
    const gcs = gcCount - gcBefore;
    // V8 also collects on a timer; a window that caught such a collection is measured again.
    if (gcs > 0 && attempt < 5) continue;
    results.push({
      name: c.name,
      nsPerCall,
      bytesPerCall: bytes / allocIters,
      wasmAllocsPerCall,
      rustAllocsPerCall,
      gcs,
      iters: allocIters,
    });
    break;
  }
}
void blackhole;
check(sinks.liveCount === 0, 'no leaked sink callbacks');
console.log(`NV_BENCH_JSON ${JSON.stringify(results)}`);
