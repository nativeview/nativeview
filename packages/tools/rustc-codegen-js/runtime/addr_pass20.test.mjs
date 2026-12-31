// Wave 11O Pass 20 unit regressions (P0-1..P0-10, P1-1..P1-4, P2-1..P2-2)
import assert from "node:assert/strict";
import test from "node:test";
import { loadRuntime } from "./testing.mjs";

const S_LEAVES = [[0, ["x"], "u32"], [4, ["y"], "u32"]];
const ALT_S_LEAVES = [[0, ["p"], "u32"], [4, ["q"], "u32"]];
const SREV_LEAVES = [[0, ["y"], "u32"], [4, ["x"], "u32"]];
const SF32_LEAVES = [[0, ["x"], "f32"], [4, ["y"], "u32"]];
const WITH_STR_LEAVES = [[0, ["tag"], "u32"], [4, ["text"], "str"]];
const OUTER_A_LEAVES = [[0, ["head"], "u32"], [4, ["inner", "x"], "u32"], [8, ["inner", "y"], "u32"]];
const OUTER_BS_LEAVES = [[0, ["h"], "u32"], [4, ["sub", "x"], "u32"], [8, ["sub", "y"], "u32"]];
const HOLDER_OUTER_LEAVES = [
  [0, ["head"], "u32"], [4, ["outer", "head"], "u32"],
  [8, ["outer", "inner", "x"], "u32"], [12, ["outer", "inner", "y"], "u32"],
];
const OUTER2_A_LEAVES = [
  [0, ["tag"], "u32"], [4, ["mid_a", "pad"], "u32"],
  [8, ["mid_a", "s", "x"], "u32"], [12, ["mid_a", "s", "y"], "u32"],
];
const OUTER2_B_LEAVES = [
  [0, ["tag"], "u32"], [4, ["mid", "pad"], "u32"],
  [8, ["mid", "sub", "x"], "u32"], [12, ["mid", "sub", "y"], "u32"],
];
const MID_B_LEAVES = [[0, ["pad"], "u32"], [4, ["sub", "x"], "u32"], [8, ["sub", "y"], "u32"]];

test("Pass 20 P0-1, P2-1 & P2-2: _put skips lazy spare-slot getters, real lin_load_str spy, vec_realloc rebox=false", () => {
  const rt = loadRuntime();
  rt.lin_init();

  // P2-2: verify rt.lin_load_str spy actually intercepts codecs.get("str").get
  let strSpyHits = 0;
  const origLoadStr = rt.lin_load_str;
  rt.lin_load_str = (...args) => { strSpyHits++; return origLoadStr(...args); };
  const sBuf = rt.lin_alloc(8, 4);
  rt.elem_codec("str").set(sBuf, "ok");
  assert.equal(rt.elem_codec("str").get(sBuf), "ok");
  assert.equal(strSpyHits, 1);
  rt.lin_dealloc(sBuf, 8, 4);

  // P0-1(a): Vec<WithStr> live promoted spare slot with garbage -> _put must not invoke getter
  strSpyHits = 0;
  const v = rt.vec_alloc(4);
  v.buf[0] = { tag: 7, text: "hello" };
  const vAddr = rt.expose(v, 12, undefined, WITH_STR_LEAVES);
  const vLin = rt.lin_from_addr(vAddr, 4);
  rt.DV.setUint32(vLin + 12, 0xdeadbeef, true);
  rt.DV.setUint32(vLin + 16, 0x7ffffff0, true);
  rt.DV.setUint32(vLin + 20, 0x1000, true);
  rt._put(v.buf, 1, { tag: 99, text: "world" });
  assert.equal(strSpyHits, 0);
  assert.equal(v.buf[1].tag, 99);
  assert.equal(v.buf[1].text, "world");

  // P0-1(b) + P2-1: garbage spare slot 2 survives vec_realloc as lazy snap; _put overwrites without decoding;
  // lazily materialized slot from vec_realloc is NOT inserted into rt._boxes
  rt.DV.setUint32(vLin + 24, 0xdeadbeef, true);
  rt.DV.setUint32(vLin + 28, 0x7ffffff0, true);
  rt.DV.setUint32(vLin + 32, 0x1000, true);
  // Copy valid slot 0 into slot 3 before realloc
  rt.U8.copyWithin(vLin + 36, vLin, vLin + 12);
  rt.DV.setUint32(vLin + 36, 55, true);
  strSpyHits = 0;
  const v2 = rt.vec_realloc(v, 4, 8, 12, 4);
  // Exactly 2 live `lin_load_str` calls (detaching valid slots 0 & 1); 0 calls on garbage slot 2 or lazy slot 3.
  assert.equal(strSpyHits, 2);
  strSpyHits = 0;
  rt._put(v2.buf, 2, { tag: 42, text: "fresh" });
  assert.equal(strSpyHits, 0);
  assert.equal(v2.buf[2].tag, 42);
  assert.equal(v2.buf[2].text, "fresh");
  // Reading lazily snapped slot 3 materializes it WITHOUT adding to _boxes (P2-1)
  const elem3 = v2.buf[3];
  assert.equal(elem3.tag, 55);
  assert.equal(elem3.text, "hello");
  assert.equal(rt._valid_box(elem3), undefined);
  rt.lin_load_str = origLoadStr;
  rt.vec_dealloc(v2, 8, 12, 4);
});

