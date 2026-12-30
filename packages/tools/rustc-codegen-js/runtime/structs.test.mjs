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
  const p = rt.scale({ buf: all, off: 0 }, 12, undefined, undefined, [[0, ["flags", "kind"], "u8"], [1, [], "", 11]]);
  assert.equal(p.buf[p.off], 1);
  const next = rt.offset(p, 12, 1);
  next.buf[next.off] = 9;
  assert.equal(all[1].flags.kind, 9);
  assert.equal(rt.addr(next, 1) - rt.addr(p, 1), 12);
  assert.equal(rt.addr(p, 1), rt.addr({ buf: all, off: 0 }, 12));
  const inside = rt.offset(p, 4, 1);
  assert.throws(() => inside.buf[inside.off], /byte 4 of 12-byte aggregates, which has no value/);
  // It is where that field is, and nowhere else.
  assert.ok(rt.ptr_eq(p, { buf: all[0].flags, off: "kind" }) && rt.ptr_eq({ buf: all[0].flags, off: "kind" }, p));
  assert.ok(!rt.ptr_eq(p, { buf: all[0].flags, off: "n" }) && !rt.ptr_eq(next, { buf: all[0].flags, off: "kind" }));
  assert.ok(!rt.ptr_eq(inside, { buf: all[0].flags, off: "kind" }) && !rt.ptr_eq(p, next));
  const run = rt.slice_mut(p, 1);
  run.buf[run.off] = 8;
  assert.deepEqual([all[0].flags.kind, run.len], [8, 1]);
  const back = rt.unscale(next, 12, () => ({ flags: 0, n: 0 }));
  assert.deepEqual([back.buf === all, back.off], [true, 1]);
  // A run of bytes at the start is all of them.
  const names = [{ text: [65, 66, 67], n: 1 }];
  const text = rt.offset(rt.scale({ buf: names, off: 0 }, 8, undefined, undefined, [[0, ["text"], "u8", 3], [4, ["n"], "u32"]]), 2, 1);
  assert.equal(text.buf[text.off], 67);
  // A field of something is one place.
  const field = rt.scale({ buf: all[0], off: "flags" }, 8, undefined, undefined, [[0, ["kind"], "u8"], [4, ["n"], "u32"]]);
  assert.equal(field.buf[field.off], 8);
});

test("a struct that starts with a byte is freed by its bytes", () => {
  const rt = loadRuntime();
  for (const [size, value, name] of [[8, { kind: 1, n: 2 }, "kind"], [1, { value: 7 }, "value"]]) {
    const block = rt.unscale(rt.alloc(size, 4), size, null);
    block.buf[block.off] = value;
    const bytes = rt.scale(block, size, undefined, undefined, [[0, [name], "u8"]]);
    assert.equal(bytes.buf[bytes.off], value[name]);
    rt.dealloc(bytes, size, 4);
    assert.ok(rt._freed.has(block.buf));
  }
  // In a field the only byte is a place like any other.
  const outer = { sole: { value: 7 } };
  const p = rt.scale({ buf: outer, off: "sole" }, 1, undefined, undefined, [[0, ["value"], "u8"]]);
  assert.deepEqual([p.buf === outer.sole, p.off], [true, "value"]);
});

const VEC3 = [[0, ["x"], "f32"], [4, ["y"], "f32"], [8, ["z"], "f32"]];
const at = (p, i = 0) => p.buf[typeof p.off === "number" ? p.off + i : p.off];
const where = (p) => [p.buf, p.off];

