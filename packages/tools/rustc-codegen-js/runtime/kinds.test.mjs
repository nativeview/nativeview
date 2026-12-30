import assert from "node:assert/strict";
import test from "node:test";

import { loadRuntime } from "./testing.mjs";

const FLAG = ["#n", 1, ["None", "Some"], 1, 0, 0, 2, "_0", "bool"];

// Two values per kind. `make` runs once linear memory exists, because pointer values need it.
const read = (p) => p.buf[p.off];
const KINDS = [
  ["u8", 1, () => [0, 0xff]],
  ["i8", 1, () => [-128, 127]],
  ["u16", 2, () => [0, 0xffff]],
  ["i16", 2, () => [-0x8000, 0x7fff]],
  ["u32", 4, () => [0, 0xffff_ffff]],
  ["i32", 4, () => [-0x8000_0000, 0x7fff_ffff]],
  ["f32", 4, () => [-0, 1.5]],
  ["f64", 8, () => [Number.MIN_VALUE, -Infinity]],
  ["u64", 8, () => [0n, 0xffff_ffff_ffff_ffffn]],
  ["i64", 8, () => [-0x8000_0000_0000_0000n, 1n]],
  ["u128", 16, () => [(1n << 128n) - 1n, 1n << 64n]],
  ["i128", 16, () => [-(1n << 127n), -1n]],
  ["bool", 1, () => [true, false]],
  ["str", 8, () => ["", "h\u00e9llo \u{1f600}"]],
  ["dyn", 8, () => [{ ptr: { a: 1 }, meta: ["vt"] }, { ptr: { b: 2 }, meta: ["vt2"] }]],
  ["ptr", 4, () => [{ id: 1 }, () => 3]],
  ["*u32", 4, () => [{ buf: [7, 8], off: 1 }, { buf: { f: 1 }, off: "f" }]],
  ["[i16", 8, () => [{ buf: [1, -2], off: 0, len: 2 }, { buf: [3], off: 0, len: 1 }]],
  [["#v", 2, ["A", "B"], 0, "u16", [500, 9]], 2, () => ["B", "A"]],
  [["#v", 1, null, 0, "i8", [-1, 3]], 1, () => [1, 0]],
  [["#o", 1, ["Ok", "Err"]], 1, () => [{ TAG: "Err" }, { TAG: "Ok" }]],
  [FLAG, 1, () => [{ TAG: "Some", _0: true }, { TAG: "None" }]],
];
const nameOf = (kind) => (typeof kind === "string" ? kind : `${kind[0]} ${kind[1]}`);
// The runtime makes its records in another realm, so they are rebuilt here to compare them
// structurally. An enum view reads as the value it shows.
const own = (v) => {
  if (Array.isArray(v)) return Array.from(v, own);
  if (v === null || typeof v !== "object") return v;
  return Object.fromEntries(Object.entries(v).filter(([, x]) => x !== undefined).map(([k, x]) => [k, own(x)]));
};
const same = (actual, expected, message) => assert.deepEqual(own(actual), own(expected), message);

test("every kind stores and loads through a slot at every alignment", () => {
  const rt = loadRuntime();
  const mem = rt.lin_alloc(96, 16);
  for (const [kind, size, make] of KINDS) {
    const { size: measured } = rt.elem_codec(kind);
    assert.equal(measured, size, nameOf(kind));
    const [a, b] = make();
    for (let shift = 0; shift < size; shift++) {
      rt.U8.fill(0xaa, mem, mem + 96);
      const p = rt.lin_slot(mem + 16 + shift, kind);
      p.buf[p.off] = a;
      p.buf[p.off + 1] = b;
      const what = `${nameOf(kind)} at +${shift}`;
      same([read(p), p.buf[p.off + 1]], [a, b], what);
      // The value is where the address says, and nothing beside it was touched.
      same(rt.elem_codec(kind).load(mem + 16 + shift + size), b, what);
      const around = [...rt.U8.subarray(mem, mem + 16 + shift), ...rt.U8.subarray(mem + 16 + shift + 2 * size, mem + 96)];
      assert.ok(around.every((byte) => byte === 0xaa), what);
      // Address, arithmetic and identity all follow the element size.
      assert.equal(rt.lin_addr(p), mem + 16 + shift, what);
      assert.equal(rt.addr({ buf: p.buf, off: p.off + 1 }, size), mem + 16 + shift + size, what);
      assert.equal(rt.ptr_eq({ buf: p.buf, off: p.off + 1 }, rt.lin_slot(mem + 16 + shift + size, kind)), true, what);
      assert.equal(rt.offset_from({ buf: p.buf, off: p.off + 1 }, mem + 16 + shift, size), 1, what);
      assert.equal(rt.lin_slot(p, kind).buf, p.buf, what);
    }
  }
});

