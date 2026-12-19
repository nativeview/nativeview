# @nativeview/host (TypeScript)

Zero-dependency ESM TypeScript NV host runtime. It uses only erasable syntax (`erasableSyntaxOnly`),
so Node runs the sources directly and any bundler can consume them.

**64-bit rule:**

- Keys and digests are `Key64(lo, hi)` of unsigned 32-bit halves. XXH64 runs on plain numbers with
  every intermediate below 2^53, so it needs no BigInt in the hot loop.
- An `i64` wire value is an exact `bigint` (`readI64`) or exact halves (`readI64Bits`).
- A 64-bit value is never passed through `Number(...)`. The ast-grep rule
  `no-unsafe-bigint64-to-number` enforces this.

Every index, count and offset must be an integer. `NaN`, `Infinity` and fractions throw instead of
slipping past a bounds check. This covers `Key64` halves, `BinWriter` capacity, and layout strides.
`FieldSpec` is a nominal class that is validated when constructed. A container mark is a branded
`BinMark` carrying the generation, so a stale or already-closed mark is rejected, and a rejected
write leaves no bytes.
Strings reject lone surrogates (`isWellFormed`), are encoded in place with `encodeInto`, and keep a
leading BOM.

| File | Contents |
|---|---|
| `src/key64.ts` | `Key64`, with `bigint` and safe-integer conversions that throw instead of rounding |
| `src/utf8.ts` | Strict `isValidUtf8`, BOM-preserving `UTF8_DECODER`, in-place code-point encoding |
| `src/xxh64.ts` | `Xxh64Hasher`, `xxh64`, `constId`: canonical XXH64, bit-identical to Rust `nativeview-hash` |
| `src/bin_codec.ts` | `BinReader` / `BinWriter`, the `NvBinValue` format, `BinMark` (generation-checked container marks) |
| `src/table_reader.ts` | `FieldKind`, `OptEncoding`, `FieldSpec`, `decodeLength`, `decodeGridLine`, `rgba`, `TableReader` |
| `src/scene_reader.ts` | `SceneReader` over slabs or `SceneReader.fromLinearMemory(memory, ptr, layout, schema)`, inheritance & `EventSet` helpers |
| `src/event_batch.ts` | Uniform 64-byte `NvEvent` `EventBatchBuilder`, `EventBatchReader`, `EventView`, and `NV0V` v2 wire codec |
| `src/hybrid_runtime.ts` | `HybridStatus`, `HostStatus`, `HybridError`, `DynamicValue`, WASM linear-memory hybrid call helpers |
| `src/js_value.ts` | 53-bit-safe plain JS <-> `NvBinValue` codec (`encodeJsValue`, `decodeJsValue`, `writeJsValue`, `readJsValue`) |
| `src/runtime/napi_transport.ts` | Zero-copy Node-API (`NAPI_VERSION 8`) transport (`NapiRuntimeSession`, `NapiRuntimeBridge`, `tryAutoLoadNativeModule`, `resolveDefaultTransport`) for Node, Bun, Deno, and Electron |
| `napi/` | Plain `node_api.h` C++20 addon (`addon.cpp`, `modules.cpp`, `session.cpp`, `runtime.hpp`, `CMakeLists.txt`, `build.mjs`) against generated `nv_runtime_abi.generated.h` |

## Node-API native transport (Node / Bun / Deno / Electron)

In Node, Bun, Deno, and Electron, `@nativeview/host` can route calls to `libnv_runtime`, per-module
`impl = "rust"` cdylibs (`libnativeview_media_fit`, `libnativeview_storage`, `libnativeview_http`,
...), and desktop `impl = "host"` modules (`libnv_os_modules`: `clipboard`, `system-env`,
`filesystem`, `secure-store`, `haptics`, `linking`) through the unchanged generated TypeScript
clients (`MediaFitClient`, `StorageClient`, `ClipboardClient`, `SystemEnvClient`, ...).

- **Build addon**: `node packages/core/host-ts/napi/build.mjs` (or CMake on `packages/core/host-ts/napi`).
- **Zero-copy boundaries**:
  - Requests borrow the caller's `Uint8Array` / `TypedArray` / `DataView` / `ArrayBuffer` directly
    into native (`0` copies).
  - Sync replies `> 4 KiB` write into pooled resident native memory (`LargeBufPool`) and return as
    external `ArrayBuffer`s (`0` extra copies, `0` kernel page faults, `0` V8 `calloc` zero-fill).
  - Async completions and push events transfer Rust's `NvOwnedBuf` (`NvSharedBytes` / `Box<Vec<u8>>`)
    directly into V8/JSC as external `ArrayBuffer`s with a release finalizer (`0` copies).
  - **Electron V8 sandbox forced copy**: Electron builds with the V8 memory cage reject external
    `ArrayBuffer`s (`napi_no_external_buffers_allowed`). The addon detects this cleanly, clears any
    pending exception, performs a single copy into a sandbox-owned `ArrayBuffer`, immediately calls
    `NvOwnedBuf.release`, and increments `session.stats().forcedCopies`.
- **Default resolution**: `resolveDefaultTransport()` prefers the native Node-API
  `RuntimeRouterTransport` on Node/Bun/Deno/Electron when `nv_host_napi.node` and `libnv_runtime`
  are available (unless `NV_TS_TRANSPORT=wasm`), and falls back cleanly to `WasmServiceRouter`.
  Browsers always use WASM without probing Node APIs.

## Generated data & consumption

`nv codegen abi` writes `src/generated/nv_abi.generated.ts`, `nv_tables.generated.ts`, and `scene_facts.generated.ts` (exported from `@nativeview/host`), and `test/hash_vectors.generated.ts` (all gitignored). `src/generated/` holds core outputs only: module table mirrors and flat-op decoders (e.g. `nv.res.draw_list`) go to their module's `packages/modules/<cap>/ts/` leaf and npm package (`@nativeview/canvas`) [INV:core-generated-core-only].

In-repo module packages run their tests against this package's sources with `node --import packages/core/host-ts/test/resolve_source.mjs --test …`: the hook resolves `@nativeview/host[/<subpath>]` through the `@nativeview/source` export condition.

Generated `<stem>_hybrid.generated.ts` clients and `<nv-*>.generated.js` Web Components import `'@nativeview/host'`. Because this package exports `./src/index.ts` directly (erasable TypeScript, no committed `dist/` build artifacts), browsers and apps consume generated files through a TS-aware bundler (Vite, esbuild, Rollup, webpack) or workspace package resolver; Node runs them directly with native type-stripping when resolved outside `node_modules/`.

## Verify

`scripts/host-runtimes.sh ts` runs this suite. `scripts/check-all.sh` runs it too (`--only host-ts` for this one alone).

```bash
node --test packages/core/host-ts/test/*.test.ts
npx -y -p typescript tsc --noEmit -p packages/core/host-ts/tsconfig.json
```

The `tsc` check needs no install: `test/node.d.ts` declares the small `node:test` /
`node:assert` surface the suites use.
