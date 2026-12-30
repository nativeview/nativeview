import assert from "node:assert/strict";
import test from "node:test";

import { loadRuntime } from "./testing.mjs";

test("lin_slice, lin_load_slice (str, slice, pointer and bool elements), slotKey len, unwindow ownership, ptr_eq mixed", () => {
  const rt = loadRuntime();

  // lin_slice over linear i16 and bool views.
  const i16Buf = rt.lin_alloc(8, 2);
  rt.DV.setInt16(i16Buf, -1234, true);
  rt.DV.setInt16(i16Buf + 2, 5678, true);
  const s16 = rt.lin_slice(i16Buf, 2, "i16");
  assert.equal(s16.buf[s16.off], -1234);
  assert.equal(s16.buf[s16.off + 1], 5678);
  assert.equal(s16.len, 2);
  rt.lin_dealloc(i16Buf, 8, 2);

  // lin_load_slice with "str" and "[u8" (static &[&str] / &[&[u8]] tables).
  const s0 = rt.lin_static(new Uint8Array([47, 47]), 1); // "//"
  const s1 = rt.lin_static(new Uint8Array([58]), 1); // ":"
  const strTable = rt.lin_static(new Uint8Array([0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0]), 4, [0, s0, 8, s1]);
  const fatStrSlice = rt.lin_alloc(8, 4);
  rt.DV.setUint32(fatStrSlice, strTable, true);
  rt.DV.setUint32(fatStrSlice + 4, 2, true);
  const loadedStrs = rt.lin_load_slice(fatStrSlice, "str");
  assert.equal(loadedStrs.len, 2);
  assert.equal(loadedStrs.buf[loadedStrs.off], "//");
  assert.equal(loadedStrs.buf[loadedStrs.off + 1], ":");
  const loadedSlices = rt.lin_load_slice(fatStrSlice, "[u8");
  assert.equal(loadedSlices.len, 2);
  const [first, second] = [0, 1].map((i) => loadedSlices.buf[loadedSlices.off + i]);
  assert.deepEqual([first.len, first.buf[first.off]], [2, 47]);
  assert.deepEqual([second.len, second.buf[second.off]], [1, 58]);

  // lin_load_slice with "ptr" decodes a static &[fn()] table.
  const fnA = () => 1;
  const fnB = () => 2;
  const fnTable = rt.lin_static(new Uint8Array(8), 4, [0, fnA, 4, fnB]);
  rt.DV.setUint32(fatStrSlice, fnTable, true);
  rt.DV.setUint32(fatStrSlice + 4, 2, true);
  const loadedFns = rt.lin_load_slice(fatStrSlice, "ptr");
  assert.equal(loadedFns.buf[loadedFns.off], fnA);
  assert.equal(loadedFns.buf[loadedFns.off + 1], fnB);
  rt.lin_dealloc(fatStrSlice, 8, 4);

  // slotKey distinguishes fat slice handles from thin pointer handles at the same offset.
  const shared = [1, 2, 3];
  const thin = { buf: shared, off: 0 };
  const fat = { buf: shared, off: 0, len: 3 };
  assert.notEqual(rt.handle_of(thin), rt.handle_of(fat));
  assert.equal(rt.from_handle(rt.handle_of(thin)).len, undefined);
  assert.equal(rt.from_handle(rt.handle_of(fat)).len, 3);

  // unwindow transfers heap-block ownership from Box<[T; N]> to its inner element array.
  const boxedArr = rt.alloc(8, 4);
  const inner = ["line0", "line1"];
  boxedArr.buf[0] = inner;
  const unwound = rt.unwindow(boxedArr);
  assert.equal(unwound.buf, inner);
  assert.equal(unwound.off, 0);
  rt.dealloc(unwound, 8, 4);

  // ptr_eq compares linear addresses against { buf: U8, off } slots.
  const p = rt.lin_alloc(8, 4);
  assert.equal(rt.ptr_eq(p, { buf: rt.U8, off: p }), true);
  assert.equal(rt.ptr_eq({ buf: rt.U8, off: p }, p), true);
  assert.equal(rt.ptr_eq(p, { buf: rt.U8, off: p + 4 }), false);
  rt.lin_dealloc(p, 8, 4);
});