test("copy moves every kind between and within the two models", () => {
  const rt = loadRuntime();
  const mem = rt.lin_alloc(128, 16);
  for (const [kind, size, make] of KINDS) {
    const what = nameOf(kind);
    const [a, b] = make();
    const src = [undefined, a, b];
    for (const op of ["copy", "copy_nonoverlapping"]) {
      rt.U8.fill(0, mem, mem + 128);
      rt[op](rt.lin_slot(mem, kind), { buf: src, off: 1 }, 2, undefined, kind);
      rt[op](rt.lin_slot(mem + 48, kind), mem, 2, undefined, kind);
      const out = [0, 0, 0];
      rt[op]({ buf: out, off: 1 }, rt.lin_slot(mem + 48, kind), 2, undefined, kind);
      same(out, [0, a, b], what);
      const rec = { f: undefined };
      rt[op]({ buf: rec, off: "f" }, mem + size, 1, undefined, kind);
      same(rec.f, b, what);
      // What came out is a value of its own, not a view of the bytes it was read from.
      rt.U8.fill(0, mem, mem + 128);
      same(out, [0, a, b], what);
      if (rec.f !== null && typeof rec.f === "object") assert.equal(rec.f._enumLinAddr, undefined, what);
    }
  }
});

test("copy of overlapping runs is right in both directions and at an odd address", () => {
  const rt = loadRuntime();
  const mem = rt.lin_alloc(64, 16);
  for (const shift of [0, 1, 3]) {
    const at = (i) => rt.lin_slot(mem + shift + i * 4, "u32");
    const all = () => [0, 1, 2, 3, 4].map((i) => read(at(i)));
    [10, 20, 30, 40, 50].forEach((v, i) => { const p = at(i); p.buf[p.off] = v; });
    rt.copy(at(1), at(0), 4, undefined, "u32");
    assert.deepEqual(all(), [10, 10, 20, 30, 40]);
    rt.copy(at(0), at(2), 3, undefined, "u32");
    assert.deepEqual(all(), [20, 30, 40, 30, 40]);
  }
});

test("an uninitialized element copies into linear memory as zero", () => {
  const rt = loadRuntime();
  const mem = rt.lin_alloc(16, 16);
  for (const kind of ["u8", "i32", "f64", "bool", "u64", "i64", "u128", "i128", "ptr", "str", "[u8", "dyn"]) {
    rt.U8.fill(0xff, mem, mem + 16);
    const { size } = rt.elem_codec(kind);
    rt.copy_nonoverlapping(mem, { buf: [undefined], off: 0 }, 1, undefined, kind);
    assert.ok([...rt.U8.subarray(mem, mem + size)].every((b) => b === 0), kind);
  }
});

