// offset(p, count, size): the wrapping offset, `ptr::wrapping_add` and the
// `arith_offset` intrinsic, which is the one offset Rust allows on a pointer
// with no provenance -- so it is the one that has to tell the forms apart. A
// number moves by `count * size` bytes and stays a number; a slot gets a new
// record, because a slot record is immutable; a scaled slot keeps its `sc`, or
// it could never be cast back.
//
// The strict offset (`ptr::add`) is emitted inline by the backend instead: it
// requires the pointer to point into an allocation, so an address cannot reach
// it in a program that is not already undefined behaviour, and keeping it a
// record literal is what lets `p.buf[p.off + 1]` fold out of it.
globalThis.__rt.offset = (p, count, size) => {
  if (typeof p === "number") return (p + count * size) >>> 0;
  if (p.buf === globalThis.__rt.U8) return { buf: p.buf, off: (p.off + count * size) >>> 0 };
  if (typeof p.off === "string") {
    return { buf: p.buf, off: p.off, sc: p.sc, bo: (p.bo | 0) + count * size };
  }
  if (p.w !== undefined) return { buf: p.buf, off: p.off + count * p.w, w: p.w };
  if (p.sc === undefined) return { buf: p.buf, off: p.off + count };
  return { buf: p.buf, off: p.off + count, sc: p.sc };
};

// The element range a run of `count` units at `p` names: the buffer, the index
// of the first element, and how many there are. `op` names the caller, so that
// every refusal below says which operation refused.
//
// For an ordinary slot the count is already in elements. For a scaled slot --
// the byte view an `as *const u8` cast produces -- both the offset and the
// count are in bytes, and only a whole number of elements can be named: an
// offset or a length that is not a multiple of the element size describes bytes
// that this model does not have, and throwing is the honest answer.
//
// The bounds check is not a Rust bounds check (a run past the end of an
// allocation is undefined behaviour, so a program has no right to one); it is
// how a *byte* count over a buffer that does not hold bytes -- the shape a
// missing scale cast would produce -- fails loudly rather than comparing
// `undefined` with `undefined` and reporting equality.
globalThis.__rt._run = (p, count, op) => {
  if (p === null || typeof p !== "object" || p.buf === undefined) {
    throw new Error("rustc_codegen_js: `" + op + "` through a pointer that names no buffer");
  }
  let off = p.off;
  let n = count;
  if (p.sc !== undefined) {
    if (typeof off !== "number") {
      if ((p.bo | 0) !== 0 || n !== p.sc) {
        throw new Error(
          "rustc_codegen_js: `" + op + "` over " + n + " bytes at field `" + off +
            "` of " + p.sc + "-byte element",
        );
      }
      return { buf: p.buf, off: off, n: 1 };
    }
    if (off % p.sc !== 0 || n % p.sc !== 0) {
      throw new Error(
        "rustc_codegen_js: `" + op + "` over " + n + " bytes at byte offset " + off +
          " of " + p.sc + "-byte elements",
      );
    }
    off /= p.sc;
    n /= p.sc;
  }
  if ((Array.isArray(p.buf) || p.buf instanceof Uint8Array) && off + n > p.buf.length) {
    throw new Error(
      "rustc_codegen_js: `" + op + "` over " + n + " elements at " + off +
        " reaches past the end of a buffer of " + p.buf.length,
    );
  }
  return { buf: p.buf, off: off, n: n };
};

// The scales of two pointers one operation reads together. They have to agree:
// the bytes of a buffer of one element size do not line up with the bytes of a
// buffer of another, and no answer about them would mean anything.
globalThis.__rt._scales = (a, b, op) => {
  if (a === null || b === null || typeof a !== "object" || typeof b !== "object") {
    throw new Error("rustc_codegen_js: `" + op + "` on a pointer that names no buffer");
  }
  if (a.sc !== b.sc) {
    throw new Error(
      "rustc_codegen_js: `" + op + "` between a pointer of scale " + a.sc +
        " and one of scale " + b.sc,
    );
  }
};

