// Wave 11O Pass 19 unit regressions (P0-1..P0-7, P1-1..P1-5, P2-1..P2-2)
import assert from "node:assert/strict";
import test from "node:test";
import { loadRuntime } from "./testing.mjs";

const S_LEAVES = [[0, ["x"], "u32"], [4, ["y"], "u32"]];
const ALT_S_LEAVES = [[0, ["p"], "u32"], [4, ["q"], "u32"]];
const ALT_S2_LEAVES = [[0, ["u"], "u32"], [4, ["v"], "u32"]];
const SREV_LEAVES = [[0, ["y"], "u32"], [4, ["x"], "u32"]];
const SF32_LEAVES = [[0, ["x"], "f32"], [4, ["y"], "u32"]];
const TWO_U16_LEAVES = [[0, ["a"], "u16"], [2, ["b"], "u16"]];
const OUTER_S_LEAVES = [[0, ["inner", "x"], "u32"], [4, ["inner", "y"], "u32"], [8, ["z"], "u32"]];
const HOLDER_S_LEAVES = [[0, ["head"], "u32"], [4, ["inner", "x"], "u32"], [8, ["inner", "y"], "u32"]];
const OUTER_A_LEAVES = [[0, ["head"], "u32"], [4, ["inner", "x"], "u32"], [8, ["inner", "y"], "u32"]];
const OUTER_B_LEAVES = [[0, ["h"], "u32"], [4, ["sub", "p"], "u32"], [8, ["sub", "q"], "u32"]];
const OUTER_BS_LEAVES = [[0, ["h"], "u32"], [4, ["sub", "x"], "u32"], [8, ["sub", "y"], "u32"]];
const WITH_STR_LEAVES = [[0, ["tag"], "u32"], [4, ["text"], "str"]];

const ALT_SPEC = { from: "S", to: "AltS", size: 8, step: 8, leaves: S_LEAVES, fields: { p: [["x"]], q: [["y"]] } };
const ALT_SPEC_NO_LEAVES = { from: "S", to: "AltS", size: 8, step: 8, fields: { p: [["x"]], q: [["y"]] } };
const ALT2_SPEC = { from: "AltS", to: "AltS2", size: 8, step: 8, leaves: ALT_S_LEAVES, fields: { u: [["p"]], v: [["q"]] } };
const OUTER_RENAMED_SPEC = {
  from: "OuterA", to: "OuterB", size: 12, step: 12, leaves: OUTER_A_LEAVES,
  fields: { h: [["head"]], sub: [["inner"], { p: [["x"]], q: [["y"]] }] },
};
const OUTER_SAME_SPEC = {
  from: "OuterA", to: "OuterBS", size: 12, step: 12, leaves: OUTER_A_LEAVES,
  fields: { h: [["head"]], sub: [["inner"]] },
};

