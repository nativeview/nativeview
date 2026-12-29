// Runtime shim for rustc-codegen-js: the members every program reaches through
// `__rt`, in fragments (this file first; scripts/env.sh lists the order).
//
// The fragments are concatenated into one plain script (NOT an ES module),
// build/shim.js, which is concatenated ahead of the compiled output, so it only
// assigns to globalThis. The backend lowers every call to a foreign item to
// `__rt.<symbol_name>(args...)`, so the keys here are exactly the `extern "C"`
// symbol names declared by examples/mini_core.rs.
//
// That script is also the single source of the ES module form a program
// compiled with `-Cllvm-args=js-modules=esm` imports. That form is derived from
// it by scripts/make-esm-shim.mjs, which evaluates the script and appends an
// export clause naming the members it installed -- so a member added here is
// exported by the next run, and there is nothing to keep in step by hand. Keep
// installing members on `globalThis.__rt`; do not add an `export` to a
// fragment, which would stop every page that loads the shim with a plain
// `<script src>`.

globalThis.__rt = {
  js_log_i32: (x) => console.log(x),
  // i64/u64/i128 arrive as BigInt; `toString` prints them bare, without the
  // trailing `n` that `console.log(1n)` would add.
  js_log_i64: (x) => console.log(x.toString()),
  js_log_f64: (x) => console.log(x),
  js_log_bool: (x) => console.log(x),
  js_log_str: (s) => console.log(globalThis.__rt.as_str(s)),
  js_abort: (msg) => {
    throw new Error("rust abort: " + msg);
  },
  // Compact trap helper emitted in minified builds (`js-minify=on`) for unreachable paths.
  u: () => {
    throw new Error("unreachable");
  },
  // Shared check for plain JS arrays and static/UTF-8 `Uint8Array` byte buffers.
  _isBuf: (v) => Array.isArray(v) || v instanceof Uint8Array,
};

// ---------------------------------------------------------------------------
// Numerics (S1-M2). Append below, do not reorder.
//
// Helpers the backend emits calls to for operations that have no short inline
// JavaScript spelling. They are not foreign items, so they live outside the
// object literal above; the naming rule is the same, `__rt.<name>(...)`.
// ---------------------------------------------------------------------------

// A float to integer cast, which Rust defines as saturating: an input past the
// destination's range clamps to its end, and NaN becomes zero. `min` and `max`
// are the destination type's bounds, passed as literals by the backend.
//
// The clamp comes before the truncation, so `Infinity` and huge finite values
// both land on `max` instead of reaching the bitwise operators as NaN.
globalThis.__rt.f2i = (x, min, max) => {
  if (Number.isNaN(x)) return 0;
  if (x <= min) return min;
  if (x >= max) return max;
  return Math.trunc(x);
};

// The same cast for a BigInt destination: `bits` wide, `signed` or not. The
// bounds are computed here rather than passed in, because they do not fit a
// JS number and so cannot be literals in the argument list.
globalThis.__rt.f2i_big = (x, bits, signed) => {
  if (Number.isNaN(x)) return 0n;
  const width = BigInt(bits);
  const min = signed ? -(1n << (width - 1n)) : 0n;
  const max = signed ? (1n << (width - 1n)) - 1n : (1n << width) - 1n;
  // Compare in floats: `BigInt(x)` throws on a non-integral or infinite `x`.
  if (x <= Number(min)) return min;
  if (x >= Number(max)) return max;
  return BigInt(Math.trunc(x));
};

// ---------------------------------------------------------------------------
// Fat pointers (S1-M4). Append below, do not reorder.
//
// `&[T]`/`&mut [T]` are `{ buf, off, len }` and `&dyn Trait` is `{ ptr, meta }`,
// both built inline by the backend; nothing here is needed for them. What is
// needed is a write through a reference to an aggregate.
// ---------------------------------------------------------------------------

// `*target = value` where the pointee is an aggregate: every alias has to see
// the new contents, so the object is overwritten in place rather than rebound.
//
// `Object.assign` alone is wrong for an enum: assigning a variant with fewer
// fields over one with more leaves the old payload keys beside the new `TAG`,
// and a later read of the *new* variant's field would find a stale value. So
// the old keys go first. An array (a tuple, an array, a closure environment)
// truncates instead, since `delete` cannot remove its `length`.
globalThis.__rt.overwrite = (target, value) => {
  if (target !== null && typeof target === "object" && target._enumLinAddr !== undefined) {
    if (target._enumWrite !== undefined) target._enumWrite(value);
    else if (value !== null && typeof value === "object") {
      if ("$" in target) target.$ = value.$;
      else target.TAG = value.TAG;
    }
    return target;
  }
  if (globalThis.__rt._elem_views && globalThis.__rt._elem_views.has(target)) {
    for (let i = 0; i < value.length; i++) target[i] = value[i];
    return target;
  }
  if (Array.isArray(target)) {
    target.length = 0;
  } else if (ArrayBuffer.isView(target)) {
    target.set(value);
    return target;
  } else {
    for (const key of Object.keys(target)) delete target[key];
  }
  return Object.assign(target, value);
};

// Shallow-copies a JS aggregate read by value through a reference so a
// subsequent `__rt.overwrite` on the referent does not clobber the read value.
globalThis.__rt.shallow_copy = (v) => {
  if (Array.isArray(v) || ArrayBuffer.isView(v)) return v.slice();
  if (v !== null && typeof v === "object") return Object.assign({}, v);
  return v;
};

