// The addresses that objects get: how much room each has, who can be found by one, and when it is given back.
import assert from "node:assert/strict";
import test from "node:test";
import { setFlagsFromString } from "node:v8";
import { runInNewContext } from "node:vm";

import { loadBindgen, loadRuntime } from "./testing.mjs";

const HANDLES = 0x80000000;
const same = (p, { buf, off }) => {
  assert.equal(p.buf, buf);
  assert.equal(p.off, off);
};

setFlagsFromString("--expose-gc");
const collect = runInNewContext("gc");
const collected = async () => {
  for (let i = 0; i < 4; i++) {
    collect();
    await new Promise((done) => setTimeout(done, 5));
  }
};

test("a buffer has all of its bytes to itself", () => {
  const rt = loadRuntime();
  const sizes = [1, 255, 256, 257, 4095, 4096, 4097, 5000, 100_000];
  const at = sizes.map((size) => {
    const p = rt.alloc(size, 1);
    return { p, size, start: rt.expose(p, 1) };
  });
  for (const { p, size, start } of at) {
    for (const off of [0, 1, size >> 1, size - 1]) same(rt.from_addr(start + off, 1), { buf: p.buf, off });
    // Nobody else starts there, nor where it ends.
    for (const other of at) assert.ok(other.start < start || other.start > start + size || other.p === p, `${size}`);
  }
  // The same goes for what is not on the heap: the elements count.
  const words = Array.from({ length: 3000 }, (_, i) => i);
  const start = rt.expose({ buf: words, off: 0 }, 4), next = rt.expose({ buf: [1], off: 0 }, 4);
  same(rt.from_addr(start + 4 * 2999, 4), { buf: words, off: 2999 });
  assert.ok(next < start || next > start + 12_000);
  const bytes = new Uint8Array(9000);
  const typed = rt.expose({ buf: bytes, off: 10 }, 1);
  same(rt.from_addr(typed + 8000, 1), { buf: bytes, off: 8010 });
});

test("an address is a multiple of what the memory was asked to be aligned to", () => {
  const rt = loadRuntime();
  rt.addr(rt.alloc(3, 1), 1);
  for (const align of [16, 256, 4096, 65536]) assert.equal(rt.addr(rt.alloc(8, align), 1) % align, 0, `${align}`);
  for (const align of [512, 8192]) assert.equal(rt.addr(rt.alloc_zeroed(8, align), 1) % align, 0, `${align}`);
});

test("only a pointer that was exposed is found by its address", () => {
  const rt = loadRuntime();
  const p = { buf: [1, 2], off: 1 }, field = { buf: { a: 1 }, off: "a" };
  const at = rt.addr(p, 4), name = rt.addr(field, 4);
  assert.equal(rt.from_addr(at, 4), at);
  assert.equal(rt.from_addr(name, 4), name);
  // It has the same address before and after.
  assert.equal(rt.expose(p, 4), at);
  assert.equal(rt.expose(field, 4), name);
  same(rt.from_addr(at, 4), p);
  same(rt.from_addr(name, 4), field);
  assert.equal(rt.addr(p, 4), at);
  // Neither is an address for null, a dangling pointer or one that is a number.
  for (const plain of [0, 8, 4095]) assert.equal(rt.expose(plain, 4), plain);
  assert.equal(rt.expose(null, 4), 0);
  assert.equal(rt.expose(rt._dangling(8), 8), 8);
  assert.equal(rt._exposed.size, 2);
});

test("the bytes of a string that was read out of memory are found where those are", () => {
  const rt = loadRuntime();
  const block = rt.unscale(rt.alloc(9, 1), 1, () => 0, "u8");
  [..."some text"].forEach((c, i) => (block.buf[i] = c.charCodeAt(0)));
  const bytes = rt.str_bytes(rt.as_str({ ...block, len: 9 }));
  assert.notEqual(bytes.buf, block.buf);
  same(rt.from_addr(rt.expose({ buf: bytes.buf, off: 5 }, 1), 1), { buf: block.buf, off: 5 });
});

test("memory that is freed gives its address back", () => {
  const rt = loadRuntime();
  // More than there would be room for, if each kept its own.
  for (let i = 0; i < 300_000; i++) {
    const p = rt.alloc(5000, 8), at = rt.expose(p, 1);
    if (at >= HANDLES || rt.from_addr(at + 4999, 1).buf !== p.buf) assert.fail(`${i}: ${at}`);
    rt.dealloc(i % 2 ? p : at, 5000, 8);
    if (rt.from_addr(at, 1) !== at) assert.fail(`${i}: found after it was freed`);
  }
  assert.equal(rt._exposed.size, 0);
  // So does a `Vec`, whatever it is kept in.
  for (let i = 0; i < 300_000; i++) {
    const p = rt.vec_alloc(1000), at = rt.expose(p, 8);
    if (at >= HANDLES) assert.fail(`${i}: ${at}`);
    rt.vec_dealloc(p, 1000, 8, 8);
  }
  assert.equal(rt._exposed.size, 0);
  // A pointer to what is gone still says where it was.
  const p = rt.alloc(8, 8), at = rt.expose(p, 1);
  rt.dealloc(p, 8, 8);
  assert.equal(rt.addr(p, 1), at);
  assert.equal(rt.expose(p, 1), at);
  assert.equal(rt.from_addr(at, 1), at);
});