test("a pointer to a scalar keeps its element type through linear memory, however deep", () => {
  const rt = loadRuntime();
  const mem = rt.lin_alloc(64, 8);
  rt.DV.setInt16(mem, -2, true);
  // *const *const i16: the word at mem + 8 is the address of the i16.
  const outer = rt.lin_slot(mem + 8, "**i16");
  const middle = rt.lin_slot(mem + 16, "*i16");
  middle.buf[middle.off] = rt.lin_slot(mem, "i16");
  outer.buf[outer.off] = middle;
  assert.equal(rt.DV.getUint32(mem + 16, true), mem);
  assert.equal(rt.DV.getUint32(mem + 8, true), mem + 16);
  assert.equal(read(read(read(outer))), -2);
  // Null and a pointer into the object model are themselves.
  middle.buf[middle.off] = 0;
  assert.equal(read(middle), 0);
  const js = { buf: [5], off: 0 };
  middle.buf[middle.off] = js;
  assert.equal(read(middle), js);
  // Slices of slices of strings.
  const text = rt.lin_alloc(16, 4);
  rt.lin_slot(text, "str").buf[text / 8] = "ab";
  rt.lin_slot(text + 8, "str").buf[text / 8 + 1] = "c";
  const rows = rt.lin_slot(mem + 24, "[str");
  rows.buf[rows.off] = rt.lin_slice(text, 2, "str");
  const table = rt.lin_slice(mem + 24, 1, "[str");
  const row = table.buf[table.off];
  assert.deepEqual([0, 1].map((i) => row.buf[row.off + i]), ["ab", "c"]);
});

test("a kind can refer back to itself, for a transparent type that holds a pointer to itself", () => {
  const rt = loadRuntime();
  const mem = rt.lin_alloc(8, 4);
  // struct Node(*const Node): the word at mem points at mem + 4, which points back.
  rt.DV.setUint32(mem, mem + 4, true);
  rt.DV.setUint32(mem + 4, mem, true);
  let p = rt.lin_slot(mem, "*^1");
  for (let i = 0; i < 5; i++) {
    assert.equal(rt.lin_addr(p), mem + 4 * (i % 2));
    p = read(p);
  }
});

test("a reference to an enum object comes back as the object it points at", () => {
  const rt = loadRuntime();
  const mem = rt.lin_alloc(16, 4);
  const byRef = [`&${FLAG[0]}`, ...FLAG.slice(1)];
  const byPtr = [`*${FLAG[0]}`, ...FLAG.slice(1)];
  rt.elem_codec(FLAG).set(mem, { TAG: "Some", _0: false });
  const view = rt.lin_get(mem, FLAG);
  const [ref, ptr] = [rt.lin_slot(mem + 4, byRef), rt.lin_slot(mem + 8, byPtr)];
  ref.buf[ref.off] = view;
  ptr.buf[ptr.off] = rt.lin_slot(mem, FLAG);
  assert.equal(rt.DV.getUint32(mem + 4, true), mem);
  assert.equal(rt.DV.getUint32(mem + 8, true), mem);
  rt.overwrite(read(ref), { TAG: "Some", _0: true });
  assert.equal(rt.U8[mem], 1);
  assert.equal(read(read(ptr))._0, true);
  // A pointer to the payload is a pointer to the enum's own byte.
  const payload = { buf: view, off: "_0" };
  assert.equal(rt.lin_addr(payload), mem);
  assert.equal(read(rt.lin_slot(payload, "bool")), true);
  payload.buf[payload.off] = false;
  assert.equal(rt.U8[mem], 0);
  // From every form a pointer to one can have, and in the object model.
  for (const p of [mem, view, rt.lin_slot(mem, FLAG), { buf: rt.U8, off: mem }]) {
    same(rt.lin_get(p, FLAG), { TAG: "Some", _0: false });
  }
  const js = { TAG: "None" };
  assert.equal(rt.lin_get(js, FLAG), js);
  assert.equal(rt.lin_get({ buf: [js], off: 0 }, FLAG), js);
  ref.buf[ref.off] = js;
  assert.equal(read(ref), js);
});

test("an erased pointer keeps the slot it was made from", () => {
  const rt = loadRuntime();
  const mem = rt.lin_alloc(16, 4);
  const erased = rt.lin_slot(mem + 8, "ptr");
  const word = rt.lin_slot(mem, "u32");
  erased.buf[erased.off] = word;
  assert.deepEqual([read(erased).buf === rt.U32, read(erased).off], [true, mem / 4]);
  assert.equal(rt.addr(read(erased), 4), mem);
  erased.buf[erased.off] = mem;
  assert.equal(read(erased), mem);
});

