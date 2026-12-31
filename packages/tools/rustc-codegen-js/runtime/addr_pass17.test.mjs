// Wave 11O Pass 17 unit regressions (P0-1, P0-2, P1-1..P1-6, P2-1):
//   P0-1: `_retire` never reads promoted Proxy arrays or lazy spare-slot getters on freed linear memory
//   P0-2 & P1-6: unified `_unwrap_struct_view` in both `toLinear` and `rt.expose`
//   P1-1: `aggregateView` exported on `rt._addr_views` (`TwoU16`, `F32Wrap`, `FourU8`, `[u32; 2]` unscale)
//   P1-2: `chunk_slice` `width === 0` `expose` on `Box<[S; 2]>`, `Box<[u32; 4]>`, and `ByteSlot` origins
//   P1-3: `chunk_slice` `width === 0` `[S; 0]` -> `*const S` `ptr::eq` / `thin` / `tail_rec` / `shiftOrigin`
//   P1-5: `ptr_eq` scaling dangling offsets by `es`
//   P2-1: `onEnumSwitch` using `_valid_box` instead of raw `_boxes.get`

import assert from "node:assert/strict";
import test from "node:test";

import { loadRuntime } from "./testing.mjs";

const S = [[0, ["x"], "u32"], [4, ["y"], "u32"]];
const WITH_STR = [[0, ["tag"], "u32"], [4, ["text"], "str"]];
const HOLDER = [[0, ["head"], "u32"], [4, ["x"], "u32"], [8, ["y"], "u32"]];
const TWO_U16 = [[0, ["a"], "u16"], [2, ["b"], "u16"]];
const F32_WRAP = [[0, ["v"], "f32"]];
const FOUR_U8 = [[0, ["b"], "u8", 4]];

test("Pass 17 P0-1: _retire never invokes Proxy traps or lazy spare-slot getters on freed linear memory", () => {
  const rt = loadRuntime();
  // Promoted Vec<&str> with spare capacity: _retire must NOT read Proxy elements
  const v = rt.alloc(32, 4);
  rt._retype(v, rt._blocks.get(v.buf), 8, null, "str");
  v.buf[0] = "hello";
  const lin = rt.to_linear(v, 4, "str");
  let strLoads = 0;
  const origLoadStr = rt.lin_load_str;
  rt.lin_load_str = (...args) => { strLoads++; return origLoadStr(...args); };
  rt.dealloc(v, 32, 4);
  rt.lin_load_str = origLoadStr;
  assert.equal(strLoads, 0, "_retire must never invoke Proxy get traps on promoted linear arrays");
  assert.equal(rt.lin_is_live(lin), false);

  // Promoted Vec<WithStr> with lazy spare-slot getters: _retire must NOT invoke getters
  const vs = rt.alloc(36, 4);
  rt._retype(vs, rt._blocks.get(vs.buf), 12, () => ({ tag: 0, text: "" }), undefined, WITH_STR);
  vs.buf[0] = { tag: 7, text: "ok" };
  const vsAddr = rt.expose(vs, 12, undefined, WITH_STR);
  const vsLin = rt.lin_from_addr(vsAddr, 4);
  let getterFired = 0;
  Object.defineProperty(vs.buf, 2, {
    enumerable: true, configurable: true,
    get: () => { getterFired++; throw new Error("lazy spare getter invoked during _retire"); },
  });
  rt.dealloc(vs, 36, 4);
  assert.equal(getterFired, 0, "_retire must never invoke lazy spare-slot getters");
  assert.equal(rt.lin_is_live(vsLin), false);
});

