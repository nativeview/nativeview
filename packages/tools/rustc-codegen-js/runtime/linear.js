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
  };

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

  const unalignedSlot = (addr, kind) => {
    const p = addr >>> 0;
    const proxy = new Proxy(
      {},
      {
        get: () => {
          const dv = globalThis.__rt.DV;
          switch (kind) {
            case "u16": return dv.getUint16(p, true);
            case "i16": return dv.getInt16(p, true);
            case "u32": return dv.getUint32(p, true);
            case "i32": return dv.getInt32(p, true);
            case "f32": return dv.getFloat32(p, true);
            case "f64": return dv.getFloat64(p, true);
            case "u64": return dv.getBigUint64(p, true);
            case "i64": return dv.getBigInt64(p, true);
            default: return dv.getUint32(p, true);
          }
        },
        set: (_t, _k, v) => {
          const dv = globalThis.__rt.DV;
          switch (kind) {
            case "u16": dv.setUint16(p, v, true); break;
            case "i16": dv.setInt16(p, v, true); break;
            case "u32": dv.setUint32(p, v, true); break;
            case "i32": dv.setInt32(p, v, true); break;
            case "f32": dv.setFloat32(p, v, true); break;
            case "f64": dv.setFloat64(p, v, true); break;
            case "u64": dv.setBigUint64(p, v, true); break;
            case "i64": dv.setBigInt64(p, v, true); break;
            default: dv.setUint32(p, v, true); break;
          }
          return true;
        },
      },
    );
    return { buf: proxy, off: 0, _linAddr: p };
  };

  const linStoreSlice = (addr, value) => {
    init();
    const a = addr >>> 0;
    const dv = globalThis.__rt.DV;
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

  const linLoadSlice = (addr, kind) => {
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
    const rt = globalThis.__rt;
    switch (kind) {
      case "u8": return { buf: rt.U8, off: p, len };
      case "i8": return { buf: rt.I8, off: p, len };
      case "u16": return { buf: rt.U16, off: p >>> 1, len };
      case "i16": return { buf: rt.I16, off: p >>> 1, len };
      case "u32": return { buf: rt.U32, off: p >>> 2, len };
      case "i32": return { buf: rt.I32, off: p >>> 2, len };
      case "f32": return { buf: rt.F32, off: p >>> 2, len };
      case "f64": return { buf: rt.F64, off: p >>> 3, len };
      case "u64": return { buf: rt.U64, off: p >>> 3, len };
      case "i64": return { buf: rt.I64, off: p >>> 3, len };
      default: return { buf: rt.U8, off: p, len };
    }
  };

  const linLoadStr = (addr) => {
    init();
    const p = globalThis.__rt.DV.getUint32(addr >>> 0, true);
    if ((p & HANDLE_TAG) !== 0) return fromHandle(p);
    const len = globalThis.__rt.DV.getUint32((addr >>> 0) + 4, true);
    return globalThis.__rt.bytes_str(globalThis.__rt.U8, p, len);
  };

  const linSlot = (addr, kind) => {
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
      default: return p;
    }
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
    if (Array.isArray(src)) {
      const u8 = globalThis.__rt.U8;
      for (let i = 0; i < n && i < src.length; i++) u8[d + i] = src[i] & 0xff;
      return;
    }
    const s = ptrOff(src);
    globalThis.__rt.U8.copyWithin(d, s, s + n);
    if (linObjs.size > 0) {
      const end = s + n;
      const moved = [];
      for (const [k, v] of linObjs) {
        if (k >= s && k < end) moved.push([(d + (k - s)) >>> 0, v]);
      }
      for (let i = 0; i < moved.length; i++) {
        linObjs.set(moved[i][0], moved[i][1]);
      }
    }
  };

  const ptrOff = (p) => (typeof p === "number" ? p >>> 0 : (p && typeof p.off === "number" ? p.off >>> 0 : 0));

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
    if (idx >= HANDLE_TAG) {
      throw new Error("rustc_codegen_js: object handle table exhausted");
    }
    handles.push(value);
    return (HANDLE_TAG | idx) >>> 0;
  };

  const slotKey = (p) => {
    const off = p.off;
    const sc = p.sc === undefined ? "" : ":" + p.sc;
    const w = p.w === undefined ? "" : "w" + p.w;
    return String(off) + sc + w;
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
    const u = h >>> 0;
    if (u === 0 || (u & HANDLE_TAG) === 0) return u;
    const idx = u & 0x7fffffff;
    if (idx === 0 || idx >= handles.length) {
      throw new Error("rustc_codegen_js: invalid object handle " + u);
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
    if (p === null || typeof p !== "object" || p.buf === undefined) {
      return handleOf(p);
    }
    if (p.buf === globalThis.__rt.U8) {
      return (p.off | 0) >>> 0;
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
    }
    return handleOf(p);
  };

  const linObjs = new Map();
  const linObjGet = (addr) => linObjs.get(addr >>> 0);
  const linObjSet = (addr, val) => { linObjs.set(addr >>> 0, val); };

  const fromHandleSlot = (raw, kind) => {
    const h = raw >>> 0;
    if (h === 0) return 0;
    if ((h & HANDLE_TAG) !== 0) return fromHandle(h);
    return linSlot(h, kind);
  };

  const rt = globalThis.__rt;
  rt.lin_obj_get = linObjGet;
  rt.lin_obj_set = linObjSet;
  rt.from_handle_slot = fromHandleSlot;
  rt.sp = HEAP_BASE;
  rt.lin_init = init;
  rt.lin_alloc = linAlloc;
  rt.lin_alloc_zeroed = linAllocZeroed;
  rt.lin_realloc = linRealloc;
  rt.lin_dealloc = linDealloc;
  rt.lin_static = linStatic;
  rt.lin_copy = linCopy;
  rt.lin_write_bytes = linWriteBytes;
  rt.lin_compare_bytes = linCompareBytes;
  rt.lin_eq = linEq;
  rt.lin_slot = linSlot;
  rt.lin_store_slice = linStoreSlice;
  rt.lin_load_slice = linLoadSlice;
  rt.lin_load_str = linLoadStr;
  rt.ptr_off = ptrOff;
  rt.sp_alloc = spAlloc;
  rt.sp_restore = spRestore;
  rt.handle_of = handleOf;
  rt.from_handle = fromHandle;
  rt.to_linear = toLinear;
})();
