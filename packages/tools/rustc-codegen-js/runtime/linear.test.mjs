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
    atob,
  };
  ctx.globalThis = ctx;
  vm.createContext(ctx);
  for (const part of ["core", "pointer", "runs", "casts", "text", "heap", "host", "hmap", "linear", "linear_views"]) {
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

  // b64, b64a, bitreverse, copysign, float bit_cast, and Uint8Array helpers.
  assert.deepEqual([...rt.b64("SGVsbG8=")], [72, 101, 108, 108, 111]);
  const arrB64 = rt.b64a("SGVsbG8=");
  assert.ok(Array.isArray(arrB64));
  assert.deepEqual(arrB64, [72, 101, 108, 108, 111]);
  const u8Utf8 = rt.utf8("hello");
  assert.ok(u8Utf8 instanceof Uint8Array);
  assert.deepEqual([...u8Utf8], [104, 101, 108, 108, 111]);
  const u8Copy = rt.shallow_copy(u8Utf8);
  assert.ok(u8Copy instanceof Uint8Array && u8Copy !== u8Utf8);
  rt.overwrite(u8Copy, new Uint8Array([1, 2, 3, 4, 5]));
  assert.deepEqual([...u8Copy], [1, 2, 3, 4, 5]);
  assert.deepEqual([...u8Utf8], [104, 101, 108, 108, 111]);
  assert.equal(rt.f32_u32(1.0), 0x3f800000);
  assert.equal(rt.f32_i32(-0.0), -0x80000000);
  assert.ok(Object.is(rt.u32_f32(0x80000000), -0.0));
  assert.equal(rt.f64_u64(1.0), 0x3ff0000000000000n);
  assert.equal(rt.f64_i64(-0.0), -0x8000000000000000n);
  assert.ok(Object.is(rt.u64_f64(0x8000000000000000n), -0.0));
  assert.ok(Number.isNaN(rt.u64_f64(-1n)));
  assert.equal(rt.u64_f64(undefined), 0);

  // P0 #1: Promoted Uint8Array buffers must reflect linear mutations across linCopy,
  // fromHandle, read_u64, and lin_array_view.
  const u8Src = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]);
  const u8Slot = { buf: u8Src, off: 0 };
  const hBefore = rt.handle_of(u8Slot);
  const linAddr = rt.to_linear(u8Slot, 8);
  rt.DV.setBigUint64(linAddr, 0x0807060504030201n, true);
  assert.equal(rt.from_handle(hBefore), linAddr);
  assert.equal(rt.read_u64(u8Slot), 0x0807060504030201n);
  assert.equal(rt.lin_array_view(u8Slot, 8, "u8", 8), linAddr);
  const copyDst = rt.lin_alloc(8, 8);
  rt.lin_copy(copyDst, u8Slot, 8);
  assert.equal(rt.DV.getBigUint64(copyDst, true), 0x0807060504030201n);
  rt.lin_dealloc(copyDst, 8, 8);

  // P1 #3: unscale must not misclassify a boxed Uint8Array as a struct object.
  const boxedU8 = { buf: [new Uint8Array(8)], off: 0, sc: 8 };
  assert.throws(() => rt.unscale(boxedU8, 4, null), /byte view of 8-byte elements/);
  const fieldU8 = { buf: new Uint8Array(8), off: "0", sc: 4, bo: 0 };
  assert.throws(() => rt.unscale(fieldU8, 8, null), /byte view of 4-byte elements/);

  // P1 #4: Reloading core.js in the same plain-script global scope must not throw SyntaxError.
  const reloadCtx = {
    console, TextEncoder, TextDecoder, ArrayBuffer, DataView,
    Uint8Array, Int8Array, Uint16Array, Int16Array, Uint32Array, Int32Array,
    Float32Array, Float64Array, BigInt64Array, BigUint64Array,
    Map, Set, WeakMap, WeakSet, Proxy, Reflect, BigInt, Number, Math, Object, Array, String, Error,
    atob,
  };
  reloadCtx.globalThis = reloadCtx;
  vm.createContext(reloadCtx);
  const coreSrc = fs.readFileSync(path.join(dir, "core.js"), "utf8");
  vm.runInContext(coreSrc, reloadCtx);
  vm.runInContext(coreSrc, reloadCtx);
  assert.equal(reloadCtx.__rt.f32_u32(1.0), 0x3f800000);
  assert.equal(rt.bitreverse(0b10110000, 8), 0b00001101);
  assert.equal(rt.bitreverse(0x80000001, 32), 0x80000001);
  assert.equal(rt.bitreverse(1n, 64), 1n << 63n);
  assert.equal(rt.copysign(3.5, -1), -3.5);
  assert.equal(rt.copysign(-3.5, 1), 3.5);
  assert.ok(Object.is(rt.copysign(0, -0), -0));
  assert.equal(rt.pow(10, 2), 100);
  assert.equal(rt.powf(2, 3), 8);
  assert.equal(rt.hypot(3, 4), 5);
  assert.equal(rt.hypotf(3, 4), 5);
  assert.equal(rt.atan2(0, 1), 0);
});

