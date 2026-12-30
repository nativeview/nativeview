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

// unwindow_slice(p, len): the fat slice a `&[E; N] -> &[E]` coercion of a *raw*
// pointer produces.
//
// Where the elements live is a property of the record, not of the type, so it is
// asked here for the same reason `unwindow` asks it: a plain slot holds the whole
// array as its one element, a window slot already spans them, and a `Box<[E; N]>`
// is a heap block keyed to `E`, which is the second shape.
globalThis.__rt.unwindow_slice = (p, len) => {
  const q = globalThis.__rt.unwindow(p);
  return { buf: q.buf, off: q.off, len };
};

// chunk_slice(p, len, width): `from_raw_parts` where the element of the slice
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
  if (typeof p === "number") {
    if (p > 0 && p < 4096) {
      const d = globalThis.__rt._dangling(p);
      return { buf: d.buf, off: d.off, w: width };
    }
    const slot = kind ? globalThis.__rt.lin_slot(p >>> 0, kind) : { buf: globalThis.__rt.U8, off: p >>> 0 };
    return { buf: slot.buf, off: slot.off, w: width };
  }
  if (p === null || typeof p !== "object" || p.buf === undefined) {
    return p;
  }
  if (p.buf === globalThis.__rt.U8 && kind && kind !== "u8") {
    const slot = globalThis.__rt.lin_slot(p.off >>> 0, kind);
    return { buf: slot.buf, off: slot.off, w: width };
  }
  return { buf: p.buf, off: p.off | 0, w: width };
};

