// ---------------------------------------------------------------------------
// The heap
// ---------------------------------------------------------------------------
//
// A heap block is a JavaScript array, and everything else known about it lives
// in a side table keyed by that array: its byte capacity, the size of the
// elements it currently holds, whether it has been retyped yet, and whether it
// was handed out zeroed. The array is the allocation, so a pointer into it is
// an ordinary `{ buf, off }` slot and every operation the pointer model already
// has -- offsets, writes, slices -- works over it unchanged.
//
// A block is born **byte granular**, because a `Layout` is a size in bytes and
// nothing at the point of allocation says what will be put there. It is retyped
// exactly once, by `unscale`, at the first `*mut u8` to `*mut T` cast while it
// is still fresh: `RawVec::allocate_in` allocates and immediately casts, and so
// does `Box::new`. See `CONTRACT.md`'s "Allocation" section.
//
// The table is a `WeakMap`, so a block nothing points at is collected with its
// entry; `_freed` is a `WeakSet` of blocks that were deallocated, kept only so
// that a use after free is a refusal naming itself rather than a read of an
// emptied array.
globalThis.__rt._blocks = new WeakMap();
globalThis.__rt._freed = new WeakSet();

// _heap_block(buf): the block record for a buffer, or undefined if it is not
// one. A freed block is a refusal rather than a miss: the mistake is worth
// naming.
globalThis.__rt._heap_block = (buf) => {
  if (globalThis.__rt._freed.has(buf)) {
    throw new Error(
      "rustc_codegen_js: this pointer names a heap block that has been freed",
    );
  }
  return globalThis.__rt._blocks.get(buf);
};

// _retype(p, block, size, mk): the heap arm of `unscale`.
//
// Asking for the size the block already holds is the common case and is free --
// `RawVecInner` stores its buffer as a `*mut u8` and casts it back on every
// single access, so this runs once per element read. Asking for a *different*
// size is the retype, and it is allowed only while the block is fresh, only
// when the byte capacity is a whole number of elements, and only from an offset
// that lands on one.
globalThis.__rt._retype = (p, block, size, mk) => {
  if (block.linear !== undefined) {
    return (block.linear + (p.off | 0)) >>> 0;
  }
  if (block.hetero) {
    const isU64 = size === 8 && typeof mk === "function" && typeof mk() === "bigint";
    return globalThis.__rt._strided(p.buf, p.off, size, isU64);
  }
  const same = block.es === size;
  // A block already read at this element size, with nothing left to do to it.
  // The common case by far: `RawVecInner` stores its buffer as a `*mut u8` and
  // casts it back on every single access.
  if (same && !(block.fresh && block.zeroed)) return p;
  if (!same) {
    const isU64 = size === 8 && typeof mk === "function" && typeof mk() === "bigint";
    if (block.es === 1 && (block.bytes % size !== 0 || p.off !== 0 || (!block.fresh && isU64))) {
      // Heterogeneous byte block (e.g. `hashbrown`'s buckets + control bytes in one
      // allocation): keep byte granularity and hand out a strided view.
      block.hetero = true;
      block.fresh = false;
      return globalThis.__rt._strided(p.buf, p.off, size, isU64);
    }
    if (!block.fresh) {
      throw new Error(
        "rustc_codegen_js: this heap block already holds " + block.es +
          "-byte elements, so it cannot be read as " + size + "-byte ones",
      );
    }
    if (block.bytes % size !== 0) {
      throw new Error(
        "rustc_codegen_js: a heap block of " + block.bytes +
          " bytes is not a whole number of " + size + "-byte elements",
      );
    }
  }
  const byte_off = p.off * block.es;
  if (byte_off % size !== 0) {
    throw new Error(
      "rustc_codegen_js: byte offset " + byte_off + " is not a multiple of " +
        size + ", so it does not name an element",
    );
  }
  const length = block.bytes / size;
  if (!same) {
    p.buf.length = length;
    block.es = size;
  }
  block.fresh = false;
  // A zeroed block holds zero *bytes*, and a zero element is not always the
  // number 0: it is `false` for a `bool`, `{ TAG: "None" }` for a niched
  // `None`, `{ x: 0, y: 0 }` for a struct. Only the compiler knows which, so the cast
  // hands over a factory. This runs even when the element size did not change,
  // which is what `vec![false; n]` needs -- a `bool` is one byte too.
  if (block.zeroed) {
    if (mk === null || mk === undefined) {
      throw new Error(
        "rustc_codegen_js: a zeroed heap block cannot be read as " + size +
          "-byte elements, because this backend cannot spell a zero one",
      );
    }
    for (let i = 0; i < length; i++) p.buf[i] = mk();
  }
  return same ? p : { buf: p.buf, off: byte_off / size };
};

