// Wave 11O Pass 16 unit regressions (P0-1, P1-1, P1-3..P1-9, P2-1):
//   P0-1: stale `_boxes` after `*Box::new(T)` / `*Box::new([T; N])` / `rt.swap(box1, box2)`
//   P1-1: pre-expose `to_linear` on `Box<[S; 2]>`, `Vec<[S; 2]>`, `Box<[[i32; 4]; 2]>`, `Box<Big66WithInner>`
//   P1-3: `makeWrapped` nested `child` `_boxes` registration (`&raw mut (*po).inner.v`)
//   P1-4: `slotOf` / `rt.scale` 1-byte wrapped field shortcut preserving `fo`/`fs`/`fl`
//   P1-5: `toLinear` preserving `fo`/`fs`/`fl` when unwrapping `_is_view`
//   P1-6: `chunk_slice` `width === 0` preserving `kind` and aggregate `leaves`
//   P1-7 & P2-1: `unwrapOrigin` `es` scaling & `ptr_eq` (`_struct_views` + linear, bare `_boxes`, two dangling bufs)
//   P1-8: `unscale` scalar `ByteSlot` to same-size wrapper struct (`leaves`)
//   P1-9: `realloc` on erased promoted `Box<S>` preserving `_range_layout` `leaves`

import assert from "node:assert/strict";
import test from "node:test";

import { loadRuntime } from "./testing.mjs";

const S = [[0, ["x"], "u32"], [4, ["y"], "u32"]];
const S2 = [[0, ["x"], "u64"], [8, ["y"], "u64"]];
const FOUR_WRAP = [[0, ["v"], "u32"]];
const OUTER_W = [[0, ["inner", "v"], "u32"]];
const HOLDER_U8 = [[0, ["head"], "u32"], [4, ["b"], "u8"], [5, ["c"], "u8"]];
const BH = [[0, ["head"], "u64"], [8, ["x"], "u64"], [16, ["y"], "u64"]];

test("Pass 16 P0-1: stale _boxes after *Box::new(T), *Box::new([T; 2]), and rt.swap(box1, box2)", () => {
  const rt = loadRuntime();
  // Unboxed struct from Box::new(NonCopyS)
  const b1 = rt.box_new({ x: 10, y: 20 });
  const movedS = b1.buf[0];
  rt.dealloc(b1, 8, 4);
  const ps = rt.to_linear({ buf: movedS, off: "x", fo: 0, fs: 8, fl: S }, 4, "u32");
  rt.DV.setUint32(ps + 4, 777, true);
  assert.equal(movedS.y, 777);
  const boxedS = rt.box(movedS);
  assert.equal(boxedS.buf[boxedS.off].x, 10);
  assert.equal(boxedS.buf[boxedS.off].y, 777);

  // Unboxed array from Box::new([NonCopyS; 2])
  const b2 = rt.box_new([{ x: 1, y: 2 }, { x: 3, y: 4 }]);
  const movedArr = b2.buf[0];
  rt.dealloc(b2, 16, 4);
  const e1 = rt._pin(movedArr, 1, undefined, 8, S);
  const pa = rt.to_linear({ buf: e1, off: "x", fo: 0, fs: 8, fl: S }, 4, "u32");
  rt.DV.setUint32(pa + 4, 888, true);
  assert.equal(movedArr[1].y, 888);

  // rt.swap(box_new(s1), box_new(s2)) refreshes _boxes on both swapped objects
  const bx = rt.box_new({ x: 11, y: 22 });
  const by = rt.box_new({ x: 33, y: 44 });
  rt.swap(bx, by, rt.shallow_copy);
  assert.equal(bx.buf[0].x, 33);
  assert.equal(by.buf[0].x, 11);
  assert.equal(rt.ptr_eq(rt.box(bx.buf[0]), bx), true);
  assert.equal(rt.ptr_eq(rt.box(by.buf[0]), by), true);
  rt.dealloc(bx, 8, 4);
  rt.dealloc(by, 8, 4);
});

