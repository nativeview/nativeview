// ---------------------------------------------------------------------------
// Pointer model (stage 1.5). Append below, do not reorder.
//
// A pointer is a slot: `{ buf, off }`, a container plus a key, with `off`
// counted in units of the pointee type. Reading through one is `p.buf[p.off]`
// and writing is an assignment to it, both emitted inline by the backend. What
// needs a helper here is everything that has to look at a pointer's identity,
// at its address, or at a run of elements at once. CONTRACT.md, section
// "Pointers", is the specification.
//
// A helper that throws is refusing, not unfinished: every refusal names the
// operation and what about the pointers it was handed has no meaning here.
// ---------------------------------------------------------------------------

// The slot a raw pointer to a bare aggregate points into. A reference to an
// aggregate is the object itself, so a raw pointer taken from one has no slot
// to name until this makes it one. The map keeps a single slot per object, so
// two raw pointers taken from the same object are the same record and
// `ptr::eq` on them is true; `buf[0]` is the object itself, so a write through
// the pointer reaches every other alias.
globalThis.__rt._boxes = new WeakMap();
// The buffers this made, so that `_put` can tell the one place that stands for a
// local from an element of a real buffer. See `_put`.
globalThis.__rt._boxed = new WeakSet();
// Interior aggregate owners recorded during pointer/reference projections (separate from `_boxes` so
// `_put`/`swap`/`dealloc`/`tail_rec`/`offset_from` semantics stay untouched).
globalThis.__rt._homes = new WeakMap();
globalThis.__rt._elem_stride = new WeakMap();
globalThis.__rt._pin = (buf, off, fo, fs, fl, aes) => {
  const rt = globalThis.__rt;
  const val = buf?.[off];
  if (typeof fl === "number") { aes = fl; fl = undefined; }
  if (fo === undefined && fs > 0 && buf !== null && typeof buf === "object") rt._elem_stride.set(buf, fs);
  if (Array.isArray(val) && val.length > 0 && !rt._elem_stride.has(val)) {
    const es = aes > 0 ? aes : (fo === undefined && fs > 0 && fs % val.length === 0 ? fs / val.length
      : (fo !== undefined && fl !== undefined ? rt._addr_views?.arrayFieldStride(fl, off, val.length) : 0));
    if (es > 0) rt._elem_stride.set(val, es);
  }
  if (val !== null && typeof val === "object" && val !== buf && !rt._boxed.has(buf)) {
    if (rt._struct_views.has(val)) {
      if (rt._struct_views.has(buf)) {
        const b = rt._valid_box(val);
        if (b !== undefined && b.buf === buf && b.off === off) {
          if (fo !== undefined && b.fo === undefined) b.fo = fo;
          if (fs !== undefined && b.fs === undefined) b.fs = fs;
          if (fl !== undefined && b.fl === undefined) b.fl = fl;
        }
      }
      return val;
    }
    if (rt._struct_views.has(buf)) {
      const uw = rt._unwrap_struct_view?.({ buf, off, fo, fs, fl });
      const ds = uw?.directSlot;
      if (ds !== undefined) {
        const uof = uw.of;
        const rootObj = uof.key !== undefined ? uof.buf?.[uof.key] : (Array.isArray(uof.buf) ? uof.buf[uw.slot.off] : undefined);
        if (rootObj !== null && typeof rootObj === "object" && !rt._homes.has(rootObj)) {
          if (uof.key !== undefined && uof.fo !== undefined) {
            rt._homes.set(rootObj, { buf: uof.buf, off: uof.key, fo: uof.fo, fs: uof.fs, fl: uof.fl });
          } else if (uof.key === undefined && Array.isArray(uof.buf) && uof.buf[uw.slot.off] === rootObj) {
            rt._homes.set(rootObj, { buf: uof.buf, off: uw.slot.off, es: uof.size, fs: uof.size, fl: uof.leaves });
          }
        }
        const hops = ds.hops ?? [];
        for (let i = 0; i < hops.length; i++) {
          const hop = hops[i];
          if (!rt._homes.has(hop.child)) {
            rt._homes.set(hop.child, i === 0 ? { buf: hop.buf, off: hop.off, fo: hop.fo, fs: uof.size, fl: uof.leaves } : { buf: hop.buf, off: hop.off, fo: hop.fo });
          }
        }
        buf = ds.buf; off = ds.off; fo = ds.fo;
        fs = hops.length === 0 ? uof.size : undefined;
        fl = hops.length === 0 ? uof.leaves : undefined;
      } else {
        return val;
      }
    }
    const prev = rt._homes.get(val);
    const same = prev !== undefined && prev.buf === buf && prev.off === off;
    const effFo = fo !== undefined ? fo : (same ? prev.fo : undefined);
    const effFs = same && prev.fs > (fs ?? 0) ? prev.fs : fs;
    const effFl = fl !== undefined ? fl : (same ? prev.fl : undefined);
    rt._homes.set(val, effFo === undefined ? { buf, off, es: effFs, fs: effFs, fl: effFl } : { buf, off, fo: effFo, fs: effFs, fl: effFl });
    let anc = buf;
    for (let d = 0; d < 16 && anc !== null && typeof anc === "object"; d++) {
      rt._has_pinned_descendant.add(anc);
      const ah = rt._homes.get(anc);
      if (ah === undefined || ah.buf?.[ah.off] !== anc) break;
      anc = ah.buf;
    }
  }
  return val;
};
globalThis.__rt._pin_made = (buf, off, n, fo, fs, fl, aes) => {
  if (buf !== null && typeof buf === "object" && buf[off] === undefined) {
    globalThis.__rt._heap_block(buf);
    globalThis.__rt._put(buf, off, n === undefined ? {} : new Array(n));
  }
  return globalThis.__rt._pin(buf, off, fo, fs, fl, aes);
};
globalThis.__rt._pin_slot = (p, fs, fl) => {
  if (p === null || typeof p !== "object" || p.buf === undefined) return p;
  return globalThis.__rt._pin(p.buf, p.off, p.fo, p.fo !== undefined ? (p.fs ?? fs) : fs, p.fl ?? fl);
};
globalThis.__rt._valid_box = (obj) => {
  if (obj === null || (typeof obj !== "object" && typeof obj !== "function")) return undefined;
  const rt = globalThis.__rt;
  const b = rt._boxes.get(obj);
  if (b === undefined) return undefined;
  if (rt._freed?.has(b.buf)) { rt._boxes.delete(obj); return undefined; }
  if (rt._struct_views.has(obj)) return b;
  if (b.buf?.[b.off] !== obj) { rt._boxes.delete(obj); return undefined; }
  return b;
};
globalThis.__rt.box = (value) => {
  if (value === null || (typeof value !== "object" && typeof value !== "function")) {
    const slot = { buf: [value], off: 0 };
    globalThis.__rt._boxed.add(slot.buf);
    return slot;
  }
  let slot = globalThis.__rt._valid_box(value);
  if (slot === undefined) {
    slot = { buf: [value], off: 0 };
    globalThis.__rt._boxes.set(value, slot);
    globalThis.__rt._boxed.add(slot.buf);
  }
  return slot;
};

