// Linear promotion, guarded alias mapping, and bound-container tracking for `addrs.js`.
// Loaded right after `addr_views.js` and before `addrs.js`.
(() => {
  const rt = globalThis.__rt;
  const {
    covers, liftArrayLeaves, rangeMeta, rootCoversAt, recordLinAlias, clearLinAliases, canonicalAddr,
    aliasRangeOf, hasLinAlias, hasAnyAlias, dropLinAliases, markBoundAncestors, bindContainer, materializeElem,
  } = rt._addr_views;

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
      const desc = Array.isArray(baseBuf) ? Object.getOwnPropertyDescriptor(baseBuf, i) : undefined;
      const snap = desc?.get?._snap?.();
      const root = snap !== undefined ? undefined : baseBuf[i];
      const elemBase = (linBase + i * unit) >>> 0;
      if (snap !== undefined) rt.U8.set(snap.raw, elemBase);
      if (root !== null && typeof root === "object") {
        if (bindElem(root, elemBase)) bindOnce(baseBuf, i, root);
      } else if (hasLiveLeaf && Array.isArray(baseBuf)) {
        let cur = root;
        const get = () => { if (cur === undefined) cur = materializeElem(leaves, elemBase, bindElem); return cur; };
        get._peek = () => cur;
        get._snap = () => (cur === undefined && rt.lin_is_live(linBase) ? { raw: rt.U8.slice(elemBase, elemBase + unit), leaves, unit } : undefined);
        Object.defineProperty(baseBuf, i, {
          enumerable: true, configurable: true, get,
          set: (next) => {
            if (next === cur) return;
            if (next === null || typeof next !== "object") { cur = next; return; }
            if (cur === null || typeof cur !== "object") { cur = next; bindElem(cur, elemBase); }
            else if (Array.isArray(cur)) { for (let j = 0; j < cur.length && j < next.length; j++) cur[j] = next[j]; }
            else { for (const k of Object.keys(next)) cur[k] = next[k]; }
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

  // Verifies that a `range.others` entry still points to live, unreplaced enum/field storage.
  const isOtherLive = (entry, rangeBuf) => {
    const of = entry.of;
    if (of === undefined) return true;
    let cur = of.buf;
    for (let d = 0; d < 16 && cur !== null && typeof cur === "object" && cur !== rangeBuf; d++) {
      const h = rt._homes?.get(cur) ?? rt._valid_box(cur);
      if (h === undefined) {
        if (Array.isArray(rangeBuf)) {
          const idx = entry.elemIdx ?? (() => {
            const step = rt._addrs.get(rangeBuf)?.unit ?? rt._blocks.get(rangeBuf)?.es ?? rt._elem_stride?.get(rangeBuf);
            return step > 0 && entry.at >= 0 ? Math.floor(entry.at / step) : -1;
          })();
          if (idx < 0 || rangeBuf[idx] !== cur) return false;
          break;
        }
        if (rangeBuf !== undefined && of.key !== undefined) return false;
        break;
      }
      if (h.buf?.[h.off] !== cur) return false;
      cur = h.buf;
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

  // Removes stale `range.others` entries (refreshing `elemPath` slots across array swaps) and frees unshared linear blocks.
  const pruneStaleOthers = (range) => {
    if (range?.others === undefined || range.others.length === 0) return;
    const rangeBuf = range.buf instanceof WeakRef ? range.buf.deref() : range.buf;
    const staleBases = [];
    for (let i = range.others.length - 1; i >= 0; i--) {
      const ent = range.others[i];
      if (isOtherLive(ent, rangeBuf)) continue;
      const base = ent.allocBase ?? ent.linear;
      if (base !== undefined) staleBases.push(base);
      if (ent.elemPath !== undefined && Array.isArray(rangeBuf)) {
        let obj = rangeBuf[ent.elemIdx];
        for (let k = 0; k < ent.elemPath.length - 1 && obj != null; k++) obj = obj[ent.elemPath[k]];
        if (obj !== null && typeof obj === "object") {
          const key = ent.elemPath[ent.elemPath.length - 1];
          ent.of = { ...ent.of, buf: obj, key };
          ent.p = { ...ent.p, buf: obj, off: key };
          ent.linear = ent.allocBase = ent.linSize = ent.boundObj = undefined;
          continue;
        }
      }
      range.others.splice(i, 1);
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
      const h = validHome(cur) ?? rt._valid_box(cur);
      if (h === undefined || h.buf === null || typeof h.buf !== "object" || h.buf?.[h.off] !== cur) break;
      root = h.buf;
      cur = h.buf;
    }
    if (root === null || typeof root !== "object") return;
    let set = ownedLin.get(root);
    if (set === undefined) ownedLin.set(root, (set = new Set()));
    set.add(lin >>> 0);
  };

  // Walks enclosing `_homes` (both struct fields with `fo` and array/Vec elements without `fo`) and
  // non-`_boxed` `_boxes` heap containers to find the outermost enclosing root buffer & offset.
  const walkEnclosingRoot = (startObj, startAt, startSize, startLeaves, validHome) => {
    let cur = startObj, at = startAt, curSize = startSize;
    let bestObj = startObj, bestAt = startAt, bestSize = startSize, bestLeaves = startLeaves, bestHome;
    let rootBuf, rootElemIdx = 0, rootUnit = startSize;
    for (let d = 0; d < 12 && cur !== null && typeof cur === "object"; d++) {
      const h = validHome(cur);
      if (h !== undefined) {
        if (h.fo !== undefined) {
          if (bestObj === cur && bestHome === undefined) bestHome = h;
          at += h.fo;
          cur = h.buf;
          curSize = h.fs ?? curSize;
          if (h.fs !== undefined && h.fl !== undefined && covers(h.fl, h.fs, at)) {
            bestObj = cur; bestAt = at; bestSize = h.fs; bestLeaves = h.fl; bestHome = undefined;
          } else if (bestLeaves === undefined && h.fs !== undefined) {
            bestObj = cur; bestAt = at; bestSize = h.fs; bestHome = undefined;
          }
          continue;
        }
        if (typeof h.off === "number" && Array.isArray(h.buf)) {
          const es = h.es ?? h.fs ?? curSize ?? rt._elem_stride?.get(h.buf) ?? 0;
          const upHome = validHome(h.buf);
          const upBox = upHome === undefined ? rt._valid_box(h.buf) : undefined;
          if (upHome !== undefined || (upBox !== undefined && !rt._boxed.has(upBox.buf))) {
            const lifted = bestObj === cur ? liftArrayLeaves(bestLeaves, es, h.buf.length) : undefined;
            if (bestObj === cur && lifted === undefined && bestHome === undefined) bestHome = h;
            at += h.off * es;
            cur = h.buf;
            curSize = es > 0 ? h.buf.length * es : curSize;
            if (lifted !== undefined) {
              bestObj = cur; bestAt = at; bestSize = curSize; bestLeaves = lifted; bestHome = undefined;
            }
            continue;
          }
          rootBuf = h.buf;
          rootElemIdx = h.off;
          rootUnit = es > 0 ? es : curSize;
          if (bestObj === cur && bestLeaves === undefined && h.fs !== undefined && h.fl !== undefined
              && covers(h.fl, h.fs, at)) {
            bestSize = h.fs; bestLeaves = h.fl;
          }
          break;
        }
        break;
      }
      const b = rt._valid_box(cur);
      if (b !== undefined && !rt._boxed.has(b.buf) && typeof b.off === "number" && Array.isArray(b.buf)) {
        rootBuf = b.buf;
        rootElemIdx = b.off;
        rootUnit = curSize ?? rt._blocks.get(b.buf)?.es ?? bestSize;
        break;
      }
      break;
    }
    if (rootBuf === undefined) {
      const owner = validHome(cur) ?? rt._valid_box(cur);
      if (owner !== undefined && typeof owner.off === "number" && owner.fo === undefined && Array.isArray(owner.buf)) {
        rootBuf = owner.buf;
        rootElemIdx = owner.off;
        rootUnit = owner.fs ?? curSize ?? bestSize;
      } else {
        rootBuf = rt.box(cur).buf;
        rootElemIdx = 0;
        rootUnit = curSize ?? bestSize;
      }
    }
    const unit = rootUnit ?? bestSize;
    const totalOff = rootElemIdx * (unit ?? 0) + at;
    const hasBest = bestSize !== undefined && bestLeaves !== undefined && covers(bestLeaves, bestSize, bestAt);
    const canPromoteRoot = bestObj === cur && hasBest;
    return {
      rootBuf, totalOff,
      rootSize: canPromoteRoot ? bestSize : unit,
      rootLeaves: canPromoteRoot ? bestLeaves : undefined,
      bestObj: !canPromoteRoot && hasBest ? bestObj : undefined,
      bestAt, bestSize, bestLeaves: !canPromoteRoot && hasBest ? bestLeaves : undefined,
      bestOff: totalOff - bestAt, bestHome,
    };
  };

  const promoteInnerBest = (info, align, ensureRange) => {
    const range = ensureRange(info.rootBuf, info.rootSize, undefined);
    pruneStaleOthers(range);
    if (range.others !== undefined) {
      for (const ent of range.others) {
        const span = ent.linSize ?? ent.size;
        if (ent.linear !== undefined && info.totalOff >= ent.at && info.totalOff < ent.at + span
            && ent.of !== undefined && covers(ent.of.leaves, ent.of.size, info.totalOff - ent.at)) {
          return (ent.linear + (info.totalOff - ent.at)) >>> 0;
        }
      }
    }
    const ebuf = [info.bestObj];
    const { lin, size: lsz } = promoteToLinear(
      ebuf, false, info.bestSize, undefined, info.bestLeaves, Math.max(align, 8), undefined,
    );
    const h = info.bestHome;
    if (h !== undefined) bindContainer(h.buf, h.off, info.bestObj);
    const of = h !== undefined
      ? { buf: h.buf, key: h.off, fo: h.fo, fs: h.fs, fl: h.fl, kind: undefined, size: info.bestSize, leaves: info.bestLeaves, at: 0 }
      : { buf: ebuf, key: undefined, kind: undefined, size: info.bestSize, leaves: info.bestLeaves, at: 0 };
    const ent = {
      at: info.bestOff, size: info.bestSize, p: h ?? { buf: ebuf, off: 0 }, kind: undefined,
      leaves: info.bestLeaves, of, linear: lin, allocBase: lin, linSize: lsz, boundObj: info.bestObj,
    };
    (range.others ??= []).push(ent);
    recordLinAlias(lin, lsz, range.base + info.bestOff, range);
    syncSubBufs(range);
    return (lin + info.bestAt) >>> 0;
  };

  const promoteRootRange = (rootBuf, totalOff, rootSize, rootLeaves, align, ensureRange) => {
    const range = ensureRange(rootBuf, rootSize, rootLeaves);
    if (range.linear !== undefined && rt.lin_is_live(range.linear)) return (range.linear + totalOff) >>> 0;
    const { lin, size } = promoteToLinear(rootBuf, false, rootSize, undefined, rootLeaves, Math.max(align, 8), rt._blocks.get(rootBuf));
    range.linear = lin;
    recordLinAlias(lin, size, range.base, range);
    syncSubBufs(range);
    return (lin + totalOff) >>> 0;
  };

  const freePromotedBuf = (buf) => {
    const range = buf !== null && typeof buf === "object" ? rt._addrs.get(buf) : undefined;
    const bases = [], seen = new Set();
    const add = (lin) => { if (lin !== undefined && !seen.has(lin)) { seen.add(lin); bases.push(lin); } };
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
    return range !== undefined && (range.linear !== undefined
      || (range.subBufs !== undefined && range.subBufs.some((s) => s.linear !== undefined))
      || (range.others !== undefined && range.others.some((e) => e.linear !== undefined || e.allocBase !== undefined)));
  };

  const isExposedRange = (buf) => (rt._addrs.get(buf)?.uses ?? 0) > 0;
  const hasExposedAddr = (buf, validHome) => {
    if (isExposedRange(buf)) return true;
    const selfBox = rt._valid_box(buf);
    if (selfBox !== undefined && isExposedRange(selfBox.buf)) return true;
    let cur = buf;
    for (let d = 0; d < 8 && cur !== null && typeof cur === "object"; d++) {
      const h = validHome(cur);
      if (h === undefined) break;
      const box = rt._valid_box(h.buf);
      if (isExposedRange(h.buf) || (box !== undefined && isExposedRange(box.buf))) return true;
      cur = h.buf;
    }
    return false;
  };

  const preSettleLinear = (buf, align, elemSize, kind, locate, rangeAt, end, validHome, ensureRange) => {
    if (!hasExposedAddr(buf, validHome)) {
      const h = validHome(buf);
      const bOwner = h === undefined ? rt._valid_box(buf) : undefined;
      const hasBoxOwner = bOwner !== undefined && !rt._boxed.has(bOwner.buf) && Array.isArray(bOwner.buf);
      if (h === undefined && !hasBoxOwner) return -1;
      const bytes = Array.isArray(buf) ? buf.length * elemSize : elemSize;
      const arrLeaves = kind !== undefined && Array.isArray(buf) && buf.length > 0 ? [[0, [], kind, buf.length]] : undefined;
      const info = walkEnclosingRoot(buf, 0, bytes, arrLeaves, validHome);
      if (info.rootLeaves !== undefined) {
        return promoteRootRange(info.rootBuf, info.totalOff, info.rootSize, info.rootLeaves, align, ensureRange);
      }
      if (info.bestLeaves !== undefined && info.bestObj !== buf) {
        return promoteInnerBest(info, align, ensureRange);
      }
      if (kind === undefined || !Array.isArray(buf) || rt._dangling_of.has(buf)) return -1;
      const range = ensureRange(info.rootBuf, info.rootSize, undefined);
      let sub = range.subBufs?.find((s) => s.buf === buf);
      if (sub?.linear !== undefined && rt.lin_is_live(sub.linear)) return sub.linear;
      rt.lin_init();
      const lin = rt.lin_alloc_guarded(Math.max(1, bytes), align);
      rt._settle(buf, lin, kind);
      if (sub === undefined) {
        sub = { start: info.totalOff, buf, bytes: Math.max(1, bytes), unit: elemSize, kind, leaves: undefined, linear: lin };
        (range.subBufs ??= []).push(sub);
      } else {
        sub.linear = lin;
      }
      recordLinAlias(lin, Math.max(1, bytes), range.base + info.totalOff, range);
      return lin;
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
      if (p.fo === undefined) return -1;
      const info = walkEnclosingRoot(p.buf, p.fo, p.fs, p.fl, validHome);
      if (info.rootLeaves !== undefined) {
        return promoteRootRange(info.rootBuf, info.totalOff, info.rootSize, info.rootLeaves, align, ensureRange);
      }
      if (info.bestLeaves !== undefined) {
        return promoteInnerBest(info, align, ensureRange);
      }
      const ksz = rt.elem_codec(kind).size;
      const range = ensureRange(info.rootBuf, info.rootSize ?? p.fs, undefined);
      const of = { buf: p.buf, key: p.off, fo: p.fo, fs: p.fs, fl: p.fl, kind, size: ksz, leaves: undefined, at: 0 };
      const lin = rt._move_field(p.buf, p.off, rt.lin_alloc_guarded(ksz, align), kind);
      const ent = { at: info.totalOff, size: ksz, p, kind, leaves: undefined, of, linear: lin, allocBase: lin, linSize: ksz };
      if (p.buf !== null && typeof p.buf === "object") {
        if ("TAG" in p.buf) ent.tag = p.buf.TAG;
        else if ("$" in p.buf) ent.tag = p.buf.$;
      }
      (range.others ??= []).push(ent);
      recordLinAlias(lin, ksz, range.base + info.totalOff, range);
      return lin;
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
    const { lin, size: lsz } = promoteToLinear(buf, range.whole, effUnit, rkind, rleaves, Math.max(align, rleaves !== undefined ? 8 : 1), block);
    range.linear = lin;
    recordLinAlias(lin, lsz, range.base, range);
    syncSubBufs(range);
    return (lin + at) >>> 0;
  };

  const promoteAggregate = (of, align, leaves, validHome, ensureRange) => {
    if (of.key !== undefined) {
      const child = of.buf?.[of.key];
      if (of.fo !== undefined && of.buf !== null && typeof of.buf === "object") {
        const info = walkEnclosingRoot(of.buf, of.fo + of.at, of.fs ?? of.size, of.fl, validHome);
        if (info.rootLeaves !== undefined) return promoteRootRange(info.rootBuf, info.totalOff, info.rootSize, info.rootLeaves, align, ensureRange);
        if (info.bestObj !== undefined) return promoteInnerBest(info, align, ensureRange);
        if (leaves !== undefined && child !== null && typeof child === "object") {
          return promoteInnerBest({
            rootBuf: info.rootBuf, totalOff: info.totalOff, bestObj: child, bestAt: of.at, bestSize: of.size,
            bestLeaves: leaves, bestOff: info.totalOff - of.at, bestHome: { buf: of.buf, off: of.key, fo: of.fo, fs: of.fs, fl: of.fl },
          }, align, ensureRange);
        }
      }
      if (child === null || typeof child !== "object") return -1;
      const info = walkEnclosingRoot(child, of.at, of.size, leaves, validHome);
      return info.rootLeaves !== undefined ? promoteRootRange(info.rootBuf, info.totalOff, info.rootSize, info.rootLeaves, align, ensureRange)
        : info.bestObj !== undefined ? promoteInnerBest(info, align, ensureRange) : -1;
    }
    const buf = of.buf;
    if (!rt._isBuf(buf)) return -1;
    const h = validHome(buf), b = h === undefined ? rt._valid_box(buf) : undefined;
    if (h !== undefined || (b !== undefined && !rt._boxed.has(b.buf))) {
      const info = walkEnclosingRoot(buf, of.at, buf.length * of.size, liftArrayLeaves(leaves, of.size, buf.length), validHome);
      if (info.rootLeaves !== undefined) return promoteRootRange(info.rootBuf, info.totalOff, info.rootSize, info.rootLeaves, align, ensureRange);
      if (info.bestObj !== undefined) return promoteInnerBest(info, align, ensureRange);
    }
    return promoteRootRange(buf, of.at, of.size, leaves, align, ensureRange);
  };

  rt._addr_linear = {
    recordLinAlias, clearLinAliases, canonicalAddr, aliasRangeOf, hasLinAlias, hasAnyAlias, dropLinAliases,
    bindContainer, promoteToLinear, syncSubBufs, pruneStaleOthers, onEnumSwitch, promoteOthers, linFromAddr,
    recordOwnedLin, freePromotedBuf, hasPromotedBuf, hasExposedAddr, rangeMeta,
    rootCoversAt, preSettleLinear, preSettleField, onSettleLinear, promoteAggregate,
  };
})();
