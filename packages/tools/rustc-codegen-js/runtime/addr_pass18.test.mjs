import test from "node:test";
import assert from "node:assert/strict";
import { loadRuntime } from "./testing.mjs";

const S_LEAVES = [[0, ["x"], "u32"], [4, ["y"], "u32"]];
const ALT_S_LEAVES = [[0, ["p"], "u32"], [4, ["q"], "u32"]];
const TWO_U16_LEAVES = [[0, ["a"], "u16"], [2, ["b"], "u16"]];
const FOUR_U8_LEAVES = [[0, ["b"], "u8", 4]];
const ARR_WRAP_LEAVES = [
  [0, ["arr", 0, "x"], "u32"],
  [4, ["arr", 0, "y"], "u32"],
  [8, ["arr", 1, "x"], "u32"],
  [12, ["arr", 1, "y"], "u32"],
];
const HOLDER_LEAVES = [[0, ["head"], "u32"], [4, ["x"], "u32"], [8, ["y"], "u32"]];
const WITH_STR_LEAVES = [[0, ["tag"], "u32"], [4, ["text"], "str"]];
const ALT_SPEC = { from: "S", to: "AltS", size: 8, step: 8, fields: { p: [["x"]], q: [["y"]] } };

test("Pass 18 P0-1: toLinear over restruct and aggregateView on [S; 2] preserves objects and promotes coherently", () => {
  const rt = loadRuntime();
  rt.lin_init();

  // restruct over [S; 2] at .p (offset 0) and .q (offset 4)
  const a1 = [{ x: 111, y: 222 }, { x: 333, y: 444 }];
  const pb1 = rt.restruct({ buf: a1, off: 0 }, ALT_SPEC);
  const pp1 = { buf: pb1.buf[0], off: "p", fo: 0, fs: 8, fl: ALT_S_LEAVES };
  const pq1 = { buf: pb1.buf[0], off: "q", fo: 4, fs: 8, fl: ALT_S_LEAVES };
  const lp1 = rt.to_linear(pp1, 4, "u32");
  const lq1 = rt.to_linear(pq1, 4, "u32");
  assert.equal(lq1 - lp1, 4);
  assert.equal(rt.DV.getUint32(lp1, true), 111);
  assert.equal(rt.DV.getUint32(lp1 + 4, true), 222);
  assert.equal(rt.DV.getUint32(lq1, true), 222);
  assert.equal(rt.DV.getUint32(lq1 + 4, true), 333);
  assert.equal(typeof a1[0], "object");
  assert.equal(a1[0].x, 111);
  rt.DV.setUint32(lq1, 777, true);
  rt.DV.setUint32(lq1 + 4, 888, true);
  assert.equal(a1[0].y, 777);
  assert.equal(a1[1].x, 888);
  rt._free_promoted(a1);
  assert.equal(rt.lin_is_live(lp1), false);

  // aggregateView (*mut TwoU16) over [S; 2] at .a (offset 0) and .b (offset 2)
  const a2 = [{ x: 0x11223344, y: 0x55667788 }, { x: 0x99aabbcc, y: 0xddeeff00 }];
  const bs2 = rt.scale({ buf: a2, off: 0 }, 8, undefined, undefined, S_LEAVES);
  const p2 = rt.unscale(bs2, 4, null, undefined, TWO_U16_LEAVES);
  const pa2 = { buf: p2.buf[0], off: "a", fo: 0, fs: 4, fl: TWO_U16_LEAVES };
  const pb2 = { buf: p2.buf[0], off: "b", fo: 2, fs: 4, fl: TWO_U16_LEAVES };
  const la2 = rt.to_linear(pa2, 2, "u16");
  const lb2 = rt.to_linear(pb2, 2, "u16");
  assert.equal(lb2 - la2, 2);
  assert.equal(rt.DV.getUint16(la2, true), 0x3344);
  assert.equal(rt.DV.getUint16(lb2, true), 0x1122);
  rt.DV.setUint16(lb2, 0x9999, true);
  assert.equal(a2[0].x >>> 0, 0x99993344);
  rt._free_promoted(a2);
  assert.equal(rt.lin_is_live(la2), false);
});