test("scalar enum views, box_new, and rc_from_raw preserve linear/Object semantics", () => {
  const rt = loadRuntime();
  // Distinct RcInner objects compare unequal before linear init (`__rt.U8 === undefined`).
  const rcA = rt.box_new({ strong: 1, weak: 1, value: { id: 1 } });
  const rcB = rt.box_new({ strong: 1, weak: 1, value: { id: 1 } });
  assert.equal(rt.ptr_eq(rcA.buf[0], rcB.buf[0]), false);
  assert.equal(rt.ptr_eq(rcA.buf[0], rcA.buf[0]), true);

  // Rc::from_raw recovers sized RcInner, slice-tail RcInner<[T]>, and dyn payload via _rc_of.
  const fieldPtr = { buf: rcA.buf[0], off: "value" };
  assert.equal(rt.rc_from_raw(fieldPtr, 8), rcA);
  const dynPtr = { ptr: rcA.buf[0].value, meta: ["vtable"] };
  const recoveredDyn = rt.rc_from_raw(dynPtr, 8);
  assert.equal(recoveredDyn.ptr, rcA);
  assert.deepEqual(recoveredDyn.meta, ["vtable"]);
  const sliceBuf = [{ strong: 1, weak: 1 }, 10, 20, 30];
  const recoveredSlice = rt.rc_from_raw({ buf: sliceBuf, off: 1, len: 3 }, 8);
  assert.equal(recoveredSlice.ptr.buf, sliceBuf);
  assert.equal(recoveredSlice.ptr.off, 0);
  assert.equal(recoveredSlice.meta, 3);

  // Linear fieldless and ZST-field enum views read/write linear memory and survive overwrite/copy.
  const mem = rt.lin_alloc(8, 4);
  rt.U8[mem] = 1;
  rt.U8[mem + 1] = 0;
  const tagSlot = rt.lin_slot(mem, ["#v", 1, ["Disposed", "WrongRuntime", "CycleDetected"]]);
  assert.equal(tagSlot.buf[tagSlot.off], "WrongRuntime");
  tagSlot.buf[tagSlot.off] = "CycleDetected";
  assert.equal(rt.U8[mem], 2);
  assert.equal(rt.to_linear(tagSlot, 1), mem);
  assert.equal(rt.ptr_eq(tagSlot, mem), true);

  const zstView = rt.lin_get(mem + 1, ["#o", 1, ["Ok", "Err"]]);
  assert.equal(zstView.TAG, "Ok");
  rt.overwrite(zstView, { TAG: "Err" });
  assert.equal(rt.U8[mem + 1], 1);
  assert.equal(zstView.TAG, "Err");
  const copied = rt.shallow_copy(zstView);
  assert.equal(copied.TAG, "Err");
  assert.deepEqual(Object.keys(copied), ["TAG"]);
  assert.equal(copied._enumLinAddr, undefined);
  assert.equal(rt.rc_from_raw(mem + 8, 8), mem);

  // 1-byte Niche enum view (`Result<(), ReactiveError>`, `Option<bool>`, `Option<i8>`).
  rt.U8[mem + 2] = 2; // Ok(())
  const resView = rt.lin_get(mem + 2, ["#n", 1, ["Ok", "Err"], 1, 0, 0, 2, "_0", "tag", ["Disposed", "WrongRuntime"]]);
  assert.equal(resView.TAG, "Ok");
  assert.equal(resView._0, undefined);
  rt.overwrite(resView, { TAG: "Err", _0: "WrongRuntime" });
  assert.equal(rt.U8[mem + 2], 1);
  assert.equal(resView.TAG, "Err");
  assert.equal(resView._0, "WrongRuntime");
  resView._0 = "Disposed";
  assert.equal(rt.U8[mem + 2], 0);
  const resCopy = rt.shallow_copy(resView);
  assert.equal(resCopy.TAG, "Err");
  assert.equal(resCopy._0, "Disposed");
  assert.deepEqual(Object.keys(resCopy), ["TAG", "_0"]);
  assert.equal(resCopy._enumLinAddr, undefined);
  assert.equal(resCopy._enumWrite, undefined);
  rt.overwrite(resView, { TAG: "Ok", _0: undefined });
  assert.equal(rt.U8[mem + 2], 2);
  assert.equal(resView.TAG, "Ok");
  assert.equal(rt.to_linear(rt.box(resView), 1), mem + 2);

  rt.U8[mem + 3] = 2; // Option<bool>::None
  const optBool = rt.lin_get(mem + 3, ["#n", 1, ["None", "Some"], 1, 0, 0, 2, "_0", "bool"]);
  assert.equal(optBool.TAG, "None");
  assert.equal(optBool._0, undefined);
  rt.overwrite(optBool, { TAG: "Some", _0: true });
  assert.equal(rt.U8[mem + 3], 1);
  assert.equal(optBool.TAG, "Some");
  assert.equal(optBool._0, true);
  optBool._0 = false;
  assert.equal(rt.U8[mem + 3], 0);
  assert.equal(optBool._0, false);

  // Direct load/store helpers for 1-byte Niche and Single scalar enums.
  rt.lin_store_niche(mem + 4, { TAG: "Err", _0: "WrongRuntime" }, ["Ok", "Err"], 1, 0, 0, 2, "_0", "tag", ["Disposed", "WrongRuntime"]);
  assert.equal(rt.U8[mem + 4], 1);
  const loadedErr = rt.lin_load_niche(mem + 4, ["Ok", "Err"], 1, 0, 0, 2, "_0", "tag", ["Disposed", "WrongRuntime"]);
  assert.equal(loadedErr.TAG, "Err");
  assert.equal(loadedErr._0, "WrongRuntime");
  rt.lin_store_niche(mem + 4, { TAG: "Ok" }, ["Ok", "Err"], 1, 0, 0, 2, "_0", "tag", ["Disposed", "WrongRuntime"]);
  assert.equal(rt.U8[mem + 4], 2);
  const loadedOk = rt.lin_load_niche(mem + 4, ["Ok", "Err"], 1, 0, 0, 2, "_0", "tag", ["Disposed", "WrongRuntime"]);
  assert.equal(loadedOk.TAG, "Ok");
  assert.equal(loadedOk._0, undefined);

  // Single-variant (`Result<Infallible, ReactiveError>`, nStart = -1).
  rt.lin_store_niche(mem + 5, { TAG: "Err", _0: "Disposed" }, ["Ok", "Err"], 1, -1, -1, 0, "_0", "tag", ["Disposed", "WrongRuntime"]);
  assert.equal(rt.U8[mem + 5], 0);
  const singleView = rt.lin_get(mem + 5, ["#n", 1, ["Ok", "Err"], 1, -1, -1, 0, "_0", "tag", ["Disposed", "WrongRuntime"]]);
  assert.equal(singleView.TAG, "Err");
  assert.equal(singleView._0, "Disposed");

  rt.lin_dealloc(mem, 8, 4);
});

