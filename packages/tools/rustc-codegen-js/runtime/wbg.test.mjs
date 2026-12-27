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
  for (const part of ["core", "pointer", "runs", "casts", "text", "heap", "host", "hmap", "linear", "wbg", "wbg_bind"]) {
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

  // 0.2.130 multi-value __wbindgen_number_get / string_get / debug_string.
  ctx.__wbg_programs = [{
    imports: [
      { kind: "fn", shim: "__wbg___wbindgen_number_get_test", name: "__wbindgen_number_get" },
      { kind: "fn", shim: "__wbg___wbindgen_string_get_test", name: "__wbindgen_string_get" },
      { kind: "fn", shim: "__wbg___wbindgen_debug_string_test", name: "__wbindgen_debug_string" },
    ],
    exports: [],
  }];
  rt.initWbg();
  const numIdx = w.addHeapObject(42.5);
  const numRet = rt.__wbg___wbindgen_number_get_test(numIdx);
  assert.equal(numRet.prim1, 1);
  assert.equal(numRet.prim2, 42.5);
  const strIdx = w.addHeapObject("nv-docs");
  const strRet = rt.__wbg___wbindgen_string_get_test(strIdx);
  assert.equal(w.readString(strRet.prim1, strRet.prim2), "nv-docs");
  rt.lin_dealloc(strRet.prim1, strRet.prim2, 1);
  const dbgRet = rt.__wbg___wbindgen_debug_string_test(numIdx);
  assert.equal(w.readString(dbgRet.prim1, dbgRet.prim2), "42.5");
  rt.lin_dealloc(dbgRet.prim1, dbgRet.prim2, 1);

  // local_modules with relative ES import resolution.
  ctx.__wbg_local_modules = {
    "crate-abc/js/policy.js": "export const LIMIT = 7;",
    "crate-abc/js/host.js": "import { LIMIT } from './policy.js';\nexport function getLimit() { return LIMIT * 2; }",
  };
  ctx.__wbg_programs = [{
    inline_js: [],
    imports: [{
      module: { named: "crate-abc/js/host.js" },
      kind: "fn",
      shim: "__wbg_getLimit_test",
      name: "getLimit",
      desc: () => { for (const t of [15, 0, 0, 4, 4]) rt.__wbindgen_describe(t); },
    }],
    exports: [],
  }];
  rt.initWbg();
  assert.equal(rt.__wbg_getLimit_test().prim1, 14);
}

