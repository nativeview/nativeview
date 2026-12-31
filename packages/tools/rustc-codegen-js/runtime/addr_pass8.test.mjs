// Wave 11O Pass 8 runtime regressions: interior ref-derived expose, tuple container_of after
// ptr_cmp/addr, multi-level nested container_of, field offset_from, struct-view interior ptr_eq,
// lin_from_addr on range.subBufs, ByteSlot with/without leaves, and aggregateView cache keys.
import assert from "node:assert/strict";
import test from "node:test";

import { loadRuntime } from "./testing.mjs";

const S = [[0, ["x"], "u32"], [4, ["y"], "u32"]];
const B = [[0, ["a"], "u32"], [4, ["b"], "u32"]];
const OUTER = [[0, ["head"], "u32"], [4, ["inner", "x"], "u32"], [8, ["inner", "y"], "u32"]];
const NEST = [[0, ["inner", "x"], "u32"], [4, ["inner", "y"], "u32"], [8, ["z"], "u32"]];
const OUTER3 = [
  [0, ["pad"], "u32"],
  [4, ["mid", "inner", "x"], "u32"],
  [8, ["mid", "inner", "y"], "u32"],
  [12, ["mid", "z"], "u32"],
  [16, ["tail"], "u32"],
];
const TUP_REORD = [[0, [1], "u32"], [4, [0], "u8"], [5, [2], "u8"]];
const TUP_NESTED = [[0, [0, 1], "u32"], [4, [0, 0], "u8"], [8, [1], "u16"]];
const HAS_PTR2 = [[0, ["x"], "u32"], [4, ["p"], "", 4]];
const ARR_S2 = [[0, [0, "x"], "u32"], [4, [0, "y"], "u32"], [8, [1, "x"], "u32"], [12, [1, "y"], "u32"]];

test("Pass 8 P0-2: exposing ref-derived interior struct pointer preserves parent and inner ranges", () => {
  const rt = loadRuntime();
  // Ordering 1a: _pin WITHOUT parent leaves (still must not stamp S onto [o] root range!)
  const o0 = { head: 10, inner: { x: 20, y: 30 } };
  const ref0 = rt._pin(o0, "inner", 4, 12);
  const ia0 = rt.expose(rt.box(ref0), 8, undefined, S);
  const oa0 = rt.expose(rt.box(o0), 12, undefined, OUTER);
  assert.equal(ia0, oa0 + 4);
  const rx0 = rt.from_addr(ia0, 4, "u32");
  const rh0 = rt.from_addr(oa0, 4, "u32");
  assert.deepEqual([rh0.buf[rh0.off], rx0.buf[rx0.off]], [10, 20]);

  // Ordering 1b: expose inner (&o.inner as *const S) BEFORE outer (&raw const o) with parent leaves
  const o1 = { head: 10, inner: { x: 20, y: 30 } };
  const ref1 = rt._pin(o1, "inner", 4, 12, OUTER);
  const ia1 = rt.expose(rt.box(ref1), 8, undefined, S);
  const oa1 = rt.expose(rt.box(o1), 12, undefined, OUTER);
  assert.equal(ia1, oa1 + 4);
  const rx = rt.from_addr(ia1, 4, "u32");
  const ry = rt.from_addr(ia1 + 4, 4, "u32");
  const rh = rt.from_addr(oa1, 4, "u32");
  assert.deepEqual([rh.buf[rh.off], rx.buf[rx.off], ry.buf[ry.off]], [10, 20, 30]);
  const rs = rt.from_addr(ia1, 8, undefined, S);
  assert.deepEqual([rs.buf[rs.off].x, rs.buf[rs.off].y], [20, 30]);
  rt._put(rs.buf, rs.off, { x: 200, y: 300 });
  assert.deepEqual([o1.head, o1.inner.x, o1.inner.y], [10, 200, 300]);

  // Ordering 2: expose outer BEFORE inner
  const o2 = { head: 11, inner: { x: 21, y: 31 } };
  const oa2 = rt.expose(rt.box(o2), 12, undefined, OUTER);
  const ref2 = rt._pin(o2, "inner", 4, 12, OUTER);
  const ia2 = rt.expose(rt.box(ref2), 8, undefined, S);
  assert.equal(ia2, oa2 + 4);
  const rx2 = rt.from_addr(ia2, 4, "u32");
  const rh2 = rt.from_addr(oa2, 4, "u32");
  assert.deepEqual([rh2.buf[rh2.off], rx2.buf[rx2.off]], [11, 21]);

  // Ordering 3: nested tuple `(&t.1 as *const (u32, u16)) as usize` must not corrupt `t`'s range
  const T_INNER = [[0, [0], "u32"], [4, [1], "u16"]];
  const T_OUTER = [[0, [0], "u8"], [4, [1, 0], "u32"], [8, [1, 1], "u16"]];
  const nt = [7, [0x11223344, 0x5566]];
  const ntInner = rt._pin(nt, 1, 4, 12, T_OUTER);
  const ntIa = rt.expose(rt.box(ntInner), 8, undefined, T_INNER);
  assert.equal(rt.from_addr(ntIa, 4, "u32").buf[rt.from_addr(ntIa, 4, "u32").off], 0x11223344);
  assert.equal(rt.from_addr(ntIa + 4, 2, "u16").buf[rt.from_addr(ntIa + 4, 2, "u16").off], 0x5566);
  assert.equal(rt.from_addr(ntIa - 4, 1, "u8").buf[rt.from_addr(ntIa - 4, 1, "u8").off], 7);
});