// A record with a `buf` key whose value is undefined: what the *strict* offset
// builds when it is handed an address rather than a slot, which is Rust's
// undefined behaviour (`ptr::add` requires a pointer into an allocation) and
// this model's one silent-wrongness risk. The three operations that would
// otherwise answer about `undefined` and `NaN` -- an address, an equality, an
// ordering -- say so instead. The wrapping offset (`__rt.offset`) is the form
// Rust does allow on an address, and it never builds one of these.
//
// The test is the *key*, not the value: a slot always has a buffer, so a `buf`
// property that is there and undefined can only have come from `p.buf` on
// something that had none.
globalThis.__rt._named = (p, op) => {
  if (p !== null && typeof p === "object" && p.buf === undefined && "buf" in p) {
    throw new Error(
      "rustc_codegen_js: `" + op + "` on a pointer that was offset from an address with no " +
        "provenance",
    );
  }
};

// ---------------------------------------------------------------------------
// The dangling pointer
// ---------------------------------------------------------------------------
//
// `NonNull::dangling()` is an alignment held as a bare number, which is what `addr` reserves every address
// below 4096 for. A collection that has never allocated holds one as its data pointer, so `for x in &Vec::new()`
// makes a slice of it, which needs a buffer. So it gets one the moment it is cast to elements: a FROZEN EMPTY
// ARRAY, one per alignment.
//
//   * Two dangling pointers of the same alignment compare EQUAL (same buffer, same offset), which is what
//     makes `iter.ptr === iter.end` terminate the loop on the first test.
//   * The strict offset builds `{ buf: <that array>, off: 0 + n }`, so nothing downstream has to know.
//   * `_named` keeps its job. The poisoned shape `{ buf: undefined, off: NaN }` can only be built by offsetting
//     a real `without_provenance` address, which is the case Rust genuinely forbids.
//
// There is no element at any index of it. A program that reads one is already undefined behaviour in Rust,
// and reads `undefined` here rather than throwing.
//
// `0` is not converted: that is `null()`, and `is_null()` is `addr(p) === 0`.
globalThis.__rt._dangling_bufs = new Map();
// buffer -> the alignment it is the dangling pointer for, so `addr` can answer
// with the alignment the model promises rather than a synthetic base.
globalThis.__rt._dangling_of = new WeakMap();