test("Pass 20 P0-2: realloc on promoted unwindowed Box<[S; 2]> with erased ptr returns object-model ByteSlot and 0 leaks", () => {
  const rt = loadRuntime();
  rt.lin_init();
  const b = rt.box_new([{ x: 1, y: 2 }, { x: 3, y: 4 }]);
  const arrRef = rt.array_ref(b, 2, 8);
  const spec = { from: "S", to: "AltS", size: 8, step: 8, leaves: S_LEAVES, fields: { p: [["x"]], q: [["y"]] } };
  const pb = rt.restruct({ buf: arrRef, off: 0 }, spec);
  const lq = rt.to_linear({ buf: pb.buf[0], off: "q", fo: 4, fs: 8, fl: ALT_S_LEAVES }, 4, "u32");
  rt.DV.setUint32(lq, 20, true);
  assert.equal(b.buf[0][0].y, 20);
  // Simulate Box::into_raw -> unwindow -> erased *mut () -> realloc(raw, 16, 4, 32) (no leaves on `given`)
  const erased = rt.erase(rt.unwindow(b, 2, 8), 1);
  const grown = rt.realloc(erased, 16, 4, 32);
  assert.equal(typeof grown, "object");
  assert.equal(rt.lin_is_live(lq - 4), false);
  const typed = rt.unscale(grown, 8, null, undefined, S_LEAVES);
  assert.equal(typed.buf[0].x, 1);
  assert.equal(typed.buf[0].y, 20);
  assert.equal(typed.buf[1].x, 3);
  rt.dealloc(grown, 32, 4);
});

