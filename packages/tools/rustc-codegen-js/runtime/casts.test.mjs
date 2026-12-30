import assert from "node:assert/strict";
import test from "node:test";

import { loadRuntime } from "./testing.mjs";

const read = (p, i = 0) => p.buf[p.off + i];
const write = (p, v, i = 0) => { p.buf[p.off + i] = v; };
const where = (p) => [p.buf, p.off];
const run = (p, n) => Array.from({ length: n }, (_, i) => read(p, i));

test("a pointer reads JavaScript values as every type of another width", () => {
  const rt = loadRuntime();
  const words = [0x01020304, 0xfffefdfc, 7];
  const at = (kind, i = 0) => rt.recast({ buf: words, off: i }, "u32", kind);
  assert.deepEqual(run(at("u8"), 8), [4, 3, 2, 1, 0xfc, 0xfd, 0xfe, 0xff]);
  assert.deepEqual(run(at("i8", 1), 4), [-4, -3, -2, -1]);
  assert.deepEqual(run(at("u16"), 4), [0x0304, 0x0102, 0xfdfc, 0xfffe]);
  assert.deepEqual(run(at("i16", 1), 2), [-516, -2]);
  assert.deepEqual(run(at("i32"), 3), [0x01020304, -66052, 7]);
  assert.equal(read(at("u64")), 0xfffefdfc01020304n);
  assert.equal(read(at("i64")), BigInt.asIntN(64, 0xfffefdfc01020304n));
  assert.equal(at("u16").buf.length, 6);

  write(at("i32", 1), -1);
  assert.equal(words[1], 0xffffffff);
  write(at("u8", 2), 0x80, 3);
  assert.equal(words[2], 0x80000007);
  write(at("f32"), 1.5);
  assert.equal(words[0], 0x3fc00000);
  write(at("u64", 1), 5n);
  assert.deepEqual(words, [0x3fc00000, 5, 0]);
});

test("a recast at any byte writes only the bytes it covers", () => {
  const rt = loadRuntime();
  const words = [0x11111111, 0x22222222, 0x33333333];
  const bytes = rt.scale({ buf: words, off: 0 }, 4, "u32");
  for (let i = 0; i < 9; i++) {
    const p = rt.unscale(rt.offset(bytes, i, 1), 4, null, "u32");
    const before = [...words];
    const value = read(p);
    write(p, 0xaabbccdd);
    assert.equal(read(p), 0xaabbccdd);
    assert.equal(rt.addr(p, 4) - rt.addr({ buf: words, off: 0 }, 4), i);
    write(p, value);
    assert.deepEqual(words, before, `byte ${i}`);
  }
  // An aligned one is the plain pointer again, and names the same place.
  const back = rt.unscale(rt.offset(bytes, 8, 1), 4, null, "u32");
  assert.equal(back.buf, words);
  assert.equal(back.off, 2);
  assert.ok(rt.ptr_eq(back, { buf: words, off: 2 }));
});

test("a recast pointer is the place under it to everything that compares or measures", () => {
  const rt = loadRuntime();
  const wide = [1n, 2n];
  const p = { buf: wide, off: 0 };
  const halves = rt.recast(p, "u64", "u32");
  const bytes = rt.scale(p, 8, "u64");
  assert.ok(rt.ptr_eq(halves, bytes));
  assert.ok(rt.ptr_eq(rt.offset(halves, 2, 4), rt.scale({ buf: wide, off: 1 }, 8, "u64")));
  assert.ok(!rt.ptr_eq(rt.offset(halves, 1, 4), rt.scale({ buf: wide, off: 1 }, 8, "u64")));
  assert.equal(rt.offset_from(rt.offset(halves, 3, 4), halves, 4), 3);
  assert.equal(rt.ptr_cmp(halves, rt.offset(halves, 1, 4), 4), -1);
  assert.equal(rt.ptr_cmp(rt.offset(bytes, 5, 1), rt.offset(bytes, 4, 1), 1), 1);
  assert.equal(rt.ptr_cmp(rt.offset(bytes, 8, 1), rt.offset(bytes, 8, 1), 1), 0);
  assert.equal(rt.addr(rt.offset(halves, 1, 4), 4), rt.addr(p, 8) + 4);
  // The same view answers every time, so an address taken twice is one address.
  assert.equal(rt.recast(p, "u64", "u32").buf, halves.buf);
});

