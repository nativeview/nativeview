// Linear-alias mapping, bound-container helpers, lazy spare-slot snapshots, and stale-entry
// pruning shared by `addr_linear.js`, `addrs.js`, and `heap.js`.
// Loaded right after `addr_views.js` and before `addr_linear.js`.
globalThis.__rt._ADDR_BASE = 0x40000000;
globalThis.__rt._addrs = new WeakMap();
globalThis.__rt._exposed = new Map();
(() => {
  const rt = globalThis.__rt;
  const { _ADDR_BASE, _addrs, _exposed } = rt;
  const { covers } = rt._addr_views;
  const END = 0x80000000, SMALLEST = 256;
  let space;

  // Distinguishes heap allocations (`Box`/`Vec`/`alloc`/`realloc`, reclaimed explicitly via `dealloc`)
  // from stack-owned buffers so GC finalizers never UAF/double-free live `Box::into_raw` / `Box::leak` (`P0-1`).
  const isHeapOwned = (buf) => {
    let cur = buf;
    for (let d = 0; d < 12 && cur !== null && typeof cur === "object"; d++) {
      if (rt._boxed?.has(cur) && Array.isArray(cur) && cur.length === 1) {
        const inner = rt._peek(cur, 0);
        if (inner !== null && typeof inner === "object") { cur = inner; continue; }
      }
      if (rt._heap_owned?.has(cur)) return true;
      const blk = rt._blocks.get(cur);
      if (blk !== undefined) return !blk.stack;
      const b = rt._valid_box(cur);
      if (b !== undefined && !rt._boxed.has(b.buf)) return true;
      const h = rt._homes?.get(cur);
      if (h === undefined || rt._peek(h.buf, h.off) !== cur) break;
      cur = h.buf;
    }
    return false;
  };
  rt._is_heap_owned = isHeapOwned;

  // Address range allocation, exposure lifecycle, and stack-only GC reclamation (`P0-1`, `P1-1`).
  const hide = (range) => {
    _exposed.delete(range.base);
    clearLinAliases(range);
    range.uses = 0;
    range.buf = range.others = range.subBufs = range.unit = range.kind = range.leaves = range.linear = undefined;
    range.whole = false;
  };
  const vacate = (range, freeLinear = false) => {
    if (range === undefined || range.size === 0) return;
    if (freeLinear) freePromotedRange(range);
    hide(range);
    range.fieldOffs = undefined;
    space.give(range.base, range.size);
    range.size = 0;
  };
  const gone = typeof FinalizationRegistry === "function"
    ? new FinalizationRegistry((r) => vacate(r, Boolean(r.stackOwned)))
    : undefined;

  const rangeFor = (buf, size) => {
    const block = rt._blocks.get(buf);
    const bytes = block?.bytes ?? buf.byteLength ?? (Array.isArray(buf) ? buf.length * size : size);
    const room = 2 ** (32 - Math.clz32(Math.max(bytes, (block?.align ?? 1) - 1, SMALLEST - 1)));
    space ??= rt._ranges(_ADDR_BASE, () => END, "addresses");
    const range = {
      base: space.take(room, room), size: room, stride: size, uses: 0, buf: undefined, whole: false,
      stackOwned: !isHeapOwned(buf), linear: undefined, others: undefined, subBufs: undefined,
      fieldOffs: undefined, unit: undefined, kind: undefined, leaves: undefined,
    };
    _addrs.set(buf, range);
    gone?.register(buf, range);
    return range;
  };

  const rangeAt = (a) => {
    const range = _exposed.get(a);
    if (range !== undefined || _exposed.size === 0) return range;
    for (let size = SMALLEST; size < _ADDR_BASE; size *= 2) {
      const r = _exposed.get(a - (a % size));
      if (r !== undefined && a < r.base + r.size) return r;
    }
    return undefined;
  };

  const strings = [];
  const keepString = (range) => {
    if (gone === undefined || strings.push(range) < 64) return;
    for (const r of strings) if (r.uses > 0) r.buf = new WeakRef(r.buf);
    strings.length = 0;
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
  const conceal = (a) => {
    const range = rangeAt(a);
    if (range !== undefined && --range.uses === 0) hide(range);
  };
  const lent = [];
  rt._lend = (a) => {
    if (a >= _ADDR_BASE && a < END) lent.push(a);
    return a;
  };
  const flushLent = () => { while (lent.length > 0) conceal(lent.pop()); };

  // Sorted, deduplicated table mapping promoted linear byte intervals `[lin, end)` back to their
  // stable synthetic base `synth`, with O(log N) binary search and lifecycle hooks for free/realloc.
  const linAliases = [];
  const aliasIndex = (lin) => {
    let lo = 0, hi = linAliases.length;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (linAliases[mid].lin < lin) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  };
  const recordLinAlias = (lin, size, synth, range) => {
    const start = lin >>> 0;
    const end = (start + size) >>> 0;
    if (start < 4096 || start >= rt._ADDR_BASE || size <= 0) return;
    const s = synth >>> 0;
    for (let i = linAliases.length - 1; i >= 0; i--) {
      const e = linAliases[i];
      if (e.lin === start && e.end === end && e.synth === s && e.range === range) return;
      if (e.lin < end && e.end > start) linAliases.splice(i, 1);
    }
    linAliases.splice(aliasIndex(start), 0, { lin: start, end, synth: s, range });
    range.hasAlias = true;
  };
  const clearLinAliases = (range) => {
    if (!range.hasAlias) return;
    for (let i = linAliases.length - 1; i >= 0; i--) {
      if (linAliases[i].range === range) linAliases.splice(i, 1);
    }
    range.hasAlias = false;
  };
  const aliasEntry = (lin) => {
    if (lin < 4096 || lin >= rt._ADDR_BASE || linAliases.length === 0) return undefined;
    const idx = aliasIndex(lin);
    if (idx < linAliases.length && linAliases[idx].lin === lin) return linAliases[idx];
    const prev = idx > 0 ? linAliases[idx - 1] : undefined;
    if (prev !== undefined && (lin < prev.end || (lin === prev.end && !rt.lin_is_live(lin)))) return prev;
    return undefined;
  };
  const canonicalAddr = (lin) => {
    const e = aliasEntry(lin);
    return e === undefined ? lin : (e.synth + (lin - e.lin)) >>> 0;
  };
  const aliasRangeOf = (lin) => aliasEntry(lin)?.range;
  const hasLinAlias = (lin) => linAliases.length > 0 && aliasEntry(lin) !== undefined;
  const hasAnyAlias = () => linAliases.length > 0;
  const dropLinAliases = (ptr, held, vacateRange) => {
    if (linAliases.length === 0) return;
    const start = ptr >>> 0, end = (start + held) >>> 0;
    const toVacate = [];
    for (let i = linAliases.length - 1; i >= 0; i--) {
      const e = linAliases[i];
      if (e.lin >= end || e.end <= start) continue;
      linAliases.splice(i, 1);
      const r = e.range;
      if (r.linear === e.lin) {
        r.linear = undefined;
        toVacate.push(r);
      } else {
        if (r.subBufs !== undefined) {
          for (const sub of r.subBufs) if (sub.linear === e.lin) sub.linear = undefined;
        }
        if (r.others !== undefined) {
          for (const ent of r.others) {
            if (ent.linear === e.lin || ent.allocBase === e.lin) ent.linear = ent.allocBase = undefined;
          }
        }
      }
    }
    for (const r of toVacate) vacateRange(r);
  };

  // Walks `_homes` upward from `obj`, marking every enclosing container in `_has_bound_descendant`
  // so `_own`, `shallow_copy`, and `swap` stay O(1) for ordinary objects while detaching bound trees.
  const markBoundAncestors = (obj) => {
    let cur = obj;
    for (let d = 0; d < 16 && cur !== null && typeof cur === "object"; d++) {
      const h = rt._homes?.get(cur);
      if (h === undefined || h.buf === null || typeof h.buf !== "object" || rt._peek(h.buf, h.off) !== cur) break;
      rt._has_bound_descendant.add(h.buf);
      cur = h.buf;
    }
  };
  rt._mark_bound_ancestors = markBoundAncestors;

  // Intercepts whole-field assignments (`o.inner = ...`, `w.a = [...]`, `big.s = ...`) on promoted
  // containers so writes flow into the bound child's linear backing without detaching it.
  const bindContainer = (parent, prop, child) => {
    if (parent === null || typeof parent !== "object" || child === null || typeof child !== "object") return;
    rt._bound_containers.add(child);
    rt._has_bound_descendant.add(parent);
    markBoundAncestors(parent);
    Object.defineProperty(parent, prop, {
      enumerable: true,
      configurable: true,
      get: () => child,
      set: (next) => {
        if (next === child || next === null || typeof next !== "object") return;
        if (Array.isArray(child)) {
          for (let i = 0; i < child.length && i < next.length; i++) child[i] = next[i];
        } else {
          for (const k of Object.keys(next)) child[k] = next[k];
        }
      },
    });
  };

  // Materializes a live JS object/array tree from `leaves` at `elemBase`. When `liveLinear` is true
  // (promoted spare slots), installs live linear field/array bindings directly via `_bind_field` /
  // `_settle` WITHOUT eagerly decoding uninitialized bytes (`P0-3`).
  const materializeElem = (leaves, elemBase, bindElem, liveLinear = false) => {
    const isRootArr = leaves.some(([, p, k, c]) => k !== "" && k !== "#" && p.length === 0 && c !== undefined);
    const firstKey = leaves.find(([, p, k]) => k !== "" && k !== "#" && p.length > 0)?.[1][0];
    const root = isRootArr || typeof firstKey === "number" ? [] : {};
    for (const [start, path, lkind, cnt] of leaves) {
      if (lkind === "" || lkind === "#") continue;
      const codec = rt.elem_codec(lkind);
      let obj = root;
      for (let j = 0; j + 1 < path.length; j++) {
        const prop = path[j];
        if (obj[prop] === undefined) obj[prop] = typeof path[j + 1] === "number" ? [] : {};
        if (liveLinear) bindContainer(obj, prop, obj[prop]);
        obj = obj[prop];
      }
      const leafAddr = (elemBase + start) >>> 0;
      if (cnt !== undefined) {
        if (liveLinear) {
          const arr = path.length === 0 ? root : new Array(cnt);
          arr.length = cnt;
          if (path.length > 0) {
            obj[path[path.length - 1]] = arr;
            bindContainer(obj, path[path.length - 1], arr);
          }
          rt._settle(arr, leafAddr, lkind);
        } else {
          const arr = new Array(cnt);
          for (let k = 0; k < cnt; k++) arr[k] = codec.load((leafAddr + k * codec.size) >>> 0);
          if (path.length === 0) {
            root.length = cnt;
            for (let k = 0; k < cnt; k++) root[k] = arr[k];
          } else {
            obj[path[path.length - 1]] = arr;
          }
        }
      } else if (path.length > 0) {
        if (liveLinear) rt._bind_field(obj, path[path.length - 1], leafAddr, lkind);
        else obj[path[path.length - 1]] = codec.load(leafAddr);
      }
    }
    if (liveLinear) {
      rt._bound_containers.add(root);
      markBoundAncestors(root);
    } else {
      bindElem(root, elemBase);
    }
    return root;
  };

  // Lazily decodes individual fields & array elements from a detached `snap.raw` byte snapshot on
  // first read, so partial writes never decode uninitialized sibling fields or array elements (`P0-3`, `P0-10`).
  const buildLazySnapObj = (snap) => {
    const { leaves, raw } = snap;
    const isRootArr = leaves.some(([, p, k, c]) => k !== "" && k !== "#" && p.length === 0 && c !== undefined);
    const firstKey = leaves.find(([, p, k]) => k !== "" && k !== "#" && p.length > 0)?.[1][0];
    const root = isRootArr || typeof firstKey === "number" ? [] : {};
    const decodeOne = (start, lkind) => {
      const codec = rt.elem_codec(lkind);
      rt.lin_init();
      const sp = rt.sp, tmp = rt.sp_alloc(codec.size, 8);
      rt.U8.set(raw.subarray(start, start + codec.size), tmp);
      const val = codec.load(tmp);
      rt.sp_restore(sp);
      return val;
    };
    const installLazyProp = (target, prop, byteOff, lkind) => {
      const get = () => {
        const v = decodeOne(byteOff, lkind);
        Object.defineProperty(target, prop, { value: v, writable: true, enumerable: true, configurable: true });
        return v;
      };
      get._peek = () => undefined;
      Object.defineProperty(target, prop, {
        enumerable: true, configurable: true, get,
        set: (v) => { Object.defineProperty(target, prop, { value: v, writable: true, enumerable: true, configurable: true }); },
      });
    };
    for (const [start, path, lkind, cnt] of leaves) {
      if (lkind === "" || lkind === "#") continue;
      let obj = root;
      for (let j = 0; j + 1 < path.length; j++) {
        const prop = path[j];
        if (obj[prop] === undefined) obj[prop] = typeof path[j + 1] === "number" ? [] : {};
        obj = obj[prop];
      }
      if (cnt !== undefined) {
        const step = rt.elem_codec(lkind).size;
        const arr = path.length === 0 ? root : (obj[path[path.length - 1]] = new Array(cnt));
        arr.length = cnt;
        for (let k = 0; k < cnt; k++) installLazyProp(arr, k, start + k * step, lkind);
      } else if (path.length > 0) {
        installLazyProp(obj, path[path.length - 1], start, lkind);
      }
    }
    return root;
  };

  const installLazySnap = (arr, idx, snap, rebox) => {
    let cur;
    const get = () => {
      if (cur === undefined) {
        cur = buildLazySnapObj(snap);
        Object.defineProperty(arr, idx, { value: cur, writable: true, enumerable: true, configurable: true });
        if (rebox && cur !== null && typeof cur === "object") rt._boxes.set(cur, { buf: arr, off: idx });
      }
      return cur;
    };
    get._peek = () => cur;
    get._snap = () => (cur === undefined ? snap : undefined);
    Object.defineProperty(arr, idx, {
      enumerable: true, configurable: true, get,
      set: (v) => { cur = v; Object.defineProperty(arr, idx, { value: v, writable: true, enumerable: true, configurable: true }); },
    });
  };

  const copyPromotedSlot = (src, srcIdx, dst, dstIdx, rebox) => {
    const d = Object.getOwnPropertyDescriptor(src, srcIdx);
    if (d === undefined) return;
    if ("value" in d) {
      const v = (dst[dstIdx] = rt._own(d.value));
      if (rebox && v !== null && typeof v === "object") rt._boxes.set(v, { buf: dst, off: dstIdx });
      return;
    }
    if (d.get === undefined) return;
    if (d.get._peek !== undefined) {
      const cur = d.get._peek();
      if (cur !== undefined) {
        const v = (dst[dstIdx] = rt._own(cur));
        if (rebox && v !== null && typeof v === "object") rt._boxes.set(v, { buf: dst, off: dstIdx });
      } else {
        const snap = d.get._snap?.();
        if (snap !== undefined) installLazySnap(dst, dstIdx, snap, rebox);
      }
      return;
    }
    const v = (dst[dstIdx] = rt._own(d.get.call(src)));
    if (rebox && v !== null && typeof v === "object") rt._boxes.set(v, { buf: dst, off: dstIdx });
  };

  const liftArrayLeaves = (elemLeaves, elemSize, len) => {
    if (elemLeaves === undefined || elemSize <= 0 || len <= 0 || elemLeaves.length * len > 256) return undefined;
    const out = [];
    for (let i = 0; i < len; i++) {
      for (const [st, path, lk, cnt, stride] of elemLeaves) {
        out.push([i * elemSize + st, [i, ...path], lk, cnt, stride]);
      }
    }
    return out;
  };

  const rangeMeta = (range, block) => {
    const unit = range.unit ?? (block && !block.fresh && block.es > 0 ? block.es : undefined);
    const leaves = range.unit !== undefined
      ? (range.leaves ?? (block && !block.fresh && block.es === range.unit ? block.leaves : undefined))
      : block?.leaves;
    let kind = range.unit !== undefined
      ? (range.kind ?? (block && !block.fresh && block.es === range.unit ? block.kind : undefined))
      : block?.kind;
    if (unit === 1 && kind === undefined && leaves === undefined) kind = "u8";
    return { unit, leaves, kind };
  };
  const rootCoversAt = (meta, at) => meta.unit !== undefined
    && (meta.leaves !== undefined ? covers(meta.leaves, meta.unit, at) : meta.kind !== undefined);

  const unwrapBox = (obj) => (rt._boxed?.has(obj) && Array.isArray(obj) && obj.length === 1 ? rt._peek(obj, 0) : obj);

  // Walks `_homes` from `obj` up to an element of `rangeBuf`, returning `{ elemIdx, elemPath }` so
  // `isOtherLive` / `pruneStaleOthers` track `slice::swap` / `swap_remove` / `mem::replace` (`P0-1`, `P0-4`).
  const resolveElemPath = (rangeBuf, obj, key) => {
    if (!Array.isArray(rangeBuf) || obj === null || typeof obj !== "object" || obj === rangeBuf) return undefined;
    const path = key !== undefined ? [key] : [];
    let cur = unwrapBox(obj);
    for (let d = 0; d < 12 && cur !== null && typeof cur === "object"; d++) {
      const h = rt._homes?.get(cur);
      if (h !== undefined && rt._peek(h.buf, h.off) === cur) {
        if (h.buf === rangeBuf && typeof h.off === "number") return { elemIdx: h.off, elemPath: path };
        path.unshift(h.off);
        cur = h.buf;
        continue;
      }
      for (let i = 0; i < rangeBuf.length; i++) {
        if (rt._peek(rangeBuf, i) === cur) return { elemIdx: i, elemPath: path };
      }
      break;
    }
    return undefined;
  };

  // Verifies that a `range.others` entry still points to live, unreplaced enum/field storage.
  const isOtherLive = (entry, rangeBuf) => {
    const of = entry.of;
    if (of === undefined) return true;
    const target = unwrapBox(of.buf);
    if (entry.elemPath !== undefined && entry.elemIdx !== undefined && Array.isArray(rangeBuf)) {
      const limit = of.key !== undefined ? entry.elemPath.length - 1 : entry.elemPath.length;
      let obj = rt._peek(rangeBuf, entry.elemIdx);
      for (let k = 0; k < limit && obj != null; k++) obj = obj[entry.elemPath[k]];
      if (obj !== target) return false;
    } else {
      let cur = target;
      for (let d = 0; d < 16 && cur !== null && typeof cur === "object" && cur !== rangeBuf; d++) {
        const h = rt._homes?.get(cur) ?? rt._valid_box(cur);
        if (h === undefined) {
          if (Array.isArray(rangeBuf)) {
            const idx = entry.elemIdx ?? (() => {
              const step = rt._addrs.get(rangeBuf)?.unit ?? rt._blocks.get(rangeBuf)?.es ?? rt._elem_stride?.get(rangeBuf);
              return step > 0 && entry.at >= 0 ? Math.floor(entry.at / step) : -1;
            })();
            if (idx < 0 || rt._peek(rangeBuf, idx) !== cur) return false;
            break;
          }
          if (rangeBuf !== undefined && of.key !== undefined) return false;
          break;
        }
        if (rt._peek(h.buf, h.off) !== cur) return false;
        cur = h.buf;
      }
    }
    if (entry.tag !== undefined && of.buf !== null && typeof of.buf === "object") {
      if (("TAG" in of.buf ? of.buf.TAG : of.buf.$) !== entry.tag) return false;
    }
    if (entry.boundObj !== undefined && of.key !== undefined && of.buf?.[of.key] !== entry.boundObj) return false;
    if (entry.linear !== undefined && of.key !== undefined && of.leaves === undefined) {
      if (rt.lin_addr({ buf: of.buf, off: of.key }) !== entry.linear) return false;
    }
    return true;
  };

  // Removes stale `range.others` entries and refreshes swapped `range.subBufs` / `elemPath` slots.
  const pruneStaleOthers = (range) => {
    if (range === undefined) return;
    const rangeBuf = range.buf instanceof WeakRef ? range.buf.deref() : range.buf;
    const staleBases = [];
    if (range.subBufs !== undefined && Array.isArray(rangeBuf)) {
      for (const sub of range.subBufs) {
        if (sub.elemPath === undefined || sub.elemIdx === undefined) continue;
        let obj = rt._peek(rangeBuf, sub.elemIdx);
        for (let k = 0; k < sub.elemPath.length && obj != null; k++) obj = obj[sub.elemPath[k]];
        if (obj !== null && typeof obj === "object" && obj !== sub.buf) {
          if (sub.linear !== undefined) { staleBases.push(sub.linear); sub.linear = undefined; }
          sub.buf = obj;
        }
      }
    }
    if (range.others !== undefined && range.others.length > 0) {
      for (let i = range.others.length - 1; i >= 0; i--) {
        const ent = range.others[i];
        if (isOtherLive(ent, rangeBuf)) continue;
        const base = ent.allocBase ?? ent.linear;
        if (base !== undefined) staleBases.push(base);
        if (ent.elemPath !== undefined && ent.elemIdx !== undefined && Array.isArray(rangeBuf)) {
          const isField = ent.of?.key !== undefined;
          const limit = isField ? ent.elemPath.length - 1 : ent.elemPath.length;
          let obj = rt._peek(rangeBuf, ent.elemIdx);
          for (let k = 0; k < limit && obj != null; k++) {
            const parent = obj, key = ent.elemPath[k];
            obj = parent[key];
            if (obj !== null && typeof obj === "object" && rt._homes?.get(obj)?.buf !== parent) {
              rt._homes.set(obj, { buf: parent, off: key });
            }
          }
          const wasBoxed = !isField && rt._boxed?.has(ent.of.buf);
          const curTarget = unwrapBox(ent.of.buf);
          const tagOk = obj !== null && typeof obj === "object"
            && (!isField || ent.tag === undefined || ("TAG" in obj ? obj.TAG : obj.$) === ent.tag);
          if (tagOk && obj !== curTarget) {
            if (isField) {
              const key = ent.elemPath[ent.elemPath.length - 1];
              ent.of = { ...ent.of, buf: obj, key };
              ent.p = rt._is_byte_slot(ent.p) ? rt._byte_slot({ ...ent.p.of, buf: obj, key, at: ent.p.off }, ent.p.to) : { ...ent.p, buf: obj, off: key };
            } else {
              const nextBuf = wasBoxed ? rt.box(obj).buf : obj;
              ent.of = { ...ent.of, buf: nextBuf };
              ent.p = rt._is_byte_slot(ent.p) ? rt._byte_slot({ ...ent.p.of, buf: nextBuf, at: ent.p.off }, ent.p.to) : { ...ent.p, buf: nextBuf };
            }
            ent.linear = ent.allocBase = ent.linSize = ent.boundObj = undefined;
            continue;
          }
        }
        range.others.splice(i, 1);
      }
    }
    for (const base of staleBases) {
      if (base === range.linear) continue;
      if (range.subBufs?.some((s) => s.linear === base)) continue;
      if (range.others?.some((e) => e.linear === base || e.allocBase === base)) continue;
      if (rt.lin_is_live(base)) rt.lin_dealloc(base, 1, 1);
    }
  };

  const onEnumSwitch = (target, validHome) => {
    let cur = target;
    for (let d = 0; d < 12 && cur !== null && typeof cur === "object"; d++) {
      const r = rt._addrs.get(cur);
      if (r !== undefined) pruneStaleOthers(r);
      const box = rt._valid_box(cur);
      if (box !== undefined) {
        const br = rt._addrs.get(box.buf);
        if (br !== undefined) pruneStaleOthers(br);
      }
      const h = validHome(cur);
      if (h !== undefined) { cur = h.buf; continue; }
      if (box !== undefined && box.buf !== cur) { cur = box.buf; continue; }
      break;
    }
  };

  // Unexposed sub-allocations (`rootBuf -> Set<lin>`) with GC finalizer (`P1-1`).
  const ownedLin = new WeakMap();
  const ownedGone = typeof FinalizationRegistry === "function"
    ? new FinalizationRegistry((set) => { for (const l of set) if (rt.lin_is_live(l)) rt.lin_dealloc(l, 1, 1); })
    : undefined;

  const recordOwnedLin = (obj, lin, validHome) => {
    let cur = obj, root = obj;
    for (let d = 0; d < 12 && cur !== null && typeof cur === "object"; d++) {
      const h = validHome(cur) ?? rt._valid_box(cur);
      if (h === undefined || h.buf === null || typeof h.buf !== "object" || rt._peek(h.buf, h.off) !== cur) break;
      root = h.buf;
      cur = h.buf;
    }
    if (root === null || typeof root !== "object") return;
    let set = ownedLin.get(root);
    if (set === undefined) {
      ownedLin.set(root, (set = new Set()));
      if (!isHeapOwned(root)) ownedGone?.register(root, set);
    }
    set.add(lin >>> 0);
  };

  const freePromotedRange = (range) => {
    if (range === undefined) return;
    const bases = [], seen = new Set();
    const add = (lin) => { if (lin !== undefined && !seen.has(lin)) { seen.add(lin); bases.push(lin); } };
    add(range.linear);
    if (range.subBufs !== undefined) for (const sub of range.subBufs) add(sub.linear);
    if (range.others !== undefined) for (const ent of range.others) add(ent.allocBase ?? ent.linear);
    for (const lin of bases) if (rt.lin_is_live(lin)) rt.lin_dealloc(lin, 1, 1);
  };

  const freePromotedBuf = (buf) => {
    const range = buf !== null && typeof buf === "object" ? rt._addrs.get(buf) : undefined;
    freePromotedRange(range);
    if (buf !== null && typeof buf === "object") {
      const own = ownedLin.get(buf);
      if (own !== undefined) {
        for (const l of own) if (rt.lin_is_live(l)) rt.lin_dealloc(l, 1, 1);
        ownedLin.delete(buf);
      }
    }
  };

  const hasPromotedBuf = (buf) => {
    if (buf === null || typeof buf !== "object") return false;
    const own = ownedLin.get(buf);
    if (own !== undefined) for (const l of own) if (rt.lin_is_live(l)) return true;
    const range = rt._addrs.get(buf);
    return range !== undefined && (range.linear !== undefined
      || (range.subBufs !== undefined && range.subBufs.some((s) => s.linear !== undefined))
      || (range.others !== undefined && range.others.some((e) => e.linear !== undefined || e.allocBase !== undefined)));
  };

  // Reclaims promoted linear memory of dead stack locals on function exit (`P1-1`).
  rt._free_locals = (...xs) => {
    for (let i = 0; i < xs.length; i++) {
      const v = xs[i];
      if (v === null || typeof v !== "object") continue;
      const b = rt._valid_box(v);
      if (b !== undefined && rt._boxed.has(b.buf)) {
        freePromotedBuf(b.buf);
        rt._vacate(b.buf);
        freePromotedBuf(v);
      } else if (b === undefined && !Array.isArray(v)) {
        freePromotedBuf(v);
      }
      if (Array.isArray(v)) {
        const blk = rt._blocks.get(v);
        if (blk === undefined) {
          const vb = rt._valid_box(v);
          if (vb === undefined || rt._boxed.has(vb.buf)) { freePromotedBuf(v); rt._vacate(v); }
        } else if (blk.stack) {
          if (blk.linear !== undefined) {
            if (rt.lin_is_live(blk.linear)) rt.lin_dealloc(blk.linear, blk.bytes, 1);
            freePromotedBuf(v);
            rt._retire(v);
          } else {
            freePromotedBuf(v);
            rt._vacate(v);
          }
        }
      }
    }
  };

  rt._addr_state = {
    END, rangeFor, rangeAt, vacate, markExposed, ensureRange, flushLent,
    recordLinAlias, clearLinAliases, canonicalAddr, aliasRangeOf, hasLinAlias, hasAnyAlias, dropLinAliases,
    markBoundAncestors, bindContainer, materializeElem, installLazySnap, copyPromotedSlot,
    liftArrayLeaves, rangeMeta, rootCoversAt, resolveElemPath, isOtherLive, pruneStaleOthers, onEnumSwitch,
    recordOwnedLin, freePromotedRange, freePromotedBuf, hasPromotedBuf,
  };
})();