test("Pass 8 P1-1 & P1-2: tuple container_of after ptr_cmp and multi-level nested container_of", () => {
  const rt = loadRuntime();
  // P1-1: ptr_cmp runs BEFORE expose on heterogeneous tuple -> range.whole must still be true
  const tup = [0x11, 0x22334455, 0x66];
  const q0 = { buf: tup, off: 0, fo: 4, fs: 8, fl: TUP_REORD };
  const q2 = { buf: tup, off: 2, fo: 5, fs: 8, fl: TUP_REORD };
  assert.equal(rt.ptr_cmp(q0, q2, 1), -1);
  const p2 = rt.expose(q2, 1, "u8");
  const pt = p2 - 5;
  const backTup = rt.from_addr(pt, 8, undefined, TUP_REORD);
  assert.deepEqual([backTup.buf[backTup.off][0], backTup.buf[backTup.off][1], backTup.buf[backTup.off][2]], [0x11, 0x22334455, 0x66]);
  const w1 = rt.from_addr(pt, 4, "u32");
  w1.buf[w1.off] = 0x778899aa;
  assert.equal(tup[1], 0x778899aa);

  // P1-2: 3-level nested struct container_of without exposing root
  const o3 = { pad: 1, mid: { inner: { x: 2, y: 3 }, z: 4 }, tail: 5 };
  const midRef = rt._pin(o3, "mid", 4, 20, OUTER3);
  const inRef = rt._pin(midRef, "inner", 0, 12, NEST);
  const py = rt.expose({ buf: inRef, off: "y", fo: 4, fs: 8, fl: S }, 4, "u32");
  const po3 = py - 8;
  const rPad = rt.from_addr(po3, 4, "u32");
  const rTail = rt.from_addr(po3 + 16, 4, "u32");
  assert.deepEqual([rPad.buf[rPad.off], rTail.buf[rTail.off]], [1, 5]);
  rTail.buf[rTail.off] = 55;
  assert.equal(o3.tail, 55);

  // P1-2: nested tuple ((u8, u32), u16) container_of without exposing root
  const t3 = [[0xaa, 0x11223344], 0xbbcc];
  const t3Inner = rt._pin(t3, 0, 0, 12, TUP_NESTED);
  const pt3 = rt.expose({ buf: t3Inner, off: 1, fo: 0, fs: 8, fl: [[0, [1], "u32"], [4, [0], "u8"]] }, 4, "u32");
  const rT3 = rt.from_addr(pt3, 12, undefined, TUP_NESTED);
  assert.deepEqual([rT3.buf[rT3.off][0][0], rT3.buf[rT3.off][0][1], rT3.buf[rT3.off][1]], [0xaa, 0x11223344, 0xbbcc]);
});

test("Pass 8 P1-3 & P1-4: field offset_from and struct-view interior field ptr_eq", () => {
  const rt = loadRuntime();
  // P1-3: struct and reordered tuple field offset_from
  const s = { x: 1, y: 2 };
  const fx = { buf: s, off: "x", fo: 0 };
  const fy = { buf: s, off: "y", fo: 4 };
  assert.equal(rt.offset_from(fy, fx, 4), 1);
  assert.equal(rt.offset_from(fx, fy, 4), -1);
  const tup = [0x11, 0x22334455, 0x66];
  const t0 = { buf: tup, off: 0, fo: 4 };
  const t2 = { buf: tup, off: 2, fo: 5 };
  assert.equal(rt.offset_from(t2, t0, 1), 1);
  assert.equal(rt.offset_from(t0, t2, 1), -1);

  // P1-4: ptr_eq on interior fields of aggregateView & sub-array views
  const arr = [{ x: 1, y: 2 }, { x: 3, y: 4 }, { x: 5, y: 6 }];
  const base = rt.expose({ buf: arr, off: 0 }, 8, undefined, S);
  const bView = rt.from_addr(base, 8, undefined, B);
  const b1Ref = bView.buf[1];
  const subRef = rt.from_addr(base + 8, 16, undefined, ARR_S2).buf[0];
  const a1 = rt._pin(arr, 1, undefined, 8, S);
  const a2 = rt._pin(arr, 2, undefined, 8, S);
  assert.ok(rt.ptr_eq({ buf: a1, off: "x", fo: 0 }, { buf: b1Ref, off: "a", fo: 0 }));
  assert.ok(rt.ptr_eq({ buf: a1, off: "y", fo: 4 }, { buf: b1Ref, off: "b", fo: 4 }));
  assert.ok(rt.ptr_eq({ buf: subRef[1], off: "y", fo: 4 }, { buf: a2, off: "y", fo: 4 }));
  assert.ok(!rt.ptr_eq({ buf: a1, off: "x", fo: 0 }, { buf: b1Ref, off: "b", fo: 4 }));
});