test("from_handle high-bit sentinels, lin_slot('str'), and ptrOff heap-block promotion", () => {
  const rt = loadRuntime();

  // High-bit sentinel addresses (e.g. rc::Weak::new uses usize::MAX = 0xffffffff).
  assert.equal(rt.from_handle(0xffffffff), 0xffffffff);
  assert.equal(rt.from_handle(0x80000000), 0x80000000);

  // lin_slot(addr, "str") decodes a linear fat &str {ptr, len} into a 1-slot JS string box.
  const textBytes = new TextEncoder().encode("nativeview");
  const strBuf = rt.lin_alloc(textBytes.length, 1);
  rt.U8.set(textBytes, strBuf);
  const fatAddr = rt.lin_alloc(8, 4);
  rt.DV.setUint32(fatAddr, strBuf, true);
  rt.DV.setUint32(fatAddr + 4, textBytes.length, true);
  const strSlot = rt.lin_slot(fatAddr, "str");
  assert.equal(strSlot.buf[strSlot.off], "nativeview");
  rt.lin_dealloc(fatAddr, 8, 4);
  rt.lin_dealloc(strBuf, textBytes.length, 1);

  // lin_slot passes through existing JS slots and supports "handle" slots for &T in linear memory.
  const existing = { buf: [42], off: 0 };
  assert.equal(rt.lin_slot(existing, "u8"), existing);
  const hp = rt.lin_alloc(4, 4);
  const targetA = { label: "a" };
  const targetB = { label: "b" };
  rt.DV.setUint32(hp, rt.handle_of(targetA), true);
  const hSlot = rt.lin_slot(hp, "handle");
  assert.equal(hSlot.buf[hSlot.off], targetA);
  hSlot.buf[hSlot.off] = targetB;
  assert.equal(rt.from_handle(rt.DV.getUint32(hp, true)), targetB);
  assert.equal(rt.handle_of(hSlot), hp);
  rt.lin_dealloc(hp, 4, 4);

  // ptrOff promotes an Object-model byte heap block to linear memory during lin_copy.
  const heapPtr = rt.alloc(4, 1);
  heapPtr.buf[0] = 0xde;
  heapPtr.buf[1] = 0xad;
  heapPtr.buf[2] = 0xbe;
  heapPtr.buf[3] = 0xef;
  const dst = rt.lin_alloc(4, 4);
  rt.lin_copy(dst, heapPtr, 4);
  assert.deepEqual([...rt.U8.slice(dst, dst + 4)], [0xde, 0xad, 0xbe, 0xef]);
  rt.lin_dealloc(dst, 4, 4);

  // slice() over a scaled u32 pointer (e.g. *const [u32] as *const u8) unpacks little-endian bytes.
  const words = [0x61746164, 0x0000766e]; // "data", "nv\0\0"
  const scaled = rt.scale({ buf: words, off: 0 }, 4);
  const byteSlice = rt.slice(scaled, 6);
  assert.equal(rt.as_str(byteSlice), "datanv");

  // slice() over a dangling alignment (0 < addr < 4096) with len=0 preserves a valid empty buffer.
  const danglingSlice = rt.slice(4, 0);
  assert.ok(Array.isArray(danglingSlice.buf));
  assert.equal(danglingSlice.off, 0);
  assert.equal(danglingSlice.len, 0);
  assert.equal(rt.ptr_eq({ buf: danglingSlice.buf, off: 0 }, { buf: danglingSlice.buf, off: 0 }), true);

  // copy(dst, src, count) handles zero-count copies and overlapping Object-model slices.
  const arr = [{ id: 1 }, { id: 2 }, { id: 3 }, { id: 4 }];
  rt.copy({ buf: arr, off: 1 }, { buf: arr, off: 0 }, 2);
  assert.deepEqual(arr.map((o) => o.id), [1, 1, 2, 4]);
  rt.copy(4, 4, 0);

  // scale() on linear U8 and U32 views preserves the real linear byte address.
  const linWords = rt.lin_alloc(8, 4);
  rt.DV.setUint32(linWords, 0x61746164, true);
  assert.equal(rt.scale({ buf: rt.U8, off: linWords }, 4), linWords);
  assert.equal(rt.scale({ buf: rt.U32, off: linWords >>> 2 }, 4), linWords);
  rt.lin_dealloc(linWords, 8, 4);

  // slice_ptr() on a JS string yields its UTF-8 byte slot (used by str::get_unchecked/trim/split).
  const sp = rt.slice_ptr("/docs/api");
  assert.equal(rt.as_str(rt.slice(rt.offset(sp, 1, 1), 4)), "docs");

  // lin_load_str() honors slice handle's own `.len` over uninitialized stack bytes at addr+4.
  const fatSlot = rt.lin_alloc(8, 4);
  rt.DV.setUint32(fatSlot, rt.handle_of(rt.str_bytes("0 0 24 24")), true);
  rt.DV.setUint32(fatSlot + 4, 9999, true); // stale stack garbage
  assert.equal(rt.lin_load_str(fatSlot), "0 0 24 24");
  rt.lin_dealloc(fatSlot, 8, 4);

  // ptr_off handles any linear TypedArray view (U8/U32) and from_handle preserves non-number values.
  const typedAddr = rt.lin_alloc(16, 4);
  assert.equal(rt.ptr_off({ buf: rt.U8, off: typedAddr, len: 16 }), typedAddr);
  assert.equal(rt.ptr_off({ buf: rt.U32, off: typedAddr >>> 2, len: 4 }), typedAddr);
  const slotVal = { buf: rt.U8, off: typedAddr };
  assert.equal(rt.from_handle(slotVal), slotVal);

  // lin_copy unwraps handle-encoded JS byte array slots (e.g. core::fmt template bytes).
  const tplSlot = { buf: [197, 32, 0, 0, 112, 2, 0], off: 5 };
  const tplHandle = rt.to_linear(tplSlot, 1);
  rt.lin_copy(typedAddr, tplHandle, 2);
  assert.equal(rt.DV.getUint16(typedAddr, true), 2);
  rt.lin_dealloc(typedAddr, 16, 4);
});

