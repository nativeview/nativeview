// Wave 11O Pass 11 runtime regressions:
//   P1 #1: bindContainer swap/own cloning without clobber or aliasing
//   P1 #2 + P3 #13: linAliases cleanup on lin_dealloc/lin_realloc, dedup, Box::new linear free
//   P1 #3: root range never re-promoted on padding bytes, opaque holes, or repeated opaque casts
//   P1 #4 + P2 #10: leafCovers guards on entry.linear/sub.linear, chosen fallback, Big66WithMid
//   P1 #5: one-past-the-end canonicalAddr + array slot baseLin preservation
//   P1 #6 + P2 #12: 1-elem array stride markers (packed/padded/align16), wasm32 fat-ptr align, mixed offset_from
//   P1 #7: ptr_eq promoted alias element scaling & _is_view fallback to canonical addr
//   P1 #8: realloc ByteSlot on 1-byte non-u8 blocks (i8/bool/1B struct) & Box::into_raw realloc
//   P2 #9: _pin recording _elem_stride for unindexed embedded 1D/2D struct arrays
//   P2 #11: Vec<S> vec_realloc and spare-capacity push coherence after promoteToLinear
import assert from "node:assert/strict";
import test from "node:test";

import { loadRuntime } from "./testing.mjs";

const S = [[0, ["x"], "u32"], [4, ["y"], "u32"]];
const B = [[0, ["a"], "u32"], [4, ["b"], "u32"]];
const OUTER = [[0, ["head"], "u32"], [4, ["inner", "x"], "u32"], [8, ["inner", "y"], "u32"]];
const DEEP = [
  [0, ["tag"], "u32"],
  [4, ["mid", "head"], "u32"],
  [8, ["mid", "inner", "x"], "u32"],
  [12, ["mid", "inner", "y"], "u32"],
];
const WRAP2 = [[0, ["pad"], "u64"], [8, ["a"], "i32", 4], [24, ["tail"], "u32"]];
const PAD16 = [[0, ["a"], "u32"], [4, ["b"], "u8"], [8, ["c"], "u64"]];
const WRAP_ENUM = [[0, ["a"], "i32", 4], [16, ["e"], "", 24]];
const MID20 = [[0, ["arr"], "i32", 4], [16, ["tail"], "u32"]];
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
const W2 = [
  [0, ["head"], "u32"],
  [4, ["m", 0, 0, "x"], "u32"], [8, ["m", 0, 0, "y"], "u32"],
  [12, ["m", 0, 1, "x"], "u32"], [16, ["m", 0, 1, "y"], "u32"],
  [20, ["m", 1, 0, "x"], "u32"], [24, ["m", 1, 0, "y"], "u32"],
  [28, ["m", 1, 1, "x"], "u32"], [32, ["m", 1, 1, "y"], "u32"],
];
const W2_B = [
  [0, ["head"], "u32"],
  [4, ["m", 0, 0, "a"], "u32"], [8, ["m", 0, 0, "b"], "u32"],
  [12, ["m", 0, 1, "a"], "u32"], [16, ["m", 0, 1, "b"], "u32"],
  [20, ["m", 1, 0, "a"], "u32"], [24, ["m", 1, 0, "b"], "u32"],
  [28, ["m", 1, 1, "a"], "u32"], [32, ["m", 1, 1, "b"], "u32"],
];

