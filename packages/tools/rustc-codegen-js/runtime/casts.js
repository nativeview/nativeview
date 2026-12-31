// scale(p, size, kind, to, leaves): the byte pointer to a `size`-wide element, which is what
// `as *const u8` produces: a `ByteSlot` (below), whose offset counts bytes. `kind`
// says how the elements are encoded, and `to` what a byte is read as if not as a `u8`.
// Aggregates have no kind, but if they have bytes, their `leaves` say which. If one is nothing but a
// byte, the place of that is as good, but only in a field or a local: an element may be what a box has,
// which is freed by where that starts.
//
// Linear memory needs no such record, because its bytes are there to point at. And
// an *address* comes back unchanged, which is the whole reason this is a helper
// rather than a record literal: `ptr::null::<i32>()` is the number `0`, and a record
// built out of `(0).buf` names nothing at all.
globalThis.__rt.scale = (p, size, kind, to, leaves) => {
  const rt = globalThis.__rt;
  if (p === null || p === undefined) return 0;
  if (typeof p === "number" || rt.lin_addr(p) >= 0) return rt.lin_slot(p, to ?? "u8");
  const strided = rt._strided_of.get(p.buf);
  if (strided?.unit === 1 && rt._same_kind(strided.kind ?? "u8", to ?? "u8")) {
    return rt._underlying(p);
  }
  const isOwned = typeof p.off !== "string" && !rt._boxed.has(p.buf);
  if (kind === undefined && leaves === undefined) leaves = rt._blocks.get(p.buf)?.leaves;
  if (size === 1 && !isOwned && leaves?.[0][2] === (to ?? "u8")) return rt.field(p, leaves[0][1]);
  return rt._byte_slot(kind === undefined ? rt._aggregate(p, size, leaves) : rt._storage(p, size, kind), to);
};

// _like(kind): what values of the kind look like, for `_fit`.
globalThis.__rt._like = (kind) => {
  const tag = kind && globalThis.__rt._tag_key(kind);
  return tag ? { [tag]: 0 } : 0;
};

// _seek(slot, like, outward): the place that starts at the same byte as `slot` and holds what looks
// like `like`: an aggregate with those fields, or a scalar, or what the factory `like` makes. It is
// `slot`, the first field of what is there, and so on, or `outward` what `slot` is a field of.
// Nothing else says how deep a pointer goes that lost its type, which is all the way for
// `*const Outer as *const c_void as *const u32`. A value that was made also says which of its fields
// are aggregates, which tells apart two structs that only differ in how deep they go.
globalThis.__rt._seek = (slot, like, outward) => {
  const { _isBuf, _valid_box, box } = globalThis.__rt;
  const isObject = (v) => v !== null && typeof v === "object";
  const isStruct = (v) => isObject(v) && !_isBuf(v) && v.buf === undefined && v.ptr === undefined;
  const isMade = typeof like === "function";
  const model = isMade ? like() : like;
  const names = isObject(model) && !_isBuf(model) ? Object.keys(model) : [];
  const isLike = (v, name) => name in v
    && (!isMade || v[name] === undefined || isStruct(v[name]) === isStruct(model[name]));
  const fits = isObject(model)
    ? (v) => isObject(v) && _isBuf(v) === _isBuf(model) && names.every((name) => isLike(v, name))
    : (v) => typeof v !== "string" && (!isObject(v) || v.buf !== undefined || v.ptr !== undefined);
  const next = ({ buf, off }) => {
    if (outward) return typeof off === "string" ? _valid_box(buf) ?? box(buf) : undefined;
    const value = buf[off];
    const name = isObject(value) ? Object.keys(value).find((key) => value[key] !== undefined) : undefined;
    return name === undefined ? undefined : { buf: value, off: _isBuf(value) ? Number(name) : name };
  };
  for (let at = slot; at !== undefined; at = next(at)) {
    if (fits(at.buf[at.off])) return at;
  }
  return undefined;
};

