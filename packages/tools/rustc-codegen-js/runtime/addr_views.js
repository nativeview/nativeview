// Aggregate layout matching and live target-shaped views for `from_addr` (`addrs.js`).
// Loaded right after `casts.js` and before `addrs.js`.
(() => {
  const rt = globalThis.__rt;
  const kindKey = (k) => (k === undefined ? "" : typeof k === "string" ? k : JSON.stringify(k));
  const leafKeys = new WeakMap();
  const isStrideMarker = (e) => e[2] === "" && e[3] === 0 && e[4] > 0;
  const leavesKey = (leaves) => {
    if (leaves === undefined) return "";
    let k = leafKeys.get(leaves);
    if (k === undefined) {
      k = leaves.map(([s, p, kind, c, st]) => `${s}:${p.join(".")}:${kindKey(kind)}:${c ?? ""}:${st ?? ""}`).join(";");
      leafKeys.set(leaves, k);
    }
    return k;
  };

  const samePath = (a, b) => a.length === b.length && a.every((k, i) => k === b[i]);
  const sameLeafKind = (a, b) => a === b || (a !== "" && b !== "" && rt._same_kind(a, b));
  const leavesMatch = (a, b) =>
    a === b || (a.length === b.length && a.every(([s0, p0, k0, c0, st0], i) => {
      const [s1, p1, k1, c1, st1] = b[i];
      return s0 === s1 && c0 === c1 && st0 === st1 && samePath(p0, p1) && sameLeafKind(k0, k1);
    }));

  // The leaves of one element of an array, if the array's leaves describe more than a flat run of scalars.
  const elementLeaves = (leaves, elem) => {
    if (leaves.length === 1 && leaves[0][1].length === 0 && leaves[0][2] !== "" && leaves[0][3] !== undefined) {
      return undefined;
    }
    const inner = [];
    for (const leaf of leaves) {
      const [start, path, kind, count, stride] = leaf;
      if (start >= elem) break;
      const sub = typeof path[0] === "number" ? path.slice(1) : path;
      if (sub.length === 0 && kind === "" && count === 0) continue;
      inner.push(stride === undefined ? [start, sub, kind, count] : [start, sub, kind, count, stride]);
    }
    return inner.length === 0 ? undefined : inner;
  };

  // If `leaves` describes a homogeneous array of `len` elements inside a boxed JS array, returns its element layout.
  const arrayElementLayout = (leaves, size, len) => {
    if (leaves === undefined || len <= 0 || size % len !== 0) return undefined;
    const elem = size / len;
    if (leaves.length === 1 && leaves[0][1].length === 0 && leaves[0][2] !== "" && leaves[0][3] === len) {
      return { size: elem, kind: leaves[0][2], leaves: undefined };
    }
    const cleaned = leaves.filter((e) => !(e[1].length === 1 && typeof e[1][0] === "number" && e[2] === "" && e[3] === 0));
    const first = elementLeaves(cleaned, elem);
    if (first === undefined || (first[0][1].length === 0 && first[0][2] !== "" && first[0][3] === undefined)) {
      return undefined;
    }
    const per = first.length;
    if (cleaned.length !== per * len) return undefined;
    for (let i = 0; i < len; i++) {
      for (let j = 0; j < per; j++) {
        const [s, path, k, c, st] = cleaned[i * per + j];
        const [fs, fpath, fk, fc, fst] = first[j];
        if (s !== i * elem + fs || path[0] !== i || c !== fc || st !== fst
            || !sameLeafKind(k, fk) || !samePath(path.slice(1), fpath)) {
          return undefined;
        }
      }
    }
    return { size: elem, kind: undefined, leaves: first };
  };

  // Whether `obj` already has the top-level JS shape described by `targetLeaves` (fallback `container_of`).
  const leavesMatchObject = (obj, targetLeaves) => {
    if (obj === null || typeof obj !== "object" || targetLeaves.length === 0) return false;
    const real = targetLeaves.find((e) => !isStrideMarker(e));
    const firstKey = real?.[1][0];
    if (firstKey === undefined) return false;
    if (typeof firstKey === "number") return Array.isArray(obj);
    if (Array.isArray(obj)) return false;
    for (const e of targetLeaves) {
      if (isStrideMarker(e)) continue;
      const path = e[1];
      if (path.length > 0 && !(path[0] in obj)) return false;
    }
    return true;
  };

  // Exact in-place match only at element boundary (`prefix.length === 0`), so interior fields and sub-objects
  // route through `aggregateView` and keep valid numeric indexing for `.add(1)` and re-expose.
  const exactAggregateAt = (of, size, dstLeaves) => {
    if (of.leaves === undefined || dstLeaves.length === 0) return undefined;
    const unit = of.size, n = Math.floor(of.at / unit), rel = of.at - n * unit;
    if ((of.key !== undefined && n !== 0) || rel !== 0 || unit !== size) return undefined;
    if (!leavesMatch(of.leaves, dstLeaves)) return undefined;
    return { buf: of.buf, off: of.key ?? n };
  };

  // Fallback for untyped JS callers (`from_addr(addr, size)` without target leaves).
  const fallbackAggregateAt = (of, size) => {
    const unit = of.size, n = Math.floor(of.at / unit), rel = of.at - n * unit;
    const width = ([, , kind, count]) => (kind === "" ? 1 : kind === "#" ? unit : rt.elem_codec(kind).size) * (count ?? 1);
    const hit = of.leaves.filter((leaf) => leaf[0] < rel + size && leaf[0] + width(leaf) > rel);
    if (hit.length === 0) return undefined;
    let prefix = hit[0][1].slice();
    for (const leaf of hit) {
      let i = 0;
      while (i < prefix.length && i < leaf[1].length && prefix[i] === leaf[1][i]) i++;
      prefix = prefix.slice(0, i);
    }
    let slot = { buf: of.buf, off: of.key ?? n };
    for (const name of prefix) {
      const obj = slot.buf?.[slot.off];
      if (obj === undefined) return undefined;
      slot = { buf: obj, off: name };
    }
    return slot;
  };

  const leafAlign = (k, es) => {
    if (k === "" || k === "#") return 1;
    const head = typeof k === "string" ? k : k[0];
    if (head === "str" || head === "dyn" || head[0] === "[") return 4;
    if (typeof k === "string") return es;
    return es >= 8 ? 8 : es >= 4 ? 4 : es >= 2 ? 2 : 1;
  };

  // Detects uniform element stride across an array `groups` map (`0..=maxIdx`) so sub-array views can
  // register `_strided_of` and preserve `sub_ref.as_ptr()` / `&raw const sub_ref[i]` addresses.
  const uniformArrayStride = (groups, maxIdx, nodeSize) => {
    if (maxIdx < 0 || groups.size !== maxIdx + 1) return undefined;
    const g0 = groups.get(0);
    if (g0 === undefined || g0.length === 0) return undefined;
    if (maxIdx === 0) {
      const marker = g0.find((e) => e[1].length === 0 && isStrideMarker(e));
      if (marker !== undefined) return { start: marker[0], step: marker[4] };
      const start0 = g0[0][0];
      if (nodeSize !== undefined && nodeSize > 0) return { start: start0, step: nodeSize };
      let end = start0;
      let align = 1;
      for (const [s, , k, c] of g0) {
        if (k === "" && c === 0) continue;
        const es = k === "" ? 1 : rt.elem_codec(k).size;
        const w = es * (c ?? 1);
        if (s + w > end) end = s + w;
        const a = leafAlign(k, es);
        if (a > align) align = a;
      }
      if (end <= start0) return undefined;
      const raw = end - start0;
      const rem = raw % align;
      return { start: start0, step: rem === 0 ? raw : raw + (align - rem) };
    }
    const start0 = g0[0][0];
    const g1 = groups.get(1);
    if (g1 === undefined || g1.length !== g0.length) return undefined;
    const step = g1[0][0] - start0;
    if (step <= 0) return undefined;
    for (let i = 1; i <= maxIdx; i++) {
      const gi = groups.get(i);
      if (gi === undefined || gi.length !== g0.length) return undefined;
      for (let j = 0; j < g0.length; j++) {
        const [s0, p0, k0, c0, st0] = g0[j];
        const [si, pi, ki, ci, sti] = gi[j];
        if (si !== s0 + i * step || ci !== c0 || st0 !== sti || !sameLeafKind(k0, ki) || !samePath(p0, pi)) {
          return undefined;
        }
      }
    }
    return { start: start0, step };
  };

  // Resolves the element byte stride of an embedded array field (`path[0] === key`) from parent leaves.
  const arrayFieldStride = (leaves, key, len) => {
    if (leaves === undefined || len <= 0) return undefined;
    const groups = new Map();
    let maxIdx = -1;
    for (const leaf of leaves) {
      const [s, p, k, c, st] = leaf;
      if (p[0] !== key) continue;
      if (p.length === 1 && k !== "" && c === len) return rt.elem_codec(k).size;
      if (p.length < 2 || typeof p[1] !== "number") continue;
      const idx = p[1];
      if (idx > maxIdx) maxIdx = idx;
      let list = groups.get(idx);
      if (list === undefined) groups.set(idx, (list = []));
      list.push(st === undefined ? [s, p.slice(2), k, c] : [s, p.slice(2), k, c, st]);
    }
    return maxIdx + 1 === len ? uniformArrayStride(groups, maxIdx, undefined)?.step : undefined;
  };

  // Follows heap-block `_retype` mutations when a caller (or `-Copt-level=3` CSE) holds an
  // `aggregateView` across a fresh-block retype.
  const liveOf = (of, at) => {
    if (of.key !== undefined) return { ...of, at };
    const blk = rt._blocks.get(of.buf);
    if (blk !== undefined && !blk.fresh && blk.es > 0
        && (blk.es !== of.size || blk.kind !== of.kind || blk.leaves !== of.leaves)) {
      const kind = blk.kind ?? (blk.es === 1 && blk.leaves === undefined ? "u8" : undefined);
      return { ...of, size: blk.es, kind, leaves: blk.leaves, at };
    }
    return { ...of, at };
  };

  // Live `_strided_of` metadata so `_home`, `_below`, and `_place` stay coherent across `_retype`
  // and preserve enclosing field offsets (`fo`/`fs`/`fl`) for `fieldPlace` / `locate`.
  const stridedMeta = (of, base, step) => ({
    buf: of.buf,
    key: of.key,
    fo: of.fo,
    fs: of.fs,
    fl: of.fl,
    base,
    step,
    get unit() { return liveOf(of, 0).size; },
    get kind() { return liveOf(of, 0).kind; },
    get leaves() { return liveOf(of, 0).leaves; },
  });

  // Builds a live target-shaped struct, tuple, or array view backed by `of` at `baseAt`.
  // `nodeOff` is this node's byte offset within the root element so child `_boxes` store exact
  // relative `fo` offsets without double-counting ancestors.
  const buildNode = (of, baseAt, entries, nodeSize, nodeOff = 0) => {
    if (entries.length === 1 && entries[0][1].length === 0 && entries[0][2] !== "" && entries[0][3] !== undefined) {
      const [relStart, , leafKind, count] = entries[0];
      const elemSize = rt.elem_codec(leafKind).size;
      const view = new Array(count);
      for (let i = 0; i < count; i++) {
        const byteAt = baseAt + relStart + i * elemSize;
        Object.defineProperty(view, i, {
          enumerable: true,
          configurable: true,
          get: () => {
            const s = rt._typed_slot(liveOf(of, byteAt), leafKind);
            return s.buf[s.off];
          },
          set: (v) => {
            const s = rt._typed_slot(liveOf(of, byteAt), leafKind);
            s.buf[s.off] = v;
          },
        });
      }
      rt._struct_views.add(view);
      rt._strided_of.set(view, stridedMeta(of, baseAt + relStart, elemSize));
      return view;
    }
    const isArray = typeof entries[0][1][0] === "number";
    const groups = new Map();
    let maxIdx = -1;
    for (const [relStart, path, leafKind, count, stride] of entries) {
      const key = path[0];
      if (isArray && key > maxIdx) maxIdx = key;
      let list = groups.get(key);
      if (list === undefined) groups.set(key, (list = []));
      list.push(stride === undefined ? [relStart, path.slice(1), leafKind, count] : [relStart, path.slice(1), leafKind, count, stride]);
    }
    const view = isArray ? new Array(maxIdx + 1) : {};
    const arrayMeta = isArray ? uniformArrayStride(groups, maxIdx, nodeSize) : undefined;
    if (arrayMeta !== undefined) {
      rt._strided_of.set(view, stridedMeta(of, baseAt + arrayMeta.start, arrayMeta.step));
    }
    for (const [key, rawGroup] of groups) {
      const group = rawGroup.filter((e) => !(e[1].length === 0 && isStrideMarker(e)));
      if (group.length === 0) continue;
      if (group.length === 1 && group[0][1].length === 0 && (group[0][3] === undefined || group[0][2] === "")) {
        const [relStart, , leafKind] = group[0];
        const byteAt = baseAt + relStart;
        Object.defineProperty(view, key, {
          enumerable: true,
          configurable: true,
          get: () => {
            const cur = liveOf(of, byteAt);
            if (leafKind === "") {
              const f = rt._value_at(cur, byteAt);
              return f?.buf?.[f.off];
            }
            const s = rt._typed_slot(cur, leafKind);
            return s.buf[s.off];
          },
          set: (v) => {
            const cur = liveOf(of, byteAt);
            if (leafKind === "") {
              const f = rt._value_at(cur, byteAt, true);
              if (f !== undefined) f.buf[f.off] = v;
              return;
            }
            const s = rt._typed_slot(cur, leafKind);
            s.buf[s.off] = v;
          },
        });
      } else {
        const childSize = arrayMeta?.step;
        const childOff = arrayMeta !== undefined
          ? arrayMeta.start + key * arrayMeta.step
          : group.reduce((m, e) => (e[0] < m ? e[0] : m), group[0][0]);
        const child = buildNode(of, baseAt, group, childSize, childOff);
        if (arrayMeta !== undefined) {
          rt._boxes.set(child, { buf: view, off: key });
        } else {
          rt._boxes.set(child, { buf: view, off: key, fo: childOff - nodeOff });
        }
        Object.defineProperty(view, key, {
          enumerable: true,
          configurable: true,
          get: () => child,
          set: (v) => { rt.overwrite(child, v); },
        });
      }
    }
    rt._struct_views.add(view);
    return view;
  };

  const aggregateView = (of, size, dstLeaves) => {
    const baseAt = of.at;
    const isSingleOpaque = dstLeaves.length === 1 && dstLeaves[0][1].length === 0 && dstLeaves[0][2] === "";
    const key = `addrv:${of.key ?? ""}:${baseAt}:${size}:${leavesKey(dstLeaves)}`;
    const views = rt._known(of.buf, key, () => {
      const total = () => (of.key === undefined ? of.buf.length : 1) * liveOf(of, 0).size;
      if (isSingleOpaque) {
        const rel = dstLeaves[0][0];
        const made = rt._indexed(
          () => Math.max(0, Math.floor((total() - baseAt) / size)),
          (i) => {
            const byteAt = baseAt + i * size + rel;
            const f = rt._value_at(liveOf(of, byteAt), byteAt);
            return f?.buf?.[f.off];
          },
          (i, v) => {
            const byteAt = baseAt + i * size + rel;
            const f = rt._value_at(liveOf(of, byteAt), byteAt, true);
            if (f !== undefined) f.buf[f.off] = v;
          },
          [],
        );
        rt._strided_of.set(made, stridedMeta(of, baseAt, size));
        return made;
      }
      const shown = new Map();
      const at = (i) => {
        let view = shown.get(i);
        if (view === undefined) {
          view = buildNode(of, baseAt + i * size, dstLeaves, size, 0);
          shown.set(i, view);
          rt._boxes.set(view, { buf: views, off: i });
        }
        return view;
      };
      const made = rt._indexed(
        () => Math.max(0, Math.floor((total() - baseAt) / size)),
        (i) => at(i),
        (i, v) => { rt.overwrite(at(i), v); },
        [],
      );
      rt._strided_of.set(made, stridedMeta(of, baseAt, size));
      return made;
    });
    return { buf: views, off: 0 };
  };

  const resolveFrom = (of, size, kind, targetLeaves) => {
    const at = of.at;
    if (kind !== undefined) {
      const same = of.key === undefined && of.leaves === undefined && size === of.size
        && (of.kind === undefined || rt._same_kind(of.kind, kind));
      if (same && size > 0 && at % size === 0) return { buf: of.buf, off: at / size };
      return rt._typed_slot(of, kind);
    }
    if (targetLeaves !== undefined) {
      const direct = exactAggregateAt(of, size, targetLeaves);
      if (direct !== undefined) return direct;
      if (of.leaves !== undefined || of.kind !== undefined) return aggregateView(of, size, targetLeaves);
    }
    if (of.key === undefined && size === of.size && size > 0 && at % size === 0
        && (of.kind === undefined || targetLeaves === undefined)) {
      return { buf: of.buf, off: at / size };
    }
    if (of.leaves !== undefined && targetLeaves === undefined) {
      return fallbackAggregateAt(of, size) ?? { buf: of.buf, off: of.key ?? ((at / (size > 0 ? size : 1)) | 0) };
    }
    if (of.key === undefined && size > 0 && at % size === 0) return { buf: of.buf, off: at / size };
    return rt._typed_slot(of, "u8");
  };

  const leafCovers = (leaves, unit, at) => {
    if (leaves === undefined || unit <= 0) return false;
    const off = at % unit;
    for (const [start, , lkind, cnt] of leaves) {
      if (lkind === "" || lkind === "#") continue;
      const span = rt.elem_codec(lkind).size * (cnt ?? 1);
      if (off >= start && off < start + span) return true;
    }
    return false;
  };
  const covers = (leaves, unit, relAt) => leaves === undefined || leafCovers(leaves, unit, relAt);

  // Full typed-layout check for `unscale` (supports direct & prefix-descended `_fit` matches and `leaves::bytes` opaque holes).
  const leavesCompatible = (ofLeaves, ofSize, dstLeaves, dstSize, here, found) => {
    const prefix = [];
    if (found !== here && rt._peek(here.buf, here.off) !== rt._peek(found.buf, found.off)) {
      const target = rt._peek(found.buf, found.off);
      let cur = rt._peek(here.buf, here.off);
      for (const seg of (ofLeaves[0]?.[1] ?? [])) {
        if (cur === target) break;
        if (cur === found.buf) { prefix.push(found.off); break; }
        prefix.push(seg);
        cur = cur?.[seg];
      }
    }
    if (prefix.length === 0 && ofSize !== dstSize) return false;
    if (prefix.length === 0 && ofSize === dstSize && leavesMatch(ofLeaves, dstLeaves)) return true;
    const matchPrefix = (path) => path.length >= prefix.length && prefix.every((k, i) => path[i] === k);
    if (ofLeaves.some(([, , k]) => k === "")) {
      const opaque = ofLeaves.filter(([, , k]) => k === "");
      const live = ofLeaves.filter(([s, p, k]) => k !== "" && s < dstSize && matchPrefix(p));
      if (live.length === 0) return false;
      const span = (k, c, st) => (k === "" ? (c ?? 1) : (k === "#" ? (st ?? 1) : rt.elem_codec(k).size) * (c ?? 1));
      const isNonPlain = (k) => k === "" || rt._is_pointer_kind(k);
      const hits = ([ds, , dk, dc, dst]) => { const de = ds + span(dk, dc, dst); return opaque.some(([os, , , oc]) => ds < os + (oc ?? 1) && de > os); };
      // Reject ANY plain destination leaf overlapping an opaque hole (`P0-11`), and reject non-plain overlap on flat size mismatch.
      if (dstLeaves.some((l) => hits(l) && ((prefix.length === 0 && ofSize !== dstSize) || !isNonPlain(l[2])))) return false;
      // Every plain leaf in `live` must match an identical leaf in `dstLeaves`, and every non-opaque plain leaf in `dstLeaves` must match `live`.
      const matchesOne = (list, [s, sub, k, c, st]) => list.some(([ds, dp, dk, dc, dst]) => ds === s && dc === c && dst === st && samePath(dp, sub) && sameLeafKind(dk, k));
      if (!live.every(([s, p, k, c, st]) => matchesOne(dstLeaves, [s, p.slice(prefix.length), k, c, st]))) return false;
      const liveSub = live.map(([s, p, k, c, st]) => [s, p.slice(prefix.length), k, c, st]);
      return dstLeaves.every((l) => hits(l) || isNonPlain(l[2]) || matchesOne(liveSub, l));
    }
    const sub = ofLeaves
      .filter(([s, p]) => s < dstSize && matchPrefix(p))
      .map(([s, p, k, c, st]) => (st === undefined ? [s, p.slice(prefix.length), k, c] : [s, p.slice(prefix.length), k, c, st]));
    return leavesMatch(sub, dstLeaves);
  };

  rt._addr_views = {
    leavesMatch, leavesCompatible, elementLeaves, arrayElementLayout, leavesMatchObject, resolveFrom,
    aggregateView, leafCovers, covers, arrayFieldStride,
  };
})();