test("Pass 20 P0-3, P0-4 & P0-5: nested restruct directSlot, lin_addr on _struct_views, and composeFields sub-map retention", () => {
  const rt = loadRuntime();
  rt.lin_init();

  // P0-3 Case A: Box<HolderOuter>.outer -> OuterBSame (of.key !== undefined) -> _pin -> to_linear + container_of + 0 leaks
  const b1 = rt.box_new({ head: 99, outer: { head: 10, inner: { x: 1, y: 2 } } });
  const outerSameSpec = { from: "OuterA", to: "OuterBS", size: 12, step: 12, leaves: OUTER_A_LEAVES, fields: { h: [["head"]], sub: [["inner"]] } };
  const pb1 = rt.restruct({ buf: b1.buf[0], off: "outer", fo: 4, fs: 16, fl: HOLDER_OUTER_LEAVES }, outerSameSpec);
  const sub1 = rt._pin(pb1.buf[0], "sub", 4, 12, OUTER_BS_LEAVES);
  const ly1 = rt.to_linear({ buf: sub1, off: "y", fo: 4, fs: 8, fl: S_LEAVES }, 4, "u32");
  assert.equal(rt.DV.getUint32(ly1 - 12, true), 99);
  rt.DV.setUint32(ly1, 555, true);
  assert.equal(b1.buf[0].outer.inner.y, 555);
  rt.dealloc(b1, 16, 4);
  assert.equal(rt.lin_is_live(ly1 - 12), false);

  // P0-3 Case B: 2-level nested restruct (Outer2A -> Outer2B, renamed `mid` with same-named `sub: S`)
  const b2 = rt.box_new({ tag: 10, mid_a: { pad: 7, s: { x: 11, y: 22 } } });
  const outer2Spec = {
    from: "Outer2A", to: "Outer2B", size: 16, step: 16, leaves: OUTER2_A_LEAVES,
    fields: { tag: [["tag"]], mid: [["mid_a"], { pad: [["pad"]], sub: [["s"]] }] },
  };
  const pb2 = rt.restruct(b2, outer2Spec);
  const mid2 = rt._pin(pb2.buf[0], "mid", 4, 16, OUTER2_B_LEAVES);
  const sub2 = rt._pin(mid2, "sub", 4, 12, MID_B_LEAVES);
  const ly2 = rt.to_linear({ buf: sub2, off: "y", fo: 4, fs: 8, fl: S_LEAVES }, 4, "u32");
  assert.equal(rt.DV.getUint32(ly2 - 12, true), 10);
  rt.DV.setUint32(ly2, 666, true);
  assert.equal(b2.buf[0].mid_a.s.y, 666);
  rt.dealloc(b2, 16, 4);
  assert.equal(rt.lin_is_live(ly2 - 12), false);

  // P0-4: lin_addr and rt.scale unwrap _struct_views after to_linear (-Copt-level=3 container_of)
  const b3 = rt.box_new({ head: 77, outer: { head: 10, inner: { x: 1, y: 2 } } });
  const outerRenSpec = {
    from: "OuterA", to: "OuterB", size: 12, step: 12, leaves: OUTER_A_LEAVES,
    fields: { h: [["head"]], sub: [["inner"], { p: [["x"]], q: [["y"]] }] },
  };
  const pb3 = rt.restruct({ buf: b3.buf[0], off: "outer", fo: 4, fs: 16, fl: HOLDER_OUTER_LEAVES }, outerRenSpec);
  const sub3 = rt._pin(pb3.buf[0], "sub", 4, 12, [[0, ["h"], "u32"], [4, ["sub", "p"], "u32"], [8, ["sub", "q"], "u32"]]);
  const slotQ3 = { buf: sub3, off: "q", fo: 4, fs: 8, fl: ALT_S_LEAVES };
  const lq3 = rt.to_linear(slotQ3, 4, "u32");
  assert.equal(rt.lin_addr(slotQ3), lq3);
  const back3 = rt.unscale(rt.offset(rt.scale(slotQ3, 4, "u32"), -12, 1), 4, null, "u32");
  assert.equal(back3.buf[back3.off], 77);
  rt.dealloc(b3, 16, 4);
  assert.equal(rt.lin_is_live(lq3 - 12), false);

  // P0-5: composeFields preserves nested sub-map when outer restruct keeps field's type
  const composed = rt._compose_fields(
    { mid: [["inner"], { p: [["x"]], q: [["y"]] }] },
    { mid2: [["mid"]] },
  );
  assert.deepEqual(JSON.parse(JSON.stringify(composed.mid2)), [["inner"], { p: [["x"]], q: [["y"]] }]);
});

