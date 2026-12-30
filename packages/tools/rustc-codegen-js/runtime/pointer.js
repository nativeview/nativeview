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
globalThis.__rt.box = (value) => {
  if (value === null || (typeof value !== "object" && typeof value !== "function")) {
    const slot = { buf: [value], off: 0 };
    globalThis.__rt._boxed.add(slot.buf);
    return slot;
  }
  let slot = globalThis.__rt._boxes.get(value);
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

// addr(p, size): the address of a pointer to something of `size` bytes, which is all that is asked of most
// of them (`ptr.addr()`, `is_null`, a comparison). Whatever `p` points into has a range of addresses of its
// own (`_addrs`) from the first time on, as large as it is, and an element at `off` is at `base + off *
// size`. A recast is at a byte of the values under it, and a number is an address already.
//
// expose(p, size): `p as usize`, which is the same number, and `from_addr` brings the pointer back. So
// nothing may happen to what it points into until that is freed, even if the number is all that is left of it.
//
// The range is given back when the memory is freed, or when the garbage collector takes the object. The bytes
// of a string are never freed, so an address does not keep those: they are there until the call from
// JavaScript returns, and longer if somebody else has them.
//
// The four properties this scheme exists for: a base is never zero, so
// `is_null()` is false for every real pointer and true only for `null()`; a
// base is at least 4096, so `NonNull::dangling()` (an alignment, always
// smaller) never collides with one; an address is a multiple of the element
// size, so alignment predicates answer correctly; and the low bits are
// therefore determined by the element size, which is what `fmt::Arguments`
// tests when it looks at `bits & 1`.
globalThis.__rt._ADDR_BASE = 0x40000000;
globalThis.__rt._addrs = new WeakMap();
globalThis.__rt._exposed = new Map();
(() => {
  const rt = globalThis.__rt;
  const { _ADDR_BASE, _addrs, _exposed } = rt;
  const END = 0x80000000, SMALLEST = 256;
  let space;

  // A range is `{ base, size, uses, buf, others }`. As long as it has `uses`, which is how often it was
  // exposed, it is in `_exposed` under its base, and `buf` is what is there. `others` are the pointers
  // into it that say more than an offset does, by their address.
  const hide = (range) => {
    _exposed.delete(range.base);
    range.uses = 0;
    range.buf = range.others = undefined;
  };
  const vacate = (range) => {
    if (range === undefined || range.size === 0) return;
    hide(range);
    space.give(range.base, range.size);
    range.size = 0;
  };
  const gone = typeof FinalizationRegistry === "function" ? new FinalizationRegistry(vacate) : undefined;

  // The range for `buf`, whose elements are `size` bytes each. It is a power of two in size and starts at a
  // multiple of that, which is how `rangeAt` finds it, and the address behind the last byte is in it.
  const rangeFor = (buf, size) => {
    const block = rt._blocks.get(buf);
    const bytes = block?.bytes ?? buf.byteLength ?? (Array.isArray(buf) ? buf.length * size : size);
    const room = 2 ** (32 - Math.clz32(Math.max(bytes, (block?.align ?? 1) - 1, SMALLEST - 1)));
    space ??= rt._ranges(_ADDR_BASE, () => END, "addresses");
    const range = { base: space.take(room, room), size: room, uses: 0, buf: undefined, others: undefined };
    _addrs.set(buf, range);
    gone?.register(buf, range);
    return range;
  };

  // The exposed range that the address `a` is in.
  const rangeAt = (a) => {
    const range = _exposed.get(a);
    if (range !== undefined || _exposed.size === 0) return range;
    for (let size = SMALLEST; size < _ADDR_BASE; size *= 2) {
      const range = _exposed.get(a - (a % size));
      if (range !== undefined && a < range.base + range.size) return range;
    }
    return undefined;
  };

  const locate = (p, size, isExposed) => {
    if (typeof p === "number") return p;
    if (p === null || p === undefined) return 0;
    if (typeof p === "function") return rt.handle_of(p);
    if (typeof p === "string") p = rt.str_bytes(p);
    if (typeof p !== "object") return 0;
    const linear = rt.lin_addr(p);
    if (linear >= 0) return linear;
    // An object is where it was last seen, if that is an element of something.
    const place = p.buf === undefined && !rt._isBuf(p) ? rt._boxes.get(p) : undefined;
    if (typeof place?.off === "number") {
      const stride = rt._stride(place) ?? (place.off === 0 ? 0 : undefined);
      if (stride !== undefined) return locate(place, stride, isExposed);
    }
    if (rt._is_view(p)) {
      const { buf, key, at, size: unit } = rt._place(p);
      return locate({ buf, off: key ?? 0, es: unit }, unit, isExposed) + at;
    }
    const isField = typeof p.off === "string";
    const owner = isField ? rt._boxes.get(p.buf) : rt._rc_of.get(p);
    const block = owner && rt._blocks.get(owner.buf);
    if (block?.dynOffset !== undefined && (!isField || p.off === block.dynKey)) {
      return locate(owner, 1, isExposed) + block.dynOffset;
    }
    rt._named(p, "addr");
    const buf = typeof p.buf === "object" && p.buf !== null ? p.buf : p;
    // `es` is the element size a `*const ()` remembers (see `erase`): the caller that reaches here for an
    // erased pointer knows only that the pointee is zero sized, and the offset is still counted in the
    // elements it was erased from.
    const unit = p.es ?? size;
    const at = typeof p.off === "number" ? p.off * unit : 0;
    // A dangling pointer keeps the alignment it was born as, which is the
    // guarantee this whole scheme is built on: it is below 4096, so it never
    // collides with a base. The buffer is recognised rather than a field on the
    // record, because the strict offset and `__rt.offset` both rebuild the record
    // and only the buffer survives both.
    const align = rt._dangling_of.get(buf);
    if (align !== undefined) return align + at;
    // The bytes of a string that was read out of memory are where those are.
    if (buf._origin !== undefined) return locate(buf._origin, 1, isExposed) + at;
    const range = _addrs.get(buf) ?? rangeFor(buf, unit);
    if (isExposed && range.size > 0 && range.uses++ === 0) {
      range.buf = buf;
      _exposed.set(range.base, range);
      if (buf._strShared === true) keepString(range);
    }
    // A slot keyed by a property name (a field of an aggregate) has no address of
    // its own, and reports the address of the object it is a field of.
    return range.base + at;
  };

  // The strings that were exposed last. Most are for an import, which is done with them by the time that the
  // others are let go.
  const strings = [];
  const keepString = (range) => {
    if (gone === undefined || strings.push(range) < 64) return;
    for (const range of strings) if (range.uses > 0) range.buf = new WeakRef(range.buf);
    strings.length = 0;
  };

  // conceal(a): takes back one `expose` of a pointer to `a`.
  const conceal = (a) => {
    const range = rangeAt(a);
    if (range !== undefined && --range.uses === 0) hide(range);
  };

  // _lend(a): `a`, which an import got as a part of a `&str` or a `&[T]`. That was exposed for the import, and
  // nobody may use it once the call is over. By the next `expose`, all of its arguments were read.
  const lent = [];
  rt._lend = (a) => {
    if (a >= _ADDR_BASE && a < END) lent.push(a);
    return a;
  };

  rt.addr = (p, size) => locate(p, size, false);
  rt.expose = (p, size) => {
    while (lent.length > 0) conceal(lent.pop());
    const a = locate(p, size, true);
    if (a < _ADDR_BASE || a >= END || p.buf === undefined) return a;
    if (typeof p.off === "string" || p.w !== undefined || rt._is_view(p)) {
      const range = rangeAt(a);
      if (range !== undefined) (range.others ??= new Map()).set(a, { p, size });
    }
    return a;
  };

  // from_addr(addr, size, kind): the pointer to something of `size` bytes at an exposed address. A linear
  // address is a pointer into real memory; below it are null and the danglings.
  rt.from_addr = (addr, size, kind) => {
    if (typeof addr !== "number") return addr;
    const a = addr >>> 0;
    if (a < _ADDR_BASE) return kind === undefined || a < 4096 ? a : rt.lin_slot(a, kind);
    const range = rangeAt(a);
    const buf = range?.buf instanceof WeakRef ? range.buf.deref() : range?.buf;
    if (buf === undefined) return a;
    const other = range.others?.get(a);
    if (other !== undefined && (other.size === size || typeof other.p.off === "string")) return other.p;
    return { buf, off: ((a - range.base) / (size > 0 ? size : 1)) | 0 };
  };

  // _vacate(buf): what is done with the address of memory that is freed. A pointer to it is where it was.
  rt._vacate = (buf) => vacate(_addrs.get(buf));

  // _grown(buf, bytes): the same for a block that got larger, unless it still has enough room. It is
  // somewhere else from now on, which is what a reallocation may do.
  rt._grown = (buf, bytes) => {
    const range = _addrs.get(buf);
    if (range === undefined || bytes < range.size) return;
    vacate(range);
    _addrs.delete(buf);
  };
})();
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
globalThis.__rt.offset_from = (a, b, size = 1) => {
  const { _is_byte_slot, _is_view, addr } = globalThis.__rt;
  if (a !== null && b !== null && typeof a === "object" && typeof b === "object"
      && !_is_byte_slot(a) && !_is_byte_slot(b) && a.buf === b.buf && a.buf !== globalThis.__rt.U8) {
    return a.off - b.off;
  }
  if (_is_view(a) || _is_view(b) || a?.buf?._origin !== undefined || b?.buf?._origin !== undefined) {
    return ((addr(a, size) - addr(b, size)) / size) | 0;
  }
  const x = globalThis.__rt.lin_addr(a);
  const y = globalThis.__rt.lin_addr(b);
  if (x >= 0 && y >= 0) return ((x - y) / size) | 0;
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
globalThis.__rt.ptr_eq = (a, b) => {
  if (a === b) return true;
  if (a !== null && b !== null && typeof a === "object" && typeof b === "object") {
    const { _home, _is_byte_slot, _is_view } = globalThis.__rt;
    if (!_is_byte_slot(a) && !_is_byte_slot(b) && a.buf === b.buf && a.buf !== undefined) return a.off === b.off;
    if (_is_view(a) || _is_view(b)) {
      const [x, y] = [_home(a), _home(b)];
      if (x.buf === y.buf && x.buf !== undefined && x.off === y.off && x.rest === y.rest) return true;
    }
  }
  const x = globalThis.__rt.lin_addr(a);
  const y = globalThis.__rt.lin_addr(b);
  if (x >= 0 && y >= 0) return x === y;
  // `NonNull::dangling()` is a number until it is cast to elements. See `_dangling`.
  if (x >= 0) return globalThis.__rt._dangling_of.get(b?.buf) === x;
  if (y >= 0) return globalThis.__rt._dangling_of.get(a?.buf) === y;
  if (a === null || b === null || typeof a !== "object" || typeof b !== "object") return false;
  globalThis.__rt._named(a, "ptr_eq");
  globalThis.__rt._named(b, "ptr_eq");
  const isCopy = a.buf?._origin !== undefined || b.buf?._origin !== undefined;
  return isCopy && globalThis.__rt.addr(a, 1) === globalThis.__rt.addr(b, 1);
};

// `<`, `<=`, `>`, `>=` and `Ord` on two pointers, as -1, 0 or 1. Two slots into
// one buffer compare by offset, which is exact. Anything else falls back to the
// synthetic addresses, which orders by buffer first and by offset within it.
globalThis.__rt.ptr_cmp = (a, b, size) => {
  if (a !== null && b !== null && typeof a === "object" && typeof b === "object"
      && !globalThis.__rt._is_byte_slot(a) && !globalThis.__rt._is_byte_slot(b) && a.buf === b.buf) {
    globalThis.__rt._named(a, "ptr_cmp");
    return a.off < b.off ? -1 : a.off > b.off ? 1 : 0;
  }
  const x = globalThis.__rt.addr(a, size);
  const y = globalThis.__rt.addr(b, size);
  return x < y ? -1 : x > y ? 1 : 0;
};

// ---------------------------------------------------------------------------
// Hybrid pointer/slice helpers (shared across Object-model and linear memory)
// ---------------------------------------------------------------------------

globalThis.__rt.dyn_field = (rec, key) => {
  const slot = globalThis.__rt._boxes.get(rec);
  const block = slot && globalThis.__rt._blocks.get(slot.buf);
  if (block?.dynOffset !== undefined) {
    block.dynKey = key;
    if (block.dynBase !== undefined) return block.dynBase + block.dynOffset;
  }
  const v = rec[key];
  const isPtrVal = v !== null && typeof v === "object"
    && (("buf" in v && "off" in v) || ("ptr" in v && Array.isArray(v.meta)));
  if (v === null || typeof v !== "object" || isPtrVal) return { buf: rec, off: key };
  if (block?.dynOffset !== undefined) {
    // The box was consumed by the move. Subsequent erasure and from_raw must
    // refer to the new field, including when the old box has been freed.
    globalThis.__rt._rc_of.set(v, slot);
    const old = globalThis.__rt._boxes.get(v);
    if (!old || globalThis.__rt._freed.has(old.buf)) {
      globalThis.__rt._boxes.set(v, { buf: rec, off: key });
    }
  }
  return v;
};

// fat_field_ptr(p, off, name, meta): a field of the struct with an unsized tail at `p`.
// `meta` is there when the field is the tail and that ends in a trait object, whose
// alignment says how far past `off` the tail starts. The concrete type is erased, so
// for a scalar in linear memory the vtable says what is at the address (`vtable.rs`).
globalThis.__rt.fat_field_ptr = (p, off, name, meta) => {
  const base = globalThis.__rt.lin_addr(p);
  if (base >= 0) {
    if (!Array.isArray(meta)) return (base + off) >>> 0;
    const addr = (base + globalThis.__rt._dyn_offset(meta, off)) >>> 0;
    const kind = meta[meta.length - 1];
    return typeof kind === "string" || (Array.isArray(kind) && typeof kind[0] === "string")
      ? globalThis.__rt.lin_ref(addr, kind)
      : addr;
  }
  if (p !== null && typeof p === "object" && name !== undefined) {
    const rec = globalThis.__rt.tail_rec(p);
    if (Array.isArray(meta)) return globalThis.__rt.dyn_field(rec, name);
    return { buf: rec, off: name };
  }
  return p;
};

globalThis.__rt.slice_slot = (s, idx, stride, kind) => {
  const base = globalThis.__rt.lin_addr(s);
  if (base >= 0) return globalThis.__rt.lin_slot((base + idx * stride) >>> 0, kind);
  return { buf: s.buf, off: (s.off | 0) + idx };
};

globalThis.__rt.read_u64 = (p) => {
  const addr = globalThis.__rt.lin_addr(p);
  if (addr >= 0) return globalThis.__rt.DV.getBigUint64(addr, true);
  const v = p.buf[p.off];
  if (typeof v === "bigint") return v;
  const b = p.buf, o = p.off;
  const lo = ((b[o] & 0xff) | ((b[o + 1] & 0xff) << 8) | ((b[o + 2] & 0xff) << 16) | ((b[o + 3] & 0xff) << 24)) >>> 0;
  const hi = ((b[o + 4] & 0xff) | ((b[o + 5] & 0xff) << 8) | ((b[o + 6] & 0xff) << 16) | ((b[o + 7] & 0xff) << 24)) >>> 0;
  return (BigInt(hi) << 32n) | BigInt(lo);
};

globalThis.__rt.read_i64 = (p) => BigInt.asIntN(64, globalThis.__rt.read_u64(p));

globalThis.__rt.slice_ptr = (p, kind) => {
  if (typeof p === "number") return p >>> 0;
  if (typeof p === "string") {
    const b = globalThis.__rt.str_bytes(p);
    return { buf: b.buf, off: b.off };
  }
  if (p !== null && typeof p === "object" && p.buf !== undefined) {
    if (kind !== undefined && globalThis.__rt.lin_addr(p) >= 0) return globalThis.__rt.lin_slot(p, kind);
    return { buf: p.buf, off: p.off };
  }
  return p;
};

globalThis.__rt.slice = (data, meta, kind, elemOff, byteOff) => {
  if (typeof data === "number") {
    if ((data & 0x80000000) !== 0) {
      data = globalThis.__rt.from_handle(data);
    } else if (data > 0 && data < 4096 && meta === 0) {
      const d = globalThis.__rt._dangling(data);
      return { buf: d.buf, off: d.off, len: 0 };
    } else {
      const addr = (data + (byteOff | 0)) >>> 0;
      if (kind && kind !== "u8") return globalThis.__rt.lin_slice(addr, meta, kind);
      return { buf: globalThis.__rt.U8, off: addr, len: meta };
    }
  }
  if (Array.isArray(data) || ArrayBuffer.isView(data)) {
    return { buf: data, off: elemOff | 0, len: meta };
  }
  if (globalThis.__rt._is_byte_slot(data)) {
    return globalThis.__rt._snapshot(data, meta);
  }
  return { buf: data.buf, off: (data.off | 0) + (elemOff | 0), len: meta };
};

// slice_mut(data, meta, kind): [`slice`] for elements that are written through it.
globalThis.__rt.slice_mut = (data, meta, kind) =>
  globalThis.__rt._is_byte_slot(data) && (data.of.kind ?? data.of.leaves) !== undefined
    ? { buf: data.buf, off: data.off, len: meta }
    : globalThis.__rt.slice(data, meta, kind);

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
  return { buf: s.buf, off: (s.off | 0) + from, len: newLen };
};

// tail_rec(p, size): unwraps a `{ buf, off }` heap slot when a reference `&RcInner<dyn T>`
// or erased `*const Aggregate -> *const ()` arrives from a raw pointer, while passing
// plain struct objects, numeric addresses (`null()`, `Weak::new()`'s `usize::MAX`), and
// dangling alignment slots through unchanged. The object remembers the place it was in.
globalThis.__rt.tail_rec = (p, size) => {
  if (p !== null && typeof p === "object" && p.buf !== undefined && p.off !== undefined
      && !globalThis.__rt._dangling_of.has(p.buf)) {
    const obj = p.buf[p.off];
    if (obj !== null && typeof obj === "object") {
      const { _boxes } = globalThis.__rt;
      if (size !== undefined && !globalThis.__rt._isBuf(obj)) globalThis.__rt._settle_in(obj, p, size);
      else if (!_boxes.has(obj)) _boxes.set(obj, p);
      return obj;
    }
  }
  return p;
};

// Records that `obj` is at `p`, where an offset counts `size` bytes, for its address and for the
// way back from an erased pointer. A box made for a reference makes way for a place in a buffer,
// unless somebody has seen the address of the box.
globalThis.__rt._settle_in = (obj, p, size) => {
  const { _addrs, _boxed, _boxes, _rc_of } = globalThis.__rt;
  const box = _boxes.get(obj);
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
  return { buf: p.buf, off: p.off, es: size, k: kind };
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
globalThis.__rt.thin = (p, size, shape, kind) => {
  if (kind !== undefined) p = globalThis.__rt.lin_slot(p, kind);
  // A pointer to nothing keeps what it knows about where it is.
  if (p === null || typeof p !== "object" || size === 0) return p;
  // A byte pointer: key it back. No zero factory: it is never a fresh block, so no
  // retype can happen here and there is nothing to fill.
  const like = shape ?? null;
  if (globalThis.__rt._is_recast(p)) return globalThis.__rt.unscale(p, size, like, kind);
  // Already a slot -- including the provenance-less record `_named` reports on,
  // which stays as it is so that the operation that cannot answer says so.
  // A fresh byte-granular heap block from `Global::allocate` + `with_metadata_of`
  // (e.g. `Arc::allocate_for_layout`) is retyped here.
  if ("buf" in p) {
    const block = globalThis.__rt._heap_block(p.buf);
    if (block?.fresh) return globalThis.__rt._retype(p, block, size, null);
  }
  // A bare aggregate: the reference form, whose raw pointer is its box.
  const { _fit, box } = globalThis.__rt;
  const at = "buf" in p ? p : box(p);
  const found = like === null ? at : _fit(at, like) ?? _fit(at, like, true) ?? _fit(globalThis.__rt._underlying(at), like);
  if (found !== undefined) return found;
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
