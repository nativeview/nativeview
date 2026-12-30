// unref(p): the raw pointer a reference denotes, where the type does not say
// which form that reference has.
//
// The data half of a `&dyn Trait` is the reference to a concrete value whose type
// is gone: an object for an aggregate, a slot for everything else. A cast of the
// trait object to a thin pointer has to produce the raw pointer either way, so
// the record is asked. An object goes through `box`, which for one that lives in
// a heap block hands back the place it lives in -- that is what lets a
// `Box<dyn Trait>` be freed.
globalThis.__rt.unref = (p) => {
  if (p === null || typeof p !== "object") return p;
  if (("buf" in p && "off" in p) || ("ptr" in p && "meta" in p)) return p;
  return globalThis.__rt.box(p);
};

// A whole-value copy moves one slot. The vtable measures a bare receiver,
// while a pointer to a record needs the size including all enclosing headers.
globalThis.__rt.dyn_bytes = (fat, size = fat.meta[1]) => {
  const raw = globalThis.__rt.unref(fat.ptr);
  return size > 1 ? globalThis.__rt.scale(raw, size) : raw;
};

// unwindow_slice(p, len, kind): the fat slice a `&[E; N] -> &[E]` coercion of a *raw*
// pointer produces.
//
// Where the elements live is a property of the record, not of the type, so it is
// asked here for the same reason `unwindow` asks it: a plain slot holds the whole
// array as its one element, a window slot already spans them, and a `Box<[E; N]>`
// is a heap block keyed to `E`, which is the second shape.
globalThis.__rt.unwindow_slice = (p, len, kind) => {
  const q = globalThis.__rt.unwindow(p, kind);
  return { buf: q.buf, off: q.off, len };
};

// chunk_slice(p, len, width, kind): `from_raw_parts` where the element of the slice
// is itself an array -- `as_chunks::<width>()`, `as_chunks_mut::<width>()`,
// `as_rchunks`, `array_chunks`, and the tail of `align_to`.
//
// A plain slot into a buffer whose elements really are `[E; width]` arrays
// rebuilds into a slice over them unchanged. A window slot or flat buffer
// (Array or TypedArray) gets a cached Proxy chunk view whose `i`-th element is
// an aliasing `_element_view` onto `flatBuf[baseOff + i * width .. + width]`,
// so reads, writes, `overwrite`, `as_flattened`, and `ptr_eq` all stay in the
// Object model without seeding `ByteSet`.
globalThis.__rt._chunk_meta = new WeakMap();
globalThis.__rt._chunk_views = new WeakMap();

globalThis.__rt._chunk_view = (flatBuf, baseOff, width) => {
  let byKey = globalThis.__rt._chunk_views.get(flatBuf);
  if (byKey === undefined) {
    byKey = new Map();
    globalThis.__rt._chunk_views.set(flatBuf, byKey);
  }
  const key = baseOff + ":" + width;
  let proxy = byKey.get(key);
  if (proxy !== undefined) return proxy;
  proxy = new Proxy([], {
    get(target, prop, receiver) {
      if (prop === "length") {
        return width > 0 ? Math.max(0, Math.floor((flatBuf.length - baseOff) / width)) : 0;
      }
      if (typeof prop === "string") {
        const idx = prop >>> 0;
        if (String(idx) === prop) {
          return globalThis.__rt._element_view(flatBuf, baseOff + idx * width, width);
        }
      }
      return Reflect.get(target, prop, receiver);
    },
    set(target, prop, value, receiver) {
      if (typeof prop === "string") {
        const idx = prop >>> 0;
        if (String(idx) === prop) {
          const start = baseOff + idx * width;
          for (let j = 0; j < width; j++) flatBuf[start + j] = value[j];
          return true;
        }
      }
      return Reflect.set(target, prop, value, receiver);
    },
  });
  globalThis.__rt._chunk_meta.set(proxy, { buf: flatBuf, off: baseOff, w: width });
  byKey.set(key, proxy);
  return proxy;
};