test("Pass 19 P0-1: detachRealloc and vec_realloc preserve linear-written unmaterialized spare slots without eagerly loading garbage str", () => {
  const rt = loadRuntime();
  rt.lin_init();

  // Case 1: Vec<S> linear write to spare slot 1 -> vec_realloc -> read slot 1
  const v = rt.vec_alloc(4);
  v.buf[0] = { x: 1, y: 2 };
  const vAddr = rt.expose(v, 8, undefined, S_LEAVES);
  const vLin = rt.lin_from_addr(vAddr, 4);
  rt.DV.setUint32(vLin + 8, 111, true);
  rt.DV.setUint32(vLin + 12, 222, true);
  const v2 = rt.vec_realloc(v, 4, 8, 8, 4);
  assert.equal(rt.lin_is_live(vLin), false);
  assert.equal(v2.buf[0].x, 1);
  assert.equal(v2.buf[1].x, 111);
  assert.equal(v2.buf[1].y, 222);

  // Case 2: alloc(16, 4) retyped to S -> linear write to slot 1 -> realloc -> read slot 1
  const raw = rt.alloc(16, 4);
  const typed = rt.unscale(raw, 8, null, undefined, S_LEAVES);
  typed.buf[0] = { x: 10, y: 20 };
  const rAddr = rt.expose(typed, 8, undefined, S_LEAVES);
  const rLin = rt.lin_from_addr(rAddr, 4);
  rt.DV.setUint32(rLin + 8, 30, true);
  rt.DV.setUint32(rLin + 12, 40, true);
  const rg = rt.realloc(typed, 16, 4, 32);
  assert.equal(rt.lin_is_live(rLin), false);
  const rgUn = rt.unscale(rg, 8, null, undefined, S_LEAVES);
  assert.equal(rgUn.buf[0].x, 10);
  assert.equal(rgUn.buf[1].x, 30);
  assert.equal(rgUn.buf[1].y, 40);
  rt.dealloc(rg, 32, 4);

  // Case 3: Vec<WithStr> valid copied str words in spare slot 1 -> vec_realloc -> read slot 1 (and garbage slot 2 never loads str)
  const vs = rt.vec_alloc(4);
  vs.buf[0] = { tag: 7, text: "hello" };
  const vsAddr = rt.expose(vs, 12, undefined, WITH_STR_LEAVES);
  const vsLin = rt.lin_from_addr(vsAddr, 4);
  // Copy valid WithStr bytes from slot 0 into slot 1, and poison slot 2 with garbage
  rt.U8.copyWithin(vsLin + 12, vsLin, vsLin + 12);
  rt.DV.setUint32(vsLin + 12, 88, true);
  rt.DV.setUint32(vsLin + 24, 0xdeadbeef, true);
  rt.DV.setUint32(vsLin + 28, 0x7ffffff0, true);
  rt.DV.setUint32(vsLin + 32, 0x1000, true);
  let strLoads = 0;
  const origLoadStr = rt.lin_load_str;
  rt.lin_load_str = (...args) => { strLoads++; return origLoadStr(...args); };
  const vs2 = rt.vec_realloc(vs, 4, 8, 12, 4);
  rt.lin_load_str = origLoadStr;
  // Exactly 1 live `lin_load_str` call (detaching valid slot 0); 0 calls on unmaterialized slot 1 or garbage slot 2.
  assert.equal(strLoads, 1);
  assert.equal(rt.lin_is_live(vsLin), false);
  assert.equal(vs2.buf[0].tag, 7);
  assert.equal(vs2.buf[0].text, "hello");
  assert.equal(vs2.buf[1].tag, 88);
  assert.equal(vs2.buf[1].text, "hello");
});

test("Pass 19 P0-2: stacked/direct restruct views preserve fields and leaves in place, expose, and toLinear", () => {
  const rt = loadRuntime();
  rt.lin_init();

  // (a) aggregateView over restruct
  const a1 = [{ x: 0x11223344, y: 0x55667788 }, { x: 1, y: 2 }];
  const pb1 = rt.restruct({ buf: a1, off: 0 }, ALT_SPEC_NO_LEAVES);
  const p2 = rt.unscale(rt.scale(pb1, 8, undefined, undefined, ALT_S_LEAVES), 4, null, undefined, TWO_U16_LEAVES);
  const l2 = rt.to_linear({ buf: p2.buf[0], off: "b", fo: 2 }, 2, "u16");
  assert.equal(rt.DV.getUint16(l2, true), 0x1122);
  rt.DV.setUint16(l2, 0x9999, true);
  assert.equal(a1[0].x >>> 0, 0x99993344);
  rt._free_promoted(a1);
  assert.equal(rt.lin_is_live(l2 - 2), false);

  // (b) wrap over restruct field
  const a2 = [{ x: 111, y: 222 }, { x: 333, y: 444 }];
  const pb2 = rt.restruct({ buf: a2, off: 0 }, ALT_SPEC_NO_LEAVES);
  const pw = rt.wrap({ buf: pb2.buf[0], off: "q", fo: 4, fs: 8, fl: ALT_S_LEAVES }, ["v"], undefined, "u32");
  const wAddr = rt.expose({ buf: pw.buf[0], off: "v", fo: 0 }, 4, "u32");
  assert.equal(rt.from_addr(wAddr, 4, "u32").buf[rt.from_addr(wAddr, 4, "u32").off], 222);
  assert.equal(rt.from_addr(wAddr + 4, 4, "u32").buf[rt.from_addr(wAddr + 4, 4, "u32").off], 333);

  // (c) stacked restruct(restruct([S; 2]))
  const a3 = [{ x: 111, y: 222 }, { x: 333, y: 444 }];
  const pb3a = rt.restruct({ buf: a3, off: 0 }, ALT_SPEC_NO_LEAVES);
  const pb3b = rt.restruct(pb3a, { from: "AltS", to: "AltS2", size: 8, step: 8, fields: { u: [["p"]], v: [["q"]] } });
  const vAddr = rt.expose({ buf: pb3b.buf[0], off: "v", fo: 4, fs: 8, fl: ALT_S2_LEAVES }, 4, "u32");
  assert.equal(rt.from_addr(vAddr, 4, "u32").buf[rt.from_addr(vAddr, 4, "u32").off], 222);
  assert.equal(rt.from_addr(vAddr + 4, 4, "u32").buf[rt.from_addr(vAddr + 4, 4, "u32").off], 333);

  // (d) direct restruct expose
  const a4 = [{ x: 111, y: 222 }, { x: 333, y: 444 }];
  const pb4 = rt.restruct({ buf: a4, off: 0 }, ALT_SPEC_NO_LEAVES);
  const dAddr = rt.expose(pb4, 8, undefined, ALT_S_LEAVES);
  assert.equal(rt.from_addr(dAddr, 4, "u32").buf[rt.from_addr(dAddr, 4, "u32").off], 111);
  assert.equal(rt.from_addr(dAddr + 4, 4, "u32").buf[rt.from_addr(dAddr + 4, 4, "u32").off], 222);

  // (e) ByteSlot over restruct -> to_linear
  const a5 = [{ x: 111, y: 222 }, { x: 333, y: 444 }];
  const pb5 = rt.restruct({ buf: a5, off: 0 }, ALT_SPEC_NO_LEAVES);
  const bs5 = rt.scale(pb5, 8, undefined, undefined, ALT_S_LEAVES);
  const l5 = rt.to_linear(bs5, 4);
  assert.equal(rt.DV.getUint32(l5, true), 111);
  assert.equal(rt.DV.getUint32(l5 + 4, true), 222);
  rt.DV.setUint32(l5 + 4, 999, true);
  assert.equal(a5[0].y, 999);
  rt._free_promoted(a5);
  assert.equal(rt.lin_is_live(l5), false);
});