globalThis.__rt._dangling = (align) => {
  let buf = globalThis.__rt._dangling_bufs.get(align);
  if (buf === undefined) {
    buf = Object.freeze([]);
    globalThis.__rt._dangling_bufs.set(align, buf);
    globalThis.__rt._dangling_of.set(buf, align);
  }
  return { buf, off: 0 };
};

// The size of what the pointer `place` counts in, if it is known.
globalThis.__rt._stride = (place) => place.es ?? globalThis.__rt._blocks.get(place.buf)?.es;

// offset_from(a, b): how many elements `a` is past `b`, for an *aggregate*
// pointee. The thin case is `a.off - b.off` and the backend emits it inline;
// this exists for the one shape that subtraction cannot answer.
//
// A reference to an aggregate is the object itself, so a raw pointer made from
// one that arrived as a value -- a parameter, the result of a call -- is a
// `__rt.box`: a buffer of one holding the object, which knows the object but
// not where it lives. When the two records name different buffers, exactly one
// of them can be that box, and the place it is asking about is where its object
// sits in the *other* buffer. Identity finds it: an aggregate is one JavaScript
// object, and it is in a buffer at most once.
const isLinBuf = (b) => b !== null && typeof b === "object"
  && ((ArrayBuffer.isView(b) && b.buffer === globalThis.__rt.U8?.buffer)
    || Boolean(globalThis.__rt._view_shapes?.has(b)));

globalThis.__rt.offset_from = (a, b, size = 1) => {
  const { _dangling_of, _is_byte_slot, _is_view, _struct_views, addr } = globalThis.__rt;
  if (a !== null && b !== null && typeof a === "object" && typeof b === "object") {
    const plain = !_is_byte_slot(a) && !_is_byte_slot(b) && a.buf === b.buf && !isLinBuf(a.buf)
      && !_dangling_of.has(a.buf)
      && typeof a.off === "number" && typeof b.off === "number"
      && a.fo === undefined && b.fo === undefined && !_struct_views.has(a.buf);
    if (plain) return a.off - b.off;
    const byAddr = typeof a.off === "string" || typeof b.off === "string"
      || a.fo !== undefined || b.fo !== undefined
      || _dangling_of.has(a.buf) || _dangling_of.has(b.buf)
      || _is_view(a) || _is_view(b) || _struct_views.has(a.buf) || _struct_views.has(b.buf)
      || a.buf?._origin !== undefined || b.buf?._origin !== undefined;
    if (byAddr) {
      const step = size > 0 ? size : 1;
      return Math.trunc((addr(a, step) - addr(b, step)) / step) | 0;
    }
  }
  const x = globalThis.__rt.lin_addr(a);
  const y = globalThis.__rt.lin_addr(b);
  if (x >= 0 && y >= 0) {
    if (globalThis.__rt._has_lin_alias?.(x) || globalThis.__rt._has_lin_alias?.(y)) {
      const step = size > 0 ? size : 1;
      return Math.trunc((addr(a, step) - addr(b, step)) / step) | 0;
    }
    return ((x - y) / size) | 0;
  }
  if ((x >= 0 && y < 0 && b !== null && typeof b === "object" && globalThis.__rt._has_lin_alias?.(x))
      || (y >= 0 && x < 0 && a !== null && typeof a === "object" && globalThis.__rt._has_lin_alias?.(y))) {
    const step = size > 0 ? size : 1;
    return Math.trunc((addr(a, step) - addr(b, step)) / step) | 0;
  }
  if (a === null || b === null || typeof a !== "object" || typeof b !== "object") return 0;
  const home = (p, other) => {
    if (!globalThis.__rt._boxed.has(p.buf) || !(Array.isArray(other.buf) || other.buf instanceof Uint8Array)) return -1;
    return other.buf.indexOf(p.buf[p.off]);
  };
  const inb = home(a, b);
  if (inb >= 0) return inb - b.off;
  const ina = home(b, a);
  if (ina >= 0) return a.off - ina;
  throw new Error(
    "rustc_codegen_js: `offset_from` between pointers into two different buffers",
  );
};

