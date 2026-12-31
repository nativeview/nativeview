// Wave 11O Pass 21 unit regressions (P0-1..P0-12, P1-1..P1-6, P2-2)
import assert from "node:assert/strict";
import test from "node:test";
import { loadRuntime } from "./testing.mjs";

const S_LEAVES = [[0, ["x"], "u32"], [4, ["y"], "u32"]];
const ALT_S_LEAVES = [[0, ["p"], "u32"], [4, ["q"], "u32"]];
const SF32_LEAVES = [[0, ["x"], "f32"], [4, ["y"], "u32"]];
const WITH_STR_LEAVES = [[0, ["tag"], "u32"], [4, ["text"], "str"]];
const PAIR_LEAVES = [[0, ["a"], "u32"], [4, ["b"], "u32"]];
const TRIPLE_LEAVES = [[0, ["a"], "u32"], [4, ["b"], "u32"], [8, ["c"], "u32"]];
const CONT_LEAVES = [[0, ["head"], "u32"], [4, ["mid", "x"], "u32"], [8, ["mid", "y"], "u32"], [12, ["tail"], "u32"]];
const SUB12_LEAVES = [[0, ["x"], "u32"], [4, ["y"], "u32"], [8, ["tail"], "u32"]];
const OUTER_MID_LEAVES = [[0, ["head"], "u32"], [4, ["mid", "pad"], "u32"], [8, ["mid", "s", "x"], "u32"], [12, ["mid", "s", "y"], "u32"]];

test("Pass 21 P0-1 & P0-2: >64-leaf nested restruct directSlot no UAF, no inner fl leak, stacked show fo", () => {
  const rt = loadRuntime();
  rt.lin_init();

  // P0-1: OuterBigA { head, inner: InnerBigA { ..., y } } -> OuterBigB { h, sub: InnerBigB { ..., q } }
  const b1 = rt.box_new({ head: 1, inner: { pad: 0, y: 777 } });
  const bigSpec = {
    from: "OuterBigA", to: "OuterBigB", size: 272, step: 272,
    fields: { h: [["head"]], sub: [["inner"], { pad: [["pad"]], q: [["y"]] }, 4] },
  };
  const pb1 = rt.restruct(b1, bigSpec);
  const sub1 = rt._pin(pb1.buf[0], "sub", 4, 272);
  const a1 = rt.expose({ buf: sub1, off: "q", fo: 264, fs: 268 }, 4, "u32");
  const lin1 = rt.lin_from_addr(a1, 4);
  assert.equal(rt.lin_is_live(lin1), true);
  // Second from_addr must NOT falsely prune lin1 as stale and free it (cross-object UAF)
  const r1 = rt.from_addr(a1, 4, "u32");
  assert.equal(rt.lin_is_live(lin1), true);
  const probe = rt.lin_alloc(4, 4);
  rt.DV.setUint32(probe, 999, true);
  assert.equal(r1.buf[r1.off], 777);
  assert.equal(b1.buf[0].inner.y, 777);
  rt.lin_dealloc(probe, 4, 4);
  rt.dealloc(b1, 272, 4);
  assert.equal(rt.lin_is_live(lin1), false);

  // P0-2(a): _unwrap_struct_view must NOT leak inner 8-byte AltS fl onto >64-leaf 272-byte outer restruct
  const b2 = rt.box_new({ pad: 0, mid: { x: 111, y: 222 } });
  const outerBSpec = {
    from: "TrueBigA", to: "TrueBigB", size: 272, step: 272,
    fields: { pad: [["pad"]], mid_b: [["mid"], { p: [["x"]], q: [["y"]] }, 264] },
  };
  const pb2 = rt.restruct(b2, outerBSpec);
  const midB = rt._pin(pb2.buf[0], "mid_b", 264, 272);
  const linQ = rt.to_linear({ buf: midB, off: "q", fo: 4, fs: 8, fl: ALT_S_LEAVES }, 4, "u32");
  rt.DV.setUint32(linQ, 777, true);
  assert.equal(b2.buf[0].mid.y, 777);
  rt.dealloc(b2, 272, 4);
  assert.equal(rt.lin_is_live(linQ), false);
  assert.equal(rt.lin_is_live(linQ - 4), false);

  // P0-2(b): stacked >64-leaf restruct (A -> B -> C) preserves fo=264 through show()
  const b3 = rt.box_new({ pad: 0, mid: { x: 111, y: 222 } });
  const pb3 = rt.restruct(b3, outerBSpec);
  const outerCSpec = {
    from: "TrueBigB", to: "TrueBigC", size: 272, step: 272,
    fields: { pad: [["pad"]], mid_c: [["mid_b"], { p: [["p"]], q: [["q"]] }, 264] },
  };
  const pc3 = rt.restruct(pb3, outerCSpec);
  const midC = rt._pin(pc3.buf[0], "mid_c", 264, 272);
  const addrC = rt.expose({ buf: midC, off: "q", fo: 4, fs: 8, fl: ALT_S_LEAVES }, 4, "u32");
  const rc = rt.from_addr(addrC, 4, "u32");
  assert.equal(rc.buf[rc.off], 222);
  rc.buf[rc.off] = 333;
  assert.equal(b3.buf[0].mid.y, 333);
  rt.dealloc(b3, 272, 4);
});

