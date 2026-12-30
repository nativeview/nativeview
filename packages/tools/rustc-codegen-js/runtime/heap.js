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

// Only the alignment is a wasm32 power of two. Keep all byte counts as
// Numbers so rounding past 2^31 does not produce a negative size.
globalThis.__rt._alignment = (align) => {
  if (!Number.isInteger(align) || align <= 0 || align > 0x80000000 || (align & (align - 1))) {
    throw new RangeError("rustc_codegen_js: invalid dynamic alignment " + align);
  }
  return align;
};
globalThis.__rt.align_up = (size, align) => Math.ceil(size / globalThis.__rt._alignment(align)) * align;

globalThis.__rt._dyn_offset = (meta, prefix) => globalThis.__rt.align_up(prefix, meta[2]);
globalThis.__rt.dyn_size = (meta, prefix, align, tailSize = meta[1]) => {
  const offset = globalThis.__rt._dyn_offset(meta, prefix);
  const a = Math.max(globalThis.__rt._alignment(align), meta[2]);
  return Math.ceil((offset + tailSize) / a) * a;
};

globalThis.__rt.dyn_tail = (ptr, meta, prefix, align, tailSize = meta[1]) => {
  // Reattaching metadata to an existing pointer must never reset live fields.
  // Only an untouched allocator block needs an initial record for header writes.
  const block = ptr && ptr.off === 0 && globalThis.__rt._heap_block(ptr.buf);
  if (block && block.fresh && block.linear === undefined) {
    const bytes = globalThis.__rt.dyn_size(meta, prefix, align, tailSize);
    if (bytes > block.bytes || block.zeroed || ptr.buf.some(v => v !== undefined)) {
      throw new Error("rustc_codegen_js: invalid or initialized allocation for a dynamic tail");
    }
    const record = {};
    ptr.buf.length = 1;
    ptr.buf[0] = record;
    block.fresh = false;
    // A record has no uniform element stride, even when it occupies one byte.
    block.es = 0;
    block.dynOffset = globalThis.__rt._dyn_offset(meta, prefix);
    block.dynAlign = Math.max(align, meta[2]);
    block.dynSize = tailSize;
    globalThis.__rt._boxes.set(record, ptr);
  }
  return { ptr, meta };
};

// An erased receiver can be byte-backed even when the owner and its reference
// counts use JS slots. Keep the receiver's bytes at their real aligned offset.
// The reverse index lives exactly as long as the owning allocation.
globalThis.__rt._dyn_headers = new Map();
globalThis.__rt._copy_dyn_linear = (dst, src, count) => {
  if (typeof dst?.off !== "string") return false;
  if (typeof src !== "number") {
    if (!src?.buf || src.buf !== globalThis.__rt.U8) return false;
    src = src.off;
  }
  const slot = globalThis.__rt._boxes.get(dst.buf);
  const block = slot && globalThis.__rt._heap_block(slot.buf);
  if (!block || block.dynKey !== dst.off) return false;
  if (count !== block.dynSize || (dst.bo | 0) !== 0) {
    throw new Error("rustc_codegen_js: partial copy into a dynamic tail");
  }
  if (block.dynBase === undefined) {
    block.dynBase = globalThis.__rt.lin_alloc(block.bytes, block.dynAlign);
    globalThis.__rt._dyn_headers.set(block.dynBase, slot);
  }
  globalThis.__rt.lin_copy(block.dynBase + block.dynOffset, src, count);
  return true;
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
  if (p !== null && typeof p === "object" && p.ptr !== undefined && p.meta !== undefined && p.buf === undefined) {
    p = p.ptr;
  }
  if (typeof p === "number") {
    if ((p & 0x80000000) !== 0) {
      p = globalThis.__rt.from_handle(p);
    } else if (p >= globalThis.__rt._ADDR_BASE) {
      const base = (p & ~4095) >>> 0;
      const resolved = globalThis.__rt._addrToBuf.get(base);
      if (resolved !== undefined) {
        globalThis.__rt._addrToBuf.delete(base);
        p = { buf: resolved, off: p - base };
      } else {
        return;
      }
    } else {
      return globalThis.__rt.lin_dealloc(p, size, align);
    }
  }
  if (p !== null && typeof p === "object" && p.buf === undefined) {
    const boxed = globalThis.__rt._boxes.get(p);
    if (boxed !== undefined) {
      globalThis.__rt._boxes.delete(p);
      p = boxed;
    }
  }
  const buf = p === null || typeof p !== "object" ? null : p.buf;
  if (buf !== null && ArrayBuffer.isView(buf) && globalThis.__rt.U8 && buf.buffer === globalThis.__rt.U8.buffer) {
    return globalThis.__rt.lin_dealloc((p.off * buf.BYTES_PER_ELEMENT) >>> 0, size, align);
  }
  const block = buf === null ? undefined : globalThis.__rt._blocks.get(buf);
  if (block !== undefined) {
    globalThis.__rt._blocks.delete(buf);
    globalThis.__rt._freed.add(buf);
    if (Array.isArray(buf)) buf.length = 0;
    if (block.dynBase !== undefined) {
      globalThis.__rt._dyn_headers.delete(block.dynBase);
      globalThis.__rt.lin_dealloc(block.dynBase, block.bytes, block.dynAlign);
    } else if (block.linear !== undefined) {
      globalThis.__rt.lin_dealloc(block.linear, size, align);
    }
    return;
  }
  if (buf !== null && buf !== undefined && buf._strMemo) return;
  if (Array.isArray(buf) && !globalThis.__rt._freed.has(buf)) {
    if (globalThis.__rt._dangling_of.has(buf)) return;
    globalThis.__rt._freed.add(buf);
    buf.length = 0;
    return;
  }
  throw new Error(
    "rustc_codegen_js: this pointer does not name a live heap block, so it " +
      "cannot be deallocated",
  );
};

