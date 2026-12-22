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
    rt.I32 = new Int32Array(buf);
    rt.U32 = new Uint32Array(buf);
    rt.F32 = new Float32Array(buf);
    rt.F64 = new Float64Array(buf);
    rt.DV = new DataView(buf);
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

  const linStatic = (bytes, align) => {
    const addr = linAlloc(bytes.length, align);
    if (bytes.length > 0) {
      globalThis.__rt.U8.set(bytes, addr);
    }
    return addr;
  };

  const linCopy = (dst, src, bytes) => {
    if (bytes > 0) {
      globalThis.__rt.U8.copyWithin(dst >>> 0, src >>> 0, (src >>> 0) + (bytes >>> 0));
    }
  };

  const linWriteBytes = (dst, byte, bytes) => {
    if (bytes > 0) {
      globalThis.__rt.U8.fill(byte & 0xff, dst >>> 0, (dst >>> 0) + (bytes >>> 0));
    }
  };

  const linCompareBytes = (a, b, bytes) => {
    const u8 = globalThis.__rt.U8;
    const pa = a >>> 0;
    const pb = b >>> 0;
    const n = bytes >>> 0;
    for (let i = 0; i < n; i++) {
      const diff = u8[pa + i] - u8[pb + i];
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
        if (value.buf === globalThis.__rt.U8) {
          return (value.off | 0) >>> 0;
        }
        const block = globalThis.__rt._blocks.get(value.buf);
        if (block !== undefined && block.linear !== undefined) {
          return (block.linear + (value.off | 0)) >>> 0;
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
    return handles[idx];
  };

  // Converts a fresh JS heap block (or already-promoted block) into a linear
  // memory address when cast to a byte-backed pointee type.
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
      if (block.fresh) {
        const addr = block.zeroed
          ? linAllocZeroed(block.bytes, align)
          : linAlloc(block.bytes, align);
        const bytes = globalThis.__rt.U8;
        for (let i = 0; i < block.bytes; i++) {
          const v = p.buf[i];
          if (typeof v === "number") bytes[addr + i] = v & 0xff;
        }
        block.linear = addr;
        block.fresh = false;
        return (addr + (p.off | 0)) >>> 0;
      }
    }
    return handleOf(p);
  };

  const slice = (data, meta) => {
    if (typeof data === "number") {
      return { buf: globalThis.__rt.U8, off: data >>> 0, len: meta };
    }
    return { buf: data.buf, off: data.off, len: meta };
  };

  // align_offset(p, align, elemSize): Rust's `ptr::align_offset`.
  // Linear pointers compute the real element offset; Object-model slots return
  // `0` when already aligned (`align <= elemSize`) and `usize::MAX` otherwise so
  // SWAR/SIMD paths (`memchr`, `from_utf8`, `align_to`) take their scalar fallback.
  const alignOffset = (p, align, elemSize) => {
    const a = align >>> 0;
    if (a === 0 || (a & (a - 1)) !== 0) {
      throw new Error("align_offset: align is not a power-of-two");
    }
    let addr = -1;
    if (typeof p === "number") {
      addr = p >>> 0;
    } else if (p !== null && typeof p === "object" && p.buf === globalThis.__rt.U8) {
      addr = p.off >>> 0;
    }
    if (addr < 0) {
      return a <= elemSize ? 0 : 0xffffffff;
    }
    if (elemSize === 0) {
      return (addr & (a - 1)) === 0 ? 0 : 0xffffffff;
    }
    const rem = addr & (a - 1);
    if (rem === 0) return 0;
    const byteOff = a - rem;
    if (byteOff % elemSize !== 0) return 0xffffffff;
    return (byteOff / elemSize) >>> 0;
  };

  const rt = globalThis.__rt;
  rt.slice = slice;
  rt.align_offset = alignOffset;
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
  rt.sp_alloc = spAlloc;
  rt.sp_restore = spRestore;
  rt.handle_of = handleOf;
  rt.from_handle = fromHandle;
  rt.to_linear = toLinear;
})();
