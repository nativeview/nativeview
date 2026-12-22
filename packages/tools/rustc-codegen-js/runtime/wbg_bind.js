// Zero-WASM wasm-bindgen import binder and export wrapper (`__rt.initWbg()`).
//
// Depends on `runtime/wbg.js` (`globalThis.__rt._wbg`) for the externref heap,
// descriptor parser, and 4-primitive ABI marshalling.

(() => {
  const w = globalThis.__rt._wbg;
  const {
    JSIDX_UNDEFINED, T, getObject, takeObject, addHeapObject,
    readString, writeString, readBytes, wbgRt, exportedClasses,
    captureDesc, drainDescBuf, pushDesc, parseDesc, parseFnDesc,
    decodeFromWasm, decodeRet, encodeToWasm, toWasmRet,
  } = w;

  // -------------------------------------------------------------------------
  // Core wasm-bindgen intrinsics
  // -------------------------------------------------------------------------
  globalThis.__rt.__wbindgen_object_clone_ref = (idx) => addHeapObject(getObject(idx >>> 0));
  globalThis.__rt.__wbindgen_object_drop_ref = (idx) => { takeObject(idx >>> 0); };
  globalThis.__rt.__wbindgen_describe = (v) => { pushDesc(v >>> 0); };

  // Dynamic wbg_cast / generic import handler (powers Closure::new, JsValue::from_str, etc.).
  globalThis.__rt.__wbindgen_describe_generic_import = (_fn, prims) => {
    const buf = drainDescBuf();
    // Stream layout: [key_len, ...key_chars, FUNCTION, 0, 1, From, To, To]
    const st = { i: 0 };
    const keyLen = buf[st.i++] || 0;
    st.i += keyLen;
    const fnDesc = parseDesc(buf, st);
    const fromDesc = fnDesc.args[0];
    const toDesc = fnDesc.ret;
    const jsVal = decodeFromWasm(fromDesc, prims[0], prims[1], prims[2], prims[3]);
    return toWasmRet(encodeToWasm(toDesc, jsVal));
  };

  // Evaluates an `inline_js` ES module snippet into a plain namespace object.
  const evalInlineJs = (src) => {
    const names = [];
    const body = src
      .replace(/\bexport\s+(async\s+)?function\s+([A-Za-z_$][\w$]*)/g, (_, a, n) => {
        names.push(n);
        return (a || "") + "function " + n;
      })
      .replace(/\bexport\s+class\s+([A-Za-z_$][\w$]*)/g, (_, n) => {
        names.push(n);
        return "class " + n;
      })
      .replace(/\bexport\s+(const|let|var)\s+([A-Za-z_$][\w$]*)/g, (_, kw, n) => {
        names.push(n);
        return kw + " " + n;
      });
    const retObj = names.length ? "return { " + names.join(", ") + " };" : "return {};";
    return new Function(body + "\n" + retObj)();
  };

  const resolveNs = (base, ns) => {
    let cur = base;
    if (ns) {
      for (const seg of ns) {
        if (cur == null) return undefined;
        cur = cur[seg];
      }
    }
    return cur;
  };

  const bindIntrinsic = (shim) => {
    if (shim.startsWith("__wbg___wbindgen_is_undefined_")) {
      return (idx) => toWasmRet([getObject(idx >>> 0) === undefined ? 1 : 0]);
    }
    if (shim.startsWith("__wbg___wbindgen_is_null_")) {
      return (idx) => toWasmRet([getObject(idx >>> 0) === null ? 1 : 0]);
    }
    if (shim.startsWith("__wbg___wbindgen_is_falsy_")) {
      return (idx) => toWasmRet([!getObject(idx >>> 0) ? 1 : 0]);
    }
    if (shim.startsWith("__wbg___wbindgen_is_string_")) {
      return (idx) => toWasmRet([typeof getObject(idx >>> 0) === "string" ? 1 : 0]);
    }
    if (shim.startsWith("__wbg___wbindgen_is_object_")) {
      return (idx) => {
        const v = getObject(idx >>> 0);
        return toWasmRet([typeof v === "object" && v !== null ? 1 : 0]);
      };
    }
    if (shim.startsWith("__wbg___wbindgen_is_function_")) {
      return (idx) => toWasmRet([typeof getObject(idx >>> 0) === "function" ? 1 : 0]);
    }
    if (shim.startsWith("__wbg___wbindgen_is_symbol_")) {
      return (idx) => toWasmRet([typeof getObject(idx >>> 0) === "symbol" ? 1 : 0]);
    }
    if (shim.startsWith("__wbg___wbindgen_is_bigint_")) {
      return (idx) => toWasmRet([typeof getObject(idx >>> 0) === "bigint" ? 1 : 0]);
    }
    if (shim.startsWith("__wbg___wbindgen_jsval_eq_")) {
      return (a, _a2, _a3, _a4, b) => toWasmRet([getObject(a >>> 0) === getObject(b >>> 0) ? 1 : 0]);
    }
    if (shim.startsWith("__wbg___wbindgen_jsval_loose_eq_")) {
      return (a, _a2, _a3, _a4, b) => toWasmRet([getObject(a >>> 0) == getObject(b >>> 0) ? 1 : 0]);
    }
    if (shim.startsWith("__wbg___wbindgen_boolean_get_")) {
      return (idx) => {
        const v = getObject(idx >>> 0);
        return toWasmRet([typeof v === "boolean" ? (v ? 1 : 0) : 2]);
      };
    }
    if (shim.startsWith("__wbg___wbindgen_number_get_")) {
      return (retPtr, _r2, _r3, _r4, idx) => {
        const v = getObject(idx >>> 0);
        const dv = globalThis.__rt.DV;
        const ok = typeof v === "number";
        dv.setFloat64((retPtr >>> 0) + 8, ok ? v : 0, true);
        dv.setInt32(retPtr >>> 0, ok ? 1 : 0, true);
      };
    }
    if (shim.startsWith("__wbg___wbindgen_string_get_")) {
      return (retPtr, _r2, _r3, _r4, idx) => {
        const v = getObject(idx >>> 0);
        const dv = globalThis.__rt.DV;
        if (typeof v !== "string") {
          dv.setInt32((retPtr >>> 0) + 4, 0, true);
          dv.setInt32(retPtr >>> 0, 0, true);
          return;
        }
        const [ptr, len] = writeString(v);
        dv.setInt32((retPtr >>> 0) + 4, len, true);
        dv.setInt32(retPtr >>> 0, ptr, true);
      };
    }
    if (shim.startsWith("__wbg___wbindgen_throw_")) {
      return (ptr, len) => {
        throw new Error(readString(ptr, len));
      };
    }
    if (shim.startsWith("__wbg___wbindgen_rethrow_")) {
      return (idx) => {
        throw takeObject(idx >>> 0);
      };
    }
    if (shim.startsWith("__wbg___wbindgen_debug_string_")) {
      return (retPtr, _r2, _r3, _r4, idx) => {
        const [ptr, len] = writeString(String(getObject(idx >>> 0)));
        const dv = globalThis.__rt.DV;
        dv.setInt32((retPtr >>> 0) + 4, len, true);
        dv.setInt32(retPtr >>> 0, ptr, true);
      };
    }
    if (shim.startsWith("__wbg___wbindgen_copy_to_typed_array_")) {
      return (ptr, len, _a3, _a4, arrIdx) => {
        new Uint8Array(getObject(arrIdx >>> 0).buffer).set(readBytes(ptr, len));
      };
    }
    if (shim.startsWith("__wbg__wbg_cb_unref_")) {
      return (idx) => {
        const fn = takeObject(idx >>> 0);
        if (fn && typeof fn._wbg_cb_unref === "function") fn._wbg_cb_unref();
      };
    }
    if (shim.startsWith("__wbg_static_accessor_WINDOW_")) {
      return () => toWasmRet([typeof window === "undefined" ? JSIDX_UNDEFINED : addHeapObject(window)]);
    }
    if (shim.startsWith("__wbg_static_accessor_GLOBAL_")) {
      return () => toWasmRet([typeof global === "undefined" ? JSIDX_UNDEFINED : addHeapObject(global)]);
    }
    if (shim.startsWith("__wbg_static_accessor_GLOBAL_THIS_")) {
      return () => toWasmRet([typeof globalThis === "undefined" ? JSIDX_UNDEFINED : addHeapObject(globalThis)]);
    }
    if (shim.startsWith("__wbg_static_accessor_SELF_")) {
      return () => toWasmRet([typeof self === "undefined" ? JSIDX_UNDEFINED : addHeapObject(self)]);
    }
    return null;
  };

  const bindImport = (imp, inlineMods) => {
    const intrinsic = bindIntrinsic(imp.shim);
    if (intrinsic) return intrinsic;

    const modBase =
      imp.module && imp.module.inline !== undefined
        ? inlineMods[imp.module.inline]
        : globalThis;

    if (imp.kind === "string") {
      return () => toWasmRet([addHeapObject(imp.value)]);
    }
    if (imp.kind === "type") {
      return (idx) => {
        const obj = getObject(idx >>> 0);
        const Ctor = resolveNs(modBase, imp.ns)?.[imp.name];
        let ok = false;
        try {
          ok = typeof Ctor === "function" && obj instanceof Ctor;
        } catch (_) {
          ok = false;
        }
        return toWasmRet([ok ? 1 : 0]);
      };
    }
    if (imp.kind === "static") {
      const fnDesc = imp.desc ? parseFnDesc(captureDesc(imp.desc)) : null;
      const retDesc = fnDesc ? fnDesc.ret : { tag: T.EXTERNREF };
      return () => {
        const val = resolveNs(modBase, imp.ns)?.[imp.name];
        return toWasmRet(encodeToWasm(retDesc, val));
      };
    }

    const fnDesc = imp.desc ? parseFnDesc(captureDesc(imp.desc)) : null;
    const argDescs = fnDesc ? fnDesc.args : [];
    const retDesc = fnDesc ? fnDesc.ret : { tag: T.UNIT };

    const invoke = (...rawArgs) => {
      const jsArgs = new Array(argDescs.length);
      for (let i = 0; i < argDescs.length; i++) {
        const b = i * 4;
        jsArgs[i] = decodeFromWasm(argDescs[i], rawArgs[b], rawArgs[b + 1], rawArgs[b + 2], rawArgs[b + 3]);
      }
      let res;
      if (imp.op === "constructor") {
        const Ctor = resolveNs(modBase, imp.ns)?.[imp.class];
        res = new Ctor(...jsArgs);
      } else if (imp.op === "getter") {
        if (imp.is_static) {
          res = resolveNs(modBase, imp.ns)?.[imp.class]?.[imp.prop];
        } else {
          res = jsArgs[0][imp.prop];
        }
      } else if (imp.op === "setter") {
        if (imp.is_static) {
          resolveNs(modBase, imp.ns)[imp.class][imp.prop] = jsArgs[0];
        } else {
          jsArgs[0][imp.prop] = jsArgs[1];
        }
      } else if (imp.op === "idx_get") {
        res = jsArgs[0][jsArgs[1]];
      } else if (imp.op === "idx_set") {
        jsArgs[0][jsArgs[1]] = jsArgs[2];
      } else if (imp.op === "idx_del") {
        delete jsArgs[0][jsArgs[1]];
      } else if (imp.op === "method" || imp.op === "method_this") {
        if (imp.is_static) {
          const target = resolveNs(modBase, imp.ns)?.[imp.class];
          res = target[imp.name](...jsArgs);
        } else {
          const self = jsArgs[0];
          const fn = self[imp.name];
          res = fn.apply(self, jsArgs.slice(1));
        }
      } else {
        const fn = resolveNs(modBase, imp.ns)?.[imp.name];
        res = fn(...jsArgs);
      }
      if (retDesc.tag === T.UNIT) return undefined;
      return toWasmRet(encodeToWasm(retDesc, res));
    };

    if (!imp.catch) return invoke;
    return (...rawArgs) => {
      try {
        return invoke(...rawArgs);
      } catch (e) {
        if (wbgRt().exn_store) wbgRt().exn_store(addHeapObject(e));
        return toWasmRet([0, 0, 0, 0]);
      }
    };
  };

  const wrapExportFn = (exp, isMethod) => {
    const fnDesc = exp.desc ? parseFnDesc(captureDesc(exp.desc)) : null;
    const argDescs = fnDesc ? (isMethod ? fnDesc.args.slice(1) : fnDesc.args) : [];
    const retDesc = fnDesc ? fnDesc.ret : { tag: T.UNIT };
    return function (...jsArgs) {
      const flat = isMethod ? [this.__wbg_ptr >>> 0] : [];
      for (let i = 0; i < argDescs.length; i++) {
        const p = encodeToWasm(argDescs[i], jsArgs[i]);
        flat.push(p[0], p[1], p[2], p[3]);
      }
      const raw = exp.fn(...flat);
      return decodeRet(retDesc, raw);
    };
  };

  globalThis.__rt.initWbg = () => {
    const programs = globalThis.__wbg_programs || [];
    const exports = {};
    for (const prog of programs) {
      const inlineMods = (prog.inline_js || []).map(evalInlineJs);
      for (const imp of prog.imports || []) {
        globalThis.__rt[imp.shim] = bindImport(imp, inlineMods);
      }
      for (const exp of prog.exports || []) {
        if (!exp.fn) continue;
        if (exp.class) {
          let Cls = exportedClasses.get(exp.class);
          if (!Cls) {
            const freeFn = exp.free;
            Cls = class {
              static __wrap(ptr) {
                const obj = Object.create(Cls.prototype);
                obj.__wbg_ptr = ptr >>> 0;
                return obj;
              }
              free() {
                const ptr = this.__wbg_ptr;
                this.__wbg_ptr = 0;
                if (ptr !== 0 && freeFn) freeFn(ptr);
              }
            };
            Object.defineProperty(Cls, "name", { value: exp.class });
            exportedClasses.set(exp.class, Cls);
            exports[exp.class] = Cls;
          }
          Cls.prototype[exp.name] = wrapExportFn(exp, true);
        } else {
          exports[exp.name] = wrapExportFn(exp, false);
        }
      }
    }
    globalThis.__wbg_exports = exports;
    return exports;
  };
})();