// realloc(ptr, size, align, new_size): `__rust_realloc`, in place.
//
// The block keeps its identity, which is the whole point: a JavaScript array
// grows and shrinks without moving, so every pointer already derived from it
// stays valid and there is nothing to copy. The new length is in elements at
// whatever size the block currently holds, so a `Vec<i32>` that has already
// been retyped grows by whole `i32`s.
globalThis.__rt.realloc = (p, size, align, new_size) => {
  if (p !== null && typeof p === "object" && p.ptr !== undefined && p.meta !== undefined && p.buf === undefined) {
    p = p.ptr;
  }
  if (typeof p === "number") {
    if ((p & 0x80000000) !== 0) {
      p = globalThis.__rt.from_handle(p);
    } else if (p >= globalThis.__rt._ADDR_BASE) {
      const base = (p & ~4095) >>> 0;
      const resolved = globalThis.__rt._addrToBuf.get(base);
      if (resolved !== undefined) p = { buf: resolved, off: p - base };
      else return globalThis.__rt.lin_realloc(p, size, align, new_size);
    } else {
      return globalThis.__rt.lin_realloc(p, size, align, new_size);
    }
  }
  const buf = p === null || typeof p !== "object" ? null : p.buf;
  if (buf !== null && ArrayBuffer.isView(buf) && globalThis.__rt.U8 && buf.buffer === globalThis.__rt.U8.buffer) {
    return globalThis.__rt.lin_realloc((p.off * buf.BYTES_PER_ELEMENT) >>> 0, size, align, new_size);
  }
  const block = buf === null ? undefined : globalThis.__rt._heap_block(buf);
  if (block === undefined) {
    if (Array.isArray(buf) && !globalThis.__rt._freed.has(buf)) {
      const es = size > 0 && buf.length > 0 ? size / buf.length : 1;
      buf.length = es > 0 ? new_size / es : new_size;
      return { buf, off: p.off };
    }
    throw new Error(
      "rustc_codegen_js: this pointer does not name a live heap block, so it " +
        "cannot be reallocated",
    );
  }
  if (block.linear !== undefined) {
    globalThis.__rt._blocks.delete(buf);
    if (Array.isArray(buf)) buf.length = 0;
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

// ---------------------------------------------------------------------------
// JS-native Vec / RawVec storage (`rcgjs.vec.*` markers)
// ---------------------------------------------------------------------------

globalThis.__rt.vec_ptr = (p) =>
  typeof p === "number" && p > 0 && p < 4096 ? globalThis.__rt._dangling(p) : p;

globalThis.__rt.vec_alloc = (cap) => ({ buf: new Array(cap), off: 0 });

globalThis.__rt.vec_alloc_zeroed = (cap, mk) => {
  const a = new Array(cap);
  if (typeof mk === "function") {
    for (let i = 0; i < cap; i++) a[i] = mk();
  } else if (mk === null || mk === undefined) {
    throw new Error(
      "rustc_codegen_js: a zeroed Vec cannot be allocated because this backend cannot spell a zero element",
    );
  } else {
    a.fill(mk);
  }
  return { buf: a, off: 0 };
};

globalThis.__rt.vec_realloc = (p, old_cap, new_cap, elem_size, align) => {
  if (old_cap === 0) return { buf: new Array(new_cap), off: 0 };
  if (typeof p === "number") {
    if ((p & 0x80000000) !== 0) {
      p = globalThis.__rt.from_handle(p);
    } else if (p >= globalThis.__rt._ADDR_BASE) {
      const base = (p & ~4095) >>> 0;
      const b = globalThis.__rt._addrToBuf.get(base);
      if (b !== undefined) p = { buf: b, off: ((p - base) / (elem_size || 1)) | 0 };
    } else if (p >= 4096) {
      return globalThis.__rt.lin_realloc(p, old_cap * elem_size, align, new_cap * elem_size);
    } else {
      return { buf: new Array(new_cap), off: 0 };
    }
  }
  if (p === null || typeof p !== "object" || p.buf === undefined) {
    return { buf: new Array(new_cap), off: 0 };
  }
  if (globalThis.__rt._dangling_of.has(p.buf)) {
    return { buf: new Array(new_cap), off: 0 };
  }
  if (ArrayBuffer.isView(p.buf) && globalThis.__rt.U8 && p.buf.buffer === globalThis.__rt.U8.buffer) {
    const addr = (p.off * p.buf.BYTES_PER_ELEMENT) >>> 0;
    const next = globalThis.__rt.lin_realloc(addr, old_cap * elem_size, align, new_cap * elem_size);
    return { buf: globalThis.__rt.U8, off: next };
  }
  const blk = globalThis.__rt._blocks.get(p.buf);
  if (blk !== undefined) {
    if (blk.linear !== undefined) {
      globalThis.__rt._blocks.delete(p.buf);
      if (Array.isArray(p.buf)) p.buf.length = 0;
      return globalThis.__rt.lin_realloc(blk.linear, old_cap * elem_size, align, new_cap * elem_size);
    }
    blk.bytes = new_cap * elem_size;
    blk.es = elem_size;
    blk.fresh = false;
  }
  p.buf.length = new_cap;
  return { buf: p.buf, off: p.off };
};

globalThis.__rt.vec_dealloc = (p, cap, elem_size, align) => {
  if (cap === 0) return;
  if (typeof p === "number") {
    if ((p & 0x80000000) !== 0) {
      p = globalThis.__rt.from_handle(p);
    } else if (p >= globalThis.__rt._ADDR_BASE) {
      const base = (p & ~4095) >>> 0;
      const b = globalThis.__rt._addrToBuf.get(base);
      if (b !== undefined) {
        globalThis.__rt._addrToBuf.delete(base);
        p = { buf: b, off: 0 };
      } else {
        return;
      }
    } else if (p >= 4096) {
      return globalThis.__rt.lin_dealloc(p, cap * elem_size, align);
    } else {
      return;
    }
  }
  if (p === null || typeof p !== "object" || p.buf === undefined) return;
  if (ArrayBuffer.isView(p.buf) && globalThis.__rt.U8 && p.buf.buffer === globalThis.__rt.U8.buffer) {
    return globalThis.__rt.lin_dealloc((p.off * p.buf.BYTES_PER_ELEMENT) >>> 0, cap * elem_size, align);
  }
  if (globalThis.__rt._dangling_of.has(p.buf)) return;
  const blk = globalThis.__rt._blocks.get(p.buf);
  if (blk !== undefined) {
    globalThis.__rt._blocks.delete(p.buf);
    globalThis.__rt._freed.add(p.buf);
    if (blk.linear !== undefined) {
      globalThis.__rt.lin_dealloc(blk.linear, cap * elem_size, align);
    }
  }
  if (Array.isArray(p.buf)) p.buf.length = 0;
};

globalThis.__rt.vec_from_raw = (p, cap, elem_size, kind) => {
  if (typeof p === "number") {
    if ((p & 0x80000000) !== 0) return globalThis.__rt.from_handle(p);
    if (p >= globalThis.__rt._ADDR_BASE) {
      const base = (p & ~4095) >>> 0;
      const b = globalThis.__rt._addrToBuf.get(base);
      if (b !== undefined) {
        return { buf: b, off: elem_size > 0 ? ((p - base) / elem_size) | 0 : 0 };
      }
    }
    if (cap === 0 || p < 4096) {
      return globalThis.__rt._dangling(p > 0 && p < 4096 ? p : 1);
    }
    const a = new Array(cap);
    const rt = globalThis.__rt;
    const dv = rt.DV;
    const stride = elem_size || 1;
    for (let i = 0; i < cap; i++) {
      const o = (p + i * stride) >>> 0;
      if (kind === "u8" || !kind) a[i] = rt.U8[o];
      else if (kind === "i8") a[i] = dv.getInt8(o);
      else if (kind === "bool") a[i] = rt.U8[o] !== 0;
      else if (kind === "u16") a[i] = dv.getUint16(o, true);
      else if (kind === "i16") a[i] = dv.getInt16(o, true);
      else if (kind === "u32") a[i] = dv.getUint32(o, true);
      else if (kind === "i32") a[i] = dv.getInt32(o, true);
      else if (kind === "f32") a[i] = dv.getFloat32(o, true);
      else if (kind === "f64") a[i] = dv.getFloat64(o, true);
      else if (kind === "u64") a[i] = dv.getBigUint64(o, true);
      else if (kind === "i64") a[i] = dv.getBigInt64(o, true);
      else a[i] = rt.U8[o];
    }
    if (rt.lin_is_live(p)) rt.lin_dealloc(p, cap * stride, 1);
    return { buf: a, off: 0 };
  }
  if (p !== null && typeof p === "object" && p.buf !== undefined) {
    if (ArrayBuffer.isView(p.buf) && globalThis.__rt.U8 && p.buf.buffer === globalThis.__rt.U8.buffer) {
      const addr = (p.off * p.buf.BYTES_PER_ELEMENT) >>> 0;
      return globalThis.__rt.vec_from_raw(addr, cap, elem_size, kind);
    }
    return p;
  }
  return p;
};

globalThis.__rt.vec_clear_slot = (p) => {
  if (p !== null && typeof p === "object" && Array.isArray(p.buf)) {
    p.buf[p.off] = undefined;
  }
};

// ---------------------------------------------------------------------------
// Fast JS-native Box::new and Rc/Arc::from_raw (`rcgjs.box.*` / `rcgjs.rc.*`)
// ---------------------------------------------------------------------------

globalThis.__rt._rc_of = new WeakMap();

globalThis.__rt.box_new = (x) => {
  const slot = { buf: [x], off: 0 };
  if (x !== null && typeof x === "object") {
    globalThis.__rt._boxes.set(x, slot);
    if ("strong" in x && "weak" in x) {
      const payload = "value" in x ? x.value : ("data" in x ? x.data : undefined);
      if (payload !== null && typeof payload === "object") {
        globalThis.__rt._rc_of.set(payload, slot);
      }
    }
  }
  return slot;
};

globalThis.__rt.rc_from_raw = (p, offset) => {
  if (typeof p === "number") {
    if ((p & 0x80000000) !== 0) p = globalThis.__rt.from_handle(p);
    else {
      const base = (p - (offset >>> 0)) >>> 0;
      return globalThis.__rt._dyn_headers.get(base) ?? base;
    }
  }
  if (p === null || typeof p !== "object") return p;
  if (p.ptr !== undefined && p.buf === undefined) {
    const inner = globalThis.__rt.rc_from_raw(p.ptr, offset);
    return { ptr: inner, meta: p.meta };
  }
  if (globalThis.__rt.U8 !== undefined && p.buf === globalThis.__rt.U8) {
    const addr = ((p.off >>> 0) - (offset >>> 0)) >>> 0;
    return p.len !== undefined ? { ptr: addr, meta: p.len } : addr;
  }
  if (p.len !== undefined && Array.isArray(p.buf) && p.off === 1) {
    return { ptr: { buf: p.buf, off: 0 }, meta: p.len };
  }
  if (p.buf !== undefined && (p.off === "value" || p.off === "data")) {
    return globalThis.__rt.box(p.buf);
  }
  const byPayload = globalThis.__rt._rc_of.get(p);
  if (byPayload !== undefined) return byPayload;
  if (p.buf !== undefined) return p;
  return globalThis.__rt.box(p);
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
