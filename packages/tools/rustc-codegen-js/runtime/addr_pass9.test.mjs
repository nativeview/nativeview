// Wave 11O Pass 9 runtime regressions: pre/post-_retype aggregateView ptr_eq, fieldPlace over
// boxed elements & range.others views, lin_from_addr root-vs-subBuf split, lin_from_addr on
// range.others scalar fields & opaque leaves, buildNode nested ancestor offset double-counting,
// and realloc inheriting block.kind/block.es onto opaque ByteSlot.
import assert from "node:assert/strict";
import test from "node:test";

import { loadRuntime } from "./testing.mjs";

const S = [[0, ["x"], "u32"], [4, ["y"], "u32"]];
const B = [[0, ["a"], "u32"], [4, ["b"], "u32"]];
const OUTER = [[0, ["head"], "u32"], [4, ["inner", "x"], "u32"], [8, ["inner", "y"], "u32"]];
const OUTER3 = [
  [0, ["pad"], "u32"],
  [4, ["mid", "inner", "x"], "u32"],
  [8, ["mid", "inner", "y"], "u32"],
  [12, ["mid", "z"], "u32"],
  [16, ["tail"], "u32"],
];
const ARR_OUTER_B2 = [
  [0, [0, "head"], "u32"],
  [4, [0, "inn", "a"], "u32"],
  [8, [0, "inn", "b"], "u32"],
  [12, [1, "head"], "u32"],
  [16, [1, "inn", "a"], "u32"],
  [20, [1, "inn", "b"], "u32"],
];
const WRAP2 = [[0, ["pad"], "u64"], [8, ["a"], "i32", 4], [24, ["tail"], "u32"]];

test("Pass 9 P1-1: pre-retype held aggregateView matches post-retype view at non-zero index", () => {
  const rt = loadRuntime();
  const zraw = rt.alloc_zeroed(24, 4);
  const zaddr = rt.expose(zraw, 1, "u8");
  const pPre = rt.from_addr(zaddr, 8, undefined, B);
  const p1Pre = rt.offset(pPre, 1, 8);
  assert.deepEqual([p1Pre.buf[p1Pre.off].a, p1Pre.buf[p1Pre.off].b], [0, 0]);

  const zp32 = rt.unscale(zraw, 4, () => 0, "u32");
  zp32.buf[2] = 0x11223344;
  zp32.buf[3] = 0x55667788;

  const pPost = rt.from_addr(zaddr, 8, undefined, B);
  const p1PostAdd = rt.offset(pPost, 1, 8);
  const p1PostDirect = rt.from_addr(zaddr + 8, 8, undefined, B);

  assert.deepEqual([p1Pre.buf[p1Pre.off].a, p1Pre.buf[p1Pre.off].b], [0x11223344, 0x55667788]);
  assert.ok(rt.ptr_eq(p1Pre, p1PostAdd));
  assert.ok(rt.ptr_eq(p1Pre, p1PostDirect));
  assert.ok(rt.ptr_eq(rt.box(p1Pre.buf[p1Pre.off]), rt.box(p1PostDirect.buf[p1PostDirect.off])));
  assert.equal(rt.ptr_cmp(p1Pre, p1PostDirect, 8), 0);
  assert.equal(rt.offset_from(p1Pre, p1PostDirect, 8), 0);
  assert.equal(rt.offset_from(p1Pre, pPre, 8), 1);
});

