// Memory from the allocator: what it holds, and what a pointer to its bytes is by then.
import assert from "node:assert/strict";
import test from "node:test";

import { loadRuntime } from "./testing.mjs";

const HEAD = [[0, ["len"], "u32"], [4, ["cap"], "u32"]];
const read = (p) => p.buf[p.off];
const list = (rt, p, n) => Array.from({ length: n }, (_, i) => read(rt.offset(p, i, 1)));

test("a pointer to the bytes of a typed block follows it when it grows", () => {
  const rt = loadRuntime();
  const words = rt.unscale(rt.alloc(8, 4), 4, () => 0, "u32");
  words.buf[0] = 0x01020304;
  words.buf[1] = 5;
  const bytes = rt.scale(words, 4, "u32");
  const grown = rt.realloc(bytes, 8, 4, 16);
  assert.deepEqual(list(rt, grown, 5), [4, 3, 2, 1, 5]);
  const again = rt.unscale(grown, 4, () => 0, "u32");
  assert.equal(again.buf, words.buf);
  again.buf[3] = 7;
  assert.equal(read(rt.offset(grown, 12, 1)), 7);
  // `__rust_realloc` always returns a byte-granular `*mut u8`, even when handed a typed/reused slot.
  const regrown = rt.realloc(words, 16, 4, 24);
  assert.deepEqual(list(rt, regrown, 5), [4, 3, 2, 1, 5]);
  const typed = rt.unscale(regrown, 4, () => 0, "u32");
  assert.equal(typed.buf, words.buf);
  assert.equal(typed.off, 0);
  assert.equal(words.buf.length, 6);
  rt.dealloc(grown, 24, 4);
  assert.throws(() => rt.recast(grown, "u8", "u32"), /has been freed/);
  assert.throws(() => rt.unscale(grown, 4, () => 0, "u32"), /has been freed/);
});

test("what comes behind a header is found by its bytes as well", () => {
  const rt = loadRuntime();
  const block = rt.alloc(32, 4);
  const head = rt.unscale(block, 8, () => ({ len: 0, cap: 0 }));
  head.buf[head.off] = { len: 2, cap: 2 };
  const bytes = rt.scale(head, 8, undefined, undefined, HEAD);
  assert.deepEqual(list(rt, bytes, 5), [2, 0, 0, 0, 2]);
  const name = (text) => ({ text });
  const first = rt.unscale(rt.offset(bytes, 8, 1), 12, () => name(""));
  first.buf[first.off] = name("a");
  const second = rt.offset(first, 1, 12);
  second.buf[second.off] = name("b");
  // The same place by another cast, and the header is still at the start.
  const again = rt.unscale(rt.offset(bytes, 20, 1), 12, () => name(""));
  assert.equal(read(again).text, "b");
  assert.equal(read(rt.unscale(bytes, 8, () => ({ len: 0, cap: 0 }))).len, 2);
  rt.dealloc(bytes, 32, 4);
  assert.throws(() => rt.unscale(bytes, 8, () => ({})), /has been freed/);
});

test("a vector of arrays is made from a run of their elements", () => {
  const rt = loadRuntime();
  const block = rt.unscale(rt.alloc(24, 4), 4, () => 0, "u32");
  block.buf.splice(0, 6, 1, 2, 3, 4, 5, 6);
  const rows = rt.vec_from_raw({ buf: block.buf, off: 0, w: 2 }, 3, 8);
  assert.equal(JSON.stringify(rows.buf), "[[1,2],[3,4],[5,6]]");
  // It has taken them over.
  assert.throws(() => rt.dealloc(block, 24, 4));
  // Out of a view of rows, which have more next to them.
  const nested = [[1, 2], [3, 4]];
  const flat = rt.unwindow({ buf: nested, off: 0 }, 2, 4, "u32");
  const pairs = rt.vec_from_raw({ ...flat, w: 2 }, 2, 8);
  assert.equal(JSON.stringify(pairs.buf), "[[1,2],[3,4]]");
  pairs.buf[0][0] = 9;
  assert.equal(nested[0][0], 1);
});

test("a value that is written into an object leaves the accessors of it", () => {
  const rt = loadRuntime();
  const vector = { x: 1, y: 2, z: 3 };
  const leaves = [[0, ["x"], "f32"], [4, ["y"], "f32"], [8, ["z"], "f32"]];
  const at = rt.to_linear(rt.run(rt.box(vector), 12, "f32", 4, leaves), 4, "f32");
  rt.overwrite(vector, { x: 4, y: 5, z: 6 });
  assert.equal(rt.DV.getFloat32(at + 4, true), 5);
  rt.DV.setFloat32(at + 8, 9, true);
  assert.equal(vector.z, 9);
  // What the new value does not have goes, as before.
  const value = { TAG: "Two", a: 1, b: 2 };
  rt.overwrite(value, { TAG: "One", b: 3 });
  assert.equal(JSON.stringify(value), '{"TAG":"One","b":3}');
  rt.overwrite(value, undefined);
  assert.equal(JSON.stringify(value), "{}");
  // An array of the same length is written in place, and any other becomes as long as the value.
  const items = [1, 2, 3];
  rt.overwrite(items, [4, 5, 6]);
  assert.deepEqual(items, [4, 5, 6]);
  rt.overwrite(items, [7]);
  assert.deepEqual(items, [7]);
  const moved = [1, 2];
  const row = rt.to_linear({ buf: moved, off: 0 }, 4, "u32");
  rt.overwrite(moved, [8, 9]);
  assert.equal(rt.DV.getUint32(row + 4, true), 9);
});