test("Pass 18 P0-2: _unwrap_struct_view accumulates array-element offsets for _struct_views arrays", () => {
  const rt = loadRuntime();
  rt.lin_init();

  // ArrWrap { arr: [S; 2] } over [u32; 6] -> &raw mut (*paw).arr[1].y
  const raw6 = [10, 20, 30, 40, 50, 60];
  const paw = rt.unscale(rt.scale({ buf: raw6, off: 0 }, 4, "u32"), 16, null, undefined, ARR_WRAP_LEAVES);
  const py = { buf: paw.buf[0].arr[1], off: "y", fo: 4 };
  const ly = rt.to_linear(py, 4, "u32");
  assert.equal(rt.DV.getUint32(ly, true), 40);
  rt.DV.setUint32(ly, 4040, true);
  assert.equal(raw6[1], 20);
  assert.equal(raw6[3], 4040);
  rt._free_promoted(raw6);
  const blk6 = rt._blocks.get(raw6);
  if (blk6?.linear !== undefined && rt.lin_is_live(blk6.linear)) rt.lin_dealloc(blk6.linear, blk6.bytes, 4);

  // FourU8 { b: [u8; 4] } over [u32; 3] -> &raw mut (*p4).b[2] (both toLinear and expose)
  const a3 = [0x11223344, 0x55667788, 0x99aabbcc];
  const p4 = rt.unscale(rt.scale({ buf: a3, off: 0 }, 4, "u32"), 4, null, undefined, FOUR_U8_LEAVES);
  const pb2 = { buf: p4.buf[0].b, off: 2 };
  const addr2 = rt.expose(pb2, 1, "u8");
  const rd2 = rt.from_addr(addr2, 1, "u8");
  assert.equal(rd2.buf[rd2.off], 0x22);
  const l2 = rt.to_linear(pb2, 1, "u8");
  assert.equal(rt.U8[l2], 0x22);
  rt.U8[l2] = 0xee;
  assert.equal(a3[0] >>> 0, 0x11ee3344);
  rt._free_promoted(a3);
  const blk3 = rt._blocks.get(a3);
  if (blk3?.linear !== undefined && rt.lin_is_live(blk3.linear)) rt.lin_dealloc(blk3.linear, blk3.bytes, 4);
});

test("Pass 18 P0-3 & P3-1: expose preserves delta/of for TwoU16.b over struct field, restruct over [S; 2], and stacked wrap(aggregateView)", () => {
  const rt = loadRuntime();

  // P0-3(a): TwoU16.b over Holder.x (with opaque / unexposed root, container_of offset stays exact)
  const h = { head: 0xdeadbeef, x: 0x11223344, y: 0x55667788 };
  const hx = { buf: h, off: "x", fo: 4, fs: 12 };
  const p2 = rt.unscale(rt.scale(hx, 4, "u32"), 4, null, undefined, TWO_U16_LEAVES);
  const p2b = { buf: p2.buf[0], off: "b", fo: 2, fs: 4, fl: TWO_U16_LEAVES };
  const bAddr = rt.expose(p2b, 2, "u16");
  const rdB = rt.from_addr(bAddr, 2, "u16");
  assert.equal(rdB.buf[rdB.off], 0x1122);
  rdB.buf[rdB.off] = 0x9999;
  assert.equal(h.x >>> 0, 0x99993344);
  const rdX = rt.from_addr(bAddr - 2, 4, "u32");
  assert.equal(rdX.buf[rdX.off] >>> 0, 0x99993344);

  // P0-3(b): restruct over [S; 2] exposing (*pb).p and (*pb).q
  const aS = [{ x: 111, y: 222 }, { x: 333, y: 444 }];
  const pb = rt.restruct({ buf: aS, off: 0 }, ALT_SPEC);
  const qAddr = rt.expose({ buf: pb.buf[0], off: "q", fo: 4, fs: 8, fl: ALT_S_LEAVES }, 4, "u32");
  const rdQ = rt.from_addr(qAddr, 4, "u32");
  assert.equal(rdQ.buf[rdQ.off], 222);
  const rdNext = rt.from_addr(qAddr + 4, 4, "u32");
  assert.equal(rdNext.buf[rdNext.off], 333);
  const rdP = rt.from_addr(qAddr - 4, 4, "u32");
  assert.equal(rdP.buf[rdP.off], 111);

  const aS2 = [{ x: 111, y: 222 }, { x: 333, y: 444 }];
  const pb2 = rt.restruct({ buf: aS2, off: 0 }, ALT_SPEC);
  const pAddr = rt.expose({ buf: pb2.buf[0], off: "p", fo: 0, fs: 8, fl: ALT_S_LEAVES }, 4, "u32");
  assert.equal(rt.from_addr(pAddr, 4, "u32").buf[rt.from_addr(pAddr, 4, "u32").off], 111);
  assert.equal(rt.from_addr(pAddr + 4, 4, "u32").buf[rt.from_addr(pAddr + 4, 4, "u32").off], 222);

  // P3-1: stacked wrap(aggregateView)
  const a32 = [0x11223344, 0x55667788];
  const agg = rt.unscale(rt.scale({ buf: a32, off: 0 }, 4, "u32"), 4, null, undefined, TWO_U16_LEAVES);
  const wrapped = rt.wrap({ buf: agg.buf[0], off: "b", fo: 2 }, ["v"], undefined, "u16");
  const wAddr = rt.expose({ buf: wrapped.buf[0], off: "v", fo: 0 }, 2, "u16");
  const rdW = rt.from_addr(wAddr, 2, "u16");
  assert.equal(rdW.buf[rdW.off], 0x1122);
});

