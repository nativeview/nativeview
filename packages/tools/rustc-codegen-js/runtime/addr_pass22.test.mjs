// Wave 11O Pass 22 regressions (`P0-1..P0-11`, `P1-1..P1-4`, `P2-1`):
//   P0-1: `FinalizationRegistry` must NEVER GC-free heap `Box`/`Vec` linear allocations (`--expose-gc`)
//   P0-2: `>64`-leaf direct field overwrite (`arr[0].inner = ...`) syncs linear & avoids `pruneStaleOthers` UAF
//   P0-3: `composeFields` composes `segOffs` 1:1 with composed path segments (no `NaN`)
//   P0-4: `rt.thin` on unexposed bare stack struct preserves source layout via `rt.erase`
//   P0-5: `window` over offset field `ByteSlot` (`write_array`/`array_ref`/`unwindow`) & width `> 1` field windows
//   P0-6: `liftFieldOf` walks `_homes` to enclosing array (`[Container; 2]`) before boxing
//   P0-8: `rt.thin` and `rt.unscale` on `without_provenance(>= 4096)` before `lin_init()` (`rt.U8 === undefined`)
//   P0-9: `copy_nonoverlapping` from promoted buffer to unpromoted buffer skips unmaterialized lazy getters
//   P0-10: `buildLazySnapObj` installs per-element lazy accessors on root & nested `[&str; 2]` arrays
//   P0-11: non-`&str` pointer fields (`*const u32`) in `access` & `leavesCompatible`
//   P1-1: `unscale` stack byte array sets `stack: true`; `_free_locals` frees `ownedLin` recorded before `rt.box`
//   P1-2: `>64`-leaf flattened `restruct` with scalar recast preserves 4th-element `seg_offs`
//   P1-3: `pruneStaleOthers` preserves non-field (`of.key === undefined`) and `ByteSlot` entries across swap
//   P1-4: promoted `MixedEnum` raw byte/word writes & reads through opaque enum bytes without throwing
import assert from "node:assert/strict";
import test from "node:test";
import { loadRuntime } from "./testing.mjs";

const fresh = () => loadRuntime({ fresh: true });

test("Pass 22 P0-8: rt.thin and rt.unscale on without_provenance(>= 4096) before lin_init (U8 === undefined)", () => {
  const rt = fresh();
  assert.equal(rt.U8, undefined);
  const sLeaves = [[0, ["x"], "u32"], [4, ["y"], "u32"]];
  assert.equal(rt.thin(0x2000, 8, () => ({ x: 0, y: 0 }), undefined, sLeaves), 0x2000);
  assert.equal(rt.unscale(0x2000, 8, () => ({ x: 0, y: 0 }), undefined, sLeaves), 0x2000);
  assert.equal(rt.addr(0x2000, 8), 0x2000);
});

test("Pass 22 P0-1: GC finalizers never lin_dealloc live Box::into_raw / Vec linear pointers", async () => {
  const rt = fresh();
  const sLeaves = [[0, ["x"], "u32"], [4, ["y"], "u32"]];
  const allocBox = () => {
    const box = rt.box_new({ x: 11, y: 22 });
    const obj = box.buf[0];
    return rt.to_linear({ buf: obj, off: "x", fo: 0, fs: 8, fl: sLeaves }, 4, "u32");
  };
  const linPtr = allocBox();
  assert.equal(rt.lin_is_live(linPtr), true);
  if (typeof globalThis.gc === "function") {
    for (let i = 0; i < 4; i++) {
      globalThis.gc();
      await new Promise((r) => setTimeout(r, 15));
    }
  }
  assert.equal(rt.lin_is_live(linPtr), true, "Box::into_raw linear backing must survive GC until dealloc");
  assert.equal(rt.DV.getUint32(linPtr, true), 11);
  assert.equal(rt.DV.getUint32(linPtr + 4, true), 22);
  rt.lin_dealloc(linPtr, 8, 4);
  assert.equal(rt.lin_is_live(linPtr), false);
});