// 4. OPTIONAL(REF(STRING|SLICE|CLAMPED)) decoding/encoding + prog.structs new_shim/methods/free.
{
  const ctx = loadRuntime();
  const rt = ctx.__rt;
  const w = rt._wbg;
  ctx.__wbg_rt = { malloc: (n, a) => rt.lin_alloc(n, a) };

  // OPTIONAL(REF(STRING)): e.g. `ns: Option<&str>` for SVG namespace URI.
  const optRefStr = { tag: w.T.OPTIONAL, inner: { tag: w.T.REF, inner: { tag: w.T.STRING } } };
  const [svgPtr, svgLen] = w.writeString("http://www.w3.org/2000/svg");
  assert.equal(w.decodeFromWasm(optRefStr, svgPtr, svgLen, 0, 0), "http://www.w3.org/2000/svg");
  assert.equal(w.decodeFromWasm(optRefStr, 0, 0, 0, 0), undefined);
  const encSome = w.encodeToWasm(optRefStr, "http://www.w3.org/2000/svg");
  assert.equal(w.readString(encSome[0], encSome[1]), "http://www.w3.org/2000/svg");
  const encNone = w.encodeToWasm(optRefStr, undefined);
  assert.equal(encNone[0], 0);
  assert.equal(encNone[1], 0);
  rt.lin_dealloc(svgPtr, svgLen, 1);
  rt.lin_dealloc(encSome[0], encSome[1], 1);

  // OPTIONAL(REF(SLICE(U8))) & OPTIONAL(REF(CLAMPED)).
  const optRefSlice = {
    tag: w.T.OPTIONAL,
    inner: { tag: w.T.REF, inner: { tag: w.T.SLICE, inner: { tag: w.T.U8 } } },
  };
  const optRefClamped = {
    tag: w.T.OPTIONAL,
    inner: { tag: w.T.REF, inner: { tag: w.T.CLAMPED } },
  };
  const bp = rt.lin_alloc(3, 1);
  rt.U8.set([10, 20, 30], bp);
  assert.deepEqual([...w.decodeFromWasm(optRefSlice, bp, 3, 0, 0)], [10, 20, 30]);
  assert.equal(w.decodeFromWasm(optRefSlice, 0, 0, 0, 0), undefined);
  const cl = w.decodeFromWasm(optRefClamped, bp, 3, 0, 0);
  assert.ok(cl instanceof ctx.Uint8ClampedArray);
  assert.deepEqual([...cl], [10, 20, 30]);
  assert.equal(w.decodeFromWasm(optRefClamped, 0, 0, 0, 0), undefined);
  rt.lin_dealloc(bp, 3, 1);

  // prog.structs `new_shim`, exported class method, and `free`.
  let freedPtr = 0;
  let seenSelf = 0;
  let command;
  ctx.__wbg_programs = [{
    inline_js: [],
    imports: [],
    structs: [{ name: "DemoEvents", new_shim: "__wbg_demoevents_new_1234", free: (p) => { freedPtr = p; } }],
    exports: [{
      name: "ping",
      class: "DemoEvents",
      free: (p) => { freedPtr = p; },
      fn: (selfPtr, x) => { seenSelf = selfPtr; return { prim1: (x | 0) + 5 }; },
      desc: () => {
        // FUNCTION, 0, 1 arg (I32=4; `self` is not described), ret I32=4
        for (const t of [15, 0, 1, 4, 4, 4]) rt.__wbindgen_describe(t);
      },
    }, {
      name: "command",
      class: "DemoEvents",
      fn: (selfPtr, ...abi) => { command = { selfPtr, abi }; },
      desc: () => {
        // FUNCTION, 0, 2 args (REF=19 STRING=18, REF SLICE=22 U8=1), ret UNIT=33
        for (const t of [15, 0, 2, 19, 18, 19, 22, 1, 33, 33]) rt.__wbindgen_describe(t);
      },
    }],
  }];
  const ex = rt.initWbg();
  const handle = rt.__wbg_demoevents_new_1234(777);
  const inst = w.takeObject(handle);
  assert.ok(inst instanceof ex.DemoEvents);
  assert.equal(inst.ping(10), 15);
  assert.equal(seenSelf, 777);
  // Every declared argument arrives, each in its four ABI words.
  inst.command("reset", new ctx.Uint8Array([7, 8, 9]));
  assert.equal(command.selfPtr, 777);
  assert.equal(command.abi.length, 8);
  const bytesAt = (at) => [...rt.U8.slice(command.abi[at], command.abi[at] + command.abi[at + 1])];
  assert.equal(String.fromCharCode(...bytesAt(0)), "reset");
  assert.deepEqual(bytesAt(4), [7, 8, 9]);
  inst.free();
  assert.equal(freedPtr, 777);
}