// copy(dst, src, count): moves `count` elements, correct when the two ranges
// overlap, which is `ptr::copy` and `slice::copy_within`. `clone` is present
// when an element is an aggregate: a byte for byte copy produces an independent
// value, and assigning a JavaScript object would produce an alias.
//
// Inside one buffer with nothing to clone, `copyWithin` is the whole operation
// and handles the overlap itself. Otherwise the loop runs away from the
// overlap: upwards when the destination is below the source, downwards when it
// is above.
// Shared linear-memory copy & DataView scalar-bridge helper used by both `copy`
// and `copy_nonoverlapping`. `spec` is either a scalar kind (`"u32"`, `"bool"`,
// etc.), a numeric byte stride (`> 1` for untyped non-scalar layouts), or omitted.
(() => {
  const strideOf = (spec) =>
    typeof spec === "number" ? (spec || 1) :
    spec === "u16" || spec === "i16" ? 2 :
    spec === "u32" || spec === "i32" || spec === "f32" ? 4 :
    spec === "u64" || spec === "i64" || spec === "f64" ? 8 : 1;

  const viewStride = (b) =>
    b && ArrayBuffer.isView(b) && b.BYTES_PER_ELEMENT ? b.BYTES_PER_ELEMENT : 1;

  const linViewAddr = (p) => {
    const rt = globalThis.__rt;
    const u8 = rt.U8;
    if (
      u8 === undefined || p === null || typeof p !== "object" ||
      p.sc !== undefined || typeof p.off !== "number"
    ) return -1;
    if (p.buf === u8 || p.buf === rt._bool_view) return p.off >>> 0;
    if (p.buf && ArrayBuffer.isView(p.buf) && p.buf.buffer === u8.buffer && p.buf.BYTES_PER_ELEMENT) {
      return (p.buf.byteOffset + (p.off | 0) * p.buf.BYTES_PER_ELEMENT) >>> 0;
    }
    return -1;
  };

  const dvRead = (dv, o, kind) => {
    if (kind === "u8") return dv.getUint8(o);
    if (kind === "i8") return dv.getInt8(o);
    if (kind === "bool") return dv.getUint8(o) !== 0;
    if (kind === "u32") return dv.getUint32(o, true);
    if (kind === "i32") return dv.getInt32(o, true);
    if (kind === "f32") return dv.getFloat32(o, true);
    if (kind === "u16") return dv.getUint16(o, true);
    if (kind === "i16") return dv.getInt16(o, true);
    if (kind === "u64") return dv.getBigUint64(o, true);
    if (kind === "i64") return dv.getBigInt64(o, true);
    return dv.getFloat64(o, true);
  };

  const dvWrite = (dv, o, kind, v) => {
    if (kind === "u8") dv.setUint8(o, v & 0xff);
    else if (kind === "i8") dv.setInt8(o, v);
    else if (kind === "bool") dv.setUint8(o, v ? 1 : 0);
    else if (kind === "u32") dv.setUint32(o, v, true);
    else if (kind === "i32") dv.setInt32(o, v, true);
    else if (kind === "f32") dv.setFloat32(o, v, true);
    else if (kind === "u16") dv.setUint16(o, v, true);
    else if (kind === "i16") dv.setInt16(o, v, true);
    else if (kind === "u64") dv.setBigUint64(o, v, true);
    else if (kind === "i64") dv.setBigInt64(o, v, true);
    else dv.setFloat64(o, v, true);
  };

  const copyLinear = (dst, src, count, spec, op) => {
    const rt = globalThis.__rt;
    const u8 = rt.U8;
    if (u8 === undefined || dst === null || src === null || typeof dst !== "object" || typeof src !== "object") {
      return false;
    }
    const dLin = linViewAddr(dst);
    const sLin = linViewAddr(src);
    if (dLin >= 0 && sLin >= 0) {
      const stride = spec !== undefined ? strideOf(spec) : Math.max(viewStride(dst.buf), viewStride(src.buf));
      rt.lin_copy(dLin, sLin, count * stride);
      return true;
    }
    if (dst.buf !== u8 && src.buf !== u8) return false;
    if (dst.sc !== undefined || src.sc !== undefined) return false;
    if (typeof spec === "string") {
      const stride = strideOf(spec);
      const dv = rt.DV;
      if (src.buf === u8) {
        const d = rt._run(dst, count, op);
        const base = src.off >>> 0;
        if (typeof d.off === "string") {
          if (count !== 1) {
            throw new Error("rustc_codegen_js: `" + op + "` over " + count + " elements at field `" + d.off + "`");
          }
          d.buf[d.off] = dvRead(dv, base, spec);
          return true;
        }
        for (let i = 0; i < count; i++) {
          d.buf[d.off + i] = dvRead(dv, (base + i * stride) >>> 0, spec);
        }
        return true;
      }
      const s = rt._run(src, count, op);
      const base = dst.off >>> 0;
      if (typeof s.off === "string") {
        if (count !== 1) {
          throw new Error("rustc_codegen_js: `" + op + "` over " + count + " elements at field `" + s.off + "`");
        }
        dvWrite(dv, base, spec, s.buf[s.off]);
        return true;
      }
      for (let i = 0; i < count; i++) {
        dvWrite(dv, (base + i * stride) >>> 0, spec, s.buf[s.off + i]);
      }
      return true;
    }
    if (typeof spec === "number" && spec > 1) {
      throw new Error(
        "rustc_codegen_js: `" + op + "` between linear memory and a JS buffer requires a scalar kind for stride " +
          spec,
      );
    }
    return false;
  };

  globalThis.__rt.copy = (dst, src, count, clone, spec) => {
    if (count === 0) return;
    if (typeof dst === "number" && typeof src === "number") {
      return globalThis.__rt.lin_copy(dst, src, count * strideOf(spec));
    }
    if (globalThis.__rt._copy_dyn_linear(dst, src, count)) return;
    if (typeof dst === "number") dst = { buf: globalThis.__rt.U8, off: dst >>> 0 };
    if (typeof src === "number") src = { buf: globalThis.__rt.U8, off: src >>> 0 };
    if (copyLinear(dst, src, count, spec, "copy")) return;
    globalThis.__rt._scales(dst, src, "copy");
    const d = globalThis.__rt._run(dst, count, "copy");
    const s = globalThis.__rt._run(src, count, "copy");
    if (clone === undefined && d.buf === s.buf && (Array.isArray(d.buf) || ArrayBuffer.isView(d.buf))) {
      d.buf.copyWithin(d.off, s.off, s.off + s.n);
      return;
    }
    const each = clone === undefined ? (v) => v : clone;
    const put = globalThis.__rt._put;
    if (typeof d.off !== "number" || typeof s.off !== "number") {
      put(d.buf, d.off, each(s.buf[s.off]));
      return;
    }
    if (d.buf === s.buf && d.off > s.off) {
      for (let i = s.n - 1; i >= 0; i--) put(d.buf, d.off + i, each(s.buf[s.off + i]));
    } else {
      for (let i = 0; i < s.n; i++) put(d.buf, d.off + i, each(s.buf[s.off + i]));
    }
  };

  // copy_nonoverlapping(dst, src, count, clone, kind): the same move, without the
  // overlap, so the direction never matters. When `kind` names a multi-byte scalar
  // (`u16`, `i16`, `u32`, `i32`, `f32`, `u64`, `i64`, `f64`) and one side is in
  // linear memory (`__rt.U8`) while the other is a JS array, convert through `DV`.
  globalThis.__rt.copy_nonoverlapping = (dst, src, count, clone, kind) => {
    if (count === 0) return;
    if (typeof dst === "number" && typeof src === "number") {
      return globalThis.__rt.lin_copy(dst, src, count * strideOf(kind));
    }
    if (globalThis.__rt._copy_dyn_linear(dst, src, count)) return;
    if (typeof dst === "number") dst = { buf: globalThis.__rt.U8, off: dst >>> 0 };
    if (typeof src === "number") src = { buf: globalThis.__rt.U8, off: src >>> 0 };
    if (copyLinear(dst, src, count, kind, "copy_nonoverlapping")) return;
    // Packing bytes from a `[u8]` / linear buffer into a scaled scalar (`&mut u16`/`u32`/`u64`
    // cast to `*mut u8`, e.g. `core::hash::sip::u8to64_le`).
    if (
      dst !== null && typeof dst === "object" && (dst.sc === 2 || dst.sc === 4 || dst.sc === 8) &&
      (typeof src === "number" || (src !== null && typeof src === "object" && src.sc === undefined))
    ) {
      const sc = dst.sc;
      const sBuf = typeof src === "number" ? globalThis.__rt.U8 : src.buf;
      const sOff = typeof src === "number" ? src >>> 0 : src.off;
      const n = count / sc;
      const base = dst.off / sc;
      for (let k = 0; k < n; k++) {
        const o = sOff + k * sc;
        if (sc === 2) {
          dst.buf[base + k] = (sBuf[o] & 0xff) | ((sBuf[o + 1] & 0xff) << 8);
        } else if (sc === 4) {
          dst.buf[base + k] = (
            (sBuf[o] & 0xff) | ((sBuf[o + 1] & 0xff) << 8) |
            ((sBuf[o + 2] & 0xff) << 16) | ((sBuf[o + 3] & 0xff) << 24)
          ) >>> 0;
        } else {
          let lo = (
            (sBuf[o] & 0xff) | ((sBuf[o + 1] & 0xff) << 8) |
            ((sBuf[o + 2] & 0xff) << 16) | ((sBuf[o + 3] & 0xff) << 24)
          ) >>> 0;
          let hi = (
            (sBuf[o + 4] & 0xff) | ((sBuf[o + 5] & 0xff) << 8) |
            ((sBuf[o + 6] & 0xff) << 16) | ((sBuf[o + 7] & 0xff) << 24)
          ) >>> 0;
          dst.buf[base + k] = (BigInt(hi) << 32n) | BigInt(lo);
        }
      }
      return;
    }
    // Unpacking a scaled scalar (`&u16`/`u32`/`u64` cast to `*const u8`) into a `[u8]` / linear buffer.
    if (
      src !== null && typeof src === "object" && (src.sc === 2 || src.sc === 4 || src.sc === 8) &&
      (typeof dst === "number" || (dst !== null && typeof dst === "object" && dst.sc === undefined))
    ) {
      const sc = src.sc;
      const dBuf = typeof dst === "number" ? globalThis.__rt.U8 : dst.buf;
      const dOff = typeof dst === "number" ? dst >>> 0 : dst.off;
      const n = count / sc;
      const base = src.off / sc;
      for (let k = 0; k < n; k++) {
        const o = dOff + k * sc;
        const v = src.buf[base + k];
        if (sc === 8) {
          let b = typeof v === "bigint" ? v : BigInt(v);
          for (let j = 0; j < 8; j++) {
            dBuf[o + j] = Number((b >> BigInt(j * 8)) & 0xffn);
          }
        } else {
          const u = v >>> 0;
          for (let j = 0; j < sc; j++) {
            dBuf[o + j] = (u >>> (j * 8)) & 0xff;
          }
        }
      }
      return;
    }
    globalThis.__rt._scales(dst, src, "copy_nonoverlapping");
    const d = globalThis.__rt._run(dst, count, "copy_nonoverlapping");
    const s = globalThis.__rt._run(src, count, "copy_nonoverlapping");
    const each = clone === undefined ? (v) => v : clone;
    if (typeof d.off !== "number" || typeof s.off !== "number") {
      globalThis.__rt._put(d.buf, d.off, each(s.buf[s.off]));
      return;
    }
    for (let i = 0; i < s.n; i++) globalThis.__rt._put(d.buf, d.off + i, each(s.buf[s.off + i]));
  };
})();

