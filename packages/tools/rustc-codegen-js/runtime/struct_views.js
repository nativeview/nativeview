// Struct/wrapper views (`restruct`, `wrap`), recursive field-map composition, and
// `_unwrap_struct_view` / `_pin_direct_hops` for nested and flattened struct views.
// Loaded right after `core.js`.
(() => {
  const rt = globalThis.__rt;

  const isMaybe = (kind) => Array.isArray(kind) && kind[0] === "?";
  const isNull = (p) => p === 0 || p === null || p === undefined;
  const isRecastTo = (to) => typeof to === "string" || isMaybe(to);
  const isSubMap = (how, to) => how !== undefined && typeof how === "object" && !Array.isArray(how) && !isRecastTo(to);
  const isOffMeta = (to) => typeof to === "number" || (Array.isArray(to) && typeof to[0] === "number");
  const entrySegOffs = (entry) => (Array.isArray(entry[3]) ? entry[3] : isOffMeta(entry[2]) ? entry[2] : undefined);
  const offMetaTotal = (to) => (typeof to === "number" ? to : Array.isArray(to) && typeof to[0] === "number" ? to.reduce((a, b) => a + b, 0) : undefined);

  // The place of the pointer in the enum that `find` returns the place of.
  const pointerIn = (find, [, tag, some, none, key]) => {
    const held = {
      get at() {
        const { buf, off } = find();
        return buf[off]?.[tag] === some ? buf[off][key] : 0;
      },
      set at(p) {
        const { buf, off } = find();
        buf[off] = isNull(p) ? { [tag]: none } : { [tag]: some, [key]: p };
      },
    };
    return () => ({ buf: held, off: "at" });
  };

  // The object that shows the pointer `find` returns the place of as such an enum.
  const maybe = (find, [, tag, some, none, key]) => {
    const get = () => {
      const { buf, off } = find();
      return buf[off];
    };
    const set = (p) => {
      const { buf, off } = find();
      buf[off] = p;
    };
    const view = Object.defineProperties({}, {
      [tag]: { enumerable: true, get: () => (isNull(get()) ? none : some), set: (v) => { if (v === none) set(0); } },
      [key]: { enumerable: true, get, set },
    });
    rt._struct_views.add(view);
    return view;
  };

  // Byte offset of a nested path inside `leaves`, for `show()` child `_boxes` and `resolveDirectSlot`.
  const nestedOffset = (leaves, prefix) => {
    if (leaves === undefined || prefix.length === 0) return undefined;
    let min;
    for (const [start, p] of leaves) {
      if (p.length >= prefix.length && prefix.every((k, i) => p[i] === k) && (min === undefined || start < min)) {
        min = start;
      }
    }
    return min;
  };

  // The object that shows the struct `find` returns the place of.
  const show = (find, fields, leaves, prefix = [], baseOff = 0) => {
    const view = {};
    for (const name of Object.keys(fields)) {
      const [path, how, to] = fields[name];
      const last = path[path.length - 1];
      const found = () => {
        const { buf, off } = find();
        let object = buf[off];
        for (let i = 0; i < path.length - 1; i++) object = object[path[i]];
        return { buf: object, off: last };
      };
      let place = found;
      let inner;
      if (isMaybe(how)) place = pointerIn(found, how);
      if (isMaybe(to)) inner = maybe(place, to);
      else if (isSubMap(how, to)) {
        const childPath = prefix.concat(path);
        const relOff = offMetaTotal(to);
        const childOff = nestedOffset(leaves, childPath) ?? (relOff !== undefined ? baseOff + relOff : undefined);
        inner = show(found, how, leaves, childPath, childOff ?? baseOff);
        rt._boxes.set(inner, childOff !== undefined ? { buf: view, off: name, fo: childOff - baseOff } : { buf: view, off: name });
      }
      else if (isRecastTo(to) && place === found) place = () => rt.recast(found(), how, to);
      Object.defineProperty(view, name, {
        enumerable: true,
        get: () => {
          if (inner !== undefined) return inner;
          const { buf, off } = place();
          return buf[off];
        },
        set: (v) => {
          const { buf, off } = place();
          if (inner !== undefined) Object.assign(inner, v);
          else buf[off] = v;
        },
      });
    }
    rt._struct_views.add(view);
    return view;
  };

  // Makes the structs that the paths of `fields` lead through, in one that is not written yet.
  const fill = (object, fields) => {
    for (const [path, how, to] of Object.values(fields)) {
      let at = object;
      for (const name of path.slice(0, -1)) at = at[name] ??= {};
      if (isSubMap(how, to)) fill((at[path[path.length - 1]] ??= {}), how);
    }
    return object;
  };

  // A buffer of such objects over the structs in `buf`, or over the one at `off`.
  const viewOf = (buf, off, spec, src) => {
    const isRun = off === undefined;
    const shown = new Map();
    const at = (i) => {
      if (!isRun && i !== 0) throw new Error("rustc_codegen_js: there is one struct at this pointer, and not one at " + i);
      let view = shown.get(i);
      if (view === undefined) {
        view = show(() => ({ buf, off: isRun ? i : off }), spec.fields, spec.leaves);
        shown.set(i, view);
        // A reference to it is the object, and the way back to a pointer is `box`.
        rt._boxes.set(view, { buf: views, off: i });
      }
      return view;
    };
    const views = rt._indexed(
      () => (isRun ? buf.length : 1),
      (i) => (isRun && buf[i] === undefined ? undefined : at(i)),
      (i, v) => {
        const view = at(i);
        buf[isRun ? i : off] ??= fill({}, spec.fields);
        Object.assign(view, v);
      },
      [],
    );
    const { size, step } = spec;
    const isField = typeof off === "string";
    const meta = { buf, key: isField ? off : undefined, base: isRun || isField ? 0 : off * size, unit: size, step, type: spec.from, fields: spec.fields, leaves: spec.leaves };
    if (isField && src?.fo !== undefined) { meta.fo = src.fo; meta.fs = src.fs; meta.fl = src.fl; }
    rt._strided_of.set(views, meta);
    return views;
  };

  rt.restruct = (p, spec) => {
    if (p === null || typeof p !== "object" || p.buf === undefined || rt._dangling_of.has(p.buf)) return p;
    const slot = (buf, off) => (p.len === undefined ? { buf, off } : { buf, off, len: p.len });
    const of = rt._strided_of.get(p.buf);
    if (of !== undefined && of.type === spec.to) {
      const back = rt._below(p);
      return slot(back.buf, back.off);
    }
    const isRun = typeof p.off === "number" && spec.size === spec.step;
    const key = spec.from + ">" + spec.to + (isRun ? "" : "@" + p.off);
    const view = rt._known(p.buf, key, () => viewOf(p.buf, isRun ? undefined : p.off, spec, isRun ? undefined : p));
    return slot(view, isRun ? p.off : 0);
  };

  // Translates target leaves through a `restruct` field map back to the underlying source leaves.
  const mapRestructLeaves = (fields, leaves) => {
    if (fields === undefined || leaves === undefined) return undefined;
    return leaves.map(([start, path, lkind, count, stride]) => {
      let cur = fields, mapped = [], kind = lkind, i = 0;
      while (cur !== undefined && i < path.length) {
        const entry = cur[path[i]];
        if (entry === undefined) break;
        const [srcPath, how, to] = entry;
        mapped.push(...srcPath);
        i++;
        if (isSubMap(how, to)) cur = how;
        else { if (how !== undefined) kind = isMaybe(how) ? "" : how; cur = undefined; }
      }
      while (i < path.length) mapped.push(path[i++]);
      return stride === undefined ? [start, mapped, kind, count] : [start, mapped, kind, count, stride];
    });
  };

  // Composes two stacked `restruct` field maps (`below` beneath `above`), keeping per-segment
  // offset arrays (`segOffs`) in exact 1:1 lockstep with composed path segments (`P0-3`, `P1-2`).
  const composeFields = (below, above) => {
    if (above === undefined) return below;
    if (below === undefined) return above;
    const out = {};
    for (const [name, aEntry] of Object.entries(above)) {
      const [aPath, aHow, aTo] = aEntry;
      const aMeta = entrySegOffs(aEntry);
      const aOffs = Array.isArray(aMeta) ? aMeta : (typeof aMeta === "number" && aPath.length === 1 ? [aMeta] : undefined);
      let cur = below, mapped = [], mappedOffs = [], offsOk = true, bHow, bTo, i = 0;
      while (cur !== undefined && i < aPath.length) {
        const entry = cur[aPath[i]];
        if (entry === undefined) break;
        const [srcPath, how, to] = entry;
        const bMeta = entrySegOffs(entry);
        mapped.push(...srcPath);
        if (Array.isArray(bMeta) && bMeta.length === srcPath.length) mappedOffs.push(...bMeta);
        else if (typeof bMeta === "number" && srcPath.length === 1) mappedOffs.push(bMeta);
        else if (aOffs !== undefined && srcPath.length === 1 && aOffs[i] !== undefined) mappedOffs.push(aOffs[i]);
        else offsOk = false;
        i++;
        if (isSubMap(how, to)) cur = how;
        else { bHow = how; bTo = to; cur = undefined; }
      }
      while (i < aPath.length) {
        mapped.push(aPath[i]);
        if (aOffs !== undefined && aOffs[i] !== undefined) mappedOffs.push(aOffs[i]);
        else offsOk = false;
        i++;
      }
      const hasOffs = offsOk && mappedOffs.length === mapped.length && mappedOffs.length > 0;
      const meta = hasOffs ? (mappedOffs.length > 1 ? mappedOffs : mappedOffs[0]) : undefined;
      if (isSubMap(aHow, aTo) && cur !== undefined) {
        const merged = composeFields(cur, aHow);
        out[name] = meta !== undefined ? [mapped, merged, meta] : [mapped, merged];
      } else if (bHow !== undefined && isRecastTo(aTo)) {
        out[name] = Array.isArray(meta) ? [mapped, bHow, aTo, meta] : [mapped, bHow, aTo];
      } else if (aHow !== undefined) {
        if (isRecastTo(aTo)) out[name] = Array.isArray(meta) ? [mapped, aHow, aTo, meta] : [mapped, aHow, aTo];
        else out[name] = meta !== undefined ? [mapped, aHow, meta] : (aTo !== undefined ? [mapped, aHow, aTo] : [mapped, aHow]);
      } else if (bHow !== undefined) {
        if (isRecastTo(bTo)) out[name] = Array.isArray(meta) ? [mapped, bHow, bTo, meta] : [mapped, bHow, bTo];
        else out[name] = meta !== undefined ? [mapped, bHow, meta] : (bTo !== undefined ? [mapped, bHow, bTo] : [mapped, bHow]);
      } else if (cur !== undefined) {
        out[name] = meta !== undefined ? [mapped, cur, meta] : [mapped, cur];
      } else {
        out[name] = meta !== undefined ? [mapped, undefined, meta] : [mapped];
      }
    }
    return out;
  };

  // Unwraps nested `_struct_views` (`restruct`/`wrap`/`aggregateView`) back to their underlying slot,
  // layout, and nested direct field path/hops for `_pin`, `expose`, `lin_addr`, and `to_linear`.
  const stepOffset = (s) => (s.fo !== undefined ? s.fo : typeof s.off === "number" ? s.off * (rt._strided_of.get(s.buf)?.step ?? 0) : 0);

  const resolveDirectSlot = (rFields, path, rootObj, rem, uofLeaves, innerFs, innerFl) => {
    if (rFields === undefined || path.length === 0 || rootObj === null || typeof rootObj !== "object") return undefined;
    let fields = rFields, obj = rootObj, lastKey, how, lastFo = 0, curOff = 0, innerFields;
    const hops = [], elemPath = [];
    for (let k = 0; k < path.length; k++) {
      const entry = fields?.[path[k].key];
      if (entry === undefined) return undefined;
      const [srcPath, subHow, subTo] = entry;
      const rawOffs = entrySegOffs(entry);
      const segOffs = Array.isArray(rawOffs) ? rawOffs : undefined;
      const stepTotalFo = path[k].fo;
      for (let i = 0; i < srcPath.length - 1 && obj != null; i++) {
        const next = obj[srcPath[i]];
        elemPath.push(srcPath[i]);
        const nextOff = segOffs !== undefined ? curOff + segOffs[i] : nestedOffset(uofLeaves, elemPath);
        const hopFo = nextOff !== undefined ? nextOff - curOff : (i === 0 && segOffs === undefined ? stepTotalFo : 0);
        if (next !== null && typeof next === "object") hops.push({ buf: obj, off: srcPath[i], child: next, fo: hopFo });
        curOff += hopFo;
        obj = next;
      }
      if (obj === null || typeof obj !== "object") return undefined;
      lastKey = srcPath[srcPath.length - 1];
      elemPath.push(lastKey);
      how = subHow;
      const endOff = segOffs !== undefined ? curOff + segOffs[srcPath.length - 1]
        : (srcPath.length > 1 ? nestedOffset(uofLeaves, elemPath) : undefined);
      lastFo = endOff !== undefined ? endOff - curOff : (srcPath.length === 1 ? stepTotalFo : 0);
      if (k < path.length - 1) {
        const next = obj[lastKey];
        if (next !== null && typeof next === "object") hops.push({ buf: obj, off: lastKey, child: next, fo: lastFo });
        curOff += lastFo;
        obj = next;
        fields = isSubMap(subHow, subTo) ? subHow : undefined;
        if (k === path.length - 2) innerFields = fields;
      }
    }
    if (obj === null || typeof obj !== "object") return undefined;
    const fo = path.length === 1 && hops.length === 0 ? rem : lastFo;
    const ds = { buf: obj, off: lastKey, fo, k: typeof how === "string" ? how : undefined, hops, elemPath };
    if (innerFs !== undefined) ds.fs = innerFs;
    if (innerFl !== undefined && (path.length === 1 || innerFields !== undefined)) {
      ds.fl = innerFields !== undefined ? mapRestructLeaves(innerFields, innerFl) : mapRestructLeaves(rFields, innerFl);
    }
    return ds;
  };

  rt._unwrap_struct_view = (p, extraFl) => {
    if (p === null || typeof p !== "object" || p.buf === undefined || !rt._struct_views.has(p.buf)) return undefined;
    const innerFl = p.fl ?? extraFl, innerFs = p.fs;
    let fl = innerFl, delta = stepOffset(p), cur = p.buf;
    const path = typeof p.off === "string" ? [{ key: p.off, fo: delta }] : [];
    for (let d = 0; d < 16 && rt._struct_views.has(cur); d++) {
      const b = rt._valid_box(cur);
      if (b === undefined) return undefined;
      if (rt._struct_views.has(b.buf)) {
        const sfo = stepOffset(b); delta += sfo;
        if (typeof b.off === "string") path.unshift({ key: b.off, fo: sfo });
        // Always replace `fl` on outward step so an inner struct's leaves never leak onto a >64-leaf parent.
        fl = b.fl;
        cur = b.buf; continue;
      }
      if (!rt._is_view(b)) return { slot: b, delta };
      const of = rt._place(b);
      if (rt._struct_views.has(of.buf)) {
        const sfo = of.at + (of.key !== undefined ? (of.fo ?? 0) : 0); delta += sfo;
        if (typeof of.key === "string") path.unshift({ key: of.key, fo: sfo });
        fl = of.fl;
        cur = of.buf; continue;
      }
      const rFields = of.fields ?? rt._strided_of.get(b.buf)?.fields, totalAt = of.at + delta;
      const lvs = of.leaves ?? (of.kind === undefined ? (rt._blocks.get(of.buf)?.leaves ?? rt._addrs.get(of.buf)?.leaves ?? mapRestructLeaves(rFields, fl)) : undefined);
      const fullOf = { ...of, leaves: lvs, fields: rFields, at: totalAt };
      if (of.key !== undefined) {
        const slot = of.fo !== undefined ? { buf: of.buf, off: of.key, fo: of.fo, fs: of.fs, fl: of.fl, k: of.kind, es: of.size } : { buf: of.buf, off: of.key, k: of.kind, es: of.size };
        const directSlot = resolveDirectSlot(rFields, path, of.buf?.[of.key], totalAt, lvs, innerFs, innerFl);
        return { slot, of: fullOf, delta: totalAt, isAggregate: of.kind === undefined && (lvs !== undefined || rFields !== undefined), directSlot };
      }
      if (of.kind === undefined && (of.size !== 1 || lvs !== undefined || rFields !== undefined)) {
        const elemIdx = of.size > 0 ? Math.floor(totalAt / of.size) : 0, rem = of.size > 0 ? totalAt - elemIdx * of.size : totalAt;
        const directSlot = resolveDirectSlot(rFields, path, rt._peek(of.buf, elemIdx), rem, lvs, innerFs, innerFl);
        return { slot: { buf: of.buf, off: elemIdx, es: of.size }, of: fullOf, delta: rem, isAggregate: true, directSlot };
      }
      return of.size > 0 && totalAt % of.size === 0 ? { slot: { buf: of.buf, off: totalAt / of.size, k: of.kind, es: of.size }, of: fullOf, delta: 0 } : { slot: rt._byte_slot(fullOf, null), of: fullOf, delta: 0 };
    }
    return undefined;
  };

  // Pins the root object and every intermediate hop of an unwrapped `directSlot` into `_homes` so
  // nested `>64`-leaf `restruct` projections never lose their parent container chain (`P0-1`).
  rt._pin_direct_hops = (uw) => {
    const ds = uw?.directSlot;
    if (ds === undefined) return;
    const uof = uw.of;
    const markAnc = (anc) => {
      for (let d = 0; d < 16 && anc !== null && typeof anc === "object"; d++) {
        rt._has_pinned_descendant.add(anc);
        const ah = rt._homes.get(anc);
        if (ah === undefined || ah.buf?.[ah.off] !== anc) break;
        anc = ah.buf;
      }
    };
    const rootObj = uof.key !== undefined ? uof.buf?.[uof.key] : (Array.isArray(uof.buf) ? rt._peek(uof.buf, uw.slot.off) : undefined);
    if (rootObj !== null && typeof rootObj === "object" && !rt._homes.has(rootObj)) {
      if (uof.key !== undefined && uof.fo !== undefined) {
        rt._homes.set(rootObj, { buf: uof.buf, off: uof.key, fo: uof.fo, fs: uof.fs, fl: uof.fl });
        markAnc(uof.buf);
      } else if (uof.key === undefined && Array.isArray(uof.buf) && rt._peek(uof.buf, uw.slot.off) === rootObj) {
        rt._homes.set(rootObj, { buf: uof.buf, off: uw.slot.off, es: uof.size, fs: uof.size, fl: uof.leaves });
        markAnc(uof.buf);
      }
    }
    const hops = ds.hops ?? [];
    for (let i = 0; i < hops.length; i++) {
      const hop = hops[i];
      if (hop.child !== null && typeof hop.child === "object" && !rt._homes.has(hop.child)) {
        rt._homes.set(hop.child, i === 0 ? { buf: hop.buf, off: hop.off, fo: hop.fo, fs: uof.size, fl: uof.leaves } : { buf: hop.buf, off: hop.off, fo: hop.fo });
        markAnc(hop.buf);
      }
    }
  };

  // wrap(p, path, mk, elemKind): pointer to a scalar as pointer to a single-field struct wrapping it.
  // Supports plain arrays, struct fields, views, and offset struct-field/array ByteSlots (`to === null`).
  rt.wrap = (p, path, mk, elemKind) => {
    if (p === null || typeof p !== "object" || p.buf === undefined || rt._dangling_of.has(p.buf)) return p;
    if (mk !== undefined) {
      const block = rt._heap_block(p.buf);
      if (block?.fresh) return rt.unscale(p, 1, mk, undefined, [[0, path, "u8"]]);
      if (block !== undefined && typeof p.buf[p.off] !== "number" && typeof p.buf[p.off] !== "boolean") {
        if (block.es === 1 && block.leaves === undefined && block.kind !== undefined && p.buf.every((v) => v === undefined)) {
          block.leaves = [[0, path, block.kind]]; block.kind = undefined;
          rt._retyped?.(p.buf, 1, undefined, block.leaves);
        }
        return p;
      }
    }
    let at = rt._leaf(p);
    for (let i = path.length - 1; i >= 0 && at !== undefined; i--) {
      const { buf, off } = at;
      at = off === path[i] && Object.keys(buf).length === 1 ? (rt._valid_box(buf) ?? (i === 0 ? rt.box(buf) : undefined)) : undefined;
    }
    if (at !== undefined) return rt._is_view(p) ? rt._underlying(p) : at;
    const makeWrapped = (get, set) => {
      let obj = {};
      Object.defineProperty(obj, path[path.length - 1], { get, set, enumerable: true });
      rt._struct_views.add(obj);
      for (let j = path.length - 2; j >= 0; j--) {
        const child = obj;
        obj = {};
        rt._boxes.set(child, { buf: obj, off: path[j], fo: 0 });
        Object.defineProperty(obj, path[j], {
          get: () => child,
          set: (v) => { if (v !== null && typeof v === "object") rt.overwrite(child, v); },
          enumerable: true,
        });
        rt._struct_views.add(obj);
      }
      return obj;
    };
    const unwrapVal = (next) => { let c = next; for (let j = 0; j < path.length && c != null; j++) c = c[path[j]]; return c; };
    const setStrided = (view, base, baseOff, step) => rt._strided_of.set(view, {
      buf: base.buf, key: base.key, fo: base.fo, fs: base.fs, fl: base.fl,
      kind: base.kind, unit: base.size, base: baseOff, step, leaves: base.leaves,
    });
    const isBs = rt._is_byte_slot(p);
    const blk = isBs ? undefined : rt._blocks.get(p.buf);
    const elemSz = (typeof elemKind === "number" ? elemKind : elemKind !== undefined ? rt.elem_codec(elemKind).size : undefined)
      ?? p.es ?? (blk && !blk.fresh && blk.es > 0 ? blk.es : undefined)
      ?? (isBs ? (p.to !== null ? rt.elem_codec(p.to).size : p.of.size) : (p.buf?.BYTES_PER_ELEMENT ?? rt._strided_of.get(p.buf)?.unit ?? rt._unit_of?.(p.buf))) ?? 1;
    const elemK = (typeof elemKind === "string" || Array.isArray(elemKind) ? elemKind : undefined)
      ?? p.k ?? blk?.kind ?? (isBs ? (p.to !== null ? p.to : p.of.kind) : undefined) ?? (elemSz === 1 ? "u8" : undefined);
    const makeIndexedWrap = (lenFn, rd, wr, base, baseOff, step) => {
      const cache = new Map();
      const view = rt._indexed(lenFn, (i) => {
        let o = cache.get(i);
        if (o === undefined) { o = makeWrapped(() => rd(i), (v) => wr(i, v)); rt._boxes.set(o, { buf: view, off: i }); cache.set(i, o); }
        return o;
      }, (i, next) => wr(i, unwrapVal(next)));
      setStrided(view, base, baseOff, step);
      return view;
    };
    if (isBs && p.of.key !== undefined) {
      let base = rt._place(p);
      if (base.key !== undefined && (p.off !== 0 || elemSz > base.size)) {
        const lifted = rt._lift_field_of?.(base, elemSz);
        if (lifted !== undefined) {
          const phase = elemSz > 0 ? ((lifted.at % elemSz) + elemSz) % elemSz : 0;
          const wrapBuf = rt._known(lifted.buf, `wrap-lift:${elemK ?? ""}:${elemSz}:${phase}:${path.join(".")}`, () => {
            const rw = (i, store, v) => {
              const s = rt._typed_slot({ ...lifted, at: phase + i * elemSz }, elemK);
              if (store) s.buf[s.off] = v;
              return s.buf[s.off];
            };
            return makeIndexedWrap(() => Math.max(1, Math.floor((lifted.size - phase) / elemSz)), (i) => rw(i, false), (i, v) => rw(i, true, v), lifted, phase, elemSz);
          });
          return { buf: wrapBuf, off: elemSz > 0 ? Math.floor((lifted.at - phase) / elemSz) : 0 };
        }
      }
      const phase = elemSz > 0 ? ((p.off % elemSz) + elemSz) % elemSz : 0;
      const wrapBuf = rt._known(base.buf, `wrap-field:${base.key}:${elemK ?? ""}:${elemSz}:${phase}:${path.join(".")}`, () => {
        const rw = (i, store, v) => {
          const byteAt = phase + i * elemSz;
          if (byteAt === 0 && elemSz === base.size && (base.kind === undefined || rt._same_kind(base.kind, elemK))) {
            if (store) base.buf[base.key] = v;
            return base.buf[base.key];
          }
          const s = rt._typed_slot({ ...base, at: byteAt }, elemK);
          if (store) s.buf[s.off] = v;
          return s.buf[s.off];
        };
        return makeIndexedWrap(() => Math.max(1, Math.floor((base.size - phase) / elemSz)), (i) => rw(i, false), (i, v) => rw(i, true, v), base, phase, elemSz);
      });
      return { buf: wrapBuf, off: elemSz > 0 ? Math.floor((p.off - phase) / elemSz) : 0 };
    }
    if (isBs && p.to === null) {
      const base = rt._place(p);
      p = base.size === elemSz && p.off % elemSz === 0 && base.kind !== undefined && rt._same_kind(base.kind, elemK)
        ? rt._slot_of(base) : rt._typed_slot(base, elemK);
    }
    const isV = rt._is_view(p);
    if (typeof p.off !== "number" || p.fo !== undefined) {
      return rt._known(p.buf, `wrap:${typeof p.off}:${p.off}:${path}`, () => {
        const obj = makeWrapped(() => p.buf[p.off], (v) => { p.buf[p.off] = v; }), view = [obj];
        const base = isV ? rt._place(p) : { buf: p.buf, key: p.off, fo: p.fo, fs: p.fs, fl: p.fl, kind: elemK, size: elemSz, at: 0 };
        setStrided(view, base, base.at, elemSz);
        rt._boxes.set(obj, { buf: view, off: 0 });
        return { buf: view, off: 0 };
      });
    }
    const key = "wrap:" + path.join(".");
    const wrapBuf = rt._known(p.buf, key, () => {
      const base = isV ? rt._place(p) : { buf: p.buf, key: undefined, kind: elemK, size: elemSz, at: p.off * elemSz };
      const step = rt._is_byte_slot(p) ? elemSz : isV ? (rt._storage(p)?.step ?? elemSz) : elemSz;
      return makeIndexedWrap(() => p.buf.length, (i) => p.buf[i], (i, v) => { p.buf[i] = v; }, base, base.at - p.off * step, step);
    });
    return rt._known(p.buf, `wrap-slot:${p.off}:${key}`, () => ({ buf: wrapBuf, off: p.off }));
  };

  // Lifts an offset or widened struct-field `of` (`of.key !== undefined`) or `_homes`-pinned
  // embedded array (`of.key === undefined`) to its enclosing container layout via `fo`/`fs`/`fl` (`P0-6`, `P0-10`).
  const liftFieldOf = (of, wantSize = 0) => {
    let obj, at, fs, fl;
    if (of.key !== undefined && of.fo !== undefined) {
      obj = of.buf; at = of.fo + of.at; fs = of.fs; fl = of.fl;
    } else if (of.key === undefined) {
      const h = rt._homes?.get(of.buf);
      if (h === undefined || h.fo === undefined || rt._peek(h.buf, h.off) !== of.buf) return undefined;
      obj = h.buf; at = h.fo + of.at; fs = h.fs; fl = h.fl;
    } else {
      return undefined;
    }
    const arrayHome = (o) => {
      const h = rt._homes?.get(o);
      if (h !== undefined && h.fo === undefined && typeof h.off === "number" && Array.isArray(h.buf)
          && rt._peek(h.buf, h.off) === o) return h;
      const b = rt._valid_box?.(o);
      if (b !== undefined && !rt._boxed.has(b.buf) && typeof b.off === "number" && Array.isArray(b.buf)
          && rt._peek(b.buf, b.off) === o) return b;
      return undefined;
    };
    for (let d = 0; d < 8; d++) {
      if (fs !== undefined && fl !== undefined && at >= 0 && at + wantSize <= fs) {
        const ah = arrayHome(obj);
        if (ah !== undefined) {
          const es = ah.es ?? ah.fs ?? fs;
          const bufLeaves = ah.fl ?? rt._blocks.get(ah.buf)?.leaves ?? rt._addrs.get(ah.buf)?.leaves ?? fl;
          return { buf: ah.buf, key: undefined, kind: undefined, size: es, leaves: bufLeaves, at: ah.off * es + at };
        }
        return { buf: rt.box(obj).buf, key: undefined, kind: undefined, size: fs, leaves: fl, at };
      }
      const h = rt._homes?.get(obj);
      if (h === undefined || rt._peek(h.buf, h.off) !== obj) break;
      if (h.fo !== undefined) {
        at += h.fo; obj = h.buf; fs = h.fs; fl = h.fl;
      } else if (typeof h.off === "number" && Array.isArray(h.buf) && fs > 0) {
        const es = h.es ?? h.fs ?? fs;
        at += h.off * es;
        const bufLeaves = h.fl ?? rt._blocks.get(h.buf)?.leaves ?? rt._addrs.get(h.buf)?.leaves ?? fl;
        if (bufLeaves !== undefined && at >= 0 && at + wantSize <= h.buf.length * es) {
          return { buf: h.buf, key: undefined, kind: undefined, size: es, leaves: bufLeaves, at };
        }
        break;
      } else {
        break;
      }
    }
    if (fs !== undefined && fl !== undefined) {
      const ah = arrayHome(obj);
      if (ah !== undefined) {
        const es = ah.es ?? ah.fs ?? fs;
        const bufLeaves = ah.fl ?? rt._blocks.get(ah.buf)?.leaves ?? rt._addrs.get(ah.buf)?.leaves ?? fl;
        return { buf: ah.buf, key: undefined, kind: undefined, size: es, leaves: bufLeaves, at: ah.off * es + at };
      }
      return { buf: rt.box(obj).buf, key: undefined, kind: undefined, size: fs, leaves: fl, at };
    }
    return undefined;
  };

  // Resolves the `i`-th element slot of an offset/byte-recast field `ByteSlot` or multi-element
  // struct-field window (`(&raw mut h.x) as *mut [u32; 2]`, `[u8; 8]`, `[S; 2]`) across sibling fields (`P0-5`, `P0-8`).
  const fieldWindowSlot = (p, i, elemSz, kind) => {
    const isBs = rt._is_byte_slot(p);
    const of = isBs ? rt._place(p) : rt._storage(p, elemSz ?? p.es ?? 1, kind ?? p.k);
    const k = kind ?? of.wk ?? (isBs ? undefined : of.kind) ?? p.k;
    const step = elemSz ?? of.ws ?? (k !== undefined ? rt.elem_codec(k).size : (isBs ? of.size : (p.es ?? of.size))) ?? 1;
    if (i === 0 && of.at === 0 && of.key !== undefined && (k === undefined || of.fl === undefined)
        && (k === undefined || of.kind === undefined || rt._same_kind(of.kind, k))) {
      return { buf: of.buf, off: of.key };
    }
    const base = (of.key !== undefined || rt._homes?.has(of.buf) ? liftFieldOf(of, (i + 1) * step) : undefined) ?? of;
    const byteAt = base.at + i * step;
    if (k !== undefined) return rt._typed_slot({ ...base, at: byteAt }, k);
    if (base.leaves !== undefined) {
      const n = Math.floor(byteAt / base.size);
      const rel = byteAt - n * base.size;
      const paths = [];
      for (const [first, path, lkind, cnt] of base.leaves) {
        const w = lkind === "" ? (cnt ?? 1) : lkind === "#" ? step : rt.elem_codec(lkind).size * (cnt ?? 1);
        if (first >= rel && first + w <= rel + step) paths.push(path);
      }
      if (paths.length > 0) {
        const lcp = paths[0].slice();
        for (let j = 1; j < paths.length; j++) {
          let m = 0;
          while (m < lcp.length && m < paths[j].length && lcp[m] === paths[j][m]) m++;
          lcp.length = m;
        }
        const sample = of.key !== undefined ? rt._peek(of.buf, of.key) : undefined;
        const wantObj = sample !== null && typeof sample === "object";
        let slot = { buf: base.buf, off: base.key ?? n };
        for (let m = 0; m < lcp.length; m++) {
          const nextBuf = slot.buf?.[slot.off];
          if (nextBuf === null || typeof nextBuf !== "object") break;
          if (paths.length === 1 && m === lcp.length - 1 && wantObj && (typeof nextBuf[lcp[m]] !== "object" || nextBuf[lcp[m]] === null)) break;
          slot = { buf: nextBuf, off: lcp[m] };
        }
        if (slot.buf !== undefined) return slot;
      }
      const found = rt._value_at(base, byteAt);
      if (found !== undefined) return { buf: found.buf, off: found.off };
    }
    return { buf: base.buf, off: base.key ?? Math.floor(byteAt / base.size) };
  };

  rt._lift_field_of = liftFieldOf;
  rt._field_window_slot = fieldWindowSlot;
  rt._compose_fields = composeFields;
  rt._map_restruct_leaves = mapRestructLeaves;
})();