test("Pass 18 P1-1 & P1-2: zero-width chunk_slice recast, shiftOrigin leaves, thin ctor, nested _origin & ByteSlot field expose", () => {
  const rt = loadRuntime();

  // P1-1: recast on zero-width chunk_slice over [u32; 2], ByteSlot, and [S; 2]
  const a32 = [0x11223344, 0x55667788];
  const csU32 = rt.chunk_slice({ buf: a32, off: 0 }, 2, 0, 4, "u32");
  const r32 = rt.recast({ buf: csU32.buf, off: 0 }, undefined, "u32");
  assert.equal(r32.buf[r32.off], 0x11223344);
  const r8 = rt.recast({ buf: csU32.buf, off: 0 }, undefined, "u8");
  assert.equal(r8.buf[r8.off], 0x44);
  assert.equal(r8.buf[r8.off + 1], 0x33);

  const bs1 = rt.offset(rt.scale({ buf: a32, off: 0 }, 4, "u32"), 1, 1);
  const csBs = rt.chunk_slice(bs1, 2, 0, 1, "u8");
  const rb8 = rt.recast({ buf: csBs.buf, off: 0 }, undefined, "u8");
  assert.equal(rb8.buf[rb8.off], 0x33);

  const aS = [{ x: 111, y: 222 }, { x: 333, y: 444 }];
  const csS0 = rt.chunk_slice({ buf: aS, off: 0 }, 2, 0, 8, undefined, S_LEAVES);
  const rs32 = rt.recast({ buf: csS0.buf, off: 0 }, undefined, "u32");
  assert.equal(rs32.buf[rs32.off], 111);
  assert.equal(rs32.buf[rs32.off + 1], 222);

  // P1-1: shiftOrigin preserves _origin_kind/_origin_leaves for rt.thin(rt.offset(csS0, 4, 1), 4, null, "u32")
  const shifted = rt.thin(rt.offset({ buf: csS0.buf, off: 0 }, 4, 1), 4, null, "u32");
  assert.equal(shifted.buf[shifted.off], 222);

  // P1-1: rt.thin on zeroed fresh heap chunk_slice with ctor when kind === undefined
  const zRaw = rt.alloc_zeroed(8, 4);
  const csZ = rt.chunk_slice(zRaw, 2, 0, 1, "u8");
  const tZ = rt.thin({ buf: csZ.buf, off: 0 }, 4, () => ({ a: 0, b: 0 }));
  assert.deepEqual(tZ.buf[0], { a: 0, b: 0 });
  assert.deepEqual(tZ.buf[1], { a: 0, b: 0 });
  rt.dealloc(tZ, 8, 4);

  // P1-2: expose of zero-width chunk_slice over non-zero ByteSlot of struct field
  const h = { head: 0xdeadbeef, x: 0x11223344, y: 0x55667788 };
  const pu8_1 = rt.offset(rt.scale({ buf: h, off: "x", fo: 4, fs: 12 }, 4, "u32"), 1, 1);
  const csField = rt.chunk_slice(pu8_1, 2, 0, 1, "u8");
  const fAddr = rt.expose({ buf: csField.buf, off: 0 }, 0);
  const rdF = rt.from_addr(fAddr, 1, "u8");
  assert.equal(rdF.buf[rdF.off], 0x33);
  const rdF0 = rt.from_addr(fAddr - 1, 4, "u32");
  assert.equal(rdF0.buf[rdF0.off], 0x11223344);

  // P1-2: nested zero-width chunk_slice expose
  const csInner = rt.chunk_slice({ buf: a32, off: 0 }, 2, 0, 4, "u32");
  const csOuter = rt.chunk_slice({ buf: csInner.buf, off: 0 }, 2, 0, 1, "u8");
  const nAddr = rt.expose({ buf: csOuter.buf, off: 0 }, 0);
  assert.equal(rt.from_addr(nAddr, 1, "u8").buf[rt.from_addr(nAddr, 1, "u8").off], 0x44);
  assert.equal(rt.from_addr(nAddr + 1, 1, "u8").buf[rt.from_addr(nAddr + 1, 1, "u8").off], 0x33);
});