globalThis.__rt.window = (p, width, kind) => {
  if (typeof p === "number" && p > 0 && p < 4096) p = globalThis.__rt._dangling(p);
  else if (typeof p === "number" || kind !== undefined) p = globalThis.__rt.lin_slot(p, kind ?? "u8");
  if (p === null || typeof p !== "object" || p.buf === undefined) return p;
  return { buf: p.buf, off: p.off | 0, w: width };
};

globalThis.__rt.chunk_slice = (p, len, width, kind) => {
  // An erased pointer to an array is the array, and `box` knows where that is.
  if (globalThis.__rt._isBuf(p)) p = globalThis.__rt.box(p);
  if (typeof p === "number" && p > 0 && p < 4096 && len === 0) p = globalThis.__rt._dangling(p);
  else if (typeof p === "number" || kind !== undefined) p = globalThis.__rt.lin_slot(p, kind ?? "u8");
  if (p === null || typeof p !== "object" || p.buf === undefined) {
    throw new Error("rustc_codegen_js: `as_chunks` through a pointer that names no buffer");
  }
  if (globalThis.__rt.lin_addr(p) < 0 && p.w === undefined && (len === 0 || Array.isArray(p.buf[p.off]) || p.buf[p.off] instanceof Uint8Array)) {
    return { buf: p.buf, off: p.off, len };
  }
  const flat = globalThis.__rt._flat_of.get(p.buf);
  if (flat !== undefined && flat.w === width && p.off % width === 0) {
    return { buf: flat.buf, off: p.off / width, len };
  }
  if (width > 0) {
    return { buf: globalThis.__rt._chunk_view(p.buf, p.off | 0, width), off: 0, len };
  }
  throw new Error(
    "rustc_codegen_js: this buffer holds no [E; " + width +
      "] elements, so it cannot be read at chunk granularity",
  );
};

// scale(p, size, kind, to, first): the byte pointer to a `size`-wide element, which is what
// `as *const u8` produces: a `ByteSlot` (below), whose offset counts bytes. `kind`
// says how the elements are encoded, and `to` what a byte is read as if not as a `u8`.
// Aggregates have no kind, but the path `first` may lead to the bytes that each starts with. If one
// is nothing but that byte, the place of that is as good, but only in a field: an element may be
// what a box has, which is freed by where that starts.
//
// Linear memory needs no such record, because its bytes are there to point at. And
// an *address* comes back unchanged, which is the whole reason this is a helper
// rather than a record literal: `ptr::null::<i32>()` is the number `0`, and a record
// built out of `(0).buf` names nothing at all.
globalThis.__rt.scale = (p, size, kind, to, first) => {
  const rt = globalThis.__rt;
  if (p === null || p === undefined) return 0;
  if (typeof p === "number" || rt.lin_addr(p) >= 0) return rt.lin_slot(p, to ?? "u8");
  const of = rt._strided_of.get(p.buf);
  if (of !== undefined) p = rt._underlying(p);
  if (of?.unit === 1) return p;
  if (first !== undefined && size === 1 && typeof p.off === "string") {
    return first.reduce(({ buf, off }, key) => ({ buf: buf[off], off: key }), p);
  }
  const bytes = rt._storage(p, size, kind);
  return rt._byte_slot(first === undefined || of !== undefined ? bytes : { ...bytes, first }, to);
};

// _like(kind): what values of the kind look like, for `_fit`.
globalThis.__rt._like = (kind) => {
  const tag = kind && globalThis.__rt._tag_key(kind);
  return tag ? { [tag]: 0 } : 0;
};

