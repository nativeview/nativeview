//! Emits the `document.__nvHost.{loadChunk,prefetchChunk,isChunkLoaded}` JS runtime helper
//! injected into bundled entry modules when WASM split chunks are present.

use std::collections::{BTreeMap, BTreeSet};

use super::{SPLIT_ENV_MODULE, SPLIT_SHARED_CHUNK_ID, SPLIT_SHARED_MODULE};

/// Renders the self-contained ES module snippet that installs `document.__nvHost.loadChunk`,
/// `prefetchChunk`, and `isChunkLoaded` (with `globalThis.__nvHost` fallback for non-DOM
/// environments such as Node.js/Workers), with no Subresource Integrity map.
#[must_use]
pub fn render_chunk_loader_js(chunk_filenames: &BTreeMap<String, String>) -> String {
    render_chunk_loader_js_full(chunk_filenames, &BTreeMap::new(), &BTreeSet::new())
}

/// Renders the self-contained ES module snippet that installs `document.__nvHost.loadChunk`,
/// `prefetchChunk`, and `isChunkLoaded`, applying optional `sha384-` SRI digests from `chunk_sri`
/// on every chunk `fetch()` and automatically instantiating any SSR-declared
/// `document.__nvHost._initialChunks` before `init()` resolves.
#[must_use]
pub fn render_chunk_loader_js_with_sri(
    chunk_filenames: &BTreeMap<String, String>,
    chunk_sri: &BTreeMap<String, String>,
) -> String {
    render_chunk_loader_js_full(chunk_filenames, chunk_sri, &BTreeSet::new())
}