test("an object that is gone gives its address back, unless it was exposed", async () => {
  const rt = loadRuntime();
  const highest = (n, name) => {
    let most = 0;
    for (let i = 0; i < n; i++) most = Math.max(most, name(i));
    return most;
  };
  const text = (i) => rt.addr(rt.str_bytes(`text ${i}`), 1);
  const first = highest(50_000, text);
  await collected();
  const second = highest(40_000, text);
  assert.ok(second <= first, `${second} is above ${first}`);
  // Nothing but the number is left of these.
  const kept = Array.from({ length: 100 }, (_, i) => rt.expose({ buf: [i], off: 0 }, 4));
  await collected();
  kept.forEach((at, i) => assert.deepEqual(rt.from_addr(at, 4).buf, [i]));
});

test("the bytes of a string are found until nobody has them", async () => {
  const rt = loadRuntime();
  const at = (i) => rt.expose(rt.str_bytes(`text ${i}`), 1);
  const found = (a, i) => String.fromCharCode(...rt.from_addr(a, 1).buf) === `text ${i}`;
  const all = Array.from({ length: 5000 }, (_, i) => at(i));
  assert.ok(all.every(found));
  const held = rt.str_bytes("held"), start = rt.expose(held, 1);
  await collected();
  // The last ones may still be there for an import.
  assert.ok(rt._exposed.size < 100, `${rt._exposed.size}`);
  assert.equal(rt.from_addr(all[0], 1), all[0]);
  for (let i = 0; i < 200; i++) at(i);
  await collected();
  same(rt.from_addr(start + 2, 1), { buf: held.buf, off: 2 });
});

test("a block that outgrows its place moves to another", () => {
  const rt = loadRuntime();
  const p = rt.alloc(200, 8), old = rt.expose(p, 1);
  const next = rt.expose(rt.alloc(200, 8), 1);
  // There is room for that much.
  assert.equal(rt.addr(rt.realloc(p, 200, 8, 240), 1), old);
  const grown = rt.realloc(p, 240, 8, 9000);
  const at = rt.expose(grown, 1);
  assert.notEqual(at, old);
  assert.ok(next < at || next > at + 9000);
  same(rt.from_addr(at + 8999, 1), { buf: p.buf, off: 8999 });
  assert.equal(rt.from_addr(old, 1), old);
  // A `Vec` as well.
  const list = rt.vec_alloc(4), was = rt.expose(list, 8);
  const more = rt.vec_realloc(list, 4, 1000, 8, 8);
  assert.notEqual(rt.expose(more, 8), was);
  same(rt.from_addr(rt.addr(more, 8) + 8 * 999, 8), { buf: more.buf, off: 999 });
  assert.equal(rt.from_addr(was, 8), was);
});

test("there is an end to the addresses, and nobody gets one beyond it", () => {
  const rt = loadRuntime();
  const half = () => rt.addr(rt._register([], 2 ** 28, 1, false), 1);
  const given = [half()];
  assert.throws(() => { while (given.length < 9) given.push(half()); }, /addresses exhausted/);
  assert.ok(given.every((at) => at >= rt._ADDR_BASE && at < HANDLES), `${given}`);
  assert.equal(new Set(given).size, given.length);
});

// What an import borrows is found as long as the call lasts.
const REF_STR = (w) => ({ tag: w.T.REF, inner: { tag: w.T.STRING } });
const text = (rt, s) => rt.expose(rt.slice_ptr(rt.str_bytes(s)), 1);

test("what an import borrows is not kept", () => {
  const rt = loadBindgen().__rt, w = rt._wbg;
  const read = w.compileDecoder(REF_STR(w));
  for (let i = 0; i < 5000; i++) {
    const s = `text ${i}`;
    if (read(text(rt, s), s.length) !== s) assert.fail(s);
  }
  assert.ok(rt._exposed.size <= 1, `${rt._exposed.size}`);
  // The same without the shortcut, for an option, and for numbers.
  const bytes = { tag: w.T.REF, inner: { tag: w.T.SLICE, inner: { tag: w.T.U8 } } };
  const mutable = { ...bytes, tag: w.T.REFMUT }, option = { tag: w.T.OPTIONAL, inner: REF_STR(w) };
  for (const desc of [REF_STR(w), option]) {
    for (const decode of [w.compileDecoder(desc), (p, n) => w.decodeFromWasm(desc, p, n, 0, 0)]) {
      for (let i = 0; i < 10; i++) assert.equal(decode(text(rt, `again ${i}`), 7), `again ${i}`);
      assert.ok(rt._exposed.size <= 1, `${desc.tag}: ${rt._exposed.size}`);
    }
  }
  for (const desc of [bytes, mutable]) {
    for (let i = 0; i < 10; i++) {
      const buf = [i, 2, 3], back = [];
      const view = w.decodeFromWasm(desc, rt.expose({ buf, off: 1 }, 1), 2, 0, 0, back);
      assert.deepEqual([...view], [2, 3]);
      view[0] = 9;
      back.forEach((write) => write());
      assert.deepEqual(buf, desc === mutable ? [i, 9, 3] : [i, 2, 3]);
    }
    assert.ok(rt._exposed.size <= 1, `${desc.tag}: ${rt._exposed.size}`);
  }
});