// The one element store the copies share, and the one place where storing is
// not an assignment.
//
// A `__rt.box` buffer is not a buffer: it is the single place that stands for a
// local whose address was taken, and the local still names the *object* that was
// in it. Storing a new object there would leave the local looking at the old
// one, so the object is overwritten in place instead -- which is the deref
// table's "object" row, and what makes `ptr::swap(&mut local, ..)` and
// `ptr::write(p, ..)` reach the local.
//
// An element of a real buffer is rebound, because there the place is what
// pointers name: a slot reads `buf[off]`, so it sees the new object, while an
// aggregate *read* out of the buffer was copied on the way out (`read_via_copy`)
// and is nobody's alias.
globalThis.__rt._put = (buf, off, value) => {
  const old = buf[off];
  if (
    globalThis.__rt._boxed.has(buf) &&
    old !== null && typeof old === "object" && value !== null && typeof value === "object"
  ) {
    globalThis.__rt.overwrite(old, value);
    return;
  }
  buf[off] = value;
  // An aggregate stored into a **heap block** remembers where it lives, so that
  // `__rt.box` hands back that place rather than inventing a buffer of one.
  //
  // `Box<dyn Trait>` is why. Its data half is the *reference* to the concrete
  // value, which for an aggregate is the object itself, so the slot naming the
  // allocation is not in the fat pointer any more -- and dropping the box has to
  // find it again to free the block. Only a heap block is registered: for every
  // other buffer, a raw pointer made from a bare object is not expected to name
  // the place the object happens to sit in.
  if (
    value !== null && typeof value === "object" &&
    globalThis.__rt._blocks.has(buf) && !globalThis.__rt._boxes.has(value)
  ) {
    globalThis.__rt._boxes.set(value, { buf, off });
  }
};