test("Pass 9 P1-2 & P1-3: fieldPlace unwraps boxed pinned elements and range.others keyed views", () => {
  const rt = loadRuntime();
  // P1-2: arr[1] passed through rt.box(arr[1]) (e.g. take_s_addr(&arr[1])) before ptr_eq
  const arr = [{ x: 1, y: 2 }, { x: 3, y: 4 }];
  const pinned1 = rt._pin(arr, 1, undefined, 8, S);
  const a1 = rt.expose(rt.box(pinned1), 8, undefined, S);
  const base = rt.expose({ buf: arr, off: 0 }, 8, undefined, S);
  assert.equal(a1, base + 8);
  const b1 = rt.offset(rt.from_addr(base, 8, undefined, B), 1, 8);
  const b1Ref = b1.buf[b1.off];
  assert.ok(rt.ptr_eq({ buf: arr[1], off: "x", fo: 0 }, { buf: b1Ref, off: "a", fo: 0 }));
  assert.ok(rt.ptr_eq({ buf: arr[1], off: "y", fo: 4 }, { buf: b1Ref, off: "b", fo: 4 }));
  assert.equal(rt.ptr_cmp({ buf: arr[1], off: "y", fo: 4 }, { buf: b1Ref, off: "b", fo: 4 }, 4), 0);
  assert.equal(rt.offset_from({ buf: b1Ref, off: "b", fo: 4 }, { buf: arr[1], off: "x", fo: 0 }, 4), 1);

  // P1-3: aggregateView backed by range.others { buf: o, key: "inner", fo: 4 }
  const o = { head: 10, inner: { x: 20, y: 30 } };
  const innerRef = rt._pin(o, "inner", 4, 12); // without parent fl -> stored in range.others
  const ia = rt.expose(rt.box(innerRef), 8, undefined, S);
  const bInner = rt.from_addr(ia, 8, undefined, B);
  const bInnerRef = bInner.buf[bInner.off];
  assert.ok(rt.ptr_eq({ buf: o.inner, off: "x", fo: 0 }, { buf: bInnerRef, off: "a", fo: 0 }));
  assert.ok(rt.ptr_eq({ buf: o.inner, off: "y", fo: 4 }, { buf: bInnerRef, off: "b", fo: 4 }));
  assert.ok(!rt.ptr_eq({ buf: o.inner, off: "x", fo: 0 }, { buf: bInnerRef, off: "b", fo: 4 }));
  assert.equal(rt.offset_from({ buf: bInnerRef, off: "b", fo: 4 }, { buf: o.inner, off: "x", fo: 0 }, 4), 1);
});

test("Pass 9 P1-4 & P1-5: coherent lin_from_addr for root+subBuf, scalar others, and opaque leaves", () => {
  const rt = loadRuntime();
  // P1-4: embedded array exposed via _pin with root WRAP2 layout -> single contiguous linear block
  const wa = { pad: 0x1122334455667788n, a: [10, 20, 30, 40], tail: 77 };
  const aRef = rt._pin(wa, "a", 8, 28, WRAP2);
  const aAddr = rt.expose({ buf: aRef, off: 0 }, 4, "i32");
  const pa = rt.lin_from_addr(aAddr, 4);
  rt.DV.setInt32(pa, 11, true);
  assert.equal(wa.a[0], 11);
  const waAddr = rt.expose(rt.box(wa), 28, undefined, WRAP2);
  assert.equal(aAddr, waAddr + 8);
  const pwa = rt.lin_from_addr(waAddr, 4);
  assert.equal(pa, (pwa + 8) >>> 0);
  rt.DV.setInt32(pwa + 12, 222, true);
  assert.equal(rt.DV.getInt32(pa + 4, true), 222);
  assert.equal(wa.a[1], 222);
  rt.DV.setInt32(pa, 111, true);
  assert.equal(rt.DV.getInt32(pwa + 8, true), 111);
  assert.equal(wa.a[0], 111);
  assert.equal(wa.pad, 0x1122334455667788n);
  assert.equal(wa.tail, 77);

  // P1-5a: >64-leaf struct (range.unit === undefined) scalar field in range.others
  const big = { val: 0x00000002_00000001n };
  const bigAddr = rt.expose({ buf: big, off: "val", fo: 264 }, 8, "u64");
  const bigLin = rt.lin_from_addr(bigAddr, 4);
  assert.deepEqual([rt.DV.getUint32(bigLin, true), rt.DV.getUint32(bigLin + 4, true)], [1, 2]);
  rt.DV.setUint32(bigLin, 0xdeadbeef, true);
  rt.DV.setUint32(bigLin + 4, 0x12345678, true);
  assert.equal(big.val, 0x12345678_deadbeefn);

  // P1-5b: opaque enum leaf [[0, [], "", 24]] (-Copt-level=3) with scalar field in range.others
  const en = { TAG: "One", _0: 0x00000004_00000003n, _1: 99 };
  const enAddr = rt.expose({ buf: en, off: "_0", fo: 8, fs: 24, fl: [[0, [], "", 24]] }, 8, "u64");
  const enLin = rt.lin_from_addr(enAddr, 4);
  assert.deepEqual([rt.DV.getUint32(enLin, true), rt.DV.getUint32(enLin + 4, true)], [3, 4]);
  rt.DV.setUint32(enLin, 0xcafebabe, true);
  rt.DV.setUint32(enLin + 4, 0x87654321, true);
  assert.equal(en._0, 0x87654321_cafebaben);
  assert.equal(en._1, 99);
});

