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
  if (buf[off] === undefined) {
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
  const exposed = rt._addrs?.has(v) || rt._addrs?.has(rt._valid_box(v)?.buf) || rt._homes?.has(v);
  if (!exposed && !rt._struct_views.has(v) && !rt._bound_containers.has(v)
      && !rt._has_bound_descendant.has(v) && !rt._has_pinned_descendant.has(v)) return v;
  if (Array.isArray(v)) return Array.from(v, (x) => rt._own(x));
  const own = {};
  for (const name of Object.keys(v)) own[name] = rt._own(v[name]);
  return own;
};

(() => {
  const rt = globalThis.__rt;

  const isMaybe = (kind) => Array.isArray(kind) && kind[0] === "?";
  const isNull = (p) => p === 0 || p === null || p === undefined;

  // The place of the pointer in the enum that `find` returns the place of.
  const pointerIn = (find, [, tag, some, none, key]) => {
    const held = {
      get at() {
        const { buf, off } = find();
        return buf[off]?.[tag] === some ? buf[off][key] : 0;
      },
      set at(p) {
        const { buf, off } = find();
        buf[off] = isNull(p) ? { [tag]: none } : { [tag]: some, [key]: p };
      },
    };
    return () => ({ buf: held, off: "at" });
  };

  // The object that shows the pointer `find` returns the place of as such an enum.
  const maybe = (find, [, tag, some, none, key]) => {
    const get = () => {
      const { buf, off } = find();
      return buf[off];
    };
    const set = (p) => {
      const { buf, off } = find();
      buf[off] = p;
    };
    const view = Object.defineProperties({}, {
      [tag]: { enumerable: true, get: () => (isNull(get()) ? none : some), set: (v) => { if (v === none) set(0); } },
      [key]: { enumerable: true, get, set },
    });
    rt._struct_views.add(view);
    return view;
  };

  // Byte offset of a nested path inside `leaves`, for `show()` child `_boxes` registration.
  const nestedOffset = (leaves, prefix) => {
    if (leaves === undefined || prefix.length === 0) return undefined;
    let min;
    for (const [start, p] of leaves) {
      if (p.length >= prefix.length && prefix.every((k, i) => p[i] === k) && (min === undefined || start < min)) {
        min = start;
      }
    }
    return min;
  };

  // The object that shows the struct `find` returns the place of.
  const show = (find, fields, leaves, prefix = [], baseOff = 0) => {
    const view = {};
    for (const name of Object.keys(fields)) {
      const [path, how, to] = fields[name];
      const last = path[path.length - 1];
      const found = () => {
        const { buf, off } = find();
        let object = buf[off];
        for (let i = 0; i < path.length - 1; i++) object = object[path[i]];
        return { buf: object, off: last };
      };
      let place = found;
      let inner;
      if (isMaybe(how)) place = pointerIn(found, how);
      if (isMaybe(to)) inner = maybe(place, to);
      else if (to === undefined && how !== undefined) {
        const childPath = prefix.concat(path);
        const childOff = nestedOffset(leaves, childPath);
        inner = show(found, how, leaves, childPath, childOff ?? baseOff);
        rt._boxes.set(inner, childOff !== undefined ? { buf: view, off: name, fo: childOff - baseOff } : { buf: view, off: name });
      }
      else if (to !== undefined && place === found) place = () => rt.recast(found(), how, to);
      Object.defineProperty(view, name, {
        enumerable: true,
        get: () => {
          if (inner !== undefined) return inner;
          const { buf, off } = place();
          return buf[off];
        },
        set: (v) => {
          const { buf, off } = place();
          if (inner !== undefined) Object.assign(inner, v);
          else buf[off] = v;
        },
      });
    }
    rt._struct_views.add(view);
    return view;
  };

  // Makes the structs that the paths of `fields` lead through, in one that is not written yet.
  const fill = (object, fields) => {
    for (const [path, how, to] of Object.values(fields)) {
      let at = object;
      for (const name of path.slice(0, -1)) at = at[name] ??= {};
      if (how !== undefined && to === undefined) fill((at[path[path.length - 1]] ??= {}), how);
    }
    return object;
  };

  // A buffer of such objects over the structs in `buf`, or over the one at `off`.
  const viewOf = (buf, off, spec, src) => {
    const isRun = off === undefined;
    const shown = new Map();
    const at = (i) => {
      if (!isRun && i !== 0) throw new Error("rustc_codegen_js: there is one struct at this pointer, and not one at " + i);
      let view = shown.get(i);
      if (view === undefined) {
        view = show(() => ({ buf, off: isRun ? i : off }), spec.fields, spec.leaves);
        shown.set(i, view);
        // A reference to it is the object, and the way back to a pointer is `box`.
        rt._boxes.set(view, { buf: views, off: i });
      }
      return view;
    };
    const views = rt._indexed(
      () => (isRun ? buf.length : 1),
      (i) => (isRun && buf[i] === undefined ? undefined : at(i)),
      (i, v) => {
        const view = at(i);
        buf[isRun ? i : off] ??= fill({}, spec.fields);
        Object.assign(view, v);
      },
      [],
    );
    const { size, step } = spec;
    const isField = typeof off === "string";
    const meta = { buf, key: isField ? off : undefined, base: isRun || isField ? 0 : off * size, unit: size, step, type: spec.from, fields: spec.fields, leaves: spec.leaves };
    if (isField && src?.fo !== undefined) { meta.fo = src.fo; meta.fs = src.fs; meta.fl = src.fl; }
    rt._strided_of.set(views, meta);
    return views;
  };

  rt.restruct = (p, spec) => {
    if (p === null || typeof p !== "object" || p.buf === undefined || rt._dangling_of.has(p.buf)) return p;
    const slot = (buf, off) => (p.len === undefined ? { buf, off } : { buf, off, len: p.len });
    // The way back.
    const of = rt._strided_of.get(p.buf);
    if (of !== undefined && of.type === spec.to) {
      const back = rt._below(p);
      return slot(back.buf, back.off);
    }
    const isRun = typeof p.off === "number" && spec.size === spec.step;
    const key = spec.from + ">" + spec.to + (isRun ? "" : "@" + p.off);
    const view = rt._known(p.buf, key, () => viewOf(p.buf, isRun ? undefined : p.off, spec, isRun ? undefined : p));
    return slot(view, isRun ? p.off : 0);
  };
})();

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