test("lin_slice, lin_load_slice (str/slice/handle/bool), slotKey len, unwindow ownership, ptr_eq mixed", () => {
  const rt = loadRuntime();

  // lin_slice over linear i16 and bool views.
  const i16Buf = rt.lin_alloc(8, 2);
  rt.DV.setInt16(i16Buf, -1234, true);
  rt.DV.setInt16(i16Buf + 2, 5678, true);
  const s16 = rt.lin_slice(i16Buf, 2, "i16");
  assert.equal(s16.buf[s16.off], -1234);
  assert.equal(s16.buf[s16.off + 1], 5678);
  assert.equal(s16.len, 2);
  rt.lin_dealloc(i16Buf, 8, 2);

  // lin_load_slice with "str" and "slice" (static &[&str] / &[&[u8]] tables).
  const s0 = rt.lin_static(new Uint8Array([47, 47]), 1); // "//"
  const s1 = rt.lin_static(new Uint8Array([58]), 1); // ":"
  const strTable = rt.lin_static(new Uint8Array([0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0]), 4, [0, s0, 8, s1]);
  const fatStrSlice = rt.lin_alloc(8, 4);
  rt.DV.setUint32(fatStrSlice, strTable, true);
  rt.DV.setUint32(fatStrSlice + 4, 2, true);
  const loadedStrs = rt.lin_load_slice(fatStrSlice, "str");
  assert.equal(loadedStrs.len, 2);
  assert.equal(loadedStrs.buf[loadedStrs.off], "//");
  assert.equal(loadedStrs.buf[loadedStrs.off + 1], ":");
  const loadedSlices = rt.lin_load_slice(fatStrSlice, "slice", "u8");
  assert.equal(loadedSlices.len, 2);
  assert.equal(loadedSlices.buf[0].len, 2);
  assert.equal(loadedSlices.buf[0].buf[loadedSlices.buf[0].off], 47);
  assert.equal(loadedSlices.buf[1].len, 1);
  assert.equal(loadedSlices.buf[1].buf[loadedSlices.buf[1].off], 58);

  // lin_load_slice with "handle" decodes a static &[fn()] table.
  const fnA = () => 1;
  const fnB = () => 2;
  const fnTable = rt.lin_static(new Uint8Array(8), 4, [0, fnA, 4, fnB]);
  rt.DV.setUint32(fatStrSlice, fnTable, true);
  rt.DV.setUint32(fatStrSlice + 4, 2, true);
  const loadedFns = rt.lin_load_slice(fatStrSlice, "handle");
  assert.equal(loadedFns.buf[0], fnA);
  assert.equal(loadedFns.buf[1], fnB);
  rt.lin_dealloc(fatStrSlice, 8, 4);

  // slotKey distinguishes fat slice handles from thin pointer handles at the same offset.
  const shared = [1, 2, 3];
  const thin = { buf: shared, off: 0 };
  const fat = { buf: shared, off: 0, len: 3 };
  assert.notEqual(rt.handle_of(thin), rt.handle_of(fat));
  assert.equal(rt.from_handle(rt.handle_of(thin)).len, undefined);
  assert.equal(rt.from_handle(rt.handle_of(fat)).len, 3);

  // unwindow transfers heap-block ownership from Box<[T; N]> to its inner element array.
  const boxedArr = rt.alloc(8, 4);
  const inner = ["line0", "line1"];
  boxedArr.buf[0] = inner;
  const unwound = rt.unwindow(boxedArr);
  assert.equal(unwound.buf, inner);
  assert.equal(unwound.off, 0);
  rt.dealloc(unwound, 8, 4);

  // ptr_eq compares linear addresses against { buf: U8, off } slots.
  const p = rt.lin_alloc(8, 4);
  assert.equal(rt.ptr_eq(p, { buf: rt.U8, off: p }), true);
  assert.equal(rt.ptr_eq({ buf: rt.U8, off: p }, p), true);
  assert.equal(rt.ptr_eq(p, { buf: rt.U8, off: p + 4 }), false);
  rt.lin_dealloc(p, 8, 4);
});