test("addresses outside memory are not slots", () => {
  const rt = loadRuntime();
  assert.equal(rt.lin_slot(0, "u32"), 0);
  assert.equal(rt.lin_slot(0xffff_ffff, "u32"), 0xffff_ffff);
  const buf = [1, 2];
  const addr = rt.expose({ buf, off: 1 }, 4);
  assert.equal(rt.lin_slot(addr, "u32"), addr);
  same(rt.from_addr(addr, 4, "u32"), { buf, off: 1 });
  const mem = rt.lin_alloc(8, 4);
  assert.equal(rt.from_addr(mem, 4, "u32").buf, rt.U32);
  assert.equal(rt.from_addr(mem, 8), mem);
  assert.equal(rt.from_addr(8, 4, "u32"), 8);
});

test("a dangling pointer is one place, as a number and as a slot", () => {
  const rt = loadRuntime();
  const mem = rt.lin_alloc(8, 4);
  const slot = rt._dangling(4);
  for (const [a, b, same] of [[4, slot, true], [slot, 4, true], [8, slot, false], [0, slot, false], [mem, slot, false], [slot, mem, false]]) {
    assert.equal(rt.ptr_eq(a, b), same);
  }
});

test("byte views of JavaScript values encode them by kind", () => {
  const rt = loadRuntime();
  const dv = new DataView(new ArrayBuffer(16));
  dv.setFloat64(0, -1.5, true);
  dv.setFloat64(8, 1e300, true);
  const floats = { buf: [-1.5, 1e300], off: 0 };
  const bytes = rt.scale(floats, 8, "f64");
  const slice = rt.slice(bytes, 16);
  assert.deepEqual(Array.from({ length: 16 }, (_, i) => slice.buf[slice.off + i]), [...new Uint8Array(dv.buffer)]);
  // A read from the middle, across two elements.
  const mid = rt.slice(rt.offset(bytes, 5, 1), 6);
  assert.deepEqual(Array.from({ length: 6 }, (_, i) => mid.buf[mid.off + i]), [...new Uint8Array(dv.buffer, 5, 6)]);

  // Copies of bytes in and out, whole elements or not.
  const words = [0x04030201, -1];
  const view = rt.scale({ buf: words, off: 0 }, 4, "i32");
  const mem = rt.lin_alloc(16, 4);
  rt.copy_nonoverlapping({ buf: rt.U8, off: mem }, view, 8, undefined, "u8");
  assert.deepEqual([rt.DV.getInt32(mem, true), rt.DV.getInt32(mem + 4, true)], words);
  rt.copy({ buf: rt.U8, off: mem }, rt.offset(view, 1, 1), 4, undefined, "u8");
  assert.deepEqual([...rt.U8.subarray(mem, mem + 4)], [2, 3, 4, 0xff]);
  rt.copy(rt.offset(view, 2, 1), { buf: [9, 8, 7, 6], off: 0 }, 4);
  assert.deepEqual(words, [0x08090201, (0xffff0607 | 0)]);
  const rec = { f: 0x01020304 };
  const field = rt.scale({ buf: rec, off: "f" }, 4, "u32");
  rt.copy_nonoverlapping(rt.offset(field, 1, 1), { buf: rt.U8, off: mem }, 2, undefined, "u8");
  assert.equal(rec.f, 0x01030204);
  assert.throws(() => rt.copy(rt.offset(field, 3, 1), { buf: [1, 2], off: 0 }, 2), /field `f`/);
  assert.throws(() => rt.slice(rt.scale({ buf: [{ x: 1 }], off: 0 }, 4), 4), /no byte form/);
});