test("Pass 20 P0-6..P0-10 & P1-1..P1-4: leavesCompatible, thin, wrap-field, window, swap isOtherLive, dangling slice/subslice, tail_rec, _element_view", () => {
  const rt = loadRuntime();
  rt.lin_init();

  // P0-6(a): leavesCompatible rejects dst leaves overlapping opaque leaves::bytes tail
  const srcOpaque = [[0, ["a"], "u8"], [1, [], "", 7]];
  const dstTyped = [[0, ["a"], "u8"], [4, ["x"], "f32"]];
  const srcObj = { buf: [{ a: 7, x: 0x3f800000 }], off: 0 };
  assert.equal(rt._addr_views.leavesCompatible(srcOpaque, 8, dstTyped, 8, srcObj, srcObj), false);
  // 82_first_bytes prefix (`Outer { flags: Flags { a: u8 }, tail }`) without overlap still passes
  const outerOpaque = [[0, ["flags", "a"], "u8"], [1, [], "", 15]];
  const outerSlot = { buf: [{ flags: { a: 7 }, tail: "hi" }], off: 0 };
  assert.equal(
    rt._addr_views.leavesCompatible(outerOpaque, 16, [[0, ["a"], "u8"]], 1, outerSlot, { buf: outerSlot.buf[0], off: "flags" }),
    true,
  );

  // P0-6(b): unscale container_of (size > of.size) rejects incompatible OuterF32 and routes via aggregateView
  const oa = { inner: { x: 1, y: 2 }, tail: 0x3f800000 };
  const oaLeaves = [[0, ["inner", "x"], "u32"], [4, ["inner", "y"], "u32"], [8, ["tail"], "u32"]];
  const of32Leaves = [[0, ["inner", "x"], "u32"], [4, ["inner", "y"], "u32"], [8, ["tail"], "f32"]];
  const bsOa = rt.scale({ buf: oa, off: "inner", fo: 0, fs: 12, fl: oaLeaves }, 8, undefined, undefined, S_LEAVES);
  const pf32 = rt.unscale(bsOa, 12, () => ({ inner: { x: 0, y: 0 }, tail: 0 }), undefined, of32Leaves);
  assert.equal(pf32.buf[pf32.off].tail, 1.0);
  assert.equal(pf32.buf[pf32.off].inner.x, 1);

  // P0-7: rt.thin on [S; 0] checks leavesCompatible (SRev/SF32/uninit Vec<S>) and handles linear origin
  const sArr = [{ x: 0x3f800000, y: 222 }];
  const csS = rt.chunk_slice({ buf: sArr, off: 0 }, 1, 0, 8, undefined, S_LEAVES);
  const tRev = rt.thin({ buf: csS.buf, off: 0 }, 8, () => ({ y: 0, x: 0 }), undefined, SREV_LEAVES);
  assert.equal(tRev.buf[tRev.off].y, 0x3f800000);
  assert.equal(tRev.buf[tRev.off].x, 222);
  const tF32 = rt.thin({ buf: csS.buf, off: 0 }, 8, () => ({ x: 0, y: 0 }), undefined, SF32_LEAVES);
  assert.equal(tF32.buf[tF32.off].x, 1.0);
  assert.equal(tF32.buf[tF32.off].y, 222);
  const vsUninit = rt.vec_alloc(2);
  const csUn = rt.chunk_slice(vsUninit, 1, 0, 8, undefined, S_LEAVES);
  const tAlt = rt.thin({ buf: csUn.buf, off: 0 }, 8, () => ({ p: 0, q: 0 }), undefined, ALT_S_LEAVES);
  rt._put(tAlt.buf, tAlt.off, { p: 111, q: 222 });
  assert.equal(vsUninit.buf[0].x, 111);
  assert.equal(vsUninit.buf[0].y, 222);
  // Linear origin peeled by rt.thin -> aggregateView over rt.U8
  const linS = rt.lin_alloc(8, 4);
  rt.DV.setUint32(linS, 0x3f800000, true);
  rt.DV.setUint32(linS + 4, 222, true);
  const csLin = rt.chunk_slice(linS, 1, 0, 8, undefined, S_LEAVES);
  const tLinRev = rt.thin({ buf: csLin.buf, off: 0 }, 8, () => ({ y: 0, x: 0 }), undefined, SREV_LEAVES);
  assert.equal(tLinRev.buf[tLinRev.off].y, 0x3f800000);
  assert.equal(tLinRev.buf[tLinRev.off].x, 222);
  rt.lin_dealloc(linS, 8, 4);

  // P0-8: rt.wrap wrap-field cache distinguishes elemKind/elemSz and handles unaligned byte offset
  const hf = { a: 0x11223344, b: 0x55667788 };
  const bsU8 = rt.scale({ buf: hf, off: "a", fo: 0, fs: 8 }, 4, "u32");
  const wU8 = rt.wrap(bsU8, ["_0"], undefined, "u8");
  const wU32 = rt.wrap(bsU8, ["_0"], undefined, "u32");
  const wF32 = rt.wrap(bsU8, ["_0"], undefined, "f32");
  assert.equal(wU8.buf[wU8.off]._0, 0x44);
  assert.equal(wU32.buf[wU32.off]._0, 0x11223344);
  assert.notEqual(wF32.buf[wF32.off]._0, 0x11223344);
  const bsOff1 = rt.offset(bsU8, 1, 1);
  const wOff1 = rt.wrap(bsOff1, ["_0"], undefined, "u32");
  assert.equal(Number.isInteger(wOff1.off), true);
  const wBack = rt.unscale(rt.offset(rt.scale(wOff1, 4, undefined, "u8", [[0, ["_0"], "u32"]]), -1, 1), 4, null, undefined, [[0, ["_0"], "u32"]]);
  assert.equal(wBack.buf[wBack.off]._0, 0x11223344);

  // P0-9: struct-field window survives offset round-trip AND expose + from_addr
  const hw = { head: 1, x: 0x11223344, y: 0x55667788 };
  const wf = rt.window({ buf: hw, off: "x", fo: 4, fs: 12 }, 1, "u32");
  const wa = rt.expose(wf, 4, undefined, [[0, [], "u32", 1]]);
  const wr = rt.from_addr(wa, 4, "u32");
  assert.equal(wr.buf[wr.off], 0x11223344);
  const wfRound = rt.offset(rt.offset(wf, 1, 4), -1, 4);
  rt.write_array(wfRound, [0x99887766]);
  assert.equal(hw.x, 0x99887766);

  // P0-10: isOtherLive tracks element index across slice::swap on >64-leaf restruct directSlot
  const bigArr = [{ q: 222, p: 1 }, { q: 444, p: 2 }];
  const bigSpec = { from: "BigA", to: "BigB", size: 8, step: 8, fields: { bq: [["q"]], bp: [["p"]] } };
  const bigV = rt.restruct({ buf: bigArr, off: 0 }, bigSpec);
  const addr0 = rt.expose({ buf: bigV.buf[0], off: "bq", fo: 0 }, 4, "u32");
  const tmpSwap = bigArr[0]; bigArr[0] = bigArr[1]; bigArr[1] = tmpSwap;
  const readAfterSwap = rt.from_addr(addr0, 4, "u32");
  assert.equal(readAfterSwap.buf[readAfterSwap.off], 444);

  // P1-1, P1-2, P1-3, P1-4
  const d4 = rt._dangling(4);
  const p1 = rt.offset(d4, 1, 4);
  // P1-1: window(p1, 1, "u32") keeps es: 1
  const wd1 = rt.window(p1, 1, "u32");
  assert.equal(rt.addr(wd1, 4), rt.addr(p1, 4));
  // P1-2: slice, slice_ptr, and subslice preserve es: 1 and offset on dangling
  const sl = rt.slice(p1, 0, "u32");
  assert.equal(rt.addr(rt.slice_ptr(sl), 4), rt.addr(p1, 4));
  const subSl = rt.subslice(sl, 0, 0, false, 4);
  assert.equal(rt.addr(rt.slice_ptr(subSl), 4), rt.addr(p1, 4));
  // P1-3: tail_rec preserves element stride on past-the-end aggregate slot
  const aS = [{ x: 1, y: 2 }, { x: 3, y: 4 }];
  const endErased = rt.tail_rec({ buf: aS, off: 2 }, 8);
  assert.equal(rt.addr(endErased, 1) - rt.addr({ buf: aS, off: 0 }, 8), 16);
  // P1-4: _element_view preserves fo/fs/fl in _view_home
  const h4 = { head: 1, x: 2 };
  const fSlot = { buf: h4, off: "x", fo: 4, fs: 8 };
  const baseH4 = rt.addr(rt.box(h4), 8);
  const ev = rt.array_ref(rt.window(fSlot, 1, "u32"), 1, "u32");
  assert.equal(rt.addr(ev, 4), baseH4 + 4);
});