test("_on_views notifies aliases on init, buffer growth, and late registration", () => {
  const rt = loadRuntime();
  let dv, u8;
  let calls = 0;
  rt._on_views((d, u) => {
    dv = d;
    u8 = u;
    calls += 1;
  });
  assert.equal(calls, 0);
  assert.equal(dv, undefined);

  const s = rt.sp_alloc(16, 4);
  assert.equal(calls, 1);
  assert.equal(dv, rt.DV);
  assert.equal(u8, rt.U8);
  dv.setUint32(s, 0x12345678, true);

  // Force buffer growth -> views must update to the new DataView / Uint8Array.
  const prevDv = dv;
  const big = rt.lin_alloc(512 * 1024, 8);
  assert.ok(calls >= 2);
  assert.notEqual(dv, prevDv);
  assert.equal(dv, rt.DV);
  assert.equal(u8, rt.U8);
  assert.equal(dv.getUint32(s, true), 0x12345678);

  // Late registration after init fires immediately.
  let lateDv;
  rt._on_views((d) => {
    lateDv = d;
  });
  assert.equal(lateDv, rt.DV);
  rt.lin_dealloc(big, 512 * 1024, 8);
});

test("lin_array_view packs JS scalar slices without corrupting Vec<u32> heap blocks and stays zero-copy on linear slices", () => {
  const rt = loadRuntime();
  // Allocate a Vec<u32>-like heap block and retype it via unscale.
  const raw = rt.alloc(40, 4);
  const typed = rt.unscale(raw, 4, null);
  const blk = rt._heap_block(typed.buf);
  assert.equal(blk.es, 4);
  assert.equal(blk.fresh, false);
  const words = [0x11223344, 0x55667788, 0x99aabbcc, 0xddeeff00, 1, 2, 3];
  for (let i = 0; i < words.length; i++) typed.buf[2 + i] = words[i];

  const savedSp = rt.sp;
  const slice = { buf: typed.buf, off: 2, len: 7 };
  const addr = rt.lin_array_view(slice, 7, "u32", 4);
  assert.equal(typeof addr, "number");
  // Source heap block must NOT be promoted/corrupted by byte truncation.
  assert.equal(blk.linear, undefined);
  for (let i = 0; i < words.length; i++) {
    assert.equal(rt.DV.getUint32(addr + i * 4, true), words[i]);
    assert.equal(typed.buf[2 + i], words[i]);
  }
  rt.sp_restore(savedSp);

  // Already-linear slice returns exact byte address with zero stack allocation.
  const lin = rt.lin_alloc(16, 4);
  rt.DV.setUint32(lin + 4, 0xdeadbeef, true);
  const linSlice = rt.lin_slice(lin + 4, 3, "u32");
  const spBefore = rt.sp;
  const direct = rt.lin_array_view(linSlice, 3, "u32", 4);
  assert.equal(direct, lin + 4);
  assert.equal(rt.sp, spBefore);
  rt.lin_dealloc(lin, 16, 4);
});

test("handles stay 8-byte aligned, lin_load_fat/lin_store_fat round-trip fat ptrs, and try_linear detects non-linear cells", () => {
  const rt = loadRuntime();
  for (let i = 0; i < 8; i++) {
    const o = { i };
    const h = rt.handle_of(o);
    assert.equal(h & 7, 0, "handle must stay 8-byte aligned for tagged pointers");
    assert.equal(rt.from_handle(h), o);
  }
  const slot = rt.sp_alloc(8, 4);
  const vtable = [() => 1, () => 2];
  const linObj = rt.lin_alloc(16, 4);
  rt.lin_store_fat(slot, { ptr: linObj, meta: vtable });
  const loaded = rt.lin_load_fat(slot);
  assert.equal(loaded.ptr, linObj);
  assert.equal(loaded.meta, vtable);
  assert.equal(rt.try_linear(linObj, 4), linObj);
  assert.equal(rt.try_linear({ buf: [loaded], off: 0 }, 4), -1);
  const u64Slot = rt.lin_slot(linObj, "u64");
  const u32Slot = rt.lin_slot(u64Slot, "u32");
  u32Slot.buf[u32Slot.off] = 0x12345678;
  assert.equal(rt.DV.getUint32(linObj, true), 0x12345678);
  assert.equal(rt.to_linear(u64Slot, 8), linObj);
  const objSlot = { buf: [42n], off: 0 };
  assert.equal(rt.lin_slot(objSlot, "u32"), objSlot);
  rt.lin_dealloc(linObj, 16, 4);
});

