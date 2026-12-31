// offset(p, count, size): the wrapping offset, `ptr::wrapping_add` and the
// `arith_offset` intrinsic, which is the one offset Rust allows on a pointer
// with no provenance -- so it is the one that has to tell the forms apart. A
// number moves by `count * size` bytes and stays a number; a slot gets a new
// record, because a slot record is immutable; a byte pointer into wider values
// stays one, so that it is still cheap to make and to cast back. A field has nothing
// next to it to name, so a pointer past it counts its bytes until it is back.
//
// The strict offset (`ptr::add`) is emitted inline by the backend instead: it
// requires the pointer to point into an allocation, so an address cannot reach
// it in a program that is not already undefined behaviour, and keeping it a
// record literal is what lets `p.buf[p.off + 1]` fold out of it.
globalThis.__rt.offset = (p, count, size) => {
  if (typeof p === "number") return (p + count * size) >>> 0;
  if (globalThis.__rt._is_byte_slot(p)) {
    const moved = globalThis.__rt._moved(p, count * size);
    return moved.off === 0 && p.to === null ? globalThis.__rt._slot_of(globalThis.__rt._storage(moved)) : moved;
  }
  if (typeof p.off === "string" || p.fo !== undefined) {
    return count === 0 ? p : globalThis.__rt._byte_slot({ ...globalThis.__rt._storage(p, size), at: count * size }, null);
  }
  if (p.buf === globalThis.__rt.U8) return { buf: p.buf, off: (p.off + count * size) >>> 0 };
  if (size === 0) return p;
  if (globalThis.__rt._dangling_of.has(p.buf)) return { buf: p.buf, off: ((p.off | 0) * (p.es ?? 1) + count * size) | 0, es: 1 };
  if (p.w !== undefined) return { buf: p.buf, off: p.off + count * p.w, w: p.w };
  return { buf: p.buf, off: p.off + count };
};

// mask(p, mask): `ptr::mask` of a byte pointer, which moves down to the address that has only the
// bits of `mask`, and stays in the allocation that it points into.
globalThis.__rt.mask = (p, mask) => {
  const at = globalThis.__rt.addr(p, 1);
  return globalThis.__rt.offset(p, ((at & mask) >>> 0) - at, 1);
};

// The element range a run of `count` units at `p` names: the buffer, the index
// of the first element, and how many there are. `op` names the caller, so that
// every refusal below says which operation refused.
//
// For an ordinary slot the count is already in elements. For a byte pointer into
// wider values both the offset and the count are in bytes, and only a whole number
// of values can be named; the callers that can do with less ask `_bytes`.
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
  let { buf, off } = p;
  let n = count;
  if (globalThis.__rt._is_byte_slot(p)) {
    const of = globalThis.__rt._storage(p);
    if (of.at % of.size !== 0 || n % of.size !== 0 || (of.key !== undefined && n !== of.size)) {
      throw new Error(
        "rustc_codegen_js: `" + op + "` over " + n + " bytes at byte " + of.at +
          " of " + of.size + "-byte elements" + (of.key === undefined ? "" : " (field `" + of.key + "`)"),
      );
    }
    ({ buf, off } = globalThis.__rt._slot_of(of));
    n /= of.size;
  }
  if ((typeof off === "string" || p.fo !== undefined) && n !== 1) {
    throw new Error("rustc_codegen_js: `" + op + "` over " + n + " elements at field `" + off + "`");
  }
  if (globalThis.__rt._isBuf(buf) && off + n > buf.length) {
    throw new Error(
      "rustc_codegen_js: `" + op + "` over " + n + " elements at " + off +
        " reaches past the end of a buffer of " + buf.length,
    );
  }
  return { buf, off, n };
};

