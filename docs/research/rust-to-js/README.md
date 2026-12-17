# Running NV web apps without WebAssembly (Safari Lockdown Mode)

Research note, 2026-12-17 (HEAD `b7cdc67a1f`, rustc stable, wasm-bindgen 0.2.130, binaryen 133,
polywasm 0.2, Chrome 1xx headless, Node 26). Question: which projects can turn our Rust into
JavaScript, how efficient is the result, and can our real docs app run on it?

## Answer

1. **Running the WASM we already ship as JavaScript works today, with no source changes.**
   [polywasm](https://github.com/evanw/polywasm) runs the unmodified production
   `nativeview_docs_site` bundle (externref table, split chunks, all wasm-bindgen glue) in Chrome
   with WebAssembly removed (`--js-flags=--jitless`). It adopted all 587 SSR nodes with 0 mismatches
   and client navigation worked.
2. **It is slow, because Lockdown Mode also disables the JIT.** Hydration took 9–10 s against
   1.1–1.9 s natively. Client navigation took 2–13 s against 57–175 ms. Any WASM→JS route runs
   linear-memory code on an interpreter, so the fallback must do much less work than the WASM path.
   It cannot simply be the same app run slower.
3. **Binaryen `wasm2js` (ahead of time) also works, after five fixes** (below). Its output hydrates
   our app exactly like native WASM of the same build. Without a JIT it is no faster than polywasm on
   our workloads. Its advantages are: no `eval` (CSP-safe), and 5–20× faster than polywasm on i32/f64
   code when the JIT is on (WASM disabled by policy, not Lockdown). Costs: a second `wasm-release`
   build without reference types, about 22% more Brotli bytes, and split chunks are not solved.
4. **Compiling Rust MIR directly to JS is not viable for NV yet.** The only real compiler, the Topcoat
   `rustc_codegen_js` spike, has no `std`, no `HashMap`, no `Debug`/`unwrap` and no wasm-bindgen.
   It is nightly-pinned with one author. Its output model is the most promising long term:
   idiomatic JS objects, 9.8 KB Brotli, near vanilla JS on DOM work. Pure data-structure code still
   ran about 60× slower than idiomatic JS.

Recommended path:
- (a) Lazy-load polywasm only when `WebAssembly` is missing.
- (b) In fallback mode, give navigation back to the browser (full SSR page loads) and hydrate only
  islands that need Rust.
- (c) Add an AOT wasm2js target to `nativeview-web-pack` only for apps that must keep a strict
  no-`eval` CSP.

## The constraint: no WASM and no JIT

Apple: in Lockdown Mode, "certain complex web technologies, like just-in-time (JIT) JavaScript
compilation, are disabled" ([newsroom, 2022](https://www.apple.com/newsroom/2022/07/apple-expands-commitment-to-protect-users-from-mercenary-spyware/)).
`WebAssembly` is undefined
([polywasm README](https://github.com/evanw/polywasm#why-does-this-exist),
[leptos#4382](https://github.com/leptos-rs/leptos/issues/4382), which Leptos closed as not planned).
V8 with `--jitless` has the same shape: no `WebAssembly` global, interpreter only. The harness below
uses it as the Lockdown stand-in. Real Safari (JSC LLInt) is still unverified; polywasm's own
benchmark puts Safari no-JIT about 2.6× slower than Chrome no-JIT.

## Projects

| Project | Kind | Fit for an existing wasm-bindgen app | Status |
|---|---|---|---|
| [evanw/polywasm](https://github.com/evanw/polywasm) | `WebAssembly` API polyfill; translates each function to JS on first call (`new Function`) | **Runs our prod bundle unmodified** (verified). Needs CSP `'unsafe-eval'`. Has bulk memory, reference types and multi-value; no SIMD and no traps | 718★, MIT, written for Lockdown Mode, used by the esbuild playground; 32 KB min / 10.6 KB gzip |
| [Binaryen wasm2js](https://github.com/WebAssembly/binaryen#wasm2js) | AOT wasm → asm.js-style JS module | Works after five fixes (below). No eval | Maintained (Emscripten's JS path). wasm-bindgen's `examples/wasm2js` is gone and [#4234](https://github.com/wasm-bindgen/wasm-bindgen/issues/4234) is open |
| Emscripten `-sWASM=0` | C/Rust via `wasm32-unknown-emscripten` | Different ABI from wasm-bindgen; [documented as deprecated](https://github.com/emscripten-core/emscripten/blob/main/site/source/docs/tools_reference/settings_reference.rst) | — |
| [Topcoat `rustc_codegen_js`](https://github.com/tokio-rs/topcoat/issues/275) ([branch](https://github.com/GoldStrikeArch/topcoat/tree/spike/rust-js/spike/rustc-codegen-js)) | rustc backend: monomorphized MIR → readable JS objects; i64 as BigInt | No `std`, `HashMap`, `Debug`/`unwrap`, unwinding or wasm-bindgen; DOM through its own `#[js_extern]` | Spike, one author, pinned `nightly-2026-07-27`, idle since 2026-08-01 |
| [Xyndra/rustc_codegen_js](https://github.com/Xyndra/rustc_codegen_js) | rustc backend, positional-array structs | [Rejects](https://raw.githubusercontent.com/Xyndra/rustc_codegen_js/HEAD/doc/limitations.md) `dyn`, raw pointers, async and HashMap | "primarily vibe-coded", Oct 2026 |
| xbwwj / RustyNoedar `rustc_codegen_js`, [ticki/cyano](https://github.com/ticki/cyano) | design notes / empty / MIR→JS from 2016 | — | not usable |
| `asmjs-unknown-emscripten`, stdweb/cargo-web | old asm.js target | Target [removed in Rust 1.76](https://github.com/rust-lang/rust/pull/117338) | dead |
| Topcoat `$()`, [rust-to-ts](https://github.com/tamusjroyce/rust-to-ts) | `syn` expression → JS string | Toy subsets; Topcoat tracks five server/browser divergence bugs from this approach | — |

Topcoat spike numbers
([RESULTS.md](https://github.com/GoldStrikeArch/topcoat/blob/spike/rust-js/spike/rustc-codegen-js/bench/RESULTS.md)).
All are from js-framework-benchmark with the JIT on. Its entries are non-keyed, while geomean is
measured against keyed vanillajs; non-keyed vanillajs scores 0.85.

| Implementation | Geomean | Brotli | First paint |
|---|---:|---:|---:|
| topcoat-vanilla | 0.98 | 9.8 KB | 81.6 ms |
| topcoat-island | 2.76 | 21.2 KB | 47.9 ms (SSR) |
| Leptos (WASM) | 1.16 | 48.8 KB | 241 ms |

On pure logic (the benchmark store with no DOM), its output ran 60× slower than OCaml/Melange
(4.6 ms vs 0.077 ms per iteration) and came out 16–23× larger. No measurement without the JIT exists.

## Experiments

### polywasm on the production bundle (live nativeview.org, `hydrate.mjs`)

Production bundle: `nativeview_docs_site.wasm`, 9,933,586 B (2.37 MB Brotli). It has two tables
(`funcref` and wasm-bindgen's `externref`) and 577 imports from the glue and 20 snippets.

| Mode | Hydration (nodes / mismatches) | Navigation: quickstart → CLI → quickstart → CLI |
|---|---|---|
| native WASM | 1.1–1.9 s (587 / 0) | 57, 175, 67, 135 ms |
| jitless, no fallback | `ReferenceError: WebAssembly is not defined`; SSR page stays static | — |
| polywasm, JIT on | 7.0 s (587 / 0) | — |
| **polywasm, jitless** | **9.0–10.3 s (587 / 0)** | **1.9 s, 13.0 s, 5.8 s, 12.0 s** |

- polywasm instantiates in 12–48 ms because it translates functions lazily. The cost is in execution.
- Repeat navigations stay slow (5.8 s for the quickstart page when warm), so the bottleneck is
  interpreted execution, not translation.
- The JS heap reached 200–300 MB without the JIT.

### wasm2js on the same app (`wasm2js.sh`)

Each step below was required:

1. **Two tables → "modules with multiple tables are not supported yet".** Reference types are on by
   default since Rust 1.82, so wasm-bindgen moves JS objects into an externref table. Building with
   `-C target-cpu=mvp` is not enough. The precompiled `std` still declares `reference-types` in the
   linked `target_features` section, and wasm-bindgen then fails with "failed to find the
   `__wbindgen_externref_table_alloc` function". **Fix:** strip `target_features` before
   wasm-bindgen. It then uses its JS heap slab, leaving one `funcref` table.
2. **Post-MVP ops** (`trunc_sat`, sign-ext) → `--llvm-nontrapping-fptoint-lowering --signext-lowering`.
   Keep `memory.copy/fill` unlowered and pass `--enable-bulk-memory` to wasm2js, which emits
   `copyWithin`/`fill`. Lowering them to byte loops made string-heavy code about 1.6× slower under the JIT.
3. **"the name nvHostModule cannot be imported from two different modules yet".** Two snippets
   export the same name. **Fix:** rename all 577 imports to `i.f<k>` and map them back in the shim.
4. **`RangeError: offset is out of bounds` in `passArray8ToWasm0`.** wasm2js's `memory.grow` copies into
   a new `ArrayBuffer` but leaves the old one attached. wasm-bindgen only refreshes its cached
   `Uint8Array` when `byteLength === 0`, so it kept writing into the old memory. **Fix:** grow with
   `buffer.transfer(newSize)`, which detaches the old buffer the way real WASM does
   (Safari 17.4+, Chrome 114+).
5. **Split chunks** (`chunk_<id>.wasm` from `nativeview-web-pack`) import the primary module's memory
   and table and load through `WebAssembly.instantiate`. **Not solved:** each chunk would need its own
   wasm2js module sharing the primary's heap and dispatch table.

Size, from the same MVP build:

| Artifact | Raw | Brotli |
|---|---:|---:|
| `wasm-opt -Oz`, stripped `.wasm` | 7.83 MB | 2.71 MB |
| wasm2js output | 41.7 MB | 3.97 MB |
| wasm2js output + esbuild minify | 15.4 MB | **3.29 MB (1.22×)** |

Same build, same page:

- The page HTML is from the deployed commit, so every variant adopts 43 nodes with 4 mismatches.
  Native WASM of the same build gives identical numbers, so this is build skew, not wasm2js.
- Hydration: native 5.5–6.5 s, wasm2js JIT 6.2–6.5 s, **wasm2js jitless 9.1–9.2 s**, polywasm
  jitless 9.1–9.6 s.
- Instantiating the 15 MB module takes 26–29 ms with the JIT and 110–115 ms without, excluding parse.
- Navigation could not be measured, because of the skew.

### Execution throughput (`bench.mjs`, `kernel/`)

One Rust kernel, four workloads: i32 rect math, `HashMap<u64,_>` (SipHash is u64 arithmetic),
`format!` + `sort` of 30k strings, and f64 trig. All runtimes returned identical results.

Medians of 3 runs, in ms. The machine was heavily loaded (load average ≈ 95), so expect ±2×
between runs; treat the numbers as ratios.

| Runtime | i32 | i64 / HashMap | strings | f64 |
|---|---:|---:|---:|---:|
| native WASM | 6 | 54–134 | 17–20 | 8 |
| wasm2js, JIT | 7 | 170–905 | 260–600 | 44–250 |
| polywasm, JIT | 8–137 | 1,080–3,040 | 690–870 | 215–270 |
| **wasm2js, jitless** | 275–1,710 | 5,000–10,900 | 2,200–4,000 | 1,300–2,400 |
| **polywasm, jitless** | 870–1,480 | **2,600** | 2,650–3,200 | 1,300–1,600 |

- Without the JIT, both are roughly 100–300× slower than native WASM, and neither wins overall.
- polywasm keeps i64 as `BigInt`. wasm2js splits i64 into i32 pairs with helper calls, which costs
  more on an interpreter.
- With the JIT, wasm2js output becomes asm.js-shaped code that V8 optimizes well.

## What this means for NV

- **Ship polywasm as a lazy fallback in the boot plan** (`packages/framework/web-delivery`,
  `WebBootPlan`). Feature-detect `typeof WebAssembly === "undefined"` (not Lockdown itself), then
  `import()` polywasm (10.6 KB gzip) and install it before `init()`. Normal users download nothing
  extra. This needs no build change, and split chunks and externref keep working.
  - Apps that send a strict CSP must add `'unsafe-eval'` for this path. `nativeview-ssr`
    generates nonce-based CSP, and nativeview.org currently sends no CSP header.
- **The fallback must do less.** Client navigation at 2–13 s is far slower than a full document load
  of an SSR page. In fallback mode the router should leave `<a href>` navigation to the browser, and
  only islands that need Rust should hydrate. That is the progressive-enhancement layer from the
  earlier proposal: HTML/CSS first, then WASM, or WASM→JS where WASM is missing.
- **AOT wasm2js is a later web-pack target, not the default.** It is worth it only for strict-CSP
  apps or "WASM off, JIT on" environments. It needs:
  - a second `wasm-release` build without reference types (6 m 44 s locally)
  - fixes 1–4 above, moved into `nativeview-web-pack`
  - split-chunk support
  - about 22% more transfer
- **Direct Rust→JS:** watch the Topcoat spike. Its object model gives the best output, but NV would
  have to own a nightly rustc backend and drop `std`/`HashMap`/web-sys in browser code.

## Reproduce

```sh
npm i playwright-core polywasm                      # in this directory
node hydrate.mjs native ; node hydrate.mjs jitless-poly ; node hydrate.mjs poly

# wasm2js build of the docs cdylib (separate target dir: different target features)
CARGO_TARGET_DIR=target/mvp-exp \
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="-C target-cpu=mvp -C link-arg=--emit-relocs" \
  cargo rustc --locked -p nativeview-docs-site --lib --crate-type cdylib --no-default-features \
  --features web --target wasm32-unknown-unknown --profile wasm-release
docs/research/rust-to-js/wasm2js.sh target/mvp-exp/wasm32-unknown-unknown/wasm-release/nativeview_docs_site.wasm \
  /tmp/w2js nativeview_docs_site
W2JS_DIR=/tmp/w2js NONAV=1 node hydrate.mjs jitless-w2js   # page HTML must match the build's commit

# kernel throughput: see the header of bench.mjs
```

Not yet verified: real Safari in Lockdown Mode (JSC LLInt instead of V8 Ignition), and navigation
timing for wasm2js against same-commit HTML. That measurement is blocked because HEAD's docs build
currently fails validation (`modules/ai` references an unregistered `module-ai` LiveDemo, and
`_meta.toml` entries are missing).