test("what was exposed before an import borrows it stays that way", () => {
  const rt = loadBindgen().__rt, w = rt._wbg;
  const read = w.compileDecoder(REF_STR(w));
  const buf = [..."abc"].map((c) => c.charCodeAt(0)), p = { buf, off: 0 };
  const at = rt.expose(p, 1);
  for (let i = 0; i < 3; i++) assert.equal(read(rt.expose(p, 1), 3), "abc");
  rt.expose({ buf: [0], off: 0 }, 1);
  same(rt.from_addr(at, 1), p);
  // Both arguments may be the same pointer, which was exposed once.
  const other = { buf: buf.slice(), off: 0 }, once = rt.expose(other, 1);
  assert.equal(read(once, 3) + read(once, 3), "abcabc");
  rt.expose({ buf: [0], off: 0 }, 1);
  assert.equal(rt.from_addr(once, 1), once);
  // An owned one is, until it is freed.
  const owned = rt.expose(rt.alloc(3, 1), 1);
  rt.from_addr(owned, 1).buf.splice(0, 3, ...buf);
  assert.equal(w.decodeFromWasm({ tag: w.T.STRING }, owned, 3, 0, 0), "abc");
  assert.equal(typeof rt.from_addr(owned, 1), "object");
  rt.dealloc(owned, 3, 1);
  assert.equal(rt.from_addr(owned, 1), owned);
});

const S = [[0, ["x"], "u32"], [4, ["y"], "u32"]];
const PAD = [[0, ["a"], "u8"], [4, ["b"], "u32"]];
const NEST = [[0, ["inner", "x"], "u32"], [4, ["inner", "y"], "u32"], [8, ["z"], "u32"]];
const ROWS = [[0, ["a"], "u32", 2], [8, ["b"], "u32"]];

test("an exposed aggregate is found at every byte of a named value", () => {
  const rt = loadRuntime();
  const s = { x: 1, y: 2 };
  const start = rt.expose(rt.box(s), 8, undefined, S);
  assert.equal(rt.from_addr(start, 4, "u32").buf[rt.from_addr(start, 4, "u32").off], 1);
  const y = rt.from_addr(start + 4, 4, "u32");
  assert.equal(y.buf[y.off], 2);
  y.buf[y.off] = 99;
  assert.equal(s.y, 99);
  const back = rt.from_addr(start, 8);
  assert.equal(back.buf[back.off], s);

  const boxed = rt.box({ x: 3, y: 4 });
  const bx = rt.expose(boxed, 8, undefined, S);
  assert.equal(rt.from_addr(bx + 4, 4, "u32").buf[rt.from_addr(bx + 4, 4, "u32").off], 4);

  const vec = [{ x: 5, y: 6 }, { x: 7, y: 8 }];
  const vx = rt.expose({ buf: vec, off: 0 }, 8, undefined, S);
  assert.equal(rt.from_addr(vx + 4, 4, "u32").buf[rt.from_addr(vx + 4, 4, "u32").off], 6);
  assert.equal(rt.from_addr(vx + 8, 4, "u32").buf[rt.from_addr(vx + 8, 4, "u32").off], 7);
  assert.equal(rt.from_addr(vx + 8, 8).buf[rt.from_addr(vx + 8, 8).off].x, 7);

  const pad = { a: 1, b: 2 };
  const px = rt.expose(rt.box(pad), 8, undefined, PAD);
  assert.equal(rt.from_addr(px, 1, "u8").buf[rt.from_addr(px, 1, "u8").off], 1);
  assert.equal(rt.from_addr(px + 4, 4, "u32").buf[rt.from_addr(px + 4, 4, "u32").off], 2);

  const nest = { inner: { x: 9, y: 10 }, z: 11 };
  const nx = rt.expose(rt.box(nest), 12, undefined, NEST);
  assert.equal(rt.from_addr(nx + 4, 4, "u32").buf[rt.from_addr(nx + 4, 4, "u32").off], 10);
  const inner = rt.from_addr(nx, 8);
  assert.equal(inner.buf[inner.off].y, 10);
  inner.buf[inner.off].y = 42;
  assert.equal(nest.inner.y, 42);

  const rows = { a: [1, 2], b: 3 };
  const rx = rt.expose(rt.box(rows), 12, undefined, ROWS);
  assert.equal(rt.from_addr(rx + 4, 4, "u32").buf[rt.from_addr(rx + 4, 4, "u32").off], 2);
  assert.equal(rt.from_addr(rx + 8, 4, "u32").buf[rt.from_addr(rx + 8, 4, "u32").off], 3);
});