test("lin_tag_slot, lin_zst_enum, box_new, and rc_from_raw preserve linear/Object semantics", () => {
  const rt = loadRuntime();
  // Distinct RcInner objects compare unequal before linear init (`__rt.U8 === undefined`).
  const rcA = rt.box_new({ strong: 1, weak: 1, value: { id: 1 } });
  const rcB = rt.box_new({ strong: 1, weak: 1, value: { id: 1 } });
  assert.equal(rt.ptr_eq(rcA.buf[0], rcB.buf[0]), false);
  assert.equal(rt.ptr_eq(rcA.buf[0], rcA.buf[0]), true);

  // Rc::from_raw recovers sized RcInner, slice-tail RcInner<[T]>, and dyn payload via _rc_of.
  const fieldPtr = { buf: rcA.buf[0], off: "value" };
  assert.equal(rt.rc_from_raw(fieldPtr, 8), rcA);
  const dynPtr = { ptr: rcA.buf[0].value, meta: ["vtable"] };
  const recoveredDyn = rt.rc_from_raw(dynPtr, 8);
  assert.equal(recoveredDyn.ptr, rcA);
  assert.deepEqual(recoveredDyn.meta, ["vtable"]);
  const sliceBuf = [{ strong: 1, weak: 1 }, 10, 20, 30];
  const recoveredSlice = rt.rc_from_raw({ buf: sliceBuf, off: 1, len: 3 }, 8);
  assert.equal(recoveredSlice.ptr.buf, sliceBuf);
  assert.equal(recoveredSlice.ptr.off, 0);
  assert.equal(recoveredSlice.meta, 3);

  // Linear fieldless and ZST-field enum views read/write linear memory and survive overwrite/copy.
  const mem = rt.lin_alloc(8, 4);
  rt.U8[mem] = 1;
  rt.U8[mem + 1] = 0;
  const tagSlot = rt.lin_tag_slot(mem, ["Disposed", "WrongRuntime", "CycleDetected"]);
  assert.equal(tagSlot.buf[tagSlot.off], "WrongRuntime");
  tagSlot.buf[tagSlot.off] = "CycleDetected";
  assert.equal(rt.U8[mem], 2);
  assert.equal(rt.to_linear(tagSlot, 1), mem);
  assert.equal(rt.ptr_eq(tagSlot, mem), true);

  const zstView = rt.lin_zst_enum(mem + 1, ["Ok", "Err"]);
  assert.equal(zstView.TAG, "Ok");
  rt.overwrite(zstView, { TAG: "Err" });
  assert.equal(rt.U8[mem + 1], 1);
  assert.equal(zstView.TAG, "Err");
  const copied = rt.shallow_copy(zstView);
  assert.equal(copied.TAG, "Err");
  assert.deepEqual(Object.keys(copied), ["TAG"]);
  assert.equal(copied._enumLinAddr, undefined);
  assert.equal(rt.rc_from_raw(mem + 8, 8), mem);

  // 1-byte Niche enum view (`Result<(), ReactiveError>`, `Option<bool>`, `Option<i8>`).
  rt.U8[mem + 2] = 2; // Ok(())
  const resView = rt.lin_niche_enum(
    mem + 2,
    ["Ok", "Err"],
    1,
    0,
    0,
    2,
    "_0",
    "tag",
    ["Disposed", "WrongRuntime"],
  );
  assert.equal(resView.TAG, "Ok");
  assert.equal(resView._0, undefined);
  rt.overwrite(resView, { TAG: "Err", _0: "WrongRuntime" });
  assert.equal(rt.U8[mem + 2], 1);
  assert.equal(resView.TAG, "Err");
  assert.equal(resView._0, "WrongRuntime");
  resView._0 = "Disposed";
  assert.equal(rt.U8[mem + 2], 0);
  const resCopy = rt.shallow_copy(resView);
  assert.equal(resCopy.TAG, "Err");
  assert.equal(resCopy._0, "Disposed");
  assert.deepEqual(Object.keys(resCopy), ["TAG", "_0"]);
  assert.equal(resCopy._enumLinAddr, undefined);
  assert.equal(resCopy._enumWrite, undefined);
  rt.overwrite(resView, { TAG: "Ok", _0: undefined });
  assert.equal(rt.U8[mem + 2], 2);
  assert.equal(resView.TAG, "Ok");
  assert.equal(rt.to_linear(rt.box(resView), 1), mem + 2);

  rt.U8[mem + 3] = 2; // Option<bool>::None
  const optBool = rt.lin_niche_enum(mem + 3, ["None", "Some"], 1, 0, 0, 2, "_0", "bool");
  assert.equal(optBool.TAG, "None");
  assert.equal(optBool._0, undefined);
  rt.overwrite(optBool, { TAG: "Some", _0: true });
  assert.equal(rt.U8[mem + 3], 1);
  assert.equal(optBool.TAG, "Some");
  assert.equal(optBool._0, true);
  optBool._0 = false;
  assert.equal(rt.U8[mem + 3], 0);
  assert.equal(optBool._0, false);

  // Direct load/store helpers for 1-byte Niche and Single scalar enums.
  rt.lin_store_niche(mem + 4, { TAG: "Err", _0: "WrongRuntime" }, ["Ok", "Err"], 1, 0, 0, 2, "_0", "tag", ["Disposed", "WrongRuntime"]);
  assert.equal(rt.U8[mem + 4], 1);
  const loadedErr = rt.lin_load_niche(mem + 4, ["Ok", "Err"], 1, 0, 0, 2, "_0", "tag", ["Disposed", "WrongRuntime"]);
  assert.equal(loadedErr.TAG, "Err");
  assert.equal(loadedErr._0, "WrongRuntime");
  rt.lin_store_niche(mem + 4, { TAG: "Ok" }, ["Ok", "Err"], 1, 0, 0, 2, "_0", "tag", ["Disposed", "WrongRuntime"]);
  assert.equal(rt.U8[mem + 4], 2);
  const loadedOk = rt.lin_load_niche(mem + 4, ["Ok", "Err"], 1, 0, 0, 2, "_0", "tag", ["Disposed", "WrongRuntime"]);
  assert.equal(loadedOk.TAG, "Ok");
  assert.equal(loadedOk._0, undefined);

  // Single-variant (`Result<Infallible, ReactiveError>`, nStart = -1).
  rt.lin_store_niche(mem + 5, { TAG: "Err", _0: "Disposed" }, ["Ok", "Err"], 1, -1, -1, 0, "_0", "tag", ["Disposed", "WrongRuntime"]);
  assert.equal(rt.U8[mem + 5], 0);
  const singleView = rt.lin_niche_enum(mem + 5, ["Ok", "Err"], 1, -1, -1, 0, "_0", "tag", ["Disposed", "WrongRuntime"]);
  assert.equal(singleView.TAG, "Err");
  assert.equal(singleView._0, "Disposed");

  rt.lin_dealloc(mem, 8, 4);
});

