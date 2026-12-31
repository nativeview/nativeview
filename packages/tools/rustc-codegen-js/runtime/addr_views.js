// Aggregate layout matching and live target-shaped views for `from_addr` (`addrs.js`).
// Loaded right after `casts.js` and before `addrs.js`.
(() => {
  const rt = globalThis.__rt;
  const kindKey = (k) => (k === undefined ? "" : typeof k === "string" ? k : JSON.stringify(k));
  const leafKeys = new WeakMap();
  const leavesKey = (leaves) => {
    if (leaves === undefined) return "";
    let k = leafKeys.get(leaves);
    if (k === undefined) {
      k = leaves.map(([s, p, kind, c]) => `${s}:${p.join(".")}:${kindKey(kind)}:${c ?? ""}`).join(";");
      leafKeys.set(leaves, k);
    }
    return k;
  };

  const samePath = (a, b) => a.length === b.length && a.every((k, i) => k === b[i]);
  const sameLeafKind = (a, b) => a === b || (a !== "" && b !== "" && rt._same_kind(a, b));
  const leavesMatch = (a, b) =>
    a === b || (a.length === b.length && a.every(([s0, p0, k0, c0], i) => {
      const [s1, p1, k1, c1] = b[i];
      return s0 === s1 && c0 === c1 && samePath(p0, p1) && sameLeafKind(k0, k1);
    }));

  // The leaves of one element of an array, if the array's leaves describe more than a flat run of scalars.
  const elementLeaves = (leaves, elem) => {
    if (leaves.length === 1 && leaves[0][1].length === 0 && leaves[0][2] !== "" && leaves[0][3] !== undefined) {
      return undefined;
    }
    const inner = [];
    for (const [start, path, kind, count] of leaves) {
      if (start >= elem) break;
      inner.push([start, typeof path[0] === "number" ? path.slice(1) : path, kind, count]);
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
    const first = elementLeaves(leaves, elem);
    if (first === undefined || (first[0][1].length === 0 && first[0][2] !== "" && first[0][3] === undefined)) {
      return undefined;
    }
    const per = first.length;
    if (leaves.length !== per * len) return undefined;
    for (let i = 0; i < len; i++) {
      for (let j = 0; j < per; j++) {
        const [s, path, k, c] = leaves[i * per + j];
        const [fs, fpath, fk, fc] = first[j];
        if (s !== i * elem + fs || path[0] !== i || c !== fc || !sameLeafKind(k, fk) || !samePath(path.slice(1), fpath)) {
          return undefined;
        }
      }
    }
    return { size: elem, kind: undefined, leaves: first };
  };

  // Whether `obj` already has the top-level JS shape described by `targetLeaves` (fallback `container_of`).
  const leavesMatchObject = (obj, targetLeaves) => {
    if (obj === null || typeof obj !== "object" || targetLeaves.length === 0) return false;
    const firstKey = targetLeaves[0][1][0];
    if (firstKey === undefined) return false;
    if (typeof firstKey === "number") return Array.isArray(obj);
    if (Array.isArray(obj)) return false;
    for (const [, path] of targetLeaves) {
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
    if (k === "str") return 4;
    if (typeof k === "string") return es;
    return es >= 8 ? 8 : es >= 4 ? 4 : es >= 2 ? 2 : 1;
  };

  // Detects uniform element stride across an array `groups` map (`0..=maxIdx`) so sub-array views can
  // register `_strided_of` and preserve `sub_ref.as_ptr()` / `&raw const sub_ref[i]` addresses.
  const uniformArrayStride = (groups, maxIdx, nodeSize) => {
    if (maxIdx < 0 || groups.size !== maxIdx + 1) return undefined;
    const g0 = groups.get(0);
    if (g0 === undefined || g0.length === 0) return undefined;
    const start0 = g0[0][0];
    if (maxIdx === 0) {
      if (nodeSize !== undefined && nodeSize > 0) return { start: start0, step: nodeSize };
      let end = start0;
      let align = 1;
      for (const [s, , k, c] of g0) {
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
    const g1 = groups.get(1);
    if (g1 === undefined || g1.length !== g0.length) return undefined;
    const step = g1[0][0] - start0;
    if (step <= 0) return undefined;
    for (let i = 1; i <= maxIdx; i++) {
      const gi = groups.get(i);
      if (gi === undefined || gi.length !== g0.length) return undefined;
      for (let j = 0; j < g0.length; j++) {
        const [s0, p0, k0, c0] = g0[j];
        const [si, pi, ki, ci] = gi[j];
        if (si !== s0 + i * step || ci !== c0 || !sameLeafKind(k0, ki) || !samePath(p0, pi)) return undefined;
      }
    }
    return { start: start0, step };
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
    for (const [relStart, path, leafKind, count] of entries) {
      const key = path[0];
      if (isArray && key > maxIdx) maxIdx = key;
      let list = groups.get(key);
      if (list === undefined) groups.set(key, (list = []));
      list.push([relStart, path.slice(1), leafKind, count]);
    }
    const view = isArray ? new Array(maxIdx + 1) : {};
    const arrayMeta = isArray ? uniformArrayStride(groups, maxIdx, nodeSize) : undefined;
    if (arrayMeta !== undefined) {
      rt._strided_of.set(view, stridedMeta(of, baseAt + arrayMeta.start, arrayMeta.step));
    }
    for (const [key, group] of groups) {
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

  // Intercepts whole-field assignments (`o.inner = ...`, `w.a = [...]`, `big.s = ...`) on promoted
  // containers so writes flow into the bound child's linear backing without detaching it.
  const bindContainer = (parent, prop, child) => {
    if (parent === null || typeof parent !== "object" || child === null || typeof child !== "object") return;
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

  // Promotes an object-model buffer or aggregate into linear memory, returning `{ lin, size }` and
  // binding intermediate nested struct/array properties so subsequent whole-field writes stay live.
  const promoteToLinear = (buf, isWhole, unit, kind, leaves, align, block) => {
    if (leaves === undefined) {
      const lin = rt.to_linear({ buf, off: 0 }, align, kind ?? "u8");
      const size = block?.bytes ?? (Array.isArray(buf) ? buf.length * unit : unit);
      return { lin, size: Math.max(1, size) };
    }
    rt.lin_init();
    const baseBuf = isWhole ? rt.box(buf).buf : buf;
    const count = Array.isArray(baseBuf) ? baseBuf.length : 1;
    const size = Math.max(1, count * unit);
    const linBase = rt.lin_alloc(size, align);
    const bound = new Map();
    const bindOnce = (parent, prop, child) => {
      if (parent === null || typeof parent !== "object" || child === null || typeof child !== "object") return;
      let keys = bound.get(parent);
      if (keys === undefined) bound.set(parent, (keys = new Set()));
      if (keys.has(prop)) return;
      keys.add(prop);
      bindContainer(parent, prop, child);
    };
    for (let i = 0; i < count; i++) {
      const root = baseBuf[i];
      if (root === null || typeof root !== "object") continue;
      for (const [start, path, lkind, cnt] of leaves) {
        if (lkind === "" || lkind === "#") continue;
        bindOnce(baseBuf, i, root);
        const elemSize = rt.elem_codec(lkind).size;
        let obj = root;
        for (let j = 0; j + 1 < path.length && obj != null; j++) {
          const prop = path[j];
          const next = obj[prop];
          bindOnce(obj, prop, next);
          obj = next;
        }
        if (obj === null || typeof obj !== "object") continue;
        const leafAddr = (linBase + i * unit + start) >>> 0;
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
    }
    if (block !== undefined) block.linear = linBase;
    return { lin: linBase, size };
  };

  rt._addr_views = {
    leavesMatch, elementLeaves, arrayElementLayout, leavesMatchObject, resolveFrom,
    leafCovers, bindContainer, promoteToLinear,
  };
})();