test("a dangling pointer is a non-null aligned address", () => {
  const rt = loadRuntime();
  for (const align of [1, 2, 16]) {
    const p = rt._dangling(align);
    const start = rt.expose(p, 1), end = rt.expose(p, 1);
    assert.equal(start, align);
    assert.equal(end, start);
    assert.equal(rt.addr(p, 1), align);
    assert.equal(rt.from_addr(start, 1), align);
    assert.ok(start !== 0 && start % align === 0);
  }
});

test("P0-1: fresh heap block exposed before _retype recovers typed elements", () => {
  const rt = loadRuntime();
  const raw = rt.alloc(16, 4);
  const addr = rt.expose(raw, 1, "u8");
  const p32 = rt.unscale(raw, 4, () => 0, "u32");
  p32.buf[p32.off] = 0x11223344;
  p32.buf[p32.off + 1] = 0x55667788;
  const r0 = rt.from_addr(addr, 4, "u32");
  const r1 = rt.from_addr(addr + 4, 4, "u32");
  assert.equal(r0.buf[r0.off], 0x11223344);
  assert.equal(r1.buf[r1.off], 0x55667788);

  const zraw = rt.alloc_zeroed(16, 4);
  const zaddr = rt.expose(zraw, 1, "u8");
  rt.unscale(zraw, 4, () => 0, "u32");
  const zr1 = rt.from_addr(zaddr + 4, 4, "u32");
  assert.equal(zr1.buf[zr1.off], 0);
});

const SINGLE = [[0, ["v"], "u32"]];
const NEST_SINGLE = [[0, ["inner", "v"], "u32"], [4, ["z"], "u32"]];
const ARR_S1_FIELD = [[0, [0, "x"], "u32"], [4, [0, "y"], "u32"]];
const ARR_S1 = [[0, ["a", 0, "x"], "u32"], [4, ["a", 0, "y"], "u32"], [8, ["b"], "u32"]];
const ARR_S2 = [[0, [0, "x"], "u32"], [4, [0, "y"], "u32"], [8, [1, "x"], "u32"], [12, [1, "y"], "u32"]];
const ROWS3 = [[0, ["a"], "u32", 3], [12, ["b"], "u32"]];
const ARR_U32_2 = [[0, [], "u32", 2]];
const B_LEAVES = [[0, ["a"], "u32"], [4, ["b"], "u32"]];
const TUP_U32_2 = [[0, [0], "u32"], [4, [1], "u32"]];

test("P1-1 & P1-6: single-field, sub-array, straddling, and layout-compatible aggregate recovery", () => {
  const rt = loadRuntime();
  // NestSingle -> Single (must not over-descend into scalar `v`)
  const ns = { inner: { v: 7 }, z: 8 };
  const nsp = rt.expose(rt.box(ns), 8, undefined, NEST_SINGLE);
  const singleSlot = rt.from_addr(nsp, 4, undefined, SINGLE);
  assert.equal(singleSlot.buf[singleSlot.off].v, 7);
  rt._put(singleSlot.buf, singleSlot.off, { v: 123 });
  assert.equal(ns.inner.v, 123);

  // ArrS1 -> [S; 1] and ArrS1 -> S
  const as1 = { a: [{ x: 1, y: 2 }], b: 3 };
  const asp = rt.expose(rt.box(as1), 12, undefined, ARR_S1);
  const arrSlot = rt.from_addr(asp, 8, undefined, ARR_S1_FIELD);
  assert.equal(rt.read_array(arrSlot, 1)[0].x, 1);
  const elemSlot = rt.from_addr(asp, 8, undefined, S);
  assert.equal(elemSlot.buf[elemSlot.off].y, 2);

  // Non-zero sub-array [S; 3] + 8 -> [S; 2]
  const arr3 = [{ x: 1, y: 2 }, { x: 3, y: 4 }, { x: 5, y: 6 }];
  const ap = rt.expose({ buf: arr3, off: 0 }, 8, undefined, S);
  const sub2 = rt.from_addr(ap + 8, 16, undefined, ARR_S2);
  const vals = rt.read_array(sub2, 2);
  assert.deepEqual([vals[0].x, vals[0].y, vals[1].x, vals[1].y], [3, 4, 5, 6]);
  rt.write_array(sub2, [{ x: 30, y: 40 }, { x: 50, y: 60 }]);
  assert.deepEqual([arr3[1].x, arr3[2].y], [30, 60]);

  // Non-zero sub-array Rows3 + 4 -> [u32; 2]
  const r3 = { a: [10, 20, 30], b: 40 };
  const r3p = rt.expose(rt.box(r3), 16, undefined, ROWS3);
  const subU32 = rt.from_addr(r3p + 4, 8, undefined, ARR_U32_2);
  assert.deepEqual([...rt.read_array(subU32, 2)], [20, 30]);
  rt.write_array(subU32, [200, 300]);
  assert.deepEqual(r3.a, [10, 200, 300]);

  // Straddling struct Nest + 4 -> S
  const nest = { inner: { x: 10, y: 20 }, z: 30 };
  const np = rt.expose(rt.box(nest), 12, undefined, NEST);
  const strad = rt.from_addr(np + 4, 8, undefined, S);
  assert.deepEqual([strad.buf[strad.off].x, strad.buf[strad.off].y], [20, 30]);
  rt._put(strad.buf, strad.off, { x: 200, y: 300 });
  assert.deepEqual([nest.inner.y, nest.z], [200, 300]);

  // Layout-compatible aggregate recasts: S -> B, (u32, u32), [u32; 2]
  const s = { x: 111, y: 222 };
  const sx = rt.expose(rt.box(s), 8, undefined, S);
  const asB = rt.from_addr(sx, 8, undefined, B_LEAVES);
  assert.deepEqual([asB.buf[asB.off].a, asB.buf[asB.off].b], [111, 222]);
  rt._put(asB.buf, asB.off, { a: 333, b: 444 });
  assert.deepEqual([s.x, s.y], [333, 444]);
  const asTup = rt.from_addr(sx, 8, undefined, TUP_U32_2);
  assert.deepEqual([asTup.buf[asTup.off][0], asTup.buf[asTup.off][1]], [333, 444]);
  rt._put(asTup.buf, asTup.off, [555, 666]);
  assert.deepEqual([s.x, s.y], [555, 666]);
  const asArr = rt.from_addr(sx, 8, undefined, ARR_U32_2);
  assert.deepEqual([...rt.read_array(asArr, 2)], [555, 666]);
  rt.write_array(asArr, [777, 888]);
  assert.deepEqual([s.x, s.y], [777, 888]);
});

