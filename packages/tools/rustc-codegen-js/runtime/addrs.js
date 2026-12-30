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

  // A range is `{ base, size, uses, buf, others, unit, kind, leaves }`. As long as it has `uses`, which is
  // how often it was exposed, it is in `_exposed` under its base, and `buf` is what is there. `others` are
  // the pointers into it that say more than an offset does, by their address. `unit`, `kind` and `leaves`
  // are the layout of one element, recorded the first time the buffer is exposed, so that `from_addr` can
  // find the slot at any byte of it.
  const hide = (range) => {
    _exposed.delete(range.base);
    range.uses = 0;
    range.buf = range.others = range.unit = range.kind = range.leaves = undefined;
  };
  const vacate = (range) => {
    if (range === undefined || range.size === 0) return;
    hide(range);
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
      base: space.take(room, room), size: room, uses: 0, buf: undefined, others: undefined,
      unit: undefined, kind: undefined, leaves: undefined,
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
      const { buf, key, at, size: unit } = rt._place(p);
      return locate({ buf, off: key ?? 0, es: unit }, unit, isExposed) + at;
    }
    const isField = typeof p.off === "string";
    const owner = isField ? rt._boxes.get(p.buf) : rt._rc_of.get(p);
    const block = owner && rt._blocks.get(owner.buf);
    if (block?.dynOffset !== undefined && (!isField || p.off === block.dynKey)) {
      return locate(owner, 1, isExposed) + block.dynOffset;
    }
    rt._named(p, "addr");
    const buf = typeof p.buf === "object" && p.buf !== null ? p.buf : p;
    // `es` is the element size a `*const ()` remembers (see `erase`): the caller that reaches here for an
    // erased pointer knows only that the pointee is zero sized, and the offset is still counted in the
    // elements it was erased from.
    const unit = p.es ?? size;
    const at = typeof p.off === "number" ? p.off * unit : 0;
    // A dangling pointer keeps the alignment it was born as, which is the
    // guarantee this whole scheme is built on: it is below 4096, so it never
    // collides with a base. The buffer is recognised rather than a field on the
    // record, because the strict offset and `__rt.offset` both rebuild the record
    // and only the buffer survives both.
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
    // A slot keyed by a property name (a field of an aggregate) has no address of
    // its own, and reports the address of the object it is a field of.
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

  const remember = (range, p, size, kind, leaves) => {
    if (range.unit !== undefined || p === null || typeof p !== "object") return;
    const of = layoutOf(p, size, kind, leaves);
    range.unit = of.size ?? size;
    range.kind = of.kind ?? kind;
    range.leaves = of.leaves ?? leaves;
  };

  // The slot of the aggregate of `size` bytes that starts at `of.at`, found by the leaves of the element.
  const aggregateAt = (of, size) => {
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

  rt.addr = (p, size) => locate(p, size, false);
  rt.expose = (p, size, kind, leaves) => {
    while (lent.length > 0) conceal(lent.pop());
    const a = locate(p, size, true);
    if (a < _ADDR_BASE || a >= END || p == null || typeof p !== "object" || p.buf === undefined) return a;
    const range = rangeAt(a);
    if (range !== undefined) remember(range, p, size, kind, leaves);
    if (typeof p.off === "string" || p.w !== undefined || rt._is_view(p)) {
      if (range !== undefined) (range.others ??= new Map()).set(a, { p, size });
    }
    return a;
  };

  // from_addr(addr, size, kind): the pointer to something of `size` bytes at an exposed address. A linear
  // address is a pointer into real memory; below it are null and the danglings. With a layout recorded at
  // `expose`, the byte is resolved through the same leaves a cast of the original pointer would use.
  rt.from_addr = (addr, size, kind) => {
    if (typeof addr !== "number") return addr;
    const a = addr >>> 0;
    if (a < _ADDR_BASE) return kind === undefined || a < 4096 ? a : rt.lin_slot(a, kind);
    const range = rangeAt(a);
    const buf = range?.buf instanceof WeakRef ? range.buf.deref() : range?.buf;
    if (buf === undefined) return a;
    const other = range.others?.get(a);
    if (other !== undefined && (other.size === size || typeof other.p.off === "string")) return other.p;
    const at = a - range.base;
    if (range.unit === undefined) return { buf, off: ((at / (size > 0 ? size : 1)) | 0) };
    const of = { buf, key: undefined, kind: range.kind, size: range.unit, leaves: range.leaves, at };
    if (kind !== undefined) {
      const same = range.leaves === undefined && (range.kind === undefined || rt._same_kind(range.kind, kind));
      if (same && size > 0 && at % size === 0) return { buf, off: at / size };
      return rt._typed_slot(of, kind);
    }
    if (size === range.unit && size > 0 && at % size === 0) return { buf, off: at / size };
    if (range.leaves !== undefined) return aggregateAt(of, size) ?? { buf, off: ((at / (size > 0 ? size : 1)) | 0) };
    if (size > 0 && at % size === 0) return { buf, off: at / size };
    return rt._typed_slot(of, "u8");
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
