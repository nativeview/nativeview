// Zero-WASM wasm-bindgen runtime for rustc-codegen-js.
//
// Binds the decoded `globalThis.__wbg_programs` metadata emitted at link time
// onto `globalThis.__rt` and exposes wrapped JS exports via `__rt.initWbg()`.
// Uses `wasm-bindgen 0.2.130` ABI conventions (4-primitive `WasmAbi::split`,
// `JSIDX_OFFSET = 1024`, dynamic `wbg_cast` via `__wbindgen_describe_generic_import`).

(() => {
  const JSIDX_OFFSET = 1024;
  const JSIDX_UNDEFINED = JSIDX_OFFSET;
  const JSIDX_NULL = JSIDX_OFFSET + 1;
  const JSIDX_TRUE = JSIDX_OFFSET + 2;
  const JSIDX_FALSE = JSIDX_OFFSET + 3;
  const F64_OPT_NONE = 9007199254740991;
  const F64_OPT_NULL = 9007199254740990;

  // Descriptor tag constants from `wasm-bindgen-shared::tys`.
  const T = {
    I8: 0, U8: 1, I16: 2, U16: 3, I32: 4, U32: 5,
    I64: 6, U64: 7, I64_AS_F64: 8, U64_AS_F64: 9,
    I128: 10, U128: 11, F32: 12, F64: 13, BOOLEAN: 14,
    FUNCTION: 15, CLOSURE: 16, CACHED_STRING: 17, STRING: 18,
    REF: 19, REFMUT: 20, LONGREF: 21, SLICE: 22, VECTOR: 23,
    EXTERNREF: 24, NAMED_EXTERNREF: 25, ENUM: 26, STRING_ENUM: 27,
    DYNAMIC_UNION: 28, RUST_STRUCT: 29, CHAR: 30, OPTIONAL: 31,
    RESULT: 32, UNIT: 33, CLAMPED: 34, NONNULL: 35, RAW_POINTER: 36,
    SEQ_MODE: 37, NULLABLE: 38,
  };

  // Externref heap slab (avoid eager 1024-iteration fill at startup; indices
  // 0..JSIDX_OFFSET are never written and read as `undefined` either way).
  const FREE = Symbol("wbg_free");
  const heap = new Array(JSIDX_OFFSET);
  heap.push(undefined, null, true, false);
  const freeList = [];

  const getObject = (idx) => {
    const v = heap[idx];
    return v === FREE ? undefined : v;
  };
  const dropObject = (idx) => {
    if (idx < JSIDX_OFFSET + 4 || idx >= heap.length || heap[idx] === FREE) return;
    heap[idx] = FREE;
    freeList.push(idx);
  };
  const takeObject = (idx) => {
    const ret = getObject(idx);
    dropObject(idx);
    return ret;
  };
  const addHeapObject = (obj) => {
    if (obj === undefined) return JSIDX_UNDEFINED;
    if (obj === null) return JSIDX_NULL;
    if (obj === true) return JSIDX_TRUE;
    if (obj === false) return JSIDX_FALSE;
    const idx = freeList.length > 0 ? freeList.pop() : heap.length;
    heap[idx] = obj;
    return idx;
  };
  const isLikeNone = (x) => x === undefined || x === null;

  let decoder;
  const getDecoder = () =>
    decoder || (decoder = new TextDecoder("utf-8", { ignoreBOM: true, fatal: false }));
  const getEncoder = () => globalThis.__rt._getEncoder();

  const wbgRt = () => globalThis.__wbg_rt || {};

  // Reads a byte slice from linear memory, synthetic `_addrToBuf`, or a handle.
  const readBytes = (ptr, len) => {
    const n = len >>> 0;
    if (n === 0) return new Uint8Array(0);
    const p = ptr >>> 0;
    if ((p & 0x80000000) !== 0) {
      const slot = globalThis.__rt.from_handle(p);
      if (slot && typeof slot === "object" && slot.buf) {
        const out = new Uint8Array(n);
        const off = slot.off | 0;
        for (let i = 0; i < n; i++) out[i] = slot.buf[off + i] & 0xff;
        return out;
      }
    }
    if (p >= globalThis.__rt._ADDR_BASE) {
      const base = (p & ~4095) >>> 0;
      const buf = globalThis.__rt._addrToBuf.get(base);
      if (buf !== undefined) {
        const off = p - base;
        if (buf instanceof Uint8Array) return buf.subarray(off, off + n);
        const out = new Uint8Array(n);
        for (let i = 0; i < n; i++) out[i] = buf[off + i] & 0xff;
        return out;
      }
    }
    return globalThis.__rt.U8.subarray(p, p + n);
  };

  const readString = (ptr, len) => getDecoder().decode(readBytes(ptr, len));

  const writeBytes = (bytes) => {
    const n = bytes.length >>> 0;
    if (n === 0) return [0, 0];
    const ptr = globalThis.__rt.lin_alloc(n, 1);
    globalThis.__rt.U8.set(bytes, ptr);
    return [ptr, n];
  };

  const writeString = (str) => writeBytes(getEncoder().encode(String(str)));

  // -------------------------------------------------------------------------
  // Descriptor stream parser
  // -------------------------------------------------------------------------
  let descBuf = [];
  const captureDesc = (fn) => {
    const prev = descBuf;
    descBuf = [];
    try {
      fn();
      return descBuf;
    } finally {
      descBuf = prev;
    }
  };

  const parseDesc = (buf, st) => {
    const next = () => buf[st.i++];
    const readName = () => {
      const len = next();
      let s = "";
      for (let k = 0; k < len; k++) s += String.fromCharCode(next());
      return s;
    };
    const tag = next();
    switch (tag) {
      case T.I8: case T.U8: case T.I16: case T.U16: case T.I32: case T.U32:
      case T.I64: case T.U64: case T.I64_AS_F64: case T.U64_AS_F64:
      case T.I128: case T.U128: case T.F32: case T.F64:
      case T.BOOLEAN: case T.CHAR: case T.STRING: case T.CACHED_STRING:
      case T.EXTERNREF: case T.UNIT: case T.NONNULL: case T.RAW_POINTER:
        return { tag };
      case T.NAMED_EXTERNREF:
      case T.RUST_STRUCT:
        return { tag, name: readName() };
      case T.ENUM:
        return { tag, hole: next() };
      case T.STRING_ENUM: {
        const name = readName();
        const count = next();
        const crateId = readName();
        const modHash = next();
        return { tag, name, count, invalid: count, hole: count + 1, crateId, modHash };
      }
      case T.DYNAMIC_UNION: {
        const name = readName();
        const crateId = readName();
        const modHash = next();
        const n = next();
        const variants = [];
        for (let k = 0; k < n; k++) variants.push(parseDesc(buf, st));
        return { tag, name, variants, crateId, modHash };
      }
      case T.REF:
      case T.REFMUT:
      case T.LONGREF:
      case T.SLICE:
      case T.VECTOR:
      case T.OPTIONAL:
      case T.NULLABLE:
      case T.RESULT:
      case T.CLAMPED:
        return { tag, inner: parseDesc(buf, st) };
      case T.SEQ_MODE: {
        const mode = next();
        return { tag, mode, inner: parseDesc(buf, st) };
      }
      case T.FUNCTION: {
        const shimIdx = next();
        const argc = next();
        const args = [];
        for (let k = 0; k < argc; k++) args.push(parseDesc(buf, st));
        const ret = parseDesc(buf, st);
        const innerRet = st.i < buf.length ? parseDesc(buf, st) : ret;
        return { tag, shimIdx, args, ret, innerRet };
      }
      case T.CLOSURE: {
        const owned = next() !== 0;
        const mutable = next() !== 0;
        const fn = parseDesc(buf, st);
        return { tag, owned, mutable, fn };
      }
      default:
        return { tag };
    }
  };

  const parseFnDesc = (buf) => parseDesc(buf, { i: 0 });

  // -------------------------------------------------------------------------
  // ABI marshalling (4-primitive WasmAbi <-> JS values)
  // -------------------------------------------------------------------------
  const exportedClasses = new Map();
  const closureRegistry =
    typeof FinalizationRegistry !== "undefined"
      ? new FinalizationRegistry((state) => {
          if (state.a !== 0 && wbgRt().destroy_closure) {
            const a = state.a;
            const b = state.b;
            state.a = 0;
            wbgRt().destroy_closure(a, b);
          }
        })
      : null;

  const makeClosure = (desc, a, b) => {
    const state = { a: a >>> 0, b: b >>> 0, cnt: 1 };
    const invokeFn = globalThis.__rt.from_handle(desc.fn.shimIdx >>> 0);
    const argDescs = desc.fn.args;
    const retDesc = desc.fn.ret;
    const real = (...jsArgs) => {
      state.cnt++;
      const a0 = state.a;
      if (desc.mutable) state.a = 0;
      try {
        if (a0 === 0) {
          throw new Error("closure invoked recursively or after being dropped");
        }
        const flat = [a0, state.b];
        for (let i = 0; i < argDescs.length; i++) {
          const p = encodeToWasm(argDescs[i], jsArgs[i]);
          flat.push(p[0], p[1], p[2], p[3]);
        }
        const raw = invokeFn(...flat);
        return decodeRet(retDesc, raw);
      } finally {
        if (--state.cnt === 0) {
          if (desc.owned && a0 !== 0 && wbgRt().destroy_closure) {
            wbgRt().destroy_closure(a0, state.b);
          }
        } else {
          state.a = a0;
        }
      }
    };
    real._wbg_cb_unref = () => {
      if (--state.cnt === 0) {
        const a0 = state.a;
        state.a = 0;
        if (desc.owned && a0 !== 0 && wbgRt().destroy_closure) {
          wbgRt().destroy_closure(a0, state.b);
        }
      }
    };
    if (desc.owned && closureRegistry) {
      closureRegistry.register(real, state, real);
    }
    return real;
  };

  const readTypedSlice = (elemTag, ptr, len, writebacks) => {
    const n = len >>> 0;
    const stride = elemByteSize(elemTag);
    const total = n * stride;
    if (writebacks && total > 0) {
      const p = ptr >>> 0;
      const viewOf = (ab, byteOff) => {
        if (elemTag === T.U8) return new Uint8Array(ab, byteOff, n);
        if (elemTag === T.I8) return new Int8Array(ab, byteOff, n);
        if (elemTag === T.U16) return new Uint16Array(ab, byteOff, n);
        if (elemTag === T.I16) return new Int16Array(ab, byteOff, n);
        if (elemTag === T.U32) return new Uint32Array(ab, byteOff, n);
        if (elemTag === T.I32) return new Int32Array(ab, byteOff, n);
        if (elemTag === T.F32) return new Float32Array(ab, byteOff, n);
        if (elemTag === T.F64) return new Float64Array(ab, byteOff, n);
        return new Uint8Array(ab, byteOff, total);
      };
      if ((p & 0x80000000) === 0 && p < globalThis.__rt._ADDR_BASE) {
        return viewOf(globalThis.__rt.U8.buffer, p);
      }
      let targetBuf = null;
      let targetOff = 0;
      if ((p & 0x80000000) !== 0) {
        const slot = globalThis.__rt.from_handle(p);
        if (slot && typeof slot === "object" && slot.buf) {
          targetBuf = slot.buf;
          targetOff = slot.off | 0;
        }
      } else {
        const base = (p & ~4095) >>> 0;
        const b = globalThis.__rt._addrToBuf.get(base);
        if (b !== undefined) {
          targetBuf = b;
          targetOff = p - base;
        }
      }
      const scratch = new Uint8Array(readBytes(ptr, total));
      const view = viewOf(scratch.buffer, scratch.byteOffset);
      if (targetBuf !== null) {
        writebacks.push(() => {
          if (targetBuf instanceof Uint8Array) {
            targetBuf.set(scratch, targetOff);
          } else {
            for (let i = 0; i < total; i++) targetBuf[targetOff + i] = scratch[i];
          }
        });
      }
      return view;
    }
    const bytes = readBytes(ptr, total);
    if (elemTag === T.U8) return new Uint8Array(bytes);
    if (elemTag === T.I8) return new Int8Array(bytes.buffer, bytes.byteOffset, n);
    if (elemTag === T.U16) return new Uint16Array(bytes.buffer, bytes.byteOffset, n);
    if (elemTag === T.I16) return new Int16Array(bytes.buffer, bytes.byteOffset, n);
    if (elemTag === T.U32) return new Uint32Array(bytes.buffer, bytes.byteOffset, n);
    if (elemTag === T.I32) return new Int32Array(bytes.buffer, bytes.byteOffset, n);
    if (elemTag === T.F32) return new Float32Array(bytes.buffer, bytes.byteOffset, n);
    if (elemTag === T.F64) return new Float64Array(bytes.buffer, bytes.byteOffset, n);
    return bytes;
  };

  const elemByteSize = (tag) => {
    switch (tag) {
      case T.I8: case T.U8: return 1;
      case T.I16: case T.U16: return 2;
      case T.I32: case T.U32: case T.F32: return 4;
      case T.I64: case T.U64: case T.F64: return 8;
      default: return 1;
    }
  };

  const decodeFromWasm = (desc, p1, p2, p3, p4, writebacks) => {
    if (!desc) return undefined;
    switch (desc.tag) {
      case T.UNIT:
        return undefined;
      case T.I8: case T.I16: case T.I32:
        return p1 | 0;
      case T.U8: case T.U16: case T.U32:
      case T.ENUM: case T.RAW_POINTER: case T.NONNULL:
        return p1 >>> 0;
      case T.I64: case T.U64:
        return typeof p1 === "bigint" ? p1 : BigInt(p1 || 0);
      case T.I64_AS_F64: case T.U64_AS_F64: case T.F32: case T.F64:
        return Number(p1);
      case T.BOOLEAN:
        return p1 !== 0;
      case T.CHAR:
        return String.fromCodePoint(p1 >>> 0);
      case T.STRING:
      case T.CACHED_STRING:
        return readString(p1, p2);
      case T.EXTERNREF:
      case T.NAMED_EXTERNREF:
        return takeObject(p1 >>> 0);
      case T.REF:
      case T.REFMUT:
      case T.LONGREF:
        if (desc.inner.tag === T.EXTERNREF || desc.inner.tag === T.NAMED_EXTERNREF) {
          return getObject(p1 >>> 0);
        }
        if (desc.tag === T.REFMUT && (desc.inner.tag === T.SLICE || desc.inner.tag === T.VECTOR)) {
          return readTypedSlice(desc.inner.inner.tag, p1, p2, writebacks);
        }
        return decodeFromWasm(desc.inner, p1, p2, p3, p4, writebacks);
      case T.SLICE:
      case T.VECTOR:
        return readTypedSlice(desc.inner.tag, p1, p2);
      case T.CLAMPED:
        return new Uint8ClampedArray(readBytes(p1, p2));
      case T.SEQ_MODE:
        return decodeFromWasm(desc.inner, p1, p2, p3, p4);
      case T.CLOSURE:
        return makeClosure(desc, p1, p2);
      case T.STRING_ENUM: {
        const idx = p1 >>> 0;
        if (idx >= desc.count) return undefined;
        const vals = (globalThis.__wbg_string_enums || {})[desc.name];
        return vals ? vals[idx] : idx;
      }
      case T.RUST_STRUCT: {
        const ptr = p1 >>> 0;
        const Ctor = exportedClasses.get(desc.name);
        return Ctor ? Ctor.__wrap(ptr) : { __wbg_ptr: ptr };
      }
      case T.OPTIONAL:
      case T.NULLABLE: {
        const inner = desc.inner;
        const deref =
          inner.tag === T.REF || inner.tag === T.REFMUT || inner.tag === T.LONGREF
            ? inner.inner
            : inner;
        if (deref.tag === T.STRING || deref.tag === T.CACHED_STRING) {
          return (p1 >>> 0) === 0 ? undefined : readString(p1, p2);
        }
        if (deref.tag === T.SLICE || deref.tag === T.VECTOR) {
          return (p1 >>> 0) === 0 ? undefined : readTypedSlice(deref.inner.tag, p1, p2);
        }
        if (deref.tag === T.CLAMPED) {
          return (p1 >>> 0) === 0 ? undefined : new Uint8ClampedArray(readBytes(p1, p2));
        }
        if (inner.tag === T.EXTERNREF || inner.tag === T.NAMED_EXTERNREF) {
          return (p1 >>> 0) === 0 ? undefined : takeObject(p1 >>> 0);
        }
        if (
          (inner.tag === T.REF || inner.tag === T.REFMUT || inner.tag === T.LONGREF) &&
          (inner.inner.tag === T.EXTERNREF || inner.inner.tag === T.NAMED_EXTERNREF)
        ) {
          return (p1 >>> 0) === 0 ? undefined : getObject(p1 >>> 0);
        }
        if (inner.tag === T.BOOLEAN) {
          return p1 === 0xffffff || p1 === 2 ? undefined : p1 !== 0;
        }
        if (
          inner.tag === T.I32 || inner.tag === T.U32 || inner.tag === T.F32 ||
          inner.tag === T.I8 || inner.tag === T.U8 || inner.tag === T.I16 || inner.tag === T.U16
        ) {
          if (p1 === F64_OPT_NONE || p1 === F64_OPT_NULL) return undefined;
          return p1;
        }
        if (inner.tag === T.F64) {
          return p1 === 0 ? undefined : p2;
        }
        if (inner.tag === T.STRING_ENUM) {
          const idx = p1 >>> 0;
          if (idx >= inner.count) return undefined;
          const vals = (globalThis.__wbg_string_enums || {})[inner.name];
          return vals ? vals[idx] : idx;
        }
        if (inner.tag === T.RUST_STRUCT) {
          return (p1 >>> 0) === 0 ? undefined : decodeFromWasm(inner, p1, p2, p3, p4);
        }
        return p1 === 0 ? undefined : decodeFromWasm(inner, p2, p3, p4, 0);
      }
      case T.RESULT: {
        if (p4) {
          throw takeObject(p3 >>> 0);
        }
        return decodeFromWasm(desc.inner, p1, p2, p3, p4);
      }
      default:
        return p1;
    }
  };

  const decodeRet = (desc, raw) => {
    if (!desc || desc.tag === T.UNIT) return undefined;
    if (raw && typeof raw === "object" && "prim1" in raw) {
      return decodeFromWasm(desc, raw.prim1, raw.prim2, raw.prim3, raw.prim4);
    }
    return decodeFromWasm(desc, raw, undefined, undefined, undefined);
  };

  const encodeToWasm = (desc, val) => {
    if (!desc || desc.tag === T.UNIT) return [undefined, undefined, undefined, undefined];
    switch (desc.tag) {
      case T.I8: case T.I16: case T.I32:
        return [val | 0, undefined, undefined, undefined];
      case T.U8: case T.U16: case T.U32:
      case T.ENUM: case T.RAW_POINTER: case T.NONNULL:
        return [val >>> 0, undefined, undefined, undefined];
      case T.I64: case T.U64:
        return [typeof val === "bigint" ? val : BigInt(val || 0), undefined, undefined, undefined];
      case T.I64_AS_F64: case T.U64_AS_F64: case T.F32: case T.F64:
        return [Number(val), undefined, undefined, undefined];
      case T.BOOLEAN:
        return [val ? 1 : 0, undefined, undefined, undefined];
      case T.CHAR:
        return [typeof val === "string" ? val.codePointAt(0) >>> 0 : val >>> 0, undefined, undefined, undefined];
      case T.STRING:
      case T.CACHED_STRING: {
        const [ptr, len] = writeString(val);
        return [ptr, len, undefined, undefined];
      }
      case T.EXTERNREF:
      case T.NAMED_EXTERNREF:
        return [addHeapObject(val), undefined, undefined, undefined];
      case T.REF:
      case T.REFMUT:
      case T.LONGREF:
        return encodeToWasm(desc.inner, val);
      case T.SLICE:
      case T.VECTOR: {
        const bytes =
          val instanceof Uint8Array
            ? val
            : ArrayBuffer.isView(val)
              ? new Uint8Array(val.buffer, val.byteOffset, val.byteLength)
              : new Uint8Array(val || 0);
        const [ptr, len] = writeBytes(bytes);
        return [ptr, len / elemByteSize(desc.inner.tag), undefined, undefined];
      }
      case T.SEQ_MODE:
        return encodeToWasm(desc.inner, val);
      case T.STRING_ENUM: {
        const vals = (globalThis.__wbg_string_enums || {})[desc.name];
        const idx = vals ? vals.indexOf(val) : -1;
        return [idx >= 0 ? idx : desc.invalid, undefined, undefined, undefined];
      }
      case T.RUST_STRUCT:
        return [val ? val.__wbg_ptr >>> 0 : 0, undefined, undefined, undefined];
      case T.OPTIONAL:
      case T.NULLABLE: {
        const inner = desc.inner;
        const deref =
          inner.tag === T.REF || inner.tag === T.REFMUT || inner.tag === T.LONGREF
            ? inner.inner
            : inner;
        if (deref.tag === T.STRING || deref.tag === T.CACHED_STRING) {
          if (isLikeNone(val)) return [0, 0, undefined, undefined];
          const [ptr, len] = writeString(val);
          return [ptr, len, undefined, undefined];
        }
        if (inner.tag === T.EXTERNREF || inner.tag === T.NAMED_EXTERNREF) {
          return [isLikeNone(val) ? 0 : addHeapObject(val), undefined, undefined, undefined];
        }
        if (inner.tag === T.BOOLEAN) {
          return [isLikeNone(val) ? 0xffffff : (val ? 1 : 0), undefined, undefined, undefined];
        }
        if (
          inner.tag === T.I32 || inner.tag === T.U32 || inner.tag === T.F32 ||
          inner.tag === T.I8 || inner.tag === T.U8 || inner.tag === T.I16 || inner.tag === T.U16
        ) {
          return [
            val === undefined ? F64_OPT_NONE : val === null ? F64_OPT_NULL : Number(val),
            undefined, undefined, undefined,
          ];
        }
        if (inner.tag === T.F64) {
          return isLikeNone(val) ? [0, 0, undefined, undefined] : [1, Number(val), undefined, undefined];
        }
        if (inner.tag === T.STRING_ENUM) {
          if (isLikeNone(val)) return [inner.hole, undefined, undefined, undefined];
          const vals = (globalThis.__wbg_string_enums || {})[inner.name];
          const idx = vals ? vals.indexOf(val) : -1;
          return [idx >= 0 ? idx : inner.invalid, undefined, undefined, undefined];
        }
        if (isLikeNone(val)) return [0, 0, undefined, undefined];
        return encodeToWasm(inner, val);
      }
      default:
        return [val, undefined, undefined, undefined];
    }
  };

  const toWasmRet = (p) => ({ prim1: p[0], prim2: p[1], prim3: p[2], prim4: p[3] });
  const pushDesc = (v) => { descBuf.push(v); };
  const drainDescBuf = () => {
    const buf = descBuf;
    descBuf = [];
    return buf;
  };

  const needsWritebacks = (d) =>
    !!d && (
      (d.tag === T.REFMUT && d.inner && (d.inner.tag === T.SLICE || d.inner.tag === T.VECTOR)) ||
      (d.tag === T.SEQ_MODE && needsWritebacks(d.inner))
    );

  // Pre-compiles a descriptor into a monomorphic decoder closure (zero switch dispatch on hot calls).
  const compileDecoder = (desc) => {
    if (!desc || desc.tag === T.UNIT) return () => undefined;
    switch (desc.tag) {
      case T.I8: case T.I16: case T.I32: return (p1) => p1 | 0;
      case T.U8: case T.U16: case T.U32: case T.ENUM: case T.RAW_POINTER: case T.NONNULL:
        return (p1) => p1 >>> 0;
      case T.I64: case T.U64: return (p1) => (typeof p1 === "bigint" ? p1 : BigInt(p1 || 0));
      case T.I64_AS_F64: case T.U64_AS_F64: case T.F32: case T.F64: return (p1) => Number(p1);
      case T.BOOLEAN: return (p1) => p1 !== 0;
      case T.CHAR: return (p1) => String.fromCodePoint(p1 >>> 0);
      case T.STRING: case T.CACHED_STRING: return readString;
      case T.EXTERNREF: case T.NAMED_EXTERNREF: return (p1) => takeObject(p1 >>> 0);
      case T.REF: case T.REFMUT: case T.LONGREF:
        return (desc.inner.tag === T.EXTERNREF || desc.inner.tag === T.NAMED_EXTERNREF)
          ? (p1) => getObject(p1 >>> 0)
          : compileDecoder(desc.inner);
      case T.SEQ_MODE: return compileDecoder(desc.inner);
      case T.OPTIONAL: case T.NULLABLE: {
        const inn = desc.inner;
        const d = (inn.tag === T.REF || inn.tag === T.REFMUT || inn.tag === T.LONGREF) ? inn.inner : inn;
        if (d.tag === T.STRING || d.tag === T.CACHED_STRING) {
          return (p1, p2) => ((p1 >>> 0) === 0 ? undefined : readString(p1, p2));
        }
        if (inn.tag === T.EXTERNREF || inn.tag === T.NAMED_EXTERNREF) {
          return (p1) => ((p1 >>> 0) === 0 ? undefined : takeObject(p1 >>> 0));
        }
        if (d !== inn && (d.tag === T.EXTERNREF || d.tag === T.NAMED_EXTERNREF)) {
          return (p1) => ((p1 >>> 0) === 0 ? undefined : getObject(p1 >>> 0));
        }
        if (inn.tag === T.BOOLEAN) return (p1) => (p1 === 0xffffff || p1 === 2 ? undefined : p1 !== 0);
        return (p1, p2, p3, p4) => decodeFromWasm(desc, p1, p2, p3, p4);
      }
      default: return (p1, p2, p3, p4) => decodeFromWasm(desc, p1, p2, p3, p4);
    }
  };

  // Pre-compiles a return descriptor into a direct `{ prim1..4 }` encoder (zero temp array alloc).
  const ret1 = (prim1) => ({ prim1, prim2: undefined, prim3: undefined, prim4: undefined });
  const ret2 = (prim1, prim2) => ({ prim1, prim2, prim3: undefined, prim4: undefined });
  const compileRetEncoder = (desc) => {
    if (!desc || desc.tag === T.UNIT) return null;
    switch (desc.tag) {
      case T.I8: case T.I16: case T.I32: return (v) => ret1(v | 0);
      case T.U8: case T.U16: case T.U32: case T.ENUM: case T.RAW_POINTER: case T.NONNULL:
        return (v) => ret1(v >>> 0);
      case T.I64_AS_F64: case T.U64_AS_F64: case T.F32: case T.F64: return (v) => ret1(Number(v));
      case T.BOOLEAN: return (v) => ret1(v ? 1 : 0);
      case T.EXTERNREF: case T.NAMED_EXTERNREF: return (v) => ret1(addHeapObject(v));
      case T.STRING: case T.CACHED_STRING: return (v) => { const [p, l] = writeString(v); return ret2(p, l); };
      case T.OPTIONAL: case T.NULLABLE: {
        const inn = desc.inner;
        const d = (inn.tag === T.REF || inn.tag === T.REFMUT || inn.tag === T.LONGREF) ? inn.inner : inn;
        if (inn.tag === T.EXTERNREF || inn.tag === T.NAMED_EXTERNREF) {
          return (v) => ret1(isLikeNone(v) ? 0 : addHeapObject(v));
        }
        if (d.tag === T.STRING || d.tag === T.CACHED_STRING) {
          return (v) => { if (isLikeNone(v)) return ret2(0, 0); const [p, l] = writeString(v); return ret2(p, l); };
        }
        return (v) => toWasmRet(encodeToWasm(desc, v));
      }
      default: return (v) => toWasmRet(encodeToWasm(desc, v));
    }
  };

  globalThis.__rt._wbg = {
    JSIDX_UNDEFINED,
    T,
    getObject,
    takeObject,
    addHeapObject,
    readString,
    writeString,
    readBytes,
    wbgRt,
    exportedClasses,
    captureDesc,
    drainDescBuf,
    pushDesc,
    parseDesc,
    parseFnDesc,
    decodeFromWasm,
    decodeRet,
    encodeToWasm,
    toWasmRet,
    needsWritebacks,
    compileDecoder,
    compileRetEncoder,
  };
})();