test("P1-2: interior field pointers keep distinct byte offsets and key", () => {
  const rt = loadRuntime();
  const s = { x: 11, y: 22 };
  const px = rt.expose({ buf: s, off: "x" }, 4, "u32");
  const py = rt.expose({ buf: s, off: "y", fo: 4 }, 4, "u32");
  const ps = rt.expose(rt.box(s), 8, undefined, S);
  assert.equal(px, ps);
  assert.equal(py, ps + 4);
  assert.notEqual(px, py);
  const rx = rt.from_addr(px, 4, "u32"), ry = rt.from_addr(py, 4, "u32");
  assert.deepEqual([rx.buf[rx.off], ry.buf[ry.off]], [11, 22]);

  const tn = { first: { x: 1, y: 2 }, second: { x: 3, y: 4 } };
  const p2 = rt.expose({ buf: tn, off: "second", fo: 8 }, 8, undefined, S);
  const f0 = rt.from_addr(p2, 4, "u32"), f1 = rt.from_addr(p2 + 4, 4, "u32");
  assert.deepEqual([f0.buf[f0.off], f1.buf[f1.off]], [3, 4]);
  f1.buf[f1.off] = 99;
  assert.equal(tn.second.y, 99);
  const s2 = rt.from_addr(p2, 8, undefined, S);
  assert.equal(s2.buf, tn);
  assert.equal(s2.off, "second");

  const rcInner = { strong: 1, weak: 1, value: { x: 51, y: 62 } };
  const rcBox = rt.box_new(rcInner);
  const rcp = rt.expose({ buf: rcInner, off: "value", fo: 8 }, 8, undefined, S);
  const rx0 = rt.from_addr(rcp, 4, "u32"), rx1 = rt.from_addr(rcp + 4, 4, "u32");
  assert.deepEqual([rx0.buf[rx0.off], rx1.buf[rx1.off]], [51, 62]);
  const rcBack = rt.from_addr(rcp, 8, undefined, S);
  assert.equal(rt.rc_from_raw(rcBack, 8), rcBox);
});

test("P1-3: non-zero array window pointer scales by element size, not window size", () => {
  const rt = loadRuntime();
  const flat = [{ x: 1, y: 2 }, { x: 3, y: 4 }, { x: 5, y: 6 }, { x: 7, y: 8 }];
  const pw1 = { buf: flat, off: 2, w: 2 };
  const aWin = rt.expose(pw1, 16, undefined, ARR_S2);
  const aElem = rt.addr({ buf: flat, off: 2 }, 8);
  assert.equal(aWin, aElem);
  const u = rt.from_addr(aWin, 4, "u32");
  assert.equal(u.buf[u.off], 5);
  const s = rt.from_addr(aWin, 8, undefined, S);
  assert.equal(s.buf[s.off].x, 5);

  const uflat = [10, 20, 30, 40];
  const upw1 = { buf: uflat, off: 2, w: 2 };
  const uaWin = rt.expose(upw1, 8, undefined, ARR_U32_2);
  assert.equal(uaWin, rt.addr({ buf: uflat, off: 2 }, 4));
  const ur = rt.from_addr(uaWin, 4, "u32");
  assert.equal(ur.buf[ur.off], 30);
});

