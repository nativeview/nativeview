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
// the keys that the new value does not have go first. The others are assigned, because
// one may be an accessor by now (`to_linear`). An array (a tuple, an array, a closure
// environment) truncates instead, since `delete` cannot remove its `length`.
globalThis.__rt.overwrite = (target, value) => {
  if (target !== null && typeof target === "object" && target._enumLinAddr !== undefined) {
    if (target._enumWrite !== undefined) target._enumWrite(value);
    else if (value !== null && typeof value === "object") {
      if ("$" in target) target.$ = value.$;
      else target.TAG = value.TAG;
    }
    return target;
  }
  if (globalThis.__rt._view_home?.has(target)) {
    for (let i = 0; i < value.length; i++) target[i] = value[i];
    return target;
  }
  if (target !== null && typeof target === "object" && !globalThis.__rt._struct_views.has(target)
      && (("TAG" in target && target.TAG !== value?.TAG) || ("$" in target && target.$ !== value?.$))) {
    for (const key of Object.keys(target)) delete target[key];
    globalThis.__rt._bound_containers.delete(target);
    globalThis.__rt._unmove_fields?.(target);
    const out = Object.assign(target, value);
    globalThis.__rt._on_enum_switch?.(target);
    return out;
  }
  if (globalThis.__rt._struct_views.has(target) || globalThis.__rt._bound_containers.has(target)) {
    if (Array.isArray(target)) {
      for (let i = 0; i < target.length && i < value.length; i++) target[i] = value[i];
      globalThis.__rt._on_enum_switch?.(target);
      return target;
    }
    const out = Object.assign(target, value);
    globalThis.__rt._on_enum_switch?.(target);
    return out;
  }
  if (Array.isArray(target)) {
    if (target.length !== value?.length) target.length = 0;
  } else if (ArrayBuffer.isView(target)) {
    target.set(value);
    return target;
  } else {
    for (const key of Object.keys(target)) if (value?.[key] === undefined) delete target[key];
  }
  const out = Object.assign(target, value);
  globalThis.__rt._on_enum_switch?.(target);
  return out;
};

// Reads `buf[off]` without invoking lazy linear spare-slot getters (`get._peek`) (`P0-3`).
globalThis.__rt._peek = (buf, off) => {
  if (Array.isArray(buf) && typeof off === "number") {
    const d = Object.getOwnPropertyDescriptor(buf, off);
    if (d !== undefined && typeof d.get === "function" && d.get._peek !== undefined) return d.get._peek();
  }
  return buf?.[off];
};
globalThis.__rt._has_obj = (buf) => {
  if (!Array.isArray(buf)) return false;
  for (let i = 0; i < buf.length; i++) {
    const d = Object.getOwnPropertyDescriptor(buf, i);
    if (d === undefined) continue;
    if ("value" in d) { if (d.value !== null && typeof d.value === "object") return true; }
    else if (d.get?._peek !== undefined) {
      const v = d.get._peek();
      if ((v !== null && typeof v === "object") || d.get._snap !== undefined) return true;
    }
  }
  return false;
};

// made(p, n, fs): the aggregate that `p` points to, for somebody who is about to write a part of it.
// Nothing is there as long as nothing was written (`MaybeUninit`, fresh memory), and then it is made
// here: an object, or an array of `n`. When `fs` is provided, also pins the element into `_homes`.
globalThis.__rt.made = (p, n, fs) => {
  const rt = globalThis.__rt;
  const fresh = () => (n === undefined ? {} : new Array(n));
  if (typeof p === "number") {
    if (rt.lin_obj_get(p) === undefined) rt.lin_obj_set(p, fresh());
    return rt.lin_obj_get(p);
  }
  if (!("buf" in p)) return p;
  const { buf, off } = p;
  const d = Array.isArray(buf) && typeof off === "number" ? Object.getOwnPropertyDescriptor(buf, off) : undefined;
  const isLazy = d !== undefined && typeof d.get === "function" && d.get._peek !== undefined;
  if (!isLazy && buf[off] === undefined) {
    rt._heap_block(buf);
    rt._put(buf, off, fresh());
  }
  return fs !== undefined ? rt._pin(buf, off, p.fo, p.fo !== undefined ? (p.fs ?? fs) : fs, p.fl) : buf[off];
};