test("integer-tag ($) linear enum views, clone_val, and compact trap helper u()", () => {
  const rt = loadRuntime();
  assert.throws(() => rt.u(), /unreachable/);

  // Deep clone pure-value trees without aliasing nested structs/arrays.
  const orig = { a: 1, nested: { b: [2, { c: 3 }] }, s: "hi", u: undefined };
  const cloned = rt.clone_val(orig);
  assert.equal(cloned.a, 1);
  assert.equal(cloned.nested.b[0], 2);
  assert.equal(cloned.nested.b[1].c, 3);
  assert.equal(cloned.s, "hi");
  assert.equal(cloned.u, undefined);
  cloned.nested.b[1].c = 99;
  assert.equal(orig.nested.b[1].c, 3);
  assert.equal(rt.clone_val(undefined), undefined);
  assert.equal(rt.clone_val(42), 42);

  const mem = rt.lin_alloc(8, 4);
  rt.U8[mem] = 1;
  rt.U8[mem + 1] = 0;
  const tagSlot = rt.lin_tag_slot(mem, null);
  assert.equal(tagSlot.buf[tagSlot.off], 1);
  tagSlot.buf[tagSlot.off] = 2;
  assert.equal(rt.U8[mem], 2);

  const zstView = rt.lin_zst_enum(mem + 1, null);
  assert.equal(zstView.$, 0);
  rt.overwrite(zstView, { $: 1 });
  assert.equal(rt.U8[mem + 1], 1);
  assert.equal(zstView.$, 1);
  assert.deepEqual([...Object.keys(rt.shallow_copy(zstView))], ["$"]);

  rt.U8[mem + 2] = 2;
  const resView = rt.lin_niche_enum(mem + 2, null, 1, 0, 0, 2, "_0", "tag", null);
  assert.equal(resView.$, 0);
  assert.equal(resView._0, undefined);
  rt.overwrite(resView, { $: 1, _0: 1 });
  assert.equal(rt.U8[mem + 2], 1);
  assert.equal(resView.$, 1);
  assert.equal(resView._0, 1);
  const loaded = rt.lin_load_niche(mem + 2, null, 1, 0, 0, 2, "_0", "tag", null);
  assert.equal(loaded.$, 1);
  assert.equal(loaded._0, 1);

  rt.lin_dealloc(mem, 8, 4);

  // tail_rec preserves uninitialized / primitive `{ buf, off }` slots so `unref` can write back.
  const uninitSlot = { buf: [undefined], off: 0 };
  assert.equal(rt.tail_rec(uninitSlot), uninitSlot);
  assert.equal(rt.unref(rt.tail_rec(uninitSlot)), uninitSlot);
  const objVal = { a: 1 };
  const objSlot = { buf: [objVal], off: 0 };
  assert.equal(rt.tail_rec(objSlot), objVal);
  assert.equal(rt.unref(objVal), objSlot);
});