// retype(p, size, mk): the fill half of `unscale`, for a cast that needs no
// re-keying because the element size did not change.
//
// The identity for every pointer that is not a **fresh zeroed heap block**. That
// block is the one case a same-size cast still has to act on: a block is born
// byte granular, so a one byte element is read at the size the block already
// has, and the zero bytes `alloc_zeroed` left are not the zero of every one byte
// type. `vec![false; n]` is the whole of it.
globalThis.__rt.retype = (p, size, mk) => {
  if (p === null || typeof p !== "object" || p.sc !== undefined) return p;
  const block = globalThis.__rt._heap_block(p.buf);
  if (block === undefined || !block.fresh || !block.zeroed) return p;
  return globalThis.__rt._retype(p, block, size, mk);
};

// retype_rc(p, header_mk, tail_es, len): the block RESHAPE, which is what an
// `Rc<[T]>` or an `Arc<str>` allocates.
//
// Such a block is a header plus a run of elements -- `RcInner<[T]>` is
// `{ strong, weak, value: [T] }` -- and a JavaScript array holds one element
// type. So the block is laid out as
//
//   [ <the header record>, t0, t1, ..., t(len-1) ]
//
// element 0 being the header and the tail starting at index 1, and the side
// table remembers where the tail starts as `hdr`. Every `{ buf, off }` the
// pointer model already builds then works on the tail unchanged: it is an
// ordinary slice at offset 1.
//
// The result is the fat pointer a reference to a struct with an unsized tail is,
// `{ ptr, meta }` (CONTRACT.md, "A struct with an unsized tail"), whose `ptr` is
// the slot naming the block's start.
//
// TWO ARRIVAL STATES, because `alloc` reaches this from two directions:
//
//   * `allocate_for_slice` casts the fresh `*mut u8` to a `*mut T` FIRST, so the
//     block has already been uniformly retyped to `tail_es` and `p` is a slot
//     (or a fat slice) at offset 0;
//   * `allocate_for_ptr_in` goes through `with_metadata_of`, so the block is
//     still byte granular and `p` is the `*mut u8` it was allocated as.
//
// Both are accepted, and both are a reshape of a block nothing has written yet.
// That is the invariant, and it is CHECKED rather than assumed: the retype-once
// rule becomes "at most one uniform retype, plus at most one struct reshape
// while provably unwritten", and "provably unwritten" here means every element
// really is `undefined`.
globalThis.__rt.retype_rc = (p, header_mk, tail_es, len) => {
  const buf = p === null || typeof p !== "object" ? null : p.buf;
  if (buf === null || buf === undefined) {
    throw new Error(
      "rustc_codegen_js: a pointer with no buffer cannot be reshaped into a " +
        "header plus an unsized tail",
    );
  }
  const block = globalThis.__rt._heap_block(buf);
  if (block === undefined) {
    throw new Error(
      "rustc_codegen_js: this pointer does not name a live heap block, so it " +
        "cannot be reshaped into a header plus an unsized tail",
    );
  }
  // Already reshaped. `RcInner` is cast back out of its `*mut u8` more than
  // once on the way through `Rc::from_raw`-shaped code, and reshaping a block
  // twice would throw its header away.
  if (block.hdr !== undefined) {
    if (block.es !== tail_es) {
      throw new Error(
        "rustc_codegen_js: this heap block holds a tail of " + block.es +
          "-byte elements, so it cannot be read as one of " + tail_es +
          "-byte ones",
      );
    }
    return { ptr: { buf, off: 0 }, meta: len };
  }
  if (header_mk === null || header_mk === undefined) {
    throw new Error(
      "rustc_codegen_js: this backend cannot spell the header of a struct with " +
        "an unsized tail, so its block cannot be reshaped",
    );
  }
  for (let i = 0; i < buf.length; i++) {
    if (buf[i] !== undefined) {
      throw new Error(
        "rustc_codegen_js: this heap block has already been written, so it " +
          "cannot be reshaped into a header plus an unsized tail",
      );
    }
  }
  buf.length = 1 + len;
  buf[0] = header_mk();
  block.es = tail_es;
  block.hdr = 1;
  block.fresh = false;
  return { ptr: { buf, off: 0 }, meta: len };
};