test("Pass 21 P0-3 & P0-4: lazy spare-slot getters never fire lin_load_str; aligned byte copy never aliases", () => {
  const rt = loadRuntime();
  rt.lin_init();
  let strSpyHits = 0;
  const origLoadStr = rt.lin_load_str;
  rt.lin_load_str = (...a) => { strSpyHits++; return origLoadStr(...a); };

  // P0-3: garbage spare slot in promoted Vec<WithStr> (ptr=0x10000, len=0x3fffffff)
  const v = rt.vec_alloc(4);
  v.buf[0] = { tag: 7, text: "hello" };
  const vAddr = rt.expose(v, 12, undefined, WITH_STR_LEAVES);
  const vLin = rt.lin_from_addr(vAddr, 4);
  rt.DV.setUint32(vLin + 12, 0xdeadbeef, true);
  rt.DV.setUint32(vLin + 16, 0x10000, true);
  rt.DV.setUint32(vLin + 20, 0x3fffffff, true);
  strSpyHits = 0;
  // (a) tail_rec on past-the-end spare slot must not invoke getter
  const endErased = rt.tail_rec({ buf: v.buf, off: 1 }, 12);
  assert.equal(rt.addr(endErased, 1) - rt.addr(v, 12), 12);
  assert.equal(strSpyHits, 0);
  // (b) rt.made + field-by-field write on garbage spare slot must not decode garbage text
  const m1 = rt.made({ buf: v.buf, off: 1 }, undefined, 12);
  m1.tag = 88;
  m1.text = "ok";
  assert.equal(strSpyHits, 0);
  assert.equal(v.buf[1].tag, 88);
  assert.equal(v.buf[1].text, "ok");
  assert.equal(strSpyHits, 1);

  // (c) realloc on promoted len-0 Vec<WithStr> with garbage slot 0 must not invoke getter via buf.some
  const v0 = rt.vec_alloc(2);
  const v0Addr = rt.expose(v0, 12, undefined, WITH_STR_LEAVES);
  const v0Lin = rt.lin_from_addr(v0Addr, 4);
  rt.DV.setUint32(v0Lin + 0, 0xdeadbeef, true);
  rt.DV.setUint32(v0Lin + 4, 0x10000, true);
  rt.DV.setUint32(v0Lin + 8, 0x3fffffff, true);
  strSpyHits = 0;
  const grown0 = rt.realloc(v0, 24, 4, 48);
  assert.equal(strSpyHits, 0);
  assert.equal(rt.lin_is_live(v0Lin), false);
  rt.dealloc(grown0, 48, 4);

  // P0-4: copy_nonoverlapping over aligned byte pointers on promoted Vec<WithStr> must not alias
  const vc = rt.vec_alloc(2);
  vc.buf[0] = { tag: 12, text: "hello" };
  const vcAddr = rt.expose(vc, 12, undefined, WITH_STR_LEAVES);
  const vcLin = rt.lin_from_addr(vcAddr, 4);
  const srcBs = rt.scale({ buf: vc.buf, off: 0 }, 12, undefined, undefined, WITH_STR_LEAVES);
  const dstBs = rt.scale({ buf: vc.buf, off: 1 }, 12, undefined, undefined, WITH_STR_LEAVES);
  rt.copy_nonoverlapping(dstBs, srcBs, 12);
  vc.buf[1].tag = 44;
  assert.equal(vc.buf[0].tag, 12);
  assert.equal(vc.buf[0].text, "hello");
  assert.equal(vc.buf[1].tag, 44);
  assert.equal(vc.buf[1].text, "hello");
  rt.vec_dealloc(vc, 2, 12, 4);
  assert.equal(rt.lin_is_live(vcLin), false);
  rt.vec_dealloc(v, 4, 12, 4);
  assert.equal(rt.lin_is_live(vLin), false);
  rt.lin_load_str = origLoadStr;
});