globalThis.__rt.chunk_slice = (p, len, width) => {
  if (typeof p === "number") {
    if (p > 0 && p < 4096 && len === 0) {
      const d = globalThis.__rt._dangling(p);
      return { buf: d.buf, off: 0, len: 0 };
    }
    if (globalThis.__rt.U8 !== undefined && width > 0) {
      return { buf: globalThis.__rt._chunk_view(globalThis.__rt.U8, p >>> 0, width), off: 0, len };
    }
  }
  if (p === null || typeof p !== "object" || p.buf === undefined) {
    throw new Error("rustc_codegen_js: `as_chunks` through a pointer that names no buffer");
  }
  if (p.w === undefined && (len === 0 || Array.isArray(p.buf[p.off]) || p.buf[p.off] instanceof Uint8Array)) {
    return { buf: p.buf, off: p.off, len };
  }
  if (width > 0) {
    return { buf: globalThis.__rt._chunk_view(p.buf, p.off | 0, width), off: 0, len };
  }
  throw new Error(
    "rustc_codegen_js: this buffer holds no [E; " + width +
      "] elements, so it cannot be read at chunk granularity",
  );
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
// A record that already counts in bytes (`sc`) knows its own scale, and an
// address is a number with no offset to scale; both come back unchanged.
globalThis.__rt.erase = (p, size) => {
  if (p === null || typeof p !== "object") return p;
  if (p.sc !== undefined || p.es !== undefined || p.buf === undefined || typeof p.off === "string") {
    return p;
  }
  return { buf: p.buf, off: p.off, es: size };
};

// scale(p, size): the byte view of a pointer to `size`-wide elements, which is
// what `as *const u8` produces -- `{ buf, off * size, sc: size }`, a record that
// is not dereferenceable and exists to be offset in bytes and cast back.
//
// An *address* comes back unchanged, and that is the whole reason this is a
// helper rather than the record literal it used to be: `ptr::null::<i32>()` is
// the number `0`, `is_null` is `self.cast::<u8>().addr() == 0`, and a record
// built out of `(0).buf` names nothing at all.
globalThis.__rt.scale = (p, size) => {
  if (typeof p === "number") return p;
  if (p === null || p === undefined) return 0;
  if (p.buf === globalThis.__rt.U8) return p.off >>> 0;
  if (p.buf && globalThis.__rt.U8 && p.buf.buffer === globalThis.__rt.U8.buffer && p.buf.BYTES_PER_ELEMENT) {
    return ((p.off | 0) * p.buf.BYTES_PER_ELEMENT) >>> 0;
  }
  if (typeof p.off === "string") {
    return { buf: p.buf, off: p.off, sc: size, bo: 0 };
  }
  return { buf: p.buf, off: p.off * size, sc: size };
};

// unscale(p, size, mk): turns a byte-granular pointer into a slot over
// `size`-wide elements. Two very different pointers reach it.
//
// A **scaled slot** is a byte offset view an `as *const u8` cast made over a
// buffer that already holds `sc`-byte elements, and unscaling it is re-keying
// the offset. It answers only at the scale the view was made with, and only for
// an offset that lands on an element -- which is what makes an aligned
// `byte_add` honest rather than silently wrong. A pointer into a buffer that is
// bytes all the way down has no `sc` and no element holding the `size` bytes
// the cast asks for: that is byte punning, which this model cannot express.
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
globalThis.__rt.unscale = (p, size, mk) => {
  // The way back for an address, which [`scale`] let through unchanged --
  // except for the one address that is not an address. See `_dangling`.
  if (typeof p === "number") {
    return p > 0 && p < 4096 ? globalThis.__rt._dangling(p) : p;
  }
  if (p !== null && typeof p === "object" && p.buf === globalThis.__rt.U8) {
    return p.off >>> 0;
  }
  if (p === null || typeof p !== "object") {
    throw new Error(
      "rustc_codegen_js: this pointer is not a byte view of " + size +
        "-byte elements, so it cannot be cast back to one",
    );
  }
  if (p.sc !== undefined) {
    if (typeof p.off === "string") {
      if ((p.bo | 0) !== 0) {
        throw new Error(
          "rustc_codegen_js: byte offset " + p.bo + " inside field `" + p.off +
            "` cannot be cast to " + size + "-byte elements",
        );
      }
      if (p.sc === size || size < p.sc) {
        return { buf: p.buf, off: p.off };
      }
      if (p.buf !== null && typeof p.buf === "object" && !Array.isArray(p.buf) && !ArrayBuffer.isView(p.buf)) {
        return globalThis.__rt.box(p.buf);
      }
    }
    if (p.sc !== size) {
      if (
        p.off === 0 && size < p.sc && p.buf !== undefined &&
        p.buf[0] !== null && typeof p.buf[0] === "object" && !Array.isArray(p.buf[0]) && !ArrayBuffer.isView(p.buf[0])
      ) {
        return { buf: p.buf, off: 0 };
      }
      throw new Error(
        "rustc_codegen_js: this pointer is a byte view of " + p.sc +
          "-byte elements, not of " + size + "-byte ones",
      );
    }
    if (p.off % size !== 0) {
      throw new Error(
        "rustc_codegen_js: byte offset " + p.off + " is not a multiple of " +
          size + ", so it does not name an element",
      );
    }
    return { buf: p.buf, off: p.off / size };
  }
  const block = globalThis.__rt._heap_block(p.buf);
  if (block !== undefined) return globalThis.__rt._retype(p, block, size, mk);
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
      globalThis.__rt._blocks.set(p.buf, { bytes, es: size, fresh: false, zeroed: false });
      return { buf: p.buf, off: 0 };
    }
  }
  // Reading 8 bytes of a static/stack byte array as a `u64` (e.g. `hashbrown`'s `EMPTY_GROUP`).
  if (
    (Array.isArray(p.buf) || p.buf instanceof Uint8Array) && size === 8 &&
    typeof mk === "function" && typeof mk() === "bigint" &&
    p.off >= 0 && p.off + 8 <= p.buf.length && typeof p.buf[p.off] === "number"
  ) {
    return globalThis.__rt._strided(p.buf, p.off, 8, true);
  }
  throw new Error(
    "rustc_codegen_js: this pointer is not a byte view of " + size +
      "-byte elements, so it cannot be cast back to one",
  );
};