test("hmap runtime helpers handle Tier 1 direct ops, Tier 2 collisions, tokens, and TypeId", () => {
  const rt = loadRuntime();
  const m = rt.hmap_new();
  assert.equal(rt.hmap_len(m), 0);
  const p1 = rt.box_new(["a", 1]);
  const p2 = rt.box_new(["b", 2]);
  const p3 = rt.box_new(["a", 3]);
  assert.equal(rt.hmap_dset(m, "a", p1), 0);
  assert.equal(rt.hmap_dset(m, "b", p2), 0);
  assert.equal(rt.hmap_len(m), 2);
  assert.equal(rt.hmap_dget(m, "a"), p1);
  assert.equal(rt.hmap_dget(m, "missing"), 0);
  assert.equal(rt.hmap_dset(m, "a", p3), p1);
  assert.equal(rt.hmap_len(m), 2);
  assert.equal(rt.hmap_ddel(m, "a"), p3);
  assert.equal(rt.hmap_len(m), 1);

  // Token-wrapped negative and high-bit numeric keys survive linear handleOf round-trip.
  const negTok = rt.hmap_wrap_key(-1);
  const hiTok = rt.hmap_wrap_key(0x80000001);
  const negH = rt.handle_of(negTok);
  const hiH = rt.handle_of(hiTok);
  assert.equal(rt.from_handle(negH).k, -1);
  assert.equal(rt.from_handle(hiH).k, 0x80000001);
  rt.hmap_dset_tok(m, rt.from_handle(negH), p1);
  assert.equal(rt.hmap_dget(m, -1), p1);
  assert.equal(rt.hmap_ddel_tok(m, rt.from_handle(negH)), p1);

  // Tier 2 hash collisions (single -> array -> splice -> collapse to single -> delete).
  const t2 = rt.hmap_new();
  assert.equal(rt.hmap_bpush(t2, 99n, p1), 0);
  assert.equal(rt.hmap_blen(t2, 99n), 1);
  assert.equal(rt.hmap_bget(t2, 99n, 0), p1);
  assert.equal(rt.hmap_bpush(t2, 99n, p2), 1);
  assert.equal(rt.hmap_bpush(t2, 99n, p3), 2);
  assert.equal(rt.hmap_blen(t2, 99n), 3);
  assert.equal(rt.hmap_len(t2), 3);
  assert.equal(rt.hmap_bdel(t2, 99n, 1), p2);
  assert.equal(rt.hmap_blen(t2, 99n), 2);
  rt.hmap_del_kp(t2, 99n, p1);
  assert.equal(rt.hmap_blen(t2, 99n), 1);
  assert.equal(rt.hmap_bget(t2, 99n, 0), p3);
  assert.equal(rt.hmap_bdel(t2, 99n, 0), p3);
  assert.equal(rt.hmap_len(t2), 0);

  // TypeId key extraction matches across Object model and linear memory.
  const linTid = rt.lin_alloc(16, 4);
  rt.DV.setUint32(linTid, 0x11223344, true);
  rt.DV.setUint32(linTid + 4, 0x55667788, true);
  rt.DV.setUint32(linTid + 8, 0x99aabbcc, true);
  rt.DV.setUint32(linTid + 12, 0xddeeff01, true);
  const objTid = { data: [0x11223344, 0x55667788, 0x99aabbcc, 0xddeeff01] };
  assert.equal(rt.hmap_typeid(linTid), rt.hmap_typeid(objTid));
  rt.lin_dealloc(linTid, 16, 4);
});

