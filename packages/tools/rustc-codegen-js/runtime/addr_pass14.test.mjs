// Wave 11O Pass 14 runtime regressions:
//   P1-1: multi-byte rt.wrap recording real unit/step/kind in _strided_of (and 1-byte i8/bool scale)
//   P1-2: rt._own detaching exposed arrays/tuples tracked directly in _addrs
//   P1-3: toLinear BEFORE expose on non-zero struct fields & embedded sub-arrays (no split-brain/leak)
//   P1-4: _pin_slot_made / _pin_made pinning raw-pointer derefs (*mut WrapWithEnum).e
//   P1-5: chunk_slice handling width === 0 for Vec<[u32; 0]> without throwing
//   P1-6: fieldPlace walking validHome(pl.buf) when pl.key === undefined for erased array ptr_eq
//   P2-1: overwrite pruning range.others on nested enum switch & struct-level overwrite
//   P2-2: isOtherLive checking _boxes-only Box/Vec slot replacements
//   P2-3: detachRealloc re-attaching _boxes on detached nextBuf[i] elements
//   P3-1: shallow_copy detaching exposed-but-unpromoted nested pinned objects
import assert from "node:assert/strict";
import test from "node:test";

import { loadRuntime } from "./testing.mjs";

const S = [[0, ["x"], "u32"], [4, ["y"], "u32"]];
const S2 = [[0, ["x"], "u64"], [8, ["y"], "u64"]];
const WRAP2 = [[0, ["pad"], "u64"], [8, ["a"], "i32", 4], [24, ["tail"], "u32"]];
const WRAP_ENUM = [[0, ["a"], "i32", 4], [16, ["e"], "", 24]];
const PADDED = [[0, ["a"], "u32"], [4, ["b"], "u8"]];

test("Pass 14 P1-1 & P1-5: multi-byte rt.wrap stride/bytes, 1-byte i8/bool wrap scale, and Vec<[u32; 0]> chunk_slice", () => {
  const rt = loadRuntime();
  // P1-1a: u32 FourByteWrapper
  const a32 = [0x11223344, 0x55667788];
  const p4 = rt.wrap({ buf: a32, off: 0 }, ["v"], undefined, "u32");
  const p4U8 = rt.scale(p4, 4, undefined, undefined, [[0, ["v"], "u32"]]);
  assert.equal(p4U8.buf[p4U8.off], 0x44);
  assert.equal(p4U8.buf[rt.offset(p4U8, 1, 1).off], 0x33);
  assert.equal(p4U8.buf[rt.offset(p4U8, 4, 1).off], 0x88);
  assert.equal(rt.addr(rt.offset(p4, 1, 4), 4) - rt.addr(p4, 4), 4);

  // P1-1b: u64 EightByteWrapper & u16 TwoByteWrapper
  const a64 = [0x0102030405060708n, 0x1112131415161718n];
  const p8 = rt.wrap({ buf: a64, off: 0 }, ["v"], undefined, "u64");
  const p8U8 = rt.scale(p8, 8, undefined, undefined, [[0, ["v"], "u64"]]);
  assert.equal(p8U8.buf[p8U8.off], 0x08);
  assert.equal(p8U8.buf[rt.offset(p8U8, 8, 1).off], 0x18);
  assert.equal(rt.addr(rt.offset(p8, 1, 8), 8) - rt.addr(p8, 8), 8);

  const a16 = [0x1234, 0x5678];
  const p2 = rt.wrap({ buf: a16, off: 0 }, ["v"], undefined, "u16");
  const p2U8 = rt.scale(p2, 2, undefined, undefined, [[0, ["v"], "u16"]]);
  assert.equal(p2U8.buf[p2U8.off], 0x34);
  assert.equal(p2U8.buf[rt.offset(p2U8, 1, 1).off], 0x12);
  assert.equal(rt.addr(rt.offset(p2, 1, 2), 2) - rt.addr(p2, 2), 2);

  // P1-1c: 1-byte i8 wrapper cast to *const u8 must read 239, not -17
  const aI8 = [-17, 5];
  const pI8 = rt.wrap({ buf: aI8, off: 0 }, ["v"], () => ({ v: 0 }), "i8");
  const pI8U8 = rt.scale(pI8, 1, undefined, undefined, [[0, ["v"], "i8"]]);
  assert.equal(pI8U8.buf[pI8U8.off], 239);

  // P1-5: chunk_slice with width === 0 (Vec<[u32; 0]> dangling & real-pointer origin)
  const zSlice = rt.chunk_slice(4, 4, 0, 4, "u32");
  assert.equal(zSlice.len, 4);
  assert.ok(Array.isArray(zSlice.buf[3]));
  assert.equal(zSlice.buf[3].length, 0);
  assert.equal(rt.addr({ buf: zSlice.buf, off: 0 }, 0), 4);
  const zReal = rt.chunk_slice({ buf: a32, off: 0 }, 3, 0, 4, "u32");
  assert.equal(rt.addr({ buf: zReal.buf, off: 0 }, 0), rt.addr({ buf: a32, off: 0 }, 4));
});