// _strided(buf, byteOff, size, isU64): a strided element view over a byte-indexed
// buffer, used by heterogeneous allocations (`hashbrown::RawTableInner`) that mix
// 1-byte control tags (read 8 bytes at a time as `u64`) and `size`-byte buckets in
// one allocation.
globalThis.__rt._stridedCache = new WeakMap();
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
  }
  return { buf: view, off };
};

// thin(p, size): the pointer `from_raw_parts` answers with when the metadata is
// `()`, which is to say no rebuild at all -- a thin pointer *is* its data
// pointer, over `size`-wide elements.
//
// All of the work is in the erasure that data pointer arrived through.
// `from_raw_parts` takes a `*const impl Thin`, and `with_metadata_of` -- how
// `byte_offset`, `byte_add` and `byte_sub` are written -- hands it
// `self as *const ()`. So the value can be the scaled byte slot that
// `cast::<u8>()` produced, which has to be keyed back into elements, or a plain
// slot that is already one, or the reference form of an aggregate, or an address.
// Only the record knows which, so it is asked rather than guessed from the type,
// the same way `unwindow` is.
globalThis.__rt.thin = (p, size, initObj) => {
  if (p === null || typeof p !== "object") return p;
  // A byte view: key it back, which throws unless the offset lands on an element.
  // No zero factory: a byte view is never a fresh block, so no retype can happen
  // here and there is nothing to fill.
  if (p.sc !== undefined) return globalThis.__rt.unscale(p, size, null);
  // Already a slot -- including the provenance-less record `_named` reports on,
  // which stays as it is so that the operation that cannot answer says so.
  // A fresh byte-granular heap block from `Global::allocate` + `with_metadata_of`
  // (e.g. `Arc::allocate_for_layout`) is retyped here, and sized struct slots get
  // `{}` so immediate field writes (`(*inner).strong = ...`) land in an object.
  if ("buf" in p) {
    const block = globalThis.__rt._heap_block(p.buf);
    if (block !== undefined && block.fresh && size > 0) {
      const q = globalThis.__rt._retype(p, block, size, null);
      if (initObj && !block.zeroed) {
        for (let i = 0; i < q.buf.length; i++) {
          if (q.buf[i] === undefined) q.buf[i] = {};
        }
      }
      return q;
    }
    return p;
  }
  // A bare aggregate: the reference form, whose raw pointer is its box.
  return globalThis.__rt.box(p);
};

// unwindow(p): a pointer to `[E; N]`, as a pointer to its first element.
//
// The two forms a pointer to an array can have are told apart here, because
// only the record knows which one it is. A window slot -- what an
// `as *const [E; N]` cast produces -- already spans elements of the buffer, so
// dropping `w` is the whole of it. A plain slot holds the array as its one
// element, so the pointer has to step into it. Both come back naming the same
// first element, which is what the cast owes.
globalThis.__rt.unwindow = (p) => {
  if (typeof p === "number") return { buf: globalThis.__rt.U8, off: p >>> 0 };
  if (p === null || typeof p !== "object") {
    throw new Error("rustc_codegen_js: this pointer does not name an array");
  }
  // A bare array is the *reference* form of `&[E; N]` being reinterpreted as a thin
  // pointer (`Arguments::new`'s `&[u8; N] -> NonNull<u8>` transmute): the pointer to
  // its first element is the array itself with index zero.
  if (Array.isArray(p) || p instanceof Uint8Array) return { buf: p, off: 0 };
  if (p.buf === globalThis.__rt.U8) return { buf: p.buf, off: p.off };
  const cmeta = globalThis.__rt._chunk_meta && globalThis.__rt._chunk_meta.get(p.buf);
  if (cmeta !== undefined) {
    return { buf: cmeta.buf, off: cmeta.off + (p.off | 0) * cmeta.w };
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
    return { buf: inner, off: 0 };
  }
  return { buf: p.buf, off: p.off };
};
