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
globalThis.__rt._addrNext = 0;
globalThis.__rt.addr = (p, size) => {
  if (typeof p === "number") return p;
  if (p === null || p === undefined) return 0;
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
    base = 4096 * ++globalThis.__rt._addrNext;
    globalThis.__rt._addrs.set(key, base);
  }
  // A slot keyed by a property name (a field of an aggregate) has no address of
  // its own, and reports the address of the object it is a field of.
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
globalThis.__rt.offset_from = (a, b) => {
  if (typeof a === "number" || typeof b === "number") return a - b;
  if (a === null || b === null) return 0;
  if (a.buf === b.buf) return a.off - b.off;
  const home = (p, other) => {
    if (!globalThis.__rt._boxed.has(p.buf) || !Array.isArray(other.buf)) return -1;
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
