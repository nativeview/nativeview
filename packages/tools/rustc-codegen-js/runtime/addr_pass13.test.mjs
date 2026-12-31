// Wave 11O Pass 13 runtime regressions:
//   P1-1: enum variant switch invalidating & freeing stale range.others linear entries
//   P1-2: materializeElem creating [] (not {}) for Vec<[T; N]> root-level array leaves
//   P1-3: moveIn / direct toLinear marking bound ancestors & binding embedded array homes
//   P1-5: pointer.js isLinView recognizing linear_views.js Proxy views (bool, u128, unaligned)
//   P1-6: rt.wrap multi-element indexing + recast(alloc_zeroed, "u8", "bool") keeping u8 backing
//   P1-7: toLinear on exposed embedded array / struct field + promoteOthers existing>=0 linAlias
//   P1-8: promoteOthers registering full promoted byte span for *const u8 ByteSlot exposes
//   P1-10: realloc / vec_realloc detaching & freeing range.others / range.subBufs past range.size
//   P2-1: addrs.js existingRoot fallback recording linAlias when attaching block.linear
import assert from "node:assert/strict";
import test from "node:test";

import { loadRuntime } from "./testing.mjs";

const S = [[0, ["x"], "u32"], [4, ["y"], "u32"]];
const WRAP2 = [[0, ["pad"], "u64"], [8, ["a"], "i32", 4], [24, ["tail"], "u32"]];
const WRAP_ENUM = [[0, ["a"], "i32", 4], [16, ["e"], "", 24]];
const ARR_U32_2 = [[0, [], "u32", 2]];

test("Pass 13 P1-1: enum variant switch invalidates and frees stale range.others linear entries", () => {
  const rt = loadRuntime();
  // Case A: overwrite (*(&mut w.e) = Two(42, 43)) frees old One linear and promotes live Two
  const w = { a: [1, 2, 3, 4], e: { TAG: "One", _0: 1n, _1: 9 } };
  rt.expose(rt.box(w), 40, undefined, WRAP_ENUM);
  const ePin1 = rt._pin(w, "e", 16, 40, WRAP_ENUM);
  const a1 = rt.expose({ buf: ePin1, off: "_0", fo: 8, fs: 24, fl: [[0, [], "", 24]] }, 8, "u64");
  const l1 = rt.lin_from_addr(a1, 4);
  rt.DV.setBigUint64(l1, 101n, true);
  assert.equal(w.e._0, 101n);
  rt.overwrite(w.e, { TAG: "Two", _0: 42, _1: 43 });
  assert.equal(rt.lin_is_live(l1), false, "overwrite variant switch must free old linear payload");
  const ePin2 = rt._pin(w, "e", 16, 40, WRAP_ENUM);
  const a2 = rt.expose({ buf: ePin2, off: "_0", fo: 4, fs: 24, fl: [[0, [], "", 24]] }, 4, "u32");
  const l2 = rt.lin_from_addr(a2, 4);
  assert.equal(rt.DV.getUint32(l2, true), 42);
  rt.DV.setUint32(l2, 200, true);
  assert.equal(w.e._0, 200);

  // Case B: direct property replacement (w.e = Two(55, 56)) prunes & frees stale entry before re-alloc
  w.e = { TAG: "Two", _0: 55, _1: 56 };
  const ePin3 = rt._pin(w, "e", 16, 40, WRAP_ENUM);
  const a3 = rt.expose({ buf: ePin3, off: "_0", fo: 4, fs: 24, fl: [[0, [], "", 24]] }, 4, "u32");
  assert.equal(rt.lin_is_live(l2), false, "direct enum replace must free superseded linear payload");
  const l3 = rt.lin_from_addr(a3, 4);
  assert.equal(rt.DV.getUint32(l3, true), 55);
  rt.DV.setUint32(l3, 333, true);
  assert.equal(w.e._0, 333);

  // Case C: One -> Two -> One(777, 8) re-reads live 777
  w.e = { TAG: "One", _0: 777n, _1: 8 };
  const ePin4 = rt._pin(w, "e", 16, 40, WRAP_ENUM);
  const a4 = rt.expose({ buf: ePin4, off: "_0", fo: 8, fs: 24, fl: [[0, [], "", 24]] }, 8, "u64");
  assert.equal(rt.lin_is_live(l3), false);
  const l4 = rt.lin_from_addr(a4, 4);
  assert.equal(rt.DV.getBigUint64(l4, true), 777n);

  // Case D: Option<S> Some -> swap None -> Some(newS)
  const o1 = { TAG: "Some", _0: { x: 11, y: 12 } };
  rt.expose(rt.box(o1), 12);
  const s1Pin = rt._pin(o1, "_0", 4, 12);
  const s1Addr = rt.expose(rt.box(s1Pin), 8, undefined, S);
  const s1Lin = rt.lin_from_addr(s1Addr, 4);
  rt.DV.setUint32(s1Lin, 111, true);
  rt.overwrite(o1, { TAG: "None" });
  assert.equal(rt.lin_is_live(s1Lin), false);
  rt.overwrite(o1, { TAG: "Some", _0: { x: 77, y: 78 } });
  const s2Pin = rt._pin(o1, "_0", 4, 12);
  const s2Addr = rt.expose(rt.box(s2Pin), 8, undefined, S);
  const s2Lin = rt.lin_from_addr(s2Addr, 4);
  assert.equal(rt.DV.getUint32(s2Lin, true), 77);
  rt.DV.setUint32(s2Lin, 88, true);
  assert.equal(o1._0.x, 88);
});