// _fit(slot, like, outward): the place that starts at the same byte as `slot` and holds what looks
// like `like`: an aggregate with those fields, or a scalar, or what the factory `like` makes. It is
// `slot`, the first field of what is there, and so on, or `outward` what `slot` is a field of.
// Nothing else says how deep a pointer goes that lost its type, which is all the way for
// `*const Outer as *const c_void as *const u32`. There is none if the value has nothing in common
// with `like`; one that is only partly written is taken for what it was asked to be.
globalThis.__rt._fit = (slot, like, outward) => {
  const { _boxes, _isBuf, box } = globalThis.__rt;
  const isObject = (v) => v !== null && typeof v === "object";
  const start = slot.buf[slot.off];
  const model = typeof like === "function" ? like() : like;
  if (model === null || model === undefined) return _isBuf(start) ? undefined : slot;
  const names = isObject(model) && !_isBuf(model) ? Object.keys(model) : [];
  const fits = isObject(model)
    ? (v) => isObject(v) && _isBuf(v) === _isBuf(model) && names.every((name) => name in v)
    : (v) => typeof v !== "string" && (!isObject(v) || v.buf !== undefined || v.ptr !== undefined);
  const next = ({ buf, off }) => {
    if (outward) return typeof off === "string" ? _boxes.get(buf) ?? box(buf) : undefined;
    const value = buf[off];
    const name = isObject(value) ? Object.keys(value).find((key) => value[key] !== undefined) : undefined;
    return name === undefined ? undefined : { buf: value, off: _isBuf(value) ? Number(name) : name };
  };
  for (let at = slot; at !== undefined; at = next(at)) {
    if (fits(at.buf[at.off])) return at;
  }
  const isOther = isObject(start) && Object.keys(start).length > 0 && !names.some((name) => name in start);
  return isOther ? undefined : slot;
};

// unscale(p, size, mk, kind): turns a byte-granular pointer into a slot over
// `size`-wide elements. In linear memory that is the slot over a `kind` at the same
// address, or the address itself for a pointee that lives there as bytes and has no
// kind. Two very different pointers into the object model reach it.
//
// A **recast** is a byte pointer an `as *const u8` cast made into a buffer of wider
// values, and unscaling it is the pointer to the value at that byte. If no value of the
// target type starts there, the bytes are still known as long as the values have a kind,
// and the pointer reads them through a view. Aggregates have none: byte punning those is
// what this model cannot express.
//
// A **heap block** is the other, and it is where a `Vec` is born. The block
// comes back from `alloc` byte granular because a `Layout` is bytes, and the
// very next thing every allocation does is cast it to the type it was made for.
// So the first such cast *retypes* the block: its length becomes the element
// count the byte capacity buys, and its element size is recorded. That is sound
// because the bytes are uninitialized -- there is nothing in them to lose --
// and it is the only moment at which it is, so a block that has already been
// retyped may only be asked for the size it already has.
//
// `mk` is how a *zeroed* block is filled once retyped: only the compiler knows
// what a zero element of the target type looks like, so the cast hands over a
// factory for one (`alloc_support::zero_factory`), or `null` when it cannot
// spell one.
globalThis.__rt.unscale = (p, size, mk, kind) => {
  // The way back for an address, which [`scale`] let through unchanged --
  // except for the one address that is not an address. See `_dangling`.
  if (typeof p === "number" && p > 0 && p < 4096) return globalThis.__rt._dangling(p);
  // A block that moved counts elements, and this pointer into it counts bytes.
  const moved = globalThis.__rt._blocks.get(p?.buf)?.linear;
  const addr = moved === undefined ? globalThis.__rt.lin_addr(p) : moved + p.off;
  if (addr >= 0) return kind === undefined ? addr : globalThis.__rt.lin_slot(addr, kind);
  if (p === null || typeof p !== "object") {
    throw new Error(
      "rustc_codegen_js: this pointer is not a byte view of " + size +
        "-byte elements, so it cannot be cast back to one",
    );
  }
  const rt = globalThis.__rt;
  if (rt._is_recast(p)) {
    const of = rt._storage(p);
    const known = of.kind !== undefined && kind !== undefined;
    if (of.size === size && of.at % size === 0 && (!known || rt._same_kind(of.kind, kind))) return rt._slot_of(of);
    if (known) return rt._typed_slot(of, kind);
    // The first field of an aggregate is at its first byte.
    const isField = of.at === 0 && of.key !== undefined && !rt._isBuf(of.buf);
    const found = size <= of.size
      ? of.at % of.size === 0 ? rt._fit(rt._slot_of(of), mk) : undefined
      : isField ? rt._fit(rt.box(of.buf), mk, true) : undefined;
    if (found !== undefined) return found;
    throw new Error(
      "rustc_codegen_js: this pointer is at byte " + of.at + " of " + of.size +
        "-byte elements, so it does not name a " + size + "-byte one",
    );
  }
  const block = rt._heap_block(p.buf);
  if (block !== undefined) return rt._retype(p, block, size, mk, kind);
  // An uninitialized stack byte array (e.g. `AlignedStorage`'s `[MaybeUninit<u8>; N]` in
  // `core::slice::sort::stable`) has never been registered in `_blocks` and holds only
  // `undefined` holes. Retype it once in place just like a fresh heap block.
  if (Array.isArray(p.buf) && p.off === 0 && p.buf.length >= size) {
    let unwritten = true;
    for (let i = 0; i < p.buf.length; i++) {
      if (p.buf[i] !== undefined) {
        unwritten = false;
        break;
      }
    }
    if (unwritten) {
      const bytes = p.buf.length;
      p.buf.length = Math.floor(bytes / size);
      rt._blocks.set(p.buf, { bytes, es: size, kind, fresh: false, zeroed: false });
      return { buf: p.buf, off: 0 };
    }
  }
  // Reading 8 bytes of a static/stack byte array as a `u64` (e.g. `hashbrown`'s `EMPTY_GROUP`).
  if (
    (Array.isArray(p.buf) || p.buf instanceof Uint8Array) && size === 8 &&
    typeof mk === "function" && typeof mk() === "bigint" &&
    p.off >= 0 && p.off + 8 <= p.buf.length && typeof p.buf[p.off] === "number"
  ) {
    return rt._strided(p.buf, p.off, 8, true);
  }
  if (kind !== undefined && rt._isBuf(p.buf)) return rt._typed_slot(rt._storage(p, 1, "u8"), kind);
  throw new Error(
    "rustc_codegen_js: this pointer is not a byte view of " + size +
      "-byte elements, so it cannot be cast back to one",
  );
};

