// ---------------------------------------------------------------------------
// Linear memory typed slots, slices, strings, enum tags, niches, and fat ptrs
// ---------------------------------------------------------------------------
//
// Depends on `runtime/linear.js` (`lin_init`, `ptr_off`, `handle_of`,
// `from_handle`, `_bool_view`, and typed-array views on `globalThis.__rt`).

(() => {
  const HANDLE_TAG = 0x80000000;

  const isLinearTypedBuf = (b) => {
    const u8 = globalThis.__rt.U8;
    return u8 !== undefined && b && b.buffer === u8.buffer && b.BYTES_PER_ELEMENT;
  };

  const DV_OPS = {
    u16: ["getUint16", "setUint16"], i16: ["getInt16", "setInt16"],
    u32: ["getUint32", "setUint32"], i32: ["getInt32", "setInt32"],
    f32: ["getFloat32", "setFloat32"], f64: ["getFloat64", "setFloat64"],
    u64: ["getBigUint64", "setBigUint64"], i64: ["getBigInt64", "setBigInt64"],
  };

  const unalignedSlot = (addr, kind) => {
    const p = addr >>> 0;
    const ops = DV_OPS[kind] || DV_OPS.u32;
    const proxy = new Proxy({}, {
      get: () => globalThis.__rt.DV[ops[0]](p, true),
      set: (_t, _k, v) => { globalThis.__rt.DV[ops[1]](p, v, true); return true; },
    });
    return { buf: proxy, off: 0, _linAddr: p };
  };

  const linStoreSlice = (addr, value) => {
    const rt = globalThis.__rt;
    rt.lin_init();
    const a = addr >>> 0;
    const dv = rt.DV;
    if (typeof value === "string") value = rt.str_bytes(value);
    if (value && typeof value === "object") {
      if (isLinearTypedBuf(value.buf)) {
        dv.setUint32(a, ((value.off | 0) * value.buf.BYTES_PER_ELEMENT) >>> 0, true);
        dv.setUint32(a + 4, value.len >>> 0, true);
        return;
      }
      dv.setUint32(a, rt.handle_of(value), true);
      dv.setUint32(a + 4, value.len >>> 0, true);
      return;
    }
    dv.setUint32(a, value >>> 0, true);
    dv.setUint32(a + 4, 0, true);
  };

  const SLICE_VIEWS = {
    u8: ["U8", 0], i8: ["I8", 0], u16: ["U16", 1], i16: ["I16", 1],
    u32: ["U32", 2], i32: ["I32", 2], f32: ["F32", 2], f64: ["F64", 3], u64: ["U64", 3], i64: ["I64", 3],
  };

  const linSlice = (addr, len, kind) => {
    const rt = globalThis.__rt;
    rt.lin_init();
    const p = rt.ptr_off(addr);
    if (kind === "bool") return { buf: rt._bool_view, off: p, len: len >>> 0 };
    const spec = SLICE_VIEWS[kind] || SLICE_VIEWS.u8;
    return { buf: rt[spec[0]], off: p >>> spec[1], len: len >>> 0 };
  };

  const linLoadSlice = (addr, kind, sub) => {
    const rt = globalThis.__rt;
    rt.lin_init();
    const p = rt.DV.getUint32(addr >>> 0, true);
    const len = rt.DV.getUint32((addr >>> 0) + 4, true);
    if ((p & HANDLE_TAG) !== 0) {
      const obj = rt.from_handle(p);
      if (typeof obj === "number") return { buf: rt.U8, off: obj, len };
      if (obj && typeof obj === "object" && obj.buf !== undefined) {
        return { buf: obj.buf, off: obj.off, len };
      }
      return obj;
    }
    if (kind === "bool") return { buf: rt._bool_view, off: p, len };
    if (kind === "str" || kind === "slice" || kind === "handle") {
      const arr = new Array(len);
      const step = kind === "handle" ? 4 : 8;
      for (let i = 0; i < len; i++) {
        const at = (p + i * step) >>> 0;
        arr[i] = kind === "str" ? linLoadStr(at)
          : kind === "slice" ? linLoadSlice(at, sub || "u8")
          : rt.from_handle(rt.DV.getUint32(at, true));
      }
      return { buf: arr, off: 0, len };
    }
    const spec = SLICE_VIEWS[kind] || SLICE_VIEWS.u8;
    return { buf: rt[spec[0]], off: p >>> spec[1], len };
  };

  const linLoadStr = (addr) => {
    const rt = globalThis.__rt;
    rt.lin_init();
    const p = rt.DV.getUint32(addr >>> 0, true);
    const len = rt.DV.getUint32((addr >>> 0) + 4, true);
    if ((p & HANDLE_TAG) !== 0) {
      const v = rt.from_handle(p);
      if (typeof v === "string") return v;
      if (v !== null && typeof v === "object" && v.buf !== undefined) {
        return rt.bytes_str(v.buf, v.off | 0, typeof v.len === "number" ? v.len : len);
      }
      return v;
    }
    return rt.bytes_str(rt.U8, p, len);
  };

  const linSlot = (addr, kind) => {
    const rt = globalThis.__rt;
    if (typeof addr !== "number") {
      if (addr !== null && typeof addr === "object") {
        if (addr._linAddr !== undefined) {
          addr = addr._linAddr >>> 0;
        } else if (addr._enumLinAddr !== undefined) {
          addr = addr._enumLinAddr >>> 0;
        } else if (
          Array.isArray(addr.buf) &&
          addr.buf[addr.off] &&
          typeof addr.buf[addr.off] === "object" &&
          addr.buf[addr.off]._enumLinAddr !== undefined
        ) {
          addr = addr.buf[addr.off]._enumLinAddr >>> 0;
        } else if (addr.buf === rt._bool_view) {
          addr = addr.off >>> 0;
        } else if (isLinearTypedBuf(addr.buf)) {
          addr = ((addr.off | 0) * addr.buf.BYTES_PER_ELEMENT) >>> 0;
        } else {
          return addr;
        }
      } else {
        return addr;
      }
    }
    rt.lin_init();
    const p = addr >>> 0;
    switch (kind) {
      case "u8": return { buf: rt.U8, off: p };
      case "i8": return { buf: rt.I8, off: p };
      case "bool": return { buf: rt._bool_view, off: p };
      case "u16": return (p & 1) === 0 ? { buf: rt.U16, off: p >>> 1 } : unalignedSlot(p, kind);
      case "i16": return (p & 1) === 0 ? { buf: rt.I16, off: p >>> 1 } : unalignedSlot(p, kind);
      case "u32": return (p & 3) === 0 ? { buf: rt.U32, off: p >>> 2 } : unalignedSlot(p, kind);
      case "i32": return (p & 3) === 0 ? { buf: rt.I32, off: p >>> 2 } : unalignedSlot(p, kind);
      case "f32": return (p & 3) === 0 ? { buf: rt.F32, off: p >>> 2 } : unalignedSlot(p, kind);
      case "f64": return (p & 7) === 0 ? { buf: rt.F64, off: p >>> 3 } : unalignedSlot(p, kind);
      case "u64": return (p & 7) === 0 ? { buf: rt.U64, off: p >>> 3 } : unalignedSlot(p, kind);
      case "i64": return (p & 7) === 0 ? { buf: rt.I64, off: p >>> 3 } : unalignedSlot(p, kind);
      case "str": return { buf: [linLoadStr(p)], off: 0 };
      case "handle":
        return {
          buf: {
            get 0() { return rt.from_handle(rt.DV.getUint32(p, true)); },
            set 0(v) { rt.DV.setUint32(p, rt.handle_of(v), true); },
          },
          off: 0,
          _linAddr: p,
        };
      default: return p;
    }
  };

  const readTagVal = (p, tagKind) => {
    const rt = globalThis.__rt;
    if (!tagKind || tagKind === "u8") return rt.U8[p];
    if (tagKind === "i8") return rt.DV.getInt8(p);
    const ops = DV_OPS[tagKind];
    return ops ? rt.DV[ops[0]](p, true) : rt.U8[p];
  };

  const writeTagVal = (p, tagKind, v) => {
    const rt = globalThis.__rt;
    if (!tagKind || tagKind === "u8") { rt.U8[p] = v; return; }
    if (tagKind === "i8") { rt.DV.setInt8(p, v); return; }
    const ops = DV_OPS[tagKind];
    if (ops) rt.DV[ops[1]](p, v, true);
    else rt.U8[p] = v;
  };

  const isIntTagMode = (names) => names === null || (Array.isArray(names) && typeof names[0] === "number");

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

  const linTagSlot = (addr, names, tagOff, tagKind, discrs) => {
    if (typeof addr !== "number") return addr;
    globalThis.__rt.lin_init();
    const base = addr >>> 0;
    const p = (base + (tagOff | 0)) >>> 0;
    return {
      buf: {
        get 0() { return decodeTag(readTagVal(p, tagKind), names, discrs); },
        set 0(v) { writeTagVal(p, tagKind, encodeTag(v, names, discrs)); },
      },
      off: 0,
      _enumLinAddr: base,
    };
  };

  const linZstEnum = (addr, names, tagOff, tagKind, discrs) => {
    if (typeof addr !== "number") return addr;
    globalThis.__rt.lin_init();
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
    const raw = globalThis.__rt.U8[addr >>> 0];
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
      globalThis.__rt.U8[p] = encodeNichePayload(val[field], pKind, pNames, pDiscrs);
    } else if (nStart >= 0 && idx >= nStart && idx <= nEnd) {
      globalThis.__rt.U8[p] = (nVal + (idx - nStart)) & 0xff;
    }
  };

  const linNicheEnum = (addr, names, untagged, nStart, nEnd, nVal, field, pKind, pNames, pDiscrs) => {
    if (typeof addr !== "number") return addr;
    globalThis.__rt.lin_init();
    const p = addr >>> 0;
    const hasNiche = nStart >= 0;
    const nCount = hasNiche ? ((nEnd - nStart) >>> 0) : -1;
    const intTag = names === null;
    const readTag = () => {
      if (!hasNiche) return intTag ? untagged : names[untagged];
      const raw = globalThis.__rt.U8[p];
      const rel = (raw - nVal) & 0xff;
      const idx = rel <= nCount ? nStart + rel : untagged;
      return intTag ? idx : names[idx];
    };
    const writeTag = (v) => {
      if (!hasNiche) return;
      const idx = intTag ? v : names.indexOf(v);
      if (idx >= nStart && idx <= nEnd) {
        globalThis.__rt.U8[p] = (nVal + (idx - nStart)) & 0xff;
      }
    };
    const readField = () => {
      const raw = globalThis.__rt.U8[p];
      return hasNiche && ((raw - nVal) & 0xff) <= nCount
        ? undefined
        : decodeNichePayload(raw, pKind, pNames, pDiscrs);
    };
    const writeField = (v) => {
      if (v !== undefined) {
        globalThis.__rt.U8[p] = encodeNichePayload(v, pKind, pNames, pDiscrs);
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

  const fromHandleSlot = (raw, kind) => {
    const h = raw >>> 0;
    if (h === 0) return 0;
    if ((h & HANDLE_TAG) !== 0) return globalThis.__rt.from_handle(h);
    return linSlot(h, kind);
  };

  const linStoreFat = (addr, value) => {
    const rt = globalThis.__rt;
    rt.lin_init();
    const a = addr >>> 0;
    const dv = rt.DV;
    if (value !== null && typeof value === "object") {
      dv.setUint32(a, rt.handle_of(value.ptr), true);
      dv.setUint32(a + 4, rt.handle_of(value.meta), true);
      return;
    }
    dv.setUint32(a, 0, true);
    dv.setUint32(a + 4, 0, true);
  };

  const linLoadFat = (addr) => {
    const rt = globalThis.__rt;
    rt.lin_init();
    const a = addr >>> 0;
    const dv = rt.DV;
    return {
      ptr: rt.from_handle(dv.getUint32(a, true)),
      meta: rt.from_handle(dv.getUint32(a + 4, true)),
    };
  };

  Object.assign(globalThis.__rt, {
    from_handle_slot: fromHandleSlot,
    lin_load_fat: linLoadFat, lin_store_fat: linStoreFat,
    lin_slot: linSlot, lin_tag_slot: linTagSlot, lin_zst_enum: linZstEnum,
    lin_niche_enum: linNicheEnum, lin_load_niche: linLoadNiche, lin_store_niche: linStoreNiche,
    lin_slice: linSlice, lin_store_slice: linStoreSlice, lin_load_slice: linLoadSlice,
    lin_load_str: linLoadStr,
  });
})();