/// Renders the chunk loader JS with SRI digests and automatic lazy `shared.wasm` dependency
/// resolution for every `chunk_id` listed in `shared_deps`.
///
/// - Primary routes that never touch lazy chunks never fetch `shared.wasm` (0 bytes).
/// - Loading any chunk in `shared_deps` automatically fetches & instantiates `shared.wasm` once
///   (with SRI and in-flight deduplication) and passes `{ __nv_split_env, __nv_split_shared }`.
/// - Prefetching any chunk in `shared_deps` also prefetches `shared.wasm` in parallel.
#[must_use]
pub fn render_chunk_loader_js_full(
    chunk_filenames: &BTreeMap<String, String>,
    chunk_sri: &BTreeMap<String, String>,
    shared_deps: &BTreeSet<String>,
) -> String {
    let chunks_json =
        serde_json::to_string(chunk_filenames).unwrap_or_else(|_| "{}".to_owned());
    let sri_json = serde_json::to_string(chunk_sri).unwrap_or_else(|_| "{}".to_owned());
    let shared_deps_vec: Vec<&String> = shared_deps.iter().collect();
    let shared_deps_json =
        serde_json::to_string(&shared_deps_vec).unwrap_or_else(|_| "[]".to_owned());
    format!(
        r#"const __nv_wrap_split_init = (() => {{
  const __nvSplitRoot = typeof document !== "undefined" ? document : globalThis;
  const __nvHost = (__nvSplitRoot.__nvHost = __nvSplitRoot.__nvHost || {{}});
  const __nvChunks = {chunks_json};
  const __nvSri = {sri_json};
  const __nvSharedId = "{SPLIT_SHARED_CHUNK_ID}";
  const __nvSharedDeps = new Set({shared_deps_json});
  const __nvLoaded = (__nvHost._loadedChunks = __nvHost._loadedChunks instanceof Set ? __nvHost._loadedChunks : new Set());
  const __nvInFlight = new Map();
  const __nvPrefetched = new Map();
  __nvHost._wasmChunks = Object.assign(__nvHost._wasmChunks || {{}}, __nvChunks);
  __nvHost._wasmChunkSri = Object.assign(__nvHost._wasmChunkSri || {{}}, __nvSri);
  __nvHost._jsChunks = __nvHost._jsChunks || {{}};
  __nvHost.isChunkLoaded = (chunkId) => __nvLoaded.has(chunkId);
  __nvHost.setPrimaryExports = (exports) => {{
    __nvHost._primaryExports = exports;
    return exports;
  }};
  const __nvFetchChunk = (chunkId) => {{
    const rel = __nvHost._wasmChunks[chunkId];
    if (!rel) return null;
    const url = new URL(rel, import.meta.url);
    const integrity = __nvHost._wasmChunkSri?.[chunkId];
    return integrity ? fetch(url, {{ integrity, credentials: "same-origin" }}) : fetch(url);
  }};
  const __nvPrefetchOne = (chunkId) => {{
    if (__nvLoaded.has(chunkId) || __nvInFlight.has(chunkId) || __nvPrefetched.has(chunkId)) return;
    const req = __nvFetchChunk(chunkId);
    if (!req) return;
    const p = req.then((res) => {{
      if (!res.ok) {{
        __nvPrefetched.delete(chunkId);
        return null;
      }}
      return res;
    }}, () => {{
      __nvPrefetched.delete(chunkId);
      return null;
    }});
    __nvPrefetched.set(chunkId, p);
  }};
  __nvHost.prefetchChunk = (chunkId) => {{
    if (__nvSharedDeps.has(chunkId) && __nvHost._wasmChunks[__nvSharedId]) {{
      __nvPrefetchOne(__nvSharedId);
    }}
    __nvPrefetchOne(chunkId);
  }};
  __nvHost.loadChunk = (chunkId) => {{
    if (typeof WebAssembly !== "object") {{
      const jsRel = __nvHost._jsChunks[chunkId];
      if (!jsRel) return Promise.reject(new Error(`unknown JS split chunk: ${{chunkId}}`));
      return import(new URL(jsRel, import.meta.url));
    }}
    if (__nvLoaded.has(chunkId)) return Promise.resolve();
    const pending = __nvInFlight.get(chunkId);
    if (pending) return pending;
    const rel = __nvHost._wasmChunks[chunkId];
    if (!rel) {{
      return Promise.reject(new Error(`unknown WASM split chunk: ${{chunkId}}`));
    }}
    const primary = __nvHost._primaryExports;
    if (!primary) {{
      return Promise.reject(new Error(`primary WASM module is not instantiated before loading chunk: ${{chunkId}}`));
    }}
    const needsShared = chunkId !== __nvSharedId && __nvSharedDeps.has(chunkId) && !!__nvHost._wasmChunks[__nvSharedId];
    const task = (async () => {{
      const sharedTask = needsShared ? __nvHost.loadChunk(__nvSharedId) : null;
      let res = null;
      const prefetched = __nvPrefetched.get(chunkId);
      if (prefetched) {{
        __nvPrefetched.delete(chunkId);
        res = await prefetched;
      }}
      if (!res) {{
        res = await __nvFetchChunk(chunkId);
      }}
      if (!res || !res.ok) {{
        throw new Error(`failed to fetch WASM chunk ${{chunkId}}: HTTP ${{res ? res.status : "network"}}`);
      }}
      if (sharedTask) {{
        await sharedTask;
      }}
      const imports = needsShared
        ? {{ {SPLIT_ENV_MODULE}: primary, {SPLIT_SHARED_MODULE}: __nvHost._sharedExports }}
        : {{ {SPLIT_ENV_MODULE}: primary }};
      const ct = res.headers?.get?.("content-type") || "";
      let inst;
      if (typeof WebAssembly.instantiateStreaming === "function" && ct.includes("application/wasm")) {{
        ({{ instance: inst }} = await WebAssembly.instantiateStreaming(res, imports));
      }} else {{
        const bytes = await res.arrayBuffer();
        ({{ instance: inst }} = await WebAssembly.instantiate(bytes, imports));
      }}
      if (chunkId === __nvSharedId) {{
        __nvHost._sharedExports = inst.exports;
      }}
      __nvLoaded.add(chunkId);
    }})().finally(() => {{
      __nvInFlight.delete(chunkId);
    }});
    __nvInFlight.set(chunkId, task);
    return task;
  }};
  return (fn) => {{
    if (typeof fn !== "function") return fn;
    return function (...args) {{
      const res = fn.apply(this, args);
      const capture = (exp) => {{
        if (exp && typeof exp === "object" && exp.__indirect_function_table) {{
          __nvHost.setPrimaryExports(exp);
          const initial = __nvHost._initialChunks;
          if (Array.isArray(initial) && initial.length > 0 && res && typeof res.then === "function") {{
            const toLoad = initial.filter((id) => __nvHost._wasmChunks[id] && !__nvLoaded.has(id));
            if (toLoad.length > 0) {{
              return Promise.all(toLoad.map((id) => __nvHost.loadChunk(id))).then(() => exp);
            }}
          }}
        }}
        return exp;
      }};
      return res && typeof res.then === "function" ? res.then(capture) : capture(res);
    }};
  }};
}})();
"#
    )
}