test("Pass 22 P0-2: >64-leaf direct inner struct overwrite syncs linear and avoids pruneStaleOthers UAF", () => {
  const rt = fresh();
  const arr = [
    { head: 1, inner: { pad: [0], y: 111 } },
    { head: 2, inner: { pad: [0], y: 222 } },
  ];
  rt._pin(arr, 0, undefined, 272);
  rt._pin(arr[0], "inner", 4, 272);
  const a = rt.expose({ buf: arr[0].inner, off: "y", fo: 264, fs: 268 }, 4, "u32");
  const lp = rt.lin_from_addr(a, 4);
  assert.equal(rt.DV.getUint32(lp, true), 111);
  // Direct inner struct overwrite on arr[0].inner:
  arr[0].inner = { pad: [0], y: 555 };
  assert.equal(rt.DV.getUint32(lp, true), 555);
  assert.equal(rt.lin_is_live(lp), true);
  // Subsequent from_addr must NOT lin_dealloc lp:
  const p = rt.from_addr(a, 4, "u32");
  assert.equal(rt.lin_is_live(lp), true);
  assert.equal(p.buf[p.off], 555);
  rt.lin_dealloc(lp, 4, 4);
});

test("Pass 22 P0-3 & P1-2: composeFields keeps segOffs 1:1 with mapped path & 2-element recast segOffs", () => {
  const rt = fresh();
  const below = {
    l2: [["l1", "l2"], undefined, [264, 4]],
  };
  const above = {
    sub: [["l2", "l3", "s"], undefined, [268, 4, 4]],
    rec: [["l2", "l3", "s"], "u32", "f32", [268, 4, 4]],
  };
  const composed = rt._compose_fields(below, above);
  assert.deepEqual([...composed.sub[0]], ["l1", "l2", "l3", "s"]);
  assert.deepEqual([...composed.sub[2]], [264, 4, 4, 4]);
  assert.deepEqual([...composed.rec[0]], ["l1", "l2", "l3", "s"]);
  assert.equal(composed.rec[1], "u32");
  assert.equal(composed.rec[2], "f32");
  assert.deepEqual([...composed.rec[3]], [264, 4, 4, 4]);

  // Verify resolveDirectSlot / _unwrap_struct_view produces finite exact offsets (no NaN)
  const root = { l1: { l2: { l3: { s: 42 } } } };
  const view1 = rt.restruct({ buf: [root], off: 0 }, { from: "A", to: "B", size: 280, step: 280, fields: below });
  const view2 = rt.restruct(view1, { from: "B", to: "C", size: 280, step: 280, fields: above });
  const uw = rt._unwrap_struct_view({ buf: view2.buf[0], off: "sub", fo: 276 });
  assert.ok(uw?.directSlot);
  assert.equal(uw.directSlot.buf, root.l1.l2.l3);
  assert.equal(uw.directSlot.off, "s");
  assert.ok(uw.directSlot.hops.every((h) => Number.isFinite(h.fo)));
  assert.deepEqual(Array.from(uw.directSlot.hops, (h) => h.fo), [264, 4, 4]);
  assert.equal(uw.directSlot.fo, 4);

  const uwRec = rt._unwrap_struct_view({ buf: view2.buf[0], off: "rec", fo: 276 });
  assert.ok(uwRec?.directSlot);
  assert.deepEqual(Array.from(uwRec.directSlot.hops, (h) => h.fo), [264, 4, 4]);
  assert.equal(uwRec.directSlot.fo, 4);
});