// _register(buf, bytes, zeroed): a new block, and the pointer to its start.
globalThis.__rt._register = (buf, bytes, zeroed) => {
  globalThis.__rt._blocks.set(buf, { bytes, es: 1, fresh: true, zeroed });
  return { buf, off: 0 };
};

// alloc(size, align): `__rust_alloc`. The alignment is accepted and ignored --
// there are no addresses to align in a value model, and the guarantees the
// pointer model makes about `addr` are documented in CONTRACT.md.
//
// A zero sized allocation never reaches here: `Layout` of a ZST is handled in
// `alloc` itself, which hands back a dangling pointer.
globalThis.__rt.alloc = (size, align) =>
  globalThis.__rt._register(new Array(size), size, false);

// alloc_zeroed(size, align): `__rust_alloc_zeroed`. The bytes really are zero,
// which is what `vec![0; n]` and `vec![false; n]` read back; the block also
// remembers that it was zeroed, so a later retype refills it at the new element
// size rather than leaving bytes where elements belong.
globalThis.__rt.alloc_zeroed = (size, align) =>
  globalThis.__rt._register(new Array(size).fill(0), size, true);

// dealloc(ptr, size, align): `__rust_dealloc`. The block is unregistered and
// poisoned: emptying the array makes every stale pointer into it read
// `undefined` rather than the value it used to hold, and the `_freed` set turns
// a later cast through that pointer into a refusal that says so.
globalThis.__rt.dealloc = (p, size, align) => {
  if (p !== null && typeof p === "object" && p.ptr !== undefined && p.buf === undefined) {
    p = p.ptr;
  }
  if (typeof p === "number") {
    if ((p & 0x80000000) !== 0) p = globalThis.__rt.from_handle(p);
    else return globalThis.__rt.lin_dealloc(p, size, align);
  }
  const buf = p === null || typeof p !== "object" ? null : p.buf;
  if (buf instanceof Uint8Array) {
    return globalThis.__rt.lin_dealloc(p.off, size, align);
  }
  const block = buf === null ? undefined : globalThis.__rt._blocks.get(buf);
  if (block === undefined) {
    throw new Error(
      "rustc_codegen_js: this pointer does not name a live heap block, so it " +
        "cannot be deallocated",
    );
  }
  globalThis.__rt._blocks.delete(buf);
  globalThis.__rt._freed.add(buf);
  buf.length = 0;
  if (block.linear !== undefined) {
    globalThis.__rt.lin_dealloc(block.linear, size, align);
  }
};

// realloc(ptr, size, align, new_size): `__rust_realloc`, in place.
//
// The block keeps its identity, which is the whole point: a JavaScript array
// grows and shrinks without moving, so every pointer already derived from it
// stays valid and there is nothing to copy. The new length is in elements at
// whatever size the block currently holds, so a `Vec<i32>` that has already
// been retyped grows by whole `i32`s.
globalThis.__rt.realloc = (p, size, align, new_size) => {
  if (p !== null && typeof p === "object" && p.ptr !== undefined && p.buf === undefined) {
    p = p.ptr;
  }
  if (typeof p === "number") {
    if ((p & 0x80000000) !== 0) p = globalThis.__rt.from_handle(p);
    else return globalThis.__rt.lin_realloc(p, size, align, new_size);
  }
  const buf = p === null || typeof p !== "object" ? null : p.buf;
  if (buf instanceof Uint8Array) {
    return globalThis.__rt.lin_realloc(p.off, size, align, new_size);
  }
  const block = buf === null ? undefined : globalThis.__rt._heap_block(buf);
  if (block === undefined) {
    throw new Error(
      "rustc_codegen_js: this pointer does not name a live heap block, so it " +
        "cannot be reallocated",
    );
  }
  if (block.linear !== undefined) {
    globalThis.__rt._blocks.delete(buf);
    buf.length = 0;
    return globalThis.__rt.lin_realloc(block.linear, size, align, new_size);
  }
  if (new_size % block.es !== 0) {
    throw new Error(
      "rustc_codegen_js: a heap block of " + new_size +
        " bytes is not a whole number of " + block.es + "-byte elements",
    );
  }
  block.bytes = new_size;
  buf.length = new_size / block.es;
  return { buf, off: p.off };
};

// alloc_error(size, align): `__rust_alloc_error_handler`. Diverging, and there
// is nothing better to do: a JavaScript array does not run out before the
// engine does.
globalThis.__rt.alloc_error = (size, align) => {
  throw new Error(
    "rustc_codegen_js: memory allocation of " + size + " bytes failed",
  );
};

// ---------------------------------------------------------------------------
