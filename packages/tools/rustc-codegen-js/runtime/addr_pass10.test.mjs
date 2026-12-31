// Wave 11O Pass 10 runtime regressions: unconditional realloc _byte_slot on retyped blocks,
// erase preserving fo/fs/fl, fieldPlace walking embedded arrays + ptr_eq on _boxed stand-ins,
// stable synthetic addresses across promoteToLinear, nested container write-through after
// promoteToLinear, range.others child-before-parent + opaque hole routing, and 1-elem padded array stride.
import assert from "node:assert/strict";
import test from "node:test";

import { loadRuntime } from "./testing.mjs";

const S = [[0, ["x"], "u32"], [4, ["y"], "u32"]];
const B = [[0, ["a"], "u32"], [4, ["b"], "u32"]];
const WRAP_ARR = [
  [0, ["head"], "u32"],
  [4, ["arr", 0, "x"], "u32"],
  [8, ["arr", 0, "y"], "u32"],
  [12, ["arr", 1, "x"], "u32"],
  [16, ["arr", 1, "y"], "u32"],
];
const WRAP_ARR_B = [
  [0, ["head"], "u32"],
  [4, ["arr", 0, "a"], "u32"],
  [8, ["arr", 0, "b"], "u32"],
  [12, ["arr", 1, "a"], "u32"],
  [16, ["arr", 1, "b"], "u32"],
];
const WRAP2 = [[0, ["pad"], "u64"], [8, ["a"], "i32", 4], [24, ["tail"], "u32"]];
const OUTER = [[0, ["head"], "u32"], [4, ["inner", "x"], "u32"], [8, ["inner", "y"], "u32"]];
const WRAP_ENUM = [[0, ["a"], "i32", 4], [16, ["e"], "", 24]];
const WITH_PADDED_ARR1 = [
  [0, ["head"], "u32"],
  [4, ["arr", 0, "a"], "u32"],
  [8, ["arr", 0, "b"], "u8"],
  [12, ["tail"], "u32"],
];

test("Pass 10 P1-1: realloc unconditionally returns ByteSlot on retyped blocks (fresh realloc, from_addr, wrapping_add)", () => {
  const rt = loadRuntime();
  // 1) fresh realloc -> retype -> realloc
  const r0 = rt.alloc(16, 4);
  const r1 = rt.realloc(r0, 16, 4, 32);
  const p32 = rt.unscale(r1, 4, () => 0, "u32");
  p32.buf[0] = 0x11223344;
  p32.buf[1] = 0x55667788;
  const g1 = rt.realloc(r1, 32, 4, 64);
  assert.equal(g1.buf[g1.off], 0x44);
  assert.equal(g1.buf[rt.offset(g1, 4, 1).off], 0x88);

  // 2) (p32 as usize) as *mut u8 -> realloc
  const addr = rt.expose(p32, 4, "u32");
  const asU8 = rt.from_addr(addr, 1, "u8");
  const g2 = rt.realloc(asU8, 64, 4, 128);
  assert.equal(g2.buf[g2.off], 0x44);
  assert.equal(g2.buf[rt.offset(g2, 4, 1).off], 0x88);

  // 3) raw.wrapping_add(0) -> realloc
  const r2 = rt.alloc(16, 4);
  const r2w = rt.offset(r2, 0, 1);
  const p2 = rt.unscale(r2, 4, () => 0, "u32");
  p2.buf[0] = 0xaabbccdd;
  p2.buf[1] = 0x12345678;
  const g3 = rt.realloc(r2w, 16, 4, 64);
  assert.equal(g3.buf[g3.off], 0xdd);
  assert.equal(g3.buf[rt.offset(g3, 4, 1).off], 0x78);
});