// _strided(buf, byteOff, size, isU64): a strided element view over a byte-indexed
// buffer, used by heterogeneous allocations (`hashbrown::RawTableInner`) that mix
// 1-byte control tags (read 8 bytes at a time as `u64`) and `size`-byte buckets in
// one allocation. `_strided_of` knows what a view is over: the elements of `buf`, or its field
// `key`, which have `unit` bytes each, and that its own element 0 is at the byte `base` of that and
// the next one `step` bytes after it.
globalThis.__rt._stridedCache = new WeakMap();
globalThis.__rt._strided_of = new WeakMap();
globalThis.__rt._strided = (buf, byteOff, size, isU64) => {
  const base = ((byteOff % size) + size) % size;
  const off = (byteOff - base) / size;
  let byKey = globalThis.__rt._stridedCache.get(buf);
  if (byKey === undefined) {
    byKey = new Map();
    globalThis.__rt._stridedCache.set(buf, byKey);
  }
  const key = base + ":" + size + ":" + (isU64 ? 1 : 0);
  let view = byKey.get(key);
  if (view === undefined) {
    view = new Proxy(buf, {
      get(target, prop) {
        if (typeof prop === "string") {
          const idx = Number(prop);
          if (Number.isInteger(idx)) {
            const o = base + idx * size;
            if (isU64 && typeof target[o] === "number") {
              const lo = (
                (target[o] & 0xff) | ((target[o + 1] & 0xff) << 8) |
                ((target[o + 2] & 0xff) << 16) | ((target[o + 3] & 0xff) << 24)
              ) >>> 0;
              const hi = (
                (target[o + 4] & 0xff) | ((target[o + 5] & 0xff) << 8) |
                ((target[o + 6] & 0xff) << 16) | ((target[o + 7] & 0xff) << 24)
              ) >>> 0;
              return (BigInt(hi) << 32n) | BigInt(lo);
            }
            return target[o];
          }
        }
        return Reflect.get(target, prop);
      },
      set(target, prop, value) {
        if (typeof prop === "string") {
          const idx = Number(prop);
          if (Number.isInteger(idx)) {
            const o = base + idx * size;
            if (isU64 && typeof value === "bigint") {
              for (let j = 0; j < 8; j++) {
                target[o + j] = Number((value >> BigInt(j * 8)) & 0xffn);
              }
              return true;
            }
            target[o] = value;
            return true;
          }
        }
        return Reflect.set(target, prop, value);
      },
    });
    byKey.set(key, view);
    globalThis.__rt._strided_of.set(view, { buf, base, unit: 1, step: size });
  }
  return { buf: view, off };
};