test("a cast back to the first type is the first pointer, whatever is in between", () => {
  const rt = loadRuntime();
  const flags = [true, false, true];
  const p = { buf: flags, off: 1 };
  const there = rt.recast(rt.recast(p, "bool", "u8"), "u8", "i8");
  assert.equal(read(there), 0);
  write(there, 1);
  assert.equal(flags[1], true);
  const back = rt.recast(there, "i8", "bool");
  assert.equal(back.buf, flags);
  assert.equal(back.off, 1);
  // A slice keeps its length, and a value of the same kind is not touched.
  assert.equal(rt.recast({ buf: flags, off: 0, len: 3 }, "bool", "u8").len, 3);
  assert.equal(rt.recast(p, "bool", "bool"), p);
});

test("a pointer to a field reads as another type and stays inside of it", () => {
  const rt = loadRuntime();
  const header = { magic: 0x01020304, id: 9n };
  const magic = rt.recast({ buf: header, off: "magic" }, "u32", "u8");
  assert.deepEqual(run(magic, 4), [4, 3, 2, 1]);
  write(magic, 0xff, 3);
  assert.equal(header.magic, 0xff020304);
  assert.throws(() => read(magic, 4), /outside of the 4-byte field `magic`/);
  assert.equal(read(rt.recast({ buf: header, off: "id" }, "u64", "i64")), 9n);
  const back = rt.unscale(rt.scale({ buf: header, off: "magic" }, 4, "u32"), 4, null, "u32");
  assert.equal(back.buf, header);
  assert.equal(back.off, "magic");
});

test("a slice of bytes nobody writes to is a copy that knows where it came from", () => {
  const rt = loadRuntime();
  const words = [0x01020304, 0x05060708];
  const p = rt.scale({ buf: words, off: 0 }, 4, "u32");
  const shared = rt.slice(rt.offset(p, 2, 1), 4);
  assert.ok(shared.buf instanceof Uint8Array);
  assert.deepEqual(run(shared, shared.len), [2, 1, 8, 7]);
  assert.ok(rt.ptr_eq({ buf: shared.buf, off: shared.off }, rt.offset(p, 2, 1)));
  const back = rt.unscale({ buf: shared.buf, off: shared.off + 2 }, 4, null, "u32");
  assert.equal(back.buf, words);
  assert.equal(back.off, 1);

  const mutable = rt.slice_mut(rt.offset(p, 4, 1), 4);
  write(mutable, 0x80, 3);
  assert.equal(words[1], 0x80060708);
  assert.equal(mutable.len, 4);
  // Bytes that are bytes need no view.
  const bytes = [1, 2, 3];
  assert.equal(rt.slice_mut({ buf: bytes, off: 1 }, 2).buf, bytes);
});

test("raw memory is typed by its first cast and counts in bytes ever after", () => {
  const rt = loadRuntime();
  const block = rt.alloc(16, 8);
  const word = (i, kind = "u32", size = 4) => rt.unscale(rt.offset(block, i, 1), size, () => 0, kind);
  write(word(0), 3);
  assert.equal(block.buf.length, 4);
  write(word(4), 10);
  write(word(12), 30);
  assert.deepEqual([...block.buf], [3, 10, undefined, 30]);
  assert.equal(read(word(4)), 10);
  assert.equal(read(word(12, "i16", 2)), 30);
  // A type of another size reads the same bytes, and an unwritten one is zero.
  assert.equal(read(word(8, "u64", 8)), 30n << 32n);
  assert.equal(read(word(6, "u32")), 0);
  write(word(1, "u8", 1), 1);
  assert.equal(block.buf[0], 0x103);
  assert.equal(word(0).buf, block.buf);
  rt.dealloc(block, 16, 8);
});

test("a block with a header and elements of another type holds both", () => {
  const rt = loadRuntime();
  for (const [size, first] of [[8, { len: 2, cap: 2 }], [16, { a: 1 }]]) {
    const block = rt.alloc(size + 8, 4);
    const head = rt.unscale(block, size, null);
    write(head, first);
    const items = () => rt.unscale(rt.offset(block, size, 1), 4, () => 0, "u32");
    write(items(), 5);
    write(items(), 6, 1);
    assert.deepEqual(run(items(), 2), [5, 6]);
    assert.equal(read(rt.unscale(block, size, null)), first);
    rt.dealloc(block, size + 8, 4);
  }
});