test("Pass 14 P1-2, P1-6 & P3-1: _own on _addrs array, fieldPlace erased array ptr_eq, shallow_copy pinned children", () => {
  const rt = loadRuntime();
  // P1-2: exposed array moved via _own must detach from _addrs
  const arr = [{ x: 1, y: 2 }, { x: 3, y: 4 }];
  const oldA = rt.expose({ buf: arr, off: 0 }, 8, undefined, S);
  const owned = rt._own(arr);
  assert.notEqual(owned, arr);
  const oa = { head: 7, arr: owned };
  const oaAddr = rt.expose(rt.box(oa), 20);
  const pinnedArr = rt._pin(oa, "arr", 4, 20);
  const newA = rt.expose({ buf: pinnedArr, off: 0 }, 8, undefined, S);
  assert.equal(newA, oaAddr + 4);
  assert.notEqual(newA, oldA);

  // P1-6: ptr::eq between erased embedded-array element and byte-offset ByteSlot
  const o = { head: 99, arr: [{ a: 11, b: 1 }, { a: 22, b: 2 }] };
  const arrPin = rt._pin(o, "arr", 4, 20);
  const p0 = { buf: arrPin, off: 0 };
  const p1 = { buf: arrPin, off: 1 };
  const p0Plus = rt.offset(rt.scale(p0, 8, undefined, undefined, PADDED), 8, 1);
  assert.equal(rt.ptr_eq(rt.erase(p1, 8), rt.erase(p0Plus, 1, "u8")), true);

  // P3-1: shallow_copy detaches exposed-but-unpromoted nested pinned objects
  const outer = { tag: 1, inner: { x: 10, y: 20 } };
  rt._pin(outer, "inner", 4, 12);
  rt.expose(rt.box(outer), 12);
  const copied = rt.shallow_copy(outer);
  assert.notEqual(copied.inner, outer.inner);
  copied.inner.x = 999;
  assert.equal(outer.inner.x, 10);
});

test("Pass 14 P1-3: toLinear BEFORE expose on Box<S2> field and Box<Wrap2> sub-array (zero split-brain, zero leak)", () => {
  const rt = loadRuntime();
  // Repro A: Box<S2> field y promoted via toLinear BEFORE expose
  const bs = rt.box_new({ x: 11n, y: 22n });
  const py = rt.to_linear({ buf: bs.buf[0], off: "y", fo: 8, fs: 16, fl: S2 }, 8, "u64");
  const bsAddr = rt.expose(bs, 16, undefined, S2);
  const ps = rt.lin_from_addr(bsAddr, 8);
  assert.equal(py, (ps + 8) >>> 0);
  assert.equal(rt.addr(py, 8), bsAddr + 8);
  rt.DV.setUint32(py, 777, true);
  assert.equal(bs.buf[0].y, 777n);
  assert.equal(rt.DV.getUint32(ps + 8, true), 777);
  rt.dealloc(bs, 16, 8);
  assert.equal(rt.lin_is_live(ps), false);
  assert.equal(rt.lin_is_live(py), false);

  // Repro B: Box<Wrap2> sub-array bw.a[2..] promoted via toLinear BEFORE expose
  // Also verifies `pa2 as usize` BEFORE exposing `bw` agrees with `bw_addr + 16` and stays stable!
  const bw = rt.box_new({ pad: 7n, a: [10, 20, 30, 40], tail: 99 });
  const aPin = rt._pin(bw.buf[0], "a", 8, 28, WRAP2);
  const pa2 = rt.to_linear({ buf: aPin, off: 2 }, 4, "i32");
  const pa2Before = rt.expose(pa2, 8);
  const bwAddr = rt.expose(bw, 28, undefined, WRAP2);
  const pw = rt.lin_from_addr(bwAddr, 8);
  assert.equal(pa2, (pw + 16) >>> 0);
  assert.equal(pa2Before, bwAddr + 16);
  assert.equal(rt.addr(pa2, 4), bwAddr + 16);
  rt.DV.setInt32(pa2, 777, true);
  assert.equal(bw.buf[0].a[2], 777);
  assert.equal(rt.DV.getInt32(pw + 16, true), 777);
  rt.dealloc(bw, 28, 8);
  assert.equal(rt.lin_is_live(pw), false);
  assert.equal(rt.lin_is_live(pa2), false);

  // Also Box<Big66WithArr> (no fl) toLinear before expose keeps swap coherent and frees on dealloc!
  const bBig = rt.box_new({ pad: 0, arr: [10, 20, 30, 40] });
  const bBig2 = rt.box_new({ pad: 1, arr: [90, 91, 92, 93] });
  const bigArrPin = rt._pin(bBig.buf[0], "arr", 264, 280);
  const pBigArr = rt.to_linear({ buf: bigArrPin, off: 0 }, 4, "i32");
  rt.swap(bBig, bBig2, rt.shallow_copy);
  rt.DV.setInt32(pBigArr, 555, true);
  assert.equal(bBig.buf[0].arr[0], 555);
  assert.equal(bBig2.buf[0].arr[0], 10);
  assert.equal(rt.lin_is_live(pBigArr), true);
  rt.dealloc(bBig, 280, 4);
  rt.dealloc(bBig2, 280, 4);
  assert.equal(rt.lin_is_live(pBigArr), false);
});