// unwindow(p, kind): a pointer to `[E; N]`, as a pointer to its first element.
//
// The two forms a pointer to an array can have are told apart here, because
// only the record knows which one it is. A window slot -- what an
// `as *const [E; N]` cast produces -- already spans elements of the buffer, so
// dropping `w` is the whole of it. A plain slot holds the array as its one
// element, so the pointer has to step into it. Both come back naming the same
// first element, which is what the cast owes.
//
// An array that has others next to it goes on into them, which is what
// `[[E; N]]::as_flattened` is made of.
globalThis.__rt.unwindow = (p, kind) => {
  if (typeof p === "number") return globalThis.__rt.lin_slot(p, kind ?? "u8");
  if (p === null || typeof p !== "object") {
    throw new Error("rustc_codegen_js: this pointer does not name an array");
  }
  // A bare array is the *reference* form of `&[E; N]` being reinterpreted as a thin
  // pointer (`Arguments::new`'s `&[u8; N] -> NonNull<u8>` transmute): the pointer to
  // its first element is the array itself with index zero.
  if (Array.isArray(p) || p instanceof Uint8Array) return { buf: p, off: 0 };
  const cmeta = globalThis.__rt._chunk_meta && globalThis.__rt._chunk_meta.get(p.buf);
  if (cmeta !== undefined) {
    return { buf: cmeta.buf, off: cmeta.off + (p.off | 0) * cmeta.w };
  }
  if (kind !== undefined && globalThis.__rt.lin_addr(p) >= 0) {
    return globalThis.__rt.lin_slot(p, kind);
  }
  if (p.w === undefined) {
    const inner = p.buf[p.off];
    if (p.off === 0 && (Array.isArray(inner) || inner instanceof Uint8Array) && globalThis.__rt._blocks.has(p.buf)) {
      const blk = globalThis.__rt._blocks.get(p.buf);
      if (!globalThis.__rt._blocks.has(inner)) {
        globalThis.__rt._blocks.delete(p.buf);
        blk.es = inner.length > 0 ? blk.bytes / inner.length : blk.bytes;
        blk.fresh = false;
        globalThis.__rt._blocks.set(inner, blk);
      }
    }
    const { _isBuf, _flat_of } = globalThis.__rt;
    if (typeof p.off === "number" && _isBuf(inner) && inner.length > 0 && (Array.isArray(p.buf) || _flat_of.has(p.buf))
        && (_isBuf(p.buf[p.off + 1]) || (p.off > 0 && _isBuf(p.buf[p.off - 1])))) {
      return { buf: globalThis.__rt._flat_view(p.buf, inner.length), off: p.off * inner.length };
    }
    return { buf: inner, off: 0 };
  }
  return { buf: p.buf, off: p.off };
};

// _flat_view(buf, width): the elements of the `width`-long arrays in `buf`, in one row.
globalThis.__rt._flat_of = new WeakMap();
globalThis.__rt._flat_views = new WeakMap();
globalThis.__rt._flat_view = (buf, width) => {
  const known = globalThis.__rt._flat_views.get(buf);
  if (known !== undefined && globalThis.__rt._flat_of.get(known).w === width) return known;
  const indexOf = (k) => (typeof k === "string" ? Number(k) : NaN);
  const view = new Proxy({}, {
    get: (_t, k) => {
      if (k === "length") return buf.length * width;
      const i = indexOf(k);
      return Number.isInteger(i) ? buf[Math.floor(i / width)]?.[i % width] : undefined;
    },
    set: (_t, k, v) => {
      const i = indexOf(k);
      if (!Number.isInteger(i)) return false;
      buf[Math.floor(i / width)][i % width] = v;
      return true;
    },
    has: (_t, k) => k === "length" || Number.isInteger(indexOf(k)),
  });
  globalThis.__rt._flat_of.set(view, { buf, w: width });
  globalThis.__rt._flat_views.set(buf, view);
  return view;
};