test("Pass 13 P1-2, P1-3 & P1-5: Vec<[u32; 2]> spare slot, direct toLinear swap, linear_views Proxy ops", () => {
  const rt = loadRuntime();
  // P1-2: materializeElem creates [] (Array.isArray === true, length === 2) for Vec<[u32; 2]>
  const va = rt.vec_alloc(4);
  va.buf[0] = [1, 2];
  const vaAddr = rt.expose(va, 8, undefined, ARR_U32_2);
  const vap = rt.lin_from_addr(vaAddr, 4);
  rt.DV.setUint32(vap + 8, 77, true);
  rt.DV.setUint32(vap + 12, 88, true);
  const elem1 = va.buf[1];
  assert.equal(Array.isArray(elem1), true);
  assert.equal(elem1.length, 2);
  assert.deepEqual([elem1[0], elem1[1]], [77, 88]);
  rt.DV.setUint32(vap + 8, 777, true);
  elem1[1] = 888;
  assert.equal(va.buf[1][0], 777);
  assert.equal(rt.DV.getUint32(vap + 12, true), 888);
  rt.vec_dealloc(va, 4, 8, 4);

  // P1-3: direct toLinear on embedded array marks ancestors & binds container for swap
  const w1 = { tag: 1, arr: [10, 20, 30, 40] };
  const w2 = { tag: 2, arr: [90, 91, 92, 93] };
  const arrPin = rt._pin(w1, "arr", 4, 20);
  const pa1 = rt.to_linear({ buf: arrPin, off: 0 }, 4, "i32");
  rt.swap(rt.box(w1), rt.box(w2), rt.shallow_copy);
  assert.deepEqual([...w1.arr], [90, 91, 92, 93]);
  assert.deepEqual([...w2.arr], [10, 20, 30, 40]);
  rt.DV.setInt32(pa1, 555, true);
  assert.equal(w1.arr[0], 555);
  assert.equal(w2.arr[0], 10);

  // P1-5: pointer.js recognizes linear_views Proxy views (bool, u128, unaligned u32)
  const we = { a: [1, 2, 3, 4], e: { TAG: "One", _0: 1n, _1: 9 } };
  const weAddr = rt.expose(rt.box(we), 40, undefined, WRAP_ENUM);
  const pm = rt.lin_from_addr(weAddr, 4);
  const ePin = rt._pin(we, "e", 16, 40, WRAP_ENUM);
  const e0Addr = rt.expose({ buf: ePin, off: "_0", fo: 8, fs: 24, fl: [[0, [], "", 24]] }, 8, "u64");
  const pe = rt.lin_from_addr(e0Addr, 4);
  const peBool = rt.lin_slot(pe, "bool");
  const pmBool = rt.lin_slot(pm, "bool");
  assert.equal(rt.offset_from(peBool, pmBool, 1), 24);
  assert.equal(rt.ptr_eq(peBool, rt.lin_slot(pm + 24, "bool")), true);
  assert.equal(rt.ptr_cmp(peBool, pmBool, 1), 1);
  const peUn = rt.lin_slot(pe + 1, "u32");
  const pmUn = rt.lin_slot(pm + 1, "u32");
  assert.equal(rt.offset_from(peUn, pmUn, 4), 6);
  assert.equal(rt.ptr_eq(peUn, rt.lin_slot(pm + 25, "u32")), true);
  assert.equal(rt.ptr_cmp(peUn, pmUn, 4), 1);
});