test("Pass 16 P1-1: pre-expose to_linear on Box<[S; 2]>, Vec<[S; 2]>, Box<[[i32; 4]; 2]>, Box<Big66WithInner>", () => {
  const rt = loadRuntime();
  // Box<[S; 2]>
  const bsArr = rt.box_new([{ x: 1, y: 2 }, { x: 3, y: 4 }]);
  const bs1 = rt._pin(bsArr.buf[0], 1, undefined, 8, S);
  const pbs1 = rt.to_linear({ buf: bs1, off: "x", fo: 0, fs: 8, fl: S }, 4, "u32");
  const bsAddr = rt.expose(bsArr, 16);
  const pbs0 = rt.lin_from_addr(bsAddr, 4);
  assert.equal(rt.addr(pbs1, 4), bsAddr + 8);
  assert.equal(pbs1, (pbs0 + 8) >>> 0);
  rt.DV.setUint32(pbs0 + 4, 99, true);
  assert.equal(bsArr.buf[0][0].y, 99);
  rt.dealloc(bsArr, 16, 4);
  assert.equal(rt.lin_is_live(pbs0), false);

  // Vec<[S; 2]>
  const v = rt.vec_alloc(2);
  v.buf[0] = [{ x: 10, y: 20 }, { x: 30, y: 40 }];
  v.buf[1] = [{ x: 50, y: 60 }, { x: 70, y: 80 }];
  const v1 = rt._pin(v.buf, 1, undefined, 16);
  const v10 = rt._pin(v1, 0, undefined, 8, S);
  const pv10 = rt.to_linear({ buf: v10, off: "x", fo: 0, fs: 8, fl: S }, 4, "u32");
  const vAddr = rt.expose(v, 16);
  const pv0 = rt.lin_from_addr(vAddr, 4);
  assert.equal(rt.addr(pv10, 4), vAddr + 16);
  assert.equal(pv10, (pv0 + 16) >>> 0);
  rt.DV.setUint32(pv0 + 12, 444, true);
  assert.equal(v.buf[0][1].y, 444);
  rt.vec_dealloc(v, 2, 16, 4);
  assert.equal(rt.lin_is_live(pv0), false);

  // Box<[[i32; 4]; 2]>
  const b2d = rt.box_new([[1, 2, 3, 4], [5, 6, 7, 8]]);
  const row1 = rt._pin(b2d.buf[0], 1, undefined, 16);
  const prow1 = rt.to_linear({ buf: row1, off: 0 }, 4, "i32");
  const b2dAddr = rt.expose(b2d, 32);
  const pb2d = rt.lin_from_addr(b2dAddr, 4);
  assert.equal(rt.addr(prow1, 4), b2dAddr + 16);
  assert.equal(prow1, (pb2d + 16) >>> 0);
  rt.DV.setInt32(pb2d + 4, 222, true);
  assert.equal(b2d.buf[0][0][1], 222);
  rt.dealloc(b2d, 32, 4);
  assert.equal(rt.lin_is_live(pb2d), false);

  // Box<Big66WithInner> (>64 leaves, no outer fl, inner S has leaves)
  const bbi = rt.box_new({ pad: 0, inner: { x: 10, y: 20 } });
  const innerPin = rt._pin(bbi.buf[0], "inner", 264, 272);
  const pbi = rt.to_linear({ buf: innerPin, off: "x", fo: 0, fs: 8, fl: S }, 4, "u32");
  rt.DV.setUint32(pbi + 4, 654, true);
  assert.equal(bbi.buf[0].inner.y, 654);
  const bbiAddr = rt.expose(bbi, 272);
  assert.equal(rt.addr(pbi, 4), bbiAddr + 264);
  assert.equal(rt.lin_from_addr(bbiAddr + 264, 4), pbi);
  rt.dealloc(bbi, 272, 4);
  assert.equal(rt.lin_is_live(pbi), false);
});