// `ptr::eq`: whether two pointers name the same place. `===` answers first, so
// two addresses, and two references to one object, cost nothing; anything that
// is not an object can only be equal that way. `len` is deliberately not
// compared, which makes comparing a fat pointer with the thin pointer to its
// start free.
//
// A pointer that is an object is one of two things, and only one of them is a
// slot. A reference to an aggregate IS that aggregate, and two of those are
// equal exactly when `===` said so -- which is why a `buf` has to be there
// before the fields are compared. Without that test two unrelated records
// compare `undefined` against `undefined` three times and every pair of them is
// equal: `Rc::ptr_eq` on two separate allocations answered true, because
// `ptr::addr_eq` casts both to `*const ()` and a cast to a zero sized pointee is
// the reference form of the source.
// Canonical backing `{ buf, key, at }` for a struct-view field pointer or its matching object field.
const fieldPlace = (p) => {
  const rt = globalThis.__rt;
  const { _boxed, _dangling_of, _elem_stride, _homes, _is_view, _place, _stride, _strided_of, _valid_box, box } = rt;
  const validHome = (obj) => {
    if (obj === null || typeof obj !== "object") return undefined;
    const h = _homes.get(obj);
    return h !== undefined && h.buf?.[h.off] === obj ? h : undefined;
  };
  let at = 0;
  for (let d = 0; d < 16 && p !== null && typeof p === "object"; d++) {
    if (p.buf !== undefined && _dangling_of.has(p.buf)) return undefined;
    if (_is_view(p)) {
      const pl = _place(p);
      if (pl.key !== undefined && pl.fo !== undefined) {
        at += pl.at;
        p = { buf: pl.buf, off: pl.key, fo: pl.fo };
        continue;
      }
      if (pl.key === undefined) {
        const bufHome = validHome(pl.buf);
        if (bufHome !== undefined) {
          at += pl.at;
          p = bufHome;
          continue;
        }
      }
      return { buf: pl.buf, key: pl.key, at: pl.at + at };
    }
    if (p.buf !== undefined && p.off === 0 && _boxed.has(p.buf)) {
      const innerHome = validHome(p.buf[0]);
      if (innerHome !== undefined) { p = innerHome; continue; }
    }
    if (p.buf !== undefined && typeof p.off === "number" && p.fo === undefined) {
      const s = _stride(p) ?? _strided_of.get(p.buf)?.step ?? p.fs ?? _elem_stride.get(p.buf) ?? rt._unit_of?.(p.buf) ?? 0;
      if (p.off !== 0 && s <= 0) return undefined;
      const bOwner = _valid_box(p.buf);
      const bufHome = validHome(p.buf) ?? (bOwner !== undefined && !_boxed.has(bOwner.buf) ? bOwner : undefined);
      if (bufHome !== undefined) {
        at += p.off * s;
        p = bufHome;
        continue;
      }
      return { buf: p.buf, key: undefined, at: p.off * s + at };
    }
    const target = p.buf === undefined ? p : (at += p.fo ?? 0, p.buf);
    const owner = validHome(target) ?? _valid_box(target);
    if (owner === undefined) return p.buf === undefined ? undefined : { buf: box(target).buf, key: undefined, at };
    p = owner;
  }
  return undefined;
};

const unwrapOrigin = (p) => globalThis.__rt._peel_origin(p).p;

const danglingAddr = (p) => {
  if (p === null || typeof p !== "object") return -1;
  const rt = globalThis.__rt;
  if (rt._is_view(p)) {
    const pl = rt._place(p);
    const d = rt._dangling_of.get(pl.buf);
    if (d !== undefined) return (d + pl.at) >>> 0;
  }
  const d = rt._dangling_of.get(p.buf);
  return d === undefined ? -1 : (d + (p.off | 0) * (p.es ?? 1)) >>> 0;
};