test("a pointer to a struct walks through its fields and into the next one", () => {
  const rt = loadRuntime();
  const all = [{ x: 1, y: 2, z: 3 }, { x: 4, y: 5, z: 6 }];
  const p = rt.run({ buf: all, off: 0 }, 12, "f32", 4, VEC3);
  assert.deepEqual([0, 1, 2, 3, 4, 5].map((i) => at(p, i)), [1, 2, 3, 4, 5, 6]);
  assert.equal(p.buf.length, 6);
  p.buf[4] = 50;
  assert.equal(all[1].y, 50);
  // The object may be replaced, and the pointer is still one to its place.
  all[1] = { x: 7, y: 8, z: 9 };
  assert.equal(at(p, 3), 7);
  const second = rt.run({ buf: all, off: 1 }, 12, "f32", 4, VEC3);
  assert.deepEqual([second.buf === p.buf, second.off], [true, 3]);
  assert.equal(rt.addr(second, 4) - rt.addr({ buf: all, off: 0 }, 12), 12);
  // Where the field is, by any name.
  const y = { buf: all[0], off: "y" };
  assert.ok(rt.ptr_eq({ buf: p.buf, off: 1 }, y) && rt.ptr_eq(y, { buf: p.buf, off: 1 }));
  assert.ok(!rt.ptr_eq(p, y) && !rt.ptr_eq({ buf: p.buf, off: 4 }, y));
  const boxed = rt.run(rt.box(all[0]), 12, "f32", 4, VEC3);
  assert.ok(rt.ptr_eq({ buf: boxed.buf, off: 2 }, { buf: p.buf, off: 2 }));
  // In a field there is nothing after the last one.
  const holder = { at: all[0], n: 1 };
  const inside = rt.run({ buf: holder, off: "at" }, 12, "f32", 4, VEC3);
  assert.deepEqual([at(inside, 2), inside.buf.length], [3, 3]);
  assert.throws(() => at(inside, 3), /at byte 12 of field `at`/);
  // And back, to a byte or to the whole.
  const bytes = rt.recast(p, "f32", "u8");
  assert.deepEqual([at(bytes, 0), bytes.buf[3]], [0, 0x3f]);
  const back = rt.unscale(rt.offset(bytes, 12, 1), 12, () => ({ x: 0, y: 0, z: 0 }));
  assert.deepEqual([back.buf === all, back.off], [true, 1]);
  for (const q of [0, 4, null, rt._dangling(4)]) assert.equal(rt.run(q, 12, "f32", 4, VEC3), q);
});

test("values without a kind are in a row as well", () => {
  const rt = loadRuntime();
  const two = [{ a: { s: "one" }, b: { s: "two" } }];
  const p = rt.run({ buf: two, off: 0 }, 24, "#", 12, [[0, ["a"], "#"], [12, ["b"], "#"]]);
  assert.equal(at(p, 1), two[0].b);
  // Behind them there is something else.
  const mixed = [{ a: { s: "one" }, n: 5 }, { a: { s: "two" }, n: 6 }];
  const q = rt.run({ buf: mixed, off: 0 }, 24, "#", 12, [[0, ["a"], "#"], [12, ["n"], "u32"], [16, [], "", 8]]);
  assert.equal(at(q), mixed[0].a);
  assert.throws(() => at(q, 1), /no value of this type at byte 12/);
});

test("a struct that is nothing but one value is that value, and one of many if it has neighbours", () => {
  const rt = loadRuntime();
  const sole = [[0, ["v"], "u32"]];
  const one = { buf: [{ v: 5 }], off: 0 };
  const alone = rt.run(one, 4, "u32", 4, sole);
  assert.deepEqual([alone.buf === one.buf[0], alone.off], [true, "v"]);
  const many = { buf: [{ v: 1 }, { v: 2 }, { v: 3 }], off: 1 };
  const p = rt.run(many, 4, "u32", 4, sole);
  assert.deepEqual([at(p, -1), at(p), at(p, 1)], [1, 2, 3]);
  assert.equal(at(rt.recast(p, "u32", "i32"), 1), 3);
  const back = rt.wrap(p, ["v"]);
  assert.deepEqual([back.buf === many.buf, back.off], [true, 1]);
  const box = rt.box_new({ v: 9 });
  assert.equal(rt.wrap(rt.run(box, 4, "u32", 4, sole), ["v"]), box);
  // Not to a struct that has more than that.
  const more = { v: 1, w: 2 };
  assert.notEqual(rt.wrap({ buf: more, off: "v" }, ["v"]).buf[0], more);
});