test("Pass 9 P1-6 & P3-1: buildNode relative child fo (Outer3 & sub-array) and realloc opaque u32 ByteSlot", () => {
  const rt = loadRuntime();
  // P1-6a: 3-level nested struct inside aggregateView over [u32; 5]
  const words = [1, 2, 3, 4, 5];
  const wBase = rt.expose({ buf: words, off: 0 }, 4, "u32");
  const o3Slot = rt.from_addr(wBase, 20, undefined, OUTER3);
  const o3View = o3Slot.buf[o3Slot.off];
  const pMidInnerY = { buf: o3View.mid.inner, off: "y", fo: 4 };
  assert.equal(rt.addr(pMidInnerY, 4), wBase + 8);
  assert.equal(rt.addr(rt.box(o3View.mid.inner), 8), wBase + 4);
  assert.ok(rt.ptr_eq(pMidInnerY, { buf: words, off: 2 }));
  assert.equal(rt.offset_from(pMidInnerY, { buf: words, off: 0 }, 4), 2);
  assert.equal(rt.offset_from(pMidInnerY, { buf: words, off: 0 }, 1), 8);
  assert.equal(rt.ptr_cmp({ buf: words, off: 1 }, pMidInnerY, 4), -1);
  assert.equal(rt.ptr_cmp(pMidInnerY, { buf: words, off: 3 }, 4), -1);

  // P1-6b: [OuterB; 2] sub-array view over [Outer; 2]
  const outers = [
    { head: 10, inner: { x: 20, y: 30 } },
    { head: 40, inner: { x: 50, y: 60 } },
  ];
  const oBase = rt.expose({ buf: outers, off: 0 }, 12, undefined, OUTER);
  const o1Inner = rt._pin(rt._pin(outers, 1, undefined, 12, OUTER), "inner", 4, 12, OUTER);
  const subOb = rt.from_addr(oBase, 24, undefined, ARR_OUTER_B2).buf[0];
  const pSub1InnB = { buf: subOb[1].inn, off: "b", fo: 4 };
  assert.equal(rt.addr(pSub1InnB, 4), oBase + 20);
  assert.ok(rt.ptr_eq(pSub1InnB, { buf: o1Inner, off: "y", fo: 4 }));
  assert.equal(rt.offset_from(pSub1InnB, { buf: subOb[0].inn, off: "a", fo: 0 }, 4), 4);
  assert.equal(rt.offset_from(pSub1InnB, { buf: subOb[0].inn, off: "a", fo: 0 }, 1), 16);

  // P3-1: realloc opaque ByteSlot over typed u32 heap block inherits block.kind & block.es
  const raw = rt.alloc(16, 4);
  const p32 = rt.unscale(raw, 4, () => 0, "u32");
  p32.buf[0] = 0x11223344;
  p32.buf[1] = 0x55667788;
  const opaqueBs = rt._byte_slot({ buf: p32.buf, key: undefined, size: 4, kind: undefined, leaves: undefined, at: 0 });
  const grown = rt.realloc(opaqueBs, 16, 4, 512);
  assert.equal(grown.of.kind, "u32");
  assert.equal(grown.of.size, 4);
  assert.equal(grown.buf[0], 0x44);
  assert.equal(grown.buf[4], 0x88);
});