// 5. instanceof returns bare 1/0, _wbg_cb_unref borrows without double-free, and dotted
//    `Uint8Array.prototype.set.call` writes back into `&mut [u8]`.
{
  const ctx = loadRuntime();
  const rt = ctx.__rt;
  const w = rt._wbg;
  let unrefCalls = 0;

  ctx.__wbg_programs = [{
    inline_js: [],
    imports: [
      { kind: "type", shim: "__wbg_instanceof_Uint8Array_test", name: "Uint8Array", ns: [] },
      { kind: "fn", shim: "__wbg__wbg_cb_unref_test", name: "_wbg_cb_unref" },
      {
        kind: "fn",
        shim: "__wbg_prototypesetcall_test",
        ns: ["Uint8Array"],
        name: "prototype.set.call",
        desc: () => {
          // FUNCTION, 0, 2 args: REFMUT(SLICE(U8)), REF(NAMED_EXTERNREF("Uint8Array")), ret UNIT
          const nm = Array.from("Uint8Array", (c) => c.charCodeAt(0));
          for (const t of [15, 0, 2, 20, 22, 1, 19, 25, nm.length, ...nm, 33, 33]) {
            rt.__wbindgen_describe(t);
          }
        },
      },
    ],
    exports: [],
  }];
  rt.initWbg();

  // instanceof returns bare numeric 1 / 0 (not { prim1 }).
  const arrIdx = w.addHeapObject(new ctx.Uint8Array([9, 8, 7]));
  const strIdx = w.addHeapObject("not-a-typed-array");
  assert.strictEqual(rt.__wbg_instanceof_Uint8Array_test(arrIdx), 1);
  assert.strictEqual(rt.__wbg_instanceof_Uint8Array_test(strIdx), 0);

  // _wbg_cb_unref borrows (does not free), so subsequent drop does not corrupt free list.
  const cb = () => {};
  cb._wbg_cb_unref = () => { unrefCalls += 1; };
  const cbIdx = w.addHeapObject(cb);
  rt.__wbg__wbg_cb_unref_test(cbIdx);
  assert.equal(unrefCalls, 1);
  assert.equal(w.getObject(cbIdx), cb);
  rt.__wbindgen_object_drop_ref(cbIdx);
  rt.__wbindgen_object_drop_ref(cbIdx); // idempotent double-drop guard
  const nextA = w.addHeapObject({ a: 1 });
  const nextB = w.addHeapObject({ b: 2 });
  assert.notEqual(nextA, nextB);
  assert.deepEqual(w.getObject(nextA), { a: 1 });
  assert.deepEqual(w.getObject(nextB), { b: 2 });

  // Uint8Array.prototype.set.call writes into linear memory and into Object-model byte arrays.
  const linDst = rt.lin_alloc(3, 1);
  rt.__wbg_prototypesetcall_test(linDst, 3, 0, 0, arrIdx, 0, 0, 0);
  assert.deepEqual([...rt.U8.slice(linDst, linDst + 3)], [9, 8, 7]);
  rt.lin_dealloc(linDst, 3, 1);

  const objBuf = [0, 0, 0];
  const objAddr = rt.addr({ buf: objBuf, off: 0 }, 1);
  rt.__wbg_prototypesetcall_test(objAddr, 3, 0, 0, arrIdx, 0, 0, 0);
  assert.deepEqual(objBuf, [9, 8, 7]);
}

// 6. T.STRING_ENUM descriptor parsing + decode/encode (e.g. ResizeObserverBoxOptions).
{
  const ctx = loadRuntime();
  const rt = ctx.__rt;
  const w = rt._wbg;
  ctx.__wbg_string_enums = {
    ResizeObserverBoxOptions: ["content-box", "border-box", "device-pixel-content-box"],
  };
  const nm = Array.from("ResizeObserverBoxOptions", (c) => c.charCodeAt(0));
  const cr = Array.from("web-sys", (c) => c.charCodeAt(0));
  const stream = [w.T.STRING_ENUM, nm.length, ...nm, 3, cr.length, ...cr, 42];
  const desc = w.parseDesc(stream, { i: 0 });
  assert.equal(desc.name, "ResizeObserverBoxOptions");
  assert.equal(desc.count, 3);
  assert.equal(w.decodeFromWasm(desc, 0, 0, 0, 0), "content-box");
  assert.equal(w.decodeFromWasm(desc, 1, 0, 0, 0), "border-box");
  assert.equal(w.decodeFromWasm(desc, 3, 0, 0, 0), undefined);
  assert.equal(w.encodeToWasm(desc, "border-box")[0], 1);
  assert.equal(w.encodeToWasm(desc, "unknown")[0], 3);
  const optDesc = { tag: w.T.OPTIONAL, inner: desc };
  assert.equal(w.decodeFromWasm(optDesc, 1, 0, 0, 0), "border-box");
  assert.equal(w.decodeFromWasm(optDesc, 4, 0, 0, 0), undefined);
  assert.equal(w.encodeToWasm(optDesc, undefined)[0], 4);
}

