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
//   [0x40000000 .. 0x7fffffff]   synthetic addresses of object-model buffers
//   [0x80000001 .. 0xffffffff]   object-model handle space (bit 31 set)
//
// The buffer is initialized lazily on first use, so programs with no
// byte-backed types allocate zero bytes here. It is reserved once and never
// moves: a slot holds the typed array it indexes, so replacing the buffer would
// leave every live `&mut u32` writing into the abandoned one. The reservation is
// address space, not memory: engines hand out zero pages and commit on touch.

(() => {
  const PAGE_GUARD = 4096;
  const STACK_SIZE = 1024 * 1024; // 1 MiB
  const HEAP_BASE = PAGE_GUARD + STACK_SIZE;
  const MAX_RESERVE = 1024 * 1024 * 1024; // the whole range below `_ADDR_BASE`
  const MIN_RESERVE = 64 * 1024 * 1024;
  const HANDLE_TAG = 0x80000000;

  let buf = null;
  // Live allocations: addr -> allocated byte size.
  const live = new Map();
  const viewListeners = [];

  const createViews = () => {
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
  // Runs `fn(DV, U8)` once, as soon as linear memory exists.
  const onViews = (fn) => {
    if (buf === null) viewListeners.push(fn);
    else fn(globalThis.__rt.DV, globalThis.__rt.U8);
  };

  // A device that cannot spare 1 GiB of address space gets the largest half of it that fits.
  const reserve = () => {
    for (let size = MAX_RESERVE; ; size /= 2) {
      try {
        return new ArrayBuffer(size);
      } catch (error) {
        if (size <= MIN_RESERVE) throw error;
      }
    }
  };

  const init = () => {
    if (buf !== null) return;
    buf = reserve();
    globalThis.__rt.sp = HEAP_BASE;
    createViews();
  };

  const alignUp = (addr, align) => {
    const rem = addr % align;
    return rem === 0 ? addr : addr + (align - rem);
  };
  const classOf = (size) => 31 - Math.clz32(size);

  // ranges(brk, limit, what): the addresses from `brk` up to `limit()`, for blocks of them. `take(n, a)` hands
  // out `n` at a multiple of `a`, `give(base, n)` gets them back, and `extend(base, held, n)` says whether
  // the block could grow where it is. `what` is there too little of, if there is no room.
  const ranges = (brk, limit, what) => {
    // The free blocks: their sizes by where they start and their starts by where they end, which is
    // how a block that is freed finds its neighbours, and a stack of starts for each power of two
    // that is at most the size, which is where a new block looks. A start stays on its stack when the
    // block is gone or has another size, and is skipped there. No free block ends at `brk`.
    const freeSizes = new Map();
    const freeStarts = new Map();
    const classes = Array.from({ length: 32 }, () => []);
    const counts = new Int32Array(32);
    let filled = 0;

    const isOfClass = (base, k) => classOf(freeSizes.get(base) ?? 0) === k;

    const addFree = (base, size) => {
      if (size === 0) return;
      const k = classOf(size);
      if (classes[k].length > 2 * counts[k] + 32) {
        classes[k] = [...new Set(classes[k])].filter((start) => isOfClass(start, k));
      }
      freeSizes.set(base, size);
      freeStarts.set(base + size, base);
      classes[k].push(base);
      counts[k]++;
      filled |= 1 << k;
    };

    // Takes the block at `base` off the free ones and returns its size.
    const takeFree = (base) => {
      const size = freeSizes.get(base), k = classOf(size);
      freeSizes.delete(base);
      freeStarts.delete(base + size);
      if (--counts[k] === 0) {
        classes[k].length = 0;
        filled &= ~(1 << k);
      }
      return size;
    };

    const release = (base, size) => {
      const before = freeStarts.get(base);
      if (before !== undefined) {
        size += takeFree(before);
        base = before;
      }
      if (freeSizes.has(base + size)) size += takeFree(base + size);
      if (base + size === brk) brk = base;
      else addFree(base, size);
    };

    // The start of a free block with room for `n` bytes at a multiple of `a`. Any block of a class
    // that is large enough has it. Of the ones that may have it, only the last `tries` are asked.
    const findFree = (n, a, tries) => {
      const most = n + a - 1;
      if (most >= 2 ** 30) return undefined;
      const roomy = classOf(most) + 1;
      for (let k = classOf(n); k < roomy; k++) {
        const starts = classes[k];
        for (let i = starts.length - 1; i >= 0 && tries > 0; i--, tries--) {
          const base = starts[i];
          if (isOfClass(base, k) && alignUp(base, a) + n <= base + freeSizes.get(base)) return base;
        }
      }
      const above = (filled >>> roomy) << roomy;
      if (above === 0) return undefined;
      const k = classOf(above & -above), starts = classes[k];
      while (!isOfClass(starts[starts.length - 1], k)) starts.pop();
      return starts[starts.length - 1];
    };

    // The blocks that were freed last, by their size, for the next ones of that size. What is around
    // them only matters once nothing else has room, so each is merged with it at most once.
    const recent = new Map();

    const mergeRecent = () => {
      for (const [size, starts] of recent) for (const start of starts) release(start, size);
      recent.clear();
    };

    const reach = (end) => {
      if (end > limit()) {
        throw new Error("rustc_codegen_js: " + what + " exhausted: " + end + " bytes needed, " + limit() + " reserved");
      }
      brk = end;
    };

    const take = (n, a) => {
      const same = recent.get(n);
      if (same !== undefined && same.length > 0 && same[same.length - 1] % a === 0) return same.pop();
      let base = findFree(n, a, 8);
      if (base === undefined && recent.size > 0) {
        mergeRecent();
        base = findFree(n, a, 8);
      }
      // Before there is no more, every block is asked.
      if (base === undefined && alignUp(brk, a) + n > limit()) base = findFree(n, a, Infinity);
      const start = base ?? brk;
      const aligned = alignUp(start, a);
      const end = aligned + n;
      if (base === undefined) reach(end);
      else addFree(end, start + takeFree(start) - end);
      addFree(start, aligned - start);
      return aligned;
    };

    const give = (base, n) => {
      const same = recent.get(n);
      if (same === undefined) recent.set(n, [base]);
      else same.push(base);
    };

    const extend = (base, held, n) => {
      mergeRecent();
      const end = base + held;
      if (end === brk) reach(base + n);
      else if (freeSizes.get(end) >= n - held) addFree(base + n, takeFree(end) - (n - held));
      else return false;
      return true;
    };
    return { take, give, release, extend };
  };

  const memory = ranges(HEAP_BASE, () => buf.byteLength, "linear memory");

  const linAlloc = (size, align) => {
    init();
    const n = Math.max(1, size >>> 0);
    const at = memory.take(n, Math.max(1, align >>> 0));
    live.set(at, n);
    return at;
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
    forget(p, held);
    memory.give(p, held);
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
        forget(p + n, held - n);
        memory.release(p + n, held - n);
      }
      return p;
    }
    if (memory.extend(p, held, n)) {
      live.set(p, n);
      return p;
    }
    const dst = linAlloc(n, align);
    linCopy(dst, p, held);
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
    forget(globalThis.__rt.sp, saved - globalThis.__rt.sp);
    globalThis.__rt.sp = saved >>> 0;
  };

  // linLink(addr, targets): points the bytes at `addr` at things. `targets` has the offset of each
  // pointer and what it points into, which is an address, from which the pointer has its own offset
  // already, or any JavaScript value.
  const linLink = (addr, targets) => {
    const dv = globalThis.__rt.DV;
    for (let i = 0; i < targets.length; i += 2) {
      const at = addr + targets[i];
      const to = targets[i + 1];
      dv.setUint32(at, typeof to === "number" ? to + dv.getUint32(at, true) : handleOf(to), true);
    }
  };

  const linStatic = (bytes, align, targets) => {
    const addr = linAlloc(bytes.length, align);
    globalThis.__rt.U8.set(bytes, addr);
    if (targets !== undefined) linLink(addr, targets);
    return addr;
  };

  const linCopy = (dst, src, bytes) => {
    if (bytes <= 0) return;
    const d = ptrOff(dst);
    const n = bytes >>> 0;
    const sVal = fromHandle(src);
    let s = linAddr(sVal);
    if (s < 0) {
      const isBuf = globalThis.__rt._isBuf;
      const b = isBuf(sVal) ? sVal : sVal.buf;
      if (isBuf(b)) {
        globalThis.__rt._heap_block(b);
        const u8 = globalThis.__rt.U8;
        const off = b === sVal ? 0 : sVal.off | 0;
        for (let i = 0; i < n && off + i < b.length; i++) u8[d + i] = b[off + i] & 0xff;
        return;
      }
      s = ptrOff(sVal);
    }
    globalThis.__rt.U8.copyWithin(d, s, s + n);
    const kept = objectsIn(s, n);
    forget(d, n);
    for (const [at, v] of kept) linObjSet(d + (at - s), v);
  };

  // Views over linear memory that are not native typed arrays (`linear_views.js`):
  // the proxy, and the `{ size, phase }` its indices are measured in.
  const viewShapes = new WeakMap();

  // Where element `i` of a view of somebody else's elements is: accessors onto a part of an array,
  // chunks of one, arrays in a row, or the fields of a struct. `rest` is how far into that it is.
  const homeOf = (view, i) => {
    const rt = globalThis.__rt;
    const home = rt._view_home.get(view);
    if (home !== undefined) return { buf: home.buf, off: typeof home.off === "string" ? home.off : home.off + i, rest: 0 };
    const p = { buf: view, off: i };
    return rt._is_view(p) ? rt._home(p) : undefined;
  };

  // lin_addr(p): the byte address `p` names, or -1 when it names an object-model
  // place. The one question every pointer helper asks before it decides whether
  // it is moving bytes or JavaScript values, whichever form the pointer took: an
  // address, a slot over a typed array or view, or an enum view object.
  const linAddr = (p) => {
    if (typeof p === "number") return p >>> 0;
    if (p === null || typeof p !== "object") return -1;
    if (p._enumLinAddr !== undefined) return p._enumLinAddr;
    if (buf === null || globalThis.__rt._is_byte_slot(p)) return -1;
    const b = p.buf;
    const off = p.off;
    if (b === null || typeof b !== "object") return -1;
    // The payload of a one-byte enum in linear memory is the enum's own byte, and moved fields
    // (struct string keys or tuple numeric keys) keep their linear address directly.
    const moved = movedFields.get(b)?.get(off);
    if (moved !== undefined) return moved;
    if (typeof off !== "number") return b._enumLinAddr ?? -1;
    if (b.buffer === buf) return (off * b.BYTES_PER_ELEMENT) >>> 0;
    const shape = viewShapes.get(b);
    if (shape !== undefined) return (off * shape.size + shape.phase) >>> 0;
    // Elements that moved live at their linear address from then on, whoever shows them.
    const block = globalThis.__rt._blocks.get(b);
    if (block !== undefined && block.linear !== undefined) return (block.linear + off * block.es) >>> 0;
    const home = homeOf(b, off);
    if (home !== undefined) {
      const at = linAddr(home);
      return at < 0 ? at : at + home.rest;
    }
    // `__rt.box` of an enum view: the box names the enum's own bytes.
    const held = Array.isArray(b) ? b[off] : undefined;
    return held !== null && typeof held === "object" && held._enumLinAddr !== undefined ? held._enumLinAddr : -1;
  };

  const ptrOff = (p) => {
    const at = linAddr(p);
    if (at >= 0) return at;
    if (p === null || typeof p !== "object") return 0;
    if (globalThis.__rt._isBuf(p.buf) && globalThis.__rt._heap_block(p.buf) !== undefined) return toLinear(p, 8);
    return typeof p.off === "number" ? p.off >>> 0 : 0;
  };

  const linWriteBytes = (dst, byte, bytes) => {
    if (bytes <= 0) return;
    const at = toLinear(dst, 8);
    forget(at, bytes >>> 0);
    globalThis.__rt.U8.fill(byte & 0xff, at, at + (bytes >>> 0));
  };

  const linCompareBytes = (a, b, bytes) => {
    const u8 = globalThis.__rt.U8;
    for (let i = 0; i < bytes; i++) {
      const diff = u8[a + i] - u8[b + i];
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
    const sc = globalThis.__rt._is_byte_slot(p) ? ":" + p.of.size + ":" + p.of.key : "";
    const w = p.w === undefined ? "" : "w" + p.w;
    const l = p.len === undefined ? "" : "#" + p.len;
    return String(off) + sc + w + l;
  };

  // object_handle(value): the word that brings back exactly `value`: a number is itself, and
  // anything else a handle, keyed by identity (a slot record by the place it names).
  const objectHandle = (value) => {
    if (value === null || value === undefined) return 0;
    if (typeof value === "number") return value >>> 0;
    if (typeof value === "object") {
      const owner = globalThis.__rt._is_byte_slot(value) ? value.of.buf : value.buf;
      if (owner !== null && typeof owner === "object") {
        let byKey = slotHandles.get(owner);
        if (byKey === undefined) {
          byKey = new Map();
          slotHandles.set(owner, byKey);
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

  // handle_of(value): the word a pointer with a known pointee is in linear memory. A place
  // in linear memory is its address, which a reader that knows the pointee turns back into
  // a slot (`from_handle_slot`); anything else is a handle.
  const handleOf = (value) => {
    if (value !== null && typeof value === "object" && !("len" in value)) {
      const at = linAddr(value);
      if (at >= 0) return at;
    }
    return objectHandle(value);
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
    if (v !== null && typeof v === "object" && globalThis.__rt._isBuf(v.buf)) {
      const at = linAddr(v);
      if (at >= 0) return at;
    }
    return v;
  };

  // moveIn(buf, addr, kind): moves the elements of a JavaScript array to `addr`, and makes
  // the array show what is there. It keeps nothing but its length, so that every index is
  // looked up on its prototype, which reads and writes the bytes: a pointer made before the
  // move, or a value that is the array, goes on naming the same elements.
  const moveIn = (from, addr, kind) => {
    const { get, set, size } = globalThis.__rt.elem_codec(kind);
    const at = (i) => addr + i * size;
    const put = (i, v) => {
      if (typeof v === "object" && v !== null && kind === "u8") return void linObjSet(at(i), v);
      if (linObjs.size > 0) linObjs.delete(at(i));
      set(at(i), v);
    };
    const { length } = from;
    for (let i = 0; i < length; i++) if (from[i] !== undefined) put(i, from[i]);
    const indexOf = (k) => (typeof k === "string" ? Number(k) : NaN);
    from.length = 0;
    from.length = length;
    Object.setPrototypeOf(from, new Proxy(Array.prototype, {
      get: (t, k, r) => {
        const i = indexOf(k);
        return Number.isInteger(i) ? linObjs.get(at(i)) ?? get(at(i)) : Reflect.get(t, k, r);
      },
      set: (t, k, v, r) => {
        const i = indexOf(k);
        if (!Number.isInteger(i)) return Reflect.set(t, k, v, r);
        put(i, v);
        return true;
      },
      has: (t, k) => {
        const i = indexOf(k);
        return Number.isInteger(i) ? i >= 0 && i < length : Reflect.has(t, k);
      },
    }));
  };

  // The fields that moved to linear memory, by the object they are of.
  const movedFields = new WeakMap();
  const moveField = (object, name, addr, kind) => {
    const { get, set } = globalThis.__rt.elem_codec(kind);
    set(addr, object[name]);
    Object.defineProperty(object, name, { get: () => get(addr), set: (v) => set(addr, v), enumerable: true, configurable: true });
    if (!movedFields.has(object)) movedFields.set(object, new Map());
    movedFields.get(object).set(name, addr);
    return addr;
  };

  // Moves the `kind`s that the view under `p` shows in a row, which are fields of structs, or elements of
  // several arrays, or of a part of one that moves as a whole.
  const moveLeaves = (p, align, kind) => {
    const rt = globalThis.__rt;
    const at = (i) => rt._leaf({ buf: p.buf, off: i });
    if (rt._strided_of.has(p.buf)) return toLinear(at(p.off), align, kind);
    const { size } = rt.elem_codec(kind);
    const { length } = p.buf;
    const start = linAlloc(length * size, align);
    for (let i = 0; i < length; ) {
      const { buf: held, off } = at(i);
      if (typeof off === "string") moveField(held, off, start + i++ * size, kind);
      else {
        settle(held, start + (i - off) * size, kind);
        i += held.length - off;
      }
    }
    return start + p.off * size;
  };

  // to_linear(p, align, kind): the address of `p`, for a pointer that is cast to something
  // that lives in linear memory. The elements it points into (a `kind` each) move there, all
  // of them: how many the new pointer reaches is known to nobody here, and what it writes
  // has to be seen through the old ones.
  // `kind` is absent for a pointer to bytes, and for one to nothing, which may remember it.
  const toLinear = (p, align, kind) => {
    const rt = globalThis.__rt;
    if (kind === undefined && p !== null && typeof p === "object" && (p.buf !== undefined || rt._isBuf(p))) {
      ({ p, kind } = rt._unerase(p));
    }
    const at = linAddr(p);
    if (at >= 0) return at;
    if (p === null || typeof p !== "object" || p.buf === undefined) return handleOf(p);
    init();
    if (rt._is_view(p)) {
      if (kind !== undefined && rt._leaf(p) !== undefined) return moveLeaves(p, align, kind);
      const of = rt._place(p);
      return of.kind === undefined && of.size !== 1
        ? handleOf(p)
        : toLinear({ buf: of.buf, off: of.key ?? 0 }, align, of.kind) + of.at;
    }
    if (kind === undefined) return handleOf(p);
    const { buf: from, off } = p;
    const { size } = rt.elem_codec(kind);
    if (typeof off === "string") return moveField(from, off, linAlloc(size, align), kind);
    const home = homeOf(from, off);
    if (home !== undefined) return toLinear(home, align, kind);
    const block = rt._heap_block(from);
    if (block !== undefined) {
      const held = block.kind ?? (block.fresh || block.es === 1 ? "u8" : size === block.es ? kind : undefined);
      if (held === undefined) return handleOf(p);
      const addr = block.zeroed ? linAllocZeroed(block.bytes, align) : linAlloc(block.bytes, align);
      moveIn(from, addr, held);
      block.linear = addr;
      block.fresh = false;
    } else if (rt._isBuf(from) && !rt._dangling_of.has(from)) {
      settle(from, linAlloc(from.length * size, align), kind);
    } else {
      return handleOf(p);
    }
    return linAddr(p);
  };

  // Moves an array that is no heap block to `addr`, and remembers where it is.
  const settle = (from, addr, kind) => {
    const { size } = globalThis.__rt.elem_codec(kind);
    if (from instanceof Uint8Array) globalThis.__rt.U8.set(from, addr);
    else moveIn(from, addr, kind);
    globalThis.__rt._blocks.set(from, { bytes: from.length * size, es: size, kind, fresh: false, zeroed: false, linear: addr });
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
  // The objects at `n` addresses from `start` on, by address, and how to forget them, because something
  // else is about to be there.
  const NONE = Object.freeze([]);
  const objectsIn = (start, n) => {
    if (linObjs.size === 0 || start > linObjMax || start + n <= linObjMin) return NONE;
    if (n > linObjs.size) return [...linObjs].filter(([at]) => at >= start && at < start + n);
    return Array.from({ length: n }, (_, i) => [start + i, linObjs.get(start + i)]).filter(([, v]) => v !== undefined);
  };
  const forget = (start, n) => { for (const [at] of objectsIn(start, n)) linObjs.delete(at); };

  const tryLinear = (p, align) => {
    const at = linAddr(p);
    if (at >= 0) return at;
    if (p !== null && typeof p === "object" && p.buf !== undefined) {
      const blk = globalThis.__rt._heap_block(p.buf);
      if (blk !== undefined && (blk.linear !== undefined || blk.fresh || blk.es === 1)) {
        return toLinear(p, align);
      }
    }
    return -1;
  };

  const rt = globalThis.__rt;
  Object.assign(rt, {
    lin_obj_get: linObjGet, lin_obj_set: linObjSet, try_linear: tryLinear,
    _ranges: ranges, sp: HEAP_BASE, lin_init: init, lin_alloc: linAlloc, lin_alloc_zeroed: linAllocZeroed,
    lin_realloc: linRealloc, lin_dealloc: linDealloc, lin_is_live: (addr) => live.has(addr >>> 0),
    lin_static: linStatic, lin_link: linLink, _ls: [], lin_addr: linAddr, _view_shapes: viewShapes,
    lin_copy: linCopy, lin_write_bytes: linWriteBytes, lin_compare_bytes: linCompareBytes,
    lin_eq: linEq, ptr_off: ptrOff, sp_alloc: spAlloc, sp_restore: spRestore,
    handle_of: handleOf, object_handle: objectHandle, from_handle: fromHandle, to_linear: toLinear,
    _move_field: moveField, _settle: settle, _on_views: onViews,
  });
})();