test("a pointer into a block of mixed types is a place in that block", () => {
  const rt = loadRuntime();
  const block = rt.alloc(8 + 12 * 2, 4);
  const item = (i) => rt.unscale(rt.offset(block, 8 + 12 * i, 1), 12, null);
  const head = rt.unscale(block, 8, null);
  write(head, { len: 2 });
  write(item(0), { id: 1 });
  write(item(1), { id: 2 });
  assert.equal(rt.addr(item(0), 12) - rt.addr(head, 8), 8);
  assert.equal(rt.addr(rt.offset(item(0), 1, 12), 12), rt.addr(item(1), 12));
  assert.equal(rt.offset_from(item(1), item(0), 12), 1);
  assert.equal(rt.ptr_cmp(head, item(0), 12), -1);
  assert.ok(rt.ptr_eq(rt.scale(item(1), 12), rt.offset(block, 20, 1)));
  assert.ok(!rt.ptr_eq(rt.scale(item(1), 12), rt.offset(block, 8, 1)));
  // Back to bytes and out again it is the same element, and so is the block it frees.
  assert.deepEqual(read(rt.unscale(rt.offset(rt.scale(item(0), 12), 12, 1), 12, null)), { id: 2 });
  rt.dealloc(rt.offset(rt.scale(item(0), 12), -8, 1), 32, 4);
  assert.throws(() => item(0), /has been freed/);

  // One larger than the element it is for is one, too.
  const roomy = rt.alloc(20, 4);
  const only = rt.unscale(roomy, 12, null);
  write(only, { id: 3 });
  assert.deepEqual(read(rt.unscale(roomy, 12, null)), { id: 3 });
  rt.dealloc(rt.scale(only, 12), 20, 4);
  assert.throws(() => rt.unscale(roomy, 12, null), /has been freed/);
});

test("a zeroed block is filled with zeros of the type it is made for", () => {
  const rt = loadRuntime();
  const flags = rt.unscale(rt.alloc_zeroed(3, 1), 1, () => false, "bool");
  assert.deepEqual([...flags.buf], [false, false, false]);
  const pairs = rt.unscale(rt.alloc_zeroed(16, 4), 8, () => ({ a: 0, b: 0 }));
  assert.equal(pairs.buf.length, 2);
  assert.notEqual(pairs.buf[0], pairs.buf[1]);
  assert.throws(() => rt.unscale(rt.alloc_zeroed(8, 4), 8, null), /cannot spell a zero one/);
});

test("a struct around one value is the place of that value", () => {
  const rt = loadRuntime();
  const counters = [1, 2];
  const p = { buf: counters, off: 1 };
  const atomic = rt.wrap(p, ["v", "value"]);
  const self = read(atomic);
  assert.equal(self.v.value, 2);
  self.v.value = 5;
  assert.deepEqual(counters, [1, 5]);
  counters[1] = 6;
  assert.equal(self.v.value, 6);
  assert.equal(rt.wrap({ buf: counters, off: 1 }, ["v", "value"]), atomic);
  assert.notEqual(rt.wrap({ buf: counters, off: 0 }, ["v", "value"]), atomic);
  // An address already says where it is, and so does a pointer to nothing.
  assert.equal(rt.wrap(64, ["v"]), 64);
  const nowhere = rt._dangling(4);
  assert.equal(rt.wrap(nowhere, ["v"]), nowhere);
  // A fresh block is about to hold the structs themselves.
  const made = rt.wrap(rt.alloc(1, 1), ["v"], () => ({ v: 0 }));
  write(made, { v: 3 });
  assert.equal(rt.wrap(made, ["v"], () => ({ v: 0 })), made);
});

test("arrays in a row are one run of their elements, and the way back finds the arrays", () => {
  const rt = loadRuntime();
  const rows = [[1, 2], [3, 4], [5, 6]];
  const flat = rt.unwindow({ buf: rows, off: 1 }, 2, 4);
  assert.equal(flat.off, 2);
  assert.deepEqual(run({ buf: flat.buf, off: 0 }, 6), [1, 2, 3, 4, 5, 6]);
  assert.equal(flat.buf.length, 6);
  write(flat, 9, 1);
  assert.deepEqual(rows[1], [3, 9]);
  assert.equal(rt.unwindow({ buf: rows, off: 0 }, 2, 4).buf, flat.buf);
  const again = rt.chunk_slice(flat, 2, 2, 4);
  assert.equal(again.buf, rows);
  assert.equal(again.off, 1);
  // Another width is no array that exists, so it is a view.
  const thirds = rt.chunk_slice({ buf: flat.buf, off: 0 }, 2, 3, 4);
  assert.deepEqual(Array.from(read(thirds, 1)), [9, 5, 6]);
  // An array alone in its buffer has no neighbours to run into.
  assert.equal(rt.unwindow({ buf: [rows[0]], off: 0 }, 2, 4).buf, rows[0]);
});

