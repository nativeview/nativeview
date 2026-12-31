// ---------------------------------------------------------------------------
// Linear memory element kinds: codecs, indexable views, slots and slices
// ---------------------------------------------------------------------------
//
// Object-mode code reads a pointer as `p.buf[p.off]` and a slice as
// `s.buf[s.off + i]`. For that to work over linear memory, `buf` has to be
// something whose `i`-th element is the `i`-th *Rust value* there. An element
// **kind** (`backend/src/ptr/kind.rs`) names how one value is encoded, and this
// file turns a kind into that `buf`:
//
//   u8 i8 u16 i16 u32 i32 f32 f64 u64 i64 u128 i128 bool
//   str      `&str`, a JavaScript string
//   dyn      a wide pointer to a trait object or a struct with an unsized tail
//   ptr      a thin pointer to anything without a kind, kept exactly as it was stored
//   *K       a thin pointer whose JavaScript form is a slot over a K
//   &K       a reference to an enum object, whose JavaScript form is that object
//   [K       a wide pointer to a slice of K
//   ^n       (only as the innermost kind) the kind n levels further out
//   [#v ..]  an array whose head ends in `#v`, `#o` or `#n`: a scalar enum, whose
//            element is its tag, a `{ TAG }` object, or a one-byte niche object
//
// Depends on `runtime/linear.js` (`lin_init`, `lin_addr`, `handle_of`,
// `from_handle`, and the typed arrays on `globalThis.__rt`).