globalThis.__rt.ptr_eq = (a, b) => {
  if (a === b) return true;
  const rt = globalThis.__rt;
  if ((a !== null && typeof a === "object" && (a.buf?._origin !== undefined || rt._is_view(a)))
      || (b !== null && typeof b === "object" && (b.buf?._origin !== undefined || rt._is_view(b)))) {
    a = unwrapOrigin(a);
    b = unwrapOrigin(b);
    if (a === b) return true;
  }
  const { _boxed, _home, _homes, _is_byte_slot, _is_view, _struct_views, _valid_box } = rt;
  const pa = a !== null && typeof a === "object" && a.buf === undefined && _struct_views.has(a) ? (_valid_box(a) ?? a) : a;
  const pb = b !== null && typeof b === "object" && b.buf === undefined && _struct_views.has(b) ? (_valid_box(b) ?? b) : b;
  const da = danglingAddr(pa), db = danglingAddr(pb);
  if (da >= 0 && db >= 0) return da === db;
  if (da >= 0) { const y = rt.lin_addr(pb); return y >= 0 && da === (y >>> 0); }
  if (db >= 0) { const x = rt.lin_addr(pa); return x >= 0 && db === (x >>> 0); }
  if (a !== null && b !== null && typeof a === "object" && typeof b === "object") {
    if (!_is_byte_slot(a) && !_is_byte_slot(b) && a.buf === b.buf && a.buf !== undefined && !isLinBuf(a.buf)) {
      return a.off === b.off;
    }
    if (_struct_views.has(a.buf) || _struct_views.has(b.buf) || _boxed.has(a.buf) || _boxed.has(b.buf)
        || _homes.has(a.buf) || _homes.has(b.buf) || _valid_box(a.buf) !== undefined || _valid_box(b.buf) !== undefined
        || _homes.has(a) || _homes.has(b) || _valid_box(a) !== undefined || _valid_box(b) !== undefined) {
      const x = fieldPlace(a), y = fieldPlace(b);
      if (x !== undefined && y !== undefined && x.buf === y.buf && x.key === y.key) return x.at === y.at;
    }
    if (_is_view(pa) || _is_view(pb)) {
      const [x, y] = [_home(pa), _home(pb)];
      if (x.buf === y.buf && x.buf !== undefined && x.off === y.off && x.rest === y.rest) return true;
      if (pa !== a && pb === b && b.buf === undefined && x.rest === 0 && x.buf?.[x.off] === b) return true;
      if (pb !== b && pa === a && a.buf === undefined && y.rest === 0 && y.buf?.[y.off] === a) return true;
      const fx = fieldPlace(pa), fy = fieldPlace(pb);
      if (fx !== undefined && fy !== undefined && fx.buf === fy.buf && fx.key === fy.key) return fx.at === fy.at;
    }
  }
  const x = rt.lin_addr(pa);
  const y = rt.lin_addr(pb);
  if (x >= 0 && y >= 0) {
    if (x === y) return true;
    if (rt._has_lin_alias?.(x) || rt._has_lin_alias?.(y)) return rt.addr(pa, 1) === rt.addr(pb, 1);
    return false;
  }
  if ((x >= 0 && y < 0 && pb !== null && typeof pb === "object" && rt._has_lin_alias?.(x))
      || (y >= 0 && x < 0 && pa !== null && typeof pa === "object" && rt._has_lin_alias?.(y))) {
    return rt.addr(pa, 1) === rt.addr(pb, 1);
  }
  if (a === null || b === null || typeof a !== "object" || typeof b !== "object") return false;
  rt._named(a, "ptr_eq");
  rt._named(b, "ptr_eq");
  const isCopy = a.buf?._origin !== undefined || b.buf?._origin !== undefined;
  return isCopy && rt.addr(a, 1) === rt.addr(b, 1);
};

// `<`, `<=`, `>`, `>=` and `Ord` on two pointers, as -1, 0 or 1. Two slots into
// one buffer compare by offset, which is exact. Anything else falls back to the
// synthetic addresses, which orders by buffer first and by offset within it.
globalThis.__rt.ptr_cmp = (a, b, size) => {
  if (typeof a === "number" && typeof b === "number" && !globalThis.__rt._has_any_alias?.()) {
    const x = a >>> 0, y = b >>> 0;
    return x < y ? -1 : x > y ? 1 : 0;
  }
  if (a !== null && b !== null && typeof a === "object" && typeof b === "object"
      && !globalThis.__rt._is_byte_slot(a) && !globalThis.__rt._is_byte_slot(b)
      && a.buf === b.buf && typeof a.off === "number" && typeof b.off === "number"
      && !isLinBuf(a.buf) && !globalThis.__rt._dangling_of.has(a.buf)
      && a.fo === undefined && b.fo === undefined) {
    globalThis.__rt._named(a, "ptr_cmp");
    return a.off < b.off ? -1 : a.off > b.off ? 1 : 0;
  }
  const x = globalThis.__rt.addr(a, size);
  const y = globalThis.__rt.addr(b, size);
  return x < y ? -1 : x > y ? 1 : 0;
};