test("Pass 11 P1 #1: swap on promoted bound containers never clobbers or aliases linear memory", () => {
  const rt = loadRuntime();
  // [S; 2] swap
  const arr = [{ x: 1, y: 2 }, { x: 3, y: 4 }];
  const aAddr = rt.expose({ buf: arr, off: 0 }, 8, undefined, S);
  const aLin = rt.lin_from_addr(aAddr, 4);
  rt.swap({ buf: arr, off: 0 }, { buf: arr, off: 1 }, rt.shallow_copy);
  assert.deepEqual([arr[0].x, arr[0].y, arr[1].x, arr[1].y], [3, 4, 1, 2]);
  assert.deepEqual(
    [rt.DV.getUint32(aLin, true), rt.DV.getUint32(aLin + 8, true)],
    [3, 1],
  );

  // Nested d.mid swap with plain tmp_o must NOT alias tmp_o.inner to linear memory
  const d = { tag: 7, mid: { head: 10, inner: { x: 11, y: 12 } } };
  const dAddr = rt.expose(rt.box(d), 16, undefined, DEEP);
  const dLin = rt.lin_from_addr(dAddr, 4);
  const tmpHolder = { val: { head: 90, inner: { x: 91, y: 92 } } };
  rt.swap({ buf: d, off: "mid" }, { buf: tmpHolder, off: "val" }, rt.clone_val);
  assert.deepEqual([d.mid.head, d.mid.inner.x, d.mid.inner.y], [90, 91, 92]);
  assert.deepEqual([tmpHolder.val.head, tmpHolder.val.inner.x, tmpHolder.val.inner.y], [10, 11, 12]);
  // Mutating d.mid.inner via linear memory must NOT mutate tmpHolder.val.inner
  rt.DV.setUint32(dLin + 8, 777, true);
  assert.equal(d.mid.inner.x, 777);
  assert.equal(tmpHolder.val.inner.x, 11);

  // Settled array wb.a swap with plain array
  const wb = { pad: 1n, a: [10, 20, 30, 40], tail: 5 };
  const wbAddr = rt.expose(rt.box(wb), 28, undefined, WRAP2);
  const wbLin = rt.lin_from_addr(wbAddr, 4);
  const arrHolder = { val: [50, 60, 70, 80] };
  rt.swap({ buf: wb, off: "a" }, { buf: arrHolder, off: "val" }, rt.shallow_copy);
  assert.deepEqual(Array.from(wb.a), [50, 60, 70, 80]);
  assert.deepEqual(arrHolder.val, [10, 20, 30, 40]);
  rt.DV.setInt32(wbLin + 8, 555, true);
  assert.equal(arrHolder.val[0], 10);
});

test("Pass 11 P1 #2 & P3 #13: lin_dealloc/lin_realloc clear linAliases and Box::new dealloc frees promoted linear", () => {
  const rt = loadRuntime();
  // Case A: dealloc freed promoted linear block reused by fresh 16B linear alloc
  const p = rt.alloc(8, 4);
  const p32 = rt.unscale(p, 4, () => 0, "u32");
  p32.buf[0] = 11; p32.buf[1] = 22;
  const a1 = rt.expose(p32, 4, "u32");
  const lin1 = rt.lin_from_addr(a1, 4);
  rt.lin_dealloc(lin1, 8, 4);
  const fresh16 = rt.lin_alloc(16, 4);
  assert.equal(rt.addr(fresh16 + 8, 4) - rt.addr(fresh16, 4), 8);
  rt.lin_dealloc(fresh16, 16, 4);

  // Case B: lin_realloc grows promoted linear block without splitting addresses
  const q = rt.alloc(8, 4);
  const q32 = rt.unscale(q, 4, () => 0, "u32");
  q32.buf[0] = 33; q32.buf[1] = 44;
  const a2 = rt.expose(q32, 4, "u32");
  const lin2 = rt.lin_from_addr(a2, 4);
  const grown = rt.lin_realloc(lin2, 8, 4, 32);
  assert.equal(rt.addr(grown + 8, 4) - rt.addr(grown, 4), 8);
  rt.lin_dealloc(grown, 32, 4);

  // P3 #13: Box::new(Wrap2) drop frees promoted linear backing (no leak)
  const bx = rt.box_new({ pad: 9n, a: [1, 2, 3, 4], tail: 7 });
  const bxAddr = rt.expose(bx, 28, undefined, WRAP2);
  const bxLin = rt.lin_from_addr(bxAddr, 4);
  assert.equal(rt.lin_is_live(bxLin), true);
  rt.dealloc(bx, 28, 8);
  assert.equal(rt.lin_is_live(bxLin), false);
});