test("Pass 21 P0-5..P0-12: thin linear/exposed, field ByteSlot offsets, container_of fo>0, Box<[[S;2];2]> realloc, flat restruct, linAddr fo, leavesCompatible, Big66 swap", () => {
  const rt = loadRuntime();
  rt.lin_init();

  // P0-5: rt.thin on numeric exposed & linear addrs and linear rt.U8 slots
  const s = { x: 0x3f800000, y: 222 };
  const sa = rt.expose(rt.box(s), 8, undefined, S_LEAVES);
  const tExp = rt.thin(sa, 8, () => ({ x: 0, y: 0 }), undefined, SF32_LEAVES);
  assert.equal(tExp.buf[tExp.off].x, 1.0);
  assert.equal(tExp.buf[tExp.off].y, 222);
  const lin = rt.lin_alloc(8, 4);
  rt.DV.setUint32(lin, 111, true);
  rt.DV.setUint32(lin + 4, 222, true);
  const tLinNum = rt.thin(lin, 8, () => ({ x: 0, y: 0 }), undefined, S_LEAVES);
  assert.equal(tLinNum.buf[tLinNum.off].x, 111);
  assert.equal(tLinNum.buf[tLinNum.off].y, 222);
  const tLinU8 = rt.thin({ buf: rt.U8, off: lin }, 8, () => ({ x: 0, y: 0 }), undefined, S_LEAVES);
  assert.equal(tLinU8.buf[tLinU8.off].x, 111);
  assert.equal(tLinU8.buf[tLinU8.off].y, 222);
  rt.lin_dealloc(lin, 8, 4);

  // P0-6: field ByteSlot non-zero of.at in unscale/typedSlot/recast/wrap
  const pf = { a: 0x11223344, b: 0x55667788 };
  const pfa = rt.scale({ buf: pf, off: "a", fo: 0, fs: 8, fl: PAIR_LEAVES }, 4, "u32");
  const pfb = rt.scale({ buf: pf, off: "b", fo: 4, fs: 8, fl: PAIR_LEAVES }, 4, "u32");
  const rAdd = rt.unscale(rt.offset(pfa, 4, 1), 4, null, "u32");
  assert.equal(rAdd.buf[rAdd.off], 0x55667788);
  const rSub = rt.unscale(rt.offset(pfb, -4, 1), 4, null, "u32");
  assert.equal(rSub.buf[rSub.off], 0x11223344);
  const hf = { a: 0x3f800000, b: 0x40000000 };
  const hfSlot = { buf: hf, off: "a", fo: 0, fs: 8, fl: PAIR_LEAVES };
  const hfF32 = rt.offset(rt.recast(rt.offset(hfSlot, 1, 4), "u32", "f32"), -1, 4);
  assert.equal(hfF32.buf[hfF32.off], 1.0);
  const hfWrap = rt.offset(rt.wrap(rt.recast(rt.offset(hfSlot, 1, 4), "u32", "f32"), ["_0"], undefined, "f32"), -1, 4);
  assert.equal(hfWrap.buf[hfWrap.off]._0, 1.0);

  // P0-7: unscale container_of with non-zero of.fo
  const tri = { a: 10, b: 20, c: 30 };
  const triBs = rt.scale({ buf: tri, off: "b", fo: 4, fs: 12, fl: TRIPLE_LEAVES }, 4, "u32");
  const triS = rt.unscale(triBs, 8, () => ({ x: 0, y: 0 }), undefined, S_LEAVES);
  assert.equal(triS.buf[triS.off].x, 20);
  assert.equal(triS.buf[triS.off].y, 30);
  const cont = { head: 99, mid: { x: 1, y: 2 }, tail: 42 };
  const contBs = rt.scale({ buf: cont, off: "mid", fo: 4, fs: 16, fl: CONT_LEAVES }, 8, undefined, undefined, S_LEAVES);
  const contSub = rt.unscale(contBs, 12, () => ({ x: 0, y: 0, tail: 0 }), undefined, SUB12_LEAVES);
  assert.equal(contSub.buf[contSub.off].x, 1);
  assert.equal(contSub.buf[contSub.off].y, 2);
  assert.equal(contSub.buf[contSub.off].tail, 42);

  // P0-8: promoted + erased Box<[[S; 2]; 2]> realloc must not crash on '#' leaves
  const arr2d = [[{ x: 1, y: 2 }, { x: 3, y: 4 }], [{ x: 5, y: 6 }, { x: 7, y: 8 }]];
  const b2d = rt.box_new(arr2d);
  const l2d = [
    [0, [0, 0, "x"], "u32"], [4, [0, 0, "y"], "u32"], [8, [0, 1, "x"], "u32"], [12, [0, 1, "y"], "u32"],
    [16, [1, 0, "x"], "u32"], [20, [1, 0, "y"], "u32"], [24, [1, 1, "x"], "u32"], [28, [1, 1, "y"], "u32"],
  ];
  const a2d = rt.expose(b2d, 32, undefined, l2d);
  const lin2d = rt.lin_from_addr(a2d, 4);
  rt.DV.setUint32(lin2d + 4, 22, true);
  const erased2d = rt.erase(arr2d, 8);
  const u8_2d = rt.recast(erased2d, undefined, "u8");
  const grown2d = rt.realloc(u8_2d, 32, 4, 64);
  assert.equal(typeof grown2d, "object");
  assert.equal(rt.lin_is_live(lin2d), false);
  const back2d = rt.unscale(grown2d, 16, null, undefined, [[0, [0, "x"], "u32"], [4, [0, "y"], "u32"], [8, [1, "x"], "u32"], [12, [1, "y"], "u32"]]);
  assert.equal(back2d.buf[0][0].y, 22);
  assert.equal(back2d.buf[1][1].y, 8);
  rt.dealloc(grown2d, 64, 4);

  // P0-9: resolveDirectSlot exact hop offsets on flattened restruct (OuterMidA -> FlatMid)
  const om = rt.box_new({ head: 77, mid: { pad: 9, s: { x: 11, y: 22 } } });
  const flatSpec = {
    from: "OuterMidA", to: "FlatMid", size: 16, step: 16, leaves: OUTER_MID_LEAVES,
    fields: { h: [["head"]], pad: [["mid", "pad"]], sub: [["mid", "s"]] },
  };
  const pFlat = rt.restruct(om, flatSpec);
  const subFlat = rt._pin(pFlat.buf[0], "sub", 8, 16);
  const omBase = rt.addr(om, 16);
  assert.equal(rt.addr({ buf: subFlat, off: "y", fo: 4, fs: 8 }, 4) - omBase, 12);
  rt.dealloc(om, 16, 4);

  // P0-10: linAddr preserves of.fo on ByteSlot over _struct_views
  const ho = rt.box_new({ head: 77, outer: { head: 10, inner: { x: 1, y: 2 } } });
  const hoLeaves = [[0, ["head"], "u32"], [4, ["outer", "head"], "u32"], [8, ["outer", "inner", "x"], "u32"], [12, ["outer", "inner", "y"], "u32"]];
  const oaLeaves = [[0, ["head"], "u32"], [4, ["inner", "x"], "u32"], [8, ["inner", "y"], "u32"]];
  const obSpec = { from: "OuterA", to: "OuterB", size: 12, step: 12, leaves: oaLeaves, fields: { h: [["head"]], sub: [["inner"], { p: [["x"]], q: [["y"]] }] } };
  const pHo = rt.restruct({ buf: ho.buf[0], off: "outer", fo: 4, fs: 16, fl: hoLeaves }, obSpec);
  const subHo = rt._pin(pHo.buf[0], "sub", 4, 12);
  const slotQ = { buf: subHo, off: "q", fo: 4, fs: 8, fl: ALT_S_LEAVES };
  const lq = rt.to_linear(slotQ, 4, "u32");
  const bsQ = rt.scale(slotQ, 4, "u32");
  assert.equal(rt.lin_addr(rt.offset(bsQ, -12, 1)), lq - 12);
  rt.dealloc(ho, 16, 4);

  // P0-11: leavesCompatible rejects plain dst field overlapping opaque tail even when another leaf is non-plain
  const srcMidOpaque = [[0, ["a"], "u8"], [1, [], "", 15]];
  const dstMid = [[0, ["a"], "u8"], [4, ["mid"], "str"], [12, ["x"], "f32"]];
  const sm = { buf: [{ a: 7, mid: "hi", x: 0x3f800000 }], off: 0 };
  assert.equal(rt._addr_views.leavesCompatible(srcMidOpaque, 16, dstMid, 16, sm, sm), false);

  // P0-12: plain >64-leaf [TrueBig66A; 2] swap preserves from_addr live lookup
  const arrBig = [{ q: 222 }, { q: 444 }];
  const pinned0 = rt._pin(arrBig, 0, undefined, 268);
  const aBig = rt.expose({ buf: pinned0, off: "q", fo: 264, fs: 268 }, 4, "u32");
  const tmp = arrBig[0]; arrBig[0] = arrBig[1]; arrBig[1] = tmp;
  const rBig = rt.from_addr(aBig, 4, "u32");
  assert.equal(rBig.buf[rBig.off], 444);
});