test("a struct has the bytes of its fields", () => {
  const rt = loadRuntime();
  const leaves = [[0, ["a"], "u32"], [4, ["b"], "f32"], [8, ["c", "d"], "u8"], [10, ["c", "e"], "i16"]];
  const all = [{ a: 0x01020304, b: 1, c: { d: 7, e: -2 } }, undefined];
  const bytes = rt.scale({ buf: all, off: 0 }, 12, undefined, undefined, leaves);
  const read = (p, n) => Array.from(rt._bytes(p, n, "read"));
  assert.deepEqual(read(bytes, 12), [4, 3, 2, 1, 0, 0, 0x80, 0x3f, 7, 0, 0xfe, 0xff]);
  assert.deepEqual([bytes.buf[1], bytes.buf[9], bytes.buf[11]], [3, 0, 0xff]);
  bytes.buf[1] = 0xff;
  bytes.buf[9] = 1;
  assert.equal(all[0].a, 0x0102ff04);
  // A field at a byte of it, and a number that lies across two.
  const b = rt.unscale(rt.offset(bytes, 4, 1), 4, null, "f32");
  assert.ok(rt.ptr_eq(b, { buf: all[0], off: "b" }));
  b.buf[b.off] = 2;
  assert.equal(all[0].b, 2);
  const wide = rt.unscale(bytes, 8, null, "u64");
  assert.equal(wide.buf[wide.off], (0x4000_0000n << 32n) | 0x0102ff04n);
  wide.buf[wide.off] = (0x3f80_0000n << 32n) | 1n;
  assert.deepEqual([all[0].a, all[0].b], [1, 1]);
  // As a whole into one that is not there yet.
  rt.copy_nonoverlapping(rt.offset(rt.scale({ buf: all, off: 0 }, 12, undefined, "i8", leaves), 12, 1), { buf: [9, 0, 0, 0, 0, 0, 0, 0x40, 1, 0, 2, 0], off: 0 }, 12);
  assert.deepEqual(plain(all[1]), { a: 9, b: 2, c: { d: 1, e: 2 } });
  rt.dealloc(bytes, 24, 4);
  assert.ok(rt._freed.has(all));
});

test("a struct is found again behind a pointer that lost its type, whatever has its size", () => {
  const rt = loadRuntime();
  // Nothing but one field: the struct, the field and a struct around it have one size and one address.
  const boxed = rt.box_new({ p: 5 });
  const model = () => ({ p: 0 });
  const inner = rt.field(boxed, ["p"]);
  for (const bytes of [rt.scale(boxed, 4), rt.scale(boxed, 4, undefined, undefined, [[0, ["p"], "u32"]]), rt.scale(inner, 4, "u32")]) {
    for (const like of [model, { p: 0 }]) assert.deepEqual(where(rt.unscale(bytes, 4, like)), where(boxed));
  }
  const value = rt.unscale(rt.scale(boxed, 4), 4, () => 0, "u32");
  assert.deepEqual([value.buf === boxed.buf[0], value.off], [true, "p"]);
  // Two of them with the same name differ in what is in there.
  const outer = rt.box_new({ inner: { inner: 5 } });
  const [whole, part] = [() => ({ inner: { inner: 0 } }), () => ({ inner: 0 })];
  assert.deepEqual(where(rt.unscale(rt.scale(outer, 4), 4, whole)), where(outer));
  assert.equal(at(rt.unscale(rt.scale(outer, 4), 4, part)), outer.buf[0].inner);
  assert.deepEqual(where(rt.unscale(rt.scale(rt.field(outer, ["inner"]), 4), 4, whole)), where(outer));
  // A pointer in it is not taken for a struct of its own, and one that is not written yet is taken as asked.
  const arc = rt.box_new({ ptr: { buf: [{ strong: 1 }], off: 0 } });
  for (const bytes of [rt.scale(arc, 4), rt.scale(rt.field(arc, ["ptr"]), 4, "ptr")]) assert.deepEqual(where(rt.unscale(bytes, 4, { ptr: 0 })), where(arc));
  const fresh = { buf: [undefined], off: 0 };
  assert.deepEqual(where(rt.unscale(rt.scale(fresh, 4), 4, model)), where(fresh));
});