// swap(x, y, clone): exchanges the values of two places (`mem::swap`).
//
// A boxed place keeps its object and takes over the other one's contents (see
// `_put`), so what moves *out* of it has to be a copy: the other place would
// otherwise hold the very object that is about to be overwritten, and the two
// would be one object from then on. Any other place gives its object away.
globalThis.__rt.swap = (x, y, clone) => {
  const out = (p) => {
    const v = p.buf[p.off];
    return clone !== undefined && globalThis.__rt._boxed.has(p.buf) ? clone(v) : v;
  };
  const vx = out(x);
  const vy = out(y);
  globalThis.__rt._put(x.buf, x.off, vy);
  globalThis.__rt._put(y.buf, y.off, vx);
};

// write_bytes(dst, byte, count): sets `count` elements to the value that byte
// pattern denotes, which is only a value this model can name for a byte-sized
// or all-zero pointee.
//
// `zero` is the pointee's zero and is absent for a one byte pointee, where the
// pattern *is* the value (the backend has already read it with the pointee's
// signedness). With it, only a zero pattern has a name: `0x01` repeated over a
// four byte integer is `16843009`, which is arithmetic on a representation this
// model does not have.
globalThis.__rt.write_bytes = (dst, byte, count, zero) => {
  if (typeof dst === "number") {
    return globalThis.__rt.lin_write_bytes(dst, byte, count);
  }
  let value = byte;
  if (zero !== undefined) {
    if (byte !== 0) {
      throw new Error(
        "rustc_codegen_js: `write_bytes` of the byte " + byte +
          " over a pointee that is wider than a byte (only zero has a value there)",
      );
    }
    value = zero;
  } else if (dst !== null && typeof dst === "object" && dst.sc !== undefined && byte !== 0) {
    throw new Error(
      "rustc_codegen_js: `write_bytes` of the byte " + byte + " over the byte view of " +
        dst.sc + "-byte elements",
    );
  }
  const d = globalThis.__rt._run(dst, count, "write_bytes");
  const blk = globalThis.__rt._heap_block(d.buf);
  if (blk !== undefined) blk.fresh = false;
  if (Array.isArray(d.buf) || d.buf instanceof Uint8Array) {
    d.buf.fill(value, d.off, d.off + d.n);
    return;
  }
  for (let i = 0; i < d.n; i++) d.buf[d.off + i] = value;
};