test("Pass 22 P0-4: rt.thin on unexposed bare stack struct honors source layout from rt.erase", () => {
  const rt = fresh();
  const sLeaves = [[0, ["x"], "u32"], [4, ["y"], "u32"]];
  const f32Leaves = [[0, ["x"], "f32"], [4, ["y"], "u32"]];
  const revLeaves = [[0, ["y"], "u32"], [4, ["x"], "u32"]];
  const s = { x: 0x3f800000, y: 222 };
  const erased = rt.erase(s, 8, undefined, sLeaves);
  assert.equal(erased, s, "erase must keep bare object identity for fmt::Argument");
  const pF32 = rt.thin(erased, 8, () => ({ x: 0, y: 0 }), undefined, f32Leaves);
  assert.equal(pF32.buf[pF32.off].x, 1.0);
  assert.equal(pF32.buf[pF32.off].y, 222);
  const pRev = rt.thin(erased, 8, () => ({ y: 0, x: 0 }), undefined, revLeaves);
  assert.equal(pRev.buf[pRev.off].y, 0x3f800000);
  assert.equal(pRev.buf[pRev.off].x, 222);
});

test("Pass 22 P0-5: window over offset field ByteSlot & width > 1 field windows across read/write/array_ref/unwindow", () => {
  const rt = fresh();
  const hLeaves = [[0, ["head"], "u32"], [4, ["x"], "u32"], [8, ["y"], "u32"]];
  const h = { head: 1, x: 10, y: 20 };
  const px = { buf: h, off: "x", fo: 4, fs: 12, fl: hLeaves };
  // Offset field ByteSlot window (pointing at h.y):
  const wOff = rt.window(rt.offset(px, 1, 4), 1, "u32");
  assert.deepEqual([...rt.read_array(wOff, 1)], [20]);
  rt.write_array(wOff, [999]);
  assert.equal(h.y, 999);
  assert.equal(4 in h, false, "must never write spurious numeric key h[4]");
  const refOff = rt.array_ref(wOff, 1, "u32");
  assert.equal(refOff[0], 999);
  refOff[0] = 777;
  assert.equal(h.y, 777);
  const uwOff = rt.unwindow_slice(wOff, 1, 4, "u32");
  assert.equal(uwOff.buf[uwOff.off], 777);

  // Width > 1 field window spanning h.x and h.y:
  const w2 = rt.window(px, 2, "u32");
  assert.deepEqual([...rt.read_array(w2, 2)], [10, 777]);
  rt.write_array(w2, [111, 222]);
  assert.equal(h.x, 111);
  assert.equal(h.y, 222);
  const ref2 = rt.array_ref(w2, 2, "u32");
  assert.equal(ref2[0], 111);
  assert.equal(ref2[1], 222);
  ref2[1] = 333;
  assert.equal(h.y, 333);
  const uw2 = rt.unwindow_slice(w2, 2, 4, "u32");
  assert.equal(uw2.buf[uw2.off], 111);
  assert.equal(uw2.buf[uw2.off + 1], 333);
});

test("Pass 22 P0-6: liftFieldOf walks _homes to enclosing array [Container; 2] before boxing", () => {
  const rt = fresh();
  const cLeaves = [[0, ["head"], "u32"], [4, ["mid", "x"], "u32"], [8, ["mid", "y"], "u32"], [12, ["tail"], "u32"]];
  const arr = [
    { head: 10, mid: { x: 1, y: 2 }, tail: 100 },
    { head: 20, mid: { x: 3, y: 4 }, tail: 200 },
  ];
  rt._pin(arr, 0, undefined, 16, cLeaves);
  rt._pin(arr, 1, undefined, 16, cLeaves);
  const bs0 = rt.offset(rt.scale({ buf: arr[0], off: "mid", fo: 4, fs: 16, fl: cLeaves }, 8, undefined, undefined, [[0, ["x"], "u32"], [4, ["y"], "u32"]]), -4, 1);
  const c0 = rt.unscale(bs0, 16, () => ({ head: 0, mid: { x: 0, y: 0 }, tail: 0 }), undefined, cLeaves);
  assert.equal(c0.buf, arr);
  assert.equal(c0.off, 0);
  assert.equal(c0.buf[c0.off + 1].head, 20);
  const bs1 = rt.offset(rt.scale({ buf: arr[1], off: "mid", fo: 4, fs: 16, fl: cLeaves }, 8, undefined, undefined, [[0, ["x"], "u32"], [4, ["y"], "u32"]]), -4, 1);
  const c1 = rt.unscale(bs1, 16, () => ({ head: 0, mid: { x: 0, y: 0 }, tail: 0 }), undefined, cLeaves);
  assert.equal(c1.buf, arr);
  assert.equal(c1.off, 1);
  assert.equal(c1.buf[c1.off - 1].head, 10);
});

