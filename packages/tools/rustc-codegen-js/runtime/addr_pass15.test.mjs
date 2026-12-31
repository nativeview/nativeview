// Wave 11O Pass 15 runtime regressions:
//   Group A: P1-1 (Box<u32>->wrap->realloc), P1-6 (OneByteU8->i8/bool), P1-7 (wrap over ByteSlot),
//            P2-1 (wrap on struct/tuple field preserving identity & nested writes)
//   Group B: P1-3 (made/_pin_slot preserving parent fs/fl), P1-4 (pre-expose toLinear on
//            Box<OuterArrS>, Vec<[i32; 4]>, Box<[i32; 4]>), P2-3 (Box<Big66WithArr> alias+free),
//            P1-8 ((*p_arr)[1].y array_ref pinning & _boxes), P2-2 (Box<Outer0Arr> ptr_eq)
//   Group C: P1-5 (chunk_slice width=0 non-zero stride origin & linear/recast ptr_eq)
import assert from "node:assert/strict";
import test from "node:test";

import { loadRuntime } from "./testing.mjs";

const S = [[0, ["x"], "u32"], [4, ["y"], "u32"]];
const S2 = [[0, ["x"], "u64"], [8, ["y"], "u64"]];
const OUTER_INNER = [[0, ["head"], "u32"], [8, ["inner", "x"], "u64"], [16, ["inner", "y"], "u64"]];
const OUTER_ARR_S = [
  [0, ["head"], "u32"],
  [4, ["arr", 0, "x"], "u32"], [8, ["arr", 0, "y"], "u32"],
  [12, ["arr", 1, "x"], "u32"], [16, ["arr", 1, "y"], "u32"],
];
const ARR4_I32 = [[0, [], "i32", 4]];

test("Pass 15 Group A: P1-1 wrap->realloc, P1-6 OneByteU8->i8/bool, P1-7 ByteSlot wrap, P2-1 field wrap", () => {
  const rt = loadRuntime();
  // P1-1: Box<u32> -> FourByteWrapper -> *mut u8 -> realloc -> expose -> *const u32
  const b = rt.box_new(0x11223344);
  const w4 = rt.wrap(b, ["v"], undefined, "u32");
  const w4U8 = rt.scale(w4, 4, undefined, undefined, [[0, ["v"], "u32"]]);
  const grown = rt.realloc(w4U8, 4, 4, 16);
  const addr = rt.expose(grown, 1, "u8");
  const rec = rt.from_addr(addr, 4, "u32");
  assert.equal(rec.buf[rec.off], 0x11223344);
  rec.buf[rec.off] = 0x55667788;
  const direct = rt.unscale(grown, 4, () => 0, "u32");
  assert.equal(direct.buf[direct.off], 0x55667788);
  rt.dealloc(grown, 16, 4);

  // P1-6: OneByteU8 (omitted elemKind) cast to *const i8 / *const bool
  const aU8 = [239, 1];
  const pw = rt.wrap({ buf: aU8, off: 0 }, ["v"], () => ({ v: 0 }));
  const pwI8 = rt.scale(pw, 1, undefined, "i8", [[0, ["v"], "u8"]]);
  const pwBool = rt.scale(pw, 1, undefined, "bool", [[0, ["v"], "u8"]]);
  assert.equal(pwI8.buf[pwI8.off], -17);
  assert.equal(pwBool.buf[rt.offset(pwBool, 1, 1).off], true);
  pwI8.buf[pwI8.off] = -17;
  assert.equal(aU8[0], 239);
  pwI8.buf[pwI8.off] = -5;
  assert.equal(aU8[0], 251);

  // P1-7: rt.wrap over a ByteSlot uses step 1, not base element size 4
  const a32 = [0x11223344, 0x55667788];
  const pu8 = rt.scale({ buf: a32, off: 0 }, 4, "u32");
  const pw1 = rt.wrap(pu8, ["v"], () => ({ v: 0 }));
  const pw1Next = rt.offset(pw1, 1, 1);
  const pu8Next = rt.offset(pu8, 1, 1);
  assert.equal(rt.addr(pw1Next, 1) - rt.addr(pw1, 1), 1);
  assert.equal(rt.ptr_eq(pw1Next, pu8Next), true);
  assert.equal(pw1Next.buf[pw1Next.off].v, 0x33);

  // P2-1: rt.wrap on struct field preserves identity, ptr_eq, and nested struct writes
  const h = { head: 1, x: 0x11223344, y: 0x55667788 };
  const px = { buf: h, off: "x", fo: 4, fs: 12 };
  const pxW = rt.wrap(px, ["v"], undefined, "u32");
  assert.equal(rt.addr(pxW, 4), rt.addr(px, 4));
  assert.equal(rt.ptr_eq(pxW, px), true);
  const pxOuter = rt.wrap(px, ["inner", "v"], undefined, "u32");
  assert.equal(rt.addr(pxOuter, 4), rt.addr(px, 4));
  pxOuter.buf[pxOuter.off].inner = { v: 0x12345678 };
  assert.equal(h.x, 0x12345678);
  assert.equal(h.head, 1);
  assert.equal(h.y, 0x55667788);
});

