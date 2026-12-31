// Wave 11O Pass 12 runtime regressions:
//   P1-1: dropLinAliases two-phase vacate without mid-loop splice crash
//   P1-3 & P1-6: lin_alloc_guarded leading+trailing gaps + exact live size for lin_realloc(8 -> 9)
//   P1-4 & P1-5: promoted Box/alloc aggregate realloc & copy, and Box(i8/bool) recast proxy realloc
//   P1-7: to_linear / block.linear reuse registering linAliases
//   P1-8: lazy materialization on linear-written spare Vec<S> slots
//   P1-9: offset_from, ptr_eq, ptr_cmp across two separately promoted sub-ranges of one struct
//   P1-10: enum variant switch after payload promotion & _has_bound_descendant swap/own/shallow_copy
//   P1-11: alloc_zeroed + recast(bool) + wrap(OneByteBool)
//   P2-1 & P2-2: freePromotedRange freeing subBufs/others alongside range.linear and interior allocBase
import assert from "node:assert/strict";
import test from "node:test";

import { loadRuntime } from "./testing.mjs";

const S = [[0, ["x"], "u32"], [4, ["y"], "u32"]];
const WRAP_ENUM = [[0, ["a"], "i32", 4], [16, ["e"], "", 24]];

test("Pass 12 P1-1, P2-1 & P2-2: dropLinAliases interleaved ranges and freePromotedRange without leaks", () => {
  const rt = loadRuntime();
  // P1-1: promote b1.e._0 (R1), promote b2 (R2), promote b1 (R1.linear), then dealloc b1
  const b1 = rt.box_new({ a: [1, 2, 3, 4], e: { TAG: "One", _0: 0x00000002_00000001n, _1: 9 } });
  const b1Addr = rt.expose(b1, 40, undefined, WRAP_ENUM);
  const e1Pin = rt._pin(b1.buf[0], "e", 16, 40, WRAP_ENUM);
  const e1Addr = rt.expose({ buf: e1Pin, off: "_0", fo: 8, fs: 24, fl: [[0, [], "", 24]] }, 8, "u64");
  const e1Lin = rt.lin_from_addr(e1Addr, 4);

  const b2 = rt.box_new({ x: 10, y: 20 });
  const b2Addr = rt.expose(b2, 8, undefined, S);
  const b2Lin = rt.lin_from_addr(b2Addr, 4);

  const b1Lin = rt.lin_from_addr(b1Addr, 4);
  assert.equal(rt.lin_is_live(e1Lin), true);
  assert.equal(rt.lin_is_live(b1Lin), true);
  assert.equal(rt.lin_is_live(b2Lin), true);

  // Must NOT crash in dropLinAliases AND must free BOTH b1Lin AND e1Lin (P2-1), leaving b2Lin live!
  rt.dealloc(b1, 40, 8);
  assert.equal(rt.lin_is_live(b1Lin), false);
  assert.equal(rt.lin_is_live(e1Lin), false);
  assert.equal(rt.lin_is_live(b2Lin), true);
  assert.equal(rt.addr(b2Lin, 4), b2Addr);
  rt.dealloc(b2, 8, 4);
  assert.equal(rt.lin_is_live(b2Lin), false);

  // P2-2: promoteOthers interior entry with of.at > 0 frees allocBase cleanly
  const holder = rt.box_new({ big: 0 });
  const innerArr = [{ x: 1, y: 2 }, { x: 3, y: 4 }];
  rt.expose(holder, 64);
  const range = rt._addrs.get(holder.buf);
  range.others = [{
    at: 8, size: 8, p: { buf: innerArr, off: 1 }, kind: undefined, leaves: S,
    of: { buf: innerArr, key: undefined, kind: undefined, size: 8, leaves: S, at: 8 },
    linear: undefined,
  }];
  const intLin = rt.lin_from_addr(range.base + 8, 4);
  const allocBase = (intLin - 8) >>> 0;
  assert.equal(rt.lin_is_live(allocBase), true);
  rt.dealloc(holder, 64, 8);
  assert.equal(rt.lin_is_live(allocBase), false);
});