// 7. Slice 2C: vec_from_raw with wbg linear bytes + __rt.dealloc with synthetic _ADDR_BASE.
{
  const ctx = loadRuntime();
  const rt = ctx.__rt;
  const w = rt._wbg;

  // wbg writeString / writeBytes -> linear address -> vec_from_raw -> Object-model JS Array.
  const [linPtr, linLen] = w.writeString("hello-vec");
  assert.ok(rt.lin_is_live(linPtr));
  const vecSlot = rt.vec_from_raw(linPtr, linLen, 1, "u8");
  assert.ok(!rt.lin_is_live(linPtr), "vec_from_raw must free consumed linear buffer");
  assert.ok(Array.isArray(vecSlot.buf));
  assert.equal(rt.bytes_str(vecSlot.buf, vecSlot.off, linLen), "hello-vec");

  // Multi-byte scalar Vec<u32> from wbg linear memory.
  const u32Ptr = rt.lin_alloc(12, 4);
  rt.DV.setUint32(u32Ptr, 111, true);
  rt.DV.setUint32(u32Ptr + 4, 222, true);
  rt.DV.setUint32(u32Ptr + 8, 333, true);
  const u32Slot = rt.vec_from_raw(u32Ptr, 3, 4, "u32");
  assert.ok(!rt.lin_is_live(u32Ptr));
  assert.deepEqual(u32Slot.buf, [111, 222, 333]);

  // Synthetic _ADDR_BASE pointer returned to JS and freed via __rt.dealloc (__wbindgen_free).
  const allocSlot = rt.vec_alloc(4);
  allocSlot.buf[0] = 10;
  allocSlot.buf[1] = 20;
  allocSlot.buf[2] = 30;
  allocSlot.buf[3] = 40;
  const synthAddr = rt.addr(allocSlot, 1);
  assert.ok(synthAddr >= rt._ADDR_BASE);
  assert.deepEqual([...w.readBytes(synthAddr, 4)], [10, 20, 30, 40]);
  rt.dealloc(synthAddr, 4, 1);
  assert.equal(allocSlot.buf.length, 0);

  // vec_clear_slot clears popped JS Array slots.
  const popSlot = rt.vec_alloc(2);
  popSlot.buf[0] = { k: 1 };
  popSlot.buf[1] = { k: 2 };
  rt.vec_clear_slot({ buf: popSlot.buf, off: 1 });
  assert.deepEqual(popSlot.buf[0], { k: 1 });
  assert.equal(popSlot.buf[1], undefined);
}

// 8. Slice 2D: JS-native dual-state String helpers + wbg String round-trip.
{
  const ctx = loadRuntime();
  const rt = ctx.__rt;
  const w = rt._wbg;

  assert.equal(rt.str_as_str(0), "");
  assert.equal(rt.str_as_str("hello"), "hello");
  let s = rt.str_from_str("héllo");
  s = rt.str_push_char(s, " ".codePointAt(0));
  s = rt.str_push_char(s, "🦀".codePointAt(0));
  s = rt.str_push_str(s, "!");
  assert.equal(rt.str_as_str(s), "héllo 🦀!");

  // Demote multi-byte JS string to raw Vec<u8> buffer and read via wbg.readString.
  const [slot, len, cap] = rt.str_into_raw(s, 32);
  assert.equal(len, 12);
  assert.equal(cap, 32);
  assert.ok(Array.isArray(slot.buf));
  assert.equal(rt.bytes_str(slot.buf, slot.off, len), "héllo 🦀!");
  const synthAddr = rt.addr(slot, 1);
  assert.equal(w.readString(synthAddr, len), "héllo 🦀!");
  rt.vec_dealloc(slot, cap, 1, 1);

  // Empty string with zero capacity returns a dangling pointer with cap 0.
  const [dPtr, dLen, dCap] = rt.str_into_raw(0, 0);
  assert.equal(dLen, 0);
  assert.equal(dCap, 0);
  assert.ok(rt._dangling_of.has(dPtr.buf));

  // wbg writeString -> linear bytes -> vec_from_raw -> bytes_str round-trip (UTF-8 emoji).
  const [wPtr, wLen] = w.writeString("wbg-🚀-ok");
  const wSlot = rt.vec_from_raw(wPtr, wLen, 1, "u8");
  assert.equal(rt.bytes_str(wSlot.buf, wSlot.off, wLen), "wbg-🚀-ok");
}

// 9. #[wasm_bindgen(start)] runs after every program's imports & exports are bound.
{
  const ctx = loadRuntime();
  const rt = ctx.__rt;
  const events = [];
  ctx.__wbg_programs = [
    {
      inline_js: [],
      imports: [],
      exports: [],
      start: () => {
        events.push(`start:${typeof ctx.__wbg_exports.ping}:${rt.__wbg_tag_test().prim1 >= 1028}`);
        events.push(`ping:${ctx.__wbg_exports.ping(40)}`);
      },
    },
    {
      inline_js: [],
      imports: [{ kind: "string", shim: "__wbg_tag_test", value: "ready" }],
      exports: [
        {
          name: "ping",
          fn: (x) => ({ prim1: (x | 0) + 2 }),
          desc: () => {
            for (const t of [15, 0, 1, 4, 4, 4]) rt.__wbindgen_describe(t);
          },
        },
      ],
    },
  ];
  const ex = rt.initWbg();
  assert.equal(ex.ping(1), 3);
  assert.deepEqual(events, ["start:function:true", "ping:42"]);
}

