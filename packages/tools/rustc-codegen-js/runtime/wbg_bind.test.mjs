// Edge-case tests for runtime/wbg_bind.js lazy stubs, live bindings, and fast paths.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));

function loadRuntime() {
  const ctx = vm.createContext({
    console, TextDecoder, TextEncoder, Uint8Array, Int8Array, Uint16Array, Int16Array,
    Uint32Array, Int32Array, Float32Array, Float64Array, Uint8ClampedArray,
    ArrayBuffer, DataView, Map, Set, WeakMap, WeakSet, Proxy, Reflect, Symbol,
    BigInt, Object, Array, Number, String, Boolean, Error, TypeError, RangeError,
    Math, Date, JSON, Promise, RegExp, Function, FinalizationRegistry,
  });
  ctx.globalThis = ctx;
  for (const part of ["core", "pointer", "runs", "casts", "text", "heap", "host", "hmap", "linear", "wbg", "wbg_bind"]) {
    const src = fs.readFileSync(path.join(here, `${part}.js`), "utf8");
    vm.runInContext(src, ctx, { filename: `${part}.js` });
  }
  return ctx;
}

// 1. Free-function fast path tracks live replacement of global and namespaced bindings + `this`.
{
  const ctx = loadRuntime();
  const rt = ctx.__rt;
  ctx.__wbg_rt = { malloc: (n, a) => rt.lin_alloc(n, a), exn_store: () => {} };
  ctx.globalFn = (x) => x + 1;
  ctx.customNs = {
    bias: 10,
    compute(x) { return this.bias + x; },
  };
  ctx.__wbg_programs = [{
    inline_js: [],
    imports: [
      { kind: "fn", shim: "__wbg_global_fn", name: "globalFn",
        desc: () => { for (const t of [15, 0, 1, 4, 4, 4]) rt.__wbindgen_describe(t); } },
      { kind: "fn", shim: "__wbg_ns_fn", ns: ["customNs"], name: "compute",
        desc: () => { for (const t of [15, 0, 1, 4, 4, 4]) rt.__wbindgen_describe(t); } },
    ],
    exports: [],
  }];
  rt.initWbg();
  assert.equal(rt.__wbg_global_fn(5).prim1, 6);
  assert.equal(rt.__wbg_ns_fn(5).prim1, 15);
  // Replace bindings after first call: fast path must NOT call stale snapshot.
  ctx.globalFn = (x) => x * 10;
  ctx.customNs.compute = function (x) { return this.bias * 2 + x; };
  assert.equal(rt.__wbg_global_fn(5).prim1, 50);
  assert.equal(rt.__wbg_ns_fn(5).prim1, 25);
  // Replace whole namespace object: `this` binds to the new namespace object.
  ctx.customNs = { bias: 100, compute(x) { return this.bias + x; } };
  assert.equal(rt.__wbg_ns_fn(5).prim1, 105);
}

// 2. Lazy `materializeImport` failures are caught cleanly when `catch: true`.
{
  const ctx = loadRuntime();
  const rt = ctx.__rt;
  const caught = [];
  ctx.__wbg_rt = { malloc: (n, a) => rt.lin_alloc(n, a), exn_store: (i) => caught.push(rt._wbg.getObject(i)) };
  ctx.__wbg_programs = [{
    inline_js: ["throw new Error('inline-eval-boom');"],
    imports: [
      { kind: "fn", shim: "__wbg_bad_desc", name: "x", catch: true,
        desc: () => { throw new Error("desc-boom"); } },
      { kind: "fn", shim: "__wbg_bad_inline", module: { inline: 0 }, name: "f", catch: true,
        desc: () => { for (const t of [15, 0, 0, 33, 33]) rt.__wbindgen_describe(t); } },
    ],
    exports: [],
  }];
  rt.initWbg();
  assert.equal(caught.length, 0);
  const r1 = rt.__wbg_bad_desc();
  assert.deepEqual([r1.prim1, r1.prim2, r1.prim3, r1.prim4], [0, 0, 0, 0]);
  assert.equal(caught.length, 1);
  assert.match(caught[0].message, /desc-boom/);
  const r2 = rt.__wbg_bad_inline();
  assert.deepEqual([r2.prim1, r2.prim2, r2.prim3, r2.prim4], [0, 0, 0, 0]);
  assert.equal(caught.length, 2);
  assert.match(caught[1].message, /inline-eval-boom/);
}