test("Pass 15 Group B: P1-3 made/_pin_slot preserve parent fs/fl, P1-4 & P2-3 unified pre-expose toLinear", () => {
  const rt = loadRuntime();
  // P1-3: rt.made & rt._pin_slot on field pointer must preserve p.fs & p.fl
  const b1 = rt.box_new({ head: 1, inner: { x: 10n, y: 20n } });
  const pInner = { buf: b1.buf[0], off: "inner", fo: 8, fs: 24, fl: OUTER_INNER };
  const innerObj = rt.made(pInner, undefined, 16);
  const py = rt.to_linear({ buf: innerObj, off: "y", fo: 8, fs: 16, fl: S2 }, 8, "u64");
  const b1Addr = rt.expose(b1, 24, undefined, OUTER_INNER);
  const pb1 = rt.lin_from_addr(b1Addr, 8);
  assert.equal(rt.addr(py, 8), b1Addr + 16);
  assert.equal(py, (pb1 + 16) >>> 0);
  rt.DV.setUint32(py, 777, true);
  assert.equal(b1.buf[0].inner.y, 777n);
  rt.dealloc(b1, 24, 8);
  assert.equal(rt.lin_is_live(py), false);

  // P1-4a: Box<OuterArrS> pre-expose toLinear walks through array-element home (fo === undefined)
  const b2 = rt.box_new({ head: 1, arr: [{ x: 10, y: 20 }, { x: 30, y: 40 }] });
  const arrPin = rt._pin(b2.buf[0], "arr", 4, 20, OUTER_ARR_S);
  const s1Pin = rt._pin(arrPin, 1, undefined, 8, S);
  const px1 = rt.to_linear({ buf: s1Pin, off: "x", fo: 0, fs: 8, fl: S }, 4, "u32");
  const b2Addr = rt.expose(b2, 20, undefined, OUTER_ARR_S);
  const pb2 = rt.lin_from_addr(b2Addr, 4);
  assert.equal(rt.addr(px1, 4), b2Addr + 12);
  assert.equal(px1, (pb2 + 12) >>> 0);
  rt.DV.setUint32(px1 + 4, 888, true);
  assert.equal(b2.buf[0].arr[1].y, 888);
  rt.dealloc(b2, 20, 4);
  assert.equal(rt.lin_is_live(px1), false);

  // P1-4b: Vec<[i32; 4]> pre-expose toLinear promotes full Vec buffer coherently
  const vRaw = rt.alloc(32, 4);
  const v = rt.unscale(vRaw, 16, () => [0, 0, 0, 0], undefined, ARR4_I32);
  v.buf[0] = [1, 2, 3, 4];
  v.buf[1] = [5, 6, 7, 8];
  const v1Pin = rt._pin(v.buf, 1, undefined, 16, ARR4_I32);
  const p1 = rt.to_linear({ buf: v1Pin, off: 0 }, 4, "i32");
  const vAddr = rt.expose(v, 16, undefined, ARR4_I32);
  const pv = rt.lin_from_addr(vAddr, 4);
  assert.equal(rt.addr(p1, 4), vAddr + 16);
  assert.equal(p1, (pv + 16) >>> 0);
  rt.DV.setInt32(p1, 999, true);
  assert.equal(v.buf[1][0], 999);
  rt.dealloc(v, 32, 4);
  assert.equal(rt.lin_is_live(p1), false);

  // P1-4c: Box<[i32; 4]> pre-expose toLinear promotes through _boxes heap block
  const bArr = rt.box_new([10, 20, 30, 40]);
  const pa = rt.to_linear({ buf: bArr.buf[0], off: 0 }, 4, "i32");
  const baAddr = rt.expose(bArr, 16, undefined, ARR4_I32);
  const pba = rt.lin_from_addr(baAddr, 4);
  assert.equal(rt.addr(pa, 4), baAddr);
  assert.equal(pa, pba);
  rt.DV.setInt32(pa + 4, 555, true);
  assert.equal(bArr.buf[0][1], 555);
  rt.dealloc(bArr, 16, 4);
  assert.equal(rt.lin_is_live(pa), false);

  // P2-3: Box<Big66WithArr> (no fl) pre-expose toLinear preserves canonical addr & frees on drop
  const bb = rt.box_new({ pad: 0, arr: [10, 20, 30, 40] });
  const bbArrPin = rt._pin(bb.buf[0], "arr", 264, 280);
  const pbbArr = rt.to_linear({ buf: bbArrPin, off: 0 }, 4, "i32");
  const bbAddr = rt.expose(bb, 280);
  assert.equal(rt.addr(pbbArr, 4), bbAddr + 264);
  assert.equal(rt.lin_from_addr(bbAddr + 264, 4), pbbArr);
  rt.DV.setInt32(pbbArr, 321, true);
  assert.equal(bb.buf[0].arr[0], 321);
  rt.dealloc(bb, 280, 4);
  assert.equal(rt.lin_is_live(pbbArr), false);
});

