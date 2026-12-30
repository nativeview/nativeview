// Zero-WASM wasm-bindgen import binder and export wrapper (`__rt.initWbg()`).
//
// Depends on `runtime/wbg.js` (`globalThis.__rt._wbg`) for the externref heap,
// descriptor parser, and 4-primitive ABI marshalling.

(() => {
  const w = globalThis.__rt._wbg;
  const {
    JSIDX_UNDEFINED, T, getObject, takeObject, addHeapObject,
    readString, writeString, readBytes, lend, wbgRt, exportedClasses,
    captureDesc, drainDescBuf, pushDesc, parseDesc, parseFnDesc,
    decodeFromWasm, decodeRet, encodeToWasm, toWasmRet,
    needsWritebacks, compileDecoder, compileRetEncoder,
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

  // Evaluates an `inline_js` or `local_modules` ES module snippet into a plain namespace object.
  // Its `import.meta` is that of the compiled module it came in (`meta` of its program). A classic
  // script has none, and stands in with the address it resolves others against.
  const localModCache = new Map();
  const resolveRelPath = (baseId, spec) => {
    const parts = baseId.split("/");
    parts.pop();
    for (const seg of spec.split("/")) {
      if (seg === "." || seg === "") continue;
      if (seg === "..") parts.pop();
      else parts.push(seg);
    }
    return parts.join("/");
  };

  const evalModuleJs = (src, baseId, meta) => {
    const exportsList = [];
    let body = src;
    // Rewrite relative ES imports (`import { a, b as c } from "./x.js"`, `import * as ns from "./x.js"`).
    body = body.replace(
      /\bimport\s+\*\s+as\s+([A-Za-z_$][\w$]*)\s+from\s+["']([^"']+)["']\s*;?/g,
      (_, ns, spec) => {
        const target = baseId ? resolveRelPath(baseId, spec) : spec;
        return `const ${ns} = __loadLocal(${JSON.stringify(target)});`;
      },
    );
    body = body.replace(
      /\bimport\s*\{([^}]*)\}\s*from\s+["']([^"']+)["']\s*;?/g,
      (_, list, spec) => {
        const target = baseId ? resolveRelPath(baseId, spec) : spec;
        const bindings = list
          .split(",")
          .map((s) => s.trim())
          .filter(Boolean)
          .map((s) => {
            const m = s.match(/^([A-Za-z_$][\w$]*)\s+as\s+([A-Za-z_$][\w$]*)$/);
            return m ? `${m[1]}: ${m[2]}` : s;
          })
          .join(", ");
        return `const { ${bindings} } = __loadLocal(${JSON.stringify(target)});`;
      },
    );
    body = body
      .replace(/\bexport\s+(async\s+)?function\s+([A-Za-z_$][\w$]*)/g, (_, a, n) => {
        exportsList.push(`${n}: ${n}`);
        return (a || "") + "function " + n;
      })
      .replace(/\bexport\s+class\s+([A-Za-z_$][\w$]*)/g, (_, n) => {
        exportsList.push(`${n}: ${n}`);
        return "class " + n;
      })
      .replace(/\bexport\s+(const|let|var)\s+([A-Za-z_$][\w$]*)/g, (_, kw, n) => {
        exportsList.push(`${n}: ${n}`);
        return kw + " " + n;
      })
      .replace(/\bexport\s*\{([^}]*)\}\s*;?/g, (_, list) => {
        for (const item of list.split(",").map((s) => s.trim()).filter(Boolean)) {
          const m = item.match(/^([A-Za-z_$][\w$]*)\s+as\s+([A-Za-z_$][\w$]*)$/);
          exportsList.push(m ? `${m[2]}: ${m[1]}` : `${item}: ${item}`);
        }
        return "";
      })
      .replace(/(\.\.\.|[^.\w$]|^)import\s*\.\s*meta\b/g, "$1__importMeta");
    const retObj = exportsList.length ? "return { " + exportsList.join(", ") + " };" : "return {};";
    return new Function("__loadLocal", "__importMeta", '"use strict";' + body + "\n" + retObj)(
      (id) => loadLocalMod(id, meta),
      meta || { url: globalThis.document?.baseURI ?? globalThis.location?.href },
    );
  };

  const loadLocalMod = (id, meta) => {
    if (localModCache.has(id)) return localModCache.get(id);
    const mods = globalThis.__wbg_local_modules || {};
    let src = mods[id];
    if (src === undefined) {
      // Fallback: match by suffix when crate hash differs.
      const slash = id.indexOf("/");
      const suffix = slash >= 0 ? id.slice(slash) : id;
      for (const k of Object.keys(mods)) {
        if (k.endsWith(suffix)) {
          src = mods[k];
          break;
        }
      }
    }
    if (src === undefined) return {};
    const ns = evalModuleJs(src, id, meta);
    localModCache.set(id, ns);
    return ns;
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
      return (idx) => {
        const v = getObject(idx >>> 0);
        const ok = typeof v === "number";
        return toWasmRet([ok ? 1 : 0, ok ? v : 0]);
      };
    }
    if (shim.startsWith("__wbg___wbindgen_string_get_")) {
      return (idx) => {
        const v = getObject(idx >>> 0);
        if (typeof v !== "string") return toWasmRet([0, 0]);
        const [ptr, len] = writeString(v);
        return toWasmRet([ptr, len]);
      };
    }
    if (shim.startsWith("__wbg___wbindgen_throw_")) {
      return (ptr, len) => {
        throw new Error(readString(lend(ptr), len));
      };
    }
    if (shim.startsWith("__wbg___wbindgen_rethrow_")) {
      return (idx) => {
        throw takeObject(idx >>> 0);
      };
    }
    if (shim.startsWith("__wbg___wbindgen_debug_string_")) {
      return (idx) => {
        const [ptr, len] = writeString(String(getObject(idx >>> 0)));
        return toWasmRet([ptr, len]);
      };
    }
    if (shim.startsWith("__wbg___wbindgen_copy_to_typed_array_")) {
      return (ptr, len, _a3, _a4, arrIdx) => {
        new Uint8Array(getObject(arrIdx >>> 0).buffer).set(readBytes(lend(ptr), len));
      };
    }
    if (shim.startsWith("__wbg__wbg_cb_unref_")) {
      return (idx) => {
        const fn = getObject(idx >>> 0);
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

  const buildFastInvoke = (imp, modBase, argDescs, enc) => {
    const argc = argDescs.length;
    if (argc > 3) return null;
    const d0 = argc > 0 ? compileDecoder(argDescs[0]) : null;
    const d1 = argc > 1 ? compileDecoder(argDescs[1]) : null;
    const d2 = argc > 2 ? compileDecoder(argDescs[2]) : null;

    if (imp.op === "getter" && !imp.is_static && argc === 1) {
      const prop = imp.prop;
      return enc
        ? (a0, a1, a2, a3) => enc(d0(a0, a1, a2, a3)[prop])
        : (a0, a1, a2, a3) => { d0(a0, a1, a2, a3)[prop]; };
    }
    if (imp.op === "setter" && !imp.is_static && argc === 2) {
      const prop = imp.prop;
      return (a0, a1, a2, a3, b0, b1, b2, b3) => {
        d0(a0, a1, a2, a3)[prop] = d1(b0, b1, b2, b3);
      };
    }
    if ((imp.op === "method" || imp.op === "method_this") && !imp.is_static) {
      const name = imp.name;
      if (argc === 1) {
        return enc
          ? (a0, a1, a2, a3) => enc(d0(a0, a1, a2, a3)[name]())
          : (a0, a1, a2, a3) => { d0(a0, a1, a2, a3)[name](); };
      }
      if (argc === 2) {
        return enc
          ? (a0, a1, a2, a3, b0, b1, b2, b3) => enc(d0(a0, a1, a2, a3)[name](d1(b0, b1, b2, b3)))
          : (a0, a1, a2, a3, b0, b1, b2, b3) => { d0(a0, a1, a2, a3)[name](d1(b0, b1, b2, b3)); };
      }
      if (argc === 3) {
        return enc
          ? (a0, a1, a2, a3, b0, b1, b2, b3, c0, c1, c2, c3) =>
              enc(d0(a0, a1, a2, a3)[name](d1(b0, b1, b2, b3), d2(c0, c1, c2, c3)))
          : (a0, a1, a2, a3, b0, b1, b2, b3, c0, c1, c2, c3) => {
              d0(a0, a1, a2, a3)[name](d1(b0, b1, b2, b3), d2(c0, c1, c2, c3));
            };
      }
    }
    if (imp.op === "idx_get" && argc === 2) {
      return enc
        ? (a0, a1, a2, a3, b0, b1, b2, b3) => enc(d0(a0, a1, a2, a3)[d1(b0, b1, b2, b3)])
        : (a0, a1, a2, a3, b0, b1, b2, b3) => { d0(a0, a1, a2, a3)[d1(b0, b1, b2, b3)]; };
    }
    if (imp.op === "idx_set" && argc === 3) {
      return (a0, a1, a2, a3, b0, b1, b2, b3, c0, c1, c2, c3) => {
        d0(a0, a1, a2, a3)[d1(b0, b1, b2, b3)] = d2(c0, c1, c2, c3);
      };
    }
    if (!imp.op && imp.name && !imp.name.includes(".")) {
      const name = imp.name;
      const ns = imp.ns;
      const hasNs = ns && ns.length > 0;
      if (!hasNs) {
        if (argc === 0) {
          return enc ? () => enc(modBase[name]()) : () => { modBase[name](); };
        }
        if (argc === 1) {
          return enc
            ? (a0, a1, a2, a3) => enc(modBase[name](d0(a0, a1, a2, a3)))
            : (a0, a1, a2, a3) => { modBase[name](d0(a0, a1, a2, a3)); };
        }
        if (argc === 2) {
          return enc
            ? (a0, a1, a2, a3, b0, b1, b2, b3) =>
                enc(modBase[name](d0(a0, a1, a2, a3), d1(b0, b1, b2, b3)))
            : (a0, a1, a2, a3, b0, b1, b2, b3) => {
                modBase[name](d0(a0, a1, a2, a3), d1(b0, b1, b2, b3));
              };
        }
        if (argc === 3) {
          return enc
            ? (a0, a1, a2, a3, b0, b1, b2, b3, c0, c1, c2, c3) =>
                enc(modBase[name](d0(a0, a1, a2, a3), d1(b0, b1, b2, b3), d2(c0, c1, c2, c3)))
            : (a0, a1, a2, a3, b0, b1, b2, b3, c0, c1, c2, c3) => {
                modBase[name](d0(a0, a1, a2, a3), d1(b0, b1, b2, b3), d2(c0, c1, c2, c3));
              };
        }
      } else {
        if (argc === 0) {
          return enc
            ? () => enc(resolveNs(modBase, ns)[name]())
            : () => { resolveNs(modBase, ns)[name](); };
        }
        if (argc === 1) {
          return enc
            ? (a0, a1, a2, a3) => enc(resolveNs(modBase, ns)[name](d0(a0, a1, a2, a3)))
            : (a0, a1, a2, a3) => { resolveNs(modBase, ns)[name](d0(a0, a1, a2, a3)); };
        }
        if (argc === 2) {
          return enc
            ? (a0, a1, a2, a3, b0, b1, b2, b3) =>
                enc(resolveNs(modBase, ns)[name](d0(a0, a1, a2, a3), d1(b0, b1, b2, b3)))
            : (a0, a1, a2, a3, b0, b1, b2, b3) => {
                resolveNs(modBase, ns)[name](d0(a0, a1, a2, a3), d1(b0, b1, b2, b3));
              };
        }
        if (argc === 3) {
          return enc
            ? (a0, a1, a2, a3, b0, b1, b2, b3, c0, c1, c2, c3) =>
                enc(resolveNs(modBase, ns)[name](d0(a0, a1, a2, a3), d1(b0, b1, b2, b3), d2(c0, c1, c2, c3)))
            : (a0, a1, a2, a3, b0, b1, b2, b3, c0, c1, c2, c3) => {
                resolveNs(modBase, ns)[name](d0(a0, a1, a2, a3), d1(b0, b1, b2, b3), d2(c0, c1, c2, c3));
              };
        }
      }
    }
    return null;
  };

  const materializeImport = (imp, moduleOf) => {
    const modBase = moduleOf(imp.module);

    if (imp.kind === "static") {
      const fnDesc = imp.desc ? parseFnDesc(captureDesc(imp.desc)) : null;
      const retDesc = fnDesc ? fnDesc.ret : { tag: T.EXTERNREF };
      const enc = compileRetEncoder(retDesc);
      return () => {
        const val = resolveNs(modBase, imp.ns)?.[imp.name];
        return enc ? enc(val) : undefined;
      };
    }

    const fnDesc = imp.desc ? parseFnDesc(captureDesc(imp.desc)) : null;
    const argDescs = fnDesc ? fnDesc.args : [];
    const retDesc = fnDesc ? fnDesc.ret : { tag: T.UNIT };
    const enc = compileRetEncoder(retDesc);
    const hasWritebacks = argDescs.some(needsWritebacks);

    let invoke = !hasWritebacks ? buildFastInvoke(imp, modBase, argDescs, enc) : null;
    if (!invoke) {
      const decoders = hasWritebacks ? null : argDescs.map(compileDecoder);
      invoke = (...rawArgs) => {
        const writebacks = hasWritebacks ? [] : null;
        const jsArgs = new Array(argDescs.length);
        if (decoders) {
          for (let i = 0; i < argDescs.length; i++) {
            const b = i * 4;
            jsArgs[i] = decoders[i](rawArgs[b], rawArgs[b + 1], rawArgs[b + 2], rawArgs[b + 3]);
          }
        } else {
          for (let i = 0; i < argDescs.length; i++) {
            const b = i * 4;
            jsArgs[i] = decodeFromWasm(
              argDescs[i],
              rawArgs[b],
              rawArgs[b + 1],
              rawArgs[b + 2],
              rawArgs[b + 3],
              writebacks,
            );
          }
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
          let target = resolveNs(modBase, imp.ns);
          let fn = target?.[imp.name];
          if (typeof fn !== "function" && imp.name && imp.name.includes(".")) {
            const segs = imp.name.split(".");
            for (let k = 0; k < segs.length - 1 && target != null; k++) {
              target = target[segs[k]];
            }
            fn = target?.[segs[segs.length - 1]];
          }
          res = fn.apply(target, jsArgs);
        }
        if (writebacks) {
          for (let i = 0; i < writebacks.length; i++) writebacks[i]();
        }
        return enc ? enc(res) : undefined;
      };
    }

    if (!imp.catch) return invoke;
    return function () {
      try {
        return invoke.apply(null, arguments);
      } catch (e) {
        if (wbgRt().exn_store) wbgRt().exn_store(addHeapObject(e));
        return { prim1: 0, prim2: 0, prim3: 0, prim4: 0 };
      }
    };
  };

  const bindImport = (imp, moduleOf) => {
    const intrinsic = bindIntrinsic(imp.shim);
    if (intrinsic) return intrinsic;

    if (imp.kind === "string") {
      return () => ({ prim1: addHeapObject(imp.value), prim2: undefined, prim3: undefined, prim4: undefined });
    }
    if (imp.kind === "type") {
      return (idx) => {
        const obj = getObject(idx >>> 0);
        const Ctor = resolveNs(moduleOf(imp.module), imp.ns)?.[imp.name];
        let ok = false;
        try {
          ok = typeof Ctor === "function" && obj instanceof Ctor;
        } catch (_) {
          ok = false;
        }
        return ok ? 1 : 0;
      };
    }

    // Defer descriptor capture/parsing and specialization until first call, then self-replace
    // on `globalThis.__rt[imp.shim]` so startup pays zero work for unused DOM imports.
    if (imp.catch) {
      return function () {
        try {
          const bound = materializeImport(imp, moduleOf);
          globalThis.__rt[imp.shim] = bound;
          return bound.apply(null, arguments);
        } catch (e) {
          if (wbgRt().exn_store) wbgRt().exn_store(addHeapObject(e));
          return { prim1: 0, prim2: 0, prim3: 0, prim4: 0 };
        }
      };
    }
    return function () {
      const bound = materializeImport(imp, moduleOf);
      globalThis.__rt[imp.shim] = bound;
      return bound.apply(null, arguments);
    };
  };

  const wrapExportFn = (exp, isMethod) => {
    let parsed = null;
    return function (...jsArgs) {
      if (parsed === null) {
        const fnDesc = exp.desc ? parseFnDesc(captureDesc(exp.desc)) : null;
        // wasm-bindgen describes the declared arguments only: `self` is not among them.
        parsed = {
          argDescs: fnDesc ? fnDesc.args : [],
          retDesc: fnDesc ? fnDesc.ret : { tag: T.UNIT },
        };
      }
      const { argDescs, retDesc } = parsed;
      const flat = isMethod ? [this.__wbg_ptr >>> 0] : [];
      for (let i = 0; i < argDescs.length; i++) {
        const p = encodeToWasm(argDescs[i], jsArgs[i]);
        flat.push(p[0], p[1], p[2], p[3]);
      }
      const raw = exp.fn(...flat);
      return decodeRet(retDesc, raw);
    };
  };

  globalThis.__rt.__nv_split_table =
    globalThis.__rt.__nv_split_table || Object.create(null);

  globalThis.__rt.bindWbgChunk = (programs, localMods, stringEnums) => {
    if (localMods) {
      globalThis.__wbg_local_modules = Object.assign(
        globalThis.__wbg_local_modules || {},
        localMods,
      );
    }
    if (stringEnums) {
      globalThis.__wbg_string_enums = Object.assign(
        globalThis.__wbg_string_enums || {},
        stringEnums,
      );
    }
    const exports = globalThis.__wbg_exports || (globalThis.__wbg_exports = {});
    const getOrCreateClass = (name, freeFn) => {
      let Cls = exportedClasses.get(name);
      if (!Cls) {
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
        Object.defineProperty(Cls, "name", { value: name });
        exportedClasses.set(name, Cls);
        exports[name] = Cls;
      }
      return Cls;
    };
    const starts = [];
    for (const prog of programs || []) {
      const inlineSources = prog.inline_js || [];
      const inlineCache = new Array(inlineSources.length);
      // The namespace an import is looked up in.
      const moduleOf = ({ inline, named } = {}) => {
        if (named !== undefined) return loadLocalMod(named, prog.meta);
        if (inline === undefined) return globalThis;
        if (inlineCache[inline] === undefined && inline < inlineSources.length) {
          inlineCache[inline] = evalModuleJs(inlineSources[inline], null, prog.meta);
        }
        return inlineCache[inline];
      };
      for (const imp of prog.imports || []) {
        globalThis.__rt[imp.shim] = bindImport(imp, moduleOf);
      }
      for (const st of prog.structs || []) {
        const Cls = getOrCreateClass(st.name, st.free);
        if (st.new_shim) {
          globalThis.__rt[st.new_shim] = (ptr) => addHeapObject(Cls.__wrap(ptr >>> 0));
        }
      }
      for (const exp of prog.exports || []) {
        if (!exp.fn) continue;
        if (exp.class) {
          const Cls = getOrCreateClass(exp.class, exp.free);
          const target = exp.is_static ? Cls : Cls.prototype;
          if (exp.op === "getter") {
            const prop = exp.prop || exp.name;
            const prev = Object.getOwnPropertyDescriptor(target, prop);
            Object.defineProperty(target, prop, {
              get: wrapExportFn(exp, !exp.is_static),
              set: prev?.set,
              enumerable: true,
              configurable: true,
            });
          } else if (exp.op === "setter") {
            const prop = exp.prop || exp.name;
            const prev = Object.getOwnPropertyDescriptor(target, prop);
            Object.defineProperty(target, prop, {
              get: prev?.get,
              set: wrapExportFn(exp, !exp.is_static),
              enumerable: true,
              configurable: true,
            });
          } else {
            target[exp.name] = wrapExportFn(exp, !exp.is_static);
          }
        } else {
          exports[exp.name] = wrapExportFn(exp, false);
        }
      }
      if (typeof prog.start === "function") {
        starts.push(prog.start);
      }
    }
    for (const startFn of starts) {
      startFn();
    }
    return exports;
  };

  globalThis.__rt.initWbg = () =>
    globalThis.__rt.bindWbgChunk(globalThis.__wbg_programs || [], null, null);
})();