test("compare_bytes answers across models, scales and views", () => {
  const rt = loadRuntime();
  const mem = rt.lin_alloc(16, 4);
  const js = [1, 0x100, -5];
  js.forEach((v, i) => rt.DV.setInt32(mem + 4 * i, v, true));
  const forms = {
    address: mem,
    bytes: { buf: rt.U8, off: mem },
    view: rt.lin_slot(mem, "i32"),
    values: rt.scale({ buf: js, off: 0 }, 4, "i32"),
    plain: { buf: [...rt.U8.subarray(mem, mem + 12)], off: 0 },
  };
  for (const [an, a] of Object.entries(forms)) {
    for (const [bn, b] of Object.entries(forms)) {
      assert.equal(rt.compare_bytes(a, b, 12), 0, `${an}/${bn}`);
      assert.equal(rt.compare_bytes(a, b, 0), 0);
    }
  }
  const other = rt.scale({ buf: [1, 0x101, -5], off: 0 }, 4, "i32");
  for (const [an, a] of Object.entries(forms)) {
    assert.ok(rt.compare_bytes(a, other, 12) < 0, an);
    assert.ok(rt.compare_bytes(other, a, 12) > 0, an);
  }
});

test("write_bytes counts elements and gives every kind the value its bytes spell", () => {
  const rt = loadRuntime();
  const mem = rt.lin_alloc(64, 16);
  for (const [kind, zero, ff] of [
    ["u16", 0, 0xffff], ["i32", 0, -1], ["u64", 0n, 0xffff_ffff_ffff_ffffn], ["i128", 0n, -1n], ["f32", 0, NaN], ["f64", 0, NaN],
  ]) {
    const { size } = rt.elem_codec(kind);
    rt.U8.fill(0x11, mem, mem + 64);
    rt.write_bytes(rt.lin_slot(mem, kind), 0xff, 2, zero, kind);
    assert.ok([...rt.U8.subarray(mem, mem + 2 * size)].every((b) => b === 0xff), kind);
    assert.equal(rt.U8[mem + 2 * size], 0x11, kind);
    const js = [zero, zero, zero];
    rt.write_bytes({ buf: js, off: 0 }, 0xff, 2, zero, kind);
    assert.deepEqual(js, [ff, ff, zero], kind);
    rt.write_bytes({ buf: js, off: 0 }, 0, 2, zero, kind);
    assert.deepEqual(js, [zero, zero, zero], kind);
  }
  // One-byte elements carry their value already, signed or boolean, in either model.
  rt.write_bytes(rt.lin_slot(mem, "i8"), -1, 2);
  assert.deepEqual([...rt.U8.subarray(mem, mem + 3)], [0xff, 0xff, 0xff]);
  rt.write_bytes(rt.lin_slot(mem, "bool"), true, 1);
  assert.equal(rt.U8[mem], 1);
  // An aggregate has a zero and no other value, and each element gets its own.
  const recs = [null, null];
  rt.write_bytes({ buf: recs, off: 0 }, 0, 2, () => ({ x: 0 }), 4);
  assert.deepEqual(recs, [{ x: 0 }, { x: 0 }]);
  assert.notEqual(recs[0], recs[1]);
  assert.throws(() => rt.write_bytes({ buf: recs, off: 0 }, 1, 2, () => ({ x: 0 }), 4), /aggregate/);
});

test("swap through a live enum view exchanges the values", () => {
  const rt = loadRuntime();
  const kind = FLAG;
  const mem = rt.lin_alloc(2, 1);
  rt.elem_codec(kind).set(mem, { TAG: "Some", _0: true });
  rt.elem_codec(kind).set(mem + 1, { TAG: "None" });
  const clone = (v) => rt.shallow_copy(v);
  rt.swap(rt.lin_slot(mem, kind), rt.lin_slot(mem + 1, kind), clone);
  assert.deepEqual([...rt.U8.subarray(mem, mem + 2)], [2, 1]);
  const js = { buf: [{ TAG: "Some", _0: false }], off: 0 };
  rt.swap(rt.lin_slot(mem + 1, kind), js, clone);
  assert.equal(rt.U8[mem + 1], 0);
  same(js.buf[0], { TAG: "Some", _0: true });
  assert.equal(js.buf[0]._enumLinAddr, undefined);
});

