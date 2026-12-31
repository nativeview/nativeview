import assert from "node:assert/strict";
import test from "node:test";

import "./core.js";
import "./struct_views.js";
import "./pointer.js";
import "./erasure.js";
import "./runs.js";
import "./casts.js";
import "./addr_views.js";
import "./addr_state.js";
import "./addr_linear.js";
import "./addrs.js";
import "./heap.js";
import "./linear.js";
import "./linear_views.js";

const rt = globalThis.__rt;

test("record projections and typed copy guards work before linear memory has been initialized", () => {
  assert.equal(rt.U8, undefined);
  const meta = [null, 8, 4];
  const record = { head: 5, tail: { value: 17 } };
  assert.deepEqual(rt.fat_field_ptr(record, 0, "head"), { buf: record, off: "head" });
  assert.equal(rt.fat_field_ptr(record, 4, "tail", meta), record.tail);
  const items = [3, 5, 8];
  assert.deepEqual(rt.tail_slice({ items }, "items", 3, 4), { buf: items, off: 0, len: 3 });
  assert.throws(
    () => rt.copy_nonoverlapping({ buf: undefined, off: 0 }, { buf: [1], off: 0 }, 1, undefined, "u32"),
    /names no buffer/,
  );
  assert.throws(
    () => rt.copy({ buf: undefined, off: 0 }, { buf: [1], off: 0 }, 1, undefined, "u32"),
    /names no buffer/,
  );
});

test("dynamic tail layout pads both the header and the full allocation", () => {
  for (const [size, align, expected] of [[0, 1, 8], [1, 1, 12], [8, 8, 16], [16, 16, 32], [32, 32, 64]]) {
    const meta = [null, size, align];
    assert.equal(rt.dyn_size(meta, 8, 4), expected);
    const p = rt.alloc(expected, Math.max(4, align));
    const { ptr } = rt.dyn_tail(p, meta, 8, 4);
    assert.equal(ptr, p);
    const rec = rt.tail_rec(ptr);
    rec.strong = 2;
    const again = rt.dyn_tail(p, meta, 8, 4);
    assert.equal(again.meta, meta);
    assert.equal(rt.tail_rec(again.ptr).strong, 2);
    rt.dealloc(ptr, expected, Math.max(4, align));
    assert.throws(() => rt.dyn_tail(p, meta, 8, 4), /freed/);
  }
});

test("one boxed object moves as one dynamic value and preserves its new address", () => {
  const meta = [null, 32, 32, self => self.n];
  const box = rt.box_new({ n: 9 });
  const inner = rt.dyn_tail(rt.alloc(64, 32), meta, 8, 4);
  const rec = rt.tail_rec(inner.ptr);
  const field = () => ({ ptr: rt.dyn_field(rec, "value"), meta });
  const dst = rt.dyn_bytes(field());
  const src = rt.dyn_bytes({ ptr: box.buf[0], meta });
  assert.throws(() => rt.copy_nonoverlapping(dst, src, 31), /bytes/);
  rt.copy_nonoverlapping(dst, src, 32);
  rt.dealloc(src, 32, 32);
  const moved = field();
  assert.equal(moved.meta[3](moved.ptr), 9);
  assert.equal(rt.addr(moved.ptr, 1) - rt.addr(inner.ptr, 1), 32);
  assert.deepEqual(rt.rc_from_raw(moved, 32), inner);
  rt.dealloc(inner.ptr, 64, 32);
});

test("linear receivers keep aligned storage and round-trip their header until deallocation", () => {
  const meta = [null, 32, 32];
  const inner = rt.dyn_tail(rt.alloc(64, 32), meta, 8, 4);
  const rec = rt.tail_rec(inner.ptr);
  const field = () => ({ ptr: rt.dyn_field(rec, "data"), meta });
  const src = rt.lin_alloc(32, 32);
  rt.DV.setInt32(src, 41, true);
  rt.copy_nonoverlapping(rt.dyn_bytes(field()), src, 32);
  rt.dealloc(src, 32, 32);
  const moved = field();
  assert.equal(moved.ptr % 32, 0);
  assert.equal(rt.DV.getInt32(moved.ptr, true), 41);
  assert.deepEqual(rt.rc_from_raw(moved, 32), inner);
  const base = moved.ptr - 32;
  assert.ok(rt.lin_is_live(base));
  rt.dealloc(inner.ptr, 64, 32);
  assert.ok(!rt.lin_is_live(base));
  assert.equal(rt.rc_from_raw(moved, 32).ptr, base);
});