test("Pass 11 P1 #3, P1 #4 & P2 #10: no root re-promotion on padding/holes, guarded entry/sub linear, Big66WithMid", () => {
  const rt = loadRuntime();
  // P1 #3a: Pad16 padding byte +5 does not re-promote
  const pad = { a: 1, b: 2, c: 3n };
  const pAddr = rt.expose(rt.box(pad), 16, undefined, PAD16);
  const pLin = rt.lin_from_addr(pAddr, 8);
  const padByte = rt.lin_from_addr(pAddr + 5, 1);
  assert.equal(padByte, (pLin + 5) >>> 0);
  rt.DV.setUint32(pLin, 99, true);
  assert.equal(pad.a, 99);

  // P1 #3b: WrapWithEnum unexposed opaque hole +16 does not re-promote
  const we = { a: [1, 2, 3, 4], e: { TAG: "One", _0: 5n, _1: 6 } };
  const weAddr = rt.expose(rt.box(we), 40, undefined, WRAP_ENUM);
  const weLin = rt.lin_from_addr(weAddr, 4);
  assert.equal(rt.lin_from_addr(weAddr + 16, 4), (weLin + 16) >>> 0);
  rt.DV.setInt32(weLin, 42, true);
  assert.equal(we.a[0], 42);

  // P1 #3c: repeated lin_from_addr on opaque PayEnum returns same address
  const en = { TAG: "One", _0: 7n, _1: 8 };
  const enAddr = rt.expose(rt.box(en), 24, undefined, [[0, [], "", 24]]);
  const l1 = rt.lin_from_addr(enAddr, 4);
  const l2 = rt.lin_from_addr(enAddr, 4);
  assert.equal(l1, l2);

  // P1 #4: Big66SubEnum Order 2 (mid exposed before mid.e._0 -> e._0 must beat non-covering mid)
  const big = { mid: { a: [1, 2, 3, 4], e: { TAG: "One", _0: 0x00000002_00000001n, _1: 9 } } };
  const midPin = rt._pin(big, "mid", 264, 304);
  const midAddr = rt.expose({ buf: big, off: "mid", fo: 264, fs: 304 }, 40, undefined, WRAP_ENUM);
  const ePin = rt._pin(midPin, "e", 16, 40, WRAP_ENUM);
  const e0Addr = rt.expose({ buf: ePin, off: "_0", fo: 8, fs: 24, fl: [[0, [], "", 24]] }, 8, "u64");
  const e0Lin = rt.lin_from_addr(e0Addr, 4);
  assert.deepEqual([rt.DV.getUint32(e0Lin, true), rt.DV.getUint32(e0Lin + 4, true)], [1, 2]);
  rt.DV.setUint32(e0Lin, 888, true);
  assert.equal(big.mid.e._0, 0x00000002_00000378n);
  // Also promote mid.a afterwards and re-query e0Addr: mid.linear must NOT shadow e0!
  const midALin = rt.lin_from_addr(midAddr, 4);
  assert.equal(rt.DV.getInt32(midALin, true), 1);
  assert.equal(rt.lin_from_addr(e0Addr, 4), e0Lin);

  // P1 #4 / P2 #10: Big66WithMid (subBuf big.mid.arr promoted before big.mid -> reads tail = 99)
  const bigM = { mid: { arr: [10, 20, 30, 40], tail: 99 } };
  const mPin = rt._pin(bigM, "mid", 264, 284);
  const mArrPin = rt._pin(mPin, "arr", 0, 20, MID20);
  const arrAddr = rt.expose({ buf: mArrPin, off: 0 }, 4, "i32");
  const pa = rt.lin_from_addr(arrAddr, 4);
  const mAddr = rt.expose({ buf: bigM, off: "mid", fo: 264, fs: 284 }, 20, undefined, MID20);
  const pm = rt.lin_from_addr(mAddr, 4);
  assert.equal(pm, pa);
  assert.equal(rt.DV.getUint32(pm + 16, true), 99);
});