test("a pointer to an array finds it wherever it is", () => {
  const rt = loadRuntime();
  rt.lin_init();
  const items = [1, 2, 3, 4];
  assert.equal(rt.array_ref({ buf: [items], off: 0 }, 4), items);
  assert.equal(rt.array_ref(items, 4), items);
  const middle = rt.array_ref({ buf: items, off: 1, w: 2 }, 2);
  middle[1] = 9;
  assert.deepEqual(items, [1, 2, 9, 4]);

  const addr = rt.lin_alloc(16, 4);
  for (let i = 0; i < 4; i++) write(rt.lin_slot(addr + 4 * i, "u32"), i + 1);
  const linear = rt.array_ref(addr + 4, 2, "u32");
  assert.deepEqual(Array.from(linear), [2, 3]);
  linear[0] = 7;
  assert.equal(read(rt.lin_slot(addr + 4, "u32")), 7);
  assert.equal(rt.lin_window(addr, 4, "u32").w, 4);
  const window = { buf: items, off: 0, w: 4 };
  assert.equal(rt.lin_window(window, 4, "u32"), window);
  assert.equal(rt.lin_window(0, 4, "u32"), 0);
  // One that is not written yet is made, for somebody to write into it.
  const place = { buf: new Array(1), off: 0 };
  const made = rt.array_ref(place, 4);
  made[3] = 1;
  assert.deepEqual([place.buf[0].length, place.buf[0][3], rt.array_ref(place, 4) === made], [4, 1, true]);
  assert.equal(rt.array_ref(rt._dangling(4), 4), undefined);
  assert.throws(() => rt.array_ref(0, 4, "u32"), /does not name an array/);
});

test("an element of a slice is a slot in either model", () => {
  const rt = loadRuntime();
  rt.lin_init();
  const items = { buf: [1, 2, 3], off: 1, len: 2 };
  assert.equal(read(rt.slice_slot(items, 1, 4, "u32")), 3);
  const addr = rt.lin_alloc(16, 8);
  write(rt.lin_slot(addr + 8, "u64"), 5n);
  const wide = rt.lin_slice(addr, 2, "u64");
  assert.equal(read(rt.slice_slot(wide, 1, 8, "u64")), 5n);
});

test("an array that moved to linear memory still shows what is there", () => {
  for (const [kind, size, values, other] of [
    ["u8", 1, [1, 2, 3, 4], 200],
    ["bool", 1, [true, false, true, true], false],
    ["i16", 2, [-1, 2, -3, 4], -500],
    ["u32", 4, [1, 2, 0xffffffff, 4], 7],
    ["f64", 8, [0.5, -1, 2, 4], 1e300],
    ["u64", 8, [1n, 2n, 1n << 63n, 4n], 9n],
    ["str", 8, ["a", "bc", "", "d"], "\u00e4"],
  ]) {
    const rt = loadRuntime();
    const array = [...values];
    const p = { buf: array, off: 1 };
    const addr = rt.to_linear(p, 8, kind);
    const slot = (i) => rt.lin_slot(addr + i * size, kind);
    assert.deepEqual(run(slot(-1), 4), values, kind);
    // The array is still the value it was, to everything that looks at one.
    assert.equal(array.length, 4);
    assert.deepEqual([...array], values);
    assert.deepEqual(array.map((v) => v), values);
    assert.deepEqual(Array.from(rt.shallow_copy(array)), values);
    assert.ok(array.every((v, i) => v === values[i]));
    assert.ok(!array.every((v) => v === values[0]));
    // Writes reach it from both sides, and every pointer into it is the same place.
    write(slot(0), other);
    assert.equal(array[1], other);
    array[2] = other;
    assert.equal(read(slot(1)), other);
    assert.equal(rt.to_linear({ buf: array, off: 3 }, 8, kind), addr + 2 * size);
    assert.equal(rt.lin_addr(p), addr);
    assert.ok(rt.ptr_eq({ buf: array, off: 0 }, slot(-1)));
    assert.deepEqual(rt._blocks.get(array).bytes, 4 * size);
  }
});

test("a block that moved is freed once, whatever is in it", () => {
  const rt = loadRuntime();
  const words = rt.unscale(rt.alloc(16, 4), 4, () => 0, "u32");
  for (let i = 0; i < 4; i++) write(words, i + 1, i);
  const at = rt.to_linear({ buf: words.buf, off: 2 }, 4, "u32");
  assert.ok(rt.lin_is_live(at - 8));
  assert.deepEqual(run(words, 4), [1, 2, 3, 4]);
  // The `*mut u8` it was allocated as counts bytes, before and after.
  assert.equal(rt.lin_addr(rt.unscale({ buf: words.buf, off: 4 }, 4, null, "u32")), at - 4);
  rt.dealloc(words, 16, 4);
  assert.ok(!rt.lin_is_live(at - 8));
  assert.equal(read(words), undefined);

  const vec = rt.vec_alloc(3);
  [5, 6, 7].forEach((v, i) => write(vec, v, i));
  const storage = rt.to_linear(vec, 4, "u32");
  assert.ok(rt.lin_is_live(storage));
  rt.vec_dealloc(vec, 3, 4, 4);
  assert.ok(!rt.lin_is_live(storage));
});

