// Pointer erasure (`tail_rec`, `erase`, `_unerase`, `thin`), chunk-origin peeling, and
// array window/chunk views (`window`, `chunk_slice`, `unwindow`, `unwindow_slice`).
// Loaded right after `pointer.js` and before `runs.js`.
(() => {
  const rt = globalThis.__rt;

  // Records that `obj` is at `p`, where an offset counts `size` bytes, for its address and for the
  // way back from an erased pointer. A box made for a reference makes way for a place in a buffer,
  // unless somebody has seen the address of the box.
  rt._settle_in = (obj, p, size) => {
    const { _addrs, _boxed, _boxes, _rc_of, _valid_box } = rt;
    const box = _valid_box(obj);
    if (box !== undefined) {
      const isStandIn = _boxed.has(box.buf) && !_boxed.has(p.buf) && !_addrs.has(box.buf);
      const isUnmeasured = box.es === undefined && (box.off !== 0 || (box.buf === p.buf && p.off === 0));
      if (_rc_of.has(box) || !(isStandIn || isUnmeasured)) return;
    }
    _boxes.set(obj, _rc_of.has(p) ? p : { buf: p.buf, off: p.off, es: size });
  };

  // tail_rec(p, size): unwraps a `{ buf, off }` heap slot when a reference `&RcInner<dyn T>`
  // or erased `*const Aggregate -> *const ()` arrives from a raw pointer, while passing
  // plain struct objects, numeric addresses (`null()`, `Weak::new()`'s `usize::MAX`), and
  // dangling alignment slots through unchanged. Uses `_peek` so past-the-end lazy spare-slot
  // getters are never triggered (`P0-3`), and scales by `size / p.w` for array windows (`P1-2`).
  rt.tail_rec = (p, size) => {
    if (p !== null && typeof p === "object" && p.buf !== undefined && p.off !== undefined) {
      const stride = p.w > 0 && size > 0 ? size / p.w : size;
      if (!rt._dangling_of.has(p.buf) && p.buf._origin_size === undefined) {
        const obj = size !== undefined ? rt._peek(p.buf, p.off) : p.buf[p.off];
        if (obj !== null && typeof obj === "object") {
          if (stride !== undefined && !rt._isBuf(obj)) rt._settle_in(obj, p, stride);
          else if (rt._valid_box(obj) === undefined) {
            rt._boxes.set(obj, stride > 0 && p.es === undefined && typeof p.off === "number" ? { buf: p.buf, off: p.off, es: stride } : p);
          }
          return obj;
        }
      }
      if (stride > 0 && p.es === undefined && typeof p.off === "number" && !rt._is_recast(p)) {
        return rt.erase(p, stride);
      }
    }
    return p;
  };

  // erase(p, size, kind, leaves): `p as *const ()`, recording `es`/`k` inertly on slots, `_erased`
  // on arrays, and `_erased_layout` on bare/slot aggregates so `thin` keeps source layout (`P0-4`).
  rt._erased = new WeakMap();
  rt._erased_layout = new WeakMap();
  rt.erase = (p, size, kind, leaves) => {
    if (p === null || typeof p !== "object") return p;
    if (size > 0 && leaves !== undefined) rt._erased_layout.set(p, { size, kind, leaves });
    if (rt._isBuf(p)) rt._erased.set(p, kind);
    if (rt._is_recast(p) || p.es !== undefined || p.buf === undefined) return p;
    const out = { buf: p.buf, off: p.off, es: size, k: kind };
    if (p.w !== undefined) out.w = p.w;
    if (p.fo !== undefined) out.fo = p.fo;
    if (p.fs !== undefined) out.fs = p.fs;
    if (p.fl !== undefined) out.fl = p.fl;
    if (size > 0 && leaves !== undefined) rt._erased_layout.set(out, { size, kind, leaves });
    return out;
  };

  // _unerase(p, to): the first of the values that the pointer to nothing `p` was taken from.
  rt._unerase = (p, to) => {
    const { _erased, _fit, _isBuf, _like, box, elem_codec, unwindow } = rt;
    if (!_isBuf(p) && p.buf === undefined && p.ptr === undefined) {
      return { p: _fit(box(p), _like(to)) ?? p, kind: undefined };
    }
    if (!_isBuf(p)) return { p, kind: p.k ?? (p.es === undefined && p.w === undefined ? "u8" : undefined) };
    const kind = _erased.has(p) ? _erased.get(p) : "u8";
    const widths = [];
    for (let row = p[0]; _isBuf(row); row = row[0]) widths.push(row.length);
    let size = widths.reduce((size, width) => size * width, kind === undefined ? 1 : elem_codec(kind).size);
    const into = (first, width) => unwindow(first, width, (size /= width));
    return { p: widths.reduce(into, { buf: p, off: 0 }), kind };
  };

  const shiftOrigin = (orig, bytes, sz, oKind, oLeaves) => {
    if (orig !== null && typeof orig === "object") {
      if (orig.buf === undefined && !rt._is_byte_slot(orig)) {
        const h = rt._homes.get(orig);
        orig = rt._valid_box(orig) ?? (h !== undefined && h.buf?.[h.off] === orig ? h : undefined) ?? rt.box(orig);
      }
      if (bytes === 0) return orig;
      if (sz > 1 && !rt._is_byte_slot(orig)) {
        if (bytes % sz === 0 && typeof orig.off === "number" && orig.fo === undefined) return rt.offset(orig, bytes / sz, sz);
        orig = rt.scale(orig, sz, oKind, undefined, oLeaves);
      }
    }
    return bytes === 0 ? orig : rt.offset(orig, bytes, 1);
  };

  const peelOrigin = (p) => {
    const tagSize = (orig, sz) => (sz > 1 && orig !== null && typeof orig === "object" && orig.buf !== undefined
      && orig.es === undefined && !rt._is_byte_slot(orig) ? { ...orig, es: sz } : orig);
    let size, kind, leaves;
    for (let d = 0; d < 8 && p !== null && typeof p === "object"; d++) {
      if (rt._is_view(p)) {
        const pl = rt._place(p);
        if (pl.buf?._origin !== undefined && (pl.at === 0 || pl.buf._origin_size !== undefined)) {
          ({ _origin_size: size = 1, _origin_kind: kind, _origin_leaves: leaves } = pl.buf);
          p = tagSize(shiftOrigin(pl.buf._origin, pl.at, size, kind, leaves), size);
          continue;
        }
        break;
      }
      if (p.buf?._origin !== undefined && (p.off === 0 || p.buf._origin_size !== undefined)) {
        ({ _origin_size: size = 1, _origin_kind: kind, _origin_leaves: leaves } = p.buf);
        p = tagSize(shiftOrigin(p.buf._origin, (p.off | 0) * (p.es ?? 1), size, kind, leaves), size);
        continue;
      }
      break;
    }
    return { p, size, kind, leaves };
  };

  const recastOrigin = (p, from, to, mk) => {
    const uw = peelOrigin(p), q = uw.p;
    if (q === null || typeof q !== "object" || rt.lin_addr(q) >= 0) return rt.lin_slot(q, to);
    if (uw.leaves !== undefined && uw.kind === undefined) {
      const bs = rt._is_byte_slot(q) ? q : rt.scale(q, uw.size, undefined, undefined, uw.leaves);
      return to === "u8" ? bs : rt.unscale(bs, rt.elem_codec(to).size, mk ?? rt._like(to), to);
    }
    return rt.recast(q, from ?? uw.kind, to, mk);
  };

  const thinNumeric = (n, size, kind, leaves) => {
    const a = n >>> 0;
    if (a >= rt._ADDR_BASE) return rt.from_addr(a, size, kind, leaves);
    if (a >= 4096 && rt.U8 !== undefined && kind === undefined && leaves !== undefined && rt._addr_views?.aggregateView !== undefined) {
      return rt._addr_views.aggregateView({ buf: rt.U8, key: undefined, kind: "u8", size: 1, at: a }, size, leaves);
    }
    return n;
  };

  // thin(p, size, shape, kind, leaves): rebuilds a typed pointer from an erased `*const ()`.
  rt.thin = (p, size, shape, kind, leaves) => {
    const rawP = p;
    if (kind !== undefined) p = rt.lin_slot(p, kind);
    if (size === 0 || p === null || p === undefined) return p;
    if (typeof p === "number") return thinNumeric(p, size, kind, leaves);
    if (typeof p !== "object") return p;
    let origMeta;
    if (p.buf?._origin !== undefined && p.buf._origin_size !== undefined) {
      const uw = peelOrigin(p);
      p = uw.p;
      if (kind !== undefined) p = rt.lin_slot(p, kind);
      if (typeof p === "number") return thinNumeric(p, size, kind, leaves);
      if (p === null || typeof p !== "object") return p;
      const { size: oSize, kind: oKind, leaves: oLeaves } = uw;
      origMeta = uw;
      const fresh = "buf" in p && rt._heap_block(p.buf)?.fresh;
      if (!fresh) {
        if (size === 1 && kind !== undefined && oSize > 1) return rt.scale(p, oSize, oKind, kind, oLeaves);
        const aggCast = kind === undefined && leaves !== undefined && (oKind !== undefined || rt._is_byte_slot(p)) && oSize > 0;
        if (aggCast || (kind !== undefined && oSize > 0 && (size !== oSize || oLeaves !== undefined))
            || (size !== oSize && oSize > 0 && oLeaves === undefined)) {
          if (aggCast || kind !== undefined || leaves !== undefined) {
            const bs = rt._is_byte_slot(p) ? p : rt.scale(p, oSize, oKind, undefined, oLeaves);
            return rt.unscale(bs, size, shape ?? null, kind, leaves);
          }
          if (oSize === 1 && !rt._is_byte_slot(p) && Array.isArray(p.buf) && p.off === 0 && p.buf.every((v) => v === undefined)) {
            return rt.unscale(p, size, shape ?? null, kind, leaves);
          }
        }
      }
    }
    const la = kind === undefined && leaves !== undefined ? rt.lin_addr(p) : -1;
    if (la >= 4096 && la < rt._ADDR_BASE && rt._addr_views?.aggregateView !== undefined) {
      return rt._addr_views.aggregateView({ buf: rt.U8, key: undefined, kind: "u8", size: 1, at: la >>> 0 }, size, leaves);
    }
    const like = shape ?? null;
    if (rt._is_recast(p)) return rt.unscale(p, size, like, kind, leaves);
    if ("buf" in p) {
      const block = rt._heap_block(p.buf);
      if (block?.fresh) return rt._retype(p, block, size, typeof shape === "function" ? shape : null, kind, leaves);
      if (kind === undefined && leaves !== undefined && p.k !== undefined && p.es > 0) {
        return rt.unscale(rt.scale(p, p.es, p.k), size, like, undefined, leaves);
      }
    }
    const { _fit, box } = rt;
    const at = "buf" in p ? p : box(p);
    const directFound = like === null ? at : _fit(at, like);
    const found = directFound ?? _fit(at, like, true) ?? _fit(rt._underlying(at), like);
    const srcLayout = (slot, allowErased) => {
      if (slot === undefined || slot.buf === undefined) return undefined;
      const isField = typeof slot.off === "string" || slot.fo !== undefined;
      const ownerBuf = isField ? box(slot.buf).buf : slot.buf;
      const r = rt._addrs.get(ownerBuf), blk = rt._blocks.get(ownerBuf);
      const u = r?.unit ?? (!blk?.fresh && blk?.es > 0 ? blk.es : undefined);
      const l = r?.leaves ?? (!blk?.fresh ? blk?.leaves : undefined);
      const k = r?.kind ?? (!blk?.fresh ? blk?.kind : undefined);
      if (u > 0 && (l !== undefined || k !== undefined)) {
        const atByte = isField ? (slot.fo ?? l?.find(([, path]) => path[0] === slot.off)?.[0] ?? 0) : (slot.off | 0) * u;
        return { buf: ownerBuf, key: undefined, kind: k, size: u, leaves: l, at: atByte };
      }
      if (!allowErased) return undefined;
      const el = rt._erased_layout?.get(rawP) ?? rt._erased_layout?.get(slot)
        ?? (typeof slot.off === "number" ? rt._erased_layout?.get(rt._peek(slot.buf, slot.off)) : undefined)
        ?? origMeta;
      if (el !== undefined && el.size > 0 && (el.leaves !== undefined || el.kind !== undefined)) {
        if (typeof at.off === "string") {
          const val = rt._peek(at.buf, at.off);
          const h = val !== null && typeof val === "object" ? rt._homes?.get(val) : undefined;
          const useH = h !== undefined && h.buf === at.buf && h.off === at.off;
          return {
            buf: at.buf, key: at.off,
            fo: at.fo ?? (useH ? h.fo : undefined),
            fs: at.fs ?? (useH ? h.fs : undefined),
            fl: at.fl ?? (useH ? h.fl : undefined),
            kind: el.kind, size: el.size, leaves: el.leaves, at: 0,
          };
        }
        return { buf: at.buf, key: undefined, kind: el.kind, size: el.size, leaves: el.leaves, at: (at.off | 0) * el.size };
      }
      return undefined;
    };
    const srcOf = kind === undefined && leaves !== undefined
      ? (found === undefined ? srcLayout(at, true)
        : directFound !== undefined ? (srcLayout(found, true) ?? srcLayout(at, true))
        : srcLayout(found, false))
      : undefined;
    const compat = found !== undefined && (srcOf === undefined || srcOf.leaves === undefined || srcOf.at % srcOf.size !== 0
      || rt._addr_views?.leavesCompatible(srcOf.leaves, srcOf.size, leaves, size, { buf: srcOf.buf, off: srcOf.key ?? srcOf.at / srcOf.size }, found));
    if (found !== undefined && compat) return found;
    if (srcOf !== undefined && rt._addr_views?.aggregateView !== undefined) {
      return rt._addr_views.aggregateView(srcOf, size, leaves);
    }
    if (origMeta !== undefined && kind === undefined && leaves !== undefined && origMeta.leaves !== undefined) {
      return rt.unscale(rt.scale(at, origMeta.size, origMeta.kind, undefined, origMeta.leaves), size, like, undefined, leaves);
    }
    throw new Error("rustc_codegen_js: this pointer names no " + size + "-byte value with the fields it was cast to");
  };

  // Array window and chunk views (shared by `as *const [E; N]`, `as_chunks`, and `as_flattened`).
  rt.unwindow_slice = (p, len, size, kind) => {
    const { buf, off } = rt.unwindow(p, len, size, kind);
    return { buf, off, len };
  };

  rt._chunk_view = (buf, start, width, size) => rt._known(buf, `chunks:${start}:${width}:${size}`, () => {
    const at = (i) => start + i * width;
    const view = rt._indexed(
      () => Math.max(0, Math.floor((buf.length - start) / width)),
      (i) => rt._element_view(buf, at(i), width),
      (i, row) => { for (let j = 0; j < width; j++) buf[at(i) + j] = row[j]; },
      [],
    );
    rt._strided_of.set(view, { buf, base: start * size, unit: size, step: width * size, w: width });
    return view;
  });

  rt.window = (p, width, kind) => {
    let elemSz;
    if (typeof kind === "number") { elemSz = kind; kind = undefined; }
    if (typeof p === "number" && p > 0 && p < 4096) p = rt._dangling(p);
    else if (typeof p === "number" || kind !== undefined) p = rt.lin_slot(p, kind ?? "u8");
    if (p === null || typeof p !== "object" || p.buf === undefined) return p;
    // Preserve offset/field `ByteSlot` (`to === null` or `of.key !== undefined`, incl. `[u8; N]`
    // windows over byte-recast struct fields) without materializing a field-only recast view (`P0-5`, `P0-8`).
    if (rt._is_byte_slot(p) && (p.to === null || p.of.key !== undefined)) {
      const wk = kind ?? (p.to !== null ? p.to : (p.of.wk ?? p.of.kind));
      const ws = elemSz ?? (wk !== undefined ? rt.elem_codec(wk).size : (p.of.ws ?? p.of.size));
      return rt._byte_slot({ ...p.of, w: width, wk, ws, at: p.off }, null);
    }
    const out = { buf: p.buf, off: typeof p.off === "number" ? (p.off | 0) : p.off, w: width };
    if (p.fo !== undefined) { out.fo = p.fo; if (p.fs !== undefined) out.fs = p.fs; if (p.fl !== undefined) out.fl = p.fl; }
    if (typeof p.off !== "number" || p.fo !== undefined) {
      const sz = elemSz ?? p.es ?? (kind !== undefined ? rt.elem_codec(kind).size : undefined);
      if (sz !== undefined) out.es = sz;
      if (kind !== undefined || p.k !== undefined) out.k = kind ?? p.k;
    }
    if (rt._dangling_of.has(p.buf)) out.es = p.es ?? 1;
    if (width === 0) {
      const es = out.es ?? p.es ?? elemSz ?? (kind !== undefined ? rt.elem_codec(kind).size : undefined)
        ?? rt._strided_of.get(p.buf)?.step ?? rt._elem_stride?.get(p.buf)
        ?? rt._blocks.get(p.buf)?.es ?? rt._unit_of?.(p.buf);
      if (es !== undefined) out.es = es;
      if (p.k ?? kind) out.k = p.k ?? kind;
    }
    return out;
  };

  rt.chunk_slice = (p, len, width, size, kind, leaves) => {
    if (width === 0) {
      const pl = rt._is_view(p) ? rt._place(p) : undefined;
      const align = typeof p === "number" && p > 0 && p < 4096 ? p : rt._dangling_of.get(pl !== undefined ? pl.buf : p?.buf);
      if (align !== undefined) {
        const byteOff = typeof p === "number" ? 0 : pl !== undefined ? pl.at : (p.off | 0) * (p.es ?? 1);
        const view = rt._known(rt._dangling(align).buf, "zst-chunks:0", () => {
          const v = rt._indexed(() => 0, () => [], () => {}, []);
          rt._dangling_of.set(v, align);
          return v;
        });
        return byteOff === 0 ? { buf: view, off: 0, len } : { buf: view, off: byteOff, es: 1, len };
      }
      const target = [];
      target._origin = p;
      target._origin_size = size;
      target._origin_kind = kind;
      target._origin_leaves = leaves;
      return { buf: rt._indexed(() => 0, () => [], () => {}, target), off: 0, len };
    }
    if (rt._isBuf(p)) p = rt.box(p);
    if (typeof p === "number" && p > 0 && p < 4096 && len === 0) p = rt._dangling(p);
    else if (typeof p === "number" || kind !== undefined) p = rt.lin_slot(p, kind ?? "u8");
    if (p === null || typeof p !== "object" || p.buf === undefined) {
      throw new Error("rustc_codegen_js: `as_chunks` through a pointer that names no buffer");
    }
    if (rt.lin_addr(p) < 0 && p.w === undefined && (len === 0 || rt._isBuf(p.buf[p.off]))) {
      return { buf: p.buf, off: p.off, len };
    }
    const rows = rt._is_recast(p) ? rt._storage(p) : undefined;
    if (rows?.leaves?.[0][1].length === 0 && rows.leaves[0][3] === width && rows.at % rows.size === 0) {
      return { ...rt._slot_of(rows), len };
    }
    if (width > 0) return { buf: rt._chunk_view(p.buf, p.off | 0, width, size), off: 0, len };
    throw new Error(
      "rustc_codegen_js: this buffer holds no [E; " + width +
        "] elements, so it cannot be read at chunk granularity",
    );
  };

  rt.unwindow = (p, n, size, kind) => {
    if (typeof p === "number") return rt.lin_slot(p, kind ?? "u8");
    if (p === null || typeof p !== "object") {
      throw new Error("rustc_codegen_js: this pointer does not name an array");
    }
    if (rt._isBuf(p)) return { buf: p, off: 0 };
    if (rt._is_byte_slot(p)) {
      const of = rt._place(p);
      const effK = kind ?? of.wk;
      const base = (of.key !== undefined ? rt._lift_field_of?.(of, n * size) : undefined) ?? of;
      return effK !== undefined ? rt._typed_slot(base, effK) : rt.unscale(p, size, null, effK);
    }
    if (rt._strided_of.get(p.buf)?.w !== undefined) return rt._below(p);
    if (kind !== undefined && rt.lin_addr(p) >= 0) return rt.lin_slot(p, kind);
    if (p.w !== undefined) {
      if (typeof p.off !== "number" && n > 1) {
        const of = rt._storage(p, size, kind ?? p.k);
        const lifted = rt._lift_field_of?.(of, n * size);
        if (lifted !== undefined) {
          return (kind ?? p.k) !== undefined
            ? rt._typed_slot(lifted, kind ?? p.k)
            : { buf: rt._element_view(p.buf, p.off, n, p.fo, p.fs, p.fl, size, kind ?? p.k), off: 0 };
        }
      }
      return p.fo !== undefined ? { buf: p.buf, off: p.off, fo: p.fo, fs: p.fs, fl: p.fl } : { buf: p.buf, off: p.off };
    }
    return rt.run(p, n * size, kind ?? "#", size, [[0, [], kind ?? "#", n]]);
  };

  rt._peel_origin = peelOrigin;
  rt._recast_origin = recastOrigin;
})();
