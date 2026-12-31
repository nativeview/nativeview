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
  const {
    leavesMatch, elementLeaves, arrayElementLayout, leavesMatchObject, resolveFrom, mapRestructLeaves,
    leafCovers, covers,
  } = rt._addr_views;
  const {
    recordLinAlias, clearLinAliases, canonicalAddr, aliasRangeOf, hasLinAlias, hasAnyAlias, dropLinAliases,
    pruneStaleOthers, onEnumSwitch, linFromAddr,
    recordOwnedLin, freePromotedBuf, hasPromotedBuf, hasExposedAddr, rangeMeta,
    rootCoversAt, preSettleLinear, preSettleField, onSettleLinear, promoteAggregate,
  } = rt._addr_linear;
  const END = 0x80000000, SMALLEST = 256;
  const subUnits = new WeakMap();
  let space;

  // A range is `{ base, size, stride, uses, buf, whole, linear, others, fieldOffs, unit, kind, leaves }`.
  const hide = (range) => {
    _exposed.delete(range.base);
    clearLinAliases(range);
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
    const offs = (range.fieldOffs ??= new Map());
    if (p.fo !== undefined) { offs.set(p.off, p.fo); return p.fo; }
    const known = offs.get(p.off);
    if (known !== undefined) return known;
    const found = range.leaves?.find(([, path]) => path[0] === p.off);
    if (found !== undefined) { offs.set(p.off, found[0]); return found[0]; }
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
      if (elem !== undefined) { range.unit = elem.size; range.kind = elem.kind; range.leaves = elem.leaves; }
      else { range.unit = fs; range.leaves = fl; range.whole = true; }
      return;
    }
    range.unit = fs;
    range.leaves = fl;
  };

  const markExposed = (range, buf) => {
    if (range === undefined || range.size === 0 || range.uses++ !== 0) return;
    const live = buf ?? (range.buf instanceof WeakRef ? range.buf.deref() : range.buf);
    if (live === undefined) { range.uses = 0; return; }
    range.buf = live;
    _exposed.set(range.base, range);
    if (live._strShared === true) keepString(range);
  };
  const ensureRange = (buf, unit, leaves) => {
    const range = _addrs.get(buf) ?? rangeFor(buf, unit);
    if (range.buf === undefined) range.buf = typeof WeakRef === "function" ? new WeakRef(buf) : buf;
    if (range.unit === undefined && unit > 0) { range.unit = unit; range.leaves = leaves; }
    return range;
  };

  const locate = (p, size, isExposed, depth = 0) => {
    if (typeof p === "number") {
      const lin = p >>> 0;
      if (isExposed) markExposed(aliasRangeOf(lin));
      return canonicalAddr(lin);
    }
    if (p === null || p === undefined) return 0;
    if (typeof p === "function") return rt.handle_of(p);
    if (typeof p === "string") p = rt.str_bytes(p);
    if (typeof p !== "object") return 0;
    const linear = rt.lin_addr(p);
    if (linear >= 0) {
      if (isExposed) markExposed(aliasRangeOf(linear));
      if (Array.isArray(p.buf) && typeof p.off === "number" && p.off !== 0) {
        const baseLin = rt.lin_addr({ buf: p.buf, off: 0 });
        if (baseLin >= 4096) return (canonicalAddr(baseLin) + (linear - baseLin)) >>> 0;
      }
      return canonicalAddr(linear);
    }
    // Bare aggregate object: follow its recorded container or interior home.
    const place = p.buf === undefined && !rt._isBuf(p) ? (rt._valid_box(p) ?? validHome(p)) : undefined;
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
      return (locate({ buf, off: key ?? 0, fo, fs, fl, es: unit }, unit, isExposed, depth + 1) + at) >>> 0;
    }
    const isField = typeof p.off === "string" || p.fo !== undefined;
    const boxOwner = isField ? rt._valid_box(p.buf) : undefined;
    const owner = isField
      ? (boxOwner !== undefined && !rt._boxed.has(boxOwner.buf) ? boxOwner : validHome(p.buf) ?? boxOwner)
      : rt._rc_of.get(p);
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
      if (isExposed && range !== undefined && !ownerIsField) {
        applyOwnerLayout(range, host, p.fs, p.fl);
      }
      const at = !ownerIsField && range !== undefined ? fieldOffset(range, p, size) : (p.fo ?? 0);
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
    const knownRange = _addrs.get(buf);
    const knownBlk = rt._blocks.get(buf);
    const knownUnit = !isBoxedBuf && !knownRange?.whole
      ? (knownRange?.unit ?? (knownBlk && !knownBlk.fresh && knownBlk.es > 0 ? knownBlk.es : undefined)
        ?? rt._elem_stride?.get(buf) ?? subUnits.get(buf))
      : undefined;
    const unit = p.es ?? (isBoxedBuf
      ? (buf.length > 0 ? size / buf.length : size)
      : (p.w !== undefined && p.w > 0
        ? (size === 1 && knownUnit > 0 ? knownUnit : size / p.w)
        : (knownUnit > 0 && typeof p.off === "number" && p.off !== 0 ? knownUnit : size)));
    const at = typeof p.off === "number" ? p.off * unit : 0;
    // Embedded or boxed fixed-size array / element view: delegate to its home container.
    if (!_addrs.has(buf) && depth < 16) {
      const vh = rt._view_home?.get(buf);
      if (vh !== undefined) {
        const slot = vh.fo !== undefined ? { buf: vh.buf, off: vh.off, fo: vh.fo, fs: vh.fs, fl: vh.fl, es: unit } : { buf: vh.buf, off: vh.off, es: unit };
        return locate(slot, unit, isExposed, depth + 1) + at;
      }
      const bufHome = validHome(buf);
      if (bufHome !== undefined) {
        const homeSize = bufHome.fs ?? (Array.isArray(buf) && buf.length > 0 ? buf.length * unit : size);
        return locate(bufHome, homeSize, isExposed, depth + 1) + at;
      }
      const bufBox = rt._valid_box(buf);
      if (bufBox !== undefined && !rt._boxed.has(bufBox.buf)) {
        const boxSize = Array.isArray(buf) && buf.length > 0 ? buf.length * unit : size;
        return locate(bufBox, boxSize, isExposed, depth + 1) + at;
      }
    }
    const align = rt._dangling_of.get(buf);
    if (align !== undefined) return (align + (typeof p.off === "number" ? p.off * (p.es ?? 1) : 0)) >>> 0;
    if (buf._origin !== undefined) return locate(buf._origin, buf._origin_size ?? 1, isExposed, depth + 1) + at;
    const range = _addrs.get(buf) ?? rangeFor(buf, unit);
    if (isExposed) markExposed(range, buf);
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
    if (rt._is_view(p)) {
      const of = rt._place(p, size, kind);
      const lvs = of.leaves ?? (of.kind === undefined && of.fields !== undefined && leaves !== undefined ? mapRestructLeaves(of.fields, leaves) : undefined);
      return lvs !== of.leaves ? { ...of, leaves: lvs } : of;
    }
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
    range.kind = of.kind ?? (of.size === size && of.leaves === undefined ? kind : undefined);
    range.leaves = of.leaves;
  };

  const recordOther = (range, at, size, p, kind, leaves, of, elemIdx, elemPath) => {
    pruneStaleOthers(range);
    const list = (range.others ??= []);
    const idx = list.findIndex((e) => e.at === at && e.size === size && e.kind === kind
      && (e.leaves === leaves || (e.leaves !== undefined && leaves !== undefined && leavesMatch(e.leaves, leaves))));
    const prev = idx >= 0 ? list[idx] : undefined;
    const tag = of?.buf !== null && typeof of?.buf === "object" && ("TAG" in of.buf || "$" in of.buf)
      ? ("TAG" in of.buf ? of.buf.TAG : of.buf.$) : undefined;
    const entry = {
      at, size, p, kind, leaves, of, tag, elemIdx: elemIdx ?? prev?.elemIdx, elemPath: elemPath ?? prev?.elemPath,
      linear: prev?.linear, allocBase: prev?.allocBase, linSize: prev?.linSize, boundObj: prev?.boundObj,
    };
    if (idx >= 0) list[idx] = entry;
    else list.push(entry);
  };

  // Records the largest promotable enclosing aggregate (`p.fs`/`p.fl` via `_pin` chain) when the
  // root range lacks covering leaves (`Big66Struct64` >64 leaves or opaque hole) so child-before-parent
  // promotion shares one contiguous linear block.
  const recordEnclosingOther = (range, at, p) => {
    if (p.fo === undefined || p.fs === undefined || p.fl === undefined) return;
    let curObj = p.buf, curAt = at - p.fo, curSize = p.fs, curLeaves = p.fl;
    if (!leafCovers(curLeaves, curSize, at - curAt)) return;
    for (let d = 0; d < 8; d++) {
      const h = validHome(curObj);
      if (h === undefined || h.fo === undefined || h.fs === undefined || h.fl === undefined) break;
      const upAt = curAt - h.fo;
      if (upAt < 0 || !leafCovers(h.fl, h.fs, at - upAt)) break;
      curObj = h.buf; curAt = upAt; curSize = h.fs; curLeaves = h.fl;
    }
    const h = validHome(curObj);
    const parentSlot = h !== undefined ? { buf: h.buf, off: h.off, fo: h.fo, fs: h.fs, fl: h.fl } : rt.box(curObj);
    const of = h !== undefined
      ? { buf: h.buf, key: h.off, fo: h.fo, fs: h.fs, fl: h.fl, kind: undefined, size: curSize, leaves: curLeaves, at: 0 }
      : { buf: parentSlot.buf, key: undefined, kind: undefined, size: curSize, leaves: curLeaves, at: 0 };
    recordOther(range, curAt, curSize, parentSlot, undefined, curLeaves, of);
  };

  const exactEntry = (entry, size, kind, targetLeaves) => {
    if (entry.size !== size) return false;
    if (kind !== undefined) return entry.leaves === undefined && entry.kind !== undefined && rt._same_kind(entry.kind, kind);
    if (targetLeaves !== undefined) return entry.kind === undefined && entry.leaves !== undefined && leavesMatch(entry.leaves, targetLeaves);
    return true;
  };
  const recordSubBuf = (range, at, p, pBuf, size, kind, leaves) => {
    const unit = p.es ?? (p.w !== undefined && p.w > 0 ? size / p.w : size);
    const start = at - (typeof p.off === "number" ? p.off * unit : 0), block = rt._blocks.get(pBuf);
    const bytes = block?.bytes ?? pBuf.byteLength ?? (Array.isArray(pBuf) ? pBuf.length * unit : size);
    const unwritten = block === undefined && Array.isArray(pBuf) && pBuf.length > 0 && pBuf.every((v) => v === undefined);
    const list = (range.subBufs ??= []), idx = list.findIndex((e) => e.buf === pBuf);
    subUnits.set(pBuf, unit);
    const entry = {
      start, buf: pBuf, bytes, unit: unwritten ? undefined : unit, kind: unwritten ? undefined : (p.k ?? kind),
      leaves: unwritten ? undefined : leaves, linear: idx >= 0 ? list[idx].linear : undefined,
    };
    if (idx >= 0) list[idx] = entry; else list.push(entry);
  };

  const recordField = (range, at, p, size, kind, leaves, customOf) => {
    if (range.unit === undefined || !leafCovers(range.leaves, range.unit, at)) recordEnclosingOther(range, at, p);
    const of = customOf ?? (leaves !== undefined
      ? rt._aggregate(p, size, leaves)
      : { buf: p.buf, key: p.off, fo: p.fo, fs: p.fs, fl: p.fl, kind: p.k ?? kind, size: p.es ?? size, leaves: undefined, at: 0 });
    recordOther(range, at, size, p, kind, leaves, of);
  };
  const recordUnderlyingBuf = (range, rangeBuf, at, of) => {
    const baseSlot = { buf: of.buf, off: 0, es: of.size, k: of.kind };
    if (of.buf === rangeBuf) { remember(range, baseSlot, of.size, of.kind, of.leaves); return; }
    if (!rt._isBuf(of.buf)) return;
    const subStart = at - of.at, subHome = validHome(of.buf);
    if (subHome !== undefined && (range.unit === undefined || !leafCovers(range.leaves, range.unit, at))) {
      recordEnclosingOther(range, subStart, subHome);
    }
    if (subHome !== undefined || rt._valid_box(of.buf)?.buf === rangeBuf) {
      recordSubBuf(range, subStart, baseSlot, of.buf, of.size, of.kind, of.leaves);
    }
  };

  rt.addr = (p, size) => locate(p, size, false);
  rt.expose = (p, size, kind, leaves) => {
    while (lent.length > 0) conceal(lent.pop());
    const a = locate(p, size, true);
    if (a < _ADDR_BASE || a >= END || p == null || typeof p !== "object" || p.buf === undefined) return a;
    if (rt.lin_addr(p) >= 0) return a;
    const range = rangeAt(a);
    if (range === undefined) return a;
    const at = a - range.base;
    const rangeBuf = range.buf instanceof WeakRef ? range.buf.deref() : range.buf;
    if (rt._struct_views.has(p.buf)) {
      const uw = rt._unwrap_struct_view?.(p, leaves);
      if (uw !== undefined) {
        const uof = uw.of;
        if (uof?.key !== undefined) {
          recordField(range, at - uw.delta, uw.slot, uof.size, uof.kind, uof.leaves, { ...uof, at: 0 });
          return a;
        }
        if (uof !== undefined) {
          if (uof.kind !== undefined || uof.leaves !== undefined) recordUnderlyingBuf(range, rangeBuf, at, uof);
          else if (uw.directSlot !== undefined) {
            const ds = uw.directSlot;
            const eIdx = uw.slot?.buf === rangeBuf && typeof uw.slot.off === "number" ? uw.slot.off : undefined;
            recordOther(range, at, size, ds, ds.k ?? kind, undefined,
              { buf: ds.buf, key: ds.off, fo: ds.fo, kind: ds.k ?? kind, size, at: 0 }, eIdx, eIdx !== undefined ? ds.elemPath : undefined);
          }
          return a;
        }
        p = uw.slot;
      }
    }
    if (typeof p.off === "string" || p.fo !== undefined) {
      if (p.w !== undefined && p.w > 0 && leaves !== undefined) {
        const inner = elementLeaves(leaves, (size / p.w) || size);
        if (inner === undefined) { kind = leaves[0]?.[2] ?? kind; leaves = undefined; }
        else leaves = inner;
      }
      recordField(range, at, p, size, kind, leaves);
      return a;
    }
    const isBoxedBuf = p.off === 0 && rt._boxed.has(p.buf) && rt._isBuf(p.buf[0]);
    const viewBuf = rt._is_view(p) ? rt._place(p, size, kind).buf : undefined;
    const pBuf = viewBuf?._origin !== undefined ? viewBuf : (isBoxedBuf ? p.buf[0] : p.buf);
    if (pBuf !== rangeBuf && pBuf._origin !== undefined) {
      const { p: orig, size: origSize, kind: origKind, leaves: origLeaves } = rt._peel_origin(p);
      if (orig !== null && typeof orig === "object" && origSize > 0) {
        if (rt._is_view(orig)) {
          const of = rt._place(orig, origSize, origKind);
          if (of.key !== undefined && of.fo !== undefined) {
            const slot = { buf: of.buf, off: of.key, fo: of.fo, fs: of.fs, fl: of.fl, k: of.kind, es: of.size };
            recordField(range, at - of.at, slot, of.size, of.kind, of.leaves, { ...of, at: 0 });
          } else {
            recordUnderlyingBuf(range, rangeBuf, at, of);
          }
        } else if (typeof orig.off === "string" || orig.fo !== undefined) {
          recordField(range, at, orig, origSize, origKind, origLeaves);
        } else {
          const origSlot = orig.buf === rangeBuf ? orig : (orig.buf === undefined ? (rt._valid_box(orig) ?? validHome(orig)) : undefined);
          if (origSlot?.buf === rangeBuf) {
            remember(range, origSlot, origSize, origSlot.k ?? origKind, origLeaves);
          } else {
            const innerBuf = origSlot?.buf ?? orig.buf;
            const ownerBox = rt._isBuf(innerBuf) ? rt._valid_box(innerBuf) : undefined;
            const ownerHome = rt._isBuf(innerBuf) && ownerBox === undefined ? validHome(innerBuf) : undefined;
            if (ownerBox?.buf === rangeBuf || ownerHome !== undefined) {
              const subSlot = origSlot ?? orig;
              if (ownerHome !== undefined && (range.unit === undefined || !leafCovers(range.leaves, range.unit, at))) {
                recordEnclosingOther(range, at - (typeof subSlot.off === "number" ? subSlot.off * origSize : 0), ownerHome);
              }
              recordSubBuf(range, at, subSlot, innerBuf, origSize, subSlot.k ?? origKind, origLeaves);
            }
          }
        }
      }
      return a;
    }
    if (p.w !== undefined || rt._is_view(p)) {
      const of = rt._is_view(p) ? rt._place(p, size, kind) : undefined;
      const rFields = of?.fields ?? rt._strided_of.get(p.buf)?.fields;
      if (rFields !== undefined && leaves !== undefined) leaves = mapRestructLeaves(rFields, leaves);
      const isOpaqueByteSlot = rt._is_byte_slot(p) && of.kind === undefined && of.leaves === undefined && of.size !== size;
      if (of !== undefined) {
        if (of.key === undefined) {
          const effOf = of.kind === undefined && of.leaves === undefined && rFields !== undefined && leaves !== undefined ? { ...of, leaves } : of;
          if (effOf.buf === rangeBuf) remember(range, { buf: effOf.buf, off: 0, es: effOf.size, k: effOf.kind }, effOf.size, effOf.kind, effOf.leaves);
          else recordUnderlyingBuf(range, rangeBuf, at, effOf);
        }
      } else if (p.buf === rangeBuf) {
        remember(range, p, size, kind, leaves);
      } else if (rt._isBuf(p.buf)) {
        const u = p.es ?? (p.w > 0 ? size / p.w : size);
        recordUnderlyingBuf(range, rangeBuf, at, { buf: p.buf, size: u, kind: p.k ?? kind, leaves, at: (p.off | 0) * u });
      }
      if (!isOpaqueByteSlot && p.w !== 0) recordOther(range, at, size, p, kind, leaves, of);
      return a;
    }
    if (pBuf !== rangeBuf) {
      const subHome = rt._isBuf(pBuf) ? validHome(pBuf) : undefined;
      if (subHome !== undefined) {
        const subUnit = p.es ?? (p.w !== undefined && p.w > 0 ? size / p.w : size);
        const subStart = isBoxedBuf ? at : at - (typeof p.off === "number" ? p.off * subUnit : 0);
        if (range.unit === undefined || !leafCovers(range.leaves, range.unit, at)) {
          recordEnclosingOther(range, subStart, subHome);
        }
        if (!isBoxedBuf) {
          recordSubBuf(range, at, p, pBuf, size, kind, leaves);
          return a;
        }
        const elem = arrayElementLayout(leaves, size, pBuf.length);
        if (elem !== undefined) {
          recordSubBuf(range, at, { buf: pBuf, off: 0, es: elem.size, k: elem.kind }, pBuf, elem.size, elem.kind, elem.leaves);
          return a;
        }
      }
      const innerHome = p.off === 0 && rt._boxed.has(p.buf) ? validHome(p.buf[0]) : undefined;
      if (innerHome !== undefined && (range.unit === undefined || !leafCovers(range.leaves, range.unit, at))) {
        if (innerHome.buf === rangeBuf && typeof innerHome.off === "number" && innerHome.fo === undefined
            && !rt._blocks.get(rangeBuf)?.fresh && range.unit === undefined) {
          range.unit = size;
          range.kind = kind;
          range.leaves = leaves;
        } else {
          const of = leaves !== undefined
            ? rt._aggregate(innerHome, size, leaves)
            : { buf: innerHome.buf, key: innerHome.off, fo: innerHome.fo, fs: innerHome.fs, fl: innerHome.fl, kind: p.k ?? kind, size: p.es ?? size, leaves: undefined, at: 0 };
          recordOther(range, at, size, p, kind, leaves, of);
        }
      }
      return a;
    }
    remember(range, p, size, kind, leaves);
    return a;
  };

  const entryCovers = (entry, at) => entry.of !== undefined && covers(entry.of.leaves, entry.of.size, at - entry.at);

  const subLayout = (sub, fallbackUnit) => {
    const blk = rt._blocks.get(sub.buf);
    const unit = blk && !blk.fresh && blk.es > 0 ? blk.es : (sub.unit ?? fallbackUnit);
    const leaves = blk && !blk.fresh && blk.es === unit ? (blk.leaves ?? sub.leaves) : sub.leaves;
    let kind = blk && !blk.fresh && blk.es === unit ? (blk.kind ?? sub.kind) : sub.kind;
    if (unit === 1 && kind === undefined && leaves === undefined) kind = "u8";
    return { blk, unit, kind, leaves };
  };

  rt.from_addr = (addr, size, kind, targetLeaves) => {
    if (typeof addr !== "number") return addr;
    const a = addr >>> 0;
    if (a < _ADDR_BASE) return kind === undefined || a < 4096 ? a : rt.lin_slot(a, kind);
    const range = rangeAt(a);
    const buf = range?.buf instanceof WeakRef ? range.buf.deref() : range?.buf;
    if (buf === undefined) return a;
    const at = a - range.base;
    const block = rt._blocks.get(buf);
    const meta = rangeMeta(range, block);
    const { unit, leaves: rleaves, kind: rkind } = meta;
    const rootCovers = rootCoversAt(meta, at);
    if (rootCovers && range.linear !== undefined && kind !== undefined) {
      return rt.lin_slot((range.linear + at) >>> 0, kind);
    }
    if (range.others !== undefined) {
      pruneStaleOthers(range);
      for (const entry of range.others) {
        const span = entry.linSize ?? entry.size;
        if (entry.linear !== undefined && kind !== undefined && at >= entry.at && at < entry.at + span
            && entryCovers(entry, at)) {
          return rt.lin_slot((entry.linear + (at - entry.at)) >>> 0, kind);
        }
        if (entry.at === at && exactEntry(entry, size, kind, targetLeaves)) return entry.p;
      }
      for (const entry of range.others) {
        const span = Math.max(entry.size, entry.of?.leaves !== undefined ? entry.of.size : 0);
        if (entry.of !== undefined && entry.of.key !== undefined
            && at >= entry.at && at + size <= entry.at + span) {
          return resolveFrom({ ...entry.of, at: at - entry.at }, size, kind, targetLeaves);
        }
      }
    }
    if (range.subBufs !== undefined) {
      for (const sub of range.subBufs) {
        if (at >= sub.start && at < sub.start + sub.bytes) {
          const subAt = at - sub.start;
          const { unit: sunit, kind: skind, leaves: sleaves } = subLayout(sub);
          if (sub.linear !== undefined && kind !== undefined && covers(sleaves, sunit ?? 1, subAt)) {
            return rt.lin_slot((sub.linear + subAt) >>> 0, kind);
          }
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
    if (range.linear !== undefined && kind !== undefined) {
      return rt.lin_slot((range.linear + at) >>> 0, kind);
    }
    if (unit === undefined) {
      if (block?.fresh && (kind !== undefined || targetLeaves !== undefined)) {
        if (targetLeaves !== undefined && targetLeaves.some((l) => l[2] === "" && l[3] > 0) && at === 0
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
  // promoting an exposed object-model buffer, embedded sub-buffer, or aggregate into live linear memory.
  rt.lin_from_addr = (addr, align = 1) => linFromAddr(addr, align, rangeAt, END, subLayout, validHome);

  rt._has_lin_alias = hasLinAlias;
  rt._has_any_alias = hasAnyAlias;
  rt._has_exposed_addr = (buf) => hasExposedAddr(buf, validHome);
  rt._pre_settle_linear = (buf, align, es, k) => preSettleLinear(buf, align, es, k, locate, rangeAt, END, validHome, ensureRange);
  rt._pre_settle_field = (p, align, k) => preSettleField(p, align, k, locate, rangeAt, END, validHome, ensureRange);
  rt._promote_aggregate = (of, align, leaves) => promoteAggregate(of, align, leaves, validHome, ensureRange);
  rt._on_settle_linear = (buf, lin, bytes, es, k) => onSettleLinear(buf, lin, bytes, es, k, locate, rangeAt, END);
  rt._on_enum_switch = (target) => onEnumSwitch(target, validHome);
  rt._on_lin_free = (p, held) => dropLinAliases(p, held, vacate);
  rt._on_lin_realloc = (p, held, dst, n) => { if (dst !== p || n !== held) dropLinAliases(p, held, vacate); };
  rt._record_owned_lin = (obj, lin) => recordOwnedLin(obj, lin, validHome);
  rt._promoted_linear = (buf) => _addrs.get(buf)?.linear;
  rt._has_promoted_linear = hasPromotedBuf;
  rt._range_layout = (buf) => { const r = _addrs.get(buf); return r && { unit: r.unit, kind: r.kind, leaves: r.leaves }; };
  rt._free_promoted = freePromotedBuf;
  rt._unit_of = (buf) => _addrs.get(buf)?.unit ?? subUnits.get(buf);
  rt._retyped = (buf, unit, kind, leaves) => {
    const r = _addrs.get(buf);
    if (r !== undefined) { r.unit = unit; r.kind = kind; r.leaves = leaves; r.others = undefined; }
  };
  rt._vacate = (buf) => vacate(_addrs.get(buf));
  rt._grown = (buf, bytes) => {
    const r = _addrs.get(buf);
    if (r !== undefined && bytes >= r.size) { vacate(r); _addrs.delete(buf); }
  };
})();