test("whatever shows somebody else's elements moves those", () => {
  const rt = loadRuntime();
  const items = [1, 2, 3, 4, 5];
  // Accessors onto a part of an array, chunks of it, and arrays in a row.
  const part = rt.array_ref({ buf: items, off: 1, w: 2 }, 2);
  const at = rt.to_linear({ buf: part, off: 1 }, 4, "u32");
  assert.equal(rt.lin_addr({ buf: items, off: 2 }), at);
  const chunks = rt.chunk_slice({ buf: items, off: 1 }, 2, 2, 4);
  assert.equal(rt.to_linear({ buf: chunks.buf, off: 1 }, 4, "u32"), at + 4);

  const rows = [[1, 2], [3, 4], [5, 6]];
  const flat = rt.unwindow({ buf: rows, off: 0 }, 2, 4, "u32");
  const first = rt.to_linear(flat, 4, "u32");
  assert.deepEqual(run(rt.lin_slot(first, "u32"), 6), [1, 2, 3, 4, 5, 6]);
  write(rt.lin_slot(first + 12, "u32"), 9);
  assert.deepEqual([...rows[1]], [3, 9]);
  assert.equal(rt.lin_addr({ buf: flat.buf, off: 5 }), first + 20);

  // A pointer that reads other values goes to the byte it is at.
  const words = [0x01020304, 0x05060708];
  const byte = rt.offset(rt.scale({ buf: words, off: 0 }, 4, "u32"), 5, 1);
  const moved = rt.to_linear(byte, 1);
  assert.equal(rt.U8[moved], 7);
  assert.equal(rt.lin_addr({ buf: words, off: 1 }), moved - 1);

  // The place may be one field of an object.
  const record = { id: 7, name: "x" };
  const id = rt.to_linear({ buf: record, off: "id" }, 4, "u32");
  write(rt.lin_slot(id, "u32"), 8);
  assert.equal(record.id, 8);
  record.id = 9;
  assert.equal(read(rt.lin_slot(id, "u32")), 9);
  assert.equal(rt.to_linear({ buf: record, off: "id" }, 4, "u32"), id);
  assert.deepEqual({ ...record }, { id: 9, name: "x" });
});

test("pun reads the bytes of numbers as other numbers", () => {
  const rt = loadRuntime();
  assert.equal(rt.pun([1, 2], "u32", "u64"), (2n << 32n) | 1n);
  assert.deepEqual(Array.from(rt.pun((2n << 32n) | 1n, "u64", "u32", [2])), [1, 2]);
  assert.deepEqual(Array.from(rt.pun([-1, 1], "i16", "u8", [4])), [0xff, 0xff, 1, 0]);
  assert.deepEqual(Array.from(rt.pun(1.5, "f32", "u16", [2])), [0, 0x3fc0]);
  assert.deepEqual(rt.pun([[1, 2], [3, 4]], "u16", "u64"), 0x0004000300020001n);
  assert.deepEqual(Array.from(rt.pun(0x0004000300020001n, "u64", "u16", [2, 2]), (row) => Array.from(row)), [[1, 2], [3, 4]]);
  assert.deepEqual(Array.from(rt.pun([1, 0], "u8", "bool", [2])), [true, false]);
  assert.equal(rt.pun(new Uint8Array([1, 0, 0, 0]), "u8", "i32"), 1);
  assert.equal(rt.pun([undefined, 1], "u32", "u64"), 1n << 32n);
});

test("a vector takes over storage of another type as its own values", () => {
  const rt = loadRuntime();
  const block = rt.unscale(rt.alloc(3, 1), 1, () => 0, "u8");
  [1, 0x80, 0xff].forEach((v, i) => write(block, v, i));
  const signed = rt.vec_from_raw(rt.recast(block, "u8", "i8"), 3, 1, "i8");
  assert.deepEqual(Array.from(signed.buf), [1, -128, -1]);
  const rows = [[1, 2], [3, 4]];
  assert.deepEqual(Array.from(rt.vec_from_raw(rt.unwindow({ buf: rows, off: 0 }, 2, 4), 4, 4, "u32").buf), [1, 2, 3, 4]);
});