test("integer-tag ($) linear enum views, clone_val, and compact trap helper u()", () => {
  const rt = loadRuntime();
  assert.throws(() => rt.u(), /unreachable/);

  // Deep clone pure-value trees without aliasing nested structs/arrays.
  const orig = { a: 1, nested: { b: [2, { c: 3 }] }, s: "hi", u: undefined };
  const cloned = rt.clone_val(orig);
  assert.equal(cloned.a, 1);
  assert.equal(cloned.nested.b[0], 2);
  assert.equal(cloned.nested.b[1].c, 3);
  assert.equal(cloned.s, "hi");
  assert.equal(cloned.u, undefined);
  cloned.nested.b[1].c = 99;
  assert.equal(orig.nested.b[1].c, 3);
  assert.equal(rt.clone_val(undefined), undefined);
  assert.equal(rt.clone_val(42), 42);

  const mem = rt.lin_alloc(8, 4);
  rt.U8[mem] = 1;
  rt.U8[mem + 1] = 0;
  const tagSlot = rt.lin_slot(mem, ["#v", 1, null]);
  assert.equal(tagSlot.buf[tagSlot.off], 1);
  tagSlot.buf[tagSlot.off] = 2;
  assert.equal(rt.U8[mem], 2);

  const zstView = rt.lin_get(mem + 1, ["#o", 1, null]);
  assert.equal(zstView.$, 0);
  rt.overwrite(zstView, { $: 1 });
  assert.equal(rt.U8[mem + 1], 1);
  assert.equal(zstView.$, 1);
  assert.deepEqual([...Object.keys(rt.shallow_copy(zstView))], ["$"]);

  rt.U8[mem + 2] = 2;
  const resView = rt.lin_get(mem + 2, ["#n", 1, null, 1, 0, 0, 2, "_0", "tag", null]);
  assert.equal(resView.$, 0);
  assert.equal(resView._0, undefined);
  rt.overwrite(resView, { $: 1, _0: 1 });
  assert.equal(rt.U8[mem + 2], 1);
  assert.equal(resView.$, 1);
  assert.equal(resView._0, 1);
  const loaded = rt.lin_load_niche(mem + 2, null, 1, 0, 0, 2, "_0", "tag", null);
  assert.equal(loaded.$, 1);
  assert.equal(loaded._0, 1);

  rt.lin_dealloc(mem, 8, 4);

  // tail_rec preserves uninitialized / primitive `{ buf, off }` slots so `unref` can write back.
  const uninitSlot = { buf: [undefined], off: 0 };
  assert.equal(rt.tail_rec(uninitSlot), uninitSlot);
  assert.equal(rt.unref(rt.tail_rec(uninitSlot)), uninitSlot);
  const objVal = { a: 1 };
  const objSlot = { buf: [objVal], off: 0 };
  assert.equal(rt.tail_rec(objSlot), objVal);
  assert.equal(rt.unref(objVal), objSlot);
});
