// Addresses of object-model pointers: a range per buffer, expose, and the way back.
// Loaded after `casts.js` and `addr_views.js`.
//
// The four properties this scheme exists for: a base is never zero, so `is_null()` is false for every
// real pointer and true only for `null()`; a base is at least 4096, so `NonNull::dangling()` (an
// alignment, always smaller) never collides with one; an address is a multiple of the element size,
// so alignment predicates answer correctly; and the low bits are therefore determined by the element
// size, which is what `fmt::Arguments` tests when it looks at `bits & 1`.
globalThis.__rt._ADDR_BASE = 0x40000000;
globalThis.__rt._addrs = new WeakMap();
globalThis.__rt._exposed = new Map();
(() => {
  const rt = globalThis.__rt;
  const { _ADDR_BASE, _addrs, _exposed } = rt;
  const { leavesMatch, elementLeaves, arrayElementLayout, leavesMatchObject, resolveFrom } = rt._addr_views;
  const END = 0x80000000, SMALLEST = 256;
  let space;

  // A range is `{ base, size, stride, uses, buf, whole, linear, others, fieldOffs, unit, kind, leaves }`.
  const hide = (range) => {
    _exposed.delete(range.base);
    range.uses = 0;
    range.buf = range.others = range.subBufs = range.unit = range.kind = range.leaves = range.linear = undefined;
    range.whole = false;
  };
  const vacate = (range) => {
    if (range === undefined || range.size === 0) return;
    hide(range);
    range.fieldOffs = undefined;
    space.give(range.base, range.size);
    range.size = 0;
  };
  const gone = typeof FinalizationRegistry === "function" ? new FinalizationRegistry(vacate) : undefined;

  const rangeFor = (buf, size) => {
    const block = rt._blocks.get(buf);
    const bytes = block?.bytes ?? buf.byteLength ?? (Array.isArray(buf) ? buf.length * size : size);
    const room = 2 ** (32 - Math.clz32(Math.max(bytes, (block?.align ?? 1) - 1, SMALLEST - 1)));
    space ??= rt._ranges(_ADDR_BASE, () => END, "addresses");
    const range = {
      base: space.take(room, room), size: room, stride: size, uses: 0, buf: undefined, whole: false,
      linear: undefined, others: undefined, subBufs: undefined, fieldOffs: undefined,
      unit: undefined, kind: undefined, leaves: undefined,
    };
    _addrs.set(buf, range);
    gone?.register(buf, range);
    return range;
  };

  const rangeAt = (a) => {
    const range = _exposed.get(a);
    if (range !== undefined || _exposed.size === 0) return range;
    for (let size = SMALLEST; size < _ADDR_BASE; size *= 2) {
      const range = _exposed.get(a - (a % size));
      if (range !== undefined && a < range.base + range.size) return range;
    }
    return undefined;
  };

  const validHome = (obj) => {
    if (obj === null || typeof obj !== "object") return undefined;
    const h = rt._homes?.get(obj);
    return h !== undefined && h.buf?.[h.off] === obj ? h : undefined;
  };

  const fieldOffset = (range, p, size) => {
    if (p.fo !== undefined) {
      (range.fieldOffs ??= new Map()).set(p.off, p.fo);
      return p.fo;
    }
    const known = range.fieldOffs?.get(p.off);
    if (known !== undefined) return known;
    if (range.leaves !== undefined) {
      const found = range.leaves.find(([, path]) => path[0] === p.off);
      if (found !== undefined) {
        (range.fieldOffs ??= new Map()).set(p.off, found[0]);
        return found[0];
      }
    }
    const offs = (range.fieldOffs ??= new Map());
    let next = 0;
    if (offs.size > 0) {
      const align = size > 0 ? size : 1;
      for (const v of offs.values()) next = Math.max(next, v + align);
      const rem = next % align;
      if (rem !== 0) next += align - rem;
    }
    offs.set(p.off, next);
    return next;
  };

  const applyOwnerLayout = (range, host, fs, fl) => {
    if (range === undefined || range.unit !== undefined || fs === undefined || fl === undefined) return;
    const buf = range.buf instanceof WeakRef ? range.buf.deref() : range.buf;
    if (buf !== undefined && rt._blocks.get(buf)?.fresh) return;
    if (host !== undefined && host.buf !== undefined && host.off === 0 && rt._boxed.has(host.buf) && rt._isBuf(host.buf[0])) {
      const elem = arrayElementLayout(fl, fs, host.buf[0].length);
      if (elem !== undefined) {
        range.unit = elem.size;
        range.kind = elem.kind;
        range.leaves = elem.leaves;
      } else {
        range.unit = fs;
        range.leaves = fl;
        range.whole = true;
      }
      return;
    }
    range.unit = fs;
    range.leaves = fl;
  };

  const locate = (p, size, isExposed, depth = 0) => {
    if (typeof p === "number") return p;
    if (p === null || p === undefined) return 0;
    if (typeof p === "function") return rt.handle_of(p);
    if (typeof p === "string") p = rt.str_bytes(p);
    if (typeof p !== "object") return 0;
    const linear = rt.lin_addr(p);
    if (linear >= 0) return linear;
    // Bare aggregate object: follow its recorded container or interior home.
    const place = p.buf === undefined && !rt._isBuf(p) ? (rt._boxes.get(p) ?? validHome(p)) : undefined;
    if (place !== undefined && depth < 16) {
      if (typeof place.off === "string" || place.fo !== undefined) {
        return locate(place, size, isExposed, depth + 1);
      }
      if (typeof place.off === "number") {
        const stride = rt._stride(place) ?? rt._strided_of.get(place.buf)?.step ?? place.fs ?? (place.off === 0 ? size : undefined);
        if (stride !== undefined) return locate(place, stride, isExposed, depth + 1);
      }
    }
    if (rt._is_view(p)) {
      const { buf, key, fo, fs, fl, at, size: unit } = rt._place(p);
      return locate({ buf, off: key ?? 0, fo, fs, fl, es: unit }, unit, isExposed, depth + 1) + at;
    }
    const isField = typeof p.off === "string" || p.fo !== undefined;
    const owner = isField ? (rt._boxes.get(p.buf) ?? validHome(p.buf)) : rt._rc_of.get(p);
    const block = owner && rt._blocks.get(owner.buf);
    if (block?.dynOffset !== undefined && (!isField || p.off === block.dynKey)) {
      return locate(owner, 1, isExposed, depth + 1) + block.dynOffset;
    }
    if (isField && depth < 16) {
      const span = Math.max(size, (p.fo ?? 0) + size, p.fs ?? 0);
      const ownerBuf = owner && typeof owner.buf === "object" && owner.buf !== null ? owner.buf : undefined;
      const ownerRange = ownerBuf !== undefined ? _addrs.get(ownerBuf) : undefined;
      const ownerIsField = owner !== undefined && (typeof owner.off === "string" || owner.fo !== undefined);
      const ownerStride = owner === undefined ? undefined
        : ownerIsField ? span
        : rt._stride(owner) ?? rt._strided_of.get(ownerBuf)?.step ?? owner.fs ?? ownerRange?.unit ?? ownerRange?.stride ?? (owner.off === 0 ? span : undefined);
      const useOwner = owner !== undefined && ownerStride !== undefined;
      const host = useOwner ? owner : (owner === undefined ? rt.box(p.buf) : p.buf);
      const hostStride = useOwner ? ownerStride : span;
      const base = locate(host, hostStride, isExposed, depth + 1);
      const hostBuf = typeof host.buf === "object" && host.buf !== null ? host.buf : host;
      const unwrappedBuf = host.off === 0 && rt._boxed.has(hostBuf) && rt._isBuf(hostBuf[0]) ? hostBuf[0] : hostBuf;
      const range = _addrs.get(unwrappedBuf);
      if (isExposed && range !== undefined && (!useOwner || (!ownerIsField && owner.fo === undefined))) {
        applyOwnerLayout(range, useOwner ? undefined : host, p.fs, p.fl);
      }
      const at = range !== undefined ? fieldOffset(range, p, size) : (p.fo ?? 0);
      return base + at;
    }
    rt._named(p, "addr");
    // Boxed single aggregate that was pinned inside an outer container: delegate to its home.
    if (p.buf !== undefined && p.off === 0 && rt._boxed.has(p.buf) && !_addrs.has(p.buf) && depth < 16) {
      const innerHome = validHome(p.buf[0]);
      if (innerHome !== undefined) return locate(innerHome, size, isExposed, depth + 1);
    }
    const isBoxedBuf = p.buf !== undefined && p.off === 0 && rt._boxed.has(p.buf) && rt._isBuf(p.buf[0]);
    const buf = isBoxedBuf ? p.buf[0] : (typeof p.buf === "object" && p.buf !== null ? p.buf : p);
    const unit = p.es ?? (isBoxedBuf
      ? (buf.length > 0 ? size / buf.length : size)
      : (p.w !== undefined && p.w > 0 ? size / p.w : size));
    const at = typeof p.off === "number" ? p.off * unit : 0;
    // Embedded fixed-size array inside a struct/tuple: delegate to its home container.
    if (!_addrs.has(buf) && depth < 16) {
      const bufHome = validHome(buf);
      if (bufHome !== undefined) return locate(bufHome, bufHome.fs ?? size, isExposed, depth + 1) + at;
    }
    const align = rt._dangling_of.get(buf);
    if (align !== undefined) return align + at;
    if (buf._origin !== undefined) return locate(buf._origin, 1, isExposed, depth + 1) + at;
    const range = _addrs.get(buf) ?? rangeFor(buf, unit);
    if (isExposed && range.size > 0 && range.uses++ === 0) {
      range.buf = buf;
      _exposed.set(range.base, range);
      if (buf._strShared === true) keepString(range);
    }
    if (isExposed && p.fs !== undefined && p.fl !== undefined) {
      applyOwnerLayout(range, undefined, p.fs, p.fl);
    }
    return range.base + at;
  };

  const strings = [];
  const keepString = (range) => {
    if (gone === undefined || strings.push(range) < 64) return;
    for (const range of strings) if (range.uses > 0) range.buf = new WeakRef(range.buf);
    strings.length = 0;
  };
  const conceal = (a) => {
    const range = rangeAt(a);
    if (range !== undefined && --range.uses === 0) hide(range);
  };
  const lent = [];
  rt._lend = (a) => {
    if (a >= _ADDR_BASE && a < END) lent.push(a);
    return a;
  };

  // Underlying element layout of `p`. Recast/strided views unwrap BEFORE `p.w` so a window over a
  // recast byte view (`((&raw const x) as *const [u8; 4]) as usize`) keeps `x`'s true element layout.
  const layoutOf = (p, size, kind, leaves) => {
    if (rt._is_view(p)) return rt._place(p, size, kind);
    if (p.w !== undefined && p.w > 0) {
      const elem = (size / p.w) || size;
      const first = rt.unwindow(p, p.w, elem, kind);
      if (leaves !== undefined) {
        const inner = elementLeaves(leaves, elem);
        if (inner === undefined) {
          const leaf = leaves[0];
          return { size: elem, kind: leaf?.[2] ?? kind, leaves: undefined };
        }
        return rt._aggregate(first, elem, inner);
      }
      return rt._storage(first, elem, kind);
    }
    if (leaves !== undefined) return rt._aggregate(p, size, leaves);
    return { size: p.es ?? size, kind: p.k ?? kind, leaves: undefined };
  };

  const remember = (range, p, size, kind, leaves) => {
    if (p === null || typeof p !== "object") return;
    const buf = range.buf instanceof WeakRef ? range.buf.deref() : range.buf;
    const block = buf !== undefined ? rt._blocks.get(buf) : undefined;
    if (block?.fresh) return;
    if (block !== undefined && !block.fresh && block.es > 0 && range.unit === undefined) {
      range.unit = block.es;
      range.kind = block.kind ?? (block.es === 1 && block.leaves === undefined ? "u8" : undefined);
      range.leaves = block.leaves;
      if (range.leaves === undefined && range.kind === undefined && leaves !== undefined) {
        const of = layoutOf(p, size, kind, leaves);
        if (of.size === range.unit && of.leaves !== undefined) range.leaves = of.leaves;
      }
      return;
    }
    if (range.unit !== undefined) {
      if (range.leaves === undefined && range.kind === undefined && leaves !== undefined) {
        const of = layoutOf(p, size, kind, leaves);
        if (of.size === range.unit && of.leaves !== undefined) range.leaves = of.leaves;
      }
      return;
    }
    const isBoxedBuf = p.buf !== undefined && p.off === 0 && rt._boxed.has(p.buf) && rt._isBuf(p.buf[0]);
    if (isBoxedBuf) {
      const elem = arrayElementLayout(leaves, size, p.buf[0].length);
      if (elem !== undefined) {
        range.unit = elem.size;
        range.kind = elem.kind;
        range.leaves = elem.leaves;
      } else if (leaves !== undefined) {
        range.unit = size;
        range.leaves = leaves;
        range.whole = true;
      } else {
        range.unit = p.buf[0].length > 0 ? size / p.buf[0].length : size;
      }
      return;
    }
    const of = layoutOf(p, size, kind, leaves);
    range.unit = of.size ?? size;
    range.kind = of.kind ?? kind;
    range.leaves = of.leaves;
  };

  const recordOther = (range, at, size, p, kind, leaves, of) => {
    const list = (range.others ??= []);
    const idx = list.findIndex((e) => e.at === at && e.size === size && e.kind === kind && e.leaves === leaves);
    const entry = { at, size, p, kind, leaves, of };
    if (idx >= 0) list[idx] = entry;
    else list.push(entry);
  };

  const exactEntry = (entry, size, kind, targetLeaves) => {
    if (entry.size !== size) return false;
    if (kind !== undefined) {
      return entry.leaves === undefined && entry.kind !== undefined && rt._same_kind(entry.kind, kind);
    }
    if (targetLeaves !== undefined) {
      return entry.kind === undefined && entry.leaves !== undefined && leavesMatch(entry.leaves, targetLeaves);
    }
    return true;
  };

  const recordSubBuf = (range, at, p, pBuf, size, kind, leaves) => {
    const unit = p.es ?? (p.w !== undefined && p.w > 0 ? size / p.w : size);
    const start = at - (typeof p.off === "number" ? p.off * unit : 0);
    const block = rt._blocks.get(pBuf);
    const bytes = block?.bytes ?? pBuf.byteLength ?? (Array.isArray(pBuf) ? pBuf.length * unit : size);
    const unwritten = block === undefined && Array.isArray(pBuf) && pBuf.length > 0 && pBuf.every((v) => v === undefined);
    const list = (range.subBufs ??= []);
    const idx = list.findIndex((e) => e.buf === pBuf);
    const entry = {
      start, buf: pBuf, bytes,
      unit: unwritten ? undefined : unit,
      kind: unwritten ? undefined : (p.k ?? kind),
      leaves: unwritten ? undefined : leaves,
    };
    if (idx >= 0) list[idx] = entry;
    else list.push(entry);
  };

  rt.addr = (p, size) => locate(p, size, false);
  rt.expose = (p, size, kind, leaves) => {
    while (lent.length > 0) conceal(lent.pop());
    const a = locate(p, size, true);
    if (a < _ADDR_BASE || a >= END || p == null || typeof p !== "object" || p.buf === undefined) return a;
    const range = rangeAt(a);
    if (range === undefined) return a;
    const at = a - range.base;
    if (typeof p.off === "string" || p.fo !== undefined) {
      const of = leaves !== undefined
        ? rt._aggregate(p, size, leaves)
        : { buf: p.buf, key: p.off, kind: p.k ?? kind, size: p.es ?? size, leaves: undefined, at: 0 };
      recordOther(range, at, size, p, kind, leaves, of);
      return a;
    }
    const rangeBuf = range.buf instanceof WeakRef ? range.buf.deref() : range.buf;
    if (p.w !== undefined || rt._is_view(p)) {
      const of = rt._is_view(p) ? rt._place(p, size, kind) : undefined;
      if (of?.key === undefined && (of === undefined || of.buf === rangeBuf)) remember(range, p, size, kind, leaves);
      recordOther(range, at, size, p, kind, leaves, of);
      return a;
    }
    const isBoxedBuf = p.off === 0 && rt._boxed.has(p.buf) && rt._isBuf(p.buf[0]);
    const pBuf = isBoxedBuf ? p.buf[0] : p.buf;
    if (pBuf !== rangeBuf && rt._isBuf(pBuf) && validHome(pBuf) !== undefined) {
      recordSubBuf(range, at, p, pBuf, size, kind, leaves);
      return a;
    }
    remember(range, p, size, kind, leaves);
    return a;
  };

  rt.from_addr = (addr, size, kind, targetLeaves) => {
    if (typeof addr !== "number") return addr;
    const a = addr >>> 0;
    if (a < _ADDR_BASE) return kind === undefined || a < 4096 ? a : rt.lin_slot(a, kind);
    const range = rangeAt(a);
    const buf = range?.buf instanceof WeakRef ? range.buf.deref() : range?.buf;
    if (buf === undefined) return a;
    const at = a - range.base;
    if (range.linear !== undefined && kind !== undefined) return rt.lin_slot((range.linear + at) >>> 0, kind);
    if (range.others !== undefined) {
      for (const entry of range.others) {
        if (entry.at === at && exactEntry(entry, size, kind, targetLeaves)) return entry.p;
      }
      for (const entry of range.others) {
        if (entry.of !== undefined && entry.of.key !== undefined
            && at >= entry.at && at + size <= entry.at + entry.size) {
          return resolveFrom({ ...entry.of, at: at - entry.at }, size, kind, targetLeaves);
        }
      }
    }
    if (range.subBufs !== undefined) {
      for (const sub of range.subBufs) {
        if (at >= sub.start && at < sub.start + sub.bytes) {
          const subAt = at - sub.start;
          const sblk = rt._blocks.get(sub.buf);
          const sunit = sblk && !sblk.fresh && sblk.es > 0 ? sblk.es : sub.unit;
          const sleaves = sblk && !sblk.fresh && sblk.es === sunit ? (sblk.leaves ?? sub.leaves) : sub.leaves;
          let skind = sblk && !sblk.fresh && sblk.es === sunit ? (sblk.kind ?? sub.kind) : sub.kind;
          if (sunit === 1 && skind === undefined && sleaves === undefined) skind = "u8";
          if (sunit !== undefined) {
            return resolveFrom({ buf: sub.buf, key: undefined, kind: skind, size: sunit, leaves: sleaves, at: subAt }, size, kind, targetLeaves);
          }
          if (kind !== undefined || targetLeaves !== undefined) {
            return resolveFrom({ buf: sub.buf, key: undefined, kind: "u8", size: 1, leaves: undefined, at: subAt }, size, kind, targetLeaves);
          }
          return { buf: sub.buf, off: ((subAt / (size > 0 ? size : 1)) | 0) };
        }
      }
    }
    const block = rt._blocks.get(buf);
    const unit = range.unit ?? (block && !block.fresh && block.es > 0 ? block.es : undefined);
    const rleaves = range.unit !== undefined
      ? (range.leaves ?? (block && !block.fresh && block.es === range.unit ? block.leaves : undefined))
      : block?.leaves;
    let rkind = range.unit !== undefined
      ? (range.kind ?? (block && !block.fresh && block.es === range.unit ? block.kind : undefined))
      : block?.kind;
    if (unit === 1 && rkind === undefined && rleaves === undefined) rkind = "u8";
    if (unit === undefined) {
      if (block?.fresh && (kind !== undefined || targetLeaves !== undefined)) {
        if (targetLeaves !== undefined && targetLeaves.some((l) => l[2] === "") && at === 0
            && !block.zeroed && size > 0 && block.bytes % size === 0 && buf.every((v) => v === undefined)) {
          return rt._retype({ buf, off: 0 }, block, size, null, undefined, targetLeaves);
        }
        return resolveFrom({ buf, key: undefined, kind: "u8", size: 1, leaves: undefined, at }, size, kind, targetLeaves);
      }
      if (rt._boxed.has(buf) && targetLeaves !== undefined && at === 0 && leavesMatchObject(buf[0], targetLeaves)) {
        range.unit = size;
        range.leaves = targetLeaves;
        return { buf, off: 0 };
      }
      return { buf, off: ((at / (size > 0 ? size : 1)) | 0) };
    }
    const baseBuf = range.whole ? rt.box(buf).buf : buf;
    const of = { buf: baseBuf, key: undefined, kind: rkind, size: unit, leaves: rleaves, at };
    return resolveFrom(of, size, kind, targetLeaves);
  };

  // lin_from_addr(addr, align): recovers a ByteSet linear-memory address from an exposed address,
  // promoting an exposed object-model buffer or aggregate into coherent live linear memory on demand.
  rt.lin_from_addr = (addr, align = 1) => {
    if (typeof addr !== "number") return rt.to_linear(addr, align);
    const a = addr >>> 0;
    if (a < _ADDR_BASE || a >= END) return a;
    const range = rangeAt(a);
    const buf = range?.buf instanceof WeakRef ? range.buf.deref() : range?.buf;
    if (buf === undefined) return a;
    const at = a - range.base;
    if (range.linear !== undefined) return (range.linear + at) >>> 0;
    const block = rt._blocks.get(buf);
    if (block?.linear !== undefined) {
      range.linear = block.linear;
      return (block.linear + at) >>> 0;
    }
    const unit = range.unit ?? (block && !block.fresh && block.es > 0 ? block.es : undefined) ?? 1;
    const rleaves = range.leaves ?? block?.leaves;
    let rkind = range.unit !== undefined ? range.kind : block?.kind;
    if (unit === 1 && rkind === undefined && rleaves === undefined) rkind = "u8";
    let linBase;
    if (rleaves === undefined) {
      linBase = rt.to_linear({ buf, off: 0 }, align, rkind ?? "u8");
    } else {
      rt.lin_init();
      const baseBuf = range.whole ? rt.box(buf).buf : buf;
      const count = Array.isArray(baseBuf) ? baseBuf.length : 1;
      linBase = rt.lin_alloc(Math.max(1, count * unit), align);
      for (let i = 0; i < count; i++) {
        const root = baseBuf[i];
        if (root === null || typeof root !== "object") continue;
        for (const [start, path, kind, cnt] of rleaves) {
          if (kind === "" || kind === "#") continue;
          const elemSize = rt.elem_codec(kind).size;
          let obj = root;
          for (let j = 0; j + 1 < path.length && obj != null; j++) obj = obj[path[j]];
          if (obj === null || typeof obj !== "object") continue;
          const leafAddr = (linBase + i * unit + start) >>> 0;
          if (cnt !== undefined) {
            const arr = path.length === 0 ? obj : obj[path[path.length - 1]];
            if (Array.isArray(arr)) {
              for (let k = 0; k < cnt; k++) rt._move_field(arr, k, (leafAddr + k * elemSize) >>> 0, kind);
            }
          } else if (path.length > 0) {
            rt._move_field(obj, path[path.length - 1], leafAddr, kind);
          }
        }
      }
      if (block !== undefined) block.linear = linBase;
    }
    range.linear = linBase;
    return (linBase + at) >>> 0;
  };

  rt._retyped = (buf, unit, kind, leaves) => {
    const range = _addrs.get(buf);
    if (range === undefined) return;
    range.unit = unit;
    range.kind = kind;
    range.leaves = leaves;
    range.others = undefined;
  };

  rt._vacate = (buf) => vacate(_addrs.get(buf));

  rt._grown = (buf, bytes) => {
    const range = _addrs.get(buf);
    if (range === undefined || bytes < range.size) return;
    vacate(range);
    _addrs.delete(buf);
  };
})();