test("Pass 19 P0-3, P0-4 & P0-5: nested restruct structs, restruct ref without fl, and promoteAggregate on unpinned field", () => {
  const rt = loadRuntime();
  rt.lin_init();

  // P0-3(a): renamed nested struct inside restruct
  const a1 = [{ head: 10, inner: { x: 111, y: 222 } }, { head: 20, inner: { x: 333, y: 444 } }];
  const pb1 = rt.restruct({ buf: a1, off: 0 }, OUTER_RENAMED_SPEC);
  const sub1 = rt._pin(pb1.buf[0], "sub", 4, 12, OUTER_B_LEAVES);
  const qAddr = rt.expose({ buf: sub1, off: "q", fo: 4, fs: 8, fl: ALT_S_LEAVES }, 4, "u32");
  const baseAddr = rt.expose({ buf: a1, off: 0 }, 12, undefined, OUTER_A_LEAVES);
  assert.equal(qAddr, baseAddr + 8);
  assert.equal(rt.from_addr(qAddr, 4, "u32").buf[rt.from_addr(qAddr, 4, "u32").off], 222);
  const lq1 = rt.to_linear({ buf: sub1, off: "q", fo: 4, fs: 8, fl: ALT_S_LEAVES }, 4, "u32");
  assert.equal(rt.DV.getUint32(lq1, true), 222);
  assert.equal(rt.DV.getUint32(lq1 + 4, true), 20);
  rt.DV.setUint32(lq1, 999, true);
  assert.equal(a1[0].inner.y, 999);
  rt._free_promoted(a1);
  assert.equal(rt.lin_is_live(lq1 - 8), false);

  // P0-3(b): same-named nested struct inside restruct
  const a2 = [{ head: 10, inner: { x: 111, y: 222 } }, { head: 20, inner: { x: 333, y: 444 } }];
  const pb2 = rt.restruct({ buf: a2, off: 0 }, OUTER_SAME_SPEC);
  const sub2 = rt._pin(pb2.buf[0], "sub", 4, 12, OUTER_BS_LEAVES);
  const ly2 = rt.to_linear({ buf: sub2, off: "y", fo: 4, fs: 8, fl: S_LEAVES }, 4, "u32");
  assert.equal(rt.DV.getUint32(ly2, true), 222);
  assert.equal(rt.DV.getUint32(ly2 + 4, true), 20);
  rt.DV.setUint32(ly2, 777, true);
  assert.equal(a2[0].inner.y, 777);
  rt._free_promoted(a2);
  assert.equal(rt.lin_is_live(ly2 - 8), false);

  // P0-4: restruct field reference without fl -> expose and to_linear
  const a3 = [{ x: 111, y: 222 }, { x: 333, y: 444 }];
  const pb3 = rt.restruct({ buf: a3, off: 0 }, ALT_SPEC);
  const refQ = { buf: pb3.buf[0], off: "q", fo: 4 };
  const rqAddr = rt.expose(refQ, 4, "u32");
  assert.equal(rt.from_addr(rqAddr, 4, "u32").buf[rt.from_addr(rqAddr, 4, "u32").off], 222);
  assert.equal(rt.from_addr(rqAddr + 4, 4, "u32").buf[rt.from_addr(rqAddr + 4, 4, "u32").off], 333);
  const lq3 = rt.to_linear(refQ, 4, "u32");
  assert.equal(rt.DV.getUint32(lq3, true), 222);
  assert.equal(rt.DV.getUint32(lq3 + 4, true), 333);
  rt.DV.setUint32(lq3 + 4, 888, true);
  assert.equal(a3[1].x, 888);
  rt._free_promoted(a3);
  assert.equal(rt.lin_is_live(lq3 - 4), false);

  // P0-5: promoteAggregate on unpinned Box<HolderS>.inner -> restruct -> to_linear (zero leak + container_of)
  const b = rt.box_new({ head: 99, inner: { x: 10, y: 20 } });
  const fieldSlot = { buf: b.buf[0], off: "inner", fo: 4, fs: 12, fl: HOLDER_S_LEAVES };
  const pb5 = rt.restruct(fieldSlot, ALT_SPEC);
  const lq5 = rt.to_linear({ buf: pb5.buf[0], off: "q", fo: 4, fs: 8, fl: ALT_S_LEAVES }, 4, "u32");
  assert.equal(rt.DV.getUint32(lq5 - 8, true), 99);
  rt.DV.setUint32(lq5, 555, true);
  assert.equal(b.buf[0].inner.y, 555);
  rt.dealloc(b, 12, 4);
  assert.equal(rt.lin_is_live(lq5 - 8), false);

  // Box<[OuterA; 2]> -> unwindow -> restruct -> to_linear -> dealloc via unwindowed inner array (zero leak)
  const ba = rt.box_new([
    { head: 10, inner: { x: 111, y: 222 } },
    { head: 20, inner: { x: 333, y: 444 } },
  ]);
  const arrRef = rt.array_ref(ba, 2, 12);
  const pba = rt.restruct({ buf: arrRef, off: 0 }, OUTER_RENAMED_SPEC);
  const subBa = rt._pin(pba.buf[0], "sub", 4, 12, OUTER_B_LEAVES);
  const lqBa = rt.to_linear({ buf: subBa, off: "q", fo: 4, fs: 8, fl: ALT_S_LEAVES }, 4, "u32");
  rt.DV.setUint32(lqBa, 999, true);
  assert.equal(ba.buf[0][0].inner.y, 999);
  rt.dealloc(rt.scale(rt.unwindow(ba, 2, 12), 12, undefined, undefined, OUTER_A_LEAVES), 24, 4);
  assert.equal(rt.lin_is_live(lqBa - 8), false);
});