test("Pass 22 P0-9 & P0-10: lazy spare copy promoted->unpromoted & per-element lazy array in buildLazySnapObj", () => {
  const rt = fresh();
  let strLoads = 0;
  const origLoadStr = rt.lin_load_str;
  rt.lin_load_str = (...a) => { strLoads++; return origLoadStr(...a); };

  // P0-9: promoted Vec<WithStr> with garbage slot 1 copied via copy_nonoverlapping to unpromoted Vec
  const wsLeaves = [[0, ["tag"], "u32"], [4, ["text"], "str"]];
  const src = rt.vec_alloc(2);
  src.buf[0] = { tag: 7, text: "hello" };
  const sa = rt.expose(src, 12, undefined, wsLeaves);
  const sLin = rt.lin_from_addr(sa, 4);
  rt.DV.setUint32(sLin + 12, 0xdeadbeef, true);
  rt.DV.setUint32(sLin + 16, 0x10000, true);
  rt.DV.setUint32(sLin + 20, 0x3fffffff, true);
  const dst = rt.vec_alloc(2);
  rt.copy_nonoverlapping(dst, src, 2, undefined, 12);
  assert.equal(strLoads, 1, "only initialized slot 0 may load str; unmaterialized spare slot 1 must not invoke lin_load_str");
  assert.equal(dst.buf[0].tag, 7);
  assert.equal(dst.buf[0].text, "hello");
  dst.buf[1].tag = 88;
  dst.buf[1].text = "ok";
  assert.equal(strLoads, 1);
  assert.equal(dst.buf[1].tag, 88);
  assert.equal(dst.buf[1].text, "ok");

  // P0-10: buildLazySnapObj per-element lazy decoding on root [&str; 2] and nested { arr: [&str; 2] }
  const rootArrLeaves = [[0, [], "str", 2]];
  const nestedArrLeaves = [[0, ["arr"], "str", 2]];
  const garbage = new Uint8Array(16);
  const gdv = new DataView(garbage.buffer);
  gdv.setUint32(0, 0x10000, true); gdv.setUint32(4, 0x3fffffff, true);
  gdv.setUint32(8, 0x10000, true); gdv.setUint32(12, 0x3fffffff, true);

  const a1 = new Array(1);
  rt._addr_state.installLazySnap(a1, 0, { leaves: rootArrLeaves, raw: garbage, unit: 16 }, false);
  const r0 = a1[0];
  assert.ok(Array.isArray(r0));
  r0[0] = "ok";
  assert.equal(r0[0], "ok");
  assert.equal(strLoads, 1);

  const a2 = new Array(1);
  rt._addr_state.installLazySnap(a2, 0, { leaves: nestedArrLeaves, raw: garbage, unit: 16 }, false);
  const n0 = a2[0];
  n0.arr[0] = "hi";
  assert.equal(n0.arr[0], "hi");
  assert.equal(strLoads, 1);

  rt.lin_dealloc(sLin, 24, 4);
});