test("a header and its tail share a block, down to the innermost header", () => {
  const rt = loadRuntime();
  const block = rt.alloc(16, 4);
  const header = () => ({ strong: 0, value: { id: 0 } });
  const rc = rt.retype_rc(block, header, 4, 2, ["value"]);
  assert.equal(rc.meta, 2);
  const rec = read(rc.ptr);
  assert.deepEqual(Object.keys(rec), ["strong", "value"]);
  const outer = rt.tail_slice(rc.ptr, "tail", 2);
  const inner = rt.tail_slice(rec.value, "tail", 2);
  assert.equal(inner.buf, outer.buf);
  assert.equal(inner.off, outer.off);
  // A second cast is the same block, and one to another element is refused.
  assert.equal(read(rt.retype_rc(block, header, 4, 2, ["value"]).ptr), rec);
  assert.throws(() => rt.retype_rc(block, header, 8, 1, ["value"]), /tail of 4-byte elements/);
  assert.throws(() => rt.retype_rc(rt.alloc(8, 4), null, 4, 1), /cannot spell the header/);
  // `Rc<[T]>` casts its block to a `*mut T` first, whether or not the header is as long as one.
  for (const size of [1, 4, 8, 12, 28]) {
    for (const len of [0, 1, 3]) {
      const fresh = rt.alloc(8 + size * len, 4);
      const { ptr } = rt.retype_rc(rt.unscale(fresh, size, null), header, size, len, ["value"]);
      assert.equal(ptr.buf, fresh.buf);
      assert.equal(ptr.buf.length, 1 + len);
      assert.deepEqual(Object.keys(read(ptr)), ["strong", "value"]);
      rt.dealloc(fresh, 8 + size * len, 4);
    }
  }
  rt.lin_init();
  const addr = rt.lin_alloc(16, 4);
  assert.deepEqual({ ...rt.retype_rc(addr, header, 4, 2, ["value"]) }, { ptr: addr, meta: 2 });
});

test("a pointer that lost its type is typed again from what it still says", () => {
  const rt = loadRuntime();
  // One to bytes carries no mark, one to anything else remembers its kind.
  const bytes = { buf: [1, 2, 3, 4], off: 2 };
  assert.equal(read(rt.recast(bytes, undefined, "u16")), 0x0403);
  assert.equal(rt.recast(bytes, undefined, "u8"), bytes);
  const words = rt.erase({ buf: [1, 0x0403_0201], off: 1 }, 4, "u32");
  assert.equal(read(rt.recast(words, undefined, "u16")), 0x0201);
  assert.equal(read(rt.recast(words, undefined, "u32")), 0x0403_0201);
  // One that knows its size only is to what has that size, and otherwise to what is in there.
  const sized = rt.erase({ buf: ["a"], off: 0 }, 8);
  assert.deepEqual(where(rt.recast(sized, undefined, "str")), [sized.buf, 0]);
  const holder = rt.erase({ buf: [{ a: 1n }, { a: 2n }], off: 1 }, 16);
  assert.deepEqual(where(rt.recast(holder, undefined, "u64")), [holder.buf[1], "a"]);
  assert.throws(() => rt.recast(rt.offset(rt.recast(holder, undefined, "u8"), 3, 1), undefined, "u64"), /at byte 19 of 16-byte/);
  // A row of scalars, from the array itself and from a byte in it.
  // An enum that is an object goes on as itself: what it was erased from is that object, or an
  // aggregate it is the first field of, and not the first field of the enum.
  const flag = ["#n", 1, null, 1, 0, 0, 2, "a", "bool"];
  const mode = ["#o", 1, ["On", "Off"], 0, "u8", [0, 1]];
  for (const [kind, value, other] of [
    [flag, { $: 1, a: true }, { $: 0 }],
    [flag, { $: 0 }, { $: 1, a: false }],
    [mode, { TAG: "Off" }, { TAG: "On" }],
  ]) {
    const place = { buf: ["before", value], off: 1 };
    const whole = rt.recast(rt.tail_rec(place, 1), undefined, kind);
    assert.equal(read(whole), value);
    write(whole, other);
    assert.equal(place.buf[1], other);
    const outer = { first: value, second: 3 };
    const { buf, off } = rt.recast(outer, undefined, kind);
    assert.deepEqual([buf === outer, off], [true, "first"]);
  }

  const row = rt.erase([5, 6, 7], 4, "u32");
  const back = rt.window(rt.recast(row, undefined, "u32"), 3, "u32");
  assert.deepEqual([back.buf === row, back.off, back.w], [true, 0, 3]);
  assert.deepEqual(rt.read_array(rt.window(rt.recast(words, undefined, "u8"), 3, "u8"), 3), [1, 2, 3]);
  // What was behind a `*const dyn` does not say, so it is what the cast makes of it.
  const behind = rt.erase([5, 6], 8);
  assert.equal(read(rt.recast(behind, undefined, "u32")), 5);
  assert.equal(read(rt.recast([5, 6], undefined, "u16")), 0x0605);
  // An aggregate, from a byte of the one before it.
  const all = [{ a: 1 }, { a: 2 }];
  assert.equal(read(rt.thin(rt.offset(rt.scale({ buf: all, off: 0 }, 8), 8, 1), 8)), all[1]);
  // The same from the object, which is what an erased pointer to an aggregate is, and which
  // remembers where it is. It stays bytes for as long as nobody says what they are.
  const first = rt.tail_rec({ buf: all, off: 0 }, 8);
  assert.equal(first, all[0]);
  const second = rt.thin(rt.offset(rt.recast(first, undefined, "u8"), 8, 1), 0);
  assert.equal(rt.addr(second, 1) - rt.addr(first, 1), 8);
  assert.deepEqual(where(rt.thin(second, 8, { a: 0 })), [all, 1]);
  assert.deepEqual(where(rt.recast(second, undefined, "u32")), [all[1], "a"]);
  // One in a heap block, whose size the block knows, and one that is nowhere.
  const heap = rt.unscale(rt.alloc(16, 8), 16, null);
  heap.buf[0] = { a: 7 };
  const boxed = rt.recast(rt.tail_rec(heap), undefined, "u8");
  assert.equal(rt.addr(boxed, 1), rt.addr(heap, 16));
  assert.deepEqual(where(rt.thin(boxed, 16, { a: 0 })), [heap.buf, 0]);
  rt.dealloc(boxed, 16, 8);
  const owned = rt.box_new({ a: 5 });
  assert.deepEqual(where(rt.thin(rt.recast(rt.tail_rec(owned, 16), undefined, "u8"), 16, { a: 0 })), [owned.buf, 0]);
  const nowhere = { a: 1 };
  assert.equal(rt.recast(nowhere, undefined, "u8"), nowhere);
});

