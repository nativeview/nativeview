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

// _is_behind_header(p, block): whether the byte `p` is to come after the only element of the block that was
// written, which is a header with something else behind it (`ThinVec`). It is at the same place when the
// block is laid out by the byte.
globalThis.__rt._is_behind_header = ({ buf, off }, block) =>
  block !== undefined && block.es > 1 && off >= block.es && buf.every((v, i) => i === 0 || v === undefined);

// _retype(p, block, size, mk, kind): the heap arm of `unscale`. `kind` is what the block
// holds from then on, if the element has one.
//
// Asking for the size the block already holds is the common case and is free --
// `RawVecInner` stores its buffer as a `*mut u8` and casts it back on every
// single access, so this runs once per element read. Asking for a *different*
// size is the retype, and it is allowed only while the block is fresh, only
// when the byte capacity is a whole number of elements, and only from the start.
//
// Everything else is a block that holds more than one type, or is read as another:
// values of a known kind are converted by a view, and the rest is laid out by the byte
// (`_strided`). `p` points to bytes, so it counts them, whatever the block holds by now.
globalThis.__rt._retype = (p, block, size, mk, kind, leaves) => {
  const rt = globalThis.__rt;
  if (block.linear !== undefined) {
    return (block.linear + (p.off | 0)) >>> 0;
  }
  const at = p.off;
  const same = block.es === size;
  if (same && !block.fresh && (at === 0 || size === 1) &&
      (kind === undefined || block.kind === undefined || rt._same_kind(block.kind, kind))) {
    if (block.leaves === undefined && leaves !== undefined) {
      block.leaves = leaves;
      rt._retyped?.(p.buf, size, block.kind, leaves);
    }
    return p;
  }
  const isU64 = size === 8 && (kind === undefined || kind === "u64") && typeof mk === "function" && typeof mk() === "bigint";
  if (block.hetero) return rt._strided(p.buf, at, size, isU64);
  if (block.fresh && (block.zeroed || p.buf.every((v) => v === undefined)) &&
      (same || (at === 0 && block.bytes % size === 0))) {
    const length = block.bytes / size;
    p.buf.length = length;
    block.es = size;
    block.fresh = false;
    block.kind = kind;
    block.leaves = leaves;
    rt._retyped?.(p.buf, size, kind, leaves);
    // A zeroed block holds zero *bytes*, and a zero element is not always the
    // number 0: it is `false` for a `bool`, `{ TAG: "None" }` for a niched
    // `None`, `{ x: 0, y: 0 }` for a struct. Only the compiler knows which, so the cast
    // hands over a factory. This runs even when the element size did not change,
    // which is what `vec![false; n]` needs -- a `bool` is one byte too.
    if (block.zeroed) {
      if (typeof mk !== "function") {
        throw new Error(
          "rustc_codegen_js: a zeroed heap block cannot be read as " + size +
            "-byte elements, because this backend cannot spell a zero one",
        );
      }
      for (let i = 0; i < length; i++) p.buf[i] = mk();
    }
    return p;
  }
  // Values of a known kind, read as themselves or as another.
  const held = block.kind ?? (block.es === 1 ? "u8" : undefined);
  if (kind !== undefined && held !== undefined && !(isU64 && block.es === 1)) {
    block.fresh = false;
    if (block.kind === undefined) block.kind = held;
    return rt._typed_slot({ buf: p.buf, key: undefined, kind: held, size: block.es, at }, kind);
  }
  if (same && at % size === 0) return { buf: p.buf, off: at / size };
  if (rt._is_behind_header(p, block)) {
    p.buf.length = block.bytes;
    block.es = 1;
  }
  if (block.es !== 1) {
    throw new Error(
      "rustc_codegen_js: this heap block already holds " + block.es +
        "-byte elements, so it cannot be read as " + size + "-byte ones",
    );
  }
  // Buckets and control bytes in one allocation (`hashbrown`), or that header.
  block.hetero = true;
  block.fresh = false;
  rt._retyped?.(p.buf, 1, undefined);
  return rt._strided(p.buf, at, size, isU64);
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
//
// `path` leads from the header record to a header nested in its tail (`Header<Header<str>>`),
// and further in. A reference to one of those is the record alone, so each is told where
// the elements it ends in are.
//
// A block that is already in linear memory has its fields where Rust has them, and nothing to
// reshape.
globalThis.__rt.retype_rc = (p, header_mk, tail_es, len, path) => {
  const addr = globalThis.__rt.lin_addr(p);
  if (addr >= 0) return { ptr: addr, meta: len };
  const buf = p === null || typeof p !== "object" ? null : globalThis.__rt._underlying(p).buf;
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
  let record = (buf[0] = header_mk());
  if (path !== undefined) {
    for (const key of path) globalThis.__rt._tail_home.set((record = record[key]), { buf, off: 1 });
  }
  block.es = tail_es;
  block.kind = undefined;
  block.hetero = false;
  block.hdr = 1;
  block.fresh = false;
  globalThis.__rt._retyped?.(buf, undefined, undefined);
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
    globalThis.__rt._retyped?.(ptr.buf, undefined, undefined);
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
  if (dst === null || typeof dst !== "object" || dst.off === undefined) return false;
  src = globalThis.__rt.lin_addr(src);
  if (src < 0) return false;
  const { buf, key, at } = globalThis.__rt._place(dst, 1);
  const slot = key === undefined ? undefined : globalThis.__rt._valid_box(buf);
  const block = slot && globalThis.__rt._heap_block(slot.buf);
  if (!block || block.dynKey !== key) return false;
  if (count !== block.dynSize || at !== 0) {
    throw new Error("rustc_codegen_js: partial copy into a dynamic tail");
  }
  if (block.dynBase === undefined) {
    block.dynBase = globalThis.__rt.lin_alloc(block.bytes, block.dynAlign);
    globalThis.__rt._dyn_headers.set(block.dynBase, slot);
  }
  globalThis.__rt.lin_copy(block.dynBase + block.dynOffset, src, count);
  return true;
};

// _register(buf, bytes, align, zeroed): a new block, and the pointer to its start.
globalThis.__rt._register = (buf, bytes, align, zeroed) => {
  globalThis.__rt._blocks.set(buf, { bytes, align, es: 1, fresh: true, zeroed });
  return { buf, off: 0 };
};

// alloc(size, align): `__rust_alloc`. The alignment is for the address, if somebody asks for one (`addr`).
//
// A zero sized allocation never reaches here: `Layout` of a ZST is handled in
// `alloc` itself, which hands back a dangling pointer.
globalThis.__rt.alloc = (size, align) =>
  globalThis.__rt._register(new Array(size), size, align, false);

// alloc_zeroed(size, align): `__rust_alloc_zeroed`. The bytes really are zero,
// which is what `vec![0; n]` and `vec![false; n]` read back; the block also
// remembers that it was zeroed, so a later retype refills it at the new element
// size rather than leaving bytes where elements belong.
globalThis.__rt.alloc_zeroed = (size, align) =>
  globalThis.__rt._register(new Array(size).fill(0), size, align, true);

// _resolve(p, size): the slot a bare number names when it is a handle or a synthetic
// address (see `addr`), counted in `size`-byte elements, and the values under a recast.
// A linear address, null and a dangling pointer stay the numbers they are, and so does
// an address of nothing.
globalThis.__rt._resolve = (p, size) =>
  globalThis.__rt._underlying(globalThis.__rt.from_addr(globalThis.__rt.from_handle(p), size));

// _retire(buf): takes a block out of the heap, and answers with its record. The block
// is poisoned: emptying the array makes every stale pointer into it read `undefined`
// rather than the value it used to hold, and the `_freed` set turns a later cast
// through that pointer into a refusal that says so.
globalThis.__rt._retire = (buf) => {
  const block = globalThis.__rt._blocks.get(buf);
  globalThis.__rt._blocks.delete(buf);
  globalThis.__rt._freed.add(buf);
  globalThis.__rt._vacate(buf);
  if (Array.isArray(buf)) {
    // A promoted block was a mirror of its linear memory until now (`to_linear`).
    // `_freed.add(buf)` and `buf.length = 0` invalidate any `_boxes` entries for `buf` in O(1) via `_valid_box`.
    if (block?.linear !== undefined) Object.setPrototypeOf(buf, Array.prototype);
    buf.length = 0;
  }
  return block;
};

const outerBoxBuf = (buf, off, rt = globalThis.__rt) => {
  if (!buf || (off !== 0 && off !== undefined) || rt._blocks.has(buf)) return undefined;
  const o = rt._valid_box(buf);
  return o?.off === 0 && Array.isArray(o.buf) && !rt._boxed.has(o.buf) && !rt._freed.has(o.buf) && (rt._blocks.has(o.buf) || o.buf.length === 1) ? o.buf : undefined;
};

// dealloc(ptr, size, align): `__rust_dealloc`.
globalThis.__rt.dealloc = (p, size, align) => {
  if (p !== null && typeof p === "object" && p.ptr !== undefined && p.meta !== undefined && p.buf === undefined) {
    p = p.ptr;
  }
  p = globalThis.__rt._resolve(p, 1);
  if (typeof p === "number") {
    // A synthetic address nothing is registered at any more names nothing to free.
    if (p < globalThis.__rt._ADDR_BASE) globalThis.__rt.lin_dealloc(p, size, align);
    return;
  }
  if (p !== null && typeof p === "object" && p.buf === undefined) {
    const boxed = globalThis.__rt._valid_box(p);
    if (boxed !== undefined) {
      globalThis.__rt._boxes.delete(p);
      p = boxed;
    }
  }
  let buf = p === null || typeof p !== "object" ? null : p.buf, innerBuf;
  const ob = outerBoxBuf(buf, p?.off);
  if (ob !== undefined) { innerBuf = buf; buf = ob; }
  if (buf !== null && globalThis.__rt._blocks.has(buf)) {
    globalThis.__rt._free_promoted?.(buf);
    if (innerBuf !== undefined) { globalThis.__rt._free_promoted?.(innerBuf); globalThis.__rt._retire(innerBuf); }
    const block = globalThis.__rt._retire(buf);
    if (block.dynBase !== undefined) {
      globalThis.__rt._dyn_headers.delete(block.dynBase);
      globalThis.__rt.lin_dealloc(block.dynBase, block.bytes, block.dynAlign);
    } else if (block.linear !== undefined && globalThis.__rt.lin_is_live(block.linear)) {
      globalThis.__rt.lin_dealloc(block.linear, size, align);
    }
    return;
  }
  const addr = globalThis.__rt.lin_addr(p);
  if (addr >= 0) return globalThis.__rt.lin_dealloc(addr, size, align);
  if (buf !== null && buf !== undefined && buf._strShared !== undefined) return;
  if (Array.isArray(buf) && !globalThis.__rt._freed.has(buf)) {
    if (!globalThis.__rt._dangling_of.has(buf)) {
      globalThis.__rt._free_promoted?.(buf);
      if (innerBuf !== undefined) { globalThis.__rt._free_promoted?.(innerBuf); globalThis.__rt._retire(innerBuf); }
      globalThis.__rt._retire(buf);
    }
    return;
  }
  throw new Error("rustc_codegen_js: this pointer does not name a live heap block, so it cannot be deallocated");
};

// realloc(ptr, size, align, new_size): `__rust_realloc`, in place.
//
// The block keeps its identity, which is the whole point: a JavaScript array
// grows and shrinks without moving, so every pointer already derived from it
// stays valid and there is nothing to copy. The new length is in elements at
// whatever size the block currently holds, so a `Vec<i32>` that has already
// been retyped grows by whole `i32`s. A pointer to the bytes of those stays one.
const installLazySnap = (arr, idx, snap, rebox) => {
  let cur;
  const get = () => {
    if (cur === undefined) {
      const rt = globalThis.__rt;
      rt.lin_init();
      const sp = rt.sp, tmp = rt.sp_alloc(snap.unit, 8);
      rt.U8.set(snap.raw, tmp);
      cur = rt._addr_views.materializeElem(snap.leaves, tmp, () => {});
      rt.sp_restore(sp);
      Object.defineProperty(arr, idx, { value: cur, writable: true, enumerable: true, configurable: true });
      if (rebox && cur !== null && typeof cur === "object") rt._boxes.set(cur, { buf: arr, off: idx });
    }
    return cur;
  };
  get._peek = () => cur;
  get._snap = () => (cur === undefined ? snap : undefined);
  Object.defineProperty(arr, idx, {
    enumerable: true, configurable: true, get,
    set: (v) => { cur = v; Object.defineProperty(arr, idx, { value: v, writable: true, enumerable: true, configurable: true }); },
  });
};

const copyPromotedSlot = (src, srcIdx, dst, dstIdx, rebox) => {
  const d = Object.getOwnPropertyDescriptor(src, srcIdx);
  if (d === undefined) return;
  if ("value" in d) {
    const v = (dst[dstIdx] = globalThis.__rt._own(d.value));
    if (rebox && v !== null && typeof v === "object") globalThis.__rt._boxes.set(v, { buf: dst, off: dstIdx });
    return;
  }
  if (d.get === undefined) return;
  if (d.get._peek !== undefined) {
    const cur = d.get._peek();
    if (cur !== undefined) {
      const v = (dst[dstIdx] = globalThis.__rt._own(cur));
      if (rebox && v !== null && typeof v === "object") globalThis.__rt._boxes.set(v, { buf: dst, off: dstIdx });
    } else {
      const snap = d.get._snap?.();
      if (snap !== undefined) installLazySnap(dst, dstIdx, snap, rebox);
    }
    return;
  }
  const v = (dst[dstIdx] = globalThis.__rt._own(d.get.call(src)));
  if (rebox && v !== null && typeof v === "object") globalThis.__rt._boxes.set(v, { buf: dst, off: dstIdx });
};

globalThis.__rt.realloc = (given, size, align, new_size) => {
  let p = given;
  if (p !== null && typeof p === "object" && p.ptr !== undefined && p.meta !== undefined && p.buf === undefined) {
    p = p.ptr;
  }
  p = globalThis.__rt._resolve(p, 1);
  const buf = p === null || typeof p !== "object" ? null : p.buf;
  const block = buf === null ? undefined : globalThis.__rt._heap_block(buf);
  const addr = block === undefined ? globalThis.__rt.lin_addr(p) : -1;
  if (addr >= 0) return globalThis.__rt.lin_realloc(addr, size, align, new_size);
  const detachRealloc = (es, kind, leaves) => {
    if (es > 0 && new_size % es !== 0) throw new Error("rustc_codegen_js: a heap block of " + new_size + " bytes is not a whole number of " + es + "-byte elements");
    const newLen = es > 0 ? new_size / es : new_size;
    const nextBuf = new Array(newLen);
    const keep = Math.min(buf.length, newLen);
    for (let i = 0; i < keep; i++) copyPromotedSlot(buf, i, nextBuf, i, true);
    globalThis.__rt._free_promoted?.(buf);
    globalThis.__rt._retire(buf);
    globalThis.__rt._blocks.set(nextBuf, { bytes: new_size, align, es, fresh: false, zeroed: false, kind, leaves });
    if (es > 1 || leaves !== undefined || (kind !== undefined && kind !== "u8")) {
      return globalThis.__rt._byte_slot({ buf: nextBuf, key: undefined, size: es, kind, leaves, at: p.off * es });
    }
    return { buf: nextBuf, off: p.off };
  };
  if (block === undefined) {
    if (Array.isArray(buf) && !globalThis.__rt._freed.has(buf)) {
      const isBs = globalThis.__rt._is_byte_slot(given), isRecast = globalThis.__rt._is_recast(given);
      const outerBuf = outerBoxBuf(buf, p.off);
      const selfMeta = globalThis.__rt._range_layout?.(buf);
      const rangeMeta = selfMeta ?? (outerBuf !== undefined ? globalThis.__rt._range_layout?.(outerBuf) : undefined);
      const meta = isRecast ? globalThis.__rt._place(given) : rangeMeta;
      const kind = meta?.kind ?? rangeMeta?.kind;
      const rawLeaves = meta?.leaves ?? (meta?.kind === undefined ? rangeMeta?.leaves : undefined);
      const es = size > 0 && buf.length > 0 ? size / buf.length : 1;
      const leaves = rawLeaves !== undefined && outerBuf !== undefined && selfMeta === undefined && !isRecast
        ? (globalThis.__rt._addr_views?.elementLeaves(rawLeaves, es) ?? rawLeaves) : rawLeaves;
      const prom = globalThis.__rt._promoted_linear?.(buf) ?? (outerBuf !== undefined ? globalThis.__rt._promoted_linear?.(outerBuf) : undefined);
      const hasObj = buf.some((v) => v !== null && typeof v === "object");
      if (prom !== undefined && leaves === undefined && !hasObj && globalThis.__rt.lin_is_live(prom)) {
        if (outerBuf !== undefined) globalThis.__rt._retire(outerBuf);
        globalThis.__rt._retire(buf);
        return globalThis.__rt.lin_realloc(prom, size, align, new_size);
      }
      if (prom !== undefined || globalThis.__rt._has_promoted_linear?.(buf) || (outerBuf !== undefined && globalThis.__rt._has_promoted_linear?.(outerBuf))) {
        const res = detachRealloc(es, kind, leaves);
        if (outerBuf !== undefined) { globalThis.__rt._free_promoted?.(outerBuf); globalThis.__rt._retire(outerBuf); }
        return res;
      }
      if (es > 0 && new_size % es !== 0) throw new Error("rustc_codegen_js: a heap block of " + new_size + " bytes is not a whole number of " + es + "-byte elements");
      buf.length = es > 0 ? new_size / es : new_size;
      globalThis.__rt._blocks.set(buf, { bytes: new_size, align, es, fresh: false, zeroed: false, kind, leaves });
      globalThis.__rt._grown(buf, new_size);
      if (isBs && given.of.buf === buf && given.of.size === es && given.of.kind === kind && given.of.leaves === leaves) return given;
      if (es > 1 || leaves !== undefined || (kind !== undefined && kind !== "u8")) {
        return globalThis.__rt._byte_slot({ buf, key: undefined, size: es, kind, leaves, at: p.off * es }, isBs ? given.to : "u8");
      }
      return { buf, off: p.off };
    }
    throw new Error("rustc_codegen_js: this pointer does not name a live heap block, so it cannot be reallocated");
  }
  if (block.linear !== undefined) {
    globalThis.__rt._retire(buf);
    return globalThis.__rt.lin_realloc(block.linear, size, align, new_size);
  }
  if (globalThis.__rt._has_promoted_linear?.(buf)) {
    return detachRealloc(block.es, block.kind, block.leaves);
  }
  if (new_size % block.es !== 0) throw new Error("rustc_codegen_js: a heap block of " + new_size + " bytes is not a whole number of " + block.es + "-byte elements");
  block.bytes = new_size;
  buf.length = new_size / block.es;
  globalThis.__rt._grown(buf, new_size);
  if (globalThis.__rt._is_byte_slot(given)) {
    if (given.of.size !== block.es
        || (given.of.leaves === undefined && block.leaves !== undefined)
        || (given.of.kind === undefined && block.kind !== undefined)) {
      return globalThis.__rt._byte_slot(
        { ...given.of, size: block.es, kind: block.kind ?? given.of.kind, leaves: block.leaves ?? given.of.leaves, at: given.off },
        given.to,
      );
    }
    return given;
  }
  if (!block.fresh && (block.es > 1 || block.leaves !== undefined || (block.kind !== undefined && block.kind !== "u8"))) {
    return globalThis.__rt._byte_slot(
      { buf, key: undefined, size: block.es, kind: block.kind, leaves: block.leaves, at: p.off * block.es },
    );
  }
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

// `kind` is the element's kind, for the storage that turns out to be linear: a buffer
// handed in from JavaScript, or one that was moved there (see `to_linear`).
globalThis.__rt.vec_realloc = (p, old_cap, new_cap, elem_size, align, kind) => {
  p = globalThis.__rt._resolve(p, elem_size);
  const addr = old_cap === 0 ? -1 : globalThis.__rt.lin_addr(p);
  if (addr >= 4096) {
    if (globalThis.__rt._blocks.has(p.buf)) globalThis.__rt._retire(p.buf);
    const next = globalThis.__rt.lin_realloc(addr, old_cap * elem_size, align, new_cap * elem_size);
    return globalThis.__rt.lin_slot(next, kind);
  }
  if (old_cap === 0 || p === null || typeof p !== "object" || p.buf === undefined
      || globalThis.__rt._dangling_of.has(p.buf)) {
    return { buf: new Array(new_cap), off: 0 };
  }
  if (globalThis.__rt._has_promoted_linear?.(p.buf)) {
    const fresh = new Array(new_cap);
    const keep = Math.min(old_cap, new_cap);
    for (let i = 0; i < keep; i++) copyPromotedSlot(p.buf, p.off + i, fresh, i, false);
    globalThis.__rt._free_promoted?.(p.buf);
    if (globalThis.__rt._blocks.has(p.buf)) globalThis.__rt._retire(p.buf);
    else globalThis.__rt._vacate(p.buf);
    return { buf: fresh, off: 0 };
  }
  const blk = globalThis.__rt._blocks.get(p.buf);
  if (blk !== undefined) {
    blk.bytes = new_cap * elem_size;
    blk.es = elem_size;
    blk.fresh = false;
  }
  p.buf.length = new_cap;
  globalThis.__rt._grown(p.buf, new_cap * elem_size);
  return { buf: p.buf, off: p.off };
};

globalThis.__rt.vec_dealloc = (p, cap, elem_size, align) => {
  if (cap === 0) return;
  p = globalThis.__rt._resolve(p, elem_size);
  const addr = globalThis.__rt.lin_addr(p);
  if (addr >= 4096 && addr < globalThis.__rt._ADDR_BASE) globalThis.__rt.lin_dealloc(addr, cap * elem_size, align);
  if (p === null || typeof p !== "object" || p.buf === undefined) return;
  globalThis.__rt._free_promoted?.(p.buf);
  if (globalThis.__rt._blocks.has(p.buf)) globalThis.__rt._retire(p.buf);
  else if (Array.isArray(p.buf) && !globalThis.__rt._dangling_of.has(p.buf)) {
    p.buf.length = 0;
    globalThis.__rt._vacate(p.buf);
  }
};

// vec_from_raw(p, cap, elem_size, kind): the storage of a `Vec` built out of raw parts.
// A `Vec` in the object model keeps its elements in an array, so a linear buffer (one
// that JavaScript filled, for instance) is decoded into one and given back, and so is a
// buffer of another type (`Vec<u8>` taken apart and put together as a `Vec<i8>`, or the
// same with two structs), and one of arrays whose elements are put in a row
// (`into_flattened`).
globalThis.__rt.vec_from_raw = (p, cap, elem_size, kind) => {
  const rt = globalThis.__rt;
  if (p?.w !== undefined || rt._is_view(p)) {
    const { buf, off, w } = p;
    const row = (i) => rt.read_array({ buf, off: off + i * w, w }, w);
    const a = Array.from({ length: cap }, (_, i) => (w === undefined ? rt._own(buf[off + i]) : row(i)));
    const from = rt._place(p).buf;
    if (rt._blocks.has(from)) rt._retire(from);
    return { buf: a, off: 0 };
  }
  p = rt._resolve(p, elem_size);
  if (typeof p === "number" && (cap === 0 || p < 4096)) return rt._dangling(p > 0 && p < 4096 ? p : 1);
  const addr = rt.lin_addr(p);
  if (addr < 0) return p;
  if (kind === undefined && elem_size > 1) {
    throw new Error("rustc_codegen_js: a `Vec` of " + elem_size + "-byte aggregates cannot be built out of linear memory");
  }
  const { load } = rt.elem_codec(kind ?? "u8");
  const a = new Array(cap);
  for (let i = 0; i < cap; i++) a[i] = load(addr + i * elem_size);
  if (rt.lin_is_live(addr)) rt.lin_dealloc(addr, cap * elem_size, 1);
  return { buf: a, off: 0 };
};

globalThis.__rt.vec_clear_slot = (p) => {
  if (p !== null && typeof p === "object" && Array.isArray(p.buf)) {
    p.buf[p.off] = undefined;
  }
};

// ---------------------------------------------------------------------------
