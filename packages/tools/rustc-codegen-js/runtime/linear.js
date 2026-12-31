// Linear memory & handle table (hybrid memory model):
// [0..4096) guard, [4096..HEAP_BASE) stack, [HEAP_BASE..len) heap,
// [0x40000000..0x7fffffff] synthetic object addrs, [0x80000001..0xffffffff] handles.
(() => {
  const PAGE_GUARD = 4096;
  const STACK_SIZE = 1024 * 1024;
  const HEAP_BASE = PAGE_GUARD + STACK_SIZE;
  const MAX_RESERVE = 1024 * 1024 * 1024;
  const MIN_RESERVE = 64 * 1024 * 1024;
  const HANDLE_TAG = 0x80000000;

  let buf = null;
  const live = new Map();
  const viewListeners = [];

  const createViews = () => {
    const rt = globalThis.__rt;
    rt.U8 = new Uint8Array(buf); rt.I8 = new Int8Array(buf);
    rt.U16 = new Uint16Array(buf); rt.I16 = new Int16Array(buf);
    rt.I32 = new Int32Array(buf); rt.U32 = new Uint32Array(buf);
    rt.F32 = new Float32Array(buf); rt.F64 = new Float64Array(buf);
    rt.U64 = new BigUint64Array(buf); rt.I64 = new BigInt64Array(buf);
    rt.DV = new DataView(buf);
    for (let i = 0; i < viewListeners.length; i++) viewListeners[i](rt.DV, rt.U8);
  };
  const onViews = (fn) => {
    if (buf === null) viewListeners.push(fn);
    else fn(globalThis.__rt.DV, globalThis.__rt.U8);
  };

  const reserve = () => {
    for (let size = MAX_RESERVE; ; size /= 2) {
      try { return new ArrayBuffer(size); } catch (error) { if (size <= MIN_RESERVE) throw error; }
    }
  };

  const init = () => {
    if (buf !== null) return;
    buf = reserve();
    globalThis.__rt.sp = HEAP_BASE;
    createViews();
  };

  const alignUp = (addr, align) => { const rem = addr % align; return rem === 0 ? addr : addr + (align - rem); };
  const classOf = (size) => 31 - Math.clz32(size);

  // Coalescing free-list allocator over `[brk, limit())`.
  const ranges = (brk, limit, what) => {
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
  const guarded = new Map();

  const linAlloc = (size, align) => {
    init();
    const n = Math.max(1, size >>> 0);
    const at = memory.take(n, Math.max(1, align >>> 0));
    live.set(at, n);
    return at;
  };

  // Allocates with leading (`a`) and trailing (`1`) guard bytes while recording exact `live` size `n`.
  const linAllocGuarded = (size, align, zeroed = false) => {
    init();
    const n = Math.max(1, size >>> 0);
    const a = Math.max(1, align >>> 0);
    const rawSize = a + n + 1;
    const raw = memory.take(rawSize, a);
    const at = (raw + a) >>> 0;
    live.set(at, n);
    guarded.set(at, { raw, rawSize });
    if (zeroed) globalThis.__rt.U8.fill(0, at, at + n);
    return at;
  };

  const linAllocZeroed = (size, align) => {
    const addr = linAlloc(size, align);
    globalThis.__rt.U8.fill(0, addr, addr + Math.max(1, size >>> 0));
    return addr;
  };

  const linDealloc = (addr, _size, _align) => {
    const p = addr >>> 0;
    const held = live.get(p);
    if (held === undefined) {
      throw new Error("rustc_codegen_js: linear address " + p + " does not name a live allocation");
    }
    live.delete(p);
    forget(p, held);
    const g = guarded.get(p);
    if (g !== undefined) { guarded.delete(p); memory.give(g.raw, g.rawSize); }
    else memory.give(p, held);
    globalThis.__rt._on_lin_free?.(p, held);
  };

  const linRealloc = (addr, _oldSize, align, newSize) => {
    init();
    const p = addr >>> 0;
    const held = live.get(p);
    if (held === undefined) {
      throw new Error("rustc_codegen_js: linear address " + p + " does not name a live allocation");
    }
    const n = Math.max(1, newSize >>> 0);
    if (n === held) return p;
    if (!guarded.has(p)) {
      if (n < held) {
        live.set(p, n);
        forget(p + n, held - n);
        memory.release(p + n, held - n);
        globalThis.__rt._on_lin_realloc?.(p, held, p, n);
        return p;
      }
      if (memory.extend(p, held, n)) {
        live.set(p, n);
        globalThis.__rt._on_lin_realloc?.(p, held, p, n);
        return p;
      }
    }
    const dst = linAlloc(n, align);
    linCopy(dst, p, Math.min(held, n));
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
      dv.setUint32(at, typeof to === "number" ? to + dv.getUint32(at, true) : globalThis.__rt.handle_of(to), true);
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
    const sVal = globalThis.__rt.from_handle(src);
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
    if (buf === null) return -1;
    if (globalThis.__rt._is_byte_slot(p)) {
      const of = globalThis.__rt._place(p);
      const base = linAddr({ buf: of.buf, off: of.key ?? 0 });
      return base < 0 ? -1 : (base + of.at) >>> 0;
    }
    const b = p.buf;
    const off = p.off;
    if (b === null || typeof b !== "object") return -1;
    if (b._origin !== undefined && b._origin_size !== undefined) {
      const base = linAddr(b._origin);
      return base < 0 ? -1 : (base + (off | 0) * (p.es ?? 1)) >>> 0;
    }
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

  // moveIn(buf, addr, kind): moves a JS array to linear memory behind a prototype Proxy.
  const moveIn = (from, addr, kind) => {
    const rt = globalThis.__rt;
    rt._bound_containers.add(from);
    rt._mark_bound_ancestors?.(from);
    const h = rt._homes?.get(from);
    if (h !== undefined && h.buf?.[h.off] === from) rt._addr_linear?.bindContainer(h.buf, h.off, from);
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

  const movedFields = new WeakMap();
  const moveField = (object, name, addr, kind) => {
    const rt = globalThis.__rt;
    const { get, set } = rt.elem_codec(kind);
    set(addr, object[name]);
    Object.defineProperty(object, name, { get: () => get(addr), set: (v) => set(addr, v), enumerable: true, configurable: true });
    if (!movedFields.has(object)) movedFields.set(object, new Map());
    movedFields.get(object).set(name, addr);
    rt._bound_containers.add(object);
    rt._mark_bound_ancestors?.(object);
    return addr;
  };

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
      else { settle(held, start + (i - off) * size, kind); i += held.length - off; }
    }
    return start + p.off * size;
  };

  // to_linear(p, align, kind): promotes object-model storage into linear memory on pointer cast.
  const toLinear = (p, align, kind) => {
    const rt = globalThis.__rt;
    if (kind === undefined && p !== null && typeof p === "object" && (p.buf !== undefined || rt._isBuf(p))) {
      ({ p, kind } = rt._unerase(p));
    }
    const at = linAddr(p);
    if (at >= 0) return at;
    if (p === null || typeof p !== "object" || p.buf === undefined) return rt.handle_of(p);
    init();
    if (p.buf?._origin !== undefined && p.buf._origin_size !== undefined) {
      const uw = rt._peel_origin(p);
      if (uw.p !== p) {
        if (uw.leaves !== undefined && uw.kind === undefined && !rt._is_view(uw.p)) {
          const res = rt._promote_aggregate?.(rt._aggregate(uw.p, uw.size, uw.leaves), align, uw.leaves);
          if (res !== undefined && res >= 0) return res;
        }
        return toLinear(uw.p, align, uw.kind ?? kind);
      }
    }
    const unwrapped = rt._unwrap_struct_view?.(p);
    if (unwrapped !== undefined) {
      if (unwrapped.isAggregate) {
        if (unwrapped.of.leaves !== undefined) {
          const res = rt._promote_aggregate?.(unwrapped.of, align, unwrapped.of.leaves);
          if (res !== undefined && res >= 0) return res;
        }
        if (unwrapped.directSlot !== undefined) return toLinear(unwrapped.directSlot, align, unwrapped.directSlot.k ?? kind);
        return rt.handle_of(p);
      }
      return (toLinear(unwrapped.slot, align, unwrapped.of?.kind ?? kind) + unwrapped.delta) >>> 0;
    }
    if (rt._is_view(p)) {
      if (kind !== undefined && rt._leaf(p) !== undefined) return moveLeaves(p, align, kind);
      const of = rt._place(p);
      if (of.kind === undefined && of.size !== 1) {
        const lvs = of.leaves ?? rt._blocks.get(of.buf)?.leaves ?? rt._addrs.get(of.buf)?.leaves;
        if (lvs !== undefined) {
          const res = rt._promote_aggregate?.(of, align, lvs);
          if (res !== undefined && res >= 0) return res;
        }
        return rt.handle_of(p);
      }
      const slot = of.fo !== undefined
        ? { buf: of.buf, off: of.key ?? 0, fo: of.fo, fs: of.fs, fl: of.fl }
        : { buf: of.buf, off: of.key ?? 0 };
      return toLinear(slot, align, of.kind) + of.at;
    }
    if (kind === undefined) return rt.handle_of(p);
    const { buf: from, off } = p;
    const { size } = rt.elem_codec(kind);
    if (typeof off === "string" || p.fo !== undefined) {
      const pre = rt._pre_settle_field?.(p, align, kind);
      if (pre >= 0) return pre;
      const lin = moveField(from, off, linAlloc(size, align), kind);
      rt._record_owned_lin?.(from, lin);
      return lin;
    }
    const home = homeOf(from, off);
    if (home !== undefined) return toLinear(home, align, kind);
    const pre = rt._pre_settle_linear?.(from, align, size, kind);
    if (pre >= 0) return (pre + off * size) >>> 0;
    const block = rt._heap_block(from);
    if (block !== undefined) {
      const held = block.kind ?? (block.fresh || block.es === 1 ? "u8" : size === block.es ? kind : undefined);
      if (held === undefined) return rt.handle_of(p);
      const exposed = rt._has_exposed_addr?.(from);
      const addr = exposed ? linAllocGuarded(block.bytes, align, block.zeroed)
        : (block.zeroed ? linAllocZeroed(block.bytes, align) : linAlloc(block.bytes, align));
      if (exposed) rt._on_settle_linear?.(from, addr, block.bytes, block.es, held);
      moveIn(from, addr, held);
      block.linear = addr;
      block.fresh = false;
    } else if (rt._isBuf(from) && !rt._dangling_of.has(from)) {
      const bytes = from.length * size;
      const exposed = rt._has_exposed_addr?.(from);
      const addr = exposed ? linAllocGuarded(bytes, align) : linAlloc(bytes, align);
      if (exposed) rt._on_settle_linear?.(from, addr, bytes, size, kind);
      else rt._record_owned_lin?.(from, addr);
      settle(from, addr, kind);
    } else {
      return rt.handle_of(p);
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

  const composeFields = (below, above) => {
    if (above === undefined) return below;
    if (below === undefined) return above;
    const out = {};
    for (const [name, [aPath, aHow, aTo]] of Object.entries(above)) {
      let cur = below, mapped = [], bHow, bTo, i = 0;
      while (cur !== undefined && i < aPath.length) {
        const entry = cur[aPath[i]];
        if (entry === undefined) break;
        const [srcPath, how, to] = entry;
        mapped.push(...srcPath); i++;
        if (how !== undefined && to === undefined) cur = how;
        else { bHow = how; bTo = to; cur = undefined; }
      }
      while (i < aPath.length) mapped.push(aPath[i++]);
      out[name] = aHow !== undefined && aTo === undefined && cur !== undefined ? [mapped, composeFields(cur, aHow)]
        : bHow !== undefined && aTo !== undefined ? [mapped, bHow, aTo]
        : aHow !== undefined ? (aTo !== undefined ? [mapped, aHow, aTo] : [mapped, aHow])
        : bHow !== undefined ? (bTo !== undefined ? [mapped, bHow, bTo] : [mapped, bHow]) : [mapped];
    }
    return out;
  };
  const stepOffset = (s) => (s.fo !== undefined ? s.fo : typeof s.off === "number" ? s.off * (globalThis.__rt._strided_of.get(s.buf)?.step ?? 0) : 0);
  const unwrapStructView = (p, extraFl) => {
    const rt = globalThis.__rt;
    if (p === null || typeof p !== "object" || p.buf === undefined || !rt._struct_views.has(p.buf)) return undefined;
    let fl = p.fl ?? extraFl, leafOff = p.off, delta = stepOffset(p), cur = p.buf;
    for (let d = 0; d < 16 && rt._struct_views.has(cur); d++) {
      const b = rt._valid_box(cur);
      if (b === undefined) return undefined;
      if (rt._struct_views.has(b.buf)) { delta += stepOffset(b); if (b.fl !== undefined) fl = b.fl; cur = b.buf; continue; }
      if (!rt._is_view(b)) return { slot: b, delta };
      const of = rt._place(b);
      if (rt._struct_views.has(of.buf)) {
        delta += of.at + (of.key !== undefined ? (of.fo ?? 0) : 0);
        if (of.fl !== undefined) fl = of.fl;
        if (of.key !== undefined) leafOff = of.key;
        cur = of.buf; continue;
      }
      const rFields = of.fields ?? rt._strided_of.get(b.buf)?.fields, totalAt = of.at + delta;
      const lvs = of.leaves ?? (of.kind === undefined ? (rt._blocks.get(of.buf)?.leaves ?? rt._addrs.get(of.buf)?.leaves ?? rt._addr_views?.mapRestructLeaves(rFields, fl)) : undefined);
      const fullOf = { ...of, leaves: lvs, fields: rFields, at: totalAt };
      if (of.key !== undefined) {
        const slot = of.fo !== undefined ? { buf: of.buf, off: of.key, fo: of.fo, fs: of.fs, fl: of.fl, k: of.kind, es: of.size } : { buf: of.buf, off: of.key, k: of.kind, es: of.size };
        return { slot, of: fullOf, delta: totalAt, isAggregate: of.kind === undefined && (lvs !== undefined || rFields !== undefined) };
      }
      if (of.kind === undefined && (of.size !== 1 || lvs !== undefined || rFields !== undefined)) {
        const elemIdx = of.size > 0 ? Math.floor(totalAt / of.size) : 0, rem = of.size > 0 ? totalAt - elemIdx * of.size : totalAt;
        let directSlot;
        if (rFields !== undefined && typeof leafOff === "string" && rFields[leafOff] !== undefined) {
          const [srcPath, how] = rFields[leafOff];
          let obj = of.buf?.[elemIdx];
          for (let i = 0; i < srcPath.length - 1 && obj != null; i++) obj = obj[srcPath[i]];
          if (obj !== null && typeof obj === "object") directSlot = { buf: obj, off: srcPath[srcPath.length - 1], fo: rem, k: typeof how === "string" ? how : undefined };
        }
        return { slot: { buf: of.buf, off: elemIdx, es: of.size }, of: fullOf, delta: rem, isAggregate: true, directSlot };
      }
      return of.size > 0 && totalAt % of.size === 0 ? { slot: { buf: of.buf, off: totalAt / of.size, k: of.kind, es: of.size }, of: fullOf, delta: 0 } : { slot: rt._byte_slot(fullOf, null), of: fullOf, delta: 0 };
    }
    return undefined;
  };

  const rt = globalThis.__rt;
  Object.assign(rt, {
    _compose_fields: composeFields, _unwrap_struct_view: unwrapStructView,
    lin_obj_get: linObjGet, lin_obj_set: linObjSet, try_linear: tryLinear,
    _ranges: ranges, sp: HEAP_BASE, lin_init: init, lin_alloc: linAlloc, lin_alloc_guarded: linAllocGuarded,
    lin_alloc_zeroed: linAllocZeroed, lin_realloc: linRealloc, lin_dealloc: linDealloc,
    lin_is_live: (addr) => live.has(addr >>> 0), lin_static: linStatic, lin_link: linLink, _ls: [],
    lin_addr: linAddr, _view_shapes: viewShapes, lin_copy: linCopy, lin_write_bytes: linWriteBytes,
    lin_compare_bytes: linCompareBytes, lin_eq: linEq, ptr_off: ptrOff, sp_alloc: spAlloc,
    sp_restore: spRestore, to_linear: toLinear, _move_field: moveField,
    _unmove_fields: (obj) => { movedFields.delete(obj); }, _settle: settle, _on_views: onViews,
  });
})();
