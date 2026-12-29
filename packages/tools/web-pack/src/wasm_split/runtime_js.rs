//! Emits the per-bundle `document.__nvHost.{loadChunk,prefetchChunk,isChunkLoaded}` JS runtime
//! helper injected into bundled entry modules when WASM split chunks are present.
//!
//! Multiple independent split bundles booted on the same page register isolated bundle records in
//! `document.__nvHost._bundles` (keyed by each bundle's `import.meta.url` / monotonic bundle ID).
//! Each bundle owns its own `Map`-backed `_wasmChunks`, `_wasmChunkSri`, `_chunkDeps`,
//! `_loadedChunks`, `_primaryExports`, `_sharedExportsMap`, `_sharedExports`, and URL resolution
//! base so sibling bundles never cross-link chunks or overwrite each other's shared exports.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    SPLIT_ENV_MODULE, SPLIT_SHARED_CHUNK_ID, SPLIT_SHARED_CHUNK_PREFIX, SPLIT_SHARED_MODULE,
};

/// Serializes a string map as a JS `[key, value]` entry array literal safe for `new Map(...)`
/// (immune to `"__proto__"` setter side effects and safe inside inline `<script>` blocks).
pub(crate) fn encode_js_map_entries(map: &BTreeMap<String, String>) -> String {
    let entries: Vec<(&str, &str)> = map
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    escape_js_json(serde_json::to_string(&entries).unwrap_or_else(|_| "[]".to_owned()))
}

fn encode_js_dep_map_entries(map: &BTreeMap<String, Vec<String>>) -> String {
    let entries: Vec<(&str, &[String])> = map
        .iter()
        .filter(|(_, deps)| !deps.is_empty())
        .map(|(k, v)| (k.as_str(), v.as_slice()))
        .collect();
    escape_js_json(serde_json::to_string(&entries).unwrap_or_else(|_| "[]".to_owned()))
}

fn escape_js_json(raw: String) -> String {
    raw.replace('<', "\\u003c")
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
    render_chunk_loader_js_with_deps(chunk_filenames, &BTreeMap::new(), &BTreeMap::new())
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
    render_chunk_loader_js_with_deps(chunk_filenames, chunk_sri, &BTreeMap::new())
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
    let chunk_deps: BTreeMap<String, Vec<String>> = shared_deps
        .iter()
        .map(|id| (id.clone(), vec![SPLIT_SHARED_CHUNK_ID.to_owned()]))
        .collect();
    render_chunk_loader_js_with_deps(chunk_filenames, chunk_sri, &chunk_deps)
}