(() => {
  const rt = globalThis.__rt;
  const HANDLE_TAG = 0x80000000;

  // `view` names the native typed array that indexes this kind when it is aligned.
  const scalar = (size, type, view, zero) => {
    const get = "get" + type;
    const set = "set" + type;
    return {
      size,
      view,
      get: (a) => rt.DV[get](a, true),
      // `undefined` is an uninitialized `MaybeUninit`. BigInt setters throw on it.
      set: (a, v) => { rt.DV[set](a, v ?? zero, true); },
    };
  };
  const wide = (hi) => ({
    size: 16,
    get: (a) => rt.DV.getBigUint64(a, true) | (rt.DV[hi](a + 8, true) << 64n),
    set: (a, v = 0n) => {
      rt.DV.setBigUint64(a, v, true);
      rt.DV.setBigUint64(a + 8, v >> 64n, true);
    },
  });
  const word = (load, store) => ({
    size: 4,
    get: (a) => load(rt.DV.getUint32(a, true)),
    set: (a, v) => rt.DV.setUint32(a, store(v), true),
  });

  const codecs = new Map(Object.entries({
    u8: scalar(1, "Uint8", "U8", 0), i8: scalar(1, "Int8", "I8", 0),
    u16: scalar(2, "Uint16", "U16", 0), i16: scalar(2, "Int16", "I16", 0),
    u32: scalar(4, "Uint32", "U32", 0), i32: scalar(4, "Int32", "I32", 0),
    f32: scalar(4, "Float32", "F32", 0), f64: scalar(8, "Float64", "F64", 0),
    u64: scalar(8, "BigUint64", "U64", 0n), i64: scalar(8, "BigInt64", "I64", 0n),
    u128: wide("getBigUint64"), i128: wide("getBigInt64"),
    bool: { size: 1, get: (a) => rt.U8[a] !== 0, set: (a, v) => { rt.U8[a] = v ? 1 : 0; } },
    str: { size: 8, get: (a) => linLoadStr(a), set: (a, v) => linStoreSlice(a, v) },
    dyn: { size: 8, get: (a) => linLoadFat(a), set: (a, v) => linStoreFat(a, v) },
    ptr: word((raw) => rt.from_handle(raw), (v) => rt.object_handle(v)),
  }));
  const enumCodecs = new WeakMap();

  // The kind one level in. `^n` counts levels from where it is written, so when it
  // names the level being stripped that level moves to the inside.
  const inner = (kind) => {
    if (typeof kind !== "string") return [kind[0].slice(1), ...kind.slice(1)];
    const back = kind.indexOf("^");
    return back > 0 && Number(kind.slice(back + 1)) === back
      ? kind.slice(1, back) + kind[0] + kind.slice(back)
      : kind.slice(1);
  };

  const compile = (kind) => {
    const head = typeof kind === "string" ? kind : kind[0];
    if (head[0] === "[") {
      const elem = inner(kind);
      return { size: 8, get: (a) => linLoadSlice(a, elem), set: (a, v) => linStoreSlice(a, v) };
    }
    if (head[0] === "*") {
      const pointee = inner(kind);
      return word((raw) => fromHandleSlot(raw, pointee), rt.handle_of);
    }
    if (head[0] === "&") {
      const pointee = inner(kind);
      return word((raw) => linGet(rt.from_handle(raw), pointee), rt.handle_of);
    }
    if (typeof kind === "string") throw new Error("rustc_codegen_js: unknown element kind `" + kind + "`");
    const [, size, ...meta] = kind;
    if (head === "#n") {
      return {
        size,
        get: (a) => linNicheEnum(a, ...meta),
        load: (a) => linLoadNiche(a, ...meta),
        set: (a, v) => linStoreNiche(a, v, ...meta),
      };
    }
    const [names, tagOff, tagKind, discrs] = meta;
    const readTag = (a) => decodeTag(readTagVal(a + (tagOff | 0), tagKind), names, discrs);
    const writeTag = (a, tag) => {
      if (tag !== undefined) writeTagVal(a + (tagOff | 0), tagKind, encodeTag(tag, names, discrs));
    };
    if (head === "#v") return { size, get: readTag, set: writeTag };
    const key = tagKey(kind);
    return {
      size,
      get: (a) => linZstEnum(a, ...meta),
      load: (a) => ({ [key]: readTag(a) }),
      set: (a, v) => writeTag(a, v?.[key]),
    };
  };

  // elem_codec(kind): `{ size, get(addr), load(addr), set(addr, value) }`, once per kind.
  // `get` is the element in place, which for an enum object is a live view of its bytes,
  // and `load` is the value moved out.
  const elemCodec = (kind) => {
    const cache = typeof kind === "string" ? codecs : enumCodecs;
    let codec = cache.get(kind);
    if (codec === undefined) {
      codec = compile(kind);
      cache.set(kind, codec);
    }
    codec.load ??= codec.get;
    return codec;
  };

  // pun(value, from, to, dims): the bytes of `value`, a `from` or an array of them however
  // deep, as a `to`, or as an array of them with the lengths `dims`.
  const pun = (value, from, to, dims = []) => {
    rt.lin_init();
    const source = elemCodec(from);
    const target = elemCodec(to);
    const flatten = (v) => (Array.isArray(v) || ArrayBuffer.isView(v) ? Array.from(v).flatMap(flatten) : [v]);
    const items = flatten(value);
    const sp = rt.sp;
    let at = rt.sp_alloc(Math.max(1, items.length * source.size), 16);
    items.forEach((v, i) => source.set(at + i * source.size, v));
    const build = (depth) => {
      if (depth < dims.length) return Array.from({ length: dims[depth] }, () => build(depth + 1));
      at += target.size;
      return target.load(at - target.size);
    };
    const result = build(0);
    rt.sp_restore(sp);
    return result;
  };

  // An array-like whose `i`-th element is the one at byte `i * size + phase`.
  const makeView = (codec, phase) => {
    const { size, get, set } = codec;
    const view = rt._indexed(
      () => Math.floor((rt.U8.length - phase) / size),
      (i) => get(i * size + phase),
      (i, v) => set(i * size + phase, v),
    );
    rt._view_shapes.set(view, { size, phase });
    return view;
  };

  // Alignment decides the view, never the offset: the elements at one phase share a
  // view whatever address they start at, so pointer arithmetic stays `off + n`, and a
  // `repr(packed)` field or an 8-byte `&str` on a 4-byte boundary is just another phase.
  const slotAt = (addr, codec) => {
    const phase = addr % codec.size;
    const off = (addr - phase) / codec.size;
    if (phase === 0 && codec.view !== undefined) return { buf: rt[codec.view], off };
    if (codec.views === undefined) codec.views = new Map();
    let buf = codec.views.get(phase);
    if (buf === undefined) {
      buf = makeView(codec, phase);
      codec.views.set(phase, buf);
    }
    return { buf, off };
  };

  // lin_slot(p, kind): the slot over a `kind` that `p` names. A slot into the object
  // model and the null address come back unchanged.
  const linSlot = (p, kind) => {
    if (p === 0) return 0;
    const addr = rt.lin_addr(p);
    if (addr < 0) return p;
    rt.lin_init();
    // An address nothing lives at: `usize::MAX`, or the synthetic one of an object.
    return addr < rt.U8.length ? slotAt(addr, elemCodec(kind)) : p;
  };

  // lin_get(p, kind): the enum object that `p` names, which is what a reference to one is.
  // In linear memory that is a live view of its bytes.
  const linGet = (p, kind) => {
    if (p === 0 || (p !== null && typeof p === "object" && p._enumLinAddr !== undefined)) return p;
    const addr = rt.lin_addr(p);
    if (addr < 0) return rt.tail_rec(p);
    rt.lin_init();
    return elemCodec(kind).get(addr);
  };

  // lin_ref(addr, kind): what a reference to the `kind` at `addr` is.
  const linRef = (addr, kind) => (kind[0] === "#o" || kind[0] === "#n" ? linGet(addr, kind) : linSlot(addr, kind));

  const linSlice = (p, len, kind) => {
    rt.lin_init();
    const { buf, off } = slotAt(rt.ptr_off(p), elemCodec(kind));
    return { buf, off, len: len >>> 0 };
  };

  // from_handle_slot(raw, kind): the pointer to a `kind` that the word `raw` encodes.
  const fromHandleSlot = (raw, kind) => {
    const p = rt.from_handle(raw >>> 0);
    return typeof p === "number" && p < HANDLE_TAG ? linSlot(p, kind) : p;
  };

  const linStoreSlice = (addr, value) => {
    rt.lin_init();
    const a = addr >>> 0;
    const s = typeof value === "string" ? rt.str_bytes(value) : value;
    const at = rt.lin_addr(s);
    rt.DV.setUint32(a, at >= 0 ? at : rt.object_handle(s), true);
    rt.DV.setUint32(a + 4, s?.len >>> 0, true);
  };

  const linLoadSlice = (addr, kind) => {
    rt.lin_init();
    const a = addr >>> 0;
    const p = rt.from_handle(rt.DV.getUint32(a, true));
    const len = rt.DV.getUint32(a + 4, true);
    if (typeof p === "number") return linSlice(p, len, kind);
    return p !== null && typeof p === "object" && p.buf !== undefined ? { buf: p.buf, off: p.off, len } : p;
  };

  const linLoadStr = (addr) => {
    rt.lin_init();
    const a = addr >>> 0;
    const p = rt.from_handle(rt.DV.getUint32(a, true));
    const len = rt.DV.getUint32(a + 4, true);
    if (typeof p === "number") return rt.bytes_str(rt.U8, p, len);
    if (p !== null && typeof p === "object" && p.buf !== undefined) {
      return rt.bytes_str(p.buf, p.off | 0, typeof p.len === "number" ? p.len : len);
    }
    return p;
  };

  const readTagVal = (p, tagKind) => elemCodec(tagKind || "u8").get(p);
  const writeTagVal = (p, tagKind, v) => elemCodec(tagKind || "u8").set(p, v);

  const isIntTagMode = (names) => names === null || (Array.isArray(names) && typeof names[0] === "number");
  // Where a value of `kind` keeps its tag, if it is an object that has one.
  const tagKey = ([head, , names]) => (head !== "#o" && head !== "#n" ? undefined : isIntTagMode(names) ? "$" : "TAG");

  const decodeTag = (raw, names, discrs) => {
    if (names === null) {
      if (!discrs) return raw;
      const idx = discrs.indexOf(raw);
      return idx >= 0 ? idx : 0;
    }
    if (!discrs) return names[raw] !== undefined ? names[raw] : names[0];
    const idx = discrs.indexOf(raw);
    return idx >= 0 ? names[idx] : names[0];
  };

  const encodeTag = (name, names, discrs) => {
    if (names === null) {
      return discrs ? (discrs[name] !== undefined ? discrs[name] : discrs[0]) : name;
    }
    const idx = names.indexOf(name);
    if (idx < 0) return discrs ? discrs[0] : 0;
    return discrs ? discrs[idx] : idx;
  };

  const linZstEnum = (addr, names, tagOff, tagKind, discrs) => {
    const base = addr >>> 0;
    const p = (base + (tagOff | 0)) >>> 0;
    const obj = isIntTagMode(names)
      ? {
          get $() { return decodeTag(readTagVal(p, tagKind), names, discrs); },
          set $(v) { writeTagVal(p, tagKind, encodeTag(v, names, discrs)); },
        }
      : {
          get TAG() { return decodeTag(readTagVal(p, tagKind), names, discrs); },
          set TAG(v) { writeTagVal(p, tagKind, encodeTag(v, names, discrs)); },
        };
    Object.defineProperty(obj, "_enumLinAddr", { value: base, enumerable: false });
    return obj;
  };

  const decodeNichePayload = (raw, pKind, pNames, pDiscrs) => {
    if (pKind === "tag") return decodeTag(raw, pNames, pDiscrs);
    if (pKind === "bool") return raw !== 0;
    if (pKind === "i8") return (raw << 24) >> 24;
    return raw & 0xff;
  };

  const encodeNichePayload = (v, pKind, pNames, pDiscrs) => {
    if (pKind === "tag") return encodeTag(v, pNames, pDiscrs);
    if (pKind === "bool") return v ? 1 : 0;
    return v & 0xff;
  };

  const linLoadNiche = (addr, names, untagged, nStart, nEnd, nVal, field, pKind, pNames, pDiscrs) => {
    const raw = rt.U8[addr >>> 0];
    const intTag = names === null;
    if (nStart >= 0) {
      const rel = (raw - nVal) & 0xff;
      if (rel <= ((nEnd - nStart) >>> 0)) {
        const tag = nStart + rel;
        return intTag ? { $: tag } : { TAG: names[tag] };
      }
    }
    const payload = decodeNichePayload(raw, pKind, pNames, pDiscrs);
    return intTag
      ? { $: untagged, [field]: payload }
      : { TAG: names[untagged], [field]: payload };
  };

  const linStoreNiche = (addr, val, names, untagged, nStart, nEnd, nVal, field, pKind, pNames, pDiscrs) => {
    if (val === null || typeof val !== "object") return;
    const p = addr >>> 0;
    const idx = names === null ? val.$ : names.indexOf(val.TAG);
    if (idx === untagged) {
      rt.U8[p] = encodeNichePayload(val[field], pKind, pNames, pDiscrs);
    } else if (nStart >= 0 && idx >= nStart && idx <= nEnd) {
      rt.U8[p] = (nVal + (idx - nStart)) & 0xff;
    }
  };

  const linNicheEnum = (addr, names, untagged, nStart, nEnd, nVal, field, pKind, pNames, pDiscrs) => {
    const p = addr >>> 0;
    const hasNiche = nStart >= 0;
    const nCount = hasNiche ? ((nEnd - nStart) >>> 0) : -1;
    const intTag = names === null;
    const readTag = () => {
      if (!hasNiche) return intTag ? untagged : names[untagged];
      const raw = rt.U8[p];
      const rel = (raw - nVal) & 0xff;
      const idx = rel <= nCount ? nStart + rel : untagged;
      return intTag ? idx : names[idx];
    };
    const writeTag = (v) => {
      if (!hasNiche) return;
      const idx = intTag ? v : names.indexOf(v);
      if (idx >= nStart && idx <= nEnd) {
        rt.U8[p] = (nVal + (idx - nStart)) & 0xff;
      }
    };
    const readField = () => {
      const raw = rt.U8[p];
      return hasNiche && ((raw - nVal) & 0xff) <= nCount
        ? undefined
        : decodeNichePayload(raw, pKind, pNames, pDiscrs);
    };
    const writeField = (v) => {
      if (v !== undefined) {
        rt.U8[p] = encodeNichePayload(v, pKind, pNames, pDiscrs);
      }
    };
    const obj = intTag
      ? {
          get $() { return readTag(); },
          set $(v) { writeTag(v); },
          get [field]() { return readField(); },
          set [field](v) { writeField(v); },
        }
      : {
          get TAG() { return readTag(); },
          set TAG(v) { writeTag(v); },
          get [field]() { return readField(); },
          set [field](v) { writeField(v); },
        };
    Object.defineProperty(obj, "_enumLinAddr", { value: p, enumerable: false });
    Object.defineProperty(obj, "_enumWrite", {
      value: (val) => linStoreNiche(p, val, names, untagged, nStart, nEnd, nVal, field, pKind, pNames, pDiscrs),
      enumerable: false,
    });
    return obj;
  };

  // A trait object's data half keeps its slot. The concrete type is erased, so an
  // address could never be turned back into the view its methods read through.
  const linStoreFat = (addr, value) => {
    rt.lin_init();
    const a = addr >>> 0;
    const { ptr, meta } = value ?? { ptr: 0, meta: 0 };
    rt.DV.setUint32(a, rt.object_handle(ptr), true);
    rt.DV.setUint32(a + 4, rt.handle_of(meta), true);
  };

  const linLoadFat = (addr) => {
    rt.lin_init();
    const a = addr >>> 0;
    return {
      ptr: rt.from_handle(rt.DV.getUint32(a, true)),
      meta: rt.from_handle(rt.DV.getUint32(a + 4, true)),
    };
  };

  // Handle table for Object-model pointers stored in linear memory (8-byte aligned handles).
  const handles = [undefined];
  const objHandles = new WeakMap();
  const slotHandles = new WeakMap();
  const primHandles = new Map();
  const allocHandle = (value) => {
    const idx = handles.length;
    if (idx >= (HANDLE_TAG >>> 3)) throw new Error("rustc_codegen_js: object handle table exhausted");
    handles.push(value);
    return (HANDLE_TAG | (idx << 3)) >>> 0;
  };
  const slotKey = (p) => {
    const sc = rt._is_byte_slot(p) ? ":" + p.of.size + ":" + p.of.key : "";
    const w = p.w === undefined ? "" : "w" + p.w;
    const l = p.len === undefined ? "" : "#" + p.len;
    return String(p.off) + sc + w + l;
  };
  const objectHandle = (value) => {
    if (value === null || value === undefined) return 0;
    if (typeof value === "number") return value >>> 0;
    if (typeof value === "object") {
      const owner = rt._is_byte_slot(value) ? value.of.buf : value.buf;
      if (owner !== null && typeof owner === "object") {
        let byKey = slotHandles.get(owner);
        if (byKey === undefined) slotHandles.set(owner, (byKey = new Map()));
        const key = slotKey(value);
        let h = byKey.get(key);
        if (h === undefined) byKey.set(key, (h = allocHandle(value)));
        return h;
      }
      let h = objHandles.get(value);
      if (h === undefined) objHandles.set(value, (h = allocHandle(value)));
      return h;
    }
    let h = primHandles.get(value);
    if (h === undefined) primHandles.set(value, (h = allocHandle(value)));
    return h;
  };
  const handleOf = (value) => {
    if (value !== null && typeof value === "object" && !("len" in value)) {
      const at = rt.lin_addr(value);
      if (at >= 0) return at;
    }
    return objectHandle(value);
  };
  const fromHandle = (h) => {
    if (typeof h !== "number") return h;
    const u = h >>> 0;
    if (u === 0 || (u & HANDLE_TAG) === 0 || (u & 7) !== 0) return u;
    const idx = (u & 0x7fffffff) >>> 3;
    if (idx === 0 || idx >= handles.length) return u;
    const v = handles[idx];
    if (v !== null && typeof v === "object" && rt._isBuf(v.buf)) {
      const at = rt.lin_addr(v);
      if (at >= 0) return at;
    }
    return v;
  };

  // Hybrid pointer/slice helpers shared across Object-model and linear memory.
  const dynField = (rec, key) => {
    const slot = rt._valid_box(rec);
    const block = slot && rt._blocks.get(slot.buf);
    if (block?.dynOffset !== undefined) {
      block.dynKey = key;
      if (block.dynBase !== undefined) return block.dynBase + block.dynOffset;
    }
    const v = rec[key];
    const isPtrVal = v !== null && typeof v === "object"
      && (("buf" in v && "off" in v) || ("ptr" in v && Array.isArray(v.meta)));
    if (v === null || typeof v !== "object" || isPtrVal) return { buf: rec, off: key };
    if (block?.dynOffset !== undefined) {
      rt._rc_of.set(v, slot);
      const old = rt._valid_box(v);
      if (!old) rt._boxes.set(v, { buf: rec, off: key });
    }
    return v;
  };
  const fatFieldPtr = (p, off, name, meta) => {
    const base = rt.lin_addr(p);
    if (base >= 0) {
      if (!Array.isArray(meta)) return (base + off) >>> 0;
      const addr = (base + rt._dyn_offset(meta, off)) >>> 0;
      const kind = meta[meta.length - 1];
      return typeof kind === "string" || (Array.isArray(kind) && typeof kind[0] === "string")
        ? linRef(addr, kind) : addr;
    }
    if (p !== null && typeof p === "object" && name !== undefined) {
      const rec = rt.tail_rec(p);
      return Array.isArray(meta) ? dynField(rec, name) : { buf: rec, off: name };
    }
    return p;
  };
  const sliceSlot = (s, idx, stride, kind) => {
    const base = rt.lin_addr(s);
    if (base >= 0) return linSlot((base + idx * stride) >>> 0, kind);
    return { buf: s.buf, off: (s.off | 0) + idx };
  };
  const readU64 = (p) => {
    const addr = rt.lin_addr(p);
    if (addr >= 0) return rt.DV.getBigUint64(addr, true);
    const v = p.buf[p.off];
    if (typeof v === "bigint") return v;
    const b = p.buf, o = p.off;
    const lo = ((b[o] & 0xff) | ((b[o + 1] & 0xff) << 8) | ((b[o + 2] & 0xff) << 16) | ((b[o + 3] & 0xff) << 24)) >>> 0;
    const hi = ((b[o + 4] & 0xff) | ((b[o + 5] & 0xff) << 8) | ((b[o + 6] & 0xff) << 16) | ((b[o + 7] & 0xff) << 24)) >>> 0;
    return (BigInt(hi) << 32n) | BigInt(lo);
  };
  const readI64 = (p) => BigInt.asIntN(64, readU64(p));
  const slicePtr = (p, kind) => {
    if (typeof p === "number") return p >>> 0;
    if (typeof p === "string") { const b = rt.str_bytes(p); return { buf: b.buf, off: b.off }; }
    if (p !== null && typeof p === "object" && p.buf !== undefined) {
      if (kind !== undefined && rt.lin_addr(p) >= 0) return linSlot(p, kind);
      return { buf: p.buf, off: p.off };
    }
    return p;
  };
  const slice = (data, meta, kind, elemOff, byteOff) => {
    if (typeof data === "number") {
      if ((data & HANDLE_TAG) !== 0) data = fromHandle(data);
      else if (data > 0 && data < 4096 && meta === 0) { const d = rt._dangling(data); return { buf: d.buf, off: d.off, len: 0 }; }
      else {
        const addr = (data + (byteOff | 0)) >>> 0;
        return kind && kind !== "u8" ? linSlice(addr, meta, kind) : { buf: rt.U8, off: addr, len: meta };
      }
    }
    if (Array.isArray(data) || ArrayBuffer.isView(data)) return { buf: data, off: elemOff | 0, len: meta };
    if (rt._is_byte_slot(data)) return rt._snapshot(data, meta);
    return { buf: data.buf, off: (data.off | 0) + (elemOff | 0), len: meta };
  };
  const sliceMut = (data, meta, kind) =>
    rt._is_byte_slot(data) && (data.of.kind ?? data.of.leaves) !== undefined
      ? { buf: data.buf, off: data.off, len: meta } : slice(data, meta, kind);

  // wrap(p, path, mk, elemKind): pointer to a scalar as pointer to a single-field struct wrapping it.
  // Supports plain arrays, struct fields, views, and offset struct-field/array ByteSlots (`to === null`).
  rt.wrap = (p, path, mk, elemKind) => {
    if (p === null || typeof p !== "object" || p.buf === undefined || rt._dangling_of.has(p.buf)) return p;
    if (mk !== undefined) {
      const block = rt._heap_block(p.buf);
      if (block?.fresh) return rt.unscale(p, 1, mk, undefined, [[0, path, "u8"]]);
      if (block !== undefined && typeof p.buf[p.off] !== "number" && typeof p.buf[p.off] !== "boolean") {
        if (block.es === 1 && block.leaves === undefined && block.kind !== undefined && p.buf.every((v) => v === undefined)) {
          block.leaves = [[0, path, block.kind]]; block.kind = undefined;
          rt._retyped?.(p.buf, 1, undefined, block.leaves);
        }
        return p;
      }
    }
    let at = rt._leaf(p);
    for (let i = path.length - 1; i >= 0 && at !== undefined; i--) {
      const { buf, off } = at;
      at = off === path[i] && Object.keys(buf).length === 1 ? (rt._valid_box(buf) ?? (i === 0 ? rt.box(buf) : undefined)) : undefined;
    }
    if (at !== undefined) return rt._is_view(p) ? rt._underlying(p) : at;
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
    const unwrapVal = (next) => { let c = next; for (let j = 0; j < path.length && c != null; j++) c = c[path[j]]; return c; };
    const setStrided = (view, base, baseOff, step) => rt._strided_of.set(view, {
      buf: base.buf, key: base.key, fo: base.fo, fs: base.fs, fl: base.fl,
      kind: base.kind, unit: base.size, base: baseOff, step, leaves: base.leaves,
    });
    const isBs = rt._is_byte_slot(p);
    const blk = isBs ? undefined : rt._blocks.get(p.buf);
    const elemSz = (typeof elemKind === "number" ? elemKind : elemKind !== undefined ? rt.elem_codec(elemKind).size : undefined)
      ?? p.es ?? (blk && !blk.fresh && blk.es > 0 ? blk.es : undefined)
      ?? (isBs ? (p.to !== null ? rt.elem_codec(p.to).size : p.of.size) : (p.buf?.BYTES_PER_ELEMENT ?? rt._strided_of.get(p.buf)?.unit ?? rt._unit_of?.(p.buf))) ?? 1;
    const elemK = (typeof elemKind === "string" || Array.isArray(elemKind) ? elemKind : undefined)
      ?? p.k ?? blk?.kind ?? (isBs ? (p.to !== null ? p.to : p.of.kind) : undefined) ?? (elemSz === 1 ? "u8" : undefined);
    const makeIndexedWrap = (lenFn, rd, wr, base, baseOff, step) => {
      const cache = new Map();
      const view = rt._indexed(lenFn, (i) => {
        let o = cache.get(i);
        if (o === undefined) { o = makeWrapped(() => rd(i), (v) => wr(i, v)); rt._boxes.set(o, { buf: view, off: i }); cache.set(i, o); }
        return o;
      }, (i, next) => wr(i, unwrapVal(next)));
      setStrided(view, base, baseOff, step);
      return view;
    };
    if (isBs && p.of.key !== undefined) {
      const base = rt._place(p);
      const wrapBuf = rt._known(base.buf, `wrap-field:${base.key}:${path.join(".")}`, () => {
        const rw = (i, store, v) => {
          const byteAt = i * elemSz;
          if (byteAt === 0 && elemSz === base.size && (base.kind === undefined || rt._same_kind(base.kind, elemK))) {
            if (store) base.buf[base.key] = v;
            return base.buf[base.key];
          }
          const s = rt._typed_slot({ ...base, at: byteAt }, elemK);
          if (store) s.buf[s.off] = v;
          return s.buf[s.off];
        };
        return makeIndexedWrap(() => Math.max(1, Math.floor(base.size / elemSz)), (i) => rw(i, false), (i, v) => rw(i, true, v), base, 0, elemSz);
      });
      return { buf: wrapBuf, off: elemSz > 0 ? p.off / elemSz : 0 };
    }
    if (isBs && p.to === null) {
      const base = rt._place(p);
      p = base.size === elemSz && p.off % elemSz === 0 && rt._same_kind(base.kind, elemK) ? rt._slot_of(base) : rt._typed_slot(base, elemK);
    }
    const isV = rt._is_view(p);
    if (typeof p.off !== "number" || p.fo !== undefined) {
      return rt._known(p.buf, `wrap:${typeof p.off}:${p.off}:${path}`, () => {
        const obj = makeWrapped(() => p.buf[p.off], (v) => { p.buf[p.off] = v; }), view = [obj];
        const base = isV ? rt._place(p) : { buf: p.buf, key: p.off, fo: p.fo, fs: p.fs, fl: p.fl, kind: elemK, size: elemSz, at: 0 };
        setStrided(view, base, base.at, elemSz);
        rt._boxes.set(obj, { buf: view, off: 0 });
        return { buf: view, off: 0 };
      });
    }
    const key = "wrap:" + path.join(".");
    const wrapBuf = rt._known(p.buf, key, () => {
      const base = isV ? rt._place(p) : { buf: p.buf, key: undefined, kind: elemK, size: elemSz, at: p.off * elemSz };
      const step = rt._is_byte_slot(p) ? elemSz : isV ? (rt._storage(p)?.step ?? elemSz) : elemSz;
      return makeIndexedWrap(() => p.buf.length, (i) => p.buf[i], (i, v) => { p.buf[i] = v; }, base, base.at - p.off * step, step);
    });
    return rt._known(p.buf, `wrap-slot:${p.off}:${key}`, () => ({ buf: wrapBuf, off: p.off }));
  };

  Object.assign(rt, {
    elem_codec: elemCodec, _tag_key: tagKey, pun, from_handle_slot: fromHandleSlot,
    handle_of: handleOf, object_handle: objectHandle, from_handle: fromHandle,
    dyn_field: dynField, fat_field_ptr: fatFieldPtr, slice_slot: sliceSlot,
    read_u64: readU64, read_i64: readI64, slice_ptr: slicePtr, slice, slice_mut: sliceMut,
    lin_load_fat: linLoadFat, lin_store_fat: linStoreFat,
    lin_slot: linSlot, lin_get: linGet, lin_ref: linRef, lin_load_niche: linLoadNiche, lin_store_niche: linStoreNiche,
    lin_slice: linSlice, lin_store_slice: linStoreSlice, lin_load_slice: linLoadSlice,
    lin_load_str: linLoadStr,
  });
})();
