// Linear promotion, guarded alias mapping, and bound-container tracking for `addrs.js`.
// Loaded right after `addr_views.js` and before `addrs.js`.
(() => {
  const rt = globalThis.__rt;
  const { covers } = rt._addr_views;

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

  // Two-phase removal: splice all overlapping aliases first, then vacate affected root ranges so
  // `vacateRange` -> `clearLinAliases` never mutates `linAliases` mid-iteration (P1-1).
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
      if (h === undefined || h.buf === null || typeof h.buf !== "object" || h.buf?.[h.off] !== cur) break;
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

  // Lazily materializes a live JS object/array tree from linear bytes at `elemBase` for spare
  // uninitialized slots (e.g. `Vec<S>` or `Vec<[T; N]>` written via raw linear pointer + `set_len`).
  const materializeElem = (leaves, elemBase, bindElem) => {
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
        obj = obj[prop];
      }
      const leafAddr = (elemBase + start) >>> 0;
      if (cnt !== undefined) {
        const arr = new Array(cnt);
        for (let k = 0; k < cnt; k++) arr[k] = codec.load((leafAddr + k * codec.size) >>> 0);
        if (path.length === 0) {
          root.length = cnt;
          for (let k = 0; k < cnt; k++) root[k] = arr[k];
        } else {
          obj[path[path.length - 1]] = arr;
        }
      } else if (path.length > 0) {
        obj[path[path.length - 1]] = codec.load(leafAddr);
      }
    }
    bindElem(root, elemBase);
    return root;
  };

  // Promotes an object-model buffer or aggregate into guarded linear memory, returning `{ lin, size }`
  // and binding intermediate nested struct/array properties + spare array slots so writes stay live.
  // Never sets `block.linear` on aggregate blocks (`leaves !== undefined`) so object-model `copy`/
  // `scale`/`unscale`/`realloc` keep seeing the JS struct array (P1-4).
  const promoteToLinear = (buf, isWhole, unit, kind, leaves, align, block) => {
    if (leaves === undefined) {
      const size = Math.max(1, block?.bytes ?? (rt._isBuf(buf) ? buf.length * unit : unit));
      const existing = rt.lin_addr({ buf, off: 0 });
      if (existing >= 0) return { lin: existing, size };
      if (rt._isBuf(buf) && !rt._dangling_of.has(buf)
          && (block === undefined || block.kind !== undefined || block.fresh || block.es === 1)) {
        rt.lin_init();
        const k = block ? (block.kind ?? (block.fresh || block.es === 1 ? "u8" : kind ?? "u8")) : (kind ?? "u8");
        const lin = rt.lin_alloc_guarded(size, align, !!block?.zeroed);
        rt._settle(buf, lin, k);
        if (block !== undefined) Object.assign(rt._blocks.get(buf), { bytes: block.bytes, align: block.align, leaves: block.leaves });
        return { lin, size };
      }
      return { lin: rt.to_linear({ buf, off: 0 }, align, kind ?? "u8"), size };
    }
    rt.lin_init();
    const baseBuf = isWhole ? rt.box(buf).buf : buf;
    const count = Array.isArray(baseBuf) ? baseBuf.length : 1;
    const size = Math.max(1, count * unit);
    const linBase = rt.lin_alloc_guarded(size, align);
    const bound = new Map();
    const bindOnce = (parent, prop, child) => {
      if (parent === null || typeof parent !== "object" || child === null || typeof child !== "object") return;
      let keys = bound.get(parent);
      if (keys === undefined) bound.set(parent, (keys = new Set()));
      if (keys.has(prop)) return;
      keys.add(prop);
      bindContainer(parent, prop, child);
    };
    const bindElem = (root, elemBase) => {
      let any = false;
      for (const [start, path, lkind, cnt] of leaves) {
        if (lkind === "" || lkind === "#") continue;
        any = true;
        const elemSize = rt.elem_codec(lkind).size;
        let obj = root;
        for (let j = 0; j + 1 < path.length && obj != null; j++) {
          const prop = path[j];
          const next = obj[prop];
          bindOnce(obj, prop, next);
          obj = next;
        }
        if (obj === null || typeof obj !== "object") continue;
        const leafAddr = (elemBase + start) >>> 0;
        if (cnt !== undefined) {
          const prop = path[path.length - 1];
          const arr = path.length === 0 ? obj : obj[prop];
          if (Array.isArray(arr)) {
            if (path.length > 0) bindOnce(obj, prop, arr);
            if (!rt._blocks.get(arr)?.linear) rt._settle(arr, leafAddr, lkind);
            else for (let k = 0; k < cnt; k++) rt._move_field(arr, k, (leafAddr + k * elemSize) >>> 0, lkind);
          }
        } else if (path.length > 0) {
          rt._move_field(obj, path[path.length - 1], leafAddr, lkind);
        }
      }
      if (any) {
        rt._bound_containers.add(root);
        markBoundAncestors(root);
      }
      return any;
    };
    const hasLiveLeaf = leaves.some(([, , lkind]) => lkind !== "" && lkind !== "#");
    for (let i = 0; i < count; i++) {
      const root = baseBuf[i];
      const elemBase = (linBase + i * unit) >>> 0;
      if (root !== null && typeof root === "object") {
        if (bindElem(root, elemBase)) bindOnce(baseBuf, i, root);
      } else if (hasLiveLeaf && Array.isArray(baseBuf)) {
        let cur = root;
        Object.defineProperty(baseBuf, i, {
          enumerable: true,
          configurable: true,
          get: () => {
            if (cur === undefined) cur = materializeElem(leaves, elemBase, bindElem);
            return cur;
          },
          set: (next) => {
            if (next === cur) return;
            if (next === null || typeof next !== "object") { cur = next; return; }
            if (cur === null || typeof cur !== "object") {
              cur = next;
              bindElem(cur, elemBase);
            } else if (Array.isArray(cur)) {
              for (let j = 0; j < cur.length && j < next.length; j++) cur[j] = next[j];
            } else {
              for (const k of Object.keys(next)) cur[k] = next[k];
            }
          },
        });
      }
    }
    return { lin: linBase, size };
  };

  const syncSubBufs = (range) => {
    if (range.subBufs === undefined) return;
    for (const sub of range.subBufs) {
      const sblk = rt._blocks.get(sub.buf);
      if (sblk?.linear !== undefined) sub.linear = sblk.linear;
    }
  };

  // Verifies that a `range.others` entry still points to live, unreplaced enum/field storage
  // (catching in-place `overwrite` variant switches, direct property replacements, and `_boxes` swaps).
  const isOtherLive = (entry, rangeBuf) => {
    const of = entry.of;
    if (of === undefined) return true;
    let cur = of.buf;
    for (let d = 0; d < 16 && cur !== null && typeof cur === "object" && cur !== rangeBuf; d++) {
      const h = rt._homes?.get(cur) ?? rt._boxes?.get(cur);
      if (h === undefined) break;
      if (h.buf?.[h.off] !== cur) return false;
      cur = h.buf;
    }
    if (entry.tag !== undefined && of.buf !== null && typeof of.buf === "object") {
      const curTag = "TAG" in of.buf ? of.buf.TAG : of.buf.$;
      if (curTag !== entry.tag) return false;
    }
    if (entry.boundObj !== undefined && of.key !== undefined && of.buf?.[of.key] !== entry.boundObj) {
      return false;
    }
    if (entry.linear !== undefined && of.key !== undefined && of.leaves === undefined) {
      if (rt.lin_addr({ buf: of.buf, off: of.key }) !== entry.linear) return false;
    }
    return true;
  };

  // Removes stale `range.others` entries and immediately frees their unshared linear allocations.
  const pruneStaleOthers = (range) => {
    if (range?.others === undefined || range.others.length === 0) return;
    const rangeBuf = range.buf instanceof WeakRef ? range.buf.deref() : range.buf;
    const staleBases = [];
    for (let i = range.others.length - 1; i >= 0; i--) {
      const ent = range.others[i];
      if (isOtherLive(ent, rangeBuf)) continue;
      range.others.splice(i, 1);
      const base = ent.allocBase ?? ent.linear;
      if (base !== undefined) staleBases.push(base);
    }
    for (const base of staleBases) {
      if (base === range.linear) continue;
      if (range.subBufs?.some((s) => s.linear === base)) continue;
      if (range.others.some((e) => e.linear === base || e.allocBase === base)) continue;
      if (rt.lin_is_live(base)) rt.lin_dealloc(base, 1, 1);
    }
  };

  const onEnumSwitch = (target, validHome) => {
    let cur = target;
    for (let d = 0; d < 12 && cur !== null && typeof cur === "object"; d++) {
      const r = rt._addrs.get(cur);
      if (r !== undefined) pruneStaleOthers(r);
      const box = rt._boxes.get(cur);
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

  // Resolves or promotes the best covering `range.others` entry for `at`, preferring covering
  // aggregates over scalars and never re-promoting an already-allocated opaque entry.
  const promoteOthers = (range, at, align) => {
    pruneStaleOthers(range);
    if (range.others === undefined) return undefined;
    for (const entry of range.others) {
      const span = entry.linSize ?? entry.size;
      if (entry.linear !== undefined && at >= entry.at && at < entry.at + span
          && entry.of !== undefined && covers(entry.of.leaves, entry.of.size, at - entry.at)) {
        return (entry.linear + (at - entry.at)) >>> 0;
      }
    }
    let chosen, chosenCov = false, fallbackLin;
    for (const entry of range.others) {
      const span = Math.max(entry.size, entry.of?.leaves !== undefined ? entry.of.size : 0);
      if (entry.of === undefined || at < entry.at || at >= entry.at + span) continue;
      if (!covers(entry.of.leaves, entry.of.size, at - entry.at)) {
        if (entry.linear !== undefined && fallbackLin === undefined) fallbackLin = (entry.linear + (at - entry.at)) >>> 0;
        continue;
      }
      const isAgg = entry.of.leaves !== undefined;
      if (!chosenCov || (isAgg && (chosen.of.leaves === undefined || span > (chosen.linSize ?? chosen.size)))) {
        chosen = entry;
        chosenCov = true;
      }
    }
    if (chosen === undefined) return fallbackLin;
    const of = chosen.of;
    if (of.key !== undefined && of.leaves === undefined) {
      const k = of.kind ?? "u8";
      const ksz = Math.max(1, of.size ?? rt.elem_codec(k).size);
      const existing = rt.lin_addr({ buf: of.buf, off: of.key });
      if (existing >= 0) {
        chosen.linear = chosen.allocBase = existing;
        chosen.linSize = ksz;
        recordLinAlias(existing, ksz, range.base + chosen.at, range);
      } else {
        rt.lin_init();
        const lin = rt._move_field(of.buf, of.key, rt.lin_alloc_guarded(ksz, align), k);
        chosen.linear = chosen.allocBase = lin;
        chosen.linSize = ksz;
        recordLinAlias(lin, ksz, range.base + chosen.at, range);
      }
    } else {
      const ebuf = of.key !== undefined ? rt.box(of.buf[of.key]).buf : of.buf;
      const eblk = of.key === undefined ? rt._blocks.get(of.buf) : undefined;
      const { lin, size: lsz } = promoteToLinear(
        ebuf, false, of.size, of.kind, of.leaves, Math.max(align, of.leaves !== undefined ? 8 : 1), eblk,
      );
      if (of.key !== undefined) {
        chosen.boundObj = of.buf[of.key];
        bindContainer(of.buf, of.key, chosen.boundObj);
      }
      const span = Math.max(chosen.size ?? 0, of.size ?? 0, lsz);
      chosen.allocBase = lin;
      chosen.linear = (lin + (of.key === undefined ? of.at : 0)) >>> 0;
      chosen.linSize = span;
      recordLinAlias(chosen.linear, span, range.base + chosen.at, range);
      syncSubBufs(range);
    }
    return (chosen.linear + (at - chosen.at)) >>> 0;
  };

  // Unexposed sub-allocations (`rootBuf -> Set<lin>`) so `to_linear` BEFORE `expose` frees on drop.
  const ownedLin = new WeakMap();

  const recordOwnedLin = (obj, lin, validHome) => {
    let cur = obj, root = obj;
    for (let d = 0; d < 12 && cur !== null && typeof cur === "object"; d++) {
      const h = validHome(cur) ?? rt._boxes.get(cur);
      if (h === undefined || h.buf === null || typeof h.buf !== "object" || h.buf?.[h.off] !== cur) break;
      root = h.buf;
      cur = h.buf;
    }
    if (root === null || typeof root !== "object") return;
    let set = ownedLin.get(root);
    if (set === undefined) ownedLin.set(root, (set = new Set()));
    set.add(lin >>> 0);
  };

  // Walks enclosing `_homes`/`_boxes` from `(curObj, curAt, curSize, curLeaves)` to promote the
  // largest covering root container into one canonical range + contiguous linear block before `expose`.
  const promoteEnclosingBeforeExpose = (curObj, curAt, curSize, curLeaves, align, validHome, ensureRange) => {
    if (curSize === undefined || curLeaves === undefined || !covers(curLeaves, curSize, curAt)) return -1;
    for (let d = 0; d < 8; d++) {
      const h = validHome(curObj);
      if (h === undefined || h.fo === undefined || h.fs === undefined || h.fl === undefined) break;
      const upAt = curAt + h.fo;
      if (!covers(h.fl, h.fs, upAt)) break;
      curObj = h.buf; curAt = upAt; curSize = h.fs; curLeaves = h.fl;
    }
    const owner = validHome(curObj) ?? rt._boxes.get(curObj);
    let rootBuf, elemIdx = 0;
    if (owner !== undefined && typeof owner.off === "number" && owner.fo === undefined && Array.isArray(owner.buf)) {
      rootBuf = owner.buf;
      elemIdx = owner.off;
    } else {
      rootBuf = rt.box(curObj).buf;
    }
    const totalOff = elemIdx * curSize + curAt;
    const range = ensureRange(rootBuf, curSize, curLeaves);
    if (range.linear !== undefined && rt.lin_is_live(range.linear)) return (range.linear + totalOff) >>> 0;
    const rblk = rt._blocks.get(rootBuf);
    const { lin, size } = promoteToLinear(
      rootBuf, false, curSize, undefined, curLeaves, Math.max(align, 8), rblk,
    );
    range.linear = lin;
    recordLinAlias(lin, size, range.base, range);
    syncSubBufs(range);
    return (lin + totalOff) >>> 0;
  };

  // Collects all distinct linear allocation bases BEFORE calling `lin_dealloc`, so `vacate(range)`
  // clearing `range.subBufs`/`range.others` cannot hide remaining bases (P2-1, P2-2).
  const freePromotedBuf = (buf) => {
    const range = buf !== null && typeof buf === "object" ? rt._addrs.get(buf) : undefined;
    const bases = [];
    const seen = new Set();
    const add = (lin) => {
      if (lin !== undefined && !seen.has(lin)) { seen.add(lin); bases.push(lin); }
    };
    if (range !== undefined) {
      add(range.linear);
      if (range.subBufs !== undefined) for (const sub of range.subBufs) add(sub.linear);
      if (range.others !== undefined) for (const ent of range.others) add(ent.allocBase ?? ent.linear);
    }
    if (buf !== null && typeof buf === "object") {
      const own = ownedLin.get(buf);
      if (own !== undefined) { for (const l of own) add(l); ownedLin.delete(buf); }
    }
    for (const lin of bases) if (rt.lin_is_live(lin)) rt.lin_dealloc(lin, 1, 1);
  };

  const hasPromotedBuf = (buf) => {
    if (buf === null || typeof buf !== "object") return false;
    const own = ownedLin.get(buf);
    if (own !== undefined) for (const l of own) if (rt.lin_is_live(l)) return true;
    const range = rt._addrs.get(buf);
    if (range === undefined) return false;
    if (range.linear !== undefined) return true;
    if (range.subBufs !== undefined && range.subBufs.some((s) => s.linear !== undefined)) return true;
    if (range.others !== undefined && range.others.some((e) => e.linear !== undefined || e.allocBase !== undefined)) return true;
    return false;
  };

  const isExposedRange = (buf) => (rt._addrs.get(buf)?.uses ?? 0) > 0;
  const hasExposedAddr = (buf, validHome) => {
    if (isExposedRange(buf)) return true;
    const selfBox = rt._boxes.get(buf);
    if (selfBox !== undefined && isExposedRange(selfBox.buf)) return true;
    let cur = buf;
    for (let d = 0; d < 8 && cur !== null && typeof cur === "object"; d++) {
      const h = validHome(cur);
      if (h === undefined) break;
      const box = rt._boxes.get(h.buf);
      if (isExposedRange(h.buf) || (box !== undefined && isExposedRange(box.buf))) return true;
      cur = h.buf;
    }
    return false;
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

  const preSettleLinear = (buf, align, elemSize, locate, rangeAt, end, validHome, ensureRange) => {
    if (!hasExposedAddr(buf, validHome)) {
      const h = validHome(buf);
      if (h !== undefined && h.fo !== undefined && h.fs !== undefined && h.fl !== undefined) {
        return promoteEnclosingBeforeExpose(h.buf, h.fo, h.fs, h.fl, align, validHome, ensureRange);
      }
      return -1;
    }
    const synth = locate({ buf, off: 0 }, elemSize, false);
    if (synth < rt._ADDR_BASE || synth >= end) return -1;
    const range = rangeAt(synth);
    if (range === undefined) return -1;
    const rangeBuf = range.buf instanceof WeakRef ? range.buf.deref() : range.buf;
    if (rangeBuf === buf) return range.linear ?? -1;
    const at = synth - range.base;
    const block = rangeBuf !== undefined ? rt._blocks.get(rangeBuf) : undefined;
    if (rootCoversAt(rangeMeta(range, block), at)) return rt.lin_from_addr(synth, align);
    return -1;
  };

  const preSettleField = (p, align, kind, locate, rangeAt, end, validHome, ensureRange) => {
    if (!hasExposedAddr(p.buf, validHome)) {
      if (p.fo !== undefined && p.fs !== undefined && p.fl !== undefined) {
        return promoteEnclosingBeforeExpose(p.buf, p.fo, p.fs, p.fl, align, validHome, ensureRange);
      }
      return -1;
    }
    const ksz = rt.elem_codec(kind).size;
    const synth = locate(p, ksz, false);
    if (synth < rt._ADDR_BASE || synth >= end) return -1;
    const range = rangeAt(synth);
    if (range === undefined) return -1;
    const at = synth - range.base;
    const rangeBuf = range.buf instanceof WeakRef ? range.buf.deref() : range.buf;
    const block = rangeBuf !== undefined ? rt._blocks.get(rangeBuf) : undefined;
    if (rootCoversAt(rangeMeta(range, block), at)) return rt.lin_from_addr(synth, align);
    rt.expose(p, ksz, kind);
    return rt.lin_from_addr(synth, align);
  };

  const onSettleLinear = (buf, lin, bytes, elemSize, kind, locate, rangeAt, end) => {
    const synth = locate({ buf, off: 0 }, elemSize ?? 1, false);
    if (synth < rt._ADDR_BASE || synth >= end) return;
    const range = rangeAt(synth);
    if (range === undefined) return;
    const rangeBuf = range.buf instanceof WeakRef ? range.buf.deref() : range.buf;
    if (rangeBuf === buf) {
      range.linear = lin;
    } else {
      let sub = range.subBufs?.find((s) => s.buf === buf);
      if (sub === undefined) {
        sub = { start: synth - range.base, buf, bytes, unit: elemSize, kind, leaves: undefined, linear: lin };
        (range.subBufs ??= []).push(sub);
      } else {
        sub.linear = lin;
      }
    }
    recordLinAlias(lin, Math.max(1, bytes), synth, range);
  };

  const linFromAddr = (addr, align, rangeAt, end, subLayout, validHome) => {
    if (typeof addr !== "number") return rt.to_linear(addr, align);
    const a = addr >>> 0;
    if (a < rt._ADDR_BASE || a >= end) return a;
    const range = rangeAt(a);
    const buf = range?.buf instanceof WeakRef ? range.buf.deref() : range?.buf;
    if (buf === undefined) return a;
    const at = a - range.base;
    const block = rt._blocks.get(buf);
    const meta = rangeMeta(range, block);
    const { unit, leaves: rleaves } = meta;
    const rootCovers = rootCoversAt(meta, at);
    if (rootCovers && range.linear !== undefined) return (range.linear + at) >>> 0;
    if (rootCovers && block?.linear !== undefined) {
      range.linear = block.linear;
      const bsz = block.bytes ?? (Array.isArray(buf) ? buf.length * unit : unit);
      recordLinAlias(block.linear, Math.max(1, bsz), range.base, range);
      return (block.linear + at) >>> 0;
    }
    if (range.subBufs !== undefined) {
      for (const sub of range.subBufs) {
        if (at >= sub.start && at < sub.start + sub.bytes) {
          const subAt = at - sub.start;
          const { blk: sblk, unit: sunit, leaves: sleaves } = subLayout(sub, 1);
          const existing = sub.linear ?? sblk?.linear;
          if (existing !== undefined && covers(sleaves, sunit, subAt)) {
            if (sub.linear === undefined) {
              sub.linear = existing;
              recordLinAlias(existing, Math.max(1, sblk?.bytes ?? sub.bytes), range.base + sub.start, range);
            }
            return (existing + subAt) >>> 0;
          }
        }
      }
    }
    if (!rootCovers) {
      const fromOthers = promoteOthers(range, at, align);
      if (fromOthers !== undefined) return fromOthers;
    }
    if (!rootCovers && range.subBufs !== undefined) {
      for (const sub of range.subBufs) {
        if (at >= sub.start && at < sub.start + sub.bytes) {
          const subAt = at - sub.start;
          const { blk: sblk, unit: sunit, kind: skind, leaves: sleaves } = subLayout(sub, 1);
          if (!covers(sleaves, sunit, subAt)) continue;
          const { lin, size: lsz } = promoteToLinear(sub.buf, false, sunit, skind, sleaves, align, sblk);
          sub.linear = lin;
          const subHome = validHome(sub.buf);
          if (subHome !== undefined) bindContainer(subHome.buf, subHome.off, sub.buf);
          recordLinAlias(lin, lsz, range.base + sub.start, range);
          return (lin + subAt) >>> 0;
        }
      }
    }
    const existingRoot = range.linear ?? block?.linear;
    if (existingRoot !== undefined) {
      if (range.linear === undefined) {
        range.linear = existingRoot;
        const bsz = block?.bytes ?? (Array.isArray(buf) ? buf.length * (unit ?? 1) : (unit ?? 1));
        recordLinAlias(existingRoot, Math.max(1, bsz), range.base, range);
      }
      return (existingRoot + at) >>> 0;
    }
    const effUnit = unit ?? 1;
    let rkind = range.unit !== undefined ? range.kind : block?.kind;
    if (effUnit === 1 && rkind === undefined && rleaves === undefined) rkind = "u8";
    const { lin, size: lsz } = promoteToLinear(
      buf, range.whole, effUnit, rkind, rleaves, Math.max(align, rleaves !== undefined ? 8 : 1), block,
    );
    range.linear = lin;
    recordLinAlias(lin, lsz, range.base, range);
    syncSubBufs(range);
    return (lin + at) >>> 0;
  };

  rt._addr_linear = {
    recordLinAlias, clearLinAliases, canonicalAddr, aliasRangeOf, hasLinAlias, hasAnyAlias, dropLinAliases,
    bindContainer, promoteToLinear, syncSubBufs, pruneStaleOthers, onEnumSwitch, promoteOthers, linFromAddr,
    recordOwnedLin, freePromotedBuf, hasPromotedBuf, hasExposedAddr, rangeMeta,
    rootCoversAt, preSettleLinear, preSettleField, onSettleLinear,
  };
})();
