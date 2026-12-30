// `restruct`: a struct read as another one whose fields are in the same places.
import assert from "node:assert/strict";
import test from "node:test";

import { loadRuntime } from "./testing.mjs";

const VECTOR = { from: "size", to: "vector", size: 8, step: 8, fields: { x: [["w"]], y: [["h"]] } };
const SIZE = { from: "vector", to: "size", size: 8, step: 8, fields: { w: [["x"]], h: [["y"]] } };

// The values themselves: what the runtime makes has the prototypes of its own realm.
const plain = (v) => JSON.parse(JSON.stringify(v));

test("a view has the names of the other struct and the values of the first", () => {
  const rt = loadRuntime();
  const sizes = [{ w: 1, h: 2 }, { w: 3, h: 4 }, { w: 5, h: 6 }];
  const p = rt.restruct({ buf: sizes, off: 1 }, VECTOR);
  const view = p.buf[p.off];
  assert.deepEqual({ ...view }, { x: 3, y: 4 });
  view.x = 30;
  sizes[1].h = 40;
  assert.deepEqual([sizes[1].w, view.y], [30, 40]);
  // The object may be replaced, and the pointer is still one to its place.
  sizes[1] = { w: 7, h: 8 };
  assert.equal(view.x, 7);
  // The structs next to it have the same size and are in reach.
  assert.equal(p.buf[p.off + 1].y, 6);
  assert.equal(p.buf.length, 3);
  // A copy has nothing to do with it any more.
  const copy = rt.shallow_copy(view);
  copy.x = 0;
  assert.equal(sizes[1].w, 7);
});

test("a view is written as a whole, and swapped", () => {
  const rt = loadRuntime();
  const sizes = [{ w: 1, h: 2 }, { w: 3, h: 4 }];
  const first = sizes[0];
  const p = rt.restruct({ buf: sizes, off: 0 }, VECTOR);
  rt.overwrite(p.buf[0], { x: 5, y: 6 });
  p.buf[1] = { x: 7, y: 8 };
  assert.deepEqual(sizes, [{ w: 5, h: 6 }, { w: 7, h: 8 }]);
  rt.swap(p, { buf: p.buf, off: 1 }, rt.shallow_copy);
  assert.deepEqual(sizes, [{ w: 7, h: 8 }, { w: 5, h: 6 }]);
  assert.equal(sizes[0], first);
  // Moved into a buffer of the other type, a view leaves a value behind, and none of the first.
  const vectors = { buf: [undefined, undefined], off: 0 };
  rt.copy_nonoverlapping(vectors, p, 2, undefined, 8);
  sizes[0].w = 0;
  assert.deepEqual(plain(vectors.buf), [{ x: 7, y: 8 }, { x: 5, y: 6 }]);
  rt.copy({ buf: p.buf, off: 1 }, p, 1, undefined, 8);
  assert.deepEqual([sizes[1], p.buf.slice(0, 2).length], [{ w: 0, h: 8 }, 2]);
});

test("a view of storage that is not written yet", () => {
  const rt = loadRuntime();
  const sizes = new Array(2);
  const p = rt.restruct({ buf: sizes, off: 0 }, VECTOR);
  assert.equal(p.buf[0], undefined);
  p.buf[0] = { x: 1, y: 2 };
  assert.deepEqual([plain(sizes[0]), p.buf[0].y, p.buf[1]], [{ w: 1, h: 2 }, 2, undefined]);
  // The structs its fields are in are made as well.
  const SPLIT = { from: "rect", to: "split", size: 16, step: 16, fields: { x: [["at", "x"]], size: [["size"], { x: [["w"]], y: [["h"]] }] } };
  const rects = [undefined];
  rt.restruct({ buf: rects, off: 0 }, SPLIT).buf[0] = { x: 1, size: { x: 2, y: 3 } };
  assert.deepEqual(plain(rects[0]), { at: { x: 1 }, size: { w: 2, h: 3 } });
});

test("a vector takes over the storage of another struct", () => {
  const rt = loadRuntime();
  const sizes = [{ w: 1, h: 2 }, { w: 3, h: 4 }, undefined, undefined];
  const p = rt.vec_from_raw(rt.restruct({ buf: sizes, off: 0 }, VECTOR), 4, 8);
  assert.deepEqual([plain(p.buf), p.off], [[{ x: 1, y: 2 }, { x: 3, y: 4 }, null, null], 0]);
  sizes[0].w = 9;
  assert.equal(p.buf[0].x, 1);
});

