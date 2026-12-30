# `rustc_codegen_js`

A rustc codegen backend that compiles monomorphized MIR to JavaScript. rustc loads it with
`-Zcodegen-backend=<dylib>`: type checking, borrow checking, monomorphization and the standard
library's MIR stay rustc's, and where an LLVM backend would write machine code this one writes
JavaScript, with source maps, an optional minifier and an ES module mode.

NativeView uses it to run Rust where WebAssembly is unavailable, for example Safari with Lockdown
Mode enabled. Use `--web-engine dual` (WASM primary + zero-WASM JS fallback with 0 bytes downloaded
in WASM browsers) or `--web-engine js` (JS-only) with `nv build -t web` and `nv docs build`, or set
`[web].engine = "dual"` in `nativeview.toml`.

## Using with `nv build` and `nv docs build`

```sh
# Dual bundle: WASM primary (0 bytes of JS fallback fetched in normal browsers) + automatic
# zero-WASM JS fallback with SHA-384 SRI when WebAssembly is unavailable (e.g. Safari Lockdown Mode).
nv build -t web --release --web-engine dual

# JS-only bundle (skips wasm-bindgen and wasm-opt):
nv build -t web --release --web-engine js

# Documentation site dual bundle:
nv docs build --web-engine dual
```

You can also configure the default web engine declaratively in `nativeview.toml`:

```toml
[web]
engine = "dual" # "wasm" (default) | "dual" | "js"
```

Environment overrides for `nativeview_web_pack::js_codegen`: `NV_CODEGEN_JS_DYLIB`,
`NV_CODEGEN_JS_SYSROOT`, `NV_CODEGEN_JS_RUNTIME_DIR`, and `NV_CODEGEN_JS_TOOLCHAIN`.

## Status

