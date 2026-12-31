// Loads the runtime fragments into a fresh context, so that every test starts with no
// linear memory, an empty handle table and no registered heap blocks.
import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";

const dir = path.dirname(new URL(import.meta.url).pathname);

const CORE = ["core", "struct_views", "pointer", "erasure", "runs", "casts", "addr_views", "addr_state", "addr_linear", "addrs", "text", "heap", "host", "hmap", "linear", "linear_views"];

// The constructors are this realm's, so that `instanceof` answers for values from either side.
export function loadContext(parts = CORE) {
  const ctx = vm.createContext({
    console, TextDecoder, TextEncoder, Uint8Array, Int8Array, Uint16Array, Int16Array,
    Uint32Array, Int32Array, Float32Array, Float64Array, Uint8ClampedArray, BigInt64Array, BigUint64Array,
    ArrayBuffer, DataView, Map, Set, WeakMap, WeakSet, Proxy, Reflect, Symbol,
    BigInt, Object, Array, Number, String, Boolean, Error, TypeError, RangeError,
    Math, Date, JSON, Promise, RegExp, Function, FinalizationRegistry, atob,
  });
  ctx.globalThis = ctx;
  for (const part of parts) {
    const src = fs.readFileSync(path.join(dir, `${part}.js`), "utf8");
    vm.runInContext(src, ctx, { filename: `${part}.js` });
  }
  return ctx;
}

export const loadRuntime = () => loadContext().__rt;
export const loadBindgen = () => loadContext([...CORE, "wbg", "wbg_bind"]);