// unref(p): raw pointer form of a reference whose pointee type was erased (`&dyn Trait` data half).
globalThis.__rt.unref = (p) => {
  if (p === null || typeof p !== "object") return p;
  if (("buf" in p && "off" in p) || ("ptr" in p && "meta" in p)) return p;
  return globalThis.__rt.box(p);
};

// dyn_bytes(fat, size): byte view of a trait object's concrete record (including headers when wider).
globalThis.__rt.dyn_bytes = (fat, size = fat.meta[1]) => {
  const raw = globalThis.__rt.unref(fat.ptr);
  return size > 1 ? globalThis.__rt.scale(raw, size) : raw;
};

// _indexed(length, get, set, target): what looks like an array of `length()` elements that `get(i)` reads
// and `set(i, v)` writes. It is one to `Array.isArray`, too, if `target` is.
globalThis.__rt._indexed = (length, get, set, target = {}) => {
  const indexOf = (k) => (typeof k === "string" ? Number(k) : NaN);
  return new Proxy(target, {
    get: (t, k, self) => {
      if (k === "length") return length();
      const i = indexOf(k);
      return Number.isInteger(i) ? get(i) : Reflect.get(t, k, self);
    },
    set: (_t, k, v) => {
      const i = indexOf(k);
      if (!Number.isInteger(i)) return false;
      set(i, v);
      return true;
    },
    has: (t, k) => k === "length" || Number.isInteger(indexOf(k)) || Reflect.has(t, k),
  });
};

// _known(buf, name, make): the view of `buf` that `make` made when the first pointer asked for that name.
// Two pointers to one place name one buffer, and a reference to what is in it is one object.
globalThis.__rt._views = new WeakMap();
globalThis.__rt._known = (buf, name, make) => {
  const { _views } = globalThis.__rt;
  let known = _views.get(buf);
  if (known === undefined) _views.set(buf, (known = new Map()));
  let view = known.get(name);
  if (view === undefined) known.set(name, (view = make()));
  return view;
};

// restruct(p, spec): a pointer to a struct (`spec.from`), as a pointer to another one (`spec.to`)
// whose fields are where the first has some, too, by other names or as other types. In the object
// model that is an object with accessors. `spec.fields` has, for the name of each, the path that
// leads to the field in the struct that is there, and how that is shown: as it is, as a struct by
// `fields` of its own, or from one kind as another (`recast`). The kind of an enum that is a pointer
// or nothing is `["?", tag, some, none, key]`: what the object has its variant under, the two
// variants, and what it has the pointer under. `size` and `step` are the sizes of the two. If they
// are the same, the pointer reaches the structs next to it as well.
globalThis.__rt._struct_views = new WeakSet();
globalThis.__rt._bound_containers = new WeakSet();
globalThis.__rt._has_bound_descendant = new WeakSet();
globalThis.__rt._has_pinned_descendant = new WeakSet();