The backend compiles `#![no_core]`, `#![no_std]`, and full `std` crates (including `web-sys` / `js-sys` / `#[wasm_bindgen]` apps with `#[wasm_bindgen(start)]` and exported struct getters/setters) against `core`, `alloc`, and `std`, which `scripts/build_sysroot.sh` (and `nativeview_web_pack::js_codegen`'s cached sysroot builder under `<target_dir>/nv-codegen-js/`) compiles into a `wasm32-unknown-unknown` sysroot. `{:?}` (`Debug`), `std::collections::{HashMap, HashSet}` (backed by a two-tier JS `Map` kernel rather than `hashbrown`), `Mutex`, `OnceLock`, `thread_local!`, link-time write-never `UsageWitness` (`UnsafeCell<bool>`) static folding (`backend/src/link/const_fold/`), dynamic lazy ESM module splitting (`-Cllvm-args=js-modules=esm -Cllvm-args=js-split-prefix=__nv_split_`, `backend/src/link/chunks/dynamic.rs`), and a zero-WASM `wasm-bindgen` runtime with incremental per-chunk binding (`backend/src/wbg/`, `runtime/{wbg,wbg_bind}.js`) are supported.

Verified in headless Chrome with `--js-flags=--jitless` (`WebAssembly` undefined; `oxc`-minified runtime `shim.js` is `70.5 KiB` raw / `18.6 KiB` gzip / `16.7 KiB` brotli):

| Crate | Mode | Raw JS | Gzip / Brotli JS | Functions | `--jitless` hydrate / mount | Verified interactions |
|---|---|---:|---:|---:|---:|---|
| `nativeview-embed-card` (`--features web`) | `js-minify=on`, `js-strip-locations=on`, `UsageWitness` folding, `oxc` | `2.14 MiB` | `514.9 KiB` gz / `382.3 KiB` br | `7,184` | `84.1 ms` cold page mount | 10/10 unused `WebBackend` subsystems stripped; renders `<svg>`; button increments `Count: 0 -> 1` and emits `on_increment`, 0 errors |
| `nativeview-docs-site` (`--web-engine dual`, ESM split) | `js-minify=on`, `js-strip-locations=on`, `js-split-prefix=__nv_split_`, `oxc` | `9.58 MiB` primary (+ `1.29 MiB` `shared`, 13 lazy chunks) | `1.93 MiB` gz / `1.35 MiB` br primary (`-57.2%` br vs unsplit `3.15 MiB`) | 13 lazy ESM chunks | `2.54 s` on `/` (`302` adopted, `0` mismatches); `3.67 s` on `/docs/getting-started/quickstart/` (`1,042` adopted, `0` lazy chunks + `0` `shared.js`) | Normal Chrome fetches `0 B` JS fallback; `--jitless` Chrome fetches `0 B` `.wasm`, hydrates `/`, `/docs/getting-started/quickstart/`, `/progress/`, `/benchmarks/`, SPA-navigates to `/examples/` and lazy-loads `chunk_pg_theme_studio`, `0` errors |

Stdlib collections and smart pointers (`HashMap`, `HashSet`, `BTreeMap`, `Vec<T>`, `String`, `Box`, `Rc`/`Arc`) use JS-native storage in the Object-model path (`patches/hash/`, `patches/btree/`, `patches/raw_vec/mod.rs`, `patches/0005-string-js-native.patch`, `patches/0006-box-rc-arc-js-native.patch`, `backend/src/interop/{hmap,vec,str,alloc_markers}.rs`): `HashMap`/`HashSet` use a direct JS `Map` for stdlib primitive, string, and `TypeId` keys with standard hashers and a hash-bucket JS `Map` fallback for all other `(K, S)` pairs; `Vec<T>` allocates plain JS `Array` buffers for non-ZST `T ∉ ByteSet` (zero allocation for ZSTs, linear memory for `T ∈ ByteSet`); and `String` keeps a native JS `string` on the fast path while lazily demoting to `Vec<u8>` on mutable byte access (`as_mut_vec`, `as_mut_str`, `into_bytes`, `into_raw_parts`).

Values use a **hybrid memory model**: by default, an integer up to 32 bits is a number, a 64 or
128 bit integer is a `BigInt`, a struct is an object, and a pointer is a `{ buf, off }` slot into
the object or array it points into. At link time, whole-program classification (`backend/src/classify/`)
identifies types observed as raw bytes (`transmute`, incompatible pointer casts, byte-observing
intrinsics, punned multi-field unions) and lowers items touching them against a byte-addressed
`ArrayBuffer` heap (`runtime/linear.js`), using a 32-bit handle table for Object-model references
stored inside byte-backed structs. Unhandled byte-reinterpretation patterns in Object-model paths are
refused at run time with a message naming the operation, never miscompiled. `docs/CONTRACT.md`
describes the value model, the pointer model, the backend options and each design decision.

See [JavaScript storage and startup](docs/STATIC-STORAGE.md) for type-erased boxes and the
repeatable Node `--jitless` startup benchmark.

Known defects:

- The emitted-JavaScript goldens in `examples/emit/` predate the move to the
  `nightly-2026-12-17` toolchain and do not match: item hash suffixes changed, and functions
  returning `()` now print a `let _0; … _0 = undefined;` they did not before.

## Layout

| path | what |
|---|---|
| `backend/` | the codegen backend (`nativeview-rustc-codegen-js`, a dylib named `rustc_codegen_js`) |
| `structurizer/` | `nativeview-structurizer`: rebuilds loops, `if`s and `switch`es from a control-flow graph |
| `js-host/` | `nativeview-js-host`: the JavaScript engine's `Map` as `HashMap`/`HashSet` for compiled programs |
| `runtime/` | the `__rt` runtime shim compiled programs call, in fragments (`scripts/env.sh` lists the order) |
| `patches/` | sysroot patches and JS-native stdlib kernels (`HashMap`/`HashSet`, `BTreeMap`, `RawVec`, `String`, `Box`/`Rc`, direct `catch_unwind`, `transmute_copy`, tagged `LazyLock`, `Rc`/`Arc` uninit `data_ptr`, `Option::as_slice` without a byte offset) applied before building the sysroot |
| `examples/no-core/` | `#![no_core]` programs against `examples/mini_core.rs`, with expected output |
| `examples/core-tests/` | `#![no_std]` programs against the backend-built `core` and `alloc` |
| `examples/emit/` | golden files of the emitted JavaScript |
| `docs/CONTRACT.md` | the design contract |

## Building and running the suites

The backend builds with the repository's pinned toolchain (`rust-toolchain.toml`, which includes
the `rustc-dev` component). Tests run under Node.js. From this directory:

```sh
scripts/build_sysroot.sh       # builds the backend, then core and alloc with it (a few minutes)
SKIP_BUILD=1 scripts/test.sh
```

`test.sh` compiles every program in `examples/no-core/` and `examples/core-tests/` to JavaScript,
runs it under `node` and compares its output with the `.expected` file next to it. Pass a test name
to run one (`scripts/test.sh 21_vec`). `JS_EXTRA_ARGS` passes backend options, for example
`JS_EXTRA_ARGS='js-minify=on' scripts/test.sh`, and `JS_RUSTC_ARGS` passes compiler flags
(`-Zinline-mir`); `scripts/matrix.sh` runs the suite in every mode. Outputs, logs and the sysroot go to `build/`, which is not tracked.

Compile one file yourself:

```sh
scripts/compile.sh examples/no-core/01_arith.rs build/01_arith.js           # #![no_core]
scripts/compile_core.sh examples/core-tests/21_vec.rs build/21_vec.js       # #![no_std], needs the sysroot
cat build/shim.js build/21_vec.js scripts/entry.js | node -
```

The backend's own unit tests and the structurizer's tests run with the workspace tests
(`cargo nextest run -p nativeview-rustc-codegen-js -p nativeview-structurizer`).
`scripts/check-all.sh --only codegen-js` runs the sysroot build and `test.sh`; run it
when anything under this directory changes.

## Origin and license

Vendored from the Topcoat `rustc_codegen_js` spike by GoldStrikeArch
([tokio-rs/topcoat#275](https://github.com/tokio-rs/topcoat/pull/275), branch `spike/rust-js` of
`GoldStrikeArch/topcoat`), ported to `nightly-2026-12-17`. MIT licensed; see `LICENSE`.