// _fit(slot, like, outward): the place that `_seek` finds, or else `slot`, which may be written only in
// part. There is none if the value there has nothing in common with `like`.
globalThis.__rt._fit = (slot, like, outward) => {
  const { _isBuf, _seek } = globalThis.__rt;
  const start = slot.buf[slot.off];
  const model = typeof like === "function" ? like() : like;
  if (model === null || model === undefined) return _isBuf(start) ? undefined : slot;
  const found = _seek(slot, like, outward);
  if (found !== undefined || start === null || typeof start !== "object") return found ?? slot;
  const names = typeof model === "object" && !_isBuf(model) ? Object.keys(model) : [];
  return Object.keys(start).length > 0 && !names.some((name) => name in start) ? undefined : slot;
};

// unscale(p, size, mk, kind): turns a byte-granular pointer into a slot over
// `size`-wide elements. In linear memory that is the slot over a `kind` at the same
// address, or the address itself for a pointee that lives there as bytes and has no
// kind. Two very different pointers into the object model reach it.
//
// A **recast** is a byte pointer an `as *const u8` cast made into a buffer of wider
// values, and unscaling it is the pointer to the value at that byte. If no value of the
// target type starts there, the bytes are still known as long as the values have a kind,
// and the pointer reads them through a view. Aggregates have none: byte punning those is
// what this model cannot express.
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
globalThis.__rt.unscale = (p, size, mk, kind, leaves) => {
  // The way back for an address, which [`scale`] let through unchanged --
  // except for the one address that is not an address. See `_dangling`.
  if (typeof p === "number" && p > 0 && p < 4096) return globalThis.__rt._dangling(p);
  // A block that moved counts elements, and this pointer into it counts bytes.
  const moved = globalThis.__rt._blocks.get(p?.buf)?.linear;
  const addr = moved === undefined ? globalThis.__rt.lin_addr(p) : moved + p.off;
  if (addr >= 0) return kind === undefined ? addr : globalThis.__rt.lin_slot(addr, kind);
  if (p === null || typeof p !== "object") {
    throw new Error(
      "rustc_codegen_js: this pointer is not a byte view of " + size +
        "-byte elements, so it cannot be cast back to one",
    );
  }
  const rt = globalThis.__rt;
  if (rt._is_recast(p)) {
    const of = rt._storage(p);
    // A block may be laid out by the byte since, and then only that says where anything is.
    const block = of.key === undefined ? rt._heap_block(of.buf) : undefined;
    const bytes = { buf: of.buf, off: of.at };
    if (block?.hetero) return rt._retype(bytes, block, size, mk, kind, leaves);
    if (kind !== undefined && (of.kind !== undefined || of.leaves !== undefined)) return rt._typed_slot(of, kind);
    if (size !== of.size && rt._is_behind_header(bytes, block)) return rt._retype(bytes, block, size, mk, kind, leaves);
    const here = of.at % of.size === 0 ? rt._slot_of(of) : undefined;
    // The first field of an aggregate is at its first byte.
    const isField = of.at === 0 && of.key !== undefined && !rt._isBuf(of.buf);
    const found = here === undefined ? undefined
      : size < of.size ? rt._fit(here, mk)
      : size > of.size ? (isField ? rt._fit(rt.box(of.buf), mk, true) : undefined)
      : rt._same_size(here, mk, isField);
    const incompatibleAgg = kind === undefined && leaves !== undefined
      && (of.kind !== undefined || (found === here && of.leaves !== undefined
        && (size !== of.size || (here.buf[here.off] !== undefined && !rt._addr_views?.leavesMatchObject(here.buf[here.off], leaves)))));
    if (found !== undefined && !incompatibleAgg) return found;
    if (kind === undefined && leaves !== undefined && (of.kind !== undefined || of.leaves !== undefined)) {
      if (here !== undefined && size === of.size && leaves.length === 1 && leaves[0][0] === 0
          && leaves[0][3] === undefined && leaves[0][1].length > 0
          && of.kind !== undefined && rt._same_kind(of.kind, leaves[0][2])) {
        return rt.wrap(here, leaves[0][1], undefined, leaves[0][2]);
      }
      if (rt._addr_views?.aggregateView !== undefined) return rt._addr_views.aggregateView(of, size, leaves);
    }
    throw new Error(
      "rustc_codegen_js: this pointer is at byte " + of.at + " of " + of.size +
        "-byte elements, so it does not name a " + size + "-byte one",
    );
  }
  const block = rt._heap_block(p.buf);
  if (block !== undefined) return rt._retype(p, block, size, mk, kind, leaves);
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
      rt._blocks.set(p.buf, { bytes, es: size, kind, leaves, fresh: false, zeroed: false });
      rt._retyped?.(p.buf, size, kind, leaves);
      return { buf: p.buf, off: 0 };
    }
  }
  // Reading 8 bytes of a static/stack byte array as a `u64` (e.g. `hashbrown`'s `EMPTY_GROUP`).
  if (
    (Array.isArray(p.buf) || p.buf instanceof Uint8Array) && size === 8 &&
    typeof mk === "function" && typeof mk() === "bigint" &&
    p.off >= 0 && p.off + 8 <= p.buf.length && typeof p.buf[p.off] === "number"
  ) {
    return rt._strided(p.buf, p.off, 8, true);
  }
  if (kind !== undefined && rt._isBuf(p.buf)) return rt._typed_slot(rt._storage(p, 1, "u8"), kind);
  throw new Error(
    "rustc_codegen_js: this pointer is not a byte view of " + size +
      "-byte elements, so it cannot be cast back to one",
  );
};