test("Pass 10 P1-2 & P1-3: erase keeps fo/fs/fl, fieldPlace walks embedded arrays, ptr_eq handles _boxed stand-ins", () => {
  const rt = loadRuntime();
  // P1-2: erase preserves fo/fs/fl
  const s = { x: 10, y: 20 };
  const sAddr = rt.expose(rt.box(s), 8, undefined, S);
  const sxErased = rt.erase({ buf: s, off: "x", fo: 0, fs: 8, fl: S }, 4, "u32");
  const syErased = rt.erase({ buf: s, off: "y", fo: 4, fs: 8, fl: S }, 4, "u32");
  assert.equal(rt.expose(syErased, 0), sAddr + 4);
  const bRef = rt.from_addr(sAddr, 8, undefined, B).buf[0];
  const bbErased = rt.erase({ buf: bRef, off: "b", fo: 4 }, 4, "u32");
  assert.ok(!rt.ptr_eq(sxErased, bbErased));
  assert.ok(rt.ptr_eq(syErased, bbErased));
  assert.equal(rt.addr(sxErased, 0) === rt.addr(bbErased, 0), false);
  assert.equal(rt.addr(syErased, 0) === rt.addr(bbErased, 0), true);

  // P1-3a: fieldPlace walks embedded array validHome(p.buf)
  const wa = { head: 1, arr: [{ x: 10, y: 20 }, { x: 30, y: 40 }] };
  const waAddr = rt.expose(rt.box(wa), 20, undefined, WRAP_ARR);
  const arrPin = rt._pin(wa, "arr", 4, 20, WRAP_ARR);
  const elem1Pin = rt._pin(arrPin, 1, undefined, 8, S);
  const wv = rt.from_addr(waAddr, 20, undefined, WRAP_ARR_B).buf[0];
  assert.ok(rt.ptr_eq({ buf: elem1Pin, off: "x", fo: 0 }, { buf: wv.arr[1], off: "a", fo: 0 }));
  assert.ok(rt.ptr_eq({ buf: elem1Pin, off: "y", fo: 4 }, { buf: wv.arr[1], off: "b", fo: 4 }));
  assert.ok(!rt.ptr_eq({ buf: elem1Pin, off: "x", fo: 0 }, { buf: wv.arr[1], off: "b", fo: 4 }));

  // P1-3b: ptr_eq checks _boxed stand-ins against array element slots (even unexposed array!)
  const arr = [{ x: 1, y: 2 }, { x: 3, y: 4 }];
  const p1Boxed = rt.box(rt._pin(arr, 1, undefined, 8, S));
  assert.ok(rt.ptr_eq(p1Boxed, { buf: arr, off: 1 }));
  assert.ok(!rt.ptr_eq(p1Boxed, { buf: arr, off: 0 }));
});

test("Pass 10 P1-4 & P1-5: stable synthetic addresses and whole-container write-through after promoteToLinear", () => {
  const rt = loadRuntime();
  // P1-4: Wrap2 Order B (expose wb -> promote -> settled field addrs stay anchored to wbAddr)
  const wb = { pad: 0x1122334455667788n, a: [10, 20, 30, 40], tail: 77 };
  const wbAddr = rt.expose(rt.box(wb), 28, undefined, WRAP2);
  const linWb = rt.lin_from_addr(wbAddr, 4);
  const aRef = rt._pin(wb, "a", 8, 28, WRAP2);
  assert.equal(rt.expose({ buf: aRef, off: 0 }, 4, "i32"), wbAddr + 8);
  assert.equal(rt.expose({ buf: wb, off: "pad", fo: 0, fs: 28, fl: WRAP2 }, 8, "u64"), wbAddr);
  assert.equal(rt.expose({ buf: wb, off: "tail", fo: 24, fs: 28, fl: WRAP2 }, 4, "u32"), wbAddr + 24);
  assert.equal(rt.addr(linWb + 8, 4), wbAddr + 8);
  assert.equal(rt.lin_from_addr(wbAddr + 8, 4), (linWb + 8) >>> 0);
  assert.ok(rt.ptr_eq(linWb, rt.box(wb)));
  assert.ok(!rt.ptr_eq(linWb, rt.box({ pad: 0n, a: [0, 0, 0, 0], tail: 0 })));

  // P1-5: whole nested struct / array / array-element reassignment after promoteToLinear stays bound to linear memory
  const o = { head: 1, inner: { x: 2, y: 3 } };
  const oAddr = rt.expose(rt.box(o), 12, undefined, OUTER);
  const oLin = rt.lin_from_addr(oAddr, 4);
  assert.ok(rt.ptr_eq(oLin + 4, { buf: o, off: "inner", fo: 4 }));
  o.inner = { x: 20, y: 30 };
  assert.deepEqual([rt.DV.getUint32(oLin + 4, true), rt.DV.getUint32(oLin + 8, true)], [20, 30]);
  rt.DV.setUint32(oLin + 4, 200, true);
  assert.equal(o.inner.x, 200);

  const sArr = [{ x: 1, y: 2 }, { x: 3, y: 4 }];
  const sArrAddr = rt.expose({ buf: sArr, off: 0 }, 8, undefined, S);
  const sArrLin = rt.lin_from_addr(sArrAddr, 4);
  sArr[1] = { x: 30, y: 40 };
  assert.deepEqual([rt.DV.getUint32(sArrLin + 8, true), rt.DV.getUint32(sArrLin + 12, true)], [30, 40]);

  wb.a = [100, 200, 300, 400];
  assert.deepEqual([rt.DV.getInt32(linWb + 8, true), rt.DV.getInt32(linWb + 20, true)], [100, 400]);
  rt.DV.setInt32(linWb + 12, 999, true);
  assert.equal(wb.a[1], 999);
});