// compare_bytes(a, b, count): the lexicographic comparison of `count` bytes, as
// a negative number, zero or a positive one. Unscaled byte buffers compare
// exactly -- the byte count is the element count, so the difference of two
// elements is the difference of two bytes, which is what `memcmp` returns and
// what the bytewise `PartialEq` of `str` and `[u8]` reads. Two scaled slots of
// equal `sc` compare element by element over `count / sc`, which is what makes
// `[i32] == [i32]` work; the sign of the answer is then the order of two whole
// elements rather than of their first differing byte, which no caller of this
// intrinsic looks at.
globalThis.__rt.compare_bytes = (a, b, count) => {
  globalThis.__rt._scales(a, b, "compare_bytes");
  const x = globalThis.__rt._run(a, count, "compare_bytes");
  const y = globalThis.__rt._run(b, count, "compare_bytes");
  const scaled = a.sc !== undefined;
  for (let i = 0; i < x.n; i++) {
    const left = x.buf[x.off + i];
    const right = y.buf[y.off + i];
    if (left !== right) {
      if (scaled) return left < right ? -1 : 1;
      return left - right;
    }
  }
  return 0;
};

// read_array(p, n): the `n` elements at `p` as a JavaScript array, which is
// what a read through a window slot (`*const [E; N]`) produces.
//
// A window slot spans `n` consecutive elements of its buffer, so the array is
// the window copied out; a plain slot names one place, which for an array
// pointee already holds the whole array. Copying is right for both: `*p` on an
// array pointee is a read of the value, and the projections that write through
// the pointer never come here -- they index the buffer directly.
globalThis.__rt.read_array = (p, n) => {
  if (p === null || typeof p !== "object") {
    throw new Error("rustc_codegen_js: cannot read through this pointer");
  }
  if (p.w === undefined) {
    const v = p.buf[p.off];
    if (globalThis.__rt._elem_views.has(v)) return Array.prototype.slice.call(v);
    return v;
  }
  return Array.prototype.slice.call(p.buf, p.off, p.off + n);
};