// _own(v): a value that is about to leave its place. One that is shown there as another struct,
// backed by linear memory (`_bound_containers`), exposed/pinned (`_addrs`/`_boxes`/`_homes`), or
// encloses one is copied into a plain independent object.
globalThis.__rt._own = (v) => {
  const rt = globalThis.__rt;
  if (v === null || typeof v !== "object" || ArrayBuffer.isView(v) || v instanceof Map || v instanceof Set) return v;
  if ("buf" in v && "off" in v) return v;
  if (rt._view_home.has(v)) return Array.prototype.slice.call(v);
  const blk = Array.isArray(v) ? rt._blocks?.get(v) : undefined;
  const isStackBlk = Boolean(blk?.stack);
  const exposed = rt._addrs?.has(v) || rt._addrs?.has(rt._valid_box(v)?.buf) || rt._homes?.has(v);
  if (!exposed && !isStackBlk && !rt._struct_views.has(v) && !rt._bound_containers.has(v)
      && !rt._has_bound_descendant.has(v) && !rt._has_pinned_descendant.has(v)) return v;
  if (Array.isArray(v)) {
    const own = Array.from(v, (x) => rt._own(x));
    if (isStackBlk) {
      rt._blocks.set(own, { bytes: blk.bytes, es: blk.es, kind: blk.kind, leaves: blk.leaves, fresh: blk.fresh, zeroed: blk.zeroed, stack: true });
    }
    return own;
  }
  const own = {};
  for (const name of Object.keys(v)) own[name] = rt._own(v[name]);
  return own;
};

// `rt.restruct`, `rt.wrap`, and `rt._unwrap_struct_view` live in `struct_views.js`.