/// Renders the chunk loader JS with SRI digests, per-bundle isolation, and general multi-shared
/// chunk dependency resolution (`chunk_deps`: chunk ID -> topologically ordered shared chunk IDs),
/// fetching all required shared chunks in parallel (`Promise.all`) with idempotent in-flight
/// deduplication, cycle rejection, and stream cleanup before instantiating each dependent chunk.
#[must_use]
pub fn render_chunk_loader_js_with_deps(
    chunk_filenames: &BTreeMap<String, String>,
    chunk_sri: &BTreeMap<String, String>,
    chunk_deps: &BTreeMap<String, Vec<String>>,
) -> String {
    let chunks_entries_json = encode_js_map_entries(chunk_filenames);
    let sri_entries_json = encode_js_map_entries(chunk_sri);
    let deps_entries_json = encode_js_dep_map_entries(chunk_deps);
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
  const __nvSharedPrefix = "{SPLIT_SHARED_CHUNK_PREFIX}";
  const __nvChunkDeps = new Map({deps_entries_json});
  const __nvDepTargets = new Set();
  for (const list of __nvChunkDeps.values()) {{
    for (const depId of list) __nvDepTargets.add(depId);
  }}
  const __nvLoaded = new Set();
  const __nvInFlight = new Map();
  const __nvPrefetched = new Map();
  const __nvSharedExports = new Map();
  const __nvIsSharedId = (id) => id === __nvSharedId || id.startsWith(__nvSharedPrefix);
  const __nvSharedImportModule = (id) =>
    id === __nvSharedId
      ? "{SPLIT_SHARED_MODULE}"
      : id.startsWith(__nvSharedPrefix)
        ? "{SPLIT_SHARED_MODULE}_" + id.slice(__nvSharedPrefix.length)
        : "{SPLIT_SHARED_MODULE}_" + id;
  const __nvCancelBody = (res) => {{
    if (res && res.body && typeof res.body.cancel === "function") {{
      Promise.resolve(res.body.cancel()).catch(() => {{}});
    }}
  }};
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
      if (!res || !res.ok) {{
        __nvCancelBody(res);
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
  const __nvLoadChunk = (chunkId, stack) => {{
    if (typeof WebAssembly !== "object") {{
      return Promise.reject(new Error(`WebAssembly is unavailable for WASM split chunk: ${{chunkId}}`));
    }}
    if (stack.has(chunkId)) {{
      return Promise.reject(new Error(`circular WASM split dependency involving chunk: ${{chunkId}}`));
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
    const deps = __nvChunkDeps.get(chunkId) || [];
    for (const depId of deps) {{
      if (depId === chunkId || stack.has(depId)) {{
        return Promise.reject(new Error(`circular WASM split dependency: ${{chunkId}} -> ${{depId}}`));
      }}
      if (!__nvChunks.has(depId)) {{
        return Promise.reject(new Error(`missing WASM split dependency ${{depId}} for chunk: ${{chunkId}}`));
      }}
    }}
    let resolveTask;
    let rejectTask;
    const task = new Promise((resolve, reject) => {{
      resolveTask = resolve;
      rejectTask = reject;
    }});
    __nvInFlight.set(chunkId, task);
    const nextStack = new Set(stack);
    nextStack.add(chunkId);
    (async () => {{
      const depTasks = deps.map((depId) => {{
        const p = __nvLoadChunk(depId, nextStack);
        p.catch(() => {{}});
        return p;
      }});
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
        __nvCancelBody(res);
        throw new Error(`failed to fetch WASM chunk ${{chunkId}}: HTTP ${{res ? res.status : "network"}}`);
      }}
      if (depTasks.length > 0) {{
        try {{
          await Promise.all(depTasks);
        }} catch (err) {{
          __nvCancelBody(res);
          throw err;
        }}
      }}
      const imports = {{ {SPLIT_ENV_MODULE}: primary }};
      for (const depId of deps) {{
        const exp = __nvSharedExports.get(depId);
        if (exp) imports[__nvSharedImportModule(depId)] = exp;
      }}
      const ct = (res.headers?.get?.("content-type") || "").toLowerCase();
      let inst;
      if (typeof WebAssembly.instantiateStreaming === "function" && ct.includes("application/wasm")) {{
        ({{ instance: inst }} = await WebAssembly.instantiateStreaming(res, imports));
      }} else {{
        const bytes = await res.arrayBuffer();
        ({{ instance: inst }} = await WebAssembly.instantiate(bytes, imports));
      }}
      if (__nvIsSharedId(chunkId) || __nvDepTargets.has(chunkId)) {{
        __nvSharedExports.set(chunkId, inst.exports);
        if (chunkId === __nvSharedId) {{
          __nvBundle._sharedExports = inst.exports;
        }}
      }}
      __nvLoaded.add(chunkId);
    }})().then(
      () => {{
        __nvInFlight.delete(chunkId);
        resolveTask();
      }},
      (err) => {{
        __nvInFlight.delete(chunkId);
        rejectTask(err);
      }},
    );
    return task;
  }};
  const __nvBundle = {{
    id: __nvBundleId,
    kind: "wasm",
    baseUrl: __nvBaseUrl,
    _wasmChunks: __nvChunks,
    _wasmChunkSri: __nvSri,
    _chunkDeps: __nvChunkDeps,
    _loadedChunks: __nvLoaded,
    _primaryExports: null,
    _sharedExports: null,
    _sharedExportsMap: __nvSharedExports,
    hasChunk: (chunkId) => __nvChunks.has(chunkId),
    isChunkLoaded: (chunkId) => __nvLoaded.has(chunkId),
    setPrimaryExports: (exports) => {{
      __nvBundle._primaryExports = exports;
      return exports;
    }},
    prefetchChunk: (chunkId) => {{
      const visited = new Set();
      const visit = (id) => {{
        if (visited.has(id) || !__nvChunks.has(id)) return;
        visited.add(id);
        const deps = __nvChunkDeps.get(id);
        if (deps) {{
          for (const depId of deps) visit(depId);
        }}
        __nvPrefetchOne(id);
      }};
      visit(chunkId);
    }},
    loadChunk: (chunkId) => __nvLoadChunk(chunkId, new Set()),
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
