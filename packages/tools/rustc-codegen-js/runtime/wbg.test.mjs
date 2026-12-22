// Unit tests for runtime/wbg.js (zero-WASM wasm-bindgen runtime).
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
  for (const part of ["core", "pointer", "runs", "casts", "text", "heap", "host", "linear", "wbg", "wbg_bind"]) {
    const src = fs.readFileSync(path.join(here, `${part}.js`), "utf8");
    vm.runInContext(src, ctx, { filename: `${part}.js` });
  }
  return ctx;
}

// 1. Externref heap clone/drop + reserved slots (1024..1027).
{
  const ctx = loadRuntime();
  const rt = ctx.__rt;
  let lastExn = null;
  ctx.__wbg_rt = {
    malloc: (n, a) => rt.lin_alloc(n, a),
    exn_store: (idx) => { lastExn = idx; },
  };
  ctx.__wbg_programs = [
    {
      inline_js: [
        "export function greet(name) { return 'hi ' + name; }\nexport function boom() { throw new Error('kaboom'); }",
      ],
      imports: [
        {
          module: { inline: 0 },
          kind: "fn",
          shim: "__wbg_greet_test",
          name: "greet",
          desc: () => {
            // FUNCTION, 0, 1 arg (STRING=18), ret STRING=18
            for (const t of [15, 0, 1, 18, 18, 18]) rt.__wbindgen_describe(t);
          },
        },
        {
          module: { inline: 0 },
          kind: "fn",
          shim: "__wbg_boom_test",
          name: "boom",
          catch: true,
          desc: () => {
            // FUNCTION, 0, 0 args, ret UNIT=33
            for (const t of [15, 0, 0, 33, 33]) rt.__wbindgen_describe(t);
          },
        },
        {
          kind: "string",
          shim: "__wbg_str_test",
          value: "hello-inline",
        },
        {
          kind: "fn",
          shim: "__wbg___wbindgen_is_string_deadbeef",
          name: "__wbindgen_is_string",
        },
      ],
      exports: [
        {
          name: "add_one",
          fn: (x) => ({ prim1: (x | 0) + 1 }),
          desc: () => {
            // FUNCTION, 0, 1 arg (I32=4), ret I32=4
            for (const t of [15, 0, 1, 4, 4, 4]) rt.__wbindgen_describe(t);
          },
        },
      ],
    },
  ];

  const exports = rt.initWbg();
  assert.equal(exports.add_one(41), 42);

  // Inline JS function returning a string into linear memory.
  const bytes = new TextEncoder().encode("NV");
  const ptr = rt.lin_alloc(bytes.length, 1);
  rt.U8.set(bytes, ptr);
  const ret = rt.__wbg_greet_test(ptr, bytes.length, undefined, undefined);
  const got = new TextDecoder().decode(rt.U8.subarray(ret.prim1, ret.prim1 + ret.prim2));
  assert.equal(got, "hi NV");

  // Catching JS exception routes to __wbg_rt.exn_store.
  rt.__wbg_boom_test();
  assert.notEqual(lastExn, null);

  // String import + is_string intrinsic.
  const sIdx = rt.__wbg_str_test().prim1;
  assert.equal(rt.__wbg___wbindgen_is_string_deadbeef(sIdx).prim1, 1);
  assert.equal(rt.__wbg___wbindgen_is_string_deadbeef(1024).prim1, 0);
}

// 2. Dynamic wbg_cast via __wbindgen_describe_generic_import (&str -> JsValue -> String).
{
  const ctx = loadRuntime();
  const rt = ctx.__rt;
  ctx.__wbg_rt = { malloc: (n, a) => rt.lin_alloc(n, a) };

  const bytes = new TextEncoder().encode("lockdown");
  const ptr = rt.lin_alloc(bytes.length, 1);
  rt.U8.set(bytes, ptr);

  // Cast &str (STRING=18) -> JsValue (EXTERNREF=24)
  for (const t of [0, 15, 0, 1, 18, 24, 24]) rt.__wbindgen_describe(t);
  const jsVal = rt.__wbindgen_describe_generic_import(null, [ptr, bytes.length, undefined, undefined]);
  assert.ok(jsVal.prim1 >= 1028);

  // Cast JsValue (EXTERNREF=24) -> String (STRING=18)
  for (const t of [0, 15, 0, 1, 24, 18, 18]) rt.__wbindgen_describe(t);
  const strBack = rt.__wbindgen_describe_generic_import(null, [jsVal.prim1, undefined, undefined, undefined]);
  const decoded = new TextDecoder().decode(rt.U8.subarray(strBack.prim1, strBack.prim1 + strBack.prim2));
  assert.equal(decoded, "lockdown");
}

// 3. OPTIONAL(REF(EXTERNREF)) decoding (e.g. Node::is_same_node(Some(node))) and writeBytes -> lin_alloc.
{
  const ctx = loadRuntime();
  const rt = ctx.__rt;
  const w = rt._wbg;
  const sentinel = { id: "root" };
  const idx = w.addHeapObject(sentinel);
  const optRefExt = { tag: w.T.OPTIONAL, inner: { tag: w.T.REF, inner: { tag: w.T.EXTERNREF } } };
  assert.equal(w.decodeFromWasm(optRefExt, idx, 0, 0, 0), sentinel);
  assert.equal(w.decodeFromWasm(optRefExt, 0, 0, 0, 0), undefined);
  assert.equal(w.decodeFromWasm(optRefExt, w.JSIDX_UNDEFINED, 0, 0, 0), undefined);

  // writeString allocates via lin_alloc so lin_dealloc succeeds cleanly.
  const [p, len] = w.writeString("hello-wbg");
  assert.equal(w.readString(p, len), "hello-wbg");
  rt.lin_dealloc(p, len, 1);
}

console.log("wbg.test.mjs: all assertions passed");
