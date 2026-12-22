// ---------------------------------------------------------------------------
// Linear memory & handle table (hybrid memory model)
// ---------------------------------------------------------------------------
//
// Byte-backed Rust types live in one growable ArrayBuffer with exact wasm32
// 32-bit byte addresses:
//
//   [0 .. 4096)                  guard page (0 = null, 1..4095 = dangling align)
//   [4096 .. 4096 + STACK_SIZE)  linear stack (SP starts at top, grows down)
//   [HEAP_BASE .. buf.byteLength) linear heap (grows up, coalescing free list)
//   [0x80000001 .. 0xffffffff]   object-model handle space (bit 31 set)
//
// The buffer is initialized lazily on first use, so programs with no
// byte-backed types allocate zero bytes here.

(() => {
  const PAGE_GUARD = 4096;
  const STACK_SIZE = 1024 * 1024; // 1 MiB
  const HEAP_BASE = PAGE_GUARD + STACK_SIZE;
  const INITIAL_HEAP = 64 * 1024; // 64 KiB
  const HANDLE_TAG = 0x80000000;

  let buf = null;
  let brk = HEAP_BASE;
  // Live allocations: addr -> allocated byte size.
  const live = new Map();
  // Address-sorted disjoint free intervals: { base, size }.
  const freeList = [];
  const viewListeners = [];

  const syncViews = () => {
    const rt = globalThis.__rt;
    rt.U8 = new Uint8Array(buf);
    rt.I8 = new Int8Array(buf);
    rt.U16 = new Uint16Array(buf);
    rt.I16 = new Int16Array(buf);
    rt.I32 = new Int32Array(buf);
    rt.U32 = new Uint32Array(buf);
    rt.F32 = new Float32Array(buf);
    rt.F64 = new Float64Array(buf);
    rt.U64 = new BigUint64Array(buf);
    rt.I64 = new BigInt64Array(buf);
    rt.DV = new DataView(buf);
    for (let i = 0; i < viewListeners.length; i++) viewListeners[i](rt.DV, rt.U8);
  };
  const onViews = (fn) => { viewListeners.push(fn); if (buf !== null) fn(globalThis.__rt.DV, globalThis.__rt.U8); };

  const boolView = new Proxy(
    {},
    {
      get: (_t, k) => globalThis.__rt.U8[Number(k)] !== 0,
      set: (_t, k, v) => {
        globalThis.__rt.U8[Number(k)] = v ? 1 : 0;
        return true;
      },
    },
  );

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
    init();
    const a = addr >>> 0;
    const dv = globalThis.__rt.DV;
    if (typeof value === "string") value = globalThis.__rt.str_bytes(value);
    if (value && typeof value === "object") {
      if (buf !== null && value.buf && value.buf.buffer === buf && value.buf.BYTES_PER_ELEMENT) {
        dv.setUint32(a, ((value.off | 0) * value.buf.BYTES_PER_ELEMENT) >>> 0, true);
        dv.setUint32(a + 4, value.len >>> 0, true);
        return;
      }
      dv.setUint32(a, handleOf(value), true);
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
    init();
    const p = ptrOff(addr);
    if (kind === "bool") return { buf: boolView, off: p, len: len >>> 0 };
    const spec = SLICE_VIEWS[kind] || SLICE_VIEWS.u8;
    return { buf: globalThis.__rt[spec[0]], off: p >>> spec[1], len: len >>> 0 };
  };

  const linLoadSlice = (addr, kind, sub) => {
    init();
    const p = globalThis.__rt.DV.getUint32(addr >>> 0, true);
    const len = globalThis.__rt.DV.getUint32((addr >>> 0) + 4, true);
    if ((p & HANDLE_TAG) !== 0) {
      const obj = fromHandle(p);
      if (typeof obj === "number") return { buf: globalThis.__rt.U8, off: obj, len };
      if (obj && typeof obj === "object" && obj.buf !== undefined) {
        return { buf: obj.buf, off: obj.off, len };
      }
      return obj;
    }
    if (kind === "bool") return { buf: boolView, off: p, len };
    if (kind === "str" || kind === "slice" || kind === "handle") {
      const arr = new Array(len);
      const step = kind === "handle" ? 4 : 8;
      for (let i = 0; i < len; i++) {
        const at = (p + i * step) >>> 0;
        arr[i] = kind === "str" ? linLoadStr(at)
          : kind === "slice" ? linLoadSlice(at, sub || "u8")
          : fromHandle(globalThis.__rt.DV.getUint32(at, true));
      }
      return { buf: arr, off: 0, len };
    }
    const spec = SLICE_VIEWS[kind] || SLICE_VIEWS.u8;
    return { buf: globalThis.__rt[spec[0]], off: p >>> spec[1], len };
  };

  const linLoadStr = (addr) => {
    init();
    const p = globalThis.__rt.DV.getUint32(addr >>> 0, true);
    const len = globalThis.__rt.DV.getUint32((addr >>> 0) + 4, true);
    if ((p & HANDLE_TAG) !== 0) {
      const v = fromHandle(p);
      if (typeof v === "string") return v;
      if (v !== null && typeof v === "object" && v.buf !== undefined) {
        return globalThis.__rt.bytes_str(v.buf, v.off | 0, typeof v.len === "number" ? v.len : len);
      }
      return v;
    }
    return globalThis.__rt.bytes_str(globalThis.__rt.U8, p, len);
  };

  const linSlot = (addr, kind) => {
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
        } else if (addr.buf === boolView) {
          addr = addr.off >>> 0;
        } else if (buf !== null && addr.buf && addr.buf.buffer === buf && addr.buf.BYTES_PER_ELEMENT) {
          addr = ((addr.off | 0) * addr.buf.BYTES_PER_ELEMENT) >>> 0;
        } else {
          return addr;
        }
      } else {
        return addr;
      }
    }
    init();
    const p = addr >>> 0;
    const rt = globalThis.__rt;
    switch (kind) {
      case "u8": return { buf: rt.U8, off: p };
      case "i8": return { buf: rt.I8, off: p };
      case "bool": return { buf: boolView, off: p };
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
            get 0() { return fromHandle(rt.DV.getUint32(p, true)); },
            set 0(v) { rt.DV.setUint32(p, handleOf(v), true); },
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

  const decodeTag = (raw, names, discrs) => {
    if (!discrs) return names[raw] !== undefined ? names[raw] : names[0];
    const idx = discrs.indexOf(raw);
    return idx >= 0 ? names[idx] : names[0];
  };

  const encodeTag = (name, names, discrs) => {
    const idx = names.indexOf(name);
    if (idx < 0) return discrs ? discrs[0] : 0;
    return discrs ? discrs[idx] : idx;
  };

  const linTagSlot = (addr, names, tagOff, tagKind, discrs) => {
    if (typeof addr !== "number") return addr;
    init();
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
    init();
    const base = addr >>> 0;
    const p = (base + (tagOff | 0)) >>> 0;
    const obj = {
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
    if (nStart >= 0) {
      const rel = (raw - nVal) & 0xff;
      if (rel <= ((nEnd - nStart) >>> 0)) return { TAG: names[nStart + rel] };
    }
    return { TAG: names[untagged], [field]: decodeNichePayload(raw, pKind, pNames, pDiscrs) };
  };

  const linStoreNiche = (addr, val, names, untagged, nStart, nEnd, nVal, field, pKind, pNames, pDiscrs) => {
    if (val === null || typeof val !== "object") return;
    const p = addr >>> 0;
    const idx = names.indexOf(val.TAG);
    if (idx === untagged) {
      globalThis.__rt.U8[p] = encodeNichePayload(val[field], pKind, pNames, pDiscrs);
    } else if (nStart >= 0 && idx >= nStart && idx <= nEnd) {
      globalThis.__rt.U8[p] = (nVal + (idx - nStart)) & 0xff;
    }
  };

  const linNicheEnum = (addr, names, untagged, nStart, nEnd, nVal, field, pKind, pNames, pDiscrs) => {
    if (typeof addr !== "number") return addr;
    init();
    const p = addr >>> 0;
    const hasNiche = nStart >= 0;
    const nCount = hasNiche ? ((nEnd - nStart) >>> 0) : -1;
    const obj = {
      get TAG() {
        if (!hasNiche) return names[untagged];
        const raw = globalThis.__rt.U8[p];
        const rel = (raw - nVal) & 0xff;
        return rel <= nCount ? names[nStart + rel] : names[untagged];
      },
      set TAG(v) {
        if (!hasNiche) return;
        const idx = names.indexOf(v);
        if (idx >= nStart && idx <= nEnd) {
          globalThis.__rt.U8[p] = (nVal + (idx - nStart)) & 0xff;
        }
      },
      get [field]() {
        const raw = globalThis.__rt.U8[p];
        return hasNiche && ((raw - nVal) & 0xff) <= nCount
          ? undefined
          : decodeNichePayload(raw, pKind, pNames, pDiscrs);
      },
      set [field](v) {
        if (v !== undefined) {
          globalThis.__rt.U8[p] = encodeNichePayload(v, pKind, pNames, pDiscrs);
        }
      },
    };
    Object.defineProperty(obj, "_enumLinAddr", { value: p, enumerable: false });
    Object.defineProperty(obj, "_enumWrite", {
      value: (val) => linStoreNiche(p, val, names, untagged, nStart, nEnd, nVal, field, pKind, pNames, pDiscrs),
      enumerable: false,
    });
    return obj;
  };

  const init = () => {
    if (buf !== null) return;
    buf = new ArrayBuffer(HEAP_BASE + INITIAL_HEAP);
    brk = HEAP_BASE;
    globalThis.__rt.sp = HEAP_BASE;
    syncViews();
  };

  const ensureCapacity = (needed) => {
    if (needed <= buf.byteLength) return;
    if (needed >= HANDLE_TAG) {
      throw new Error("rustc_codegen_js: linear memory exceeded 2 GiB address limit");
    }
    let next = buf.byteLength;
    while (next < needed) {
      next = Math.min(HANDLE_TAG, next * 2);
    }
    const grown = new ArrayBuffer(next);
    new Uint8Array(grown).set(globalThis.__rt.U8);
    buf = grown;
    syncViews();
  };

  const alignUp = (addr, align) => {
    const rem = addr % align;
    return rem === 0 ? addr : addr + (align - rem);
  };

  const insertFree = (base, size) => {
    if (size <= 0) return;
    // Binary search for insertion index by base address.
    let lo = 0;
    let hi = freeList.length;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (freeList[mid].base < base) lo = mid + 1;
      else hi = mid;
    }
    freeList.splice(lo, 0, { base, size });
    // Coalesce with next interval.
    if (lo + 1 < freeList.length) {
      const cur = freeList[lo];
      const next = freeList[lo + 1];
      if (cur.base + cur.size === next.base) {
        cur.size += next.size;
        freeList.splice(lo + 1, 1);
      }
    }
    // Coalesce with previous interval.
    if (lo > 0) {
      const prev = freeList[lo - 1];
      const cur = freeList[lo];
      if (prev.base + prev.size === cur.base) {
        prev.size += cur.size;
        freeList.splice(lo, 1);
      }
    }
    // Reclaim tail back to brk when possible.
    const last = freeList[freeList.length - 1];
    if (last !== undefined && last.base + last.size === brk) {
      brk = last.base;
      freeList.pop();
    }
  };

  const linAlloc = (size, align) => {
    init();
    const n = Math.max(1, size >>> 0);
    const a = Math.max(1, align >>> 0);
    for (let i = 0; i < freeList.length; i++) {
      const entry = freeList[i];
      const aligned = alignUp(entry.base, a);
      const end = aligned + n;
      const entryEnd = entry.base + entry.size;
      if (end <= entryEnd) {
        freeList.splice(i, 1);
        const lead = aligned - entry.base;
        const trail = entryEnd - end;
        if (lead > 0) insertFree(entry.base, lead);
        if (trail > 0) insertFree(end, trail);
        live.set(aligned, n);
        return aligned >>> 0;
      }
    }
    const aligned = alignUp(brk, a);
    const lead = aligned - brk;
    const end = aligned + n;
    ensureCapacity(end);
    brk = end;
    if (lead > 0) insertFree(aligned - lead, lead);
    live.set(aligned, n);
    return aligned >>> 0;
  };

  const linAllocZeroed = (size, align) => {
    const addr = linAlloc(size, align);
    const n = Math.max(1, size >>> 0);
    globalThis.__rt.U8.fill(0, addr, addr + n);
    return addr;
  };

  const linDealloc = (addr, _size, _align) => {
    const p = addr >>> 0;
    const held = live.get(p);
    if (held === undefined) {
      throw new Error(
        "rustc_codegen_js: linear address " + p + " does not name a live allocation",
      );
    }
    live.delete(p);
    insertFree(p, held);
  };

  const linRealloc = (addr, _oldSize, align, newSize) => {
    init();
    const p = addr >>> 0;
    const held = live.get(p);
    if (held === undefined) {
      throw new Error(
        "rustc_codegen_js: linear address " + p + " does not name a live allocation",
      );
    }
    const n = Math.max(1, newSize >>> 0);
    if (n <= held) {
      if (n < held) {
        live.set(p, n);
        insertFree(p + n, held - n);
      }
      return p;
    }
    const extra = n - held;
    // Grow in place at the heap frontier.
    if (p + held === brk) {
      const end = p + n;
      ensureCapacity(end);
      brk = end;
      live.set(p, n);
      return p;
    }
    // Grow in place into an adjacent free interval.
    const nextStart = p + held;
    let lo = 0;
    let hi = freeList.length;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (freeList[mid].base < nextStart) lo = mid + 1;
      else hi = mid;
    }
    if (lo < freeList.length && freeList[lo].base === nextStart && freeList[lo].size >= extra) {
      const entry = freeList[lo];
      if (entry.size === extra) {
        freeList.splice(lo, 1);
      } else {
        entry.base += extra;
        entry.size -= extra;
      }
      live.set(p, n);
      return p;
    }
    const dst = linAlloc(n, align);
    globalThis.__rt.U8.copyWithin(dst, p, p + held);
    linDealloc(p, held, align);
    return dst;
  };

  const spAlloc = (size, align) => {
    init();
    const n = size >>> 0;
    const a = Math.max(1, align >>> 0);
    const next = Math.floor((globalThis.__rt.sp - n) / a) * a;
    if (next < PAGE_GUARD) {
      throw new Error("rustc_codegen_js: linear stack overflow");
    }
    globalThis.__rt.sp = next;
    return next >>> 0;
  };

  const spRestore = (saved) => {
    globalThis.__rt.sp = saved >>> 0;
  };

  const linStatic = (bytes, align, relocs) => {
    const addr = linAlloc(bytes.length, align);
    if (bytes.length > 0) {
      globalThis.__rt.U8.set(bytes, addr);
    }
    if (relocs !== undefined) {
      const dv = globalThis.__rt.DV;
      for (let i = 0; i < relocs.length; i += 2) {
        const off = relocs[i] | 0;
        const val = relocs[i + 1];
        if (typeof val === "number") {
          const addend = dv.getUint32(addr + off, true);
          dv.setUint32(addr + off, (val + addend) >>> 0, true);
        } else {
          dv.setUint32(addr + off, handleOf(val), true);
        }
      }
    }
    return addr;
  };

  const linCopy = (dst, src, bytes) => {
    if (bytes <= 0) return;
    const d = ptrOff(dst);
    const n = bytes >>> 0;
    const sVal = typeof src === "number" && (src & HANDLE_TAG) !== 0 ? fromHandle(src) : src;
    if (Array.isArray(sVal) || sVal instanceof Uint8Array) {
      const u8 = globalThis.__rt.U8;
      for (let i = 0; i < n && i < sVal.length; i++) u8[d + i] = sVal[i] & 0xff;
      return;
    }
    if (
      sVal !== null &&
      typeof sVal === "object" &&
      sVal.buf !== globalThis.__rt.U8 &&
      (Array.isArray(sVal.buf) || sVal.buf instanceof Uint8Array)
    ) {
      const blk = Array.isArray(sVal.buf) ? globalThis.__rt._heap_block(sVal.buf) : undefined;
      if (blk === undefined || blk.linear === undefined) {
        const u8 = globalThis.__rt.U8;
        const b = sVal.buf;
        const off = sVal.off | 0;
        for (let i = 0; i < n && off + i < b.length; i++) u8[d + i] = b[off + i] & 0xff;
        return;
      }
    }
    const s = ptrOff(sVal);
    globalThis.__rt.U8.copyWithin(d, s, s + n);
    if (linObjs.size > 0 && s + n > linObjMin && s <= linObjMax) {
      const end = s + n;
      const moved = [];
      if (n <= linObjs.size) {
        for (let k = s; k < end; k++) {
          if (linObjs.has(k)) moved.push([(d + (k - s)) >>> 0, linObjs.get(k)]);
        }
      } else {
        for (const [k, v] of linObjs) {
          if (k >= s && k < end) moved.push([(d + (k - s)) >>> 0, v]);
        }
      }
      for (let i = 0; i < moved.length; i++) {
        linObjSet(moved[i][0], moved[i][1]);
      }
    }
  };

  const ptrOff = (p) => {
    if (typeof p === "number") return p >>> 0;
    if (p === null || typeof p !== "object") return 0;
    if (p._enumLinAddr !== undefined) return p._enumLinAddr >>> 0;
    if (
      Array.isArray(p.buf) &&
      p.buf[p.off] &&
      typeof p.buf[p.off] === "object" &&
      p.buf[p.off]._enumLinAddr !== undefined
    ) {
      return p.buf[p.off]._enumLinAddr >>> 0;
    }
    if (buf !== null && p.buf && p.buf.buffer === buf && p.buf.BYTES_PER_ELEMENT) {
      return ((p.off | 0) * p.buf.BYTES_PER_ELEMENT) >>> 0;
    }
    if (p.buf !== undefined) {
      const blk = globalThis.__rt._heap_block(p.buf);
      if (blk !== undefined) return toLinear(p, 8);
    }
    return typeof p.off === "number" ? p.off >>> 0 : 0;
  };

  const linWriteBytes = (dst, byte, bytes) => {
    if (bytes <= 0) return;
    const b = byte & 0xff;
    const n = bytes >>> 0;
    if (dst !== null && typeof dst === "object") {
      if (dst.buf === globalThis.__rt.U8) {
        const off = dst.off >>> 0;
        globalThis.__rt.U8.fill(b, off, off + n);
        return;
      }
      if (Array.isArray(dst.buf)) {
        const off = dst.off >>> 0;
        const blk = globalThis.__rt._heap_block(dst.buf);
        if (blk !== undefined && blk.linear !== undefined) {
          const lin = (blk.linear + off) >>> 0;
          globalThis.__rt.U8.fill(b, lin, lin + n);
        }
        dst.buf.fill(b, off, off + n);
        return;
      }
    }
    const off = dst >>> 0;
    globalThis.__rt.U8.fill(b, off, off + n);
  };

  const linCompareBytes = (a, b, bytes) => {
    const n = bytes >>> 0;
    if (n === 0) return 0;
    const ab = typeof a === "number" ? globalThis.__rt.U8 : a.buf;
    const ao = typeof a === "number" ? (a >>> 0) : (a.off >>> 0);
    const bb = typeof b === "number" ? globalThis.__rt.U8 : b.buf;
    const bo = typeof b === "number" ? (b >>> 0) : (b.off >>> 0);
    for (let i = 0; i < n; i++) {
      const diff = (ab[ao + i] & 0xff) - (bb[bo + i] & 0xff);
      if (diff !== 0) return diff;
    }
    return 0;
  };

  const linEq = (a, b, bytes) => linCompareBytes(a, b, bytes) === 0;

  // -------------------------------------------------------------------------
  // Handle table for Object-model pointers stored in linear memory
  // -------------------------------------------------------------------------
  const handles = [undefined];
  const objHandles = new WeakMap();
  const slotHandles = new WeakMap();
  const primHandles = new Map();

  const allocHandle = (value) => {
    const idx = handles.length;
    if (idx >= (HANDLE_TAG >>> 3)) {
      throw new Error("rustc_codegen_js: object handle table exhausted");
    }
    handles.push(value);
    // Keep handles 8-byte aligned so pointer-alignment & tagged-pointer checks
    // (such as `core::fmt::Arguments` testing `args.addr() & 1`) never see a
    // spurious low bit on a real handle.
    return (HANDLE_TAG | (idx << 3)) >>> 0;
  };

  const slotKey = (p) => {
    const off = p.off;
    const sc = p.sc === undefined ? "" : ":" + p.sc;
    const w = p.w === undefined ? "" : "w" + p.w;
    const l = p.len === undefined ? "" : "#" + p.len;
    return String(off) + sc + w + l;
  };

  const handleOf = (value) => {
    if (value === null || value === undefined) return 0;
    if (typeof value === "number") return value >>> 0;
    if (typeof value === "object") {
      if ("buf" in value && value.buf !== null && typeof value.buf === "object") {
        if (!("len" in value)) {
          if (value._linAddr !== undefined) {
            return value._linAddr >>> 0;
          }
          if (
            Array.isArray(value.buf) &&
            value.buf[value.off] &&
            typeof value.buf[value.off] === "object" &&
            value.buf[value.off]._enumLinAddr !== undefined
          ) {
            return value.buf[value.off]._enumLinAddr >>> 0;
          }
          if (value.buf === boolView) {
            return (value.off | 0) >>> 0;
          }
          if (buf !== null && value.buf.buffer === buf && value.buf.BYTES_PER_ELEMENT) {
            return ((value.off | 0) * value.buf.BYTES_PER_ELEMENT) >>> 0;
          }
          if (value.buf === globalThis.__rt.U8) {
            return (value.off | 0) >>> 0;
          }
          const block = globalThis.__rt._blocks.get(value.buf);
          if (block !== undefined && block.linear !== undefined) {
            return (block.linear + (value.off | 0)) >>> 0;
          }
        }
        let byKey = slotHandles.get(value.buf);
        if (byKey === undefined) {
          byKey = new Map();
          slotHandles.set(value.buf, byKey);
        }
        const key = slotKey(value);
        let h = byKey.get(key);
        if (h === undefined) {
          h = allocHandle(value);
          byKey.set(key, h);
        }
        return h;
      }
      let h = objHandles.get(value);
      if (h === undefined) {
        h = allocHandle(value);
        objHandles.set(value, h);
      }
      return h;
    }
    // Functions, strings, symbols, bigints.
    let h = primHandles.get(value);
    if (h === undefined) {
      h = allocHandle(value);
      primHandles.set(value, h);
    }
    return h;
  };

  const fromHandle = (h) => {
    if (typeof h !== "number") return h;
    const u = h >>> 0;
    if (u === 0 || (u & HANDLE_TAG) === 0 || (u & 7) !== 0) return u;
    const idx = (u & 0x7fffffff) >>> 3;
    if (idx === 0 || idx >= handles.length) {
      // High-bit raw sentinel addresses (e.g. `usize::MAX` / `0xffffffff` used by `rc::Weak::new`).
      return u;
    }
    const v = handles[idx];
    if (v !== null && typeof v === "object" && Array.isArray(v.buf)) {
      const blk = globalThis.__rt._heap_block(v.buf);
      if (blk !== undefined && blk.linear !== undefined) {
        return (blk.linear + (v.off | 0)) >>> 0;
      }
    }
    return v;
  };

  // Converts a fresh or byte-granular JS heap block (or already-promoted block)
  // into a linear memory address when cast to a byte-backed pointee type.
  const toLinear = (p, align) => {
    if (typeof p === "number") return p >>> 0;
    if (p !== null && typeof p === "object" && p._enumLinAddr !== undefined) {
      return p._enumLinAddr >>> 0;
    }
    if (
      p !== null &&
      typeof p === "object" &&
      Array.isArray(p.buf) &&
      p.buf[p.off] &&
      typeof p.buf[p.off] === "object" &&
      p.buf[p.off]._enumLinAddr !== undefined
    ) {
      return p.buf[p.off]._enumLinAddr >>> 0;
    }
    if (p === null || typeof p !== "object" || p.buf === undefined) {
      return handleOf(p);
    }
    if (p._linAddr !== undefined) {
      return p._linAddr >>> 0;
    }
    if (p.buf === globalThis.__rt.U8 || p.buf === boolView) {
      return (p.off | 0) >>> 0;
    }
    if (buf !== null && p.buf.buffer === buf && p.buf.BYTES_PER_ELEMENT) {
      return ((p.off | 0) * p.buf.BYTES_PER_ELEMENT) >>> 0;
    }
    const block = globalThis.__rt._heap_block(p.buf);
    if (block !== undefined) {
      if (block.linear !== undefined) {
        return (block.linear + (p.off | 0)) >>> 0;
      }
      if (block.fresh || block.es === 1) {
        const addr = block.zeroed
          ? linAllocZeroed(block.bytes, align)
          : linAlloc(block.bytes, align);
        const bytes = globalThis.__rt.U8;
        for (let i = 0; i < block.bytes; i++) {
          const v = p.buf[i];
          if (typeof v === "number") {
            bytes[addr + i] = v & 0xff;
          } else if (v !== undefined) {
            linObjs.set((addr + i) >>> 0, v);
          }
        }
        block.linear = addr;
        block.fresh = false;
        return (addr + (p.off | 0)) >>> 0;
      }
    } else if (Array.isArray(p.buf) && !globalThis.__rt._dangling_of.has(p.buf)) {
      // JS-native `Vec<u8>` buffer promoted on demand when cast to a byte-backed pointer.
      const len = p.buf.length;
      const addr = linAlloc(len, align);
      const bytes = globalThis.__rt.U8;
      for (let i = 0; i < len; i++) {
        const v = p.buf[i];
        if (typeof v === "number") {
          bytes[addr + i] = v & 0xff;
        } else if (v !== undefined) {
          linObjs.set((addr + i) >>> 0, v);
        }
      }
      globalThis.__rt._blocks.set(p.buf, { bytes: len, es: 1, fresh: false, zeroed: false, linear: addr });
      return (addr + (p.off | 0)) >>> 0;
    }
    return handleOf(p);
  };

  const linObjs = new Map();
  let linObjMin = 0xffffffff;
  let linObjMax = 0;
  const linObjGet = (addr) => linObjs.get(addr >>> 0);
  const linObjSet = (addr, val) => {
    const k = addr >>> 0;
    if (k < linObjMin) linObjMin = k;
    if (k > linObjMax) linObjMax = k;
    linObjs.set(k, val);
  };

  const fromHandleSlot = (raw, kind) => {
    const h = raw >>> 0;
    if (h === 0) return 0;
    if ((h & HANDLE_TAG) !== 0) return fromHandle(h);
    return linSlot(h, kind);
  };

  const linStoreFat = (addr, value) => {
    init();
    const a = addr >>> 0;
    const dv = globalThis.__rt.DV;
    if (value !== null && typeof value === "object") {
      dv.setUint32(a, handleOf(value.ptr), true);
      dv.setUint32(a + 4, handleOf(value.meta), true);
      return;
    }
    dv.setUint32(a, 0, true);
    dv.setUint32(a + 4, 0, true);
  };

  const linLoadFat = (addr) => {
    init();
    const a = addr >>> 0;
    const dv = globalThis.__rt.DV;
    return {
      ptr: fromHandle(dv.getUint32(a, true)),
      meta: fromHandle(dv.getUint32(a + 4, true)),
    };
  };

  const tryLinear = (p, align) => {
    if (typeof p === "number") return p >>> 0;
    if (p !== null && typeof p === "object" && p.buf !== undefined) {
      if (p.buf === globalThis.__rt.U8) return (p.off | 0) >>> 0;
      if (buf !== null && p.buf.buffer === buf && p.buf.BYTES_PER_ELEMENT) {
        return ((p.off | 0) * p.buf.BYTES_PER_ELEMENT) >>> 0;
      }
      const blk = globalThis.__rt._heap_block(p.buf);
      if (blk !== undefined && (blk.linear !== undefined || blk.fresh || blk.es === 1)) {
        return toLinear(p, align);
      }
    }
    return -1;
  };

  const rt = globalThis.__rt;
  Object.assign(rt, {
    lin_obj_get: linObjGet, lin_obj_set: linObjSet, from_handle_slot: fromHandleSlot,
    lin_load_fat: linLoadFat, lin_store_fat: linStoreFat, try_linear: tryLinear,
    sp: HEAP_BASE, lin_init: init, lin_alloc: linAlloc, lin_alloc_zeroed: linAllocZeroed,
    lin_realloc: linRealloc, lin_dealloc: linDealloc, lin_is_live: (addr) => live.has(addr >>> 0),
    lin_static: linStatic, _ls: [],
    lin_copy: linCopy, lin_write_bytes: linWriteBytes, lin_compare_bytes: linCompareBytes,
    lin_eq: linEq, lin_slot: linSlot, lin_tag_slot: linTagSlot, lin_zst_enum: linZstEnum,
    lin_niche_enum: linNicheEnum, lin_load_niche: linLoadNiche, lin_store_niche: linStoreNiche,
    lin_slice: linSlice,
    lin_store_slice: linStoreSlice, lin_load_slice: linLoadSlice, lin_load_str: linLoadStr,
    ptr_off: ptrOff, sp_alloc: spAlloc, sp_restore: spRestore,
    handle_of: handleOf, from_handle: fromHandle, to_linear: toLinear, _on_views: onViews,
  });
})();