// array_ref(p, n): the array object a `&[E; N]` or `&mut [E; N]` is, where the
// pointer it is taken from may name the array or may name its elements.
//
// A reference to an aggregate is the aggregate's own JavaScript object, so this
// has to hand back something that IS an array and that ALIASES what the pointer
// names. Which of those two the record is cannot be read off the type, so it is
// asked here, the same way `unwindow` asks it:
//
//   * a plain slot holds the whole array as its one element, so that element is
//     the answer. A place a write is about to put an array in -- a fresh heap
//     block, which is what `Box::new([1, 2, 3])` allocates -- has nothing there
//     yet, and handing back what is there is still right: the write reaches the
//     place through the pointer, not through this.
//   * a window slot (`as *const [E; N]` over a longer buffer) and a slice record
//     that a `try_into` left its `len` on both name `n` consecutive elements of
//     somebody else's buffer. There is no array object there to hand back, so one
//     is made whose `n` elements are accessors onto those places: it is a real
//     array (`Array.isArray`, `length`, indexing, spreading), and a write through
//     it is seen by every alias of the buffer, which a copy would not be.
globalThis.__rt.array_ref = (p, n) => {
  if (p === null || typeof p !== "object") {
    throw new Error("rustc_codegen_js: this pointer does not name an array");
  }
  if (p.w === undefined) {
    const held = p.buf === undefined ? undefined : p.buf[p.off];
    if (held === undefined || ((Array.isArray(held) || held instanceof Uint8Array) && held.length === n)) {
      return held;
    }
  }
  return globalThis.__rt._element_view(p.buf, p.off, n);
};

// The element views built so far, keyed by buffer and then by offset and length,
// so that two references to the same `n` elements are the same object and pointer
// identity holds across them.
globalThis.__rt._views = new WeakMap();
globalThis.__rt._elem_views = new WeakSet();

// _element_view(buf, off, n): an array of `n` accessors onto `buf[off .. off + n]`.
globalThis.__rt._element_view = (buf, off, n) => {
  if (buf === null || typeof buf !== "object") {
    throw new Error("rustc_codegen_js: this pointer names no buffer to take an array out of");
  }
  // The buffer already is that array, which is the common case: a window over the
  // whole of what it was cast from.
  if ((Array.isArray(buf) || buf instanceof Uint8Array) && off === 0 && buf.length === n) return buf;

  let views = globalThis.__rt._views.get(buf);
  if (views === undefined) {
    views = new Map();
    globalThis.__rt._views.set(buf, views);
  }
  const key = off + ":" + n;
  const found = views.get(key);
  if (found !== undefined) return found;

  const view = new Array(n);
  for (let i = 0; i < n; i++) {
    const slotKey = typeof off === "number" ? off + i : off;
    Object.defineProperty(view, i, {
      get: () => buf[slotKey],
      set: (value) => {
        buf[slotKey] = value;
      },
      enumerable: true,
      configurable: true,
    });
  }
  globalThis.__rt._elem_views.add(view);
  views.set(key, view);
  return view;
};

// write_array(p, values): stores `values` element by element at `p`, the write
// half of read_array. Element by element, never a rebind: the elements live in
// somebody else's buffer and every alias of it has to see the new contents.
globalThis.__rt.write_array = (p, values) => {
  if (p === null || typeof p !== "object") {
    throw new Error("rustc_codegen_js: cannot write through this pointer");
  }
  if (p.w === undefined) {
    const meta = globalThis.__rt._chunk_meta && globalThis.__rt._chunk_meta.get(p.buf);
    if (meta !== undefined) {
      const start = meta.off + (p.off | 0) * meta.w;
      for (let i = 0; i < meta.w; i++) meta.buf[start + i] = values[i];
      return;
    }
    // `_put` rather than `overwrite`: the one place a plain slot names may hold
    // no array yet, which is what a fresh heap block is (`Box::new([1, 2, 3])`).
    globalThis.__rt._put(p.buf, p.off, values);
    return;
  }
  for (let i = 0; i < values.length; i++) p.buf[p.off + i] = values[i];
};