test("P1-4, P2-1, P2-2: ZST subslice alignment, recast kind check, and boxed stack array identity", () => {
  const rt = loadRuntime();
  // P1-4: ZST subslice keeps off = 0 on dangling buffer
  const d16 = rt._dangling(16);
  const mid = rt.subslice({ buf: d16.buf, off: 0, len: 4 }, 1, 1, true, 0);
  assert.equal(mid.off, 0);
  assert.equal(mid.len, 2);
  assert.equal(rt.addr(mid, 1), 16);
  assert.ok(rt.ptr_eq(mid, 16));
  assert.ok(!rt.ptr_eq({ buf: d16.buf, off: 1 }, 16));

  // P2-1: recast view in range.others checks kind
  const f = [1.5];
  const asU32 = rt.recast({ buf: f, off: 0 }, "f32", "u32");
  const fa = rt.expose(asU32, 4, "u32");
  const asF32 = rt.from_addr(fa, 4, "f32");
  assert.equal(asF32.buf[asF32.off], 1.5);
  const backU32 = rt.from_addr(fa, 4, "u32");
  assert.equal(backU32.buf[backU32.off], 0x3fc00000);

  // P2-2: stack array rt.box(arr) shares address with { buf: arr, off: 0 }
  const arr = [10, 20, 30];
  const aBox = rt.expose(rt.box(arr), 12, undefined, [[0, [], "u32", 3]]);
  const aPtr = rt.addr({ buf: arr, off: 0 }, 4);
  assert.equal(aBox, aPtr);
  const elem1 = rt.from_addr(aBox + 4, 4, "u32");
  assert.equal(elem1.buf[elem1.off], 20);
});

const ENUM_ARR2 = [[0, [0], "", 8], [8, [1], "", 8]];
const HAS_ENUM_A = [[0, ["e"], "", 8], [8, ["z"], "u32"]];
const HAS_ENUM_B = [[0, ["val"], "", 8], [8, ["w"], "u32"]];
const ENUM_ONE = [[0, [], "", 8]];
const TUP_U32_U8 = [[0, [0], "u32"], [4, [1], "u8"]];
const TUP_U32_S = [[0, [0], "u32"], [4, [1, "x"], "u32"], [8, [1, "y"], "u32"]];

test("Pass 7 P0-1 & P0-2: opaque enum leaves and fresh/retyped heap edge cases", () => {
  const rt = loadRuntime();
  // P0-1: stack enum array round-trip & struct recast containing opaque enum leaf
  const earr = [{ $: 0, _0: 11 }, { $: 1, _0: 22 }];
  const ea = rt.expose(rt.box(earr), 16, undefined, ENUM_ARR2);
  const backArr = rt.from_addr(ea, 16, undefined, ENUM_ARR2);
  assert.deepEqual(rt.read_array(backArr, 2).map((e) => e._0), [11, 22]);
  const he = { e: { $: 0, _0: 33 }, z: 44 };
  const ha = rt.expose(rt.box(he), 12, undefined, HAS_ENUM_A);
  const asB = rt.from_addr(ha, 12, undefined, HAS_ENUM_B);
  assert.deepEqual([asB.buf[asB.off].val._0, asB.buf[asB.off].w], [33, 44]);
  rt._put(asB.buf, asB.off, { val: { $: 1, _0: 55 }, w: 66 });
  assert.deepEqual([he.e._0, he.z], [55, 66]);
  const asEnum = rt.from_addr(ha, 8, undefined, ENUM_ONE);
  assert.equal(asEnum.buf[asEnum.off]._0, 55);

  // P0-2 sub-case 1: write_bytes clears fresh with es=1, kind=undefined -> must read u32 properly
  const wb = rt.alloc(16, 4);
  const wba = rt.expose(wb, 1, "u8");
  rt.write_bytes(wb, 0xab, 8);
  const wbu = rt.from_addr(wba, 4, "u32");
  assert.equal(wbu.buf[wbu.off], 0xabababab);

  // P0-2 sub-case 2: fresh byte-written/zeroed read as 1-byte i8/bool and aggregate S
  const fr = rt.alloc(16, 4);
  const fra = rt.expose(fr, 1, "u8");
  fr.buf[0] = 0xef;
  const fi8 = rt.from_addr(fra, 1, "i8");
  assert.equal(fi8.buf[fi8.off], -17);
  const zf = rt.alloc_zeroed(16, 4);
  const zfa = rt.expose(zf, 1, "u8");
  const zbool = rt.from_addr(zfa, 1, "bool");
  assert.equal(zbool.buf[zbool.off], false);
  const zs = rt.from_addr(zfa, 8, undefined, S);
  assert.deepEqual([zs.buf[zs.off].x, zs.buf[zs.off].y], [0, 0]);

  // P0-2 sub-case 3: realloc past SMALLEST=256 + expose via *mut u8 preserves retyped layout
  const rr = rt.alloc(16, 4);
  const rp = rt.unscale(rr, 4, () => 0, "u32");
  rp.buf[0] = 0x11223344;
  rp.buf[1] = 0x55667788;
  const grown = rt.realloc(rr, 16, 4, 512);
  const ga = rt.expose(grown, 1, "u8");
  const gr1 = rt.from_addr(ga + 4, 4, "u32");
  assert.equal(gr1.buf[gr1.off], 0x55667788);

  // P0-2 sub-case 4: fresh alloc retyped to struct S carries leaves for u32 & B recovery
  const sr = rt.alloc(16, 4);
  const sra = rt.expose(sr, 1, "u8");
  const sp = rt.unscale(sr, 8, () => ({ x: 0, y: 0 }), undefined, S);
  sp.buf[0] = { x: 11, y: 22 };
  const sru = rt.from_addr(sra + 4, 4, "u32");
  assert.equal(sru.buf[sru.off], 22);
  const srb = rt.from_addr(sra, 8, undefined, B_LEAVES);
  assert.deepEqual([srb.buf[srb.off].a, srb.buf[srb.off].b], [11, 22]);
});

