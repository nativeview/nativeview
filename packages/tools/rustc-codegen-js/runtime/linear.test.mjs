import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const dir = path.dirname(new URL(import.meta.url).pathname);

function loadRuntime() {
  const ctx = {
    console,
    ArrayBuffer,
    Uint8Array,
    Int32Array,
    Uint32Array,
    Float32Array,
    Float64Array,
    DataView,
    Map,
    Set,
    WeakMap,
    WeakSet,
    BigInt,
    Error,
    Math,
    Number,
    Object,
    Array,
    String,
    TextEncoder,
    TextDecoder,
  };
  ctx.globalThis = ctx;
  vm.createContext(ctx);
  for (const part of ["core", "pointer", "runs", "casts", "text", "heap", "host", "linear"]) {
    const src = fs.readFileSync(path.join(dir, `${part}.js`), "utf8");
    vm.runInContext(src, ctx, { filename: `${part}.js` });
  }
  return ctx.__rt;
}

test("lazy init allocates no ArrayBuffer until first linear op", () => {
  const rt = loadRuntime();
  assert.equal(rt.U8, undefined);
  const p = rt.lin_alloc(16, 8);
  assert.ok(rt.U8 instanceof Uint8Array);
  assert.ok(p >= 4096 + 1024 * 1024);
  assert.equal(p % 8, 0);
});

test("alignment, coalescing, reuse, and double-free guard", () => {
  const rt = loadRuntime();
  const a = rt.lin_alloc(24, 16);
  const b = rt.lin_alloc(32, 32);
  const c = rt.lin_alloc(16, 8);
  assert.equal(a % 16, 0);
  assert.equal(b % 32, 0);
  assert.equal(c % 8, 0);
  assert.ok(b >= a + 24);
  assert.ok(c >= b + 32);

  rt.lin_dealloc(b, 32, 32);
  rt.lin_dealloc(a, 24, 16);
  // Coalesced [a .. c) should satisfy a 48-byte aligned request before c.
  const d = rt.lin_alloc(48, 16);
  assert.equal(d, a);

  assert.throws(() => rt.lin_dealloc(b, 32, 32), /does not name a live allocation/);
  rt.lin_dealloc(d, 48, 16);
  rt.lin_dealloc(c, 16, 8);
});

test("realloc grows in place, shrinks, and relocates while preserving bytes", () => {
  const rt = loadRuntime();
  const p = rt.lin_alloc_zeroed(16, 8);
  for (let i = 0; i < 16; i++) rt.U8[p + i] = i + 1;

  // At frontier -> grows in place.
  const p2 = rt.lin_realloc(p, 16, 8, 64);
  assert.equal(p2, p);
  for (let i = 0; i < 16; i++) assert.equal(rt.U8[p2 + i], i + 1);

  // Pin frontier with another block so next growth relocates.
  const pin = rt.lin_alloc(16, 8);
  const p3 = rt.lin_realloc(p2, 64, 8, 256);
  assert.notEqual(p3, p2);
  for (let i = 0; i < 16; i++) assert.equal(rt.U8[p3 + i], i + 1);

  // Shrink in place.
  const p4 = rt.lin_realloc(p3, 256, 8, 32);
  assert.equal(p4, p3);
  for (let i = 0; i < 16; i++) assert.equal(rt.U8[p4 + i], i + 1);

  rt.lin_dealloc(p4, 32, 8);
  rt.lin_dealloc(pin, 16, 8);
});

test("buffer growth preserves existing stack and heap contents", () => {
  const rt = loadRuntime();
  const s = rt.sp_alloc(16, 8);
  rt.DV.setUint32(s, 0xdeadbeef, true);
  const h1 = rt.lin_alloc(16, 8);
  rt.DV.setUint32(h1, 0xcafebabe, true);

  // Force multiple doublings past initial 64 KiB heap.
  const big = rt.lin_alloc(512 * 1024, 16);
  assert.equal(big % 16, 0);
  assert.equal(rt.DV.getUint32(s, true), 0xdeadbeef);
  assert.equal(rt.DV.getUint32(h1, true), 0xcafebabe);

  rt.lin_dealloc(big, 512 * 1024, 16);
  rt.lin_dealloc(h1, 16, 8);
});

test("bulk copy (overlapping), write_bytes, compare_bytes, eq, static", () => {
  const rt = loadRuntime();
  const a = rt.lin_static(new Uint8Array([1, 2, 3, 4, 5, 6]), 4);
  rt.lin_copy(a + 2, a, 4);
  assert.deepEqual([...rt.U8.slice(a, a + 6)], [1, 2, 1, 2, 3, 4]);

  const b = rt.lin_alloc(6, 4);
  rt.lin_write_bytes(b, 0x2a, 6);
  assert.deepEqual([...rt.U8.slice(b, b + 6)], [42, 42, 42, 42, 42, 42]);
  assert.ok(rt.lin_compare_bytes(a, b, 6) < 0);
  assert.equal(rt.lin_eq(a, b, 6), false);

  rt.lin_copy(b, a, 6);
  assert.equal(rt.lin_compare_bytes(a, b, 6), 0);
  assert.equal(rt.lin_eq(a, b, 6), true);
});

test("handle table preserves identity for objects, slots, null, dangling, and linear addrs", () => {
  const rt = loadRuntime();
  assert.equal(rt.handle_of(null), 0);
  assert.equal(rt.handle_of(undefined), 0);
  assert.equal(rt.from_handle(0), 0);
  assert.equal(rt.handle_of(4), 4);
  assert.equal(rt.from_handle(4), 4);

  const lin = rt.lin_alloc(8, 8);
  assert.equal(rt.handle_of(lin), lin);
  assert.equal(rt.from_handle(lin), lin);

  const obj = { x: 42 };
  const h1 = rt.handle_of(obj);
  const h2 = rt.handle_of(obj);
  assert.equal(h1, h2);
  assert.ok((h1 & 0x80000000) !== 0);
  assert.equal(rt.from_handle(h1), obj);

  // Two distinct slot records naming the same (buf, off) map to the same handle.
  const buf = [10, 20, 30];
  const s1 = { buf, off: 1 };
  const s2 = { buf, off: 1 };
  const s3 = { buf, off: 2 };
  assert.equal(rt.handle_of(s1), rt.handle_of(s2));
  assert.notEqual(rt.handle_of(s1), rt.handle_of(s3));
  assert.deepEqual(rt.from_handle(rt.handle_of(s1)), s1);
});