test("Pass 13 P1-6: alloc_zeroed OneByteBool multi-element indexing without leaking JS boolean to raw u8", () => {
  const rt = loadRuntime();
  const raw = rt.alloc_zeroed(4, 1);
  const pb = rt.wrap(rt.recast(raw, "u8", "bool", () => false), ["v"], () => ({ v: false }));
  const pb1 = rt.offset(pb, 1, 1);
  const pb2 = rt.offset(pb, 2, 1);
  assert.deepEqual([pb.buf[pb.off].v, pb1.buf[pb1.off].v, pb2.buf[pb2.off].v], [false, false, false]);
  pb.buf[pb.off].v = true;
  pb1.buf[pb1.off].v = true;
  assert.deepEqual([pb.buf[pb.off].v, pb1.buf[pb1.off].v, pb2.buf[pb2.off].v], [true, true, false]);
  assert.equal(typeof raw.buf[0], "number");
  assert.deepEqual([raw.buf[0], raw.buf[1], raw.buf[2]], [1, 1, 0]);
  rt.dealloc(raw, 4, 1);
});

test("Pass 13 P1-7, P1-8, P1-10 & P2-1: coherent toLinear, ByteSlot span, realloc sub-range frees, existingRoot alias", () => {
  const rt = loadRuntime();
  // P1-7a: exposed Box<Wrap2> -> direct to_linear(w.a) -> lin_from_addr(w_addr) shares ONE linear block & frees on drop
  const bw = rt.box_new({ pad: 1n, a: [10, 20, 30, 40], tail: 99 });
  const wAddr = rt.expose(bw, 28, undefined, WRAP2);
  const waPin = rt._pin(bw.buf[0], "a", 8, 28, WRAP2);
  const pDirect = rt.to_linear({ buf: waPin, off: 0 }, 4, "i32");
  const pFromAddr = rt.lin_from_addr(wAddr, 4);
  assert.equal(pDirect, (pFromAddr + 8) >>> 0);
  assert.equal(rt.addr(pDirect, 4), wAddr + 8);
  rt.DV.setInt32(pDirect, 777, true);
  assert.equal(bw.buf[0].a[0], 777);
  assert.equal(rt.DV.getInt32(pFromAddr + 8, true), 777);
  rt.dealloc(bw, 28, 8);
  assert.equal(rt.lin_is_live(pFromAddr), false);
  assert.equal(rt.lin_is_live(pDirect), false);

  // P1-7b: exposed struct -> direct to_linear(&raw mut s.x) -> lin_from_addr(s_addr) shares ONE block
  const s = { x: 11, y: 22 };
  const sAddr = rt.expose(rt.box(s), 8, undefined, S);
  const pxDirect = rt.to_linear({ buf: s, off: "x", fo: 0, fs: 8, fl: S }, 4, "u32");
  assert.equal(rt.addr(pxDirect, 4), sAddr);
  const ps = rt.lin_from_addr(sAddr, 4);
  assert.equal(pxDirect, ps);
  rt.DV.setUint32(pxDirect, 888, true);
  assert.equal(s.x, 888);
  assert.equal(rt.DV.getUint32(ps, true), 888);

  // P1-7c: promoteOthers hitting existing >= 0 still records linAlias
  const we = { a: [1, 2, 3, 4], e: { TAG: "One", _0: 5n, _1: 6 } };
  rt.expose(rt.box(we), 40, undefined, WRAP_ENUM);
  const ePin = rt._pin(we, "e", 16, 40, WRAP_ENUM);
  const xLin = rt._move_field(ePin, "_0", rt.lin_alloc_guarded(8, 8), "u64");
  const e0Addr = rt.expose({ buf: ePin, off: "_0", fo: 8, fs: 24, fl: [[0, [], "", 24]] }, 8, "u64");
  const got = rt.lin_from_addr(e0Addr, 8);
  assert.equal(got, xLin);
  assert.equal(rt.addr(xLin, 8), e0Addr);

  // P1-8: *const u8 ByteSlot expose in promoteOthers registers full promoted byte span (40B, not 1B)
  const big = { mid: { a: [1, 2, 3, 4], e: { TAG: "One", _0: 9n, _1: 10 } } };
  const midPin = rt._pin(big, "mid", 264, 304);
  const midU8 = rt.scale({ buf: big, off: "mid", fo: 264, fs: 304 }, 40, undefined, undefined, WRAP_ENUM);
  const midAddr = rt.expose(midU8, 1, "u8");
  const pm = rt.lin_from_addr(midAddr, 4);
  const ePin8 = rt._pin(midPin, "e", 16, 40, WRAP_ENUM);
  const xAddr8 = rt.expose({ buf: ePin8, off: "_0", fo: 8, fs: 24, fl: [[0, [], "", 24]] }, 8, "u64");
  const px8 = rt.lin_from_addr(xAddr8, 4);
  assert.equal(rt.ptr_eq(rt.lin_slot(px8, "u8"), rt.lin_slot(pm + 24, "u8")), true);

  // P1-10: vec_realloc & Box realloc growing past range.size (256B) free range.others without leaking
  const vw = rt.vec_alloc(2);
  vw.buf[0] = { a: [1, 2, 3, 4], e: { TAG: "One", _0: 42n, _1: 7 } };
  rt.expose(vw, 40, undefined, WRAP_ENUM);
  const vwElem = rt._pin(vw.buf, 0, undefined, 40, WRAP_ENUM);
  const vePin = rt._pin(vwElem, "e", 16, 40, WRAP_ENUM);
  const veAddr = rt.expose({ buf: vePin, off: "_0", fo: 8, fs: 24, fl: [[0, [], "", 24]] }, 8, "u64");
  const veLin = rt.lin_from_addr(veAddr, 8);
  assert.equal(rt.lin_is_live(veLin), true);
  const vwGrown = rt.vec_realloc(vw, 2, 8, 40, 8, undefined);
  assert.equal(vwGrown.buf[0].e._0, 42n);
  rt.vec_dealloc(vwGrown, 8, 40, 8);
  assert.equal(rt.lin_is_live(veLin), false);

  const bw10 = rt.box_new({ a: [5, 6, 7, 8], e: { TAG: "One", _0: 99n, _1: 3 } });
  rt.expose(bw10, 40, undefined, WRAP_ENUM);
  const bePin = rt._pin(bw10.buf[0], "e", 16, 40, WRAP_ENUM);
  const beAddr = rt.expose({ buf: bePin, off: "_0", fo: 8, fs: 24, fl: [[0, [], "", 24]] }, 8, "u64");
  const beLin = rt.lin_from_addr(beAddr, 8);
  assert.equal(rt.lin_is_live(beLin), true);
  const bwGrown = rt.realloc(rt.scale(bw10, 40, undefined, undefined, WRAP_ENUM), 40, 8, 320);
  const bwStruct = rt.unscale(bwGrown, 40, () => ({ a: [0, 0, 0, 0], e: { TAG: "One", _0: 0n, _1: 0 } }), undefined, WRAP_ENUM);
  assert.equal(bwStruct.buf[0].e._0, 99n);
  rt.dealloc(bwGrown, 320, 8);
  assert.equal(rt.lin_is_live(beLin), false);

  // P2-1: existingRoot fallback attaches block.linear AND records linAlias
  const u32Arr = [11, 22, 33, 44];
  const linBlock = rt.lin_alloc_guarded(16, 4);
  rt._settle(u32Arr, linBlock, "u32");
  const fakeRangeBase = rt._ADDR_BASE + 0x100000;
  // Create an exposed range whose range.linear is undefined while block.linear is already set.
  const b2 = rt.alloc(16, 4);
  const b2Addr = rt.expose(b2, 1, "u8");
  const b2Lin = rt.lin_alloc_guarded(16, 4);
  rt._blocks.get(b2.buf).linear = b2Lin;
  const r2 = rt._addrs.get(b2.buf);
  r2.unit = undefined;
  r2.linear = undefined;
  assert.equal(rt.lin_from_addr(b2Addr, 4), b2Lin);
  assert.equal(rt.addr(b2Lin, 4), b2Addr);
  rt.lin_dealloc(linBlock, 16, 4);
  rt.lin_dealloc(b2Lin, 16, 4);
  void fakeRangeBase;
});