// _same_size(slot, like, isField): `slot`, or what is as large and starts there, too: a struct that is
// nothing but one value has the size of that. So has every struct around it that is nothing else, which
// is where a pointer to a field came from.
globalThis.__rt._same_size = (slot, like, isField) => {
  const { _isBuf, _is_view, _seek, _underlying, box } = globalThis.__rt;
  const value = slot.buf[slot.off];
  const isSole = value !== null && typeof value === "object" && !_isBuf(value) && Object.keys(value).length === 1;
  if (like === null || like === undefined || !(isSole || isField || _is_view(slot))) return slot;
  return _seek(slot, like)
    ?? (isField ? _seek(box(slot.buf), like, true) : undefined)
    ?? (_is_view(slot) ? _seek(_underlying(slot), like) : undefined)
    ?? slot;
};

// _strided(buf, byteOff, size, isU64): the elements of `size` bytes in a buffer of bytes, which a
// heterogeneous allocation is (`hashbrown::RawTableInner`): control tags of one byte, which are read 8 at
// a time as a `u64`, and buckets, each of which is kept at its first byte.
//
// `_strided_of` knows what a view of larger or smaller units is over: the elements of `buf`, or its field
// `key`, which have `unit` bytes each, and that its own element 0 is at the byte `base` of that and
// the next one `step` bytes after it.
globalThis.__rt._strided_of = new WeakMap();
globalThis.__rt._below = (p) => {
  const { buf, key, fo, fs, fl, base, unit, step } = globalThis.__rt._strided_of.get(p.buf);
  return key !== undefined && fo !== undefined ? { buf, off: key, fo, fs, fl } : { buf, off: key ?? (base + p.off * step) / unit };
};
globalThis.__rt._strided = (buf, byteOff, size, isU64) => {
  const rt = globalThis.__rt;
  const base = ((byteOff % size) + size) % size;
  const view = rt._known(buf, `strided:${base}:${size}:${isU64}`, () => {
    const at = (i) => base + i * size;
    const made = rt._indexed(
      () => Math.floor((buf.length - base) / size),
      (i) => (isU64 && typeof buf[at(i)] === "number" ? rt.read_u64({ buf, off: at(i) }) : buf[at(i)]),
      (i, value) => {
        if (!isU64 || typeof value !== "bigint") buf[at(i)] = value;
        else for (let j = 0; j < 8; j++) buf[at(i) + j] = Number((value >> BigInt(j * 8)) & 0xffn);
      },
      [],
    );
    rt._strided_of.set(made, { buf, base, unit: 1, step: size });
    return made;
  });
  return { buf: view, off: (byteOff - base) / size };
};