// 10. Exported struct #[wasm_bindgen(getter)] / setter bindings.
{
  const ctx = loadRuntime();
  const rt = ctx.__rt;
  const w = rt._wbg;
  let stored = 17;
  ctx.__wbg_programs = [{
    inline_js: [],
    imports: [],
    structs: [{ name: "DocsCtrl", new_shim: "__wbg_docsctrl_new_test" }],
    exports: [
      {
        name: "adopted_nodes",
        class: "DocsCtrl",
        op: "getter",
        prop: "adopted_nodes",
        fn: (_selfPtr) => ({ prim1: stored }),
        desc: () => {
          for (const t of [15, 0, 0, 5, 5]) rt.__wbindgen_describe(t);
        },
      },
      {
        name: "set_adopted_nodes",
        class: "DocsCtrl",
        op: "setter",
        prop: "adopted_nodes",
        fn: (_selfPtr, v) => { stored = v >>> 0; },
        desc: () => {
          for (const t of [15, 0, 1, 5, 33, 33]) rt.__wbindgen_describe(t);
        },
      },
    ],
  }];
  rt.initWbg();
  const ctrl = w.takeObject(rt.__wbg_docsctrl_new_test(99));
  assert.equal(ctrl.adopted_nodes, 17);
  ctrl.adopted_nodes = 42;
  assert.equal(ctrl.adopted_nodes, 42);

  // __rt.addr <-> __rt.from_addr round-trips Object-model field slots (e.g. Rc::into_raw / from_raw)
  // and array slots while leaving null / dangling / linear addresses untouched.
  const rcInner = { strong: 1, weak: 1, value: { count: 99 } };
  const fieldSlot = { buf: rcInner, off: "value" };
  const fieldAddr = rt.addr(fieldSlot, 8);
  assert.ok(fieldAddr >= rt._ADDR_BASE);
  const recoveredField = rt.from_addr(fieldAddr, 8);
  assert.equal(recoveredField.buf, rcInner);
  assert.equal(recoveredField.off, "value");
  assert.equal(recoveredField.buf[recoveredField.off].count, 99);

  const arrBuf = [10, 20, 30];
  const arrAddr = rt.addr({ buf: arrBuf, off: 2 }, 4);
  const recoveredArr = rt.from_addr(arrAddr, 4);
  assert.equal(recoveredArr.buf, arrBuf);
  assert.equal(recoveredArr.off, 2);
  assert.equal(rt.from_addr(0, 8), 0);
  assert.equal(rt.from_addr(8, 8), 8);
}

// 9. Incremental bindWbgChunk + __nv_split_table registration for lazy split chunks.
{
  const ctx = loadRuntime();
  const rt = ctx.__rt;
  assert.equal(typeof rt.bindWbgChunk, "function");
  assert.equal(typeof rt.__nv_split_table, "object");
  ctx.__wbg_rt = { malloc: (n, a) => rt.lin_alloc(n, a) };
  ctx.__wbg_programs = [
    {
      inline_js: [],
      imports: [],
      exports: [
        {
          name: "primary_fn",
          fn: () => ({ prim1: 10 }),
          desc: () => {
            for (const t of [15, 0, 0, 4, 4]) rt.__wbindgen_describe(t);
          },
        },
      ],
    },
  ];
  const primaryExp = rt.initWbg();
  assert.equal(primaryExp.primary_fn(), 10);

  // Simulate lazy chunk load: merges localMods + stringEnums + binds chunk-only wbg import.
  const chunkExp = rt.bindWbgChunk(
    [
      {
        inline_js: ["export function lazyGreet(s) { return 'lazy:' + s; }"],
        imports: [
          {
            module: { inline: 0 },
            kind: "fn",
            shim: "__wbg_lazy_greet_chunk",
            name: "lazyGreet",
            desc: () => {
              for (const t of [15, 0, 1, 18, 18, 18]) rt.__wbindgen_describe(t);
            },
          },
        ],
        exports: [],
      },
    ],
    { "/snippets/chunk/mod.js": "export const answer = 7;" },
    { LazyEnum: ["a", "b"] },
  );
  assert.equal(chunkExp.primary_fn(), 10);
  assert.equal(ctx.__wbg_local_modules["/snippets/chunk/mod.js"], "export const answer = 7;");
  assert.deepEqual(ctx.__wbg_string_enums.LazyEnum, ["a", "b"]);
  const bytes = new TextEncoder().encode("ok");
  const ptr = rt.lin_alloc(bytes.length, 1);
  rt.U8.set(bytes, ptr);
  const ret = rt.__wbg_lazy_greet_chunk(ptr, bytes.length, undefined, undefined);
  const got = new TextDecoder().decode(rt.U8.subarray(ret.prim1, ret.prim1 + ret.prim2));
  assert.equal(got, "lazy:ok");

  rt.__nv_split_table.lazy = (x) => x + 1;
  assert.equal(rt.__nv_split_table.lazy(41), 42);
}

