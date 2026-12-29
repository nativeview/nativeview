import assert from "node:assert/strict";
import test from "node:test";

import "./core.js";
import "./pointer.js";
import "./runs.js";
import "./casts.js";
import "./heap.js";
import "./linear.js";

const rt = globalThis.__rt;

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
