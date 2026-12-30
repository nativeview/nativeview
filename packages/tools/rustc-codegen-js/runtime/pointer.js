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
// `NonNull::dangling()` is an alignment held as a bare number, which is what
// `addr` reserves every address below 4096 for. That worked for as long as such
// a pointer was only ever compared against null -- and it is not. A collection
// that has never allocated holds one as its data pointer, so `Vec::new()`
// followed by `for x in &v` builds a fat pointer out of it (`{ buf: p.buf,
// off: p.off, len: 0 }` over a number) and gets `{ buf: undefined, off:
// undefined }`. `slice::Iter` then offsets that by the length, producing the
// poisoned `{ buf: undefined, off: NaN }` record `_named` refuses -- so
// iterating an empty `Vec` threw, on a program that is perfectly sound Rust.
//
// The fix is to give the dangling pointer a buffer of its own the moment it is
// cast to elements, rather than to teach every consumer about numbers. It is a
// FROZEN EMPTY ARRAY, one per alignment, so:
//
//   * two dangling pointers of the same alignment compare EQUAL (same buffer,
//     same offset), which is what makes `iter.ptr === iter.end` terminate the
//     loop on the first test;
//   * the strict offset builds `{ buf: <that array>, off: 0 + n }` rather than
//     a poisoned record, so nothing downstream has to know;
//   * `_named` keeps its job. The poisoned shape can still be built -- by
//     offsetting a real `without_provenance` address, which is the case Rust
//     genuinely forbids -- and that is now the ONLY way to build one, which is
//     what makes the refusal mean something.
//
// A dangling pointer is not dereferenceable, and the empty array is why: there
// is no element at any index. A program that reads one is already undefined
// behaviour in Rust, and reads `undefined` here rather than throwing. That is
// the one thing this trades away, and it is traded for `for x in v` over a
// `Vec` that has never allocated, which is ordinary code.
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