// Shallow-copies a JS aggregate read by value through a reference so a
// subsequent `__rt.overwrite` on the referent does not clobber the read value.
globalThis.__rt.shallow_copy = (v) => {
  const rt = globalThis.__rt;
  if (v !== null && typeof v === "object"
      && (rt._bound_containers.has(v) || rt._has_bound_descendant.has(v) || rt._has_pinned_descendant.has(v))) {
    return rt._own(v);
  }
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

// The bits of a BigInt that is `bits` wide, a 32 bit word at a time. Numbers
// need no help, so the backend spells those out.
(() => {
  const rt = globalThis.__rt;
  const word = (v, at) => Number(BigInt.asUintN(32, at === 0 ? v : v >> BigInt(at)));
  rt.ctlz = (v, bits) => {
    for (let at = bits - 32; at >= 0; at -= 32) {
      const w = word(v, at);
      if (w !== 0) return bits - 32 - at + Math.clz32(w);
    }
    return bits;
  };
  rt.cttz = (v, bits) => {
    for (let at = 0; at < bits; at += 32) {
      const w = word(v, at);
      if (w !== 0) return at + 31 - Math.clz32(w & -w);
    }
    return bits;
  };
  rt.ctpop = (v, bits) => {
    let n = 0;
    for (let at = 0; at < bits; at += 32) {
      let w = word(v, at);
      w -= (w >>> 1) & 0x55555555;
      w = (w & 0x33333333) + ((w >>> 2) & 0x33333333);
      n += Math.imul((w + (w >>> 4)) & 0x0f0f0f0f, 0x01010101) >>> 24;
    }
    return n;
  };
  // The words in the opposite order, each of them turned around by `turn`.
  const reversed = (v, bits, turn) => {
    let out = 0n;
    for (let at = 0; at < bits; at += 32) out = (out << 32n) | BigInt(turn(word(v, at)) >>> 0);
    return out;
  };
  const swapBytes = (w) =>
    (w << 24) | ((w & 0xff00) << 8) | ((w >>> 8) & 0xff00) | (w >>> 24);
  rt.bswap = (v, bits) => reversed(v, bits, swapBytes);
  rt.bitreverse = (v, bits) => reversed(v, bits, (w) => {
    w = ((w >>> 1) & 0x55555555) | ((w & 0x55555555) << 1);
    w = ((w >>> 2) & 0x33333333) | ((w & 0x33333333) << 2);
    return swapBytes(((w >>> 4) & 0x0f0f0f0f) | ((w & 0x0f0f0f0f) << 4));
  });
  // The f32 closest to a BigInt. A double on the way would round twice, unless
  // whatever does not fit into it leaves a mark in its lowest bit.
  rt.big_f32 = (v) => {
    const size = v < 0n ? -v : v;
    if (size <= 0x1fffffffffffffn) return Math.fround(Number(v));
    const cut = BigInt(size.toString(16).length * 4 - 52);
    const kept = size >> cut;
    const near = Number(kept << cut === size ? kept : kept | 1n) * 2 ** Number(cut);
    return Math.fround(v < 0n ? -near : near);
  };
})();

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

// Operations on floats that JavaScript does not have, each rounded once.
(() => {
  const rt = globalThis.__rt;
  const { abs, fround, max, min } = Math;
  const { isFinite } = Number;

  // x * 2^n. What is left for the last product is exact, or has nothing to it but the rounding.
  rt.scalbn = (x, n) => {
    for (n = min(n, 2200); n > 1023; n -= 1023) x *= 2 ** 1023;
    for (n = max(n, -2200); n < -1022; n += 969) x *= 2 ** -969;
    return x * 2 ** n;
  };

  // A finite double as an integer and the power of two that it is to be multiplied with.
  const parts = (x) => {
    const bits = rt.f64_u64(abs(x)), exponent = Number(bits >> 52n);
    const size = exponent === 0 ? bits : (bits & 0xfffffffffffffn) | 0x10000000000000n;
    return [x < 0 ? -size : size, max(exponent, 1) - 1075];
  };
  rt.ilogb = rt.ilogbf = (x) => {
    if (!isFinite(x)) return 0x7fffffff;
    const [size, exponent] = parts(abs(x));
    return exponent + 63 - rt.ctlz(size, 64);
  };

  // What the sum of x and y lost when it was rounded.
  const lost = (x, y, sum) => {
    const back = sum - x;
    return x - (sum - back) + (y - back);
  };
  // x + y, with its last bit set unless it is exact. To round that again is to round once.
  const odd = (x, y) => {
    const sum = x + y, rest = lost(x, y, sum);
    if (rest === 0 || !isFinite(rest)) return sum;
    const bits = rt.f64_u64(sum);
    if ((bits & 1n) !== 0n) return sum;
    return rt.u64_f64(rest > 0 === sum > 0 ? bits + 1n : bits - 1n);
  };
  // The double closest to value * 2^at.
  const nearest = (value, at) => {
    let size = value < 0n ? -value : value;
    const cut = max(size.toString(2).length + at - 53, -1074) - at;
    if (cut > 0) {
      const unit = 1n << BigInt(cut), twice = (size % unit) * 2n;
      size /= unit;
      if (twice > unit || (twice === unit && (size & 1n) !== 0n)) size += 1n;
      at += cut;
    }
    const near = rt.scalbn(Number(size), at);
    return value < 0n ? -near : near;
  };
  // The upper half of the bits of x.
  const upper = (x) => {
    const shifted = x * 134217729;
    return shifted - (shifted - x);
  };

  // x * y + z. The product of two f32 is exact.
  rt.fmaf = (x, y, z) => fround(odd(x * y, z));
  // Boldo and Melquiond, "Emulation of FMA and correctly rounded sums: proved algorithms using
  // rounding to odd", where nothing can overflow or underflow, and integers where it could.
  rt.fma = (x, y, z) => {
    const product = x * y, size = abs(product), limit = 2 ** 990;
    if (x === 0 || y === 0 || !isFinite(x) || !isFinite(y)) return product + z;
    if (!isFinite(z)) return z;
    if (size > 2 ** -960 && max(size, abs(x), abs(y), abs(z)) < limit) {
      const xh = upper(x), xl = x - xh, yh = upper(y), yl = y - yh;
      const rest = xl * yl - (product - xh * yh - xl * yh - xh * yl);
      const low = z + rest, high = product + low;
      return high + odd(lost(z, rest, low), lost(product, low, high));
    }
    const [a, ea] = parts(x), [b, eb] = parts(y), [c, ec] = parts(z);
    const at = min(ea + eb, ec);
    return nearest(((a * b) << BigInt(ea + eb - at)) + (c << BigInt(ec - at)), at);
  };
})();