test("dynamic layout does not truncate offsets or sizes at the signed 32-bit boundary", () => {
  assert.equal(rt._dyn_offset([null, 8, 8], 0x7fff_ffff), 0x8000_0000);
  assert.equal(rt.dyn_size([null, 0x8000_0000, 32], 8, 4), 0x8000_0020);
});

test("both dynamic and header alignment must be positive powers of two", () => {
  for (const bad of [0, -4, 3, 1.5, NaN, Infinity, 2 ** 50 + 1]) {
    assert.throws(() => rt._dyn_offset([null, 8, bad], 1), /align/);
    assert.throws(() => rt.dyn_size([null, 8, bad], 1, 8), /align/);
    assert.throws(() => rt.dyn_size([null, 8, 8], 1, bad), /align/);
  }
});

test("a one-byte dynamic record cannot become a linear byte buffer", () => {
  const { ptr } = rt.dyn_tail(rt.alloc(1, 1), [null, 1, 1], 0, 1);
  const rec = rt.tail_rec(ptr);
  rec.tail = 17;
  assert.equal(rt.try_linear(ptr, 1), -1);
  assert.equal(rt.tail_rec(ptr).tail, 17);
  rt.dealloc(ptr, 1, 1);
});

test("byte arithmetic on a scaled tail field uses the owner's aligned offset", () => {
  const meta = [null, 32, 32];
  const { ptr } = rt.dyn_tail(rt.alloc(64, 32), meta, 8, 4);
  const rawField = rt.dyn_field(rt.tail_rec(ptr), "tail");
  const field = rt.dyn_bytes({ ptr: rawField, meta });
  const shifted = rt.offset(field, 7, 1);
  assert.equal(rt.addr(shifted, 1) - rt.addr(ptr, 1), 39);
  assert.equal(rt.addr(rt.offset(shifted, -7, 1), 1), rt.addr(field, 1));
  const erased = rt.erase(rt.offset(rawField, 4, 1), 32);
  assert.equal(rt.addr(erased, 1) - rt.addr(ptr, 1), 36);
  rt.dealloc(ptr, 64, 32);
});

test("copy accepts numeric and byte-slot sources for an aligned dynamic receiver", () => {
  const meta = [null, 8, 4];
  const { ptr } = rt.dyn_tail(rt.alloc(16, 8), meta, 8, 8);
  const field = () => rt.dyn_field(rt.tail_rec(ptr), "tail");
  const dst = rt.dyn_bytes({ ptr: field(), meta });
  const src = rt.lin_alloc(8, 4);
  rt.DV.setInt32(src, 42, true);
  rt.copy(dst, src, 8);
  assert.equal(rt.DV.getInt32(field(), true), 42);
  rt.DV.setInt32(src, 43, true);
  rt.copy(dst, { buf: rt.U8, off: src }, 8);
  assert.equal(rt.DV.getInt32(field(), true), 43);
  assert.throws(() => rt.copy(dst, src, 7), /partial/);
  rt.dealloc(src, 8, 4);
  rt.dealloc(ptr, 16, 8);
});

test("copy preserves overlap across numeric and slot views of the same bytes", () => {
  const base = rt.lin_alloc(4, 1);
  rt.U8.set([1, 2, 3, 4], base);
  const slot = { buf: rt.U8, off: base + 1 };
  rt.copy(slot, base, 3);
  assert.deepEqual([...rt.U8.subarray(base, base + 4)], [1, 1, 2, 3]);
  rt.copy(base, slot, 3);
  const dest = [0, 0, 0, 0];
  rt.copy({ buf: dest, off: 0 }, base, 4);
  assert.deepEqual(dest, [1, 2, 3, 3]);
  rt.dealloc(base, 4, 1);
});

