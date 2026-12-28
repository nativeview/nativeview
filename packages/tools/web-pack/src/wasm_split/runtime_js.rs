//! Emits the per-bundle `document.__nvHost.{loadChunk,prefetchChunk,isChunkLoaded}` JS runtime
//! helper injected into bundled entry modules when WASM split chunks are present.
//!
//! Multiple independent split bundles booted on the same page register isolated bundle records in
//! `document.__nvHost._bundles` (keyed by each bundle's `import.meta.url` / monotonic bundle ID).
//! Each bundle owns its own `Map`-backed `_wasmChunks`, `_wasmChunkSri`, `_loadedChunks`,
//! `_primaryExports`, `_sharedExports`, `"__shared"` entry, and URL resolution base so sibling
//! bundles never cross-link chunks or overwrite each other's shared exports.

use std::collections::{BTreeMap, BTreeSet};

use super::{SPLIT_ENV_MODULE, SPLIT_SHARED_CHUNK_ID, SPLIT_SHARED_MODULE};

/// Serializes a string map as a JS `[key, value]` entry array literal safe for `new Map(...)`
/// (immune to `"__proto__"` setter side effects and safe inside inline `<script>` blocks).
pub(crate) fn encode_js_map_entries(map: &BTreeMap<String, String>) -> String {
    let entries: Vec<(&str, &str)> = map
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    serde_json::to_string(&entries)
        .unwrap_or_else(|_| "[]".to_owned())
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

/// Shared bundle-registration preamble reused by both `runtime_js.rs` (WASM split) and
/// `js_codegen/split.rs` (JS ESM split).
pub(crate) const HOST_SPLIT_PREAMBLE_JS: &str = r#"  const __nvInitSplitBundle = (rawBaseUrl) => {
    const root = typeof document !== "undefined" ? document : globalThis;
    const host = (root.__nvHost = root.__nvHost || {});
    const bundles = (host._bundles = host._bundles instanceof Map ? host._bundles : new Map());
    const baseUrl = rawBaseUrl || (typeof location !== "undefined" ? location.href : "");
    let bundleId = baseUrl || "__nv_bundle";
    if (bundles.has(bundleId)) {
      host._bundleSeq = (host._bundleSeq || 0) + 1;
      while (bundles.has(`${bundleId}#${host._bundleSeq}`)) host._bundleSeq += 1;
      bundleId = `${bundleId}#${host._bundleSeq}`;
    }
    return { host, bundles, baseUrl, bundleId };
  };"#;

/// Shared multi-bundle `document.__nvHost` dispatcher snippet reused by both the WASM split
/// loader (`runtime_js.rs`) and the JS ESM split loader (`js_codegen/split.rs`).
pub(crate) const HOST_SPLIT_DISPATCHER_JS: &str = r#"  const __nvEnsureHostDispatch = (host) => {
    if (host._splitDispatchVersion === 2 && host._splitDispatchHost === host) return;
    host._splitDispatchVersion = 2;
    host._splitDispatchHost = host;
    const getBundles = () => (host._bundles instanceof Map ? host._bundles : new Map());
    const owners = (chunkId, bundleId) => {
      const bundles = getBundles();
      if (bundleId !== undefined && bundleId !== null) {
        const b = bundles.get(bundleId);
        return b && b.hasChunk(chunkId) ? [b] : [];
      }
      const matched = [];
      for (const b of bundles.values()) {
        if (b.hasChunk(chunkId)) matched.push(b);
      }
      return matched;
    };
    const readyTargets = (list) => {
      if (list.length <= 1) return list;
      const ready = list.filter((b) => b.kind !== "wasm" || b._primaryExports != null);
      return ready.length > 0 ? ready : list;
    };
    host.isChunkLoaded = (chunkId, bundleId) => {
      if (bundleId !== undefined && bundleId !== null) {
        const b = getBundles().get(bundleId);
        return b ? b.isChunkLoaded(chunkId) : false;
      }
      const list = readyTargets(owners(chunkId));
      return list.length > 0 && list.every((b) => b.isChunkLoaded(chunkId));
    };
    host.setPrimaryExports = (exports, bundleId) => {
      const b = bundleId !== undefined && bundleId !== null
        ? getBundles().get(bundleId)
        : host._lastWasmBundle;
      if (b && typeof b.setPrimaryExports === "function") return b.setPrimaryExports(exports);
      return exports;
    };
    host.prefetchChunk = (chunkId, bundleId) => {
      for (const b of owners(chunkId, bundleId)) b.prefetchChunk(chunkId);
    };
    host.loadChunk = (chunkId, bundleId) => {
      if (bundleId !== undefined && bundleId !== null) {
        const b = getBundles().get(bundleId);
        if (!b) return Promise.reject(new Error(`unknown split bundle: ${bundleId}`));
        return b.loadChunk(chunkId);
      }
      const list = owners(chunkId);
      if (list.length === 0) {
        return Promise.reject(new Error(`unknown split chunk: ${chunkId}`));
      }
      const targets = readyTargets(list);
      if (targets.length === 1) return targets[0].loadChunk(chunkId);
      if (targets.every((b) => b.kind === "wasm" && b._primaryExports == null)) {
        return targets[0].loadChunk(chunkId);
      }
      return Promise.all(targets.map((b) => b.loadChunk(chunkId))).then(() => undefined);
    };
  };"#;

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

