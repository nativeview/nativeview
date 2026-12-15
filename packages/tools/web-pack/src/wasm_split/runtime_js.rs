//! Emits the tiny `document.__nvHost.loadWasmChunk(chunkId)` JS runtime helper injected into
//! bundled entry modules when WASM split chunks are present.

use std::collections::BTreeMap;

use super::SPLIT_ENV_MODULE;

/// Renders the self-contained ES module snippet that installs `document.__nvHost.loadWasmChunk`
/// (with `globalThis.__nvHost` fallback for non-DOM environments such as Node.js/Workers).
///
/// `chunk_filenames` maps `chunk_id` -> sibling filename (e.g. `"chunk_alpha.a1b2c3d4e5f6.wasm"`)
/// resolved relative to `import.meta.url`.
#[must_use]
pub fn render_chunk_loader_js(chunk_filenames: &BTreeMap<String, String>) -> String {
    let chunks_json =
        serde_json::to_string(chunk_filenames).unwrap_or_else(|_| "{}".to_owned());
    format!(
        r#"const __nv_wrap_split_init = (() => {{
  const __nvSplitRoot = typeof document !== "undefined" ? document : globalThis;
  const __nvHost = (__nvSplitRoot.__nvHost = __nvSplitRoot.__nvHost || {{}});
  const __nvChunks = {chunks_json};
  const __nvLoaded = new Set();
  const __nvInFlight = new Map();
  __nvHost._wasmChunks = Object.assign(__nvHost._wasmChunks || {{}}, __nvChunks);
  __nvHost.setPrimaryExports = (exports) => {{
    __nvHost._primaryExports = exports;
    return exports;
  }};
  __nvHost.loadWasmChunk = (chunkId) => {{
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
    const url = new URL(rel, import.meta.url);
    const imports = {{ {SPLIT_ENV_MODULE}: primary }};
    const loadFromBytes = async (res) => {{
      if (!res.ok) {{
        throw new Error(`failed to fetch WASM chunk ${{chunkId}}: HTTP ${{res.status}}`);
      }}
      const bytes = await res.arrayBuffer();
      await WebAssembly.instantiate(bytes, imports);
    }};
    const task = (async () => {{
      if (typeof WebAssembly.instantiateStreaming === "function") {{
        try {{
          await WebAssembly.instantiateStreaming(fetch(url), imports);
        }} catch (_) {{
          const res = await fetch(url);
          await loadFromBytes(res);
        }}
      }} else {{
        const res = await fetch(url);
        await loadFromBytes(res);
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