// ---------------------------------------------------------------------------
// JavaScript values read as another type
// ---------------------------------------------------------------------------
//
// `p as *const u8` over a `[u32]`, `*const f32` over the same, `*const u32` over a
// `[u8]`: the elements are JavaScript values of one kind (`linear_views.js`), and the
// pointer reads them as another. Its `buf` is then a **recast view**, whose elements
// are encoded from the values underneath when they are read and decoded back into them
// when they are written, so an inline `p.buf[p.off]` is right without knowing.
//
// A view is no place of its own. Everything that asks where a pointer points -- an
// equality, an address, a cast back, a free -- asks `_storage` for the values under it.
//
// Runs on `linear.js` (the scratch stack) and `linear_views.js` (the codecs).

(() => {
  const rt = globalThis.__rt;
  const recasts = new WeakMap();
  const views = new WeakMap();

  // Whether two kinds encode a value the same way. A kind that is an array is compiled
  // once however often the backend hoists it.
  const sameKind = (a, b) => a === b || (a !== undefined && b !== undefined && rt.elem_codec(a) === rt.elem_codec(b));

  // A byte pointer into JavaScript values, which is what `scale` makes. Most are never
  // read: they are a step on the way to an address, a free or a cast back. So the view
  // is only built when somebody asks for `buf`, and one over values that have no byte
  // form, or that no other type was asked for (`to` is `null`), is the values themselves.
  class ByteSlot {
    constructor({ buf, key, kind, size, at, first }, to) {
      this.base = buf;
      this.key = key;
      this.off = at;
      this.sc = size;
      this.k = kind;
      this.to = to;
      this.first = first;
    }

    get buf() {
      if (this.to === null || (this.k === undefined && this.first === undefined)) return this.base;
      const of = storage(this);
      return this.k === undefined ? startsOf(of) : viewOf(of, this.to, 0);
    }
  }

  // Whether `p` reads its buffer as something else than what is in it.
  const isRecast = (p) =>
    p instanceof ByteSlot || (p !== null && typeof p === "object" && recasts.has(p.buf));

  // _storage(p, size, kind): the values `p` points into: the buffer, the key when they
  // are one place rather than a run (a field), the kind and size of each, and the byte
  // `p` is at. `size` and `kind` describe the pointee, for a pointer that is no recast.
  const storage = (p, size, kind) => {
    if (p instanceof ByteSlot) return { buf: p.base, key: p.key, kind: p.k, size: p.sc, at: p.off, first: p.first };
    const view = recasts.get(p.buf);
    if (view !== undefined) return { ...view.of, at: view.phase + p.off * view.step };
    if (p.es !== undefined) ({ es: size, k: kind = kind } = p);
    if (typeof p.off === "string") return { buf: p.buf, key: p.off, kind, size, at: 0 };
    return { buf: p.buf, key: undefined, kind, size, at: p.off * size };
  };

  // Whether what `p` points into has another name, which is the one to compare and measure by.
  const isView = (p) => isRecast(p) || (p !== null && typeof p === "object" && rt._strided_of.has(p.buf));

  // _place(p, size, kind): `_storage`, down to the bytes of a block that holds several types.
  const place = (p, size, kind) => {
    const of = p instanceof ByteSlot ? undefined : rt._strided_of.get(p.buf);
    if (of === undefined) return storage(p, size, kind);
    return { buf: of.buf, key: of.key, kind: undefined, size: of.unit, at: of.base + p.off * of.step };
  };

  // The pointer to the value that `at` is the first byte of.
  const slotOf = ({ buf, key, size, at }) => ({ buf, off: key ?? at / size });

  // Reads or writes the element at byte `at`, through the values that hold its bytes.
  const access = ({ buf, key, kind, size }, codec, at, store, value) => {
    const first = Math.floor(at / size);
    const last = Math.floor((at + codec.size - 1) / size);
    if (key !== undefined && (first !== 0 || last !== 0)) {
      throw new Error("rustc_codegen_js: byte " + at + " is outside of the " + size + "-byte field `" + key + "`");
    }
    rt.lin_init();
    const values = rt.elem_codec(kind);
    const sp = rt.sp;
    const tmp = rt.sp_alloc((last - first + 1) * size, 16);
    const each = (visit) => {
      for (let i = first; i <= last; i++) visit(key ?? i, tmp + (i - first) * size);
    };
    each((k, addr) => values.set(addr, buf[k]));
    const here = tmp + at - first * size;
    if (store) {
      codec.set(here, value);
      each((k, addr) => { buf[k] = values.load(addr); });
    } else {
      value = codec.load(here);
    }
    rt.sp_restore(sp);
    return value;
  };

  // What looks like an array of `length()` elements that `get(i)` reads and `set(i, v)` writes.
  const indexed = (length, get, set) => {
    const indexOf = (k) => (typeof k === "string" ? Number(k) : NaN);
    return new Proxy({}, {
      get: (_t, k) => (k === "length" ? length() : Number.isInteger(indexOf(k)) ? get(indexOf(k)) : undefined),
      set: (_t, k, v) => {
        if (!Number.isInteger(indexOf(k))) return false;
        set(indexOf(k), v);
        return true;
      },
      has: (_t, k) => k === "length" || Number.isInteger(indexOf(k)),
    });
  };

  // The place of the byte `at` of the aggregates in `buf`, if that is one of those `first` leads to.
  const byteAt = ({ buf, key, size, at, first }) => {
    const n = Math.floor(at / size), byte = at - n * size;
    if (key !== undefined && n !== 0) return undefined;
    const slot = first.reduce((p, name) => ({ buf: p.buf[p.off], off: name }), { buf, off: key ?? n });
    const run = slot.buf[slot.off];
    if (rt._isBuf(run)) return byte < run.length ? { buf: run, off: byte } : undefined;
    return byte === 0 ? slot : undefined;
  };

  // The view of the aggregates `of` as bytes, of which it has those that the path `first` leads to.
  const startsOf = ({ buf, key, size, first }) => {
    let known = views.get(buf);
    if (known === undefined) views.set(buf, (known = []));
    const path = first.join();
    const found = known.find((v) => v.path === path && v.of.key === key && v.of.size === size);
    if (found !== undefined) return found.view;
    const at = (i) => {
      const p = byteAt({ buf, key, size, at: i, first });
      if (p === undefined) throw new Error("rustc_codegen_js: byte " + i + " of " + size + "-byte aggregates has no value of its own");
      return p;
    };
    const length = () => (key === undefined ? buf.length : 1) * size;
    const view = indexed(length, (i) => at(i).buf[at(i).off], (i, v) => { at(i).buf[at(i).off] = v; });
    const of = { buf, key, kind: undefined, size, first };
    recasts.set(view, { of, step: 1, phase: 0 });
    known.push({ of, path, view });
    return view;
  };

  // The view of the values `of` as a run of `to`s that starts at byte `phase`.
  const viewOf = (of, to, phase) => {
    let known = views.get(of.buf);
    if (known === undefined) views.set(of.buf, (known = []));
    const found = known.find((v) => v.path === undefined && v.of.key === of.key && v.phase === phase && sameKind(v.of.kind, of.kind) && sameKind(v.to, to));
    if (found !== undefined) return found.view;
    const codec = rt.elem_codec(to);
    const step = codec.size;
    const length = () => Math.floor(((of.key === undefined ? of.buf.length : 1) * of.size - phase) / step);
    const visit = (i, store, v) => access(of, codec, i * step + phase, store, v);
    const view = indexed(length, (i) => visit(i, false), (i, v) => visit(i, true, v));
    const { buf, key, kind, size } = of;
    recasts.set(view, { of: { buf, key, kind, size }, step, phase });
    known.push({ of, to, phase, view });
    return view;
  };

  // The pointer to a `to` at byte `at` of the values in `of`.
  const typedSlot = (of, to) => {
    if (sameKind(of.kind, to) && of.at % of.size === 0) return slotOf(of);
    const { size } = rt.elem_codec(to);
    const phase = ((of.at % size) + size) % size;
    return { buf: viewOf(of, to, phase), off: (of.at - phase) / size };
  };

  // recast(p, from, to, mk): `p`, a pointer to a `from`, as a pointer to a `to`. A slice
  // keeps its length. `from` is absent for a pointer that comes from nothing (`*const ()`),
  // which may remember it (`erase`).
  //
  // A heap block knows better than the type what is in it, because a `Vec` keeps its
  // storage as a `*mut u8` whatever its elements are. The first cast of a fresh block says
  // what they are, and fills a zeroed one with `mk`, which makes a zero of that type.
  rt.recast = (p, from, to, mk) => {
    const cast = (q) => (p.len === undefined || q === p ? q : { buf: q.buf, off: q.off, len: p.len });
    let erased;
    if (from === undefined && p !== null && typeof p === "object") {
      const isObject = p.buf === undefined && p.ptr === undefined && !rt._isBuf(p);
      if (isObject && to === "u8") {
        // The bytes of an object are where it is. One that is nowhere can still be freed.
        const place = rt._boxes.get(p), size = place && rt._stride(place);
        return size > 1 ? rt.scale(place, size) : p;
      }
      ({ p, kind: erased } = rt._unerase(p, to));
    }
    if (p === null || typeof p !== "object" || rt.lin_addr(p) >= 0) {
      return p === null || typeof p !== "object" ? rt.lin_slot(p, to) : cast(rt.lin_slot(p, to));
    }
    if (p.buf === undefined || p.buf === null || rt._dangling_of.has(p.buf)) return p;
    if (!isRecast(p)) {
      const block = rt._heap_block(p.buf);
      const { size } = rt.elem_codec(to);
      if (block !== undefined && block.es === size) {
        if (block.fresh && (block.zeroed || p.buf.every((v) => v === undefined))) {
          return cast(rt._retype(p, block, size, mk, to));
        }
        from = block.kind ?? from;
      }
      from = p.k ?? from ?? erased;
      if (from === undefined ? p.es === undefined : sameKind(from, to)) return p;
    }
    const of = storage(p, from === undefined ? 1 : rt.elem_codec(from).size, from);
    if (of.kind !== undefined) return cast(typedSlot(of, to));
    // An aggregate, or what was behind a `*const dyn`. Only the value there knows what is in it.
    const bytes = rt._byte_slot(of);
    return cast(to === "u8" ? bytes : rt.unscale(bytes, rt.elem_codec(to).size, rt._like(to), to));
  };

  // The pointer `p` is once it stops reading its buffer as something else.
  const underlying = (p) => (isView(p) ? slotOf(place(p)) : p);

  // A snapshot of the `len` bytes at `p`, for a slice nobody writes to. It is as fast to
  // read as any byte array, and still knows the values it was taken from.
  const snapshot = (p, len) => {
    const bytes = rt._bytes(p, len, "from_raw_parts");
    const { at, ...of } = storage(p);
    recasts.set(bytes, { of, step: 1, phase: at });
    return { buf: bytes, off: 0, len };
  };

  Object.assign(rt, {
    _is_recast: isRecast, _is_view: isView, _place: place, _is_byte_slot: (p) => p instanceof ByteSlot, _storage: storage,
    _byte_slot: (of, to = "u8") => new ByteSlot(of, to), _typed_slot: typedSlot, _slot_of: slotOf,
    _byte_at: byteAt, _same_kind: sameKind, _underlying: underlying, _snapshot: snapshot,
  });
})();