// Byte views of JavaScript values.
//
// A byte pointer into wider values (`casts.js`) knows their kind, which says what
// those bytes are, so a byte operation that meets one encodes the elements it touches,
// and writes them back decoded: one pass over the values rather than one per byte.
(() => {
  const rt = globalThis.__rt;

  // Calls `visit(bytes, from, to, at, store)` for every value that has some of the `n` bytes at `of.at`:
  // its encoding, which of its bytes are meant, where they are in the run, and what writes
  // the encoding back. The padding of a struct is skipped.
  const eachValue = (of, n, op, visit) => {
    const { buf, key: field, kind, size, leaves, at: start } = of;
    if (kind === undefined && leaves === undefined) {
      throw new Error("rustc_codegen_js: `" + op + "` over the bytes of " + size + "-byte elements that have no byte form");
    }
    if (field !== undefined && (start < 0 || start + n > size)) {
      throw new Error("rustc_codegen_js: `" + op + "` over " + n + " bytes at byte " + start + " of field `" + field + "`");
    }
    rt.lin_init();
    const sp = rt.sp;
    for (let at = 0; at < n; ) {
      const value = rt._value_at(of, start + at);
      if (value === undefined) {
        at++;
        continue;
      }
      if (value.kind === "") throw new Error("rustc_codegen_js: `" + op + "` over byte " + (start + at) + " of " + size + "-byte aggregates, which has no value of its own");
      const codec = rt.elem_codec(value.kind);
      const tmp = rt.sp_alloc(codec.size, 16);
      const from = start + at - value.start;
      const to = Math.min(codec.size, from + n - at);
      codec.set(tmp, value.buf?.[value.off]);
      visit(rt.U8.subarray(tmp, tmp + codec.size), from, to, at, () => {
        const place = value.buf === undefined ? rt._value_at(of, value.start, true) : value;
        place.buf[place.off] = codec.load(tmp);
      });
      rt.sp_restore(sp);
      at += to - from;
    }
  };

  // A run that is bytes only because it is read as such: a recast, but not the snapshot
  // of one, which is as good as any byte array.
  const isPunned = (p) => rt._is_recast(p) && (rt._is_byte_slot(p) || !rt._isBuf(p.buf));

  // _bytes_of(of, n, op): the `n` bytes at `of.at` of the values `of` (`_storage`), and
  // _set_bytes_of(of, src, op): `src` in their place.
  rt._bytes_of = (of, n, op) => {
    const out = new Uint8Array(n);
    eachValue(of, n, op, (bytes, from, to, at) => out.set(bytes.subarray(from, to), at));
    return out;
  };
  rt._set_bytes_of = (of, src, op) =>
    eachValue(of, src.length, op, (bytes, from, to, at, store) => {
      bytes.set(src.subarray(at, at + to - from), from);
      store();
    });

  // _bytes(p, n, op): the `n` bytes at the byte pointer `p`, whichever model they live
  // in. Linear memory is aliased, anything else is a copy.
  rt._bytes = (p, n, op) => {
    const addr = rt.lin_addr(p);
    if (addr >= 0) return rt.U8.subarray(addr, addr + n);
    if (isPunned(p)) return rt._bytes_of(rt._storage(p), n, op);
    const out = new Uint8Array(n);
    const run = rt._run(p, n, op);
    for (let i = 0; i < n; i++) out[i] = run.buf[typeof run.off === "string" ? run.off : run.off + i];
    return out;
  };

  const setBytes = (p, src, op) => {
    const n = src.length;
    const addr = rt.lin_addr(p);
    if (addr >= 0) {
      rt.U8.set(src, addr);
      return;
    }
    if (isPunned(p)) {
      rt._set_bytes_of(rt._storage(p), src, op);
      return;
    }
    const run = rt._run(p, n, op);
    for (let i = 0; i < n; i++) run.buf[typeof run.off === "string" ? run.off : run.off + i] = src[i];
  };

  // `kind` is the element's kind, its byte size when it is an aggregate (which has no
  // kind), or absent for a one-byte element whose value is its byte.
  const sizeOf = (kind) =>
    kind === undefined ? 1 : typeof kind === "number" ? kind : rt.elem_codec(kind).size;

  // copy(dst, src, count, clone, kind): moves `count` elements, correct when the two
  // ranges overlap, which is `ptr::copy` and `slice::copy_within`. `clone` is present
  // when an element is an aggregate: a byte for byte copy produces an independent
  // value, and assigning a JavaScript object would produce an alias.
  //
  // Within linear memory this moves bytes, between the two models it encodes or
  // decodes each element by its kind, and within the object model it moves values:
  // away from the overlap, so upwards when the destination is below the source and
  // downwards when it is above. `copy_nonoverlapping` has nothing to gain from the
  // weaker promise, so it is the same move under the name its refusals report.
  // A run of `kind`s as a run of bytes.
  const byteRun = (p, kind) => (sizeOf(kind) === 1 && kind === undefined ? p : rt.scale(p, sizeOf(kind), typeof kind === "number" ? undefined : kind));

  // Two byte pointers into values of one kind at one alignment move those values.
  const aligned = (a, b, count) => {
    if (!rt._is_byte_slot(a) || !rt._is_byte_slot(b)) return false;
    const x = rt._storage(a);
    const y = rt._storage(b);
    const whole = (s) => s.at % s.size === 0 && (s.key === undefined || count === s.size);
    return x.size === y.size && count % x.size === 0 && whole(x) && whole(y)
      && (x.kind === undefined || y.kind === undefined || rt._same_kind(x.kind, y.kind));
  };

  // Arrays of which one side has the elements in a row (`w`), and the other maybe not. All of them are
  // taken out before any is put back.
  const moveRows = (dst, src, count, clone) => {
    const width = dst.w ?? src.w;
    const rows = Array.from({ length: count }, (_, i) => clone(rt.read_array(rt.offset(src, i, 1), width)));
    rows.forEach((row, i) => rt.write_array(rt.offset(dst, i, 1), row));
  };

  const move = (op) => (dst, src, count, clone, kind) => {
    if (count === 0 || rt._copy_dyn_linear(dst, src, count)) return;
    const to = rt.lin_addr(dst);
    const from = rt.lin_addr(src);
    if (to >= 0 && from >= 0) {
      rt.lin_copy(to, from, count * sizeOf(kind));
      return;
    }
    if (dst?.w !== undefined || src?.w !== undefined) {
      moveRows(dst, src, count, clone);
      return;
    }
    // Runs that do not line up value for value go by their bytes.
    if ((isPunned(dst) || isPunned(src)) && !aligned(dst, src, count)) {
      const n = count * sizeOf(kind);
      setBytes(byteRun(dst, kind), rt._bytes(byteRun(src, kind), n, op), op);
      return;
    }
    if (to >= 0 || from >= 0) {
      const run = rt._run(to >= 0 ? src : dst, count, op);
      if (typeof kind === "number" && kind > 1) {
        throw new Error(
          "rustc_codegen_js: `" + op + "` of " + kind + "-byte aggregates between linear memory and a JS buffer",
        );
      }
      const { size, load, set } = rt.elem_codec(kind ?? "u8");
      for (let i = 0; i < count; i++) {
        const key = typeof run.off === "string" ? run.off : run.off + i;
        if (to >= 0) set(to + i * size, run.buf[key]);
        else rt._put(run.buf, key, load(from + i * size));
      }
      return;
    }
    const d = rt._run(dst, count, op);
    const s = rt._run(src, count, op);
    const hasView = rt._is_view(d) || rt._is_view(s);
    if (clone === undefined && !hasView && d.buf === s.buf && (Array.isArray(d.buf) || ArrayBuffer.isView(d.buf))) {
      d.buf.copyWithin(d.off, s.off, s.off + s.n);
      return;
    }
    const put = rt._put;
    const each = clone === undefined ? (v) => v : clone;
    if (typeof d.off !== "number" || typeof s.off !== "number") {
      put(d.buf, d.off, each(s.buf[s.off]));
      return;
    }
    if (hasView) {
      const elemSize = sizeOf(kind);
      const dp = rt._place(d, elemSize), sp = rt._place(s, elemSize);
      if (dp.buf === sp.buf && dp.key === sp.key) {
        const snap = (v) => {
          if (v === null || typeof v !== "object" || ArrayBuffer.isView(v)) return v;
          if (Array.isArray(v)) return Array.from(v, snap);
          if ("buf" in v && "off" in v) return v;
          const out = {};
          for (const k of Object.keys(v)) out[k] = snap(v[k]);
          return out;
        };
        const vals = Array.from({ length: s.n }, (_, i) => snap(each(s.buf[s.off + i])));
        for (let i = 0; i < s.n; i++) put(d.buf, d.off + i, vals[i]);
        return;
      }
    }
    if (d.buf === s.buf && d.off > s.off) {
      for (let i = s.n - 1; i >= 0; i--) put(d.buf, d.off + i, each(s.buf[s.off + i]));
    } else {
      for (let i = 0; i < s.n; i++) put(d.buf, d.off + i, each(s.buf[s.off + i]));
    }
  };
  rt.copy = move("copy");
  rt.copy_nonoverlapping = move("copy_nonoverlapping");

  // write_bytes(dst, byte, count, zero, kind): sets every byte of `count` elements.
  //
  // `zero` is the element's zero (or a factory for one), and is absent for a one-byte
  // element, where the pattern *is* the value: the backend has already read it with the
  // element's signedness. Any other pattern is decoded by the element's kind, and one
  // over an aggregate has no value to decode to.
  rt.write_bytes = (dst, byte, count, zero, kind) => {
    if (count === 0) return;
    const addr = rt.lin_addr(dst);
    if (addr >= 0) {
      rt.lin_write_bytes(addr, byte, count * sizeOf(kind));
      return;
    }
    if (isPunned(dst)) {
      setBytes(byteRun(dst, kind), new Uint8Array(count * sizeOf(kind)).fill(byte & 0xff), "write_bytes");
      return;
    }
    let value = byte;
    if (zero !== undefined) {
      value = zero;
      if (byte !== 0) {
        if (typeof kind !== "string" && !Array.isArray(kind)) {
          throw new Error("rustc_codegen_js: `write_bytes` of the byte " + byte + " over an aggregate (only zero has a value there)");
        }
        const { size, load } = rt.elem_codec(kind);
        const sp = (rt.lin_init(), rt.sp);
        const tmp = rt.sp_alloc(size, 16);
        rt.lin_write_bytes(tmp, byte, size);
        value = load(tmp);
        rt.sp_restore(sp);
      }
    }
    const d = rt._run(dst, count, "write_bytes");
    const blk = rt._heap_block(d.buf);
    if (blk !== undefined) {
      blk.fresh = false;
      if (blk.es === 1 && blk.kind === undefined && blk.leaves === undefined) blk.kind = "u8";
    }
    if (typeof d.off === "string") {
      d.buf[d.off] = typeof value === "function" ? value() : value;
    } else if (rt._isBuf(d.buf) && typeof value !== "function") {
      d.buf.fill(value, d.off, d.off + d.n);
    } else {
      for (let i = 0; i < d.n; i++) d.buf[d.off + i] = typeof value === "function" ? value() : value;
    }
  };

  // compare_bytes(a, b, count): the lexicographic comparison of `count` bytes, as a
  // negative number, zero or a positive one. Two runs of JavaScript values at one scale
  // compare element by element, which is what makes `[i32] == [i32]` one pass over the
  // values; the sign is then the order of two whole elements rather than of their first
  // differing byte, which no caller of this intrinsic looks at. Every other pairing
  // compares the bytes themselves.
  rt.compare_bytes = (a, b, count) => {
    if (count === 0) return 0;
    const x = rt.lin_addr(a);
    const y = rt.lin_addr(b);
    if (x >= 0 && y >= 0) return rt.lin_compare_bytes(x, y, count);
    if (x < 0 && y < 0 && (aligned(a, b, count) || (!isPunned(a) && !isPunned(b)))) {
      const l = rt._run(a, count, "compare_bytes");
      const r = rt._run(b, count, "compare_bytes");
      for (let i = 0; i < l.n; i++) {
        const left = l.buf[l.off + i];
        const right = r.buf[r.off + i];
        if (left !== right) return left < right ? -1 : 1;
      }
      return 0;
    }
    const l = rt._bytes(a, count, "compare_bytes");
    const r = rt._bytes(b, count, "compare_bytes");
    for (let i = 0; i < count; i++) {
      if (l[i] !== r[i]) return l[i] - r[i];
    }
    return 0;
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
//
// What is read out of a `restruct` view is still the view, so it is copied here at the latest.
globalThis.__rt._put = (buf, off, value) => {
  value = globalThis.__rt._own(value);
  const d = Array.isArray(buf) ? Object.getOwnPropertyDescriptor(buf, off) : undefined;
  const old = d !== undefined && typeof d.get === "function" && d.get._peek !== undefined ? d.get._peek() : buf[off];
  if (
    (globalThis.__rt._boxed.has(buf) || globalThis.__rt._struct_views.has(old)
      || globalThis.__rt._bound_containers.has(old) || globalThis.__rt._has_bound_descendant.has(old)) &&
    old !== null && typeof old === "object" && value !== null && typeof value === "object"
  ) {
    globalThis.__rt.overwrite(old, value);
    return;
  }
  if (old !== null && typeof old === "object" && old !== value) {
    const prev = globalThis.__rt._boxes.get(old);
    if (prev !== undefined && prev.buf === buf && prev.off === off) globalThis.__rt._boxes.delete(old);
  }
  buf[off] = value;
  // An aggregate stored into a **heap block** remembers where it lives, so that
  // `__rt.box` hands back that place rather than inventing a buffer of one.
  if (
    value !== null && typeof value === "object" &&
    globalThis.__rt._blocks.has(buf) && globalThis.__rt._valid_box(value) === undefined
  ) {
    globalThis.__rt._boxes.set(value, { buf, off });
  }
};

// swap(x, y, clone): exchanges the values of two places (`mem::swap`).
globalThis.__rt.swap = (x, y, clone) => {
  const { read_array, write_array } = globalThis.__rt;
  const out = (p) => {
    if (p.w !== undefined) return read_array(p, p.w);
    const { _bound_containers, _boxed, _has_bound_descendant, _own, _struct_views } = globalThis.__rt;
    const v = p.buf[p.off];
    const isBound = v !== null && typeof v === "object" && (_bound_containers.has(v) || _has_bound_descendant.has(v));
    const isShared = isBound || _boxed.has(p.buf) || v?._enumLinAddr !== undefined || _struct_views.has(v);
    if (!isShared) return v;
    const detached = isBound ? _own(v) : v;
    return clone !== undefined ? clone(detached) : detached;
  };
  const put = (p, v) => (p.w === undefined ? globalThis.__rt._put(p.buf, p.off, v) : write_array(p, v));
  const rebox = (p) => {
    if (p.w !== undefined) return;
    const v = p.buf[p.off];
    if (v !== null && typeof v === "object" && !globalThis.__rt._boxed.has(p.buf)
        && globalThis.__rt._valid_box(v) === undefined
        && (globalThis.__rt._blocks.has(p.buf) || p.buf.length === 1)) {
      globalThis.__rt._boxes.set(v, { buf: p.buf, off: p.off });
    }
  };
  const vx = out(x);
  const vy = out(y);
  put(x, vy);
  put(y, vx);
  rebox(x);
  rebox(y);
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
    if (globalThis.__rt._view_home.has(v)) return Array.prototype.slice.call(v);
    if (globalThis.__rt._struct_views.has(v) || globalThis.__rt._bound_containers.has(v)
        || globalThis.__rt._has_bound_descendant.has(v)) {
      return globalThis.__rt._own(v);
    }
    return v;
  }
  if (typeof p.off !== "number") return n === 0 ? [] : [p.buf[p.off]];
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
//     the answer. Where nothing has been written yet, an array of nothing is made,
//     whose elements can be written one by one.
//   * a window slot (`as *const [E; N]` over a longer buffer) and a slice record
//     that a `try_into` left its `len` on both name `n` consecutive elements of
//     somebody else's buffer. There is no array object there to hand back, so one
//     is made whose `n` elements are accessors onto those places: it is a real
//     array (`Array.isArray`, `length`, indexing, spreading), and a write through
//     it is seen by every alias of the buffer, which a copy would not be.
//
// `kind` is what the elements are when the pointer may be to linear memory. An array of
// objects that sits there is kept beside it (`lin_obj_get`).
globalThis.__rt.array_ref = (p, n, kind) => {
  const rt = globalThis.__rt;
  let es;
  if (typeof kind === "number") { es = kind; kind = undefined; }
  else if (kind !== undefined) es = rt.elem_codec(kind).size;
  if (kind !== undefined) p = rt.lin_window(p, n, kind);
  else if (typeof p === "number") return rt.lin_obj_get(p);
  if (p === null || typeof p !== "object") {
    throw new Error("rustc_codegen_js: this pointer does not name an array");
  }
  if (p.w === undefined) {
    if (rt._isBuf(p)) { if (es > 0 && !rt._elem_stride.has(p)) rt._elem_stride.set(p, es); return p; }
    if (p.buf === undefined || rt._dangling_of.has(p.buf)) return undefined;
    const held = rt.made(p, n, p.fs);
    if (rt._isBuf(held) && held.length === n) {
      if (p.fo !== undefined || (typeof p.off === "number" && !rt._boxed.has(p.buf))) {
        rt._pin(p.buf, p.off, p.fo, p.fs ?? rt._blocks.get(p.buf)?.es, p.fl, es);
      } else if (es > 0 && !rt._elem_stride.has(held)) {
        rt._elem_stride.set(held, es);
      }
      return held;
    }
  }
  return rt._element_view(p.buf, p.off, n, p.fo, p.fs, p.fl);
};

// lin_window(p, n, kind): the window over the `n` elements at `p` if that is in linear memory.
globalThis.__rt.lin_window = (p, n, kind) => {
  if (p === 0 || globalThis.__rt.lin_addr(p) < 0) return p;
  const { buf, off } = globalThis.__rt.lin_slot(p, kind);
  return { buf, off, w: n };
};

globalThis.__rt._view_home = new WeakMap();

// _element_view(buf, off, n): an array of `n` accessors onto `buf[off .. off + n]`.
globalThis.__rt._element_view = (buf, off, n, fo, fs, fl) => {
  if (buf === null || typeof buf !== "object") {
    throw new Error("rustc_codegen_js: this pointer names no buffer to take an array out of");
  }
  if ((Array.isArray(buf) || buf instanceof Uint8Array) && off === 0 && buf.length === n) return buf;
  const view = globalThis.__rt._known(buf, `elements:${typeof off}:${off}:${n}`, () => {
    const v = new Array(n);
    for (let i = 0; i < n; i++) {
      const slotKey = typeof off === "number" ? off + i : off;
      Object.defineProperty(v, i, {
        get: () => buf[slotKey], set: (value) => { buf[slotKey] = value; },
        enumerable: true, configurable: true,
      });
    }
    globalThis.__rt._view_home.set(v, fo !== undefined ? { buf, off, fo, fs, fl } : { buf, off });
    return v;
  });
  if (fo !== undefined) {
    const vh = globalThis.__rt._view_home.get(view);
    if (vh !== undefined && vh.fo === undefined) { vh.fo = fo; if (fs !== undefined) vh.fs = fs; if (fl !== undefined) vh.fl = fl; }
  }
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
    // `_put` rather than `overwrite`: the one place a plain slot names may hold
    // no array yet, which is what a fresh heap block is (`Box::new([1, 2, 3])`).
    globalThis.__rt._put(p.buf, p.off, values);
    return;
  }
  if (typeof p.off !== "number") { if (values.length > 0) p.buf[p.off] = values[0]; return; }
  for (let i = 0; i < values.length; i++) p.buf[p.off + i] = values[i];
};

// Array window and chunk views (shared by `as *const [E; N]`, `as_chunks`, and `as_flattened`).
globalThis.__rt.unwindow_slice = (p, len, size, kind) => {
  const { buf, off } = globalThis.__rt.unwindow(p, len, size, kind);
  return { buf, off, len };
};

globalThis.__rt._chunk_view = (buf, start, width, size) => {
  const rt = globalThis.__rt;
  return rt._known(buf, `chunks:${start}:${width}:${size}`, () => {
    const at = (i) => start + i * width;
    const view = rt._indexed(
      () => Math.max(0, Math.floor((buf.length - start) / width)),
      (i) => rt._element_view(buf, at(i), width),
      (i, row) => { for (let j = 0; j < width; j++) buf[at(i) + j] = row[j]; },
      [],
    );
    rt._strided_of.set(view, { buf, base: start * size, unit: size, step: width * size, w: width });
    return view;
  });
};

globalThis.__rt.window = (p, width, kind) => {
  const rt = globalThis.__rt;
  let elemSz;
  if (typeof kind === "number") { elemSz = kind; kind = undefined; }
  if (typeof p === "number" && p > 0 && p < 4096) p = rt._dangling(p);
  else if (typeof p === "number" || kind !== undefined) p = rt.lin_slot(p, kind ?? "u8");
  if (p === null || typeof p !== "object" || p.buf === undefined) return p;
  const out = { buf: p.buf, off: typeof p.off === "number" ? (p.off | 0) : p.off, w: width };
  if (p.fo !== undefined) { out.fo = p.fo; if (p.fs !== undefined) out.fs = p.fs; if (p.fl !== undefined) out.fl = p.fl; }
  if (rt._dangling_of.has(p.buf)) out.es = p.es ?? 1;
  if (width === 0) {
    const es = out.es ?? p.es ?? elemSz ?? (kind !== undefined ? rt.elem_codec(kind).size : undefined)
      ?? rt._strided_of.get(p.buf)?.step ?? rt._elem_stride?.get(p.buf)
      ?? rt._blocks.get(p.buf)?.es ?? rt._unit_of?.(p.buf);
    if (es !== undefined) out.es = es;
    if (p.k ?? kind) out.k = p.k ?? kind;
  }
  return out;
};

globalThis.__rt.chunk_slice = (p, len, width, size, kind, leaves) => {
  const rt = globalThis.__rt;
  if (width === 0) {
    const pl = rt._is_view(p) ? rt._place(p) : undefined;
    const align = typeof p === "number" && p > 0 && p < 4096 ? p : rt._dangling_of.get(pl !== undefined ? pl.buf : p?.buf);
    if (align !== undefined) {
      const byteOff = typeof p === "number" ? 0 : pl !== undefined ? pl.at : (p.off | 0) * (p.es ?? 1);
      const view = rt._known(rt._dangling(align).buf, "zst-chunks:0", () => {
        const v = rt._indexed(() => 0, () => [], () => {}, []);
        rt._dangling_of.set(v, align);
        return v;
      });
      return byteOff === 0 ? { buf: view, off: 0, len } : { buf: view, off: byteOff, es: 1, len };
    }
    const target = [];
    target._origin = p;
    target._origin_size = size;
    target._origin_kind = kind;
    target._origin_leaves = leaves;
    return { buf: rt._indexed(() => 0, () => [], () => {}, target), off: 0, len };
  }
  if (rt._isBuf(p)) p = rt.box(p);
  if (typeof p === "number" && p > 0 && p < 4096 && len === 0) p = rt._dangling(p);
  else if (typeof p === "number" || kind !== undefined) p = rt.lin_slot(p, kind ?? "u8");
  if (p === null || typeof p !== "object" || p.buf === undefined) {
    throw new Error("rustc_codegen_js: `as_chunks` through a pointer that names no buffer");
  }
  if (rt.lin_addr(p) < 0 && p.w === undefined && (len === 0 || rt._isBuf(p.buf[p.off]))) {
    return { buf: p.buf, off: p.off, len };
  }
  const rows = rt._is_recast(p) ? rt._storage(p) : undefined;
  if (rows?.leaves?.[0][1].length === 0 && rows.leaves[0][3] === width && rows.at % rows.size === 0) {
    return { ...rt._slot_of(rows), len };
  }
  if (width > 0) return { buf: rt._chunk_view(p.buf, p.off | 0, width, size), off: 0, len };
  throw new Error(
    "rustc_codegen_js: this buffer holds no [E; " + width +
      "] elements, so it cannot be read at chunk granularity",
  );
};

globalThis.__rt.unwindow = (p, n, size, kind) => {
  const rt = globalThis.__rt;
  if (typeof p === "number") return rt.lin_slot(p, kind ?? "u8");
  if (p === null || typeof p !== "object") {
    throw new Error("rustc_codegen_js: this pointer does not name an array");
  }
  if (rt._isBuf(p)) return { buf: p, off: 0 };
  if (rt._strided_of.get(p.buf)?.w !== undefined) return rt._below(p);
  if (kind !== undefined && rt.lin_addr(p) >= 0) return rt.lin_slot(p, kind);
  if (p.w !== undefined) return p.fo !== undefined ? { buf: p.buf, off: p.off, fo: p.fo, fs: p.fs, fl: p.fl } : { buf: p.buf, off: p.off };
  return rt.run(p, n * size, kind ?? "#", size, [[0, [], kind ?? "#", n]]);
};