test("a view is the place under it to everything that compares or measures", () => {
  const rt = loadRuntime();
  const sizes = [{ w: 1, h: 2 }, { w: 3, h: 4 }];
  const p = { buf: sizes, off: 1 };
  const view = rt.restruct(p, VECTOR);
  assert.equal(rt.addr(view, 8), rt.addr(p, 8));
  assert.ok(rt.ptr_eq(view, p));
  const back = rt.restruct(view, SIZE);
  assert.deepEqual([back.buf === sizes, back.off], [true, 1]);
  // Asked again it is the same object, which is what a reference is told apart by.
  assert.equal(rt.restruct(p, VECTOR).buf[1], view.buf[1]);
  const bytes = rt.offset(rt.scale(view, 8), -8, 1);
  assert.equal(rt.addr(bytes, 1), rt.addr({ buf: sizes, off: 0 }, 8));
  // From the object, once its type is lost.
  const erased = rt.tail_rec(view, 8);
  assert.equal(erased, view.buf[1]);
  const found = rt.thin(erased, 8, { w: 0, h: 0 });
  assert.deepEqual([found.buf === sizes, found.off], [true, 1]);
});

test("a view of a field, of a larger struct and of nothing", () => {
  const rt = loadRuntime();
  const rect = { at: { x: 1, y: 2 }, size: { w: 3, h: 4 }, tag: 5 };
  const field = rt.restruct({ buf: rect, off: "size" }, VECTOR);
  field.buf[0].y = 40;
  assert.equal(rect.size.h, 40);
  assert.throws(() => field.buf[1], /one struct at this pointer/);
  assert.ok(rt.ptr_eq(field, { buf: rect, off: "size" }));
  const FRAME = { from: "rect", to: "frame", size: 20, step: 16, fields: { origin: [["at"]], extent: [["size"], { x: [["w"]], y: [["h"]] }], width: [["size", "w"]] } };
  const rects = [rect, { ...rect, tag: 6 }];
  const frame = rt.restruct({ buf: rects, off: 1 }, FRAME);
  const view = frame.buf[frame.off];
  assert.equal(view.origin, rect.at);
  view.extent.x = 9;
  view.extent = { x: view.extent.x + 1, y: 0 };
  assert.deepEqual([rect.size.w, rect.size.h, view.width], [10, 0, 10]);
  assert.equal(rt.addr(frame, 16), rt.addr({ buf: rects, off: 1 }, 20));
  const underlying = rt._underlying(frame);
  assert.deepEqual([underlying.buf === rects, underlying.off], [true, 1]);
  for (const p of [0, 4096, null]) assert.equal(rt.restruct(p, VECTOR), p);
  const slice = rt.restruct({ buf: [{ w: 1, h: 2 }], off: 0, len: 1 }, VECTOR);
  assert.deepEqual([slice.len, slice.buf[0].y], [1, 2]);
});

test("a field of another type is read by its kinds", () => {
  const rt = loadRuntime();
  const table = [{ n: 0xffff_ffff, f: 1.5 }];
  const SPEC = { from: "a", to: "b", size: 8, step: 8, fields: { m: [["n"], "u32", "i32"], bits: [["f"], "f32", "u32"] } };
  const view = rt.restruct({ buf: table, off: 0 }, SPEC).buf[0];
  assert.deepEqual([view.m, view.bits], [-1, 0x3fc0_0000]);
  view.m = -2;
  view.bits = 0x4000_0000;
  assert.deepEqual([table[0].n, table[0].f], [0xffff_fffe, 2]);
});