test("Pass 16 P1-3..P1-9 & P2-1: nested wrap _boxes, slotOf fo, view toLinear, chunk_slice, ptr_eq, unscale, erased realloc", () => {
  const rt = loadRuntime();
  // P1-3: makeWrapped nested child _boxes (`&raw mut (*po).inner.v`)
  const h = { head: 1, x: 0x11223344, y: 0x55667788 };
  const px = { buf: h, off: "x", fo: 4, fs: 12 };
  const po = rt.wrap(px, ["inner", "v"], undefined, "u32");
  const innerObj = po.buf[po.off].inner;
  const pInnerV = { buf: innerObj, off: "v", fo: 0, fs: 4 };
  assert.equal(rt.addr(pInnerV, 4), rt.addr(px, 4));
  assert.equal(rt.ptr_eq(pInnerV, px), true);

  // P1-4: 1-byte wrapped struct field shortcut preserves fo/fs/fl
  const hu = { head: 1, b: 77, c: 88 };
  const pb = { buf: hu, off: "b", fo: 4, fs: 8, fl: HOLDER_U8 };
  const pbBack = rt.scale(rt.wrap(pb, ["v"], undefined, "u8"), 1, undefined, "u8");
  assert.equal(rt.addr(pbBack, 1), rt.addr(pb, 1));
  assert.equal(rt.addr(pbBack, 1), rt.addr(rt.box(hu), 8) + 4);

  // P1-5: toLinear unwrapping ByteSlot / wrap over struct field preserves fo/fs/fl
  const bh = rt.box_new({ head: 1n, x: 10n, y: 20n });
  const bhx = { buf: bh.buf[0], off: "x", fo: 8, fs: 24, fl: BH };
  const bhLin = rt.to_linear(rt.scale(bhx, 8, "u64"), 8);
  rt.DV.setBigUint64(bhLin + 8, 777n, true);
  assert.equal(bh.buf[0].y, 777n);
  rt.dealloc(bh, 24, 8);
  assert.equal(rt.lin_is_live(bhLin), false);

  // P1-6 & P2-1: chunk_slice width=0 preserves kind + leaves, unwrapOrigin uses p.es
  const a32 = [0x11223344, 0x55667788, 0x99aabbcc];
  const cs = rt.chunk_slice({ buf: a32, off: 1 }, 2, 0, 4, "u32");
  const csAddr = rt.expose({ buf: cs.buf, off: 0 }, 0);
  const bRead = rt.from_addr(csAddr, 1, "u8");
  assert.equal(bRead.buf[bRead.off], 0x88);
  const erasedShift = rt.erase({ buf: cs.buf, off: 1 }, 4);
  assert.equal(rt.ptr_eq(erasedShift, { buf: a32, off: 2 }), true);
  assert.equal(rt.ptr_eq(erasedShift, rt.offset(rt.scale({ buf: a32, off: 1 }, 4, "u32"), 1, 1)), false);

  const sArr = [{ x: 11, y: 22 }, { x: 33, y: 44 }];
  const csS = rt.chunk_slice({ buf: sArr, off: 1 }, 2, 0, 8, undefined, S);
  const csSAddr = rt.expose({ buf: csS.buf, off: 0 }, 0);
  const sRead = rt.from_addr(csSAddr, 4, "u32");
  assert.equal(sRead.buf[sRead.off], 33);
  const sByte = rt.from_addr(csSAddr + 4, 1, "u8");
  assert.equal(sByte.buf[sByte.off], 44);

  // P1-7(a,b,c): ptr_eq (_struct_views vs linear, bare _boxes, two distinct dangling bufs)
  const wArr = [0x11223344];
  const wp = rt.wrap({ buf: wArr, off: 0 }, ["v"], undefined, "u32");
  const wLin = rt.to_linear({ buf: wArr, off: 0 }, 4, "u32");
  assert.equal(rt.ptr_eq(wp.buf[0], wLin), true);
  assert.equal(rt.ptr_eq(rt.chunk_slice(4, 3, 0, 4, "u32"), rt._dangling(4)), true);
  assert.equal(rt.ptr_eq(rt.chunk_slice(4, 3, 0, 4, "u32"), rt._dangling(1)), false);

  // P1-8: unscale scalar ByteSlot to same-size wrapper struct
  const scalarBox = rt.box(0x11223344);
  const bsScalar = rt.scale(scalarBox, 4, "u32");
  const uw = rt.unscale(bsScalar, 4, () => ({ v: 0 }), undefined, FOUR_WRAP);
  assert.equal(uw.buf[uw.off].v, 0x11223344);
  uw.buf[uw.off].v = 0x55667788;
  assert.equal(scalarBox.buf[0], 0x55667788);
  const uo = rt.unscale(bsScalar, 4, () => ({ inner: { v: 0 } }), undefined, OUTER_W);
  assert.equal(uo.buf[uo.off].inner.v, 0x55667788);

  // P1-9: realloc on erased promoted Box<S> preserves _range_layout leaves
  const bProm = rt.box_new({ x: 11, y: 22 });
  const bPromAddr = rt.expose(bProm, 8, undefined, S);
  const bPromLin = rt.lin_from_addr(bPromAddr, 4);
  const erasedU8 = rt.scale(rt.erase(bProm, 8), 8);
  const grown = rt.realloc(erasedU8, 8, 4, 16);
  assert.equal(typeof grown, "object");
  assert.equal(rt.lin_is_live(bPromLin), false);
  const grownS = rt.unscale(grown, 8, () => ({ x: 0, y: 0 }), undefined, S);
  assert.equal(grownS.buf[grownS.off].x, 11);
  assert.equal(grownS.buf[grownS.off].y, 22);
  rt.dealloc(grown, 16, 4);
});