// Deep-copies a pure-value JS aggregate tree (no references, pointers, slices, or boxes inside),
// replacing thousands of monomorphized per-type `clone$*` helpers.
globalThis.__rt.clone_val = function clone_val(v) {
  if (v === null || typeof v !== "object") return v;
  if (Array.isArray(v)) {
    const n = v.length;
    const out = new Array(n);
    for (let i = 0; i < n; i++) out[i] = clone_val(v[i]);
    return out;
  }
  if (ArrayBuffer.isView(v)) return v.slice();
  const out = {};
  for (const k in v) out[k] = clone_val(v[k]);
  return out;
};

// carrying_mul_add(lhs, rhs, carry, add, bits, signed):
// Returns [low, high] where `low` is unsigned `bits`-bit and `high` is
// signed/unsigned `bits`-bit, computing `lhs * rhs + carry + add`.
globalThis.__rt.carrying_mul_add = (lhs, rhs, carry, add, bits, signed) => {
  const b = BigInt(bits);
  const full = BigInt(lhs) * BigInt(rhs) + BigInt(carry) + BigInt(add);
  const low = BigInt.asUintN(bits, full);
  const shifted = full >> b;
  const high = signed ? BigInt.asIntN(bits, shifted) : BigInt.asUintN(bits, shifted);
  return bits <= 32 ? [Number(low), Number(high)] : [low, high];
};

globalThis.__rt.ctpop = (v, bits) => {
  if (typeof v === "bigint") {
    let x = BigInt.asUintN(bits, v);
    let n = 0;
    while (x !== 0n) { x &= x - 1n; n++; }
    return n;
  }
  let x = (v >>> 0) & (bits >= 32 ? 0xffffffff : ((1 << bits) - 1));
  x = x - ((x >>> 1) & 0x55555555);
  x = (x & 0x33333333) + ((x >>> 2) & 0x33333333);
  return Math.imul((x + (x >>> 4)) & 0x0f0f0f0f, 0x01010101) >>> 24;
};

globalThis.__rt.bitreverse = (v, bits) => {
  if (typeof v === "bigint") {
    let x = BigInt.asUintN(bits, v);
    let out = 0n;
    for (let i = 0; i < bits; i++) {
      out = (out << 1n) | (x & 1n);
      x >>= 1n;
    }
    return out;
  }
  let x = v >>> 0;
  let out = 0;
  for (let i = 0; i < bits; i++) {
    out = ((out << 1) | (x & 1)) >>> 0;
    x >>>= 1;
  }
  return out >>> 0;
};

globalThis.__rt.copysign = (x, y) => {
  const a = Math.abs(x);
  return y < 0 || Object.is(y, -0) ? -a : a;
};

(() => {
  let dv;
  const getDv = () => dv || (dv = new DataView(new ArrayBuffer(8)));
  const rt = globalThis.__rt;
  rt.f32_u32 = (x) => { const d = getDv(); d.setFloat32(0, x, true); return d.getUint32(0, true); };
  rt.f32_i32 = (x) => { const d = getDv(); d.setFloat32(0, x, true); return d.getInt32(0, true); };
  rt.u32_f32 = (x) => { const d = getDv(); d.setUint32(0, x, true); return d.getFloat32(0, true); };
  rt.f64_u64 = (x) => { const d = getDv(); d.setFloat64(0, x, true); return d.getBigUint64(0, true); };
  rt.f64_i64 = (x) => { const d = getDv(); d.setFloat64(0, x, true); return d.getBigInt64(0, true); };
  rt.u64_f64 = (x) => { const d = getDv(); d.setBigUint64(0, x === undefined ? 0n : x, true); return d.getFloat64(0, true); };
})();

globalThis.__rt.b64 = (s) => {
  if (typeof Uint8Array.fromBase64 === "function") return Uint8Array.fromBase64(s);
  const bin = atob(s);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
};

globalThis.__rt.b64a = (s) => {
  const u = globalThis.__rt.b64(s);
  const n = u.length;
  const out = new Array(n);
  for (let i = 0; i < n; i++) out[i] = u[i];
  return out;
};

// Standard C libm externs (`std::f32` / `std::f64` transcendental methods).
(() => {
  const rt = globalThis.__rt;
  const f = Math.fround;
  const libm = {
    sin: Math.sin, cos: Math.cos, tan: Math.tan,
    asin: Math.asin, acos: Math.acos, atan: Math.atan, atan2: Math.atan2,
    sinh: Math.sinh, cosh: Math.cosh, tanh: Math.tanh,
    asinh: Math.asinh, acosh: Math.acosh, atanh: Math.atanh,
    exp: Math.exp, exp2: (x) => 2 ** x, expm1: Math.expm1,
    log: Math.log, log2: Math.log2, log10: Math.log10, log1p: Math.log1p,
    pow: Math.pow, cbrt: Math.cbrt, hypot: Math.hypot, sqrt: Math.sqrt,
    fabs: Math.abs, floor: Math.floor, ceil: Math.ceil, trunc: Math.trunc,
    round: (x) => (x < 0 ? -Math.floor(-x + 0.5) : Math.floor(x + 0.5)),
    fmod: (x, y) => x % y, fma: (x, y, z) => x * y + z, ldexp: (x, n) => x * 2 ** n,
    copysign: rt.copysign,
  };
  for (const [k, fn] of Object.entries(libm)) {
    if (rt[k] === undefined) rt[k] = fn;
    if (rt[k + "f"] === undefined) rt[k + "f"] = (...a) => f(fn(...a));
  }
})();