// Fast JS-native Box::new and Rc/Arc::from_raw (`rcgjs.box.*` / `rcgjs.rc.*`)
globalThis.__rt._rc_of = new WeakMap();
globalThis.__rt.box_new = (x) => {
  const slot = { buf: [x], off: 0 };
  if (x !== null && typeof x === "object") {
    globalThis.__rt._boxes.set(x, slot);
    if ("strong" in x && "weak" in x) {
      const payload = "value" in x ? x.value : ("data" in x ? x.data : undefined);
      if (payload !== null && typeof payload === "object") globalThis.__rt._rc_of.set(payload, slot);
    }
  }
  return slot;
};
globalThis.__rt.rc_from_raw = (p, offset) => {
  p = globalThis.__rt.from_handle(p);
  const addr = globalThis.__rt.lin_addr(p);
  if (addr >= 0) {
    const base = (addr - (offset >>> 0)) >>> 0;
    const owner = globalThis.__rt._dyn_headers.get(base) ?? base;
    return p.len !== undefined ? { ptr: owner, meta: p.len } : owner;
  }
  if (p === null || typeof p !== "object") return p;
  if (p.ptr !== undefined && p.buf === undefined) return { ptr: globalThis.__rt.rc_from_raw(p.ptr, offset), meta: p.meta };
  if (p.len !== undefined && Array.isArray(p.buf) && p.off === 1) return { ptr: { buf: p.buf, off: 0 }, meta: p.len };
  if (p.buf !== undefined && (p.off === "value" || p.off === "data")) return globalThis.__rt.box(p.buf);
  const byPayload = globalThis.__rt._rc_of.get(p);
  if (byPayload !== undefined) return byPayload;
  return p.buf !== undefined ? p : globalThis.__rt.box(p);
};
globalThis.__rt.alloc_error = (size, align) => {
  throw new Error("rustc_codegen_js: memory allocation of " + size + " bytes failed");
};

// align_offset(p, align, elemSize): Rust's `ptr::align_offset`.
// Linear pointers compute the real element offset; Object-model slots return
// `0` when already aligned (`align <= elemSize`) and `usize::MAX` otherwise so
// SWAR/SIMD paths (`memchr`, `from_utf8`, `align_to`) take their scalar fallback.
globalThis.__rt.align_offset = (p, align, elemSize) => {
  const a = align >>> 0;
  if (a === 0 || (a & (a - 1)) !== 0) {
    throw new Error("align_offset: align is not a power-of-two");
  }
  const addr = globalThis.__rt.lin_addr(p);
  if (addr < 0) {
    return a <= elemSize ? 0 : 0xffffffff;
  }
  if (elemSize === 0) {
    return (addr & (a - 1)) === 0 ? 0 : 0xffffffff;
  }
  const rem = addr & (a - 1);
  if (rem === 0) return 0;
  const byteOff = a - rem;
  if (byteOff % elemSize !== 0) return 0xffffffff;
  return (byteOff / elemSize) >>> 0;
};

globalThis.__rt.subslice = (s, from, to, fromEnd, stride) => {
  const newLen = fromEnd ? Math.max(0, s.len - from - to) : Math.max(0, to - from);
  if (s.buf === globalThis.__rt.U8) {
    return { buf: s.buf, off: (s.off + from * stride) >>> 0, len: newLen };
  }
  if (globalThis.__rt._dangling_of.has(s.buf)) {
    const byteOff = ((s.off | 0) * (s.es ?? 1) + from * stride) | 0;
    return byteOff === 0 ? { buf: s.buf, off: 0, len: newLen } : { buf: s.buf, off: byteOff, es: 1, len: newLen };
  }
  if (stride === 0) {
    return s.es !== undefined ? { buf: s.buf, off: s.off | 0, es: s.es, len: newLen } : { buf: s.buf, off: s.off | 0, len: newLen };
  }
  return { buf: s.buf, off: (s.off | 0) + from, len: newLen };
};

// tail_rec(p, size): unwraps a `{ buf, off }` heap slot when a reference `&RcInner<dyn T>`
// or erased `*const Aggregate -> *const ()` arrives from a raw pointer, while passing
// plain struct objects, numeric addresses (`null()`, `Weak::new()`'s `usize::MAX`), and
// dangling alignment slots through unchanged. The object remembers the place it was in.
globalThis.__rt.tail_rec = (p, size) => {
  if (p !== null && typeof p === "object" && p.buf !== undefined && p.off !== undefined
      && !globalThis.__rt._dangling_of.has(p.buf) && p.buf._origin_size === undefined) {
    const obj = p.buf[p.off];
    if (obj !== null && typeof obj === "object") {
      const { _boxes, _valid_box } = globalThis.__rt;
      if (size !== undefined && !globalThis.__rt._isBuf(obj)) globalThis.__rt._settle_in(obj, p, size);
      else if (_valid_box(obj) === undefined) _boxes.set(obj, p);
      return obj;
    }
    if (size > 0 && p.es === undefined && typeof p.off === "number" && !globalThis.__rt._is_recast(p)) {
      return globalThis.__rt.erase(p, size);
    }
  }
  return p;
};