// 11. Lazy descriptor parsing & self-replacing monomorphic DOM fast paths.
{
  const ctx = loadRuntime();
  const rt = ctx.__rt;
  let unusedDescCalls = 0, usedDescCalls = 0, catchExn = null;
  ctx.__wbg_rt = { malloc: (n, a) => rt.lin_alloc(n, a), exn_store: (i) => { catchExn = i; } };
  ctx.__wbg_programs = [{
    inline_js: [],
    imports: [
      { kind: "fn", shim: "__wbg_unused_imp", op: "getter", prop: "x", desc: () => { unusedDescCalls++; } },
      { kind: "fn", shim: "__wbg_get_tag", op: "getter", prop: "tag",
        desc: () => { usedDescCalls++; for (const t of [15, 0, 1, 19, 24, 18, 18]) rt.__wbindgen_describe(t); } },
      { kind: "fn", shim: "__wbg_set_attr", op: "method", name: "setAttr", catch: true,
        desc: () => { for (const t of [15, 0, 3, 19, 24, 18, 18, 33, 33]) rt.__wbindgen_describe(t); } },
      { kind: "fn", shim: "__wbg_set_prop", op: "setter", prop: "label",
        desc: () => { for (const t of [15, 0, 2, 19, 24, 18, 33, 33]) rt.__wbindgen_describe(t); } },
    ],
    exports: [],
  }];
  rt.initWbg();
  assert.equal(unusedDescCalls, 0, "unused import desc must not run at initWbg");
  assert.equal(usedDescCalls, 0, "used import desc must defer until first call");
  const stubBefore = rt.__wbg_get_tag;
  const el = { tag: "div", label: "", attrs: {}, setAttr(k, v) { if (k === "!") throw new Error("bad"); this.attrs[k] = v; } };
  const elIdx = rt._wbg.addHeapObject(el);
  const r1 = rt.__wbg_get_tag(elIdx);
  assert.equal(usedDescCalls, 1, "desc runs once on first call");
  assert.notEqual(rt.__wbg_get_tag, stubBefore, "shim replaces itself with specialized fast path");
  assert.equal(rt._wbg.readString(r1.prim1, r1.prim2), "div");
  const r2 = rt.__wbg_get_tag(elIdx);
  assert.equal(usedDescCalls, 1, "second call skips desc capture");
  assert.equal(rt._wbg.readString(r2.prim1, r2.prim2), "div");
  const [kp, kl] = rt._wbg.writeString("id");
  const [vp, vl] = rt._wbg.writeString("hero");
  rt.__wbg_set_attr(elIdx, 0, 0, 0, kp, kl, 0, 0, vp, vl, 0, 0);
  assert.equal(el.attrs.id, "hero");
  rt.__wbg_set_prop(elIdx, 0, 0, 0, vp, vl, 0, 0);
  assert.equal(el.label, "hero");
  const [bp, bl] = rt._wbg.writeString("!");
  rt.__wbg_set_attr(elIdx, 0, 0, 0, bp, bl, 0, 0, vp, vl, 0, 0);
  assert.notEqual(catchExn, null, "fast-path catch must forward exception to exn_store");
}

import "./wbg_bind.test.mjs";
console.log("wbg.test.mjs: all assertions passed");