test("a Vec takes over a linear buffer of any kind, and frees it once", () => {
  const rt = loadRuntime();
  for (const [kind, size, make] of KINDS) {
    const what = nameOf(kind);
    const [a, b] = make();
    const mem = rt.lin_alloc(2 * size, 16);
    rt.elem_codec(kind).set(mem, a);
    rt.elem_codec(kind).set(mem + size, b);
    const v = rt.vec_from_raw(rt.lin_slot(mem, kind), 2, size, kind);
    same(v, { buf: [a, b], off: 0 }, what);
    assert.equal(rt.lin_is_live(mem), false, what);
    rt.vec_dealloc(v, 2, size, 1);
    assert.equal(v.buf.length, 0, what);
  }
  const raw = rt.lin_alloc(8, 4);
  assert.throws(() => rt.vec_from_raw(raw, 1, 8, undefined), /8-byte aggregates/);
  assert.ok(rt.lin_is_live(raw));
});

test("the allocator finds the block behind every form of pointer", () => {
  const rt = loadRuntime();
  // A promoted byte block, by its own slot, by handle and by address.
  for (const form of [(p) => p, (p) => rt.handle_of(p), (p) => rt.expose(p, 1), (p) => rt.lin_slot(p, "u32")]) {
    const p = rt.alloc(8, 4);
    const addr = rt.to_linear(p, 4);
    assert.ok(rt.lin_is_live(addr));
    rt.dealloc(form(p), 8, 4);
    assert.equal(rt.lin_is_live(addr), false);
  }
  // One that never left the object model, by synthetic address.
  const q = rt.alloc(8, 4);
  const at = rt.expose(q, 1);
  rt.dealloc(at, 8, 4);
  assert.throws(() => rt.unscale(q, 8, null), /freed/);
  assert.equal(rt.from_addr(at, 1), at);
  rt.dealloc(at, 8, 4);
  // A typed slot grows in place and stays typed.
  const w = rt.lin_slot(rt.lin_alloc(8, 4), "u32");
  w.buf[w.off + 1] = 77;
  const grown = rt.vec_realloc(w, 2, 64, 4, 4, "u32");
  assert.equal(grown.buf, rt.U32);
  assert.equal(grown.buf[grown.off + 1], 77);
  rt.vec_dealloc(grown, 64, 4, 4);
  assert.equal(rt.lin_is_live(rt.lin_addr(grown)), false);
});

test("array windows and chunks over linear memory use the element's kind", () => {
  const rt = loadRuntime();
  const mem = rt.lin_alloc(24, 4);
  for (let i = 0; i < 6; i++) rt.DV.setUint32(mem + 4 * i, 100 + i, true);
  assert.deepEqual(rt.read_array(rt.window(mem + 4, 2, "u32"), 2), [101, 102]);
  const chunks = rt.chunk_slice(mem, 3, 2, 4, "u32");
  assert.deepEqual([0, 1, 2].map((i) => [...chunks.buf[i]]), [[100, 101], [102, 103], [104, 105]]);
  chunks.buf[1][1] = 7;
  assert.equal(rt.DV.getUint32(mem + 12, true), 7);
  const flat = rt.unwindow({ buf: chunks.buf, off: 1 }, 2, 4, "u32");
  assert.equal(rt.lin_addr(flat), mem + 8);
  assert.equal(read(flat), 102);
  const whole = rt.unwindow_slice(mem, 6, 4, "u32");
  assert.deepEqual([whole.buf[whole.off], whole.len], [100, 6]);
});

