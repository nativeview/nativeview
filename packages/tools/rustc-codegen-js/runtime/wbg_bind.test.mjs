// Edge-case tests for runtime/wbg_bind.js lazy stubs, live bindings, and fast paths.
import assert from "node:assert/strict";

import { loadBindgen } from "./testing.mjs";

// 1. Free-function fast path tracks live replacement of global and namespaced bindings + `this`.
{
  const ctx = loadBindgen();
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
  const ctx = loadBindgen();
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
  const ctx1 = loadBindgen();
  const ctx2 = loadBindgen();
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

// A snippet is a module: it has an `import.meta`, and it is strict.
{
  const probe = `export function url() { return typeof import.meta !== "undefined" ? import.meta.url : "none"; }
export function spread() { return { ...import.meta }.url + ";" + [import.meta,import . meta].length; }
export function other(o) { return o.import.meta + "important.metal"; }
export function strict() { return (function () { return this === undefined; })(); }`;
  const url = [15, 0, 0, 18, 18];
  const program = (ctx, more) => {
    const rt = ctx.__rt;
    ctx.__wbg_rt = { malloc: (n, a) => rt.lin_alloc(n, a) };
    const desc = (tags) => () => { for (const tag of tags) rt.__wbindgen_describe(tag); };
    const imports = [
      { kind: "fn", shim: "__wbg_url", module: { inline: 0 }, name: "url", desc: desc(url) },
      { kind: "fn", shim: "__wbg_spread", module: { inline: 0 }, name: "spread", desc: desc(url) },
      { kind: "fn", shim: "__wbg_other", module: { inline: 0 }, name: "other", desc: desc([15, 0, 1, 24, 18, 18]) },
      { kind: "fn", shim: "__wbg_strict", module: { inline: 0 }, name: "strict", desc: desc([15, 0, 0, 14, 14]) },
      { kind: "fn", shim: "__wbg_outer", module: { named: "k-1/js/outer.js" }, name: "outer", desc: desc(url) },
    ];
    ctx.__wbg_local_modules = {
      "k-1/js/outer.js": 'import { url } from "./inner.js";\nexport function outer() { return import.meta.url + "|" + url(); }',
      "k-1/js/inner.js": "export function url() { return import.meta.url; }",
    };
    return { inline_js: [probe], imports, exports: [], ...more };
  };
  const read = (rt, shim, ...args) => {
    const { prim1, prim2 } = rt[shim](...args);
    return rt._wbg.readString(prim1, prim2);
  };

  // The module that carries the program hands over its own.
  let ctx = loadBindgen();
  let rt = ctx.__rt;
  ctx.__wbg_programs = [program(ctx, { meta: import.meta })];
  rt.initWbg();
  assert.equal(read(rt, "__wbg_url"), import.meta.url);
  assert.equal(read(rt, "__wbg_spread"), `${import.meta.url};2`);
  assert.equal(read(rt, "__wbg_outer"), `${import.meta.url}|${import.meta.url}`);
  assert.equal(read(rt, "__wbg_other", rt._wbg.addHeapObject({ import: { meta: "a field, " } })), "a field, important.metal");
  assert.equal(rt.__wbg_strict().prim1, 1);

  // Each lazy chunk brings its own.
  ctx = loadBindgen();
  rt = ctx.__rt;
  rt.bindWbgChunk([program(ctx, { meta: { url: "https://a.test/chunk_a.js" } })]);
  assert.equal(read(rt, "__wbg_url"), "https://a.test/chunk_a.js");
  rt.bindWbgChunk([program(ctx, { meta: { url: "https://a.test/chunk_b.js" } })]);
  assert.equal(read(rt, "__wbg_url"), "https://a.test/chunk_b.js");

  // A classic script has none. What it resolves addresses against stands in.
  for (const [globals, expected] of [
    [{ document: { baseURI: "https://a.test/base/" }, location: { href: "https://a.test/page" } }, "https://a.test/base/"],
    [{ location: { href: "https://a.test/worker.js" } }, "https://a.test/worker.js"],
  ]) {
    ctx = Object.assign(loadBindgen(), globals);
    rt = ctx.__rt;
    ctx.__wbg_programs = [program(ctx)];
    rt.initWbg();
    assert.equal(read(rt, "__wbg_url"), expected);
  }
}

// A closure is destroyed once: when both the program and every call of it have let go, or else when
// JavaScript has. That is told by the registry, which must not hear of one that is gone.
{
  const ctx = loadBindgen();
  const rt = ctx.__rt;
  const { T, decodeFromWasm } = rt._wbg;
  const destroyed = [];
  ctx.__wbg_rt = { destroy_closure: (a, b) => destroyed.push([a, b]) };
  let call;
  const shimIdx = rt.handle_of((a, b) => call(a, b));
  const make = (a, { owned = true, mutable = false } = {}) => {
    const fn = { shimIdx, args: [], ret: { tag: T.UNIT } };
    return decodeFromWasm({ tag: T.CLOSURE, owned, mutable, fn }, a, 7);
  };
  // What the collector does to a closure that nobody has: it is told what was registered with it.
  const registry = [];
  const { register, unregister } = FinalizationRegistry.prototype;
  FinalizationRegistry.prototype.register = function (target, held, token) { registry.push({ held, token, of: this }); };
  FinalizationRegistry.prototype.unregister = (token) => {
    const at = registry.findIndex((entry) => entry.token === token);
    if (at >= 0) registry.splice(at, 1);
    return at >= 0;
  };
  try {
    for (const mutable of [false, true]) {
      // Dropped by the program.
      const dropped = make(1, { mutable });
      assert.equal(registry.length, 1);
      dropped._wbg_cb_unref();
      assert.deepEqual([destroyed.splice(0), registry.length], [[[1, 7]], 0]);
      assert.throws(() => dropped(), /after being dropped/);
      assert.deepEqual(destroyed.splice(0), []);

      // Dropped while it runs, and by a call inside of that one.
      const own = make(2, { mutable });
      const seen = [];
      call = (a) => {
        seen.push(a);
        if (seen.length === 1 && !mutable) own();
        else own._wbg_cb_unref();
        assert.deepEqual(destroyed, []);
      };
      own();
      assert.deepEqual([seen, destroyed.splice(0), registry.length], [mutable ? [2] : [2, 2], [[2, 7]], 0]);
      assert.throws(() => own(), /after being dropped/);

      // One that throws is destroyed as well.
      const fails = make(3, { mutable });
      call = () => { fails._wbg_cb_unref(); throw new Error("inside"); };
      assert.throws(() => fails(), /inside/);
      assert.deepEqual([destroyed.splice(0), registry.length], [[[3, 7]], 0]);

      // Kept: every call finds it as it was, and the collector is left to end it.
      const kept = make(4, { mutable });
      call = (a) => assert.equal(a, 4);
      kept();
      kept();
      assert.deepEqual([destroyed.length, registry.length, registry[0].held.a], [0, 1, 4]);
      registry.length = 0;
    }
    // One that is only lent is nobody's to destroy.
    const lent = make(5, { owned: false });
    lent._wbg_cb_unref();
    assert.deepEqual([destroyed.length, registry.length], [0, 0]);
  } finally {
    Object.assign(FinalizationRegistry.prototype, { register, unregister });
  }
}