test("Pass 17 P0-2 & P1-6: unified _unwrap_struct_view in toLinear and rt.expose", () => {
  const rt = loadRuntime();
  // P0-2a: TripleW over Box<Holder> h.x -> to_linear promotes enclosing Box<Holder> cleanly
  const bh = rt.box_new({ head: 1, x: 10, y: 20 });
  const px = { buf: bh.buf[0], off: "x", fo: 4, fs: 12, fl: HOLDER };
  const pt = rt.wrap(px, ["out", "inner", "v"], undefined, "u32");
  const pLeaf = { buf: pt.buf[pt.off].out.inner, off: "v", fo: 0, fs: 4 };
  const lin = rt.to_linear(pLeaf, 4, "u32");
  assert.ok(lin >= 4096 && lin < rt._ADDR_BASE);
  rt.DV.setUint32(lin + 4, 777, true);
  assert.equal(bh.buf[0].y, 777);
  rt.dealloc(bh, 12, 4);
  assert.equal(rt.lin_is_live(lin - 4), false);

  // P0-2b: OuterW over [u32; 3] at index 1 -> to_linear promotes the backing array
  const a3 = [10, 20, 30];
  const po = rt.wrap({ buf: a3, off: 1 }, ["inner", "v"], undefined, "u32");
  const pLeafArr = { buf: po.buf[po.off].inner, off: "v", fo: 0, fs: 4 };
  const linA = rt.to_linear(pLeafArr, 4, "u32");
  rt.DV.setUint32(linA + 4, 999, true);
  assert.equal(a3[2], 999);

  // P1-6: exposing &raw const (*po).inner.v over a32 remembers a32's u32 layout
  const a32 = [0x11223344, 0x55667788];
  const po2 = rt.wrap({ buf: a32, off: 0 }, ["inner", "v"], undefined, "u32");
  const pV = { buf: po2.buf[po2.off].inner, off: "v", fo: 0, fs: 4 };
  const addr = rt.expose(pV, 4, "u32");
  const r0 = rt.from_addr(addr, 4, "u32");
  const r1 = rt.from_addr(addr + 4, 4, "u32");
  const rb = rt.from_addr(addr + 1, 1, "u8");
  assert.equal(r0.buf[r0.off], 0x11223344);
  assert.equal(r1.buf[r1.off], 0x55667788);
  assert.equal(rb.buf[rb.off], 0x33);
});