test("Pass 7 P1-1..P1-8: field offsets, views, copy, ptr_eq, lin_from_addr, tuples", () => {
  const rt = loadRuntime();
  // P1-1: addressing s.y (fo:4) before s.x (fo:0) keeps s.x at +0 and ptr_cmp ordered
  const s = { x: 11, y: 22 };
  const py = rt.expose({ buf: s, off: "y", fo: 4, fs: 8, fl: S }, 4, "u32");
  const px = rt.expose({ buf: s, off: "x", fo: 0, fs: 8, fl: S }, 4, "u32");
  assert.equal(py - px, 4);
  assert.equal(rt.ptr_cmp({ buf: s, off: "x", fo: 0 }, { buf: s, off: "y", fo: 4 }, 4), -1);

  // P1-2: recast view preserves fo; container_of from s.y recovers s and s.x
  const s2 = { x: 71, y: 82 };
  const p2y = rt.expose(rt.recast({ buf: s2, off: "y", fo: 4, fs: 8, fl: S }, "u32", "i32"), 4, "i32");
  const p2s = rt.addr(rt.box(s2), 8);
  assert.equal(p2y - p2s, 4);
  assert.equal(rt.from_addr(p2y - 4, 4, "u32").buf[rt.from_addr(p2y - 4, 4, "u32").off], 71);
  assert.equal(rt.from_addr(p2y - 4, 8, undefined, S).buf[0].x, 71);

  // P1-3: overlapping ptr::copy upward and straddling across aggregateViews
  const arr = [{ x: 1, y: 2 }, { x: 3, y: 4 }, { x: 5, y: 6 }];
  const base = rt.expose({ buf: arr, off: 0 }, 8, undefined, S);
  rt.copy(rt.from_addr(base + 8, 8, undefined, B_LEAVES), rt.from_addr(base, 8, undefined, B_LEAVES), 2, undefined, 8);
  assert.deepEqual(arr.flatMap((e) => [e.x, e.y]), [1, 2, 1, 2, 3, 4]);
  arr[0] = { x: 1, y: 2 }; arr[1] = { x: 3, y: 4 }; arr[2] = { x: 5, y: 6 };
  rt.copy(rt.from_addr(base + 4, 8, undefined, B_LEAVES), rt.from_addr(base, 8, undefined, B_LEAVES), 2, undefined, 8);
  assert.deepEqual(arr.flatMap((e) => [e.x, e.y]), [1, 1, 2, 3, 4, 6]);

  // P1-4: ptr_eq between restruct & aggregateView (and erased objects), sub-array _strided_of, b1_ref.b
  const bSpec = { from: "S", to: "B", size: 8, step: 8, fields: { a: [["x"]], b: [["y"]] } };
  const rView = rt.restruct({ buf: arr, off: 0 }, bSpec);
  const aView = rt.from_addr(base, 8, undefined, B_LEAVES);
  assert.ok(rt.ptr_eq(rView, aView));
  assert.ok(rt.ptr_eq(rView.buf[0], aView.buf[0]));
  assert.equal(rt.offset_from({ buf: aView.buf, off: 2 }, aView, 8), 2);
  const subRef = rt.from_addr(base + 8, 16, undefined, ARR_S2).buf[0];
  assert.equal(rt.addr({ buf: subRef, off: 0 }, 8), base + 8);
  assert.equal(rt.addr(rt.box(subRef[1]), 8), base + 16);
  const b1Ref = aView.buf[1];
  assert.equal(rt.addr({ buf: b1Ref, off: "b", fo: 4 }, 4), base + 12);

  // P1-5: [Nest; 2] -> *const S supports re-expose and .add(1)
  const narr = [{ inner: { x: 1, y: 2 }, z: 3 }, { inner: { x: 4, y: 5 }, z: 6 }];
  const na = rt.expose({ buf: narr, off: 0 }, 12, undefined, NEST);
  const pa = rt.from_addr(na, 8, undefined, S);
  assert.equal(rt.addr(pa, 8), na);
  assert.deepEqual([pa.buf[pa.off + 1].x, pa.buf[pa.off + 1].y], [3, 4]);

  // P1-6: window over recast view preserves underlying u32 layout
  const x = [0x11223344];
  const xa = rt.expose({ buf: rt.recast({ buf: x, off: 0 }, "u32", "u8").buf, off: 0, w: 4 }, 4, undefined, [[0, [], "u8", 4]]);
  const xr = rt.from_addr(xa, 4, "u32");
  assert.equal(xr.buf[xr.off], 0x11223344);

  // P1-7: lin_from_addr promotes exposed object-model array to live coherent linear memory
  const la = [10, 20];
  const laddr = rt.expose({ buf: la, off: 0 }, 4, "i32");
  const lin = rt.lin_from_addr(laddr, 4);
  assert.ok(lin >= 4096 && lin < rt._ADDR_BASE);
  assert.deepEqual([rt.DV.getInt32(lin, true), rt.DV.getInt32(lin + 4, true)], [10, 20]);
  rt.DV.setInt32(lin, 99, true);
  assert.equal(la[0], 99);

  // P1-8: heterogeneous tuple field pointers preserve fo and do not poison tuple layout
  const tup = [0x11223344, 0xab];
  const tp1 = rt.expose({ buf: tup, off: 1, fo: 4, fs: 8, fl: TUP_U32_U8 }, 1, "u8");
  const tp0 = rt.expose(rt.box(tup), 8, undefined, TUP_U32_U8);
  assert.equal(tp1 - tp0, 4);
  assert.equal(rt.from_addr(tp1, 1, "u8").buf[rt.from_addr(tp1, 1, "u8").off], 0xab);
  const tup2 = [7, { x: 8, y: 9 }];
  const t2p0 = rt.expose({ buf: tup2, off: 0, fo: 0, fs: 12, fl: TUP_U32_S }, 4, "u32");
  const t2s = rt.from_addr(t2p0 + 4, 8, undefined, S);
  assert.deepEqual([t2s.buf[t2s.off].x, t2s.buf[t2s.off].y], [8, 9]);
});