test("Pass 15 Group B/C: P1-8 (*p_arr)[1].y, P2-2 Box<Outer0Arr> ptr_eq, P1-5 chunk_slice width=0", () => {
  const rt = loadRuntime();
  // P1-8: Box::into_raw(Box::new([S, S])) deref via array_ref pins into enclosing Box buffer
  const bPair = rt.box_new([{ x: 1, y: 2 }, { x: 3, y: 4 }]);
  const arrRef = rt.array_ref(bPair, 2);
  const s1 = rt._pin(arrRef, 1, undefined, 8, S);
  const py = { buf: s1, off: "y", fo: 4, fs: 8, fl: S };
  assert.equal(rt.addr(py, 4), rt.addr(bPair, 16) + 12);
  rt.dealloc(bPair, 16, 4);

  // P2-2: ptr::eq(&raw const b0.arr[0], &raw const *b0) on Box<Outer0Arr>
  const b0 = rt.box_new({ arr: [{ x: 1, y: 2 }, { x: 3, y: 4 }], tail: 9 });
  const b0Arr = rt._pin(b0.buf[0], "arr", 0, 20);
  assert.equal(rt.ptr_eq({ buf: b0Arr, off: 0 }, b0), true);
  assert.equal(rt.ptr_eq({ buf: b0Arr, off: 1 }, b0), false);
  rt.dealloc(b0, 20, 4);

  // P1-5: chunk_slice width=0 keeps origin element stride AND unwraps _origin in ptr_eq
  const a32 = [10, 20];
  const p1 = { buf: a32, off: 1 };
  const cs1 = rt.chunk_slice(p1, 3, 0, 4, "u32");
  const cs1Addr = rt.expose({ buf: cs1.buf, off: 0 }, 1);
  assert.equal(cs1Addr, rt.expose(p1, 4, "u32"));
  assert.equal(rt.from_addr(cs1Addr, 4, "u32").buf[rt.from_addr(cs1Addr, 4, "u32").off], 20);
  assert.equal(rt.ptr_eq({ buf: cs1.buf, off: 0 }, p1), true);
  assert.equal(rt.ptr_eq(rt.erase({ buf: cs1.buf, off: 0 }, 0), rt.erase(p1, 4, "u32")), true);

  const sLin = rt.chunk_slice(0x10000, 3, 0, 4, "u32");
  assert.equal(rt.addr({ buf: sLin.buf, off: 0 }, 0), 0x10000);
  assert.equal(rt.ptr_eq({ buf: sLin.buf, off: 0 }, 0x10000), true);

  // P1-5b: byte offset past width=0 chunk_slice on multi-byte origin moves by bytes, not elements
  const a3 = [10, 20, 30];
  const csMid = rt.chunk_slice({ buf: a3, off: 1 }, 2, 0, 4, "u32");
  const csPlus2 = rt.offset({ buf: csMid.buf, off: 0 }, 2, 1);
  const a3BytePlus6 = rt.offset(rt.scale({ buf: a3, off: 1 }, 4, "u32"), 2, 1);
  assert.equal(rt.ptr_eq(csPlus2, a3BytePlus6), true);
  assert.equal(rt.ptr_eq(csPlus2, { buf: a3, off: 3 }), false);

  // P1-7b (-Copt-level=3): ByteSlot over a buffer later settled via to_linear keeps ptr_eq/lin_addr
  const b32 = [0x11223344, 0x55667788];
  const bs0 = rt.scale({ buf: b32, off: 0 }, 4, "u32");
  const lin = rt.to_linear({ buf: b32, off: 0 }, 1, "u32");
  const bs1 = rt.offset(bs0, 1, 1);
  assert.equal(rt.lin_addr(bs1), (lin + 1) >>> 0);
  assert.equal(rt.ptr_eq((lin + 1) >>> 0, bs1), true);
  assert.equal(rt.offset_from((lin + 2) >>> 0, bs1, 1), 1);
});
