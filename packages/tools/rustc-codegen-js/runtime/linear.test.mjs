import assert from "node:assert/strict";
import test from "node:test";

import { loadContext, loadRuntime } from "./testing.mjs";

test("lazy init allocates no ArrayBuffer until first linear op", () => {
  const rt = loadRuntime();
  assert.equal(rt.U8, undefined);
  const p = rt.lin_alloc(16, 8);
  assert.ok(rt.U8 instanceof Uint8Array);
  assert.ok(p >= 4096 + 1024 * 1024);
  assert.equal(p % 8, 0);
});

test("the reservation never moves, so a slot taken before the heap grew still reaches it", () => {
  const rt = loadRuntime();
  const s = rt.sp_alloc(16, 8);
  const h = rt.lin_alloc(16, 8);
  const slots = [rt.lin_slot(s, "u32"), rt.lin_slot(h, "u64"), rt.lin_slot(h + 9, "u16"), rt.lin_slice(h, 2, "bool")];
  const memory = rt.U8;

  const big = rt.lin_alloc(64 * 1024 * 1024, 16);
  assert.equal(big % 16, 0);
  assert.equal(rt.U8, memory);
  slots[0].buf[slots[0].off] = 0xdeadbeef;
  slots[1].buf[slots[1].off] = 0xcafe_babe_0000_0001n;
  slots[2].buf[slots[2].off] = 0x1234;
  assert.equal(rt.DV.getUint32(s, true), 0xdeadbeef);
  assert.equal(rt.DV.getBigUint64(h, true), 0xcafe_babe_0000_0001n);
  assert.equal(rt.DV.getUint16(h + 9, true), 0x1234);
  assert.equal(slots[3].buf[slots[3].off], true);
  assert.equal(slots[3].buf[slots[3].off + 1], false);

  rt.lin_dealloc(big, 64 * 1024 * 1024, 16);
  rt.lin_dealloc(h, 16, 8);
});

test("an allocation past the reservation is refused and leaves the heap usable", () => {
  const rt = loadRuntime();
  const a = rt.lin_alloc(16, 8);
  assert.throws(() => rt.lin_alloc(0x7fff_0000, 8), /linear memory exhausted/);
  assert.throws(() => rt.lin_realloc(a, 16, 8, 0x7fff_0000), /linear memory exhausted/);
  const b = rt.lin_alloc(16, 8);
  assert.equal(b, a + 16);
  rt.lin_dealloc(b, 16, 8);
  rt.lin_dealloc(a, 16, 8);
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

  // Two that point at each other can only be linked once both exist.
  const [a, b] = [rt.lin_static(new Uint8Array([4, 0, 0, 0, 7, 0, 0, 0]), 4), rt.lin_static(new Uint8Array(8), 4)];
  rt.lin_link(a, [0, b]);
  rt.lin_link(b, [0, a, 4, fn]);
  assert.equal(rt.DV.getUint32(a, true), b + 4);
  assert.equal(rt.DV.getUint32(a + 4, true), 7);
  assert.equal(rt.DV.getUint32(b, true), a);
  assert.equal(rt.from_handle(rt.DV.getUint32(b + 4, true)), fn);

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

test("subslice, lin_obj_get/set across lin_copy, from_handle_slot, typed copy_nonoverlapping", () => {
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

  // b64, b64a, copysign, float bit_cast, and Uint8Array helpers.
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
  // fromHandle, read_u64, and a second cast.
  const u8Src = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]);
  const u8Slot = { buf: u8Src, off: 0 };
  const hBefore = rt.handle_of(u8Slot);
  const linAddr = rt.to_linear(u8Slot, 8);
  rt.DV.setBigUint64(linAddr, 0x0807060504030201n, true);
  assert.equal(rt.from_handle(hBefore), linAddr);
  assert.equal(rt.read_u64(u8Slot), 0x0807060504030201n);
  assert.equal(rt.to_linear(u8Slot, 8), linAddr);
  const copyDst = rt.lin_alloc(8, 8);
  rt.lin_copy(copyDst, u8Slot, 8);
  assert.equal(rt.DV.getBigUint64(copyDst, true), 0x0807060504030201n);
  rt.lin_dealloc(copyDst, 8, 8);

  // P1 #3: unscale must not misclassify a boxed Uint8Array as a struct object.
  const boxedU8 = rt.scale({ buf: [new Uint8Array(8)], off: 0 }, 8);
  assert.throws(() => rt.unscale(boxedU8, 4, null), /at byte 0 of 8-byte elements/);
  const fieldU8 = rt.scale({ buf: new Uint8Array(8), off: "0" }, 4);
  assert.throws(() => rt.unscale(fieldU8, 8, null), /at byte 0 of 4-byte elements/);

  // P1 #4: Reloading core.js in the same plain-script global scope must not throw SyntaxError.
  const reloadCtx = loadContext(["core", "core"]);
  assert.equal(reloadCtx.__rt.f32_u32(1.0), 0x3f800000);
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

  // lin_slot passes through existing JS slots and supports "ptr" slots for &T in linear memory.
  const existing = { buf: [42], off: 0 };
  assert.equal(rt.lin_slot(existing, "u8"), existing);
  const hp = rt.lin_alloc(4, 4);
  const targetA = { label: "a" };
  const targetB = { label: "b" };
  rt.DV.setUint32(hp, rt.handle_of(targetA), true);
  const hSlot = rt.lin_slot(hp, "ptr");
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
  const scaled = rt.scale({ buf: words, off: 0 }, 4, "u32");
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

  // scale() on linear U8 and U32 views is the real byte at the same address.
  const linWords = rt.lin_alloc(8, 4);
  rt.DV.setUint32(linWords, 0x61746164, true);
  for (const p of [{ buf: rt.U8, off: linWords }, { buf: rt.U32, off: linWords >>> 2 }]) {
    const bytes = rt.scale(p, 4, "u32");
    assert.equal(bytes.buf, rt.U8);
    assert.equal(bytes.off, linWords);
  }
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

test("_on_views runs a listener once, before or after memory exists", () => {
  const rt = loadRuntime();
  const seen = [];
  rt._on_views((dv, u8) => seen.push([dv, u8]));
  assert.equal(seen.length, 0);
  rt.sp_alloc(16, 4);
  assert.deepEqual(seen, [[rt.DV, rt.U8]]);
  rt.lin_alloc(512 * 1024, 8);
  assert.equal(seen.length, 1);
  rt._on_views((dv, u8) => seen.push([dv, u8]));
  assert.equal(seen.length, 2);
  assert.equal(seen[1][0], rt.DV);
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
  const chunks = rt.chunk_slice(win, 3, 2, 4);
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
  const unwound = rt.unwindow({ buf: chunks.buf, off: 1 }, 2, 4);
  assert.equal(unwound.buf, flat);
  assert.equal(unwound.off, 3);
  // Synthetic address matches flat pointer at same element
  assert.equal(rt.addr({ buf: chunks.buf, off: 1 }, 8), rt.addr({ buf: flat, off: 3 }, 4));

  // Scale/unscale on field slot and prefix-header round-trip
  const container = { ops: { abi_version: 1, host_ctx: 42 }, drop_arg: 7 };
  const boxSlot = rt.box_new(container);
  const opsPtr = { buf: container, off: "ops" };
  const erased = rt.scale(opsPtr, 64);
  assert.equal(rt.addr(erased, 1), rt.addr(opsPtr, 64));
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