// Unwraps nested `_struct_views` (`restruct`/`wrap`/`aggregateView`) back to their underlying slot,
// layout, and nested direct field path/hops for `_pin`, `expose`, `lin_addr`, and `to_linear`.
(() => {
  const stepOffset = (s) => (s.fo !== undefined ? s.fo : typeof s.off === "number" ? s.off * (globalThis.__rt._strided_of.get(s.buf)?.step ?? 0) : 0);
  const resolveDirectSlot = (rFields, path, rootObj, rem) => {
    if (rFields === undefined || path.length === 0 || rootObj === null || typeof rootObj !== "object") return undefined;
    let fields = rFields, obj = rootObj, lastKey, how;
    const hops = [], elemPath = [];
    for (let k = 0; k < path.length; k++) {
      const entry = fields?.[path[k].key];
      if (entry === undefined) return undefined;
      const [srcPath, subHow] = entry;
      for (let i = 0; i < srcPath.length - 1 && obj != null; i++) {
        const next = obj[srcPath[i]];
        elemPath.push(srcPath[i]);
        if (next !== null && typeof next === "object") hops.push({ buf: obj, off: srcPath[i], child: next, fo: i === 0 ? path[k].fo : 0 });
        obj = next;
      }
      if (obj === null || typeof obj !== "object") return undefined;
      lastKey = srcPath[srcPath.length - 1];
      elemPath.push(lastKey);
      how = subHow;
      if (k < path.length - 1) {
        const next = obj[lastKey];
        if (next !== null && typeof next === "object") hops.push({ buf: obj, off: lastKey, child: next, fo: srcPath.length === 1 ? path[k].fo : 0 });
        obj = next;
        fields = typeof subHow === "object" && subHow !== null && !Array.isArray(subHow) ? subHow : undefined;
      }
    }
    if (obj === null || typeof obj !== "object") return undefined;
    const fo = path.length === 1 && hops.length === 0 ? rem : path[path.length - 1].fo;
    return { buf: obj, off: lastKey, fo, k: typeof how === "string" ? how : undefined, hops, elemPath };
  };
  globalThis.__rt._unwrap_struct_view = (p, extraFl) => {
    const rt = globalThis.__rt;
    if (p === null || typeof p !== "object" || p.buf === undefined || !rt._struct_views.has(p.buf)) return undefined;
    let fl = p.fl ?? extraFl, delta = stepOffset(p), cur = p.buf;
    const path = typeof p.off === "string" ? [{ key: p.off, fo: delta }] : [];
    for (let d = 0; d < 16 && rt._struct_views.has(cur); d++) {
      const b = rt._valid_box(cur);
      if (b === undefined) return undefined;
      if (rt._struct_views.has(b.buf)) {
        const sfo = stepOffset(b); delta += sfo;
        if (typeof b.off === "string") path.unshift({ key: b.off, fo: sfo });
        if (b.fl !== undefined) fl = b.fl;
        cur = b.buf; continue;
      }
      if (!rt._is_view(b)) return { slot: b, delta };
      const of = rt._place(b);
      if (rt._struct_views.has(of.buf)) {
        const sfo = of.at + (of.key !== undefined ? (of.fo ?? 0) : 0); delta += sfo;
        if (typeof of.key === "string") path.unshift({ key: of.key, fo: sfo });
        if (of.fl !== undefined) fl = of.fl;
        cur = of.buf; continue;
      }
      const rFields = of.fields ?? rt._strided_of.get(b.buf)?.fields, totalAt = of.at + delta;
      const lvs = of.leaves ?? (of.kind === undefined ? (rt._blocks.get(of.buf)?.leaves ?? rt._addrs.get(of.buf)?.leaves ?? rt._addr_views?.mapRestructLeaves(rFields, fl)) : undefined);
      const fullOf = { ...of, leaves: lvs, fields: rFields, at: totalAt };
      if (of.key !== undefined) {
        const slot = of.fo !== undefined ? { buf: of.buf, off: of.key, fo: of.fo, fs: of.fs, fl: of.fl, k: of.kind, es: of.size } : { buf: of.buf, off: of.key, k: of.kind, es: of.size };
        const directSlot = resolveDirectSlot(rFields, path, of.buf?.[of.key], totalAt);
        return { slot, of: fullOf, delta: totalAt, isAggregate: of.kind === undefined && (lvs !== undefined || rFields !== undefined), directSlot };
      }
      if (of.kind === undefined && (of.size !== 1 || lvs !== undefined || rFields !== undefined)) {
        const elemIdx = of.size > 0 ? Math.floor(totalAt / of.size) : 0, rem = of.size > 0 ? totalAt - elemIdx * of.size : totalAt;
        const directSlot = resolveDirectSlot(rFields, path, of.buf?.[elemIdx], rem);
        return { slot: { buf: of.buf, off: elemIdx, es: of.size }, of: fullOf, delta: rem, isAggregate: true, directSlot };
      }
      return of.size > 0 && totalAt % of.size === 0 ? { slot: { buf: of.buf, off: totalAt / of.size, k: of.kind, es: of.size }, of: fullOf, delta: 0 } : { slot: rt._byte_slot(fullOf, null), of: fullOf, delta: 0 };
    }
    return undefined;
  };
})();