// ---------------------------------------------------------------------------
// JavaScript values read as another type
// ---------------------------------------------------------------------------
//
// `p as *const u8` over a `[u32]`, `*const f32` over the same, `*const u32` over a
// `[u8]`: the elements are JavaScript values of one kind (`linear_views.js`), and the
// pointer reads them as another. Its `buf` is then a **recast view**, whose elements
// are encoded from the values underneath when they are read and decoded back into them
// when they are written, so an inline `p.buf[p.off]` is right without knowing.
//
// A view is no place of its own. Everything that asks where a pointer points -- an
// equality, an address, a cast back, a free -- asks `_storage` for the values under it.
//
// An aggregate has no kind, but what it is made of has, all the way down. The `leaves` of a type say
// where that is: `[start, path, kind, count]` for the byte that each starts at, the keys that lead to
// it, what it is, and of an array, how many there are. The kind `"#"` stands for the type that the
// pointer is to, if that has none, and `""` for `count` bytes that nobody can read.
//
// Runs on `linear.js` (the scratch stack) and `linear_views.js` (the codecs).

(() => {
  const rt = globalThis.__rt;
  const recasts = new WeakMap();

  // Whether two kinds encode a value the same way. A kind that is an array is compiled
  // once however often the backend hoists it.
  const codecOf = (kind) => (kind && kind !== "#" ? rt.elem_codec(kind) : kind);
  const sameKind = (a, b) => a === b || (a !== undefined && b !== undefined && codecOf(a) === codecOf(b));

  // What a kind and the leaves of a type are called in the name of a view.
  const names = new WeakMap();
  let named = 0;
  const nameOf = (kind) => {
    if (typeof kind !== "object") return kind;
    const codec = rt.elem_codec(kind);
    if (!names.has(codec)) names.set(codec, "@" + named++);
    return names.get(codec);
  };
  const layoutOf = (leaves) => {
    if (leaves !== undefined && !names.has(leaves)) {
      names.set(leaves, leaves.map(([start, path, kind, count, stride]) => [start, path.join("."), nameOf(kind), count, stride].join(":")).join());
    }
    return names.get(leaves);
  };

  // A byte pointer into JavaScript values, which is what `scale` makes. Most are never
  // read: they are a step on the way to an address, a free or a cast back. So the view
  // is only built when somebody asks for `buf`, and one over values that have no byte
  // form, or that no other type was asked for (`to` is `null`), is the values themselves.
  class ByteSlot {
    constructor(of, at, to, shared = {}) {
      this.of = of;
      this.off = at;
      this.to = to;
      this.shared = shared;
    }

    get buf() {
      const { of, to } = this;
      if (to === null || (of.kind === undefined && of.leaves === undefined)) return of.buf;
      return (this.shared.view ??= viewOf(of, to, 0));
    }
  }

  // Whether `p` reads its buffer as something else than what is in it.
  const isRecast = (p) =>
    p instanceof ByteSlot || (p !== null && typeof p === "object" && recasts.has(p.buf));

  // The values `p` points into, however it reads them: the buffer, the key when they are one place
  // rather than a run (a field), the kind, the size and the leaves of each, and the byte `p` is at.
  const direct = ({ buf, off, fo, fs, fl, es }, size, kind, leaves) => {
    const isField = typeof off === "string" || fo !== undefined;
    return { buf, key: isField ? off : undefined, fo, fs, fl, kind, size, leaves, at: isField ? 0 : off * (es ?? size) };
  };

  // _storage(p, size, kind): the same, below the recast that `p` may be. `size` and `kind` describe the
  // pointee, for a pointer that is none.
  const storage = (p, size, kind) => {
    if (p instanceof ByteSlot) return { ...p.of, at: p.off };
    const view = recasts.get(p.buf);
    if (view !== undefined) return { ...view.of, at: view.phase + p.off * view.step };
    return p.es === undefined ? direct(p, size, kind) : direct(p, p.es, p.k ?? kind);
  };

  // Whether what `p` points into has another name, which is the one to compare and measure by.
  const isView = (p) => isRecast(p) || (p !== null && typeof p === "object" && rt._strided_of.has(p.buf));

  // _place(p, size, kind): `_storage`, down to the values that no view shows.
  const place = (p, size = 1, kind) => {
    let of = storage(p, size, kind);
    while (of.key === undefined) {
      const units = rt._strided_of.get(of.buf);
      const { of: below, phase: base, step } = recasts.get(of.buf) ?? { of: units, phase: units?.base, step: units?.step };
      if (below === undefined) break;
      of = { buf: below.buf, key: below.key, fo: below.fo, fs: below.fs, fl: below.fl, kind: below.kind, size: below.size ?? below.unit, leaves: below.leaves, at: base + (of.at / of.size) * step };
    }
    return of;
  };

  // The pointer to the value that `at` is the first byte of.
  const slotOf = ({ buf, key, fo, fs, fl, size, at }) => (
    fo !== undefined ? { buf, off: key, fo, fs, fl } : { buf, off: key ?? at / size }
  );

  // The value that has the byte `at` of the ones in `of`: its place, its kind, its size and the byte it
  // starts at. The padding of a struct has none. What leads there is made if `makes` says so.
  const valueAt = ({ buf, key, kind, size, leaves, step }, at, makes) => {
    const n = Math.floor(at / size);
    if (key !== undefined && n !== 0) return undefined;
    if (leaves === undefined) return { buf, off: key ?? n, kind, size, start: n * size };
    for (const [first, path, kind, count] of leaves) {
      const width = kind === "" ? 1 : kind === "#" ? step : rt.elem_codec(kind).size;
      const i = Math.floor((at - n * size - first) / width);
      if (i < 0 || i >= (count ?? 1)) continue;
      let slot = { buf, off: key ?? n };
      const into = (name, length) => {
        slot = { buf: makes ? rt.made(slot, length) : slot.buf?.[slot.off], off: name };
      };
      for (const name of path) into(name, typeof name === "number" ? 0 : undefined);
      if (count !== undefined && kind !== "") into(i, count);
      return { ...slot, kind, size: width, start: n * size + first + i * width };
    }
    return undefined;
  };

  // Reads or writes the `to` at byte `at`: the value that is there, or else one with the bytes of those
  // that are.
  const access = (of, to, at, store, value) => {
    const { buf, key, kind, size, leaves } = of;
    if (leaves !== undefined) {
      const found = valueAt(of, at, store);
      if (found?.start === at && sameKind(found.kind, to)) {
        if (store) found.buf[found.off] = value;
        return store ? value : found.buf?.[found.off];
      }
      if (to === "#") throw new Error("rustc_codegen_js: there is no value of this type at byte " + at + " of " + size + "-byte aggregates");
      rt.lin_init();
      const codec = rt.elem_codec(to);
      const sp = rt.sp;
      const tmp = rt.sp_alloc(codec.size, 16);
      const bytes = rt.U8.subarray(tmp, tmp + codec.size);
      if (store) {
        codec.set(tmp, value);
        rt._set_bytes_of({ ...of, at }, bytes, "write");
      } else {
        bytes.set(rt._bytes_of({ ...of, at }, codec.size, "read"));
        value = codec.load(tmp);
      }
      rt.sp_restore(sp);
      return value;
    }
    const codec = rt.elem_codec(to);
    const first = Math.floor(at / size);
    const last = Math.floor((at + codec.size - 1) / size);
    if (key !== undefined && (first !== 0 || last !== 0)) {
      throw new Error("rustc_codegen_js: byte " + at + " is outside of the " + size + "-byte field `" + key + "`");
    }
    rt.lin_init();
    const values = rt.elem_codec(kind);
    const sp = rt.sp;
    const tmp = rt.sp_alloc((last - first + 1) * size, 16);
    const each = (visit) => {
      for (let i = first; i <= last; i++) visit(key ?? i, tmp + (i - first) * size);
    };
    each((k, addr) => values.set(addr, buf[k]));
    const here = tmp + at - first * size;
    if (store) {
      codec.set(here, value);
      each((k, addr) => { buf[k] = values.load(addr); });
    } else {
      value = codec.load(here);
    }
    rt.sp_restore(sp);
    return value;
  };

  // The view of the values `of` as a run of `to`s, which have `step` bytes, that starts at byte `phase`.
  const viewOf = ({ buf, key, fo, fs, fl, kind, size, leaves }, to, phase, step = rt.elem_codec(to).size) => {
    const name = ["as", key, nameOf(kind), size, layoutOf(leaves), nameOf(to), step, phase].join("|");
    return rt._known(buf, name, () => {
      const of = { buf, key, fo, fs, fl, kind, size, leaves, step };
      const length = () => Math.floor(((key === undefined ? buf.length : 1) * size - phase) / step);
      const at = (i) => i * step + phase;
      const view = rt._indexed(length, (i) => access(of, to, at(i), false), (i, v) => access(of, to, at(i), true, v));
      recasts.set(view, { of, step, phase, to });
      return view;
    });
  };

  // The pointer to a `to` at byte `at` of the values in `of`.
  const typedSlot = (of, to, step = rt.elem_codec(to).size) => {
    if (of.leaves === undefined && sameKind(of.kind, to) && of.at % of.size === 0) return slotOf(of);
    const phase = ((of.at % step) + step) % step;
    return { buf: viewOf(of, to, phase, step), off: (of.at - phase) / step };
  };

  // _home(p): the place of the value that the byte `p` points to is in, whatever `p` goes through on the
  // way there, and how many bytes come before that (`rest`). `isRead` says whether `p` reads that value.
  const home = (p) => {
    let rest = 0;
    let isRead = true;
    while (isView(p)) {
      const s = isRecast(p) ? undefined : rt._strided_of.get(p.buf);
      if (s === undefined || (s.base + p.off * s.step) % s.unit !== 0) {
        const to = s === undefined ? (p instanceof ByteSlot ? p : recasts.get(p.buf)).to : undefined;
        const of = s === undefined ? storage(p) : { buf: s.buf, key: s.key, size: s.unit, leaves: s.leaves, at: s.base + p.off * s.step };
        const n = Math.floor(of.at / of.size);
        let found = valueAt(of, of.at);
        if (found === undefined || found.kind === "") found = { buf: of.buf, off: of.key ?? n, start: n * of.size };
        rest += of.at - found.start;
        isRead &&= s === undefined && found.kind !== undefined && sameKind(found.kind, to);
        p = found;
      } else {
        isRead &&= s.w !== undefined;
        p = rt._below(p);
      }
    }
    return { buf: p.buf, off: p.off, rest, isRead: isRead && rest === 0 };
  };

  // _leaf(p): the place of the value that `p` reads, or nothing if it reads one as something else.
  const leaf = (p) => {
    if (!isView(p)) return p;
    const { buf, off, isRead } = home(p);
    return isRead ? { buf, off } : undefined;
  };

  // What `p` points to, if that is anywhere in the object model.
  const target = (p) => {
    if (typeof p === "number") p = rt.lin_obj_get(p);
    if (p === null || typeof p !== "object") return undefined;
    if (!("buf" in p)) return rt.box(p);
    return p.buf === undefined || rt._dangling_of.has(p.buf) ? undefined : p;
  };

  // field(p, path): a pointer to an aggregate, as one to what `path` leads to in it.
  rt.field = (p, path) => {
    const into = (at, name) => ({ buf: rt.made(at, typeof name === "number" ? 0 : undefined), off: name });
    const start = target(p);
    return start === undefined ? p : path.reduce(into, start);
  };

  // run(p, size, to, step, leaves): a pointer to a `size`-byte aggregate, as one to the `to` that it
  // starts with, which has `step` bytes. Whatever comes after that is in reach: the rest of the
  // aggregate, and what is next to it. If there is nothing, the pointer is one to the field.
  rt.run = (p, size, to, step, leaves) => {
    const start = target(p);
    if (start === undefined) return p;
    const [[, path, , count], more] = leaves;
    const { buf, off } = start;
    const isAlone = typeof off === "string" || (off === 0 && buf.length === 1 && (count === undefined || !rt._blocks.has(buf)));
    if (more === undefined && isAlone) {
      const at = rt.field(start, path);
      return count === undefined ? at : { buf: rt.made(at, count), off: 0 };
    }
    return typedSlot(direct(start, size, undefined, leaves), to, step);
  };

  // recast(p, from, to, mk): `p`, a pointer to a `from`, as a pointer to a `to`. A slice
  // keeps its length. `from` is absent for a pointer that comes from nothing (`*const ()`),
  // which may remember it (`erase`).
  //
  // A heap block knows better than the type what is in it, because a `Vec` keeps its
  // storage as a `*mut u8` whatever its elements are. The first cast of a fresh block says
  // what they are, and fills a zeroed one with `mk`, which makes a zero of that type.
  rt.recast = (p, from, to, mk) => {
    const cast = (q) => (p.len === undefined || q === p ? q : { buf: q.buf, off: q.off, len: p.len });
    let erased;
    if (from === undefined && p !== null && typeof p === "object") {
      const isObject = p.buf === undefined && p.ptr === undefined && !rt._isBuf(p);
      if (isObject && to === "u8") {
        // The bytes of an object are where it is. One that is nowhere can still be freed.
        const place = rt._valid_box(p), size = place && rt._stride(place);
        return size > 1 ? rt.scale(place, size) : p;
      }
      ({ p, kind: erased } = rt._unerase(p, to));
    }
    if (p === null || typeof p !== "object" || rt.lin_addr(p) >= 0) {
      return p === null || typeof p !== "object" ? rt.lin_slot(p, to) : cast(rt.lin_slot(p, to));
    }
    if (p.buf === undefined || p.buf === null || rt._dangling_of.has(p.buf)) return p;
    if (p.buf._origin !== undefined && p.buf._origin_size !== undefined) return cast(rt._recast_origin(p, from, to, mk));
    if (!isRecast(p)) {
      const block = rt._heap_block(p.buf);
      const { size } = rt.elem_codec(to);
      if (block !== undefined && block.es === size) {
        if (block.fresh && (block.zeroed || p.buf.every((v) => v === undefined))) {
          if (from === "u8" && typeof to === "string" && size === 1 && to !== "u8") {
            block.fresh = false;
            block.kind = "u8";
            rt._retyped?.(p.buf, 1, "u8");
          } else {
            return cast(rt._retype(p, block, size, mk, to));
          }
        }
        from = block.kind ?? from;
      }
      from = p.k ?? from ?? erased;
      if (from === undefined ? p.es === undefined : sameKind(from, to)) return p;
    }
    const of = storage(p, from === undefined ? 1 : rt.elem_codec(from).size, from);
    rt._heap_block(of.buf);
    if (of.kind !== undefined || of.leaves !== undefined) return cast(typedSlot(of, to));
    // An aggregate, or what was behind a `*const dyn`. Only the value there knows what is in it.
    const bytes = rt._byte_slot(of);
    return cast(to === "u8" ? bytes : rt.unscale(bytes, rt.elem_codec(to).size, rt._like(to), to));
  };

  // The pointer `p` is once it stops reading its buffer as something else.
  const underlying = (p) => (isView(p) ? slotOf(place(p)) : p);

  // A snapshot of the `len` bytes at `p`, for a slice nobody writes to. It is as fast to
  // read as any byte array, and still knows the values it was taken from.
  const snapshot = (p, len) => {
    const bytes = rt._bytes(p, len, "from_raw_parts");
    const { at, ...of } = storage(p);
    recasts.set(bytes, { of, step: 1, phase: at, to: "u8" });
    return { buf: bytes, off: 0, len };
  };

  // wrap(p, path, mk, elemKind): pointer to a scalar as pointer to a single-field struct wrapping it.
  // Multi-element array/buffer pointers get a cached `_indexed` view so `.add(i)` works coherently.
  rt.wrap = (p, path, mk, elemKind) => {
    if (p === null || typeof p !== "object" || p.buf === undefined || rt._dangling_of.has(p.buf)) return p;
    if (mk !== undefined) {
      const block = rt._heap_block(p.buf);
      if (block?.fresh) return rt.unscale(p, 1, mk, undefined, [[0, path, "u8"]]);
      if (block !== undefined && typeof p.buf[p.off] !== "number" && typeof p.buf[p.off] !== "boolean") {
        if (block.es === 1 && block.leaves === undefined && block.kind !== undefined
            && p.buf.every((v) => v === undefined)) {
          block.leaves = [[0, path, block.kind]];
          block.kind = undefined;
          rt._retyped?.(p.buf, 1, undefined, block.leaves);
        }
        return p;
      }
    }
    let at = leaf(p);
    for (let i = path.length - 1; i >= 0 && at !== undefined; i--) {
      const { buf, off } = at;
      const isHome = off === path[i] && Object.keys(buf).length === 1;
      at = isHome ? rt._valid_box(buf) ?? (i === 0 ? rt.box(buf) : undefined) : undefined;
    }
    if (at !== undefined) return isView(p) ? underlying(p) : at;
    const makeWrapped = (get, set) => {
      let obj = {};
      Object.defineProperty(obj, path[path.length - 1], { get, set, enumerable: true });
      rt._struct_views.add(obj);
      for (let j = path.length - 2; j >= 0; j--) {
        const child = obj;
        obj = {};
        rt._boxes.set(child, { buf: obj, off: path[j], fo: 0 });
        Object.defineProperty(obj, path[j], {
          get: () => child,
          set: (v) => { if (v !== null && typeof v === "object") rt.overwrite(child, v); },
          enumerable: true,
        });
        rt._struct_views.add(obj);
      }
      return obj;
    };
    const isV = isView(p);
    const blk = rt._blocks.get(p.buf);
    const elemSz = (typeof elemKind === "number" ? elemKind : elemKind !== undefined ? rt.elem_codec(elemKind).size : undefined)
      ?? p.es ?? (blk && !blk.fresh && blk.es > 0 ? blk.es : undefined)
      ?? p.buf?.BYTES_PER_ELEMENT ?? rt._strided_of.get(p.buf)?.unit ?? rt._unit_of?.(p.buf) ?? 1;
    const elemK = (typeof elemKind === "string" || Array.isArray(elemKind) ? elemKind : undefined)
      ?? p.k ?? blk?.kind ?? (elemSz === 1 ? "u8" : undefined);
    if (typeof p.off !== "number" || p.fo !== undefined) {
      return rt._known(p.buf, `wrap:${typeof p.off}:${p.off}:${path}`, () => {
        const obj = makeWrapped(() => p.buf[p.off], (v) => { p.buf[p.off] = v; });
        const view = [obj];
        const base = isV ? place(p) : { buf: p.buf, key: p.off, fo: p.fo, fs: p.fs, fl: p.fl, kind: elemK, size: elemSz, at: 0 };
        rt._strided_of.set(view, {
          buf: base.buf, key: base.key, fo: base.fo, fs: base.fs, fl: base.fl,
          kind: base.kind, unit: base.size, base: base.at, step: elemSz, leaves: base.leaves,
        });
        rt._boxes.set(obj, { buf: view, off: 0 });
        return { buf: view, off: 0 };
      });
    }
    const key = "wrap:" + path.join(".");
    const wrapBuf = rt._known(p.buf, key, () => {
      const cache = new Map();
      const view = rt._indexed(
        () => p.buf.length,
        (i) => {
          let o = cache.get(i);
          if (o === undefined) {
            o = makeWrapped(() => p.buf[i], (v) => { p.buf[i] = v; });
            rt._boxes.set(o, { buf: view, off: i });
            cache.set(i, o);
          }
          return o;
        },
        (i, next) => {
          let cur = next;
          for (let j = 0; j < path.length && cur != null; j++) cur = cur[path[j]];
          p.buf[i] = cur;
        },
      );
      const base = isV ? place(p) : { buf: p.buf, key: undefined, kind: elemK, size: elemSz, at: p.off * elemSz };
      const step = p instanceof ByteSlot ? elemSz : isV ? (storage(p)?.step ?? elemSz) : elemSz;
      rt._strided_of.set(view, {
        buf: base.buf, key: base.key, fo: base.fo, fs: base.fs, fl: base.fl,
        kind: base.kind, unit: base.size, base: base.at - p.off * step, step, leaves: base.leaves,
      });
      return view;
    });
    return rt._known(p.buf, `wrap-slot:${p.off}:${key}`, () => ({ buf: wrapBuf, off: p.off }));
  };

  Object.assign(rt, {
    _is_recast: isRecast, _is_view: isView, _place: place, _is_byte_slot: (p) => p instanceof ByteSlot, _storage: storage,
    _aggregate: (p, size, leaves) => (p instanceof ByteSlot ? storage(p) : direct(p, size, undefined, leaves)),
    _byte_slot: ({ at, ...of }, to = "u8") => new ByteSlot(of, at, to), _typed_slot: typedSlot, _slot_of: slotOf,
    _moved: (p, n) => new ByteSlot(p.of, p.off + n, p.to, p.shared), _value_at: valueAt, _home: home, _leaf: leaf,
    _same_kind: sameKind, _underlying: underlying, _snapshot: snapshot,
  });
})();