test("Pass 8 P1-5, P1-6, P2-1: lin_from_addr subBufs, ByteSlot expose/realloc, and view cache key", () => {
  const rt = loadRuntime();
  // P1-5: lin_from_addr on embedded array subBuf (both offset 0 and offset 8)
  const wa2 = { pad: 7n, a: [10, 20, 30, 40] };
  const aRef = rt._pin(wa2, "a", 8, 24);
  const aAddr = rt.expose({ buf: aRef, off: 0 }, 4, "i32");
  const lin = rt.lin_from_addr(aAddr, 4);
  assert.ok(lin >= 4096 && lin < rt._ADDR_BASE);
  assert.deepEqual([rt.DV.getInt32(lin, true), rt.DV.getInt32(lin + 12, true)], [10, 40]);
  rt.DV.setInt32(lin + 12, 999, true);
  assert.equal(wa2.a[3], 999);

  // P1-6: ByteSlot with leaves on stack HasPtr2 & heap realloc(p as *mut u8, ...)
  const target = [77];
  const h = { x: 0x11223344, p: { buf: target, off: 0 } };
  const hb = rt.scale(rt.box(h), 8, undefined, undefined, HAS_PTR2);
  const ha = rt.expose(hb, 1, "u8");
  assert.equal(rt.from_addr(ha, 1, "u8").buf[rt.from_addr(ha, 1, "u8").off], 0x44);
  assert.equal(rt.from_addr(ha, 4, "u32").buf[rt.from_addr(ha, 4, "u32").off], 0x11223344);
  // Opaque ByteSlot (no leaves) over heap block that already knows block.leaves
  const raw = rt.alloc(16, 4);
  const typed = rt.unscale(raw, 8, () => ({ x: 0, p: 0 }), undefined, HAS_PTR2);
  typed.buf[0] = { x: 0x55667788, p: { buf: target, off: 0 } };
  const opaqueBs = rt.scale(typed, 8);
  const grown = rt.realloc(opaqueBs, 16, 4, 512);
  const ga = rt.expose(grown, 1, "u8");
  assert.equal(rt.from_addr(ga, 1, "u8").buf[rt.from_addr(ga, 1, "u8").off], 0x88);
  assert.equal(rt.from_addr(ga, 4, "u32").buf[rt.from_addr(ga, 4, "u32").off], 0x55667788);
  const gBack = rt.from_addr(ga, 8, undefined, HAS_PTR2);
  assert.equal(gBack.buf[gBack.off].p.buf[0], 77);

  // P2-1: aggregateView cache key includes of.size/of.kind AND avoids unbounded growth on inline dstLeaves
  const zraw = rt.alloc_zeroed(16, 4);
  const zaddr = rt.expose(zraw, 1, "u8");
  const z0 = rt.from_addr(zaddr, 8, undefined, S);
  assert.deepEqual([z0.buf[z0.off].x, z0.buf[z0.off].y], [0, 0]);
  const zp32 = rt.unscale(zraw, 4, () => 0, "u32");
  zp32.buf[0] = 0x11223344;
  zp32.buf[1] = 0x55667788;
  const z1 = rt.from_addr(zaddr, 8, undefined, S);
  assert.deepEqual([z1.buf[z1.off].x, z1.buf[z1.off].y], [0x11223344, 0x55667788]);
  // Reusing the pre-retype view handle z0 (as `-Copt-level=3` CSE does) must ALSO observe retyped u32s!
  assert.deepEqual([z0.buf[z0.off].x, z0.buf[z0.off].y], [0x11223344, 0x55667788]);

  const sObj = { x: 1, y: 2 };
  const sBox = rt.box(sObj);
  const sAddr = rt.expose(sBox, 8, undefined, S);
  let sizeAfterFirst = 0;
  for (let i = 0; i < 100; i++) {
    const v = rt.from_addr(sAddr, 8, undefined, [[0, ["a"], "u32"], [4, ["b"], "u32"]]);
    assert.equal(v.buf[v.off].a, 1);
    if (i === 0) sizeAfterFirst = rt._views.get(sBox.buf).size;
  }
  assert.equal(rt._views.get(sBox.buf).size, sizeAfterFirst);
  assert.ok(sizeAfterFirst <= 2);
});
