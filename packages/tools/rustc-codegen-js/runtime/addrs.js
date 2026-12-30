// Addresses of object-model pointers: a range per buffer, expose, and the way back.
// Loaded after `casts.js`, whose layout helpers `from_addr` uses to find a byte of an aggregate.

// addr(p, size): the address of a pointer to something of `size` bytes, which is all that is asked of most
// of them (`ptr.addr()`, `is_null`, a comparison). Whatever `p` points into has a range of addresses of its
// own (`_addrs`) from the first time on, as large as it is, and an element at `off` is at `base + off *
// size`. A recast is at a byte of the values under it, and a number is an address already.
//
// expose(p, size): `p as usize`, which is the same number, and `from_addr` brings the pointer back. So
// nothing may happen to what it points into until that is freed, even if the number is all that is left of it.
//
// The range is given back when the memory is freed, or when the garbage collector takes the object. The bytes
// of a string are never freed, so an address does not keep those: they are there until the call from
// JavaScript returns, and longer if somebody else has them.
//
// The four properties this scheme exists for: a base is never zero, so
// `is_null()` is false for every real pointer and true only for `null()`; a
// base is at least 4096, so `NonNull::dangling()` (an alignment, always
// smaller) never collides with one; an address is a multiple of the element
// size, so alignment predicates answer correctly; and the low bits are
// therefore determined by the element size, which is what `fmt::Arguments`
// tests when it looks at `bits & 1`.
globalThis.__rt._ADDR_BASE = 0x40000000;
globalThis.__rt._addrs = new WeakMap();
globalThis.__rt._exposed = new Map();
(() => {
  const rt = globalThis.__rt;
  const { _ADDR_BASE, _addrs, _exposed } = rt;
  const END = 0x80000000, SMALLEST = 256;
  let space;
  const leafIds = new WeakMap();
  let nextLeafId = 0;
  const idOf = (x) => {
    if (x === undefined) return "";
    let id = leafIds.get(x);
    if (id === undefined) leafIds.set(x, (id = nextLeafId++));
    return id;
  };

  // A range is `{ base, size, uses, buf, whole, others, fieldOffs, unit, kind, leaves }`. As long as it has
  // `uses`, which is how often it was exposed, it is in `_exposed` under its base, and `buf` is what is there.
  // `others` holds exposed sub-regions (interior fields, window slots, views) with their offset and layout.
  // `unit`, `kind` and `leaves` describe one element of `buf` so `from_addr` can find any byte or aggregate.
  const hide = (range) => {
    _exposed.delete(range.base);
    range.uses = 0;
    range.buf = range.others = range.unit = range.kind = range.leaves = undefined;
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

  // The range for `buf`, whose elements are `size` bytes each. It is a power of two in size and starts at a
  // multiple of that, which is how `rangeAt` finds it, and the address behind the last byte is in it.
  const rangeFor = (buf, size) => {
    const block = rt._blocks.get(buf);
    const bytes = block?.bytes ?? buf.byteLength ?? (Array.isArray(buf) ? buf.length * size : size);
    const room = 2 ** (32 - Math.clz32(Math.max(bytes, (block?.align ?? 1) - 1, SMALLEST - 1)));
    space ??= rt._ranges(_ADDR_BASE, () => END, "addresses");
    const range = {
      base: space.take(room, room), size: room, stride: size, uses: 0, buf: undefined, whole: false,
      others: undefined, fieldOffs: undefined, unit: undefined, kind: undefined, leaves: undefined,
    };
    _addrs.set(buf, range);
    gone?.register(buf, range);
    return range;
  };

  // The exposed range that the address `a` is in.
  const rangeAt = (a) => {
    const range = _exposed.get(a);
    if (range !== undefined || _exposed.size === 0) return range;
    for (let size = SMALLEST; size < _ADDR_BASE; size *= 2) {
      const range = _exposed.get(a - (a % size));
      if (range !== undefined && a < range.base + range.size) return range;
    }
    return undefined;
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

  const locate = (p, size, isExposed) => {
    if (typeof p === "number") return p;
    if (p === null || p === undefined) return 0;
    if (typeof p === "function") return rt.handle_of(p);
    if (typeof p === "string") p = rt.str_bytes(p);
    if (typeof p !== "object") return 0;
    const linear = rt.lin_addr(p);
    if (linear >= 0) return linear;
    // An object is where it was last seen, if that is an element of something.
    const place = p.buf === undefined && !rt._isBuf(p) ? rt._boxes.get(p) : undefined;
    if (typeof place?.off === "number") {
      const stride = rt._stride(place) ?? (place.off === 0 ? 0 : undefined);
      if (stride !== undefined) return locate(place, stride, isExposed);
    }
    if (rt._is_view(p)) {
      const { buf, key, fo, at, size: unit } = rt._place(p);
      return locate({ buf, off: key ?? 0, fo, es: unit }, unit, isExposed) + at;
    }
    const isField = typeof p.off === "string";
    const owner = isField ? rt._boxes.get(p.buf) : rt._rc_of.get(p);
    const block = owner && rt._blocks.get(owner.buf);
    if (block?.dynOffset !== undefined && (!isField || p.off === block.dynKey)) {
      return locate(owner, 1, isExposed) + block.dynOffset;
    }
    if (isField) {
      const span = Math.max(size, (p.fo ?? 0) + size);
      const ownerBuf = owner && typeof owner.buf === "object" && owner.buf !== null ? owner.buf : undefined;
      const ownerRange = ownerBuf !== undefined ? _addrs.get(ownerBuf) : undefined;
      const ownerStride = owner === undefined ? undefined
        : rt._stride(owner) ?? ownerRange?.unit ?? ownerRange?.stride ?? (owner.off === 0 ? span : undefined);
      const useOwner = owner !== undefined && ownerStride !== undefined;
      const host = useOwner ? owner : (owner === undefined ? rt.box(p.buf) : p.buf);
      const hostStride = useOwner ? ownerStride : span;
      const base = locate(host, hostStride, isExposed);
      const hostBuf = typeof host.buf === "object" && host.buf !== null ? host.buf : host;
      const range = _addrs.get(hostBuf);
      const at = range !== undefined ? fieldOffset(range, p, size) : (p.fo ?? 0);
      return base + at;
    }
    rt._named(p, "addr");
    const isBoxedBuf = p.buf !== undefined && p.off === 0 && rt._boxed.has(p.buf) && rt._isBuf(p.buf[0]);
    const buf = isBoxedBuf ? p.buf[0] : (typeof p.buf === "object" && p.buf !== null ? p.buf : p);
    // `es` is the element size a `*const ()` remembers (see `erase`); a window slot counts single
    // elements of `size / p.w`, and a boxed stack array passes its total byte size across `buf.length`.
    const unit = p.es ?? (isBoxedBuf
      ? (buf.length > 0 ? size / buf.length : size)
      : (p.w !== undefined && p.w > 0 ? size / p.w : size));
    const at = typeof p.off === "number" ? p.off * unit : 0;
    // A dangling pointer keeps the alignment it was born as, which is the
    // guarantee this whole scheme is built on: it is below 4096, so it never
    // collides with a base.
    const align = rt._dangling_of.get(buf);
    if (align !== undefined) return align + at;
    // The bytes of a string that was read out of memory are where those are.
    if (buf._origin !== undefined) return locate(buf._origin, 1, isExposed) + at;
    const range = _addrs.get(buf) ?? rangeFor(buf, unit);
    if (isExposed && range.size > 0 && range.uses++ === 0) {
      range.buf = buf;
      _exposed.set(range.base, range);
      if (buf._strShared === true) keepString(range);
    }
    return range.base + at;
  };

  // The strings that were exposed last. Most are for an import, which is done with them by the time that the
  // others are let go.
  const strings = [];
  const keepString = (range) => {
    if (gone === undefined || strings.push(range) < 64) return;
    for (const range of strings) if (range.uses > 0) range.buf = new WeakRef(range.buf);
    strings.length = 0;
  };

  // conceal(a): takes back one `expose` of a pointer to `a`.
  const conceal = (a) => {
    const range = rangeAt(a);
    if (range !== undefined && --range.uses === 0) hide(range);
  };

  // _lend(a): `a`, which an import got as a part of a `&str` or a `&[T]`. That was exposed for the import, and
  // nobody may use it once the call is over. By the next `expose`, all of its arguments were read.
  const lent = [];
  rt._lend = (a) => {
    if (a >= _ADDR_BASE && a < END) lent.push(a);
    return a;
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
    if (leaves.length === 1 && leaves[0][1].length === 0 && leaves[0][3] !== undefined) return undefined;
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
    if (leaves.length === 1 && leaves[0][1].length === 0 && leaves[0][3] === len) {
      return { size: elem, kind: leaves[0][2], leaves: undefined };
    }
    const first = elementLeaves(leaves, elem);
    if (first === undefined || (first[0][1].length === 0 && first[0][3] === undefined)) return undefined;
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

  // What one element of the buffer `p` points into is: its size, its kind if it has one, and what an
  // aggregate consists of. A window is a pointer to an array whose elements live in the buffer, so the
  // layout recorded is that of one of those elements.
  const layoutOf = (p, size, kind, leaves) => {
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
    if (rt._is_view(p)) return rt._place(p, size, kind);
    if (leaves !== undefined) return rt._aggregate(p, size, leaves);
    return { size: p.es ?? size, kind: p.k ?? kind, leaves: undefined };
  };

  const remember = (range, p, size, kind, leaves) => {
    if (p === null || typeof p !== "object") return;
    const buf = range.buf instanceof WeakRef ? range.buf.deref() : range.buf;
    if (buf !== undefined && rt._blocks.get(buf)?.fresh) return;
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

  // Exact in-place match for an aggregate of `size` bytes with `dstLeaves` at `of.at`.
  // Returns the existing JS slot only when its sub-tree matches `dstLeaves` with no extra sibling leaves.
  const exactAggregateAt = (of, size, dstLeaves) => {
    if (of.leaves === undefined || dstLeaves.length === 0) return undefined;
    const unit = of.size, n = Math.floor(of.at / unit), rel = of.at - n * unit;
    if ((of.key !== undefined && n !== 0) || rel + size > unit) return undefined;
    const [dStart0, dPath0, dKind0, dCount0] = dstLeaves[0];
    const first = of.leaves.find(([s, p, k, c]) =>
      s === rel + dStart0 && c === dCount0 && p.length >= dPath0.length
      && sameLeafKind(k, dKind0) && samePath(p.slice(p.length - dPath0.length), dPath0),
    );
    if (first === undefined) return undefined;
    const prefix = first[1].slice(0, first[1].length - dPath0.length);
    let under = 0;
    for (const [, p] of of.leaves) {
      if (p.length >= prefix.length && samePath(p.slice(0, prefix.length), prefix)) under++;
    }
    if (under !== dstLeaves.length) return undefined;
    for (const [dStart, dPath, dKind, dCount] of dstLeaves) {
      const full = prefix.concat(dPath);
      const match = of.leaves.find(([s, p, k, c]) =>
        s === rel + dStart && c === dCount && samePath(p, full) && sameLeafKind(k, dKind),
      );
      if (match === undefined) return undefined;
    }
    let slot = { buf: of.buf, off: of.key ?? n };
    for (const name of prefix) {
      const obj = slot.buf?.[slot.off];
      if (obj === undefined) return undefined;
      slot = { buf: obj, off: name };
    }
    return slot;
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

  // Builds a live target-shaped struct, tuple, or array view backed by `of` at `baseAt`.
  const buildNode = (of, baseAt, entries) => {
    if (entries.length === 1 && entries[0][1].length === 0 && entries[0][3] !== undefined) {
      const [relStart, , leafKind, count] = entries[0];
      const elemSize = leafKind === "" ? 1 : rt.elem_codec(leafKind).size;
      const view = new Array(count);
      for (let i = 0; i < count; i++) {
        const byteAt = baseAt + relStart + i * elemSize;
        Object.defineProperty(view, i, {
          enumerable: true,
          configurable: true,
          get: () => {
            const s = rt._typed_slot({ ...of, at: byteAt }, leafKind);
            return s.buf[s.off];
          },
          set: (v) => {
            const s = rt._typed_slot({ ...of, at: byteAt }, leafKind);
            s.buf[s.off] = v;
          },
        });
      }
      rt._struct_views.add(view);
      rt._strided_of.set(view, { buf: of.buf, key: of.key, base: baseAt + relStart, unit: of.size, step: elemSize, leaves: of.leaves });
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
    for (const [key, group] of groups) {
      if (group.length === 1 && group[0][1].length === 0 && group[0][3] === undefined) {
        const [relStart, , leafKind] = group[0];
        const byteAt = baseAt + relStart;
        Object.defineProperty(view, key, {
          enumerable: true,
          configurable: true,
          get: () => {
            if (leafKind === "") {
              const f = rt._value_at(of, byteAt);
              return f?.buf?.[f.off];
            }
            const s = rt._typed_slot({ ...of, at: byteAt }, leafKind);
            return s.buf[s.off];
          },
          set: (v) => {
            if (leafKind === "") {
              const f = rt._value_at(of, byteAt, true);
              if (f !== undefined) f.buf[f.off] = v;
              return;
            }
            const s = rt._typed_slot({ ...of, at: byteAt }, leafKind);
            s.buf[s.off] = v;
          },
        });
      } else {
        const child = buildNode(of, baseAt, group);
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
    const key = `addrv:${of.key ?? ""}:${baseAt}:${size}:${idOf(of.leaves)}:${idOf(dstLeaves)}`;
    const views = rt._known(of.buf, key, () => {
      const shown = new Map();
      const at = (i) => {
        let view = shown.get(i);
        if (view === undefined) {
          view = buildNode(of, baseAt + i * size, dstLeaves);
          shown.set(i, view);
          rt._boxes.set(view, { buf: views, off: i });
        }
        return view;
      };
      const total = () => (of.key === undefined ? of.buf.length : 1) * of.size;
      const made = rt._indexed(
        () => Math.max(0, Math.floor((total() - baseAt) / size)),
        (i) => at(i),
        (i, v) => { rt.overwrite(at(i), v); },
        [],
      );
      rt._strided_of.set(made, { buf: of.buf, key: of.key, base: baseAt, unit: of.size, step: size, leaves: of.leaves });
      return made;
    });
    return { buf: views, off: 0 };
  };

  const resolveFrom = (of, size, kind, targetLeaves) => {
    const at = of.at;
    if (kind !== undefined) {
      const same = of.key === undefined && of.leaves === undefined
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

  rt.addr = (p, size) => locate(p, size, false);
  rt.expose = (p, size, kind, leaves) => {
    while (lent.length > 0) conceal(lent.pop());
    const a = locate(p, size, true);
    if (a < _ADDR_BASE || a >= END || p == null || typeof p !== "object" || p.buf === undefined) return a;
    const range = rangeAt(a);
    if (range === undefined) return a;
    const at = a - range.base;
    if (typeof p.off === "string") {
      const of = leaves !== undefined
        ? rt._aggregate(p, size, leaves)
        : { buf: p.buf, key: p.off, kind: p.k ?? kind, size: p.es ?? size, leaves: undefined, at: 0 };
      recordOther(range, at, size, p, kind, leaves, of);
      return a;
    }
    remember(range, p, size, kind, leaves);
    if (p.w !== undefined || rt._is_view(p)) {
      const of = rt._is_view(p) ? rt._place(p, size, kind) : undefined;
      recordOther(range, at, size, p, kind, leaves, of);
    }
    return a;
  };

  // from_addr(addr, size, kind, targetLeaves): the pointer to something of `size` bytes at an exposed address.
  // A linear address is a pointer into real memory; below it are null and the danglings. With a layout recorded
  // at `expose`, the byte or aggregate is resolved directly or via a live target-shaped view.
  rt.from_addr = (addr, size, kind, targetLeaves) => {
    if (typeof addr !== "number") return addr;
    const a = addr >>> 0;
    if (a < _ADDR_BASE) return kind === undefined || a < 4096 ? a : rt.lin_slot(a, kind);
    const range = rangeAt(a);
    const buf = range?.buf instanceof WeakRef ? range.buf.deref() : range?.buf;
    if (buf === undefined) return a;
    const at = a - range.base;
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
    const block = rt._blocks.get(buf);
    const unit = range.unit ?? (block && !block.fresh && block.es > 0 ? block.es : undefined);
    const rkind = range.unit !== undefined ? range.kind : block?.kind;
    if (unit === undefined) {
      if (block?.fresh && kind !== undefined && size > 1 && (block.zeroed || buf.some((v) => v !== undefined))) {
        return rt._typed_slot({ buf, key: undefined, kind: "u8", size: 1, leaves: undefined, at }, kind);
      }
      return { buf, off: ((at / (size > 0 ? size : 1)) | 0) };
    }
    const baseBuf = range.whole ? rt.box(buf).buf : buf;
    const of = { buf: baseBuf, key: undefined, kind: rkind, size: unit, leaves: range.leaves, at };
    return resolveFrom(of, size, kind, targetLeaves);
  };

  // _retyped(buf, unit, kind): updates or clears cached element layout after a heap block is retyped/reshaped.
  rt._retyped = (buf, unit, kind) => {
    const range = _addrs.get(buf);
    if (range === undefined) return;
    range.unit = unit;
    range.kind = kind;
    range.leaves = undefined;
    range.others = undefined;
  };

  // _vacate(buf): what is done with the address of memory that is freed. A pointer to it is where it was.
  rt._vacate = (buf) => vacate(_addrs.get(buf));

  // _grown(buf, bytes): the same for a block that got larger, unless it still has enough room. It is
  // somewhere else from now on, which is what a reallocation may do.
  rt._grown = (buf, bytes) => {
    const range = _addrs.get(buf);
    if (range === undefined || bytes < range.size) return;
    vacate(range);
    _addrs.delete(buf);
  };
})();