test("a slice of arrays is made from an erased pointer to one of them", () => {
  const rt = loadRuntime();
  const rows = [[1, 2], [3, 4], [5, 6]];
  const slice = rt.chunk_slice(rt.erase(rt.tail_rec({ buf: rows, off: 1 }, 1), 0), 2, 2, 4);
  assert.deepEqual([...where(slice), slice.len], [rows, 1, 2]);
});

test("a mask moves a pointer down within its allocation", () => {
  const rt = loadRuntime();
  const words = { buf: [1, 2, 3, 4], off: 3 };
  const at = (p) => rt.addr(p, 1) - rt.addr({ buf: words.buf, off: 0 }, 4);
  const bytes = rt.offset(rt.scale(words, 4, "u32"), 3, 1);
  for (const [mask, expected] of [[~0 >>> 0, 15], [~3 >>> 0, 12], [~7 >>> 0, 8], [~0xfff >>> 0, 0]]) {
    const masked = rt.mask(bytes, mask);
    assert.equal(at(masked), expected);
    if (expected % 4 === 0) assert.equal(read(rt.unscale(masked, 4, null, "u32")), expected / 4 + 1);
  }
  assert.equal(rt.addr(rt.mask(bytes, 0), 1), 0);
  assert.equal(rt.addr(rt.mask(bytes, 7), 1), 7);
  assert.equal(rt.mask(0, ~0), 0);
  assert.equal(rt.mask(0x1237, ~0xf >>> 0), 0x1230);
  rt.lin_init();
  const linear = rt.lin_alloc(32, 16);
  assert.equal(rt.addr(rt.mask(rt.lin_slot(linear + 21, "u8"), ~0xf >>> 0), 1), linear + 16);
});

test("a vector whose storage moved to linear memory grows there", () => {
  const rt = loadRuntime();
  for (const [kind, size, values] of [["u32", 4, [1, 2]], ["u16", 2, [1, 2]], ["u64", 8, [1n, 2n]], ["bool", 1, [true, false]], ["str", 8, ["a", "b"]]]) {
    const v = rt.vec_alloc(2);
    [v.buf[0], v.buf[1]] = values;
    rt.to_linear(v, size, kind);
    const grown = rt.vec_realloc(v, 2, 4, size, size, kind);
    grown.buf[grown.off + 2] = values[0];
    rt.copy({ buf: grown.buf, off: grown.off + 1 }, grown, 3, undefined, kind);
    assert.deepEqual([0, 1, 2, 3].map((i) => grown.buf[grown.off + i]), [values[0], values[0], values[1], values[0]], kind);
    rt.vec_dealloc(grown, 4, size, size);
    assert.equal(rt.lin_is_live(rt.lin_addr(grown)), false);
  }
});