test("arrays are copied, swapped and filled wherever their elements are", () => {
  const rt = loadRuntime();
  const plain = (v) => JSON.parse(JSON.stringify(v));
  const slots = (all) => {
    const values = plain(all);
    const flat = [undefined, ...values, undefined];
    return [
      { p: { buf: [values.slice()], off: 0 }, get() { return this.p.buf[0]; } },
      { p: { buf: flat, off: 1, w: values.length }, get: () => flat.slice(1, 1 + values.length) },
      { p: rt.box(values.slice()), get() { return this.p.buf[0]; } },
      { p: { buf: { all: values.slice() }, off: "all" }, get() { return this.p.buf.all; } },
    ];
  };
  for (const [a, b] of [[[1, 2, 3], [4, 5, 6]], [[{ n: 1 }, { n: 2 }], [{ n: 3 }, { n: 4 }]]]) {
    for (let i = 0; i < 4; i++) {
      for (let j = 0; j < 4; j++) {
        for (const move of [rt.copy, rt.copy_nonoverlapping]) {
          const [from, to] = [slots(a)[i], slots(b)[j]];
          const kept = to.p.buf[to.p.off];
          move(to.p, from.p, 1, rt.clone_val, 12);
          assert.deepEqual(plain(to.get()), a);
          // What was copied is nobody's alias, and a local is still the same array.
          if (typeof a[0] === "object") from.get()[0].n = 9;
          assert.deepEqual(plain(to.get()), a);
          if (j === 2) assert.equal(to.p.buf[0], kept);
        }
        const [x, y] = [slots(a)[i], slots(b)[j]];
        rt.swap(x.p, y.p, rt.clone_val);
        assert.deepEqual([plain(x.get()), plain(y.get())], [b, a]);
      }
    }
  }
  // Several at once, also onto themselves.
  const flat = [1, 2, 3, 4, 5, 6];
  rt.copy({ buf: flat, off: 2, w: 2 }, { buf: flat, off: 0, w: 2 }, 2, rt.clone_val, 8);
  assert.deepEqual(flat, [1, 2, 1, 2, 3, 4]);
  const rows = [undefined, undefined, undefined];
  rt.copy_nonoverlapping({ buf: rows, off: 1 }, { buf: flat, off: 2, w: 2 }, 2, rt.clone_val, 8);
  assert.deepEqual(plain(rows), [null, [1, 2], [3, 4]]);
  // From linear memory, and into it.
  const mem = rt.lin_alloc(8, 4);
  rt.copy_nonoverlapping(rt.lin_window(mem, 2, "u32"), { buf: rows, off: 2 }, 1, rt.clone_val, 8);
  assert.deepEqual([rt.DV.getUint32(mem, true), rt.DV.getUint32(mem + 4, true)], [3, 4]);
  rt.copy_nonoverlapping({ buf: rows, off: 0 }, rt.lin_window(mem, 2, "u32"), 1, rt.clone_val, 8);
  assert.deepEqual(plain(rows[0]), [3, 4]);
});

test("arrays of arrays are freed through a pointer to any of them", () => {
  const rt = loadRuntime();
  for (const depth of [1, 2, 3, 4]) {
    const nest = (d) => (d === 0 ? 7 : [nest(d - 1), nest(d - 1)]);
    const size = 4 * 2 ** depth;
    const block = rt.unscale(rt.alloc(size, 4), size / 2, null);
    block.buf[0] = nest(depth - 1);
    block.buf[1] = nest(depth - 1);
    let p = block;
    for (let d = depth - 1, bytes = size / 4; d > 0; d--, bytes /= 2) p = rt.unwindow(p, 2, bytes);
    if (depth > 1) assert.equal(p.buf[2 ** depth - 1], 7);
    assert.equal(rt.addr(p, 4), rt.addr(block, size / 2));
    rt.dealloc(depth % 2 ? p : rt.scale(p, 4, "u32"), size, 4);
    assert.ok(rt._freed.has(block.buf), `${depth} deep`);
  }
  // Chunks of a buffer are that buffer.
  const flat = rt.unscale(rt.alloc(16, 4), 4, () => 0, "u32");
  for (let i = 0; i < 4; i++) flat.buf[i] = i;
  rt.dealloc(rt.chunk_slice(flat, 2, 2, 4), 16, 4);
  assert.ok(rt._freed.has(flat.buf));
});