// Records that `obj` is at `p`, where an offset counts `size` bytes, for its address and for the
// way back from an erased pointer. A box made for a reference makes way for a place in a buffer,
// unless somebody has seen the address of the box.
globalThis.__rt._settle_in = (obj, p, size) => {
  const { _addrs, _boxed, _boxes, _rc_of, _valid_box } = globalThis.__rt;
  const box = _valid_box(obj);
  if (box !== undefined) {
    const isStandIn = _boxed.has(box.buf) && !_boxed.has(p.buf) && !_addrs.has(box.buf);
    const isUnmeasured = box.es === undefined && (box.off !== 0 || (box.buf === p.buf && p.off === 0));
    if (_rc_of.has(box) || !(isStandIn || isUnmeasured)) return;
  }
  _boxes.set(obj, _rc_of.has(p) ? p : { buf: p.buf, off: p.off, es: size });
};

// erase(p, size): `p as *const ()`, where `size` is the size of the pointee
// being erased.
//
// The value is the pointer itself, unchanged in everything a dereference or a
// comparison reads -- that is what lets `core::fmt` hand the erased pointer
// straight to a formatter expecting a `&T` (CONTRACT.md, the casts table). What
// it gains is `es`, the element size the type no longer says: `<*const T>::addr`
// is written `transmute(self.cast::<()>())`, so without a record of it the
// address of `&v[1]` would come out one past the address of `&v[0]` instead of
// four, and every alignment predicate built on it would lie.
//
// `kind` is what the pointee was, for the cast to something else that may follow.
//
// A recast view knows the values it is over, and an address is a number with no offset
// to scale; both come back unchanged. So does an array, whose kind is kept beside it: a
// formatter is handed the array itself.
globalThis.__rt._erased = new WeakMap();
globalThis.__rt.erase = (p, size, kind) => {
  if (p === null || typeof p !== "object") return p;
  if (globalThis.__rt._isBuf(p)) globalThis.__rt._erased.set(p, kind);
  if (globalThis.__rt._is_recast(p) || p.es !== undefined || p.buf === undefined) return p;
  const out = { buf: p.buf, off: p.off, es: size, k: kind };
  if (p.w !== undefined) out.w = p.w;
  if (p.fo !== undefined) out.fo = p.fo;
  if (p.fs !== undefined) out.fs = p.fs;
  if (p.fl !== undefined) out.fl = p.fl;
  return out;
};

// _unerase(p, to): the first of the values that the pointer to nothing `p` was taken from, and
// their kind, if it is to be taken for a pointer to a `to`. The compiler erases a pointer to
// bytes, or to an array of them, without a mark. There is no kind for an aggregate, or for what was
// behind a `*const dyn`.
globalThis.__rt._unerase = (p, to) => {
  const { _erased, _fit, _isBuf, _like, box, elem_codec, unwindow } = globalThis.__rt;
  if (!_isBuf(p) && p.buf === undefined && p.ptr === undefined) {
    return { p: _fit(box(p), _like(to)) ?? p, kind: undefined };
  }
  if (!_isBuf(p)) return { p, kind: p.k ?? (p.es === undefined && p.w === undefined ? "u8" : undefined) };
  const kind = _erased.has(p) ? _erased.get(p) : "u8";
  const widths = [];
  for (let row = p[0]; _isBuf(row); row = row[0]) widths.push(row.length);
  let size = widths.reduce((size, width) => size * width, kind === undefined ? 1 : elem_codec(kind).size);
  const into = (first, width) => unwindow(first, width, (size /= width));
  return { p: widths.reduce(into, { buf: p, off: 0 }), kind };
};