test("Pass 10 P1-6 & P2-1: others child-before-parent, opaque hole routing, and 1-elem padded array stride", () => {
  const rt = loadRuntime();
  // P1-6a: Big66Struct64 (range.unit === undefined, big.s has S layout) — child y before parent s
  const big = { s: { x: 11, y: 22 } };
  const sPin = rt._pin(big, "s", 264, 272);
  const syAddr = rt.expose({ buf: sPin, off: "y", fo: 4, fs: 8, fl: S }, 4, "u32");
  const psy = rt.lin_from_addr(syAddr, 4);
  rt.DV.setUint32(psy, 330, true);
  assert.equal(big.s.y, 330);
  const sAddr = rt.expose({ buf: big, off: "s", fo: 264, fs: 272 }, 8, undefined, S);
  assert.equal(syAddr, sAddr + 4);
  const ps = rt.lin_from_addr(sAddr, 4);
  assert.equal(psy, (ps + 4) >>> 0);
  rt.DV.setUint32(ps + 4, 440, true);
  assert.equal(rt.DV.getUint32(psy, true), 440);
  assert.equal(big.s.y, 440);
  big.s = { x: 555, y: 666 };
  assert.deepEqual([rt.DV.getUint32(ps, true), rt.DV.getUint32(psy, true)], [555, 666]);

  // P1-6b: shared range with covered array AND opaque enum hole (both orders)
  const we = { a: [1, 2, 3, 4], e: { TAG: "One", _0: 0x00000002_00000001n, _1: 9 } };
  const weAddr = rt.expose(rt.box(we), 40, undefined, WRAP_ENUM);
  const linA = rt.lin_from_addr(weAddr, 4);
  assert.equal(rt.DV.getInt32(linA, true), 1);
  const ePin = rt._pin(we, "e", 16, 40, WRAP_ENUM);
  const e0Addr = rt.expose({ buf: ePin, off: "_0", fo: 8, fs: 24, fl: [[0, [], "", 24]] }, 8, "u64");
  const linE = rt.lin_from_addr(e0Addr, 4);
  assert.deepEqual([rt.DV.getUint32(linE, true), rt.DV.getUint32(linE + 4, true)], [1, 2]);
  rt.DV.setUint32(linE, 777, true);
  assert.equal(we.e._0, 0x00000002_00000309n);
  const fE = rt.from_addr(e0Addr, 4, "u32");
  assert.equal(fE.buf[fE.off], 777);

  // P2-1: 1-element array of struct with trailing padding inside aggregateView
  const words = [10, 20, 0x00000033, 40];
  const wBase = rt.expose({ buf: words, off: 0 }, 4, "u32");
  const wp = rt.from_addr(wBase, 16, undefined, WITH_PADDED_ARR1).buf[0];
  const p0 = { buf: wp.arr, off: 0 };
  const p1 = { buf: wp.arr, off: 1 };
  assert.equal(rt.addr(p1, 8) - rt.addr(p0, 8), 8);
  assert.equal(rt.addr(p1, 8), rt.addr({ buf: wp, off: "tail", fo: 12 }, 4));
  assert.ok(rt.ptr_eq(p1, { buf: wp, off: "tail", fo: 12 }));
});