// `p as usize`: the synthetic address of a pointer, where `size` is the size of
// the pointee in bytes. Every buffer is given a base of `4096 * n` the first
// time it is asked about, kept in a WeakMap so that it never moves, and an
// element at offset `off` sits at `base + off * size`. A scaled slot's offset
// is already in bytes and is added as it is; a number is an address already and
// comes back unchanged.
//
// The four properties this scheme exists for: a base is never zero, so
// `is_null()` is false for every real pointer and true only for `null()`; a
// base is at least 4096, so `NonNull::dangling()` (an alignment, always
// smaller) never collides with one; an address is a multiple of the element
// size, so alignment predicates answer correctly; and the low bits are
// therefore determined by the element size, which is what `fmt::Arguments`
// tests when it looks at `bits & 1`.
globalThis.__rt._addrs = new WeakMap();
globalThis.__rt._addrToBuf = new Map();
globalThis.__rt._addrToSlot = new Map();
globalThis.__rt._addrNext = 0;
globalThis.__rt._ADDR_BASE = 0x40000000;
globalThis.__rt.from_addr = (addr, size) => {
  if (typeof addr !== "number") return addr;
  const a = addr >>> 0;
  if (a < globalThis.__rt._ADDR_BASE) return a;
  const slot = globalThis.__rt._addrToSlot.get(a);
  if (slot !== undefined) return slot;
  const base = (a & ~4095) >>> 0;
  const buf = globalThis.__rt._addrToBuf.get(base);
  if (buf === undefined) return a;
  const step = size > 0 ? size : 1;
  return { buf, off: ((a - base) / step) | 0 };
};
globalThis.__rt.addr = (p, size) => {
  if (typeof p === "number") return p;
  if (p === null || p === undefined) return 0;
  if (typeof p === "function") return globalThis.__rt.handle_of(p);
  if (typeof p === "string") p = globalThis.__rt.str_bytes(p);
  if (typeof p !== "object") return 0;
  if (p._enumLinAddr !== undefined) return p._enumLinAddr >>> 0;
  if (p.buf === globalThis.__rt.U8 && typeof p.off === "number") return p.off >>> 0;
  const field = typeof p.off === "string";
  const owner = field ? globalThis.__rt._boxes.get(p.buf) : globalThis.__rt._rc_of.get(p);
  const block = owner && globalThis.__rt._blocks.get(owner.buf);
  if (block?.dynOffset !== undefined && (!field || p.off === block.dynKey)) {
    return globalThis.__rt.addr(owner, 1) + block.dynOffset + (p.bo || 0);
  }
  const cmeta = globalThis.__rt._chunk_meta && globalThis.__rt._chunk_meta.get(p.buf);
  if (cmeta !== undefined) {
    return globalThis.__rt.addr(
      { buf: cmeta.buf, off: cmeta.off + (p.off | 0) * cmeta.w },
      cmeta.w > 0 ? size / cmeta.w : size,
    );
  }
  globalThis.__rt._named(p, "addr");
  const key = typeof p.buf === "object" && p.buf !== null ? p.buf : p;
  // A dangling pointer keeps the alignment it was born as, which is the
  // guarantee this whole scheme is built on: it is below 4096, so it never
  // collides with a base. The buffer is recognised rather than a field on the
  // record, because the strict offset and `__rt.offset` both rebuild the record
  // and only the buffer survives both.
  const align = globalThis.__rt._dangling_of.get(key);
  if (align !== undefined) {
    const at = typeof p.off === "number" ? p.off : 0;
    return align + (p.sc !== undefined ? at : at * (p.es === undefined ? size : p.es));
  }
  let base = globalThis.__rt._addrs.get(key);
  if (base === undefined) {
    base = (globalThis.__rt._ADDR_BASE + 4096 * ++globalThis.__rt._addrNext) >>> 0;
    globalThis.__rt._addrs.set(key, base);
    globalThis.__rt._addrToBuf.set(base, key);
  }
  // A slot keyed by a property name (a field of an aggregate) has no address of
  // its own, and reports the address of the object it is a field of.
  if (typeof p.off === "string") {
    globalThis.__rt._addrToSlot.set(base, { buf: key, off: p.off });
    return base;
  }
  const off = typeof p.off === "number" ? p.off : 0;
  if (p.sc !== undefined) return base + off;
  // `es` is the element size a `*const ()` remembers (see `erase`): the caller
  // that reaches here for an erased pointer knows only that the pointee is zero
  // sized, and the offset is still counted in the elements it was erased from.
  return base + off * (p.es === undefined ? size : p.es);
};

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
  if (typeof a === "number" || typeof b === "number") {
    const pa = typeof a === "number" ? a : (a && a.buf === globalThis.__rt.U8 ? a.off : 0);
    const pb = typeof b === "number" ? b : (b && b.buf === globalThis.__rt.U8 ? b.off : 0);
    return ((pa - pb) / size) | 0;
  }
  if (a === null || b === null) return 0;
  if (a.buf === globalThis.__rt.U8 && b.buf === globalThis.__rt.U8) {
    return ((a.off - b.off) / size) | 0;
  }
  if (a.buf === b.buf) return a.off - b.off;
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
  const u8 = globalThis.__rt.U8;
  const aLin = typeof a === "number" ? (a >>> 0)
    : (a !== null && typeof a === "object"
      ? (a._enumLinAddr !== undefined ? (a._enumLinAddr >>> 0)
        : (u8 !== undefined && a.buf === u8 ? (a.off >>> 0) : -1))
      : -1);
  const bLin = typeof b === "number" ? (b >>> 0)
    : (b !== null && typeof b === "object"
      ? (b._enumLinAddr !== undefined ? (b._enumLinAddr >>> 0)
        : (u8 !== undefined && b.buf === u8 ? (b.off >>> 0) : -1))
      : -1);
  if (aLin >= 0 && bLin >= 0) return aLin === bLin;
  if (a === null || b === null || typeof a !== "object" || typeof b !== "object") return false;
  globalThis.__rt._named(a, "ptr_eq");
  globalThis.__rt._named(b, "ptr_eq");
  if (!("buf" in a) || !("buf" in b)) return false;
  return a.buf === b.buf && a.off === b.off && a.sc === b.sc;
};