test("what is written field by field is made on the way", () => {
  const rt = loadRuntime();
  const place = { buf: new Array(2), off: 1 };
  const x = rt.field(place, ["at", "x"]);
  x.buf[x.off] = 1;
  rt.made({ buf: rt.made(place), off: "all" }, 2)[1] = 5;
  rt.field(place, ["pair", 1]).buf[1] = 7;
  assert.deepEqual(plain(place.buf), [null, { at: { x: 1 }, all: [null, 5], pair: [null, 7] }]);
  assert.equal(rt.made(place), place.buf[1]);
  const walk = rt.run({ buf: place.buf, off: 0 }, 12, "f32", 4, VEC3);
  for (const i of [2, 0, 1]) walk.buf[walk.off + i] = i;
  assert.deepEqual(plain(place.buf[0]), { x: 0, y: 1, z: 2 });
  // In a row of arrays, too, and in linear memory, where it is kept beside the bytes.
  const rows = new Array(2);
  const flat = rt.unwindow({ buf: rows, off: 0 }, 2, 4, "u32");
  for (let i = 0; i < 4; i++) flat.buf[i] = i;
  assert.deepEqual(plain(rows), [[0, 1], [2, 3]]);
  const addr = rt.lin_alloc(8, 4);
  rt.made(addr).a = 1;
  assert.deepEqual({ ...rt.lin_obj_get(addr) }, { a: 1 });
  // Nobody has a place in memory that was freed.
  const block = rt.unscale(rt.alloc(4, 4), 4, null);
  rt.dealloc(block, 4, 4);
  assert.throws(() => rt.made(block), /has been freed/);
  for (const p of [0, null, rt._dangling(4)]) assert.equal(rt.field(p, ["x"]), p);
});

test("fields and rows that are shown in a row move to linear memory in a row", () => {
  const rt = loadRuntime();
  const v = { x: 1, y: 2, z: 3 };
  const p = rt.run(rt.box(v), 12, "f32", 4, VEC3);
  const start = rt.to_linear(p, 4, "f32");
  rt.DV.setFloat32(start + 8, 30, true);
  v.y = 20;
  assert.deepEqual([rt.DV.getFloat32(start + 4, true), v.z], [20, 30]);
  assert.equal(rt.lin_addr({ buf: p.buf, off: 2 }), start + 8);
  assert.equal(rt.lin_addr({ buf: v, off: "y" }), start + 4);
});

test("a struct and whatever it starts with are the same place", () => {
  const rt = loadRuntime();
  const kept = { at: { x: 1, y: 2 }, n: 3 };
  const whole = rt.scale(rt.box(kept), 12, undefined, undefined, [[0, ["at", "x"], "f32"], [4, ["at", "y"], "f32"], [8, ["n"], "u32"]]);
  const first = rt.scale({ buf: kept.at, off: "x" }, 4, "f32");
  const last = rt.scale({ buf: kept, off: "n" }, 4, "u32");
  assert.ok(rt.ptr_eq(whole, first));
  assert.ok(rt.ptr_eq(rt.offset(whole, 8, 1), last));
  assert.ok(rt.ptr_eq(rt.offset(whole, 9, 1), rt.offset(last, 1, 1)));
  assert.ok(!rt.ptr_eq(rt.offset(whole, 9, 1), last));
  assert.ok(!rt.ptr_eq(first, last));
  // Nobody knows more about the bytes that only stand for something.
  const opaque = rt.scale(rt.box({ tag: 1, to: {} }), 8, undefined, undefined, [[0, ["tag"], "u8"], [1, [], "", 7]]);
  assert.ok(rt.ptr_eq(rt.offset(opaque, 2, 1), rt.offset(opaque, 2, 1)));
  assert.ok(!rt.ptr_eq(rt.offset(opaque, 2, 1), rt.offset(opaque, 3, 1)));
});

test("a reference to a view leads back to the struct", () => {
  const rt = loadRuntime();
  const size = { w: 1, h: 2 };
  const vector = rt.restruct(rt.box(size), VECTOR);
  const reference = vector.buf[vector.off];
  assert.equal(rt.box(reference).buf, vector.buf);
  const back = rt.restruct(rt.box(reference), SIZE);
  assert.equal(back.buf[back.off], size);
  // One of several in a row, too.
  const sizes = [{ w: 1, h: 2 }, { w: 3, h: 4 }];
  const second = rt.restruct({ buf: sizes, off: 1 }, VECTOR);
  const next = rt.restruct(rt.box(second.buf[second.off]), SIZE);
  assert.equal(next.buf[next.off], sizes[1]);
  assert.equal(next.off, 1);
});