/// Renders the chunk loader JS with SRI digests, per-bundle isolation in
/// `document.__nvHost._bundles`, and automatic lazy `shared.wasm` dependency resolution for every
/// `chunk_id` listed in `shared_deps`.
#[must_use]
pub fn render_chunk_loader_js_full(
    chunk_filenames: &BTreeMap<String, String>,
    chunk_sri: &BTreeMap<String, String>,
    shared_deps: &BTreeSet<String>,
) -> String {
    let chunks_entries_json = encode_js_map_entries(chunk_filenames);
    let sri_entries_json = encode_js_map_entries(chunk_sri);
    let shared_deps_vec: Vec<&String> = shared_deps.iter().collect();
    let shared_deps_json =
        serde_json::to_string(&shared_deps_vec).unwrap_or_else(|_| "[]".to_owned());
    let preamble = HOST_SPLIT_PREAMBLE_JS;
    let dispatcher = HOST_SPLIT_DISPATCHER_JS;
    format!(
        r#"const __nv_wrap_split_init = (() => {{
{preamble}
  const {{ host: __nvHost, bundles: __nvBundles, baseUrl: __nvBaseUrl, bundleId: __nvBundleId }} =
    __nvInitSplitBundle(typeof import.meta !== "undefined" ? import.meta.url : "");
  const __nvChunks = new Map({chunks_entries_json});
  const __nvSri = new Map({sri_entries_json});
  const __nvSharedId = "{SPLIT_SHARED_CHUNK_ID}";
  const __nvSharedDeps = new Set({shared_deps_json});
  const __nvLoaded = new Set();
  const __nvInFlight = new Map();
  const __nvPrefetched = new Map();
  const __nvFetchChunk = (chunkId) => {{
    const rel = __nvChunks.get(chunkId);
    if (rel === undefined) return null;
    const url = __nvBaseUrl ? new URL(rel, __nvBaseUrl) : new URL(rel);
    const integrity = __nvSri.get(chunkId);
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
  const __nvBundle = {{
    id: __nvBundleId,
    kind: "wasm",
    baseUrl: __nvBaseUrl,
    _wasmChunks: __nvChunks,
    _wasmChunkSri: __nvSri,
    _loadedChunks: __nvLoaded,
    _primaryExports: null,
    _sharedExports: null,
    hasChunk: (chunkId) => __nvChunks.has(chunkId),
    isChunkLoaded: (chunkId) => __nvLoaded.has(chunkId),
    setPrimaryExports: (exports) => {{
      __nvBundle._primaryExports = exports;
      return exports;
    }},
    prefetchChunk: (chunkId) => {{
      if (__nvSharedDeps.has(chunkId) && __nvChunks.has(__nvSharedId)) {{
        __nvPrefetchOne(__nvSharedId);
      }}
      __nvPrefetchOne(chunkId);
    }},
    loadChunk: (chunkId) => {{
      if (typeof WebAssembly !== "object") {{
        return Promise.reject(new Error(`WebAssembly is unavailable for WASM split chunk: ${{chunkId}}`));
      }}
      if (__nvLoaded.has(chunkId)) return Promise.resolve();
      const pending = __nvInFlight.get(chunkId);
      if (pending) return pending;
      if (!__nvChunks.has(chunkId)) {{
        return Promise.reject(new Error(`unknown WASM split chunk: ${{chunkId}}`));
      }}
      const primary = __nvBundle._primaryExports;
      if (!primary) {{
        return Promise.reject(new Error(`primary WASM module is not instantiated before loading chunk: ${{chunkId}}`));
      }}
      const needsShared = chunkId !== __nvSharedId && __nvSharedDeps.has(chunkId) && __nvChunks.has(__nvSharedId);
      const task = (async () => {{
        const sharedTask = needsShared ? __nvBundle.loadChunk(__nvSharedId) : null;
        if (sharedTask) sharedTask.catch(() => {{}});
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
          ? {{ {SPLIT_ENV_MODULE}: primary, {SPLIT_SHARED_MODULE}: __nvBundle._sharedExports }}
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
          __nvBundle._sharedExports = inst.exports;
        }}
        __nvLoaded.add(chunkId);
      }})().finally(() => {{
        __nvInFlight.delete(chunkId);
      }});
      __nvInFlight.set(chunkId, task);
      return task;
    }},
  }};
  __nvBundles.set(__nvBundleId, __nvBundle);
  __nvHost._lastWasmBundle = __nvBundle;
{dispatcher}
  __nvEnsureHostDispatch(__nvHost);
  return (fn) => {{
    if (typeof fn !== "function") return fn;
    return function (...args) {{
      const res = fn.apply(this, args);
      const capture = (exp) => {{
        if (exp && typeof exp === "object" && exp.__indirect_function_table) {{
          __nvBundle.setPrimaryExports(exp);
          const initial = __nvHost._initialChunks;
          if (Array.isArray(initial) && initial.length > 0 && res && typeof res.then === "function") {{
            const toLoad = initial.filter((id) => __nvChunks.has(id) && !__nvLoaded.has(id));
            if (toLoad.length > 0) {{
              return Promise.all(toLoad.map((id) => __nvBundle.loadChunk(id))).then(() => exp);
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