// `<`, `<=`, `>`, `>=` and `Ord` on two pointers, as -1, 0 or 1. Two slots into
// one buffer compare by offset, which is exact. Anything else falls back to the
// synthetic addresses, which orders by buffer first and by offset within it.
globalThis.__rt.ptr_cmp = (a, b, size) => {
  if (a !== null && b !== null && typeof a === "object" && typeof b === "object"
      && a.buf === b.buf) {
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

globalThis.__rt.fat_field_ptr = (p, off, name, meta) => {
  if (typeof p === "number" || (p?.buf && p.buf === globalThis.__rt.U8)) {
    const base = typeof p === "number" ? p : p.off;
    const alignedOff = Array.isArray(meta) ? globalThis.__rt._dyn_offset(meta, off) : off;
    return (base + alignedOff) >>> 0;
  }
  if (p !== null && typeof p === "object" && name !== undefined) {
    const rec = globalThis.__rt.tail_rec(p);
    if (Array.isArray(meta)) return globalThis.__rt.dyn_field(rec, name);
    return { buf: rec, off: name };
  }
  return p;
};

globalThis.__rt.slice_slot = (s, idx, stride, kind) => {
  if (typeof s === "number") return globalThis.__rt.lin_slot((s + idx * stride) >>> 0, kind);
  if (s !== null && typeof s === "object") {
    if (s.buf === globalThis.__rt.U8) {
      return globalThis.__rt.lin_slot((s.off + idx * stride) >>> 0, kind);
    }
    if (s.buf !== undefined) {
      return { buf: s.buf, off: (s.off | 0) + idx };
    }
  }
  return globalThis.__rt.lin_slot((idx * stride) >>> 0, kind);
};

globalThis.__rt.read_u64 = (p) => {
  if (typeof p === "number") return globalThis.__rt.DV.getBigUint64(p >>> 0, true);
  if (p.buf === globalThis.__rt.U8) return globalThis.__rt.DV.getBigUint64(p.off >>> 0, true);
  if (globalThis.__rt._isBuf(p.buf)) {
    const blk = globalThis.__rt._heap_block(p.buf);
    if (blk !== undefined && blk.linear !== undefined) {
      return globalThis.__rt.DV.getBigUint64((blk.linear + p.off) >>> 0, true);
    }
  }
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
    if (p.buf === globalThis.__rt.U8 && kind && kind !== "u8") {
      return globalThis.__rt.lin_slot(p.off >>> 0, kind);
    }
    return p.sc !== undefined ? { buf: p.buf, off: p.off, sc: p.sc } : { buf: p.buf, off: p.off };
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
  if (data !== null && typeof data === "object" && data.sc > 1 && Array.isArray(data.buf)) {
    const sc = data.sc;
    const baseOff = data.off | 0;
    const out = new Uint8Array(meta);
    for (let i = 0; i < meta; i++) {
      const bytePos = baseOff + i;
      const elIdx = Math.floor(bytePos / sc);
      const shift = (bytePos - elIdx * sc) * 8;
      const el = data.buf[elIdx];
      out[i] = typeof el === "bigint" ? Number((el >> BigInt(shift)) & 0xffn) : (el >>> shift) & 0xff;
    }
    return { buf: out, off: 0, len: meta };
  }
  return { buf: data.buf, off: (data.off | 0) + (elemOff | 0), len: meta };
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
  let addr = -1;
  if (typeof p === "number") {
    addr = p >>> 0;
  } else if (p !== null && typeof p === "object" && p.buf === globalThis.__rt.U8) {
    addr = p.off >>> 0;
  }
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

// lin_array_view(p, count, kind, align): produces a linear byte address for a
// slice/pointer-to-array cast (`&[T]` / `*const T` -> `&[T; N]` where `[T; N]`
// is byte-backed and `T` is a scalar). Already-linear buffers return their byte
// address directly with zero copies; JS scalar arrays (e.g. `Vec<u32>` or an
// Object-model `[u32; M]`) pack `count` elements into a linear stack scratch
// slot without mutating or corrupting the source array.
globalThis.__rt.lin_array_view = (p, count, kind, align) => {
  const rt = globalThis.__rt;
  rt.lin_init();
  if (typeof p === "number") return p >>> 0;
  if (p !== null && typeof p === "object") {
    if (p.buf === rt.U8) return (p.off | 0) >>> 0;
    if (p.buf && rt.U8 && p.buf.buffer === rt.U8.buffer && p.buf.BYTES_PER_ELEMENT) {
      return ((p.off | 0) * p.buf.BYTES_PER_ELEMENT) >>> 0;
    }
    if (p.buf !== undefined) {
      const stride =
        kind === "u16" || kind === "i16" ? 2 :
        kind === "u32" || kind === "i32" || kind === "f32" ? 4 :
        kind === "u64" || kind === "i64" || kind === "f64" ? 8 : 1;
      if (rt._isBuf(p.buf)) {
        const blk = rt._heap_block(p.buf);
        if (blk !== undefined && blk.linear !== undefined) {
          const es = blk.es > 1 ? blk.es : 1;
          return (blk.linear + (p.off | 0) * es) >>> 0;
        }
        if (stride === 1 && blk !== undefined && blk.es === 1) {
          return rt.to_linear(p, align);
        }
      }
      const dst = rt.sp_alloc(Math.max(1, count * stride), align);
      rt.copy_nonoverlapping(dst, p, count, undefined, kind);
      return dst;
    }
  }
  return rt.to_linear(p, align);
};

// tail_rec(p): unwraps a `{ buf, off }` heap slot when a reference `&RcInner<dyn T>`
// or erased `*const Aggregate -> *const ()` arrives from a raw pointer, while passing
// plain struct objects, numeric addresses (`null()`, `Weak::new()`'s `usize::MAX`), and
// dangling alignment slots through unchanged.
globalThis.__rt.tail_rec = (p) => {
  if (p !== null && typeof p === "object" && p.buf !== undefined && p.off !== undefined
      && !globalThis.__rt._dangling_of.has(p.buf)) {
    const obj = p.buf[p.off];
    if (obj !== null && typeof obj === "object") {
      if (!globalThis.__rt._boxes.has(obj)) {
        globalThis.__rt._boxes.set(obj, p);
      }
      return obj;
    }
  }
  return p;
};

// tail_slice(p, key, meta, offset, kind): projects the unsized slice tail of a raw
// `*mut RcInner<[T]>` / `*mut ArcInner<[T]>` or linear struct with a slice/`str` tail.
// Coercions from `Rc<[T; N]>` / `Arc<[T; N]>` store the array in `rec[key]`;
// `retype_rc` allocations place the elements in `p.buf` immediately after the header
// at `p.off + 1`. Linear addresses forward `kind` so multi-byte and `bool` slice tails
// get typed views (`U32`, `_bool_view`, etc.) instead of raw `U8` bytes.
globalThis.__rt.tail_slice = (p, key, meta, offset = 0, kind) => {
  if (typeof p === "number") return globalThis.__rt.slice((p + offset) >>> 0, meta, kind);
  if (p?.buf && p.buf === globalThis.__rt.U8) {
    return globalThis.__rt.slice((p.off + offset) >>> 0, meta, kind);
  }
  const isSlot = p !== null && typeof p === "object" && p.buf !== undefined && p.off !== undefined;
  const rec = isSlot ? p.buf[p.off] : p;
  const field = rec[key];
  if (typeof field === "string") return field;
  if (Array.isArray(field) || ArrayBuffer.isView(field)) return { buf: field, off: 0, len: meta };
  if (isSlot) return { buf: p.buf, off: (p.off | 0) + 1, len: meta };
  return { buf: field, off: 0, len: meta };
};