test("the elements of a slice are what an import gets, whatever they are kept in", () => {
  const rt = loadBindgen().__rt, w = rt._wbg, { T } = w;
  const slice = (tag, elem) => ({ tag, inner: { tag: T.SLICE, inner: { tag: elem } } });
  const read = (p, size, tag, elem, n, back) => w.decodeFromWasm(slice(tag, elem), rt.expose(p, size), n, 0, 0, back);
  const cases = [
    [T.I8, 1, [-1, 2, -3]], [T.U8, 1, [1, 200, 3]], [T.I16, 2, [-300, 2, 3]], [T.U16, 2, [60_000, 2, 3]],
    [T.I32, 4, [-70_000, 2, 3]], [T.U32, 4, [4e9, 2, 3]], [T.F32, 4, [0.5, -1.5, 2]], [T.F64, 8, [0.1, 2, 1e300]],
    [T.I64, 8, [-5n, 2n, 3n]], [T.U64, 8, [2n ** 63n, 2n, 3n]],
  ];
  for (const [elem, size, values] of cases) {
    const buf = values.slice(), p = { buf, off: 1 };
    assert.deepEqual([...read(p, size, T.REF, elem, 2)], values.slice(1));
    assert.equal(read(p, size, T.REF, elem, 0).length, 0);
    const back = [], view = read(p, size, T.REFMUT, elem, 2, back);
    [view[0], view[1]] = [view[1], view[0]];
    assert.deepEqual(buf, values);
    back.forEach((write) => write());
    assert.deepEqual(buf, [values[0], values[2], values[1]]);
  }
  // Numbers that are looked at as bytes, and that are written as such.
  const floats = [0.5, 1.5, 2.5], bytes = rt.scale({ buf: floats, off: 1 }, 4, "f32");
  const spelled = new Uint8Array(Float32Array.of(1.5, 2.5).buffer);
  assert.deepEqual([...read(bytes, 1, T.REF, T.U8, 8)], [...spelled]);
  const back = [], view = read(rt.offset(bytes, 4, 1), 1, T.REFMUT, T.U8, 4, back);
  view.set(spelled.subarray(0, 4));
  back.forEach((write) => write());
  assert.deepEqual(floats, [0.5, 1.5, 1.5]);
  // What is in such an array already is not copied for a call, only for somebody who gets to keep it.
  const at = rt.lin_alloc(16, 8);
  rt.F64.set([1.25, 2.5], at / 8);
  const owned = { buf: Float64Array.of(0, 1.25, 2.5), off: 1 };
  for (const [p, { buffer }] of [[at, rt.F64], [owned, owned.buf]]) {
    for (const tag of [T.REF, T.REFMUT]) {
      const view = read(p, 8, tag, T.F64, 2, []);
      assert.equal(view.buffer, buffer);
      assert.deepEqual([...view], [1.25, 2.5]);
    }
    const kept = w.decodeFromWasm({ tag: T.VECTOR, inner: { tag: T.F64 } }, rt.expose(p, 8), 2, 0, 0);
    assert.notEqual(kept.buffer, buffer);
    assert.deepEqual([...kept], [1.25, 2.5]);
  }
  // The same for an option, which may be nothing.
  for (const inner of [{ tag: T.VECTOR, inner: { tag: T.F64 } }, slice(T.REF, T.F64)]) {
    const option = { tag: T.OPTIONAL, inner };
    for (const decode of [w.compileDecoder(option), (p, n) => w.decodeFromWasm(option, p, n, 0, 0)]) {
      assert.deepEqual([...decode(rt.expose(owned, 8), 2)], [1.25, 2.5]);
      assert.equal(decode(0, 0), undefined);
    }
  }
});