test("Pass 11 P1 #5, #6, #7, #8, P2 #9, #11, #12: one-past-end, packed/align16/fat stride, ptr_eq, realloc, Vec<S>", () => {
  const rt = loadRuntime();
  // P1 #5: one-past-the-end on promoted array stays anchored even when another linear alloc follows
  const a4 = [10, 20, 30, 40];
  const a4Addr = rt.expose({ buf: a4, off: 0 }, 4, "i32");
  const a4Lin = rt.lin_from_addr(a4Addr, 4);
  const adj = rt.lin_alloc(16, 4);
  assert.equal(rt.addr({ buf: a4, off: 4 }, 4) - rt.addr({ buf: a4, off: 0 }, 4), 16);
  assert.equal(rt.addr(a4Lin, 4), a4Addr);
  rt.lin_dealloc(adj, 16, 4);

  // P1 #6 & P2 #12: 1-elem array stride markers (packed 5, padded 8, align16 16) + fat-ptr align 4
  const words = new Array(16).fill(0);
  const wBase = rt.expose({ buf: words, off: 0 }, 4, "u32");
  const WITH_PACKED1 = [
    [0, ["head"], "u32"],
    [4, ["arr", 0, "a"], "u32"],
    [4, ["arr", 0], "", 0, 5],
    [8, ["arr", 0, "b"], "u8"],
    [12, ["tail"], "u32"],
  ];
  const WITH_ALIGN16_1 = [
    [0, ["head"], "u32"],
    [16, ["arr", 0, "a"], "u32"],
    [16, ["arr", 0], "", 0, 16],
    [32, ["tail"], "u32"],
  ];
  const WITH_FAT1 = [
    [0, ["head"], "u32"],
    [4, ["arr", 0, "s"], "[u8"],
    [12, ["arr", 0, "tag"], "u8"],
    [16, ["tail"], "u32"],
  ];
  const wpPacked = rt.from_addr(wBase, 16, undefined, WITH_PACKED1).buf[0];
  assert.equal(rt.addr({ buf: wpPacked.arr, off: 1 }, 5) - rt.addr({ buf: wpPacked.arr, off: 0 }, 5), 5);
  const wpAlign16 = rt.from_addr(wBase, 48, undefined, WITH_ALIGN16_1).buf[0];
  assert.equal(rt.addr({ buf: wpAlign16.arr, off: 1 }, 16) - rt.addr({ buf: wpAlign16.arr, off: 0 }, 16), 16);
  const wpFat = rt.from_addr(wBase, 20, undefined, WITH_FAT1).buf[0];
  assert.equal(rt.addr({ buf: wpFat.arr, off: 1 }, 12) - rt.addr({ buf: wpFat.arr, off: 0 }, 12), 12);

  // P1 #7 & P2 #12: ptr_eq element scaling + mixed offset_from + _is_view fallback to canonical addr
  const sArr = [{ x: 1, y: 2 }, { x: 3, y: 4 }];
  const sArrAddr = rt.expose({ buf: sArr, off: 0 }, 8, undefined, S);
  const sArrLin = rt.lin_from_addr(sArrAddr, 4);
  assert.equal(rt.ptr_eq(sArrLin + 1, { buf: sArr, off: 1 }), false);
  assert.equal(rt.ptr_eq(sArrLin + 8, { buf: sArr, off: 1 }), true);
  assert.equal(rt.offset_from(sArrLin + 8, { buf: sArr, off: 0 }, 8), 1);
  const bView = rt.from_addr(sArrAddr, 8, undefined, B).buf[0];
  const bByteY = rt.offset(rt.scale(rt.box(bView), 8, undefined, undefined, B), 4, 1);
  assert.equal(rt.ptr_eq(bByteY, rt.lin_slot(sArrLin + 4, "u8")), true);
  assert.equal(rt.ptr_eq(bView, sArrLin), true);

  // P1 #8: realloc on retyped 1-byte non-u8 blocks & Box::into_raw realloc
  const rBool = rt.alloc(4, 1);
  const pBool = rt.unscale(rBool, 1, () => false, "bool");
  pBool.buf[0] = true; pBool.buf[1] = false;
  const gBool = rt.realloc(rBool, 4, 1, 8);
  assert.equal(gBool.buf[gBool.off], 1);
  assert.equal(gBool.buf[rt.offset(gBool, 1, 1).off], 0);

  const rI8 = rt.alloc(4, 1);
  const pI8 = rt.unscale(rI8, 1, () => 0, "i8");
  pI8.buf[0] = -17;
  const gI8 = rt.realloc(rI8, 4, 1, 8);
  assert.equal(gI8.buf[gI8.off], 239);

  const boxS = rt.box_new({ x: 0x11223344, y: 0x55667788 });
  const boxSBytes = rt.scale(boxS, 8, undefined, undefined, S);
  const gBoxS = rt.realloc(boxSBytes, 8, 4, 16);
  assert.equal(gBoxS.buf[gBoxS.off], 0x44);
  assert.equal(gBoxS.buf[rt.offset(gBoxS, 4, 1).off], 0x88);
  const backS = rt.unscale(gBoxS, 8, () => ({ x: 0, y: 0 }), undefined, S);
  assert.equal(backS.buf[0].x, 0x11223344);

  // P2 #9: unindexed embedded 1D & 2D struct arrays via .as_ptr().add(1)
  const wa = { head: 1, arr: [{ x: 1, y: 2 }, { x: 3, y: 4 }] };
  const waAddr = rt.expose(rt.box(wa), 20, undefined, WRAP_ARR);
  const arr1d = rt._pin(wa, "arr", 4, 20, WRAP_ARR);
  const wv = rt.from_addr(waAddr, 20, undefined, WRAP_ARR_B).buf[0];
  assert.equal(rt.ptr_eq({ buf: arr1d, off: 1 }, { buf: wv.arr, off: 1 }), true);

  const w2 = {
    head: 1,
    m: [[{ x: 1, y: 2 }, { x: 3, y: 4 }], [{ x: 5, y: 6 }, { x: 7, y: 8 }]],
  };
  const w2Addr = rt.expose(rt.box(w2), 36, undefined, W2);
  const mPin2 = rt._pin(w2, "m", 4, 36, W2);
  const row1 = rt._pin(mPin2, 1, undefined, 16);
  const wv2 = rt.from_addr(w2Addr, 36, undefined, W2_B).buf[0];
  assert.equal(rt.ptr_eq({ buf: row1, off: 1 }, { buf: wv2.m[1], off: 1 }), true);

  // P2 #11: Vec<S> spare-capacity push AND vec_realloc after promoteToLinear
  const v = rt.vec_alloc(2);
  v.buf[0] = { x: 1, y: 2 };
  v.buf[1] = { x: 3, y: 4 };
  const vAddr = rt.expose(v, 8, undefined, S);
  const vLin = rt.lin_from_addr(vAddr, 4);
  rt.DV.setUint32(vLin, 111, true);
  const vGrown = rt.vec_realloc(v, 2, 4, 8, 4, undefined);
  assert.equal(rt.lin_is_live(vLin), false);
  vGrown.buf[2] = { x: 5, y: 6 };
  const v2Addr = rt.expose(vGrown, 8, undefined, S);
  const v2Lin = rt.lin_from_addr(v2Addr + 16, 4);
  assert.deepEqual([rt.DV.getUint32(v2Lin, true), rt.DV.getUint32(v2Lin + 4, true)], [5, 6]);
  // Push into spare slot 3 without realloc stays live in linear memory!
  vGrown.buf[3] = { x: 7, y: 8 };
  assert.deepEqual([rt.DV.getUint32(v2Lin + 8, true), rt.DV.getUint32(v2Lin + 12, true)], [7, 8]);
  rt.DV.setUint32(v2Lin + 8, 777, true);
  assert.equal(vGrown.buf[3].x, 777);
  rt.vec_dealloc(vGrown, 4, 8, 4);
});