test("a pointer that lost its type finds the first field with the shape it is cast to", () => {
  const rt = loadRuntime();
  const all = [0, 1].map((n) => ({ sub: { head: { id: n, hash: 1n }, extra: 5 }, tag: 9 }));
  const head = { id: 0, hash: 0 };
  const at = (p) => p.buf[p.off];
  // Inward, from the object itself, a place it lives in, or a byte of either.
  assert.equal(at(rt.thin(all[1], 16, head)), all[1].sub.head);
  assert.equal(at(rt.thin({ buf: all, off: 1 }, 16, head)), all[1].sub.head);
  const bytes = rt.offset(rt.scale({ buf: all, off: 0 }, 40), 40, 1);
  assert.equal(at(rt.unscale(bytes, 16, () => ({ id: 0, hash: 0n }))), all[1].sub.head);
  assert.equal(at(rt.unscale(bytes, 16, head)), all[1].sub.head);
  assert.equal(at(rt.unscale(bytes, 4, () => 0)), 1);
  assert.equal(at(rt.recast(all[1], undefined, "u32")), 1);
  // Outward, from a field to what it is the first field of.
  const sub = { buf: all[1], off: "sub" };
  assert.equal(at(rt.unscale(rt.scale(sub, 24), 40, { sub: 0, tag: 0 })), all[1]);
  assert.equal(at(rt.thin(rt.tail_rec(sub, 24), 40, { sub: 0, tag: 0 })), all[1]);
  // An array holds its first element, and a struct that is not written yet is taken as asked.
  assert.equal(at(rt.thin([{ a: 7 }], 4, { a: 0 })).a, 7);
  const fresh = { buf: [{}], off: 0 };
  assert.equal(rt.thin(fresh, 4, { a: 0 }), fresh);
  const partly = { buf: [{ a: 1 }], off: 0 };
  assert.equal(rt.thin(partly, 8, { a: 0, b: 0 }), partly);
  // Neither has a field in common.
  assert.throws(() => rt.thin({ a: 1 }, 8, { x: 0, y: 0 }), /names no 8-byte value/);
  assert.throws(() => rt.unscale(rt.scale({ buf: [{ a: 1 }], off: 0 }, 16), 8, { x: 0 }), /does not name a 8-byte one/);
  assert.throws(() => rt.unscale(rt.scale({ buf: [{ TAG: "A" }], off: 0 }, 16), 4, () => 0), /does not name a 4-byte one/);
  // Nothing is asked of a pointer whose type was never in doubt.
  assert.equal(rt.thin(partly, 8), partly);
});

test("an erased object has the address of the place it is in", () => {
  const rt = loadRuntime();
  const all = [{ a: 1 }, { a: 2 }, { a: 3 }];
  const base = rt.addr({ buf: all, off: 0 }, 8);
  assert.equal(rt.addr(rt.tail_rec({ buf: all, off: 2 }, 8), 1), base + 16);
  // Also if a reference to it had a box of its own that nobody knows the address of.
  rt.box(all[1]);
  assert.equal(rt.addr(rt.tail_rec({ buf: all, off: 1 }, 8), 1), base + 8);
  assert.equal(rt.box(all[1]).buf, all);
  // An address that was given out stays.
  const one = { a: 4 };
  const known = rt.addr(rt.box(one), 8);
  rt.tail_rec({ buf: [all[0], one], off: 1 }, 8);
  assert.equal(rt.addr(one, 1), known);
  // An object that was never seen in a place, and a row, have one of their own.
  const lone = { a: 5 };
  assert.equal(rt.addr(lone, 8), rt.addr(lone, 8));
  const row = rt.tail_rec({ buf: [[1, 2], [3, 4]], off: 1 }, 4);
  assert.equal(rt.addr(row, 4), rt.addr({ buf: row, off: 0 }, 4));
});

test("a `&mut str` has bytes of its own, and freeing them is nothing", () => {
  const rt = loadRuntime();
  const shared = rt.str_bytes("abc");
  for (const kept of ["abc", shared]) {
    const own = rt.str_own(kept);
    own.buf[own.off] = 65;
    assert.equal(rt.as_str(own), "Abc");
    assert.equal(rt.str_own(own), own);
    rt.dealloc({ buf: own.buf, off: own.off }, own.len, 1);
  }
  assert.equal(rt.as_str(rt.str_bytes("abc")), "abc");
  // A part of a shared string is a string of its own, and so is an empty one.
  const part = rt.str_own({ buf: shared.buf, off: 1, len: 2 });
  assert.deepEqual([part.off, part.len, rt.as_str(part)], [0, 2, "bc"]);
  assert.equal(rt.str_own("").len, 0);
  // Bytes that never were a string are written to where they are.
  const bytes = { buf: [104, 105], off: 0, len: 2 };
  assert.equal(rt.str_own(bytes), bytes);
});