test("Pass 18 P1-3: dangling pointer ptr_eq, ptr_cmp, chained offset, ByteSlot, and 32-bit wrap", () => {
  const rt = loadRuntime();
  const d4 = rt._dangling(4);
  const pU32_1 = rt.offset(d4, 1, 4);
  const pU32_2 = rt.offset(d4, 2, 4);
  const pS_1 = rt.offset(d4, 1, 8);
  assert.equal(rt.ptr_eq(pU32_1, pS_1), false);
  assert.equal(rt.ptr_eq(pU32_2, pS_1), true);
  assert.equal(rt.ptr_cmp(pU32_1, pS_1, 1), -1);
  assert.equal(rt.ptr_cmp(pS_1, pU32_1, 1), 1);
  assert.equal(rt.ptr_cmp(pU32_2, pS_1, 1), 0);

  // Chained offset with different element sizes (direct and via aggregate scale -> ByteSlot)
  const chained = rt.offset(rt.offset(d4, 1, 8), 2, 1);
  assert.equal(rt.addr(chained, 1), 14);
  assert.equal(rt.ptr_eq(chained, 14), true);
  const chainedScale = rt.offset(rt.scale(rt.offset(d4, 1, 8), 8, undefined, undefined, S_LEAVES), 2, 1);
  assert.equal(rt.addr(chainedScale, 1), 14);
  assert.equal(rt.ptr_eq(chainedScale, 14), true);

  // ByteSlot over dang4
  const bsDang = rt.offset(rt.scale(d4, 4, "u32"), 6, 1);
  assert.equal(rt.ptr_eq(bsDang, 10), true);
  assert.equal(rt.addr(bsDang, 1), 10);

  // 32-bit wrap on wrapping_sub
  const wrapped = rt.offset(d4, -2, 4);
  assert.equal(rt.addr(wrapped, 4), 0xfffffffc);
  assert.equal(rt.ptr_eq(wrapped, 0xfffffffc), true);
  assert.equal(rt.ptr_cmp(wrapped, d4, 4), 1);
});

test("Pass 18 P2-1 & P3-1: detachRealloc / vec_realloc skip lazy spare-slot getters & isOtherLive uses _valid_box", () => {
  const rt = loadRuntime();
  rt.lin_init();

  // P2-1a: promoted Vec<WithStr> with garbage spare capacity -> vec_realloc does not crash
  const v = rt.vec_alloc(4);
  v.buf[0] = { tag: 7, text: "hello" };
  const vAddr = rt.expose(v, 12, undefined, WITH_STR_LEAVES);
  const vLin = rt.lin_from_addr(vAddr, 4);
  // Poison spare slot 1 with invalid str pointer/len
  rt.DV.setUint32(vLin + 12, 0xdeadbeef, true);
  rt.DV.setUint32(vLin + 16, 0x7ffffff0, true);
  rt.DV.setUint32(vLin + 20, 0x1000, true);
  let strLoads = 0;
  const origLoadStr = rt.lin_load_str;
  rt.lin_load_str = (...args) => { strLoads++; return origLoadStr(...args); };
  const grown = rt.vec_realloc(v, 4, 8, 12, 4);
  rt.lin_load_str = origLoadStr;
  // Exactly 1 live `lin_load_str` call (detaching valid slot 0); 0 calls on garbage spare slots 1..3.
  assert.equal(strLoads, 1);
  assert.equal(grown.buf[0].tag, 7);
  assert.equal(grown.buf[0].text, "hello");
  assert.equal(Object.getOwnPropertyDescriptor(grown.buf, 1).get._peek(), undefined);
  assert.equal(rt.lin_is_live(vLin), false);

  // P2-1b: promoted alloc(48, 4) retyped to WithStr with garbage spare slots -> detachRealloc does not crash
  const raw = rt.alloc(48, 4);
  const typed = rt.unscale(raw, 12, null, undefined, WITH_STR_LEAVES);
  typed.buf[0] = { tag: 9, text: "world" };
  const rAddr = rt.expose(typed, 12, undefined, WITH_STR_LEAVES);
  const rLin = rt.lin_from_addr(rAddr, 4);
  rt.DV.setUint32(rLin + 12, 0xdeadbeef, true);
  rt.DV.setUint32(rLin + 16, 0x7ffffff0, true);
  rt.DV.setUint32(rLin + 20, 0x1000, true);
  const rg = rt.realloc(typed, 48, 4, 96);
  const rgUn = rt.unscale(rg, 12, null, undefined, WITH_STR_LEAVES);
  assert.equal(rgUn.buf[0].tag, 9);
  assert.equal(rgUn.buf[0].text, "world");
  assert.equal(rt.lin_is_live(rLin), false);
  rt.dealloc(rg, 96, 4);

  // P3-1: isOtherLive handles stale _boxes cleanly (unboxed Box then retired)
  const b = rt.box_new({ TAG: "One", _0: { x: 1, y: 2 } });
  const inner = b.buf[0]._0;
  const fAddr = rt.expose({ buf: inner, off: "x", fo: 0, fs: 8 }, 4, "u32");
  assert.ok(fAddr >= rt._ADDR_BASE);
  rt.dealloc(b, 12, 4);
  // Accessing after retire must not trust stale _boxes entry
  assert.equal(rt._valid_box(b.buf[0]), undefined);
});