test("Pass 12 P1-3, P1-6 & P1-7: leading+trailing guards, exact lin_realloc(8->9), and to_linear alias sync", () => {
  const rt = loadRuntime();
  // P1-3: Vec<Pair> end must not collide with next promoted allocation's linBase
  const vLin = rt.lin_alloc(16, 4);
  const vEnd = (vLin + 16) >>> 0;
  const s = { x: 1, y: 2 };
  const sAddr = rt.expose(rt.box(s), 8, undefined, S);
  const sLin = rt.lin_from_addr(sAddr, 4);
  assert.notEqual(sLin, vEnd);
  assert.equal(rt.addr(vEnd, 4), vEnd);
  assert.equal(rt.addr(vEnd, 4) - rt.addr(vLin, 4), 16);
  rt.lin_dealloc(vLin, 16, 4);

  // P1-6: realloc(lin1, 8, 4, 9) must see held=8 !== 9 and drop stale linAliases
  const p = rt.alloc(8, 4);
  const p32 = rt.unscale(p, 4, () => 0, "u32");
  p32.buf[0] = 0x11223344; p32.buf[1] = 0x55667788;
  const a1 = rt.expose(p32, 4, "u32");
  const lin1 = rt.lin_from_addr(a1, 4);
  const g9 = rt.lin_realloc(lin1, 8, 4, 9);
  assert.equal(rt.addr(g9 + 8, 1) - rt.addr(g9, 1), 8);
  rt.lin_dealloc(g9, 9, 4);

  // P1-7: direct to_linear between expose and lin_from_addr must record linAlias
  const a4 = [10, 20, 30, 40];
  const a4Addr = rt.expose({ buf: a4, off: 0 }, 4, "i32");
  const pDirect = rt.to_linear({ buf: a4, off: 0 }, 4, "i32");
  const pFromAddr = rt.lin_from_addr(a4Addr, 4);
  assert.equal(pDirect, pFromAddr);
  assert.equal(rt.addr(pDirect, 4), a4Addr);
  assert.equal(rt.addr(pFromAddr, 4), a4Addr);
  assert.equal(rt.addr(pDirect + 16, 4) - rt.addr(pDirect, 4), 16);
});

test("Pass 12 P1-4, P1-5 & P1-11: promoted aggregate Box/alloc realloc+copy, Box(i8/bool) recast realloc, alloc_zeroed OneByteBool", () => {
  const rt = loadRuntime();
  // P1-4a: promoted Box::new(S) -> realloc -> unscale(*mut S)
  const boxS = rt.box_new({ x: 1, y: 2 });
  const boxSAddr = rt.expose(boxS, 8, undefined, S);
  const boxLin = rt.lin_from_addr(boxSAddr, 4);
  rt.DV.setUint32(boxLin, 111, true);
  const gBox = rt.realloc(rt.scale(boxS, 8, undefined, undefined, S), 8, 4, 16);
  const sp = rt.unscale(gBox, 8, () => ({ x: 0, y: 0 }), undefined, S);
  assert.equal(sp.buf[0].x, 111);
  assert.equal(sp.buf[0].y, 2);
  rt.dealloc(gBox, 16, 4);

  // P1-4b: promoted alloc(16, 4) as *mut S -> ptr::copy & (raw as *mut u8) as *mut S
  const raw = rt.alloc(16, 4);
  const sPtr = rt.unscale(raw, 8, () => ({ x: 0, y: 0 }), undefined, S);
  sPtr.buf[0] = { x: 11, y: 22 };
  const sAddr = rt.expose(sPtr, 8, undefined, S);
  const sLin = rt.lin_from_addr(sAddr, 4);
  rt.DV.setUint32(sLin + 4, 222, true);
  const dst = rt.box({ x: 0, y: 0 });
  rt.copy(dst, sPtr, 1, rt.shallow_copy, 8);
  assert.deepEqual(dst.buf[0], { x: 11, y: 222 });
  const back = rt.unscale(rt.scale(sPtr, 8, undefined, undefined, S), 8, () => ({ x: 0, y: 0 }), undefined, S);
  assert.equal(back.buf[0].x, 11);
  assert.equal(back.buf[0].y, 222);
  rt.dealloc(sPtr, 16, 4);

  // P1-5: Box::new(i8 / bool) recast to *mut u8 proxy -> realloc keeps kind
  const bI8 = rt.box_new(-17);
  const bI8AsU8 = rt.recast(bI8, "i8", "u8");
  const gI8 = rt.realloc(bI8AsU8, 1, 1, 8);
  assert.equal(gI8.buf[gI8.off], 239);
  rt.dealloc(gI8, 8, 1);

  const bBool = rt.box_new(true);
  const bBoolAsU8 = rt.recast(bBool, "bool", "u8");
  const gBool = rt.realloc(bBoolAsU8, 1, 1, 8);
  assert.equal(gBool.buf[gBool.off], 1);
  rt.dealloc(gBool, 8, 1);

  // P1-11: alloc_zeroed -> recast("u8", "bool") -> wrap(["v"], mk) wraps boolean elements
  const z4 = rt.alloc_zeroed(4, 1);
  const zBool = rt.recast(z4, "u8", "bool", () => false);
  const zWrap = rt.wrap(zBool, ["v"], () => ({ v: false }));
  assert.equal(zWrap.buf[zWrap.off].v, false);
  zWrap.buf[zWrap.off].v = true;
  assert.equal(zWrap.buf[zWrap.off].v, true);
  rt.dealloc(z4, 4, 1);
});