test("Pass 14 P2-1, P2-2 & P2-3: nested/struct overwrite pruning, _boxes replacement, detachRealloc _boxes re-attach", () => {
  const rt = loadRuntime();
  // P2-1a: Option<Option<S>> overwrite Some(None) frees promoted inner S immediately
  const oo = { TAG: "Some", _0: { TAG: "Some", _0: { x: 1, y: 2 } } };
  rt.expose(rt.box(oo), 16);
  const pMid = rt._pin(oo, "_0", 4, 16);
  const pInner = rt._pin(pMid, "_0", 4, 12);
  const innerAddr = rt.expose(rt.box(pInner), 8, undefined, S);
  const innerLin = rt.lin_from_addr(innerAddr, 4);
  assert.equal(rt.lin_is_live(innerLin), true);
  rt.overwrite(oo, { TAG: "Some", _0: { TAG: "None" } });
  assert.equal(rt.lin_is_live(innerLin), false);

  // P2-1b: struct-level overwrite (*(&mut w) = WrapWithEnum { ... }) frees promoted w.e._0 immediately
  const w = { a: [1, 2, 3, 4], e: { TAG: "One", _0: 5n, _1: 6 } };
  rt.expose(rt.box(w), 40, undefined, WRAP_ENUM);
  const ePin = rt._pin(w, "e", 16, 40, WRAP_ENUM);
  const eAddr = rt.expose({ buf: ePin, off: "_0", fo: 8, fs: 24, fl: [[0, [], "", 24]] }, 8, "u64");
  const eLin = rt.lin_from_addr(eAddr, 8);
  assert.equal(rt.lin_is_live(eLin), true);
  rt.overwrite(w, { a: [9, 8, 7, 6], e: { TAG: "Two", _0: 1, _1: 2 } });
  assert.equal(rt.lin_is_live(eLin), false);

  // P2-2: _boxes-only Box slot replacement detected as stale by isOtherLive
  const bx = rt.box_new({ TAG: "One", _0: 42n, _1: 1 });
  rt.expose(bx, 24);
  const bxAddr = rt.expose({ buf: bx.buf[0], off: "_0", fo: 8, fs: 24, fl: [[0, [], "", 24]] }, 8, "u64");
  const bxLin = rt.lin_from_addr(bxAddr, 8);
  assert.equal(rt.lin_is_live(bxLin), true);
  bx.buf[0] = { TAG: "One", _0: 99n, _1: 2 };
  rt._boxes.set(bx.buf[0], { buf: bx.buf, off: 0 });
  const bxAddr2 = rt.expose({ buf: bx.buf[0], off: "_0", fo: 8, fs: 24, fl: [[0, [], "", 24]] }, 8, "u64");
  assert.equal(rt.lin_is_live(bxLin), false);
  const bxLin2 = rt.lin_from_addr(bxAddr2, 8);
  assert.equal(rt.DV.getBigUint64(bxLin2, true), 99n);
  rt.dealloc(bx, 24, 8);

  // P2-3: detachRealloc re-attaches _boxes on detached nextBuf[0]
  const bw = rt.box_new({ a: [1, 2, 3, 4], e: { TAG: "One", _0: 7n, _1: 8 } });
  rt.expose(bw, 40, undefined, WRAP_ENUM);
  const bePin = rt._pin(bw.buf[0], "e", 16, 40, WRAP_ENUM);
  const beAddr = rt.expose({ buf: bePin, off: "_0", fo: 8, fs: 24, fl: [[0, [], "", 24]] }, 8, "u64");
  rt.lin_from_addr(beAddr, 8);
  const grown = rt.realloc(rt.scale(bw, 40, undefined, undefined, WRAP_ENUM), 40, 8, 320);
  const gStruct = rt.unscale(grown, 40, () => ({ a: [0, 0, 0, 0], e: { TAG: "One", _0: 0n, _1: 0 } }), undefined, WRAP_ENUM);
  const reboxed = rt._boxes.get(gStruct.buf[0]);
  assert.ok(reboxed !== undefined && reboxed.buf === gStruct.buf && reboxed.off === 0);
  rt.dealloc(grown, 320, 8);
});
