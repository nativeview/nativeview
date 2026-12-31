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
  const canonicalAddr = (lin) => {
    if (lin < 4096 || lin >= rt._ADDR_BASE || linAliases.length === 0) return lin;
    const idx = aliasIndex(lin);
    if (idx < linAliases.length && linAliases[idx].lin === lin) return linAliases[idx].synth;
    const prev = idx > 0 ? linAliases[idx - 1] : undefined;
    if (prev !== undefined && (lin < prev.end || (lin === prev.end && !rt.lin_is_live(lin)))) {
      return (prev.synth + (lin - prev.lin)) >>> 0;
    }
    return lin;
  };
  const hasLinAlias = (lin) => linAliases.length > 0 && canonicalAddr(lin) !== lin;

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
  // uninitialized slots (e.g. `Vec<S>` written via raw linear pointer + `set_len`), then binds it.
  const materializeElem = (leaves, elemBase, bindElem) => {
    const firstKey = leaves.find(([, p, k]) => k !== "" && k !== "#" && p.length > 0)?.[1][0];
    const root = typeof firstKey === "number" ? [] : {};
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

  // Resolves or promotes the best covering `range.others` entry for `at`, preferring covering
  // aggregates over scalars and never re-promoting an already-allocated opaque entry.
  const promoteOthers = (range, at, align) => {
    if (range.others === undefined) return undefined;
    for (const entry of range.others) {
      if (entry.linear !== undefined && at >= entry.at && at < entry.at + entry.size
          && entry.of !== undefined && covers(entry.of.leaves, entry.of.size, at - entry.at)) {
        return (entry.linear + (at - entry.at)) >>> 0;
      }
    }
    let chosen, chosenCov = false, fallbackLin;
    for (const entry of range.others) {
      if (entry.of === undefined || at < entry.at || at >= entry.at + entry.size) continue;
      if (!covers(entry.of.leaves, entry.of.size, at - entry.at)) {
        if (entry.linear !== undefined && fallbackLin === undefined) fallbackLin = (entry.linear + (at - entry.at)) >>> 0;
        continue;
      }
      const isAgg = entry.of.leaves !== undefined;
      if (!chosenCov || (isAgg && (chosen.of.leaves === undefined || entry.size > chosen.size))) {
        chosen = entry;
        chosenCov = true;
      }
    }
    if (chosen === undefined) return fallbackLin;
    const of = chosen.of;
    if (of.key !== undefined && of.leaves === undefined) {
      const existing = rt.lin_addr({ buf: of.buf, off: of.key });
      if (existing >= 0) {
        chosen.linear = chosen.allocBase = existing;
      } else {
        rt.lin_init();
        const k = of.kind ?? "u8";
        const ksz = Math.max(1, rt.elem_codec(k).size);
        const lin = rt._move_field(of.buf, of.key, rt.lin_alloc_guarded(ksz, align), k);
        chosen.linear = chosen.allocBase = lin;
        recordLinAlias(lin, ksz, range.base + chosen.at, range);
      }
    } else {
      const ebuf = of.key !== undefined ? rt.box(of.buf[of.key]).buf : of.buf;
      const eblk = of.key === undefined ? rt._blocks.get(of.buf) : undefined;
      const { lin, size: lsz } = promoteToLinear(
        ebuf, false, of.size, of.kind, of.leaves, Math.max(align, of.leaves !== undefined ? 8 : 1), eblk,
      );
      if (of.key !== undefined) bindContainer(of.buf, of.key, of.buf[of.key]);
      chosen.allocBase = lin;
      chosen.linear = (lin + (of.key === undefined ? of.at : 0)) >>> 0;
      recordLinAlias(chosen.linear, chosen.size ?? lsz, range.base + chosen.at, range);
      syncSubBufs(range);
    }
    return (chosen.linear + (at - chosen.at)) >>> 0;
  };

  // Collects all distinct linear allocation bases BEFORE calling `lin_dealloc`, so `vacate(range)`
  // clearing `range.subBufs`/`range.others` cannot hide remaining bases (P2-1, P2-2).
  const freePromotedRange = (range) => {
    if (range === undefined) return;
    const bases = [];
    const seen = new Set();
    const add = (lin) => {
      if (lin !== undefined && !seen.has(lin)) { seen.add(lin); bases.push(lin); }
    };
    add(range.linear);
    if (range.subBufs !== undefined) for (const sub of range.subBufs) add(sub.linear);
    if (range.others !== undefined) for (const ent of range.others) add(ent.allocBase ?? ent.linear);
    for (const lin of bases) if (rt.lin_is_live(lin)) rt.lin_dealloc(lin, 1, 1);
  };

  const hasExposedAddr = (buf, validHome) => {
    if (rt._addrs.has(buf)) return true;
    let cur = buf;
    for (let d = 0; d < 8 && cur !== null && typeof cur === "object"; d++) {
      const h = validHome(cur);
      if (h === undefined) break;
      const box = rt._boxes.get(h.buf);
      if (rt._addrs.has(h.buf) || (box !== undefined && rt._addrs.has(box.buf))) return true;
      cur = h.buf;
    }
    return false;
  };

  const onSettleLinear = (buf, lin, bytes, locate, rangeAt, end) => {
    const synth = locate({ buf, off: 0 }, 1, false);
    if (synth < rt._ADDR_BASE || synth >= end) return;
    const range = rangeAt(synth) ?? rt._addrs.get(buf);
    if (range === undefined) return;
    const rangeBuf = range.buf instanceof WeakRef ? range.buf.deref() : range.buf;
    if (rangeBuf === buf) range.linear = lin;
    else if (range.subBufs !== undefined) {
      for (const sub of range.subBufs) if (sub.buf === buf) sub.linear = lin;
    }
    recordLinAlias(lin, Math.max(1, bytes), synth, range);
  };

  rt._addr_linear = {
    recordLinAlias, clearLinAliases, canonicalAddr, hasLinAlias, dropLinAliases,
    bindContainer, promoteToLinear, syncSubBufs, promoteOthers, freePromotedRange,
    hasExposedAddr, onSettleLinear,
  };
})();