test("Pass 12 P1-8, P1-9 & P1-10: lazy Vec<S> linear spare slot, sub-range offset_from/ptr_eq/cmp, enum switch & bound descendants", () => {
  const rt = loadRuntime();
  // P1-8: linear write into spare Vec<S> slot lazily materializes live bound struct on read
  const v = rt.vec_alloc(4);
  v.buf[0] = { x: 1, y: 2 };
  const vAddr = rt.expose(v, 8, undefined, S);
  const vLin = rt.lin_from_addr(vAddr, 4);
  rt.DV.setUint32(vLin + 8, 77, true);
  rt.DV.setUint32(vLin + 12, 88, true);
  assert.equal(v.buf[1].x, 77);
  assert.equal(v.buf[1].y, 88);
  rt.DV.setUint32(vLin + 8, 777, true);
  assert.equal(v.buf[1].x, 777);
  rt.vec_dealloc(v, 4, 8, 4);

  // P1-9: offset_from, ptr_eq, ptr_cmp across separately promoted sub-ranges of one struct
  const we = { a: [1, 2, 3, 4], e: { TAG: "One", _0: 0x00000002_00000001n, _1: 9 } };
  const weAddr = rt.expose(rt.box(we), 40, undefined, WRAP_ENUM);
  const pm = rt.lin_from_addr(weAddr, 4);
  const ePin = rt._pin(we, "e", 16, 40, WRAP_ENUM);
  const e0Addr = rt.expose({ buf: ePin, off: "_0", fo: 8, fs: 24, fl: [[0, [], "", 24]] }, 8, "u64");
  const pe = rt.lin_from_addr(e0Addr, 4);
  assert.equal(rt.offset_from(rt.lin_slot(pe, "u8"), rt.lin_slot(pm, "u8"), 1), 24);
  assert.equal(rt.ptr_eq(rt.lin_slot(pe, "u8"), rt.lin_slot(pm + 24, "u8")), true);
  assert.equal(rt.ptr_cmp(rt.lin_slot(pe, "u8"), rt.lin_slot(pm + 24, "u8"), 1), 0);

  // P1-10a: switching enum variant after payload promotion does not throw BigInt TypeError
  rt.overwrite(we.e, { TAG: "Two", _0: 42 });
  assert.deepEqual(we.e, { TAG: "Two", _0: 42 });

  // P1-10c: swap on unpromoted outer structs containing a promoted bound child detaches cleanly
  const big1 = { tag: 1, mid: { x: 11, y: 12 } };
  const big2 = { tag: 2, mid: { x: 91, y: 92 } };
  const mPin = rt._pin(big1, "mid", 4, 12);
  const mAddr = rt.expose(rt.box(mPin), 8, undefined, S);
  const mLin = rt.lin_from_addr(mAddr, 4);
  rt.swap(rt.box(big1), rt.box(big2), rt.shallow_copy);
  assert.deepEqual([big1.tag, big1.mid.x, big1.mid.y], [2, 91, 92]);
  assert.deepEqual([big2.tag, big2.mid.x, big2.mid.y], [1, 11, 12]);
  rt.DV.setUint32(mLin, 555, true);
  assert.equal(big1.mid.x, 555);
  assert.equal(big2.mid.x, 11);
});