test("Pass 22 P0-11 & P1-1(#4,#5) & P1-3 & P1-4: pointer leaves, stack unscale/ownedLin, pruneStaleOthers, MixedEnum", () => {
  const rt = fresh();
  // P0-11: non-&str pointer field (*const u32) in access & leavesCompatible
  const srcLeaves = [[0, ["a"], "u8"], [4, ["mid"], "", 4], [8, ["x"], "u32"]];
  const dstLeaves = [[0, ["a"], "u8"], [4, ["mid"], ["*", "u32"]], [8, ["x"], "f32"]];
  const target = [42];
  const ptrSlot = { buf: target, off: 0 };
  const sm = { a: 7, mid: ptrSlot, x: 0x3f800000 };
  const bs = rt.scale(rt.box(sm), 12, undefined, undefined, srcLeaves);
  const dm = rt.unscale(bs, 12, () => ({ a: 0, mid: null, x: 0 }), undefined, dstLeaves);
  assert.equal(dm.buf[dm.off].a, 7);
  assert.equal(dm.buf[dm.off].mid, ptrSlot);
  assert.equal(dm.buf[dm.off].x, 1.0);

  // P1-1 #4: stack unscale byte array gets stack: true and is freed by _free_locals
  const stackBytes = new Array(16);
  const retyped = rt.unscale({ buf: stackBytes, off: 0 }, 4, () => 0, "u32");
  assert.equal(rt._blocks.get(retyped.buf)?.stack, true);
  const slin = rt.to_linear(retyped, 4, "u32");
  assert.equal(rt.lin_is_live(slin), true);
  rt._free_locals(stackBytes);
  assert.equal(rt.lin_is_live(slin), false);

  // P1-1 #5: ownedLin recorded before rt.box(v) is freed by _free_locals
  const s = { x: 1, y: 2 };
  const oLin = rt.lin_alloc_guarded(8, 4);
  rt._addr_state.recordOwnedLin(s, oLin, () => undefined);
  rt.box(s);
  assert.equal(rt.lin_is_live(oLin), true);
  rt._free_locals(s);
  assert.equal(rt.lin_is_live(oLin), false);

  // P1-3: pruneStaleOthers preserves non-field (of.key === undefined) and ByteSlot entries on swap
  const arr = [{ sub: [10, 20] }, { sub: [30, 40] }];
  rt._pin(arr, 0, undefined, 8);
  rt._pin(arr, 1, undefined, 8);
  rt._pin(arr[0], "sub", 0, 8);
  rt._pin(arr[1], "sub", 0, 8);
  const range = rt._addr_state.ensureRange(arr, 8, undefined);
  const bsSub = rt.scale({ buf: arr[0].sub, off: 0 }, 4, "u32");
  const ep = rt._addr_state.resolveElemPath(arr, arr[0].sub, undefined);
  range.others = [{ at: 0, size: 8, p: bsSub, kind: "u32", of: { buf: arr[0].sub, key: undefined, kind: "u32", size: 4, at: 0 }, elemIdx: ep.elemIdx, elemPath: ep.elemPath }];
  [arr[0], arr[1]] = [arr[1], arr[0]];
  rt._addr_state.pruneStaleOthers(range);
  assert.equal(range.others.length, 1);
  assert.equal(range.others[0].of.buf, arr[0].sub);
  assert.equal(range.others[0].of.key, undefined);
  assert.equal(rt._is_byte_slot(range.others[0].p), true);

  // P1-4: promoted MixedEnum raw byte/word writes & reads through opaque enum bytes without throwing
  const mixLeaves = [[0, ["tag"], "u32"], [4, ["opt"], "", 8], [12, ["text"], "str"]];
  const mv = rt.vec_alloc(2);
  mv.buf[0] = { tag: 1, opt: { TAG: 1, _0: 1 }, text: "test" };
  const ma = rt.expose(mv, 20, undefined, mixLeaves);
  const mLin = rt.lin_from_addr(ma, 4);
  const mBs = rt.scale(mv, 20, undefined, undefined, mixLeaves);
  const rawBytes = rt._bytes(mBs, 20, "read");
  assert.equal(rawBytes.length, 20);
  rt._set_bytes_of({ buf: mv.buf, key: undefined, kind: undefined, size: 20, leaves: mixLeaves, at: 20 }, rawBytes, "write");
  rt.DV.setUint32(mLin + 20, 99, true);
  assert.equal(mv.buf[1].tag, 99);
  rt.lin_dealloc(mLin, 40, 4);
});