test("linear tail_slice returns typed multi-byte and bool views", () => {
  const base = rt.lin_alloc(20, 4);
  rt.DV.setUint32(base + 8, 0x11223344, true);
  rt.DV.setUint32(base + 12, 0x55667788, true);
  rt.DV.setUint32(base + 16, 0x99aabbcc, true);
  const words = rt.tail_slice(base, "tail", 3, 8, "u32");
  assert.equal(words.buf, rt.U32);
  assert.equal(words.len, 3);
  assert.equal(words.buf[words.off], 0x11223344);
  assert.equal(words.buf[words.off + 2], 0x99aabbcc);
  words.buf[words.off + 1] = 0xdeadbeef;
  assert.equal(rt.DV.getUint32(base + 12, true), 0xdeadbeef);
  const fromSlot = rt.tail_slice({ buf: rt.U8, off: base }, "tail", 3, 8, "u32");
  assert.equal(fromSlot.buf, rt.U32);
  assert.equal(fromSlot.buf[fromSlot.off + 1], 0xdeadbeef);
  rt.dealloc(base, 20, 4);

  const fbase = rt.lin_alloc(12, 4);
  rt.U8.set([1, 0, 1], fbase + 8);
  const flags = rt.tail_slice(fbase, "tail", 3, 8, "bool");
  assert.equal(flags.buf[flags.off], true);
  assert.equal(flags.buf[flags.off + 1], false);
  flags.buf[flags.off + 1] = true;
  assert.equal(rt.U8[fbase + 9], 1);
  rt.dealloc(fbase, 12, 4);
});

test("copy bridges mixed linear/JS multi-byte scalars, handles typed-view overlap, and rejects untyped stride > 1", () => {
  const base = rt.lin_alloc(16, 4);
  rt.DV.setUint32(base, 0x11223344, true);
  rt.DV.setUint32(base + 4, 0x55667788, true);
  rt.DV.setUint32(base + 8, 0x99aabbcc, true);
  const jsArr = [0, 0, 0, 0];
  rt.copy({ buf: jsArr, off: 1 }, base, 3, undefined, "u32");
  assert.deepEqual(jsArr, [0, 0x11223344, 0x55667788, 0x99aabbcc]);

  const srcArr = [0xa1a2a3a4, 0xb1b2b3b4, 0xc1c2c3c4];
  rt.copy(base, { buf: srcArr, off: 0 }, 3, undefined, "u32");
  assert.equal(rt.DV.getUint32(base, true), 0xa1a2a3a4);
  assert.equal(rt.DV.getUint32(base + 4, true), 0xb1b2b3b4);
  assert.equal(rt.DV.getUint32(base + 8, true), 0xc1c2c3c4);

  // Overlapping copy between a linear U32 view and numeric byte address.
  rt.copy({ buf: rt.U32, off: (base >>> 2) + 1 }, base, 3, undefined, "u32");
  assert.equal(rt.DV.getUint32(base, true), 0xa1a2a3a4);
  assert.equal(rt.DV.getUint32(base + 4, true), 0xa1a2a3a4);
  assert.equal(rt.DV.getUint32(base + 8, true), 0xb1b2b3b4);
  assert.equal(rt.DV.getUint32(base + 12, true), 0xc1c2c3c4);

  // Overlapping copy between two typed views.
  rt.copy({ buf: rt.U32, off: base >>> 2 }, { buf: rt.U32, off: (base >>> 2) + 2 }, 2, undefined, "u32");
  assert.equal(rt.DV.getUint32(base, true), 0xb1b2b3b4);
  assert.equal(rt.DV.getUint32(base + 4, true), 0xc1c2c3c4);

  assert.throws(
    () => rt.copy({ buf: jsArr, off: 0 }, base, 3, undefined, 4),
    /4-byte aggregates/,
  );
  assert.throws(
    () => rt.copy(base, { buf: jsArr, off: 0 }, 3, undefined, 4),
    /4-byte aggregates/,
  );
  rt.dealloc(base, 16, 4);
});