test("Pass 21 P1-1..P1-6 & P2-2: free_locals, slice without_provenance, window ByteSlot, ptr_eq/_place _view_home, unpromoted Box<[S;2]> realloc retire", () => {
  const rt = loadRuntime();

  // P1-3: rt.slice(0x2000, 0) BEFORE lin_init (rt.U8 === undefined) must preserve addr 0x2000
  assert.equal(rt.U8, undefined);
  const wpSl = rt.slice(0x2000, 0);
  assert.equal(rt.addr(rt.slice_ptr(wpSl), 4), 0x2000);
  assert.equal(rt.addr(rt.slice_ptr(rt.subslice(wpSl, 0, 0, false, 4)), 4), 0x2000);

  // P1-4: rt.window over offset struct-field ByteSlot (to === null) preserves ByteSlot + fo
  const hw = { head: 1, x: 287454020, y: 99 };
  const fSlot = { buf: hw, off: "x", fo: 4, fs: 12, fl: [[0, ["head"], "u32"], [4, ["x"], "u32"], [8, ["y"], "u32"]] };
  const wOff = rt.offset(rt.window(rt.offset(fSlot, 1, 4), 1, "u32"), -1, 4);
  assert.equal(rt.addr(wOff, 4), rt.addr(fSlot, 4));
  assert.equal(rt.read_array(wOff, 1)[0], 287454020);

  // P1-5: rt.ptr_eq unwraps _view_home (_element_view)
  const evField = rt.array_ref(rt.window(fSlot, 1, "u32"), 1, "u32");
  assert.equal(rt.ptr_eq({ buf: evField, off: 0 }, fSlot), true);
  const arr3 = [10, 20, 30];
  const evSlice = rt._element_view(arr3, 1, 2);
  assert.equal(rt.ptr_eq({ buf: evSlice, off: 0 }, { buf: arr3, off: 1 }), true);
  assert.equal(rt.ptr_eq({ buf: evSlice, off: 1 }, { buf: arr3, off: 2 }), true);

  // P1-6: rt._place / rt.unscale unwrap _view_home (container_of from array_ref(window(fSlot, 1)))
  const pairH = { a: 100, b: 200 };
  const evB = rt.array_ref(rt.window({ buf: pairH, off: "b", fo: 4, fs: 8, fl: PAIR_LEAVES }, 1, "u32"), 1, "u32");
  evB[0] = 222;
  const pPair = rt.unscale(rt.offset(rt.scale({ buf: evB, off: 0 }, 4, "u32"), -4, 1), 8, () => ({ a: 0, b: 0 }), undefined, PAIR_LEAVES);
  assert.equal(pPair.buf[pPair.off].a, 100);
  assert.equal(pPair.buf[pPair.off].b, 222);

  // P1-1: _free_locals reclaims promoted stack-local linear memory without waiting for GC
  rt.lin_init();
  const stackS = { a: 1, b: 2 };
  const linS = rt.to_linear({ buf: stackS, off: "a", fo: 0, fs: 8, fl: PAIR_LEAVES }, 4, "u32");
  assert.equal(rt.lin_is_live(linS), true);
  rt._free_locals(stackS);
  assert.equal(rt.lin_is_live(linS), false);

  // P2-2: unpromoted Box<[S; 2]> realloc retires outerBuf
  const unpArr = [{ x: 1, y: 2 }, { x: 3, y: 4 }];
  const unpBox = rt.box_new(unpArr);
  const grownUnp = rt.realloc(rt.unwindow(unpBox, 2, 8), 16, 4, 32);
  assert.equal(rt._freed.has(unpBox.buf), true);
  rt.dealloc(grownUnp, 32, 4);
});
