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

test("lin_static patches numeric and handle relocations and lin_slot views linear scalars", () => {
  const rt = loadRuntime();
  const fn = () => 123;
  const sub = rt.lin_static(new Uint8Array([9, 8, 7, 6]), 4);
  const st = rt.lin_static(new Uint8Array([0, 0, 0, 0, 2, 0, 0, 0]), 4, [0, fn, 4, sub]);
  assert.equal(rt.from_handle(rt.DV.getUint32(st, true)), fn);
  assert.equal(rt.DV.getUint32(st + 4, true), sub + 2);

  // Aligned u32 slot reads/writes linear memory directly and round-trips through handle_of.
  const p = rt.lin_alloc(16, 8);
  rt.DV.setUint32(p, 0x12345678, true);
  const slot = rt.lin_slot(p, "u32");
  assert.equal(slot.buf[slot.off], 0x12345678);
  slot.buf[slot.off] = 0xdeadbeef;
  assert.equal(rt.DV.getUint32(p, true), 0xdeadbeef);
  assert.equal(rt.handle_of(slot), p);

  // Bool slot reads/writes booleans over U8.
  rt.U8[p + 4] = 1;
  const bSlot = rt.lin_slot(p + 4, "bool");
  assert.equal(bSlot.buf[bSlot.off], true);
  bSlot.buf[bSlot.off] = false;
  assert.equal(rt.U8[p + 4], 0);
  assert.equal(rt.handle_of(bSlot), p + 4);

  // Unaligned u32 slot falls back to DataView proxy.
  rt.DV.setUint32(p + 1, 0xabcdef01, true);
  const uSlot = rt.lin_slot(p + 1, "u32");
  assert.equal(uSlot.buf[uSlot.off], 0xabcdef01);
  assert.equal(rt.handle_of(uSlot), p + 1);
  rt.lin_dealloc(p, 16, 8);
});

test("subslice, lin_obj_get/set across lin_copy, lin_compare_bytes on slots, from_handle_slot, typed copy_nonoverlapping", () => {
  const rt = loadRuntime();

  // subslice on linear slice and JS array slice.
  const p = rt.lin_alloc(16, 4);
  const linSlice = { buf: rt.U8, off: p, len: 4 };
  const sub1 = rt.subslice(linSlice, 1, 1, true, 4);
  assert.equal(sub1.buf, rt.U8);
  assert.equal(sub1.off, p + 4);
  assert.equal(sub1.len, 2);
  const sub2 = rt.subslice(linSlice, 1, 3, false, 4);
  assert.equal(sub2.buf, rt.U8);
  assert.equal(sub2.off, p + 4);
  assert.equal(sub2.len, 2);
  const arr = [10, 20, 30, 40];
  const jsSlice = { buf: arr, off: 0, len: 4 };
  const sub3 = rt.subslice(jsSlice, 1, 1, true, 4);
  assert.equal(sub3.buf, arr);
  assert.equal(sub3.off, 1);
  assert.equal(sub3.len, 2);

  // lin_obj_get/set preserved across lin_copy.
  const q = rt.lin_alloc(16, 4);
  const tagObj = { tag: "hello" };
  rt.lin_obj_set(p + 4, tagObj);
  rt.lin_copy(q, p, 16);
  assert.equal(rt.lin_obj_get(q + 4), tagObj);

  // lin_compare_bytes accepts both linear addresses and JS byte slots.
  const sA = rt.str_bytes("span");
  const sB = rt.str_bytes("span");
  const sC = rt.str_bytes("area");
  assert.equal(rt.lin_compare_bytes(sA, sB, 4), 0);
  assert.ok(rt.lin_compare_bytes(sA, sC, 4) > 0);

  // from_handle_slot wraps linear addresses as typed slots and passes through object handles.
  rt.U8[p] = 1;
  const bSlot = rt.from_handle_slot(p, "bool");
  assert.equal(bSlot.buf[bSlot.off], true);
  const h = rt.handle_of(tagObj);
  assert.equal(rt.from_handle_slot(h, "bool"), tagObj);

  // copy_nonoverlapping with scalar kind converts between linear U8 and JS Array.
  rt.DV.setUint32(p, 10, true);
  rt.DV.setUint32(p + 4, 0x2bd7ea9e, true);
  rt.DV.setUint32(p + 8, 0xf26fa67f, true);
  const dstArr = [0, 0, 0];
  rt.copy_nonoverlapping({ buf: dstArr, off: 0 }, { buf: rt.U8, off: p }, 3, undefined, "u32");
  assert.deepEqual(dstArr, [10, 0x2bd7ea9e, 0xf26fa67f]);
  rt.copy_nonoverlapping({ buf: rt.U8, off: q }, { buf: dstArr, off: 0 }, 3, undefined, "u32");
  assert.equal(rt.DV.getUint32(q + 4, true), 0x2bd7ea9e);
  assert.equal(rt.DV.getUint32(q + 8, true), 0xf26fa67f);

  rt.lin_dealloc(p, 16, 4);
  rt.lin_dealloc(q, 16, 4);
});