// thin(p, size, shape, kind): the pointer `from_raw_parts` answers with when the metadata is
// `()`, which is to say no rebuild at all -- a thin pointer *is* its data
// pointer, over `size`-wide elements. The same goes for a cast of a `*const ()` to a `*const T`,
// which passes the `shape` of a struct: it may be the first field of what `p` was taken from.
//
// All of the work is in the erasure that data pointer arrived through.
// `from_raw_parts` takes a `*const impl Thin`, and `with_metadata_of` -- how
// `byte_offset`, `byte_add` and `byte_sub` are written -- hands it
// `self as *const ()`. So the value can be the byte slot that
// `cast::<u8>()` produced, which has to be keyed back into elements, or a plain
// slot that is already one, or the reference form of an aggregate, or an address.
// Only the record knows which, so it is asked rather than guessed from the type,
// the same way `unwindow` is.
globalThis.__rt.thin = (p, size, shape, kind, leaves) => {
  const rt = globalThis.__rt;
  if (kind !== undefined) p = rt.lin_slot(p, kind);
  if (p === null || typeof p !== "object" || size === 0) return p;
  let origMeta;
  if (p.buf?._origin !== undefined && p.buf._origin_size !== undefined) {
    const uw = rt._peel_origin(p);
    p = uw.p;
    if (kind !== undefined) p = rt.lin_slot(p, kind);
    if (p === null || typeof p !== "object") {
      if (typeof p === "number" && kind === undefined && leaves !== undefined) {
        if (p >= rt._ADDR_BASE) return rt.from_addr(p, size, kind, leaves);
        if (p >= 4096 && rt._addr_views?.aggregateView !== undefined) {
          return rt._addr_views.aggregateView({ buf: rt.U8, key: undefined, kind: "u8", size: 1, at: p >>> 0 }, size, leaves);
        }
      }
      return p;
    }
    const { size: oSize, kind: oKind, leaves: oLeaves } = uw;
    origMeta = uw;
    const fresh = "buf" in p && rt._heap_block(p.buf)?.fresh;
    if (!fresh) {
      if (size === 1 && kind !== undefined && oSize > 1) return rt.scale(p, oSize, oKind, kind, oLeaves);
      const aggCast = kind === undefined && leaves !== undefined && (oKind !== undefined || oLeaves !== undefined) && oSize > 0;
      if (aggCast && size === oSize && oKind === undefined && oLeaves !== undefined && rt._addr_views?.leavesMatch(oLeaves, leaves)) {
        return "buf" in p ? p : rt.box(p);
      }
      if (aggCast || (size !== oSize && oSize > 0)) {
        if (aggCast || kind !== undefined || leaves !== undefined) {
          const bs = rt._is_byte_slot(p) ? p : rt.scale(p, oSize, oKind, undefined, oLeaves);
          return rt.unscale(bs, size, shape ?? null, kind, leaves);
        }
        if (oSize === 1 && !rt._is_byte_slot(p) && Array.isArray(p.buf) && p.off === 0 && p.buf.every((v) => v === undefined)) {
          return rt.unscale(p, size, shape ?? null, kind, leaves);
        }
      }
    }
  }
  const like = shape ?? null;
  if (rt._is_recast(p)) return rt.unscale(p, size, like, kind, leaves);
  if ("buf" in p) {
    const block = rt._heap_block(p.buf);
    if (block?.fresh) return rt._retype(p, block, size, typeof shape === "function" ? shape : null, kind, leaves);
    if (kind === undefined && leaves !== undefined && p.k !== undefined && p.es > 0) {
      return rt.unscale(rt.scale(p, p.es, p.k), size, like, undefined, leaves);
    }
  }
  const { _fit, box } = rt;
  const at = "buf" in p ? p : box(p);
  const found = like === null ? at : _fit(at, like) ?? _fit(at, like, true) ?? _fit(rt._underlying(at), like);
  if (found !== undefined) return found;
  if (origMeta !== undefined && kind === undefined && leaves !== undefined && origMeta.leaves !== undefined) {
    return rt.unscale(rt.scale(at, origMeta.size, origMeta.kind, undefined, origMeta.leaves), size, like, undefined, leaves);
  }
  throw new Error("rustc_codegen_js: this pointer names no " + size + "-byte value with the fields it was cast to");
};

// tail_slice(p, key, meta, offset, kind): the slice tail of the struct `p` points at, by
// reference or through a raw pointer. Where the elements are is a property of the record,
// not of the pointer's type, so it is asked:
//
//   * at `offset` in linear memory, viewed by `kind`;
//   * in the record's own field, for a value whose array was unsized (`Rc<[T; N]>`), or
//     for a field that holds a JavaScript string;
//   * after the header in the heap block, for one that was allocated as raw bytes
//     (`retype_rc`). A header nested in another remembers its block in `_tail_home`.
globalThis.__rt._tail_home = new WeakMap();
globalThis.__rt.tail_slice = (p, key, meta, offset = 0, kind) => {
  const base = globalThis.__rt.lin_addr(p);
  if (base >= 0) return globalThis.__rt.slice((base + offset) >>> 0, meta, kind);
  const isSlot = p !== null && typeof p === "object" && p.buf !== undefined && p.off !== undefined;
  const rec = isSlot ? p.buf[p.off] : p;
  const field = rec[key];
  if (typeof field === "string") return field;
  if (Array.isArray(field) || ArrayBuffer.isView(field)) return { buf: field, off: 0, len: meta };
  const home = globalThis.__rt._tail_home.get(rec);
  if (home !== undefined) return { buf: home.buf, off: home.off, len: meta };
  if (isSlot) return { buf: p.buf, off: (p.off | 0) + 1, len: meta };
  return { buf: field, off: 0, len: meta };
};