// 3. Method `this`, `null` vs `0`, optional/`undefined`, externref slot reuse, and two instances.
{
  const ctx1 = loadRuntime();
  const ctx2 = loadRuntime();
  for (const [ctx, label] of [[ctx1, "one"], [ctx2, "two"]]) {
    const rt = ctx.__rt;
    ctx.__wbg_rt = { malloc: (n, a) => rt.lin_alloc(n, a), exn_store: () => {} };
    ctx.checkVal = (v) => (v === null ? "null" : v === undefined ? "undef" : typeof v + ":" + v);
    ctx.__wbg_programs = [{
      inline_js: [],
      imports: [
        // method returning `this.tag` (verifies `this` binding on fast path)
        { kind: "fn", shim: "__wbg_get_self_tag", op: "method", name: "getTag",
          desc: () => { for (const t of [15, 0, 1, 19, 24, 18, 18]) rt.__wbindgen_describe(t); } },
        // OPTIONAL(EXTERNREF) (31, 24) -> STRING (18): distinguishes null/undefined from live object
        { kind: "fn", shim: "__wbg_check_opt_ref", name: "checkVal",
          desc: () => { for (const t of [15, 0, 1, 31, 24, 18, 18]) rt.__wbindgen_describe(t); } },
        // I32 (4) -> STRING (18): `0` passes as numeric 0, never null/undefined
        { kind: "fn", shim: "__wbg_check_i32", name: "checkVal",
          desc: () => { for (const t of [15, 0, 1, 4, 18, 18]) rt.__wbindgen_describe(t); } },
        // OPTIONAL(U32) (31, 5) -> STRING (18): `0` is None (undefined), `1, 0` is Some(0)
        { kind: "fn", shim: "__wbg_check_opt_u32", name: "checkVal",
          desc: () => { for (const t of [15, 0, 1, 31, 5, 18, 18]) rt.__wbindgen_describe(t); } },
      ],
      exports: [],
    }];
    rt.initWbg();

    const receiver = { tag: label, getTag() { return this.tag; } };
    const idx = rt._wbg.addHeapObject(receiver);
    const tagRet = rt.__wbg_get_self_tag(idx);
    assert.equal(rt._wbg.readString(tagRet.prim1, tagRet.prim2), label);

    // `null` (reserved slot 1025) vs `undefined` (0 / sentinel 1024) vs `0` i32 vs Option<u32>.
    const rUndef = rt.__wbg_check_opt_ref(0);
    assert.equal(rt._wbg.readString(rUndef.prim1, rUndef.prim2), "undef");
    const rNull = rt.__wbg_check_opt_ref(1025);
    assert.equal(rt._wbg.readString(rNull.prim1, rNull.prim2), "null");
    const rZero = rt.__wbg_check_i32(0);
    assert.equal(rt._wbg.readString(rZero.prim1, rZero.prim2), "number:0");
    const rOptNone = rt.__wbg_check_opt_u32(9007199254740991);
    assert.equal(rt._wbg.readString(rOptNone.prim1, rOptNone.prim2), "undef");
    const rOptZero = rt.__wbg_check_opt_u32(0);
    assert.equal(rt._wbg.readString(rOptZero.prim1, rOptZero.prim2), "number:0");

    // Externref slot reuse: dropping `a` recycles its index for `c` without disturbing `b`.
    const a = { id: "a" };
    const b = { id: "b" };
    const c = { id: "c" };
    const ia = rt._wbg.addHeapObject(a);
    const ib = rt._wbg.addHeapObject(b);
    rt.__wbindgen_object_drop_ref(ia);
    const ic = rt._wbg.addHeapObject(c);
    assert.equal(ic, ia, "freed externref slot must be reused");
    assert.equal(rt._wbg.getObject(ic), c);
    assert.equal(rt._wbg.getObject(ib), b);
  }
  // Two instances remain isolated.
  assert.notEqual(ctx1.__rt, ctx2.__rt);
}