test("Pass 19 P0-6, P0-7, P1-1..P1-5 & P2-1..P2-2: unscale typed leaves, window string key/es, dangling roundtrip/chunk_slice/offset_from, thin aggregate, wrap ByteSlot", () => {
  const rt = loadRuntime();

  // P0-6(a): S -> SRev, S -> SF32, Outer(inner: S) -> SF32
  const s1 = [{ x: 0x3f800000, y: 222 }];
  const rev = rt.unscale(rt.scale({ buf: s1, off: 0 }, 8, undefined, undefined, S_LEAVES), 8, () => ({ y: 0, x: 0 }), undefined, SREV_LEAVES);
  assert.equal(rev.buf[rev.off].y, 0x3f800000);
  assert.equal(rev.buf[rev.off].x, 222);
  const sf = rt.unscale(rt.scale({ buf: s1, off: 0 }, 8, undefined, undefined, S_LEAVES), 8, () => ({ x: 0, y: 0 }), undefined, SF32_LEAVES);
  assert.equal(sf.buf[sf.off].x, 1.0);
  assert.equal(sf.buf[sf.off].y, 222);
  const out = [{ inner: { x: 0x3f800000, y: 222 }, z: 7 }];
  const osf = rt.unscale(rt.scale({ buf: out, off: 0 }, 12, undefined, undefined, OUTER_S_LEAVES), 8, () => ({ x: 0, y: 0 }), undefined, SF32_LEAVES);
  assert.equal(osf.buf[osf.off].x, 1.0);
  assert.equal(osf.buf[osf.off].y, 222);

  // P0-6(b): uninitialized Vec<S> slot written via AltS view
  const vs = rt.vec_alloc(2);
  const pa = rt.unscale(rt.scale(vs, 8, undefined, undefined, S_LEAVES), 8, () => ({ p: 0, q: 0 }), undefined, ALT_S_LEAVES);
  rt._put(pa.buf, pa.off, { p: 111, q: 222 });
  assert.equal(vs.buf[0].x, 111);
  assert.equal(vs.buf[0].y, 222);

  // P0-7: rt.window over struct field string key
  const h = { head: 1, x: 0x11223344, y: 0x55667788 };
  const wField = rt.window({ buf: h, off: "x", fo: 4, fs: 12 }, 1, "u32");
  assert.deepEqual(Array.from(rt.read_array(wField, 1)), [0x11223344]);
  assert.equal(rt.array_ref(wField, 1)[0], 0x11223344);
  rt.write_array(wField, [0x99887766]);
  assert.equal(h.x, 0x99887766);

  // P1-1 & P2-1: dangling u32 -> u8 -> u32 roundtrip + is_null + offset_from
  const d4 = rt._dangling(4);
  const p1 = rt.offset(d4, 1, 4);
  const back = rt.unscale(rt.scale(p1, 4, "u32"), 4, null, "u32");
  assert.equal(rt.addr(back, 4), rt.addr(p1, 4));
  const p0 = rt.unscale(rt.offset(rt.scale(p1, 4, "u32"), -8, 1), 4, null, "u32");
  assert.equal(rt.addr(p0, 4), 0);
  assert.equal(rt.ptr_eq(p0, 0), true);
  assert.equal(rt.offset_from(p1, d4, 4), 1);

  // P1-2: chunk_slice(width=0) over offset dangling pointer
  const csDang = rt.chunk_slice(p1, 2, 0, 4, "u32");
  assert.equal(rt.addr(csDang, 1), rt.addr(p1, 4));
  assert.equal(rt.ptr_eq(csDang, p1), true);

  // P1-3: rt.thin and to_linear (-Copt-level=3 ByteSet) on zero-width chunk_slice cast to TwoU16
  const a32 = [0x11223344, 0x55667788];
  const csU32 = rt.chunk_slice({ buf: a32, off: 0 }, 2, 0, 4, "u32");
  const tAgg = rt.thin({ buf: csU32.buf, off: 0 }, 4, { a: 0, b: 0 }, undefined, TWO_U16_LEAVES);
  assert.equal(tAgg.buf[tAgg.off].a, 0x3344);
  assert.equal(tAgg.buf[tAgg.off].b, 0x1122);
  rt.lin_init();
  const lCs = rt.to_linear({ buf: csU32.buf, off: 0 }, 2);
  assert.equal(rt.DV.getUint16(lCs, true), 0x3344);
  assert.equal(rt.DV.getUint16(lCs + 2, true), 0x1122);
  const blkCs = rt._blocks.get(a32);
  if (blkCs?.linear !== undefined && rt.lin_is_live(blkCs.linear)) rt.lin_dealloc(blkCs.linear, blkCs.bytes, 4);

  // P1-5: rt.wrap over offset struct-field ByteSlot (to === null)
  const hf = { a: 10, b: 20 };
  const pFieldPlus1 = rt.offset({ buf: hf, off: "a", fo: 0, fs: 8 }, 1, 4);
  const pw = rt.wrap(pFieldPlus1, ["v"], undefined, "u32");
  const pw0 = rt.offset(pw, -1, 4);
  assert.equal(pw0.buf[pw0.off].v, 10);
  assert.equal(rt.ptr_eq(pw0, { buf: hf, off: "a", fo: 0, fs: 8 }), true);

  // P2-2: rt.window(p, 0) without kind preserves aggregate array element stride
  const aS = [{ x: 1, y: 2 }, { x: 3, y: 4 }];
  const baseA = rt.addr({ buf: aS, off: 0 }, 8);
  const pw0Agg = rt.window({ buf: aS, off: 1 }, 0, 8);
  assert.equal(rt.addr(pw0Agg, 1), baseA + 8);
});