test("a pointer and an enum of one or nothing are read as each other", () => {
  for (const [some, none] of [["Some", "None"], [1, 0]]) {
    const rt = loadRuntime();
    const kind = ["?", "TAG", some, none, "_0"];
    const [run, other] = [() => 7, () => 8];
    const table = [{ f: run }, { f: 0 }, undefined];
    const view = rt.restruct({ buf: table, off: 0 }, { from: "a", to: "b", size: 4, step: 4, fields: { g: [["f"], "ptr", kind] } });
    const [first, second] = [view.buf[0].g, view.buf[1].g];
    assert.deepEqual([first.TAG, first._0, second.TAG], [some, run, none]);
    // The object of a field is the same one each time, and what it says is what is there.
    assert.equal(view.buf[0].g, first);
    const moved = rt.shallow_copy(first);
    view.buf[0].g = { TAG: none };
    assert.deepEqual([table[0].f, first.TAG, moved.TAG, moved._0], [0, none, some, run]);
    rt.overwrite(second, { TAG: some, _0: other });
    assert.equal(table[1].f, other);
    second._0 = run;
    assert.equal(table[1].f, run);
    second.TAG = none;
    assert.equal(table[1].f, 0);
    view.buf[2] = { g: { TAG: some, _0: run } };
    assert.equal(table[2].f, run);

    const back = [{ g: { TAG: some, _0: run } }, { g: { TAG: none } }, undefined];
    const bare = rt.restruct({ buf: back, off: 0 }, { from: "b", to: "a", size: 4, step: 4, fields: { f: [["g"], kind, "ptr"] } });
    assert.deepEqual([bare.buf[0].f, bare.buf[1].f], [run, 0]);
    bare.buf[0].f = 0;
    bare.buf[1].f = other;
    bare.buf[2] = { f: run };
    assert.deepEqual(back.map((v) => [v.g.TAG, v.g._0]), [[none, undefined], [some, other], [some, run]]);

    // Two enums that say it in different words.
    const call = ["?", "TAG", "Call", "Nothing", "with"];
    const calls = rt.restruct({ buf: back, off: 0 }, { from: "b", to: "c", size: 4, step: 4, fields: { c: [["g"], kind, call] } });
    assert.deepEqual([calls.buf[0].c.TAG, calls.buf[1].c.TAG, calls.buf[1].c.with], ["Nothing", "Call", other]);
    calls.buf[0].c = { TAG: "Call", with: run };
    calls.buf[1].c = { TAG: "Nothing" };
    assert.deepEqual(back.slice(0, 2).map((v) => [v.g.TAG, v.g._0]), [[some, run], [none, undefined]]);
  }
});

test("a byte pointer to a struct reads the bytes it starts with", () => {
  const rt = loadRuntime();
  const all = [{ flags: { kind: 1, n: 2 }, n: 3 }, { flags: { kind: 4, n: 5 }, n: 6 }];
  const p = rt.scale({ buf: all, off: 0 }, 12, undefined, undefined, ["flags", "kind"]);
  assert.equal(p.buf[p.off], 1);
  const next = rt.offset(p, 12, 1);
  next.buf[next.off] = 9;
  assert.equal(all[1].flags.kind, 9);
  assert.equal(rt.addr(next, 1) - rt.addr(p, 1), 12);
  assert.equal(rt.addr(p, 1), rt.addr({ buf: all, off: 0 }, 12));
  const inside = rt.offset(p, 4, 1);
  assert.throws(() => inside.buf[inside.off], /byte 4 of 12-byte aggregates/);
  // It is where that field is, and nowhere else.
  assert.ok(rt.ptr_eq(p, { buf: all[0].flags, off: "kind" }) && rt.ptr_eq({ buf: all[0].flags, off: "kind" }, p));
  assert.ok(!rt.ptr_eq(p, { buf: all[0].flags, off: "n" }) && !rt.ptr_eq(next, { buf: all[0].flags, off: "kind" }));
  assert.ok(!rt.ptr_eq(inside, { buf: all[0].flags, off: "kind" }) && !rt.ptr_eq(p, next));
  const run = rt.slice(p, 1);
  run.buf[run.off] = 8;
  assert.deepEqual([all[0].flags.kind, run.len], [8, 1]);
  const back = rt.unscale(next, 12, () => ({ flags: 0, n: 0 }));
  assert.deepEqual([back.buf === all, back.off], [true, 1]);
  // A run of bytes at the start is all of them.
  const names = [{ text: [65, 66, 67], n: 1 }];
  const text = rt.offset(rt.scale({ buf: names, off: 0 }, 8, undefined, undefined, ["text"]), 2, 1);
  assert.equal(text.buf[text.off], 67);
  // A field of something is one place.
  const field = rt.scale({ buf: all[0], off: "flags" }, 8, undefined, undefined, ["kind"]);
  assert.equal(field.buf[field.off], 8);
});

test("a struct that starts with a byte is freed by its bytes", () => {
  const rt = loadRuntime();
  for (const [size, value, first] of [[8, { kind: 1, n: 2 }, ["kind"]], [1, { value: 7 }, ["value"]]]) {
    const block = rt.unscale(rt.alloc(size, 4), size, null);
    block.buf[block.off] = value;
    const bytes = rt.scale(block, size, undefined, undefined, first);
    assert.equal(bytes.buf[bytes.off], value[first[0]]);
    rt.dealloc(bytes, size, 4);
    assert.ok(rt._freed.has(block.buf));
  }
  // In a field the only byte is a place like any other.
  const outer = { sole: { value: 7 } };
  const p = rt.scale({ buf: outer, off: "sole" }, 1, undefined, undefined, ["value"]);
  assert.deepEqual([p.buf === outer.sole, p.off], [true, "value"]);
});