test("chunk_slice Object-model chunk views support aliasing, overwrite, copy isolation, unwindow, and addr", () => {
  const rt = loadRuntime();
  const flat = [10, 20, 30, 40, 50, 60, 70];
  const win = { buf: flat, off: 1, w: 2 };
  const chunks = rt.chunk_slice(win, 3, 2);
  assert.equal(chunks.len, 3);
  assert.equal(chunks.off, 0);
  // Read through chunk view
  assert.deepEqual(Array.from(chunks.buf[0]), [20, 30]);
  assert.deepEqual(Array.from(chunks.buf[2]), [60, 70]);
  // Element write aliases backing buffer
  chunks.buf[1][0] = 44;
  assert.equal(flat[3], 44);
  // Whole-chunk overwrite preserves accessors and updates backing buffer
  rt.overwrite(chunks.buf[1], [45, 55]);
  assert.equal(flat[3], 45);
  assert.equal(flat[4], 55);
  // Accessors still live after overwrite
  chunks.buf[1][1] = 56;
  assert.equal(flat[4], 56);
  // read_array produces an independent copy (does not alias backing buffer)
  const copy = rt.read_array({ buf: chunks.buf, off: 0 }, 2);
  copy[0] = 999;
  assert.equal(flat[1], 20);
  // write_array writes through to backing buffer
  rt.write_array({ buf: chunks.buf, off: 2 }, [61, 71]);
  assert.equal(flat[5], 61);
  assert.equal(flat[6], 71);
  // unwindow restores original flat buffer + offset (as_flattened)
  const unwound = rt.unwindow({ buf: chunks.buf, off: 1 });
  assert.equal(unwound.buf, flat);
  assert.equal(unwound.off, 3);
  // Synthetic address matches flat pointer at same element
  assert.equal(rt.addr({ buf: chunks.buf, off: 1 }, 8), rt.addr({ buf: flat, off: 3 }, 4));

  // Scale/unscale on field slot and prefix-header round-trip
  const container = { ops: { abi_version: 1, host_ctx: 42 }, drop_arg: 7 };
  const boxSlot = rt.box_new(container);
  const opsPtr = { buf: container, off: "ops" };
  const erased = rt.scale(opsPtr, 64);
  assert.equal(erased.off, "ops");
  assert.equal(erased.bo, 0);
  const hdrPtr = rt.unscale(erased, 24, null);
  assert.equal(hdrPtr.buf[hdrPtr.off].abi_version, 1);
  const recoveredBox = rt.unscale(erased, 80, null);
  assert.equal(recoveredBox, boxSlot);
});

test("_put rebinds real array elements without mutating shared &T objects in place", () => {
  const rt = loadRuntime();
  const a = { id: "a", val: 10 };
  const b = { id: "b", val: 20 };
  // Real buffer (e.g. Vec<&Entry> / sort scratch): shifting b over a must rebind the slot,
  // leaving the saved reference to `a` untouched.
  const buf = [b, a];
  const saved = [buf[1]];
  rt.copy_nonoverlapping({ buf, off: 1 }, { buf, off: 0 }, 1);
  assert.equal(buf[1], b);
  assert.equal(saved[0], a);
  assert.equal(a.val, 10);
  rt.copy_nonoverlapping({ buf, off: 0 }, { buf: saved, off: 0 }, 1);
  assert.equal(buf[0], a);
  assert.equal(buf[1], b);

  // Boxed local (`__rt.box`): overwriting through the box still updates the local object in place.
  const local = { id: "old", val: 1 };
  const boxed = rt.box(local);
  rt.copy_nonoverlapping(boxed, { buf: [{ id: "new", val: 2 }], off: 0 }, 1);
  assert.equal(local.id, "new");
  assert.equal(local.val, 2);
});

test("swap leaves two places with two objects, whichever of them are boxed", () => {
  const rt = loadRuntime();
  const clone = (v) => ({ ...v });
  const places = {
    field: (v) => ({ buf: { data: v }, off: "data" }),
    element: (v) => ({ buf: [null, v], off: 1 }),
    boxed: (v) => rt.box(v),
  };
  for (const [xk, makeX] of Object.entries(places)) {
    for (const [yk, makeY] of Object.entries(places)) {
      const a = { n: 1 };
      const b = { n: 2 };
      const x = makeX(a);
      const y = makeY(b);
      const read = (p) => p.buf[p.off];
      for (const [nx, ny] of [[2, 1], [1, 2], [2, 1]]) {
        rt.swap(x, y, clone);
        assert.deepEqual([read(x).n, read(y).n], [nx, ny], `${xk}/${yk}`);
        assert.notEqual(read(x), read(y), `${xk}/${yk} share one object`);
      }
      // A write to one place does not reach the other, and a boxed local keeps its object.
      read(x).n = 9;
      assert.equal(read(y).n, 1);
      if (xk === "boxed") assert.equal(read(x), a);
      if (yk === "boxed") assert.equal(read(y), b);
    }
  }
});

test("swap exchanges scalars", () => {
  const rt = loadRuntime();
  const x = { buf: [1], off: 0 };
  const y = { buf: [2], off: 0 };
  rt.swap(x, y);
  assert.deepEqual([x.buf[0], y.buf[0]], [2, 1]);
});

test("offset preserves window slot width and advances by count * w", () => {
  const rt = loadRuntime();
  const buf = [10, 20, 30, 40, 50, 60, 70, 80];
  const win0 = { buf, off: 0, w: 4 };
  const win1 = rt.offset(win0, 1, 4);
  assert.equal(win1.buf, buf);
  assert.equal(win1.off, 4);
  assert.equal(win1.w, 4);
  assert.deepEqual(rt.read_array(win1, 4), [50, 60, 70, 80]);
  rt.write_array(win1, [55, 65, 75, 85]);
  assert.deepEqual(buf, [10, 20, 30, 40, 55, 65, 75, 85]);
});