test("Pass 17 P1-1..P1-5 & P2-1: aggregateView export, chunk_slice Box/ByteSlot/[S;0], dangling es, onEnumSwitch", () => {
  const rt = loadRuntime();
  // P1-1: aggregateView exported on rt._addr_views; unscale scalar ByteSlot to TwoU16 / F32Wrap / FourU8
  assert.equal(typeof rt._addr_views.aggregateView, "function");
  const xBox = rt.box(0x11223344);
  const bsX = rt.scale(xBox, 4, "u32");
  const u16s = rt.unscale(bsX, 4, () => ({ a: 0, b: 0 }), undefined, TWO_U16);
  assert.equal(u16s.buf[u16s.off].a, 0x3344);
  assert.equal(u16s.buf[u16s.off].b, 0x1122);
  u16s.buf[u16s.off].a = 0x7788;
  assert.equal(xBox.buf[0], 0x11227788);

  const f32w = rt.unscale(rt.scale(rt.box(0x3f800000), 4, "u32"), 4, () => ({ v: 0 }), undefined, F32_WRAP);
  assert.equal(f32w.buf[f32w.off].v, 1.0);

  const fourB = rt.unscale(bsX, 4, () => ({ b: [0, 0, 0, 0] }), undefined, FOUR_U8);
  assert.equal(fourB.buf[fourB.off].b[0], 0x88);
  assert.equal(fourB.buf[fourB.off].b[3], 0x11);

  // P1-2: chunk_slice width=0 expose on ByteSlot, Box<[S; 2]>, and Box<[u32; 4]>
  const a32 = [0x11223344, 0x55667788];
  const pu8_1 = rt.offset(rt.scale({ buf: a32, off: 0 }, 4, "u32"), 1, 1);
  const csBs = rt.chunk_slice(pu8_1, 2, 0, 1, "u8");
  const bsAddr = rt.expose({ buf: csBs.buf, off: 0 }, 0);
  const rdBs = rt.from_addr(bsAddr, 1, "u8");
  assert.equal(rdBs.buf[rdBs.off], 0x33);

  const bS = rt.box_new([{ x: 11, y: 22 }, { x: 33, y: 44 }]);
  const csBoxS = rt.chunk_slice({ buf: bS.buf[0], off: 1 }, 2, 0, 8, undefined, S);
  const bSAddr = rt.expose({ buf: csBoxS.buf, off: 0 }, 0);
  const rdBS = rt.from_addr(bSAddr, 4, "u32");
  assert.equal(rdBS.buf[rdBS.off], 33);
  const rdBS0 = rt.from_addr(bSAddr - 8, 4, "u32");
  assert.equal(rdBS0.buf[rdBS0.off], 11);
  rt.dealloc(bS, 16, 4);

  const bU = rt.box_new([10, 20, 30, 40]);
  const csBoxU = rt.chunk_slice({ buf: bU.buf[0], off: 2 }, 2, 0, 4, "u32");
  const bUAddr = rt.expose({ buf: csBoxU.buf, off: 0 }, 0);
  const rdBU = rt.from_addr(bUAddr, 4, "u32");
  assert.equal(rdBU.buf[rdBU.off], 30);
  rt.dealloc(bU, 16, 4);

  // P1-3: chunk_slice width=0 [S; 0] cast to *const S via thin & tail_rec & bare-object shiftOrigin
  const aS = [{ x: 1, y: 2 }, { x: 3, y: 4 }];
  const bare0 = rt.tail_rec({ buf: aS, off: 0 }, 8);
  const csS0 = rt.chunk_slice(bare0, 2, 0, 8, undefined, S);
  assert.equal(rt.tail_rec(csS0, 8), csS0);
  const p0 = rt.thin(csS0, 8, { x: 0, y: 0 });
  const p1 = { buf: p0.buf, off: p0.off + 1 };
  assert.equal(rt.ptr_eq(p0, { buf: aS, off: 0 }), true);
  assert.equal(rt.ptr_eq(p1, { buf: aS, off: 1 }), true);
  assert.equal(p0.buf[p0.off].x, 1);
  assert.equal(p1.buf[p1.off].x, 3);
  const csBareShift = rt.erase({ buf: csS0.buf, off: 1 }, 8);
  assert.equal(rt.ptr_eq(csBareShift, { buf: aS, off: 1 }), true);

  // P1-5: dangling pointer offset scaling by es in ptr_eq
  const d4Plus1 = rt.offset(rt._dangling(4), 1, 4);
  assert.equal(rt.ptr_eq(rt.erase(d4Plus1, 4), rt.erase(rt._dangling(8), 8)), true);
  assert.equal(rt.ptr_eq(rt.erase(d4Plus1, 4), 5), false);
  assert.equal(rt.ptr_eq(d4Plus1, 8), true);
  assert.equal(rt.ptr_eq(d4Plus1, 5), false);

  // P1-2 (-Copt-level=3): window(..., 0) wrapping zero-width chunk_slice still exposes _origin layout
  const a32w = [0x11223344, 0x55667788];
  const csWin = rt.chunk_slice(rt.offset(rt.scale({ buf: a32w, off: 0 }, 4, "u32"), 1, 1), 2, 0, 1, "u8");
  const wAddr = rt.expose(rt.window({ buf: csWin.buf, off: 0 }, 0, "u8"), 1);
  assert.equal(rt.from_addr(wAddr, 1, "u8").buf[rt.from_addr(wAddr, 1, "u8").off], 0x33);
  assert.equal(rt.from_addr(wAddr - 1, 4, "u32").buf[rt.from_addr(wAddr - 1, 4, "u32").off], 0x11223344);

  // P1-2 (-Copt-level=3): window(recast(zero-width chunk_slice)) over Box<[u32; 4]> preserves subBuf
  const bUw = rt.box_new([10, 20, 30, 40]);
  const csUw = rt.chunk_slice(rt.offset(rt.slice_ptr(rt.unwindow_slice(rt.array_ref(bUw, 4, "u32"), 4, 4, "u32"), "u32"), 2, 4), 2, 0, 4, "u32");
  const uwAddr = rt.expose(rt.window(rt.recast(rt.slice_ptr(csUw), undefined, "u32"), 0, "u32"), 1);
  assert.equal(rt.from_addr(uwAddr, 4, "u32").buf[rt.from_addr(uwAddr, 4, "u32").off], 30);
  assert.equal(rt.from_addr(uwAddr + 4, 4, "u32").buf[rt.from_addr(uwAddr + 4, 4, "u32").off], 40);
  rt.dealloc(bUw, 16, 4);

  // P1-3 (-Copt-level=3): linAddr/to_linear unwraps linear-backed zero-width chunk_slice
  rt.lin_init();
  const linBuf = rt.lin_alloc(16, 4);
  rt.DV.setUint32(linBuf, 11, true);
  rt.DV.setUint32(linBuf + 8, 33, true);
  const csLin = rt.chunk_slice(linBuf, 2, 0, 8, undefined, S);
  assert.equal(rt.lin_addr({ buf: csLin.buf, off: 0 }), linBuf);
  assert.equal(rt.to_linear({ buf: csLin.buf, off: 0 }, 4), linBuf);
  rt.lin_dealloc(linBuf, 16, 4);

  // P2-1: onEnumSwitch handles freed _boxes cleanly via _valid_box
  const bFree = rt.box_new({ TAG: "One", _0: 1 });
  const freedObj = bFree.buf[0];
  rt.dealloc(bFree, 8, 4);
  rt._on_enum_switch(freedObj);
});
