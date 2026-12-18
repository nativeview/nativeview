# Multi-language app SDKs

Status: in progress. Decision (user, 2026-12-18): option B. Every module's API can be called from Rust, Swift, Kotlin, Dart, C++ and TypeScript, and the API docs are generated per language from the same contract.

## Problem

- 19 of the 21 `src/spec.rs` modules are `impl = "host"`: codegen emits only the implementor side (`Hybrid<Name>Host`), so only Rust app code can call them. ADR-018 made that the published shape. This design extends it: every module also gets a caller client in every language.
- Modules without a spec (motion, gestures, router, query, i18n, markdown, …) have Rust-only APIs.
- `/api` is rustdoc-only. Only `docs/content/sdks/index.mdx` uses `<LangTabs>`. The navbar language picker changes nothing elsewhere.

## Decisions

1. **One contract:** `packages/modules/<cap>/src/spec.rs` (`#[nativeview_hybrid_spec]`) → `HybridFileSpec`. No UniFFI or Diplomat: they would add a second IDL and a second C ABI next to NvAbi/Direct-FFI.
2. **Rust is not a codegen target.** The proc macro already expands the spec in place through `nativeview_hybrid_spec::rust_emit` (that is the product path; `direct_specs.rs` already skips `HybridTarget::Rust`). Remove `HybridTarget::Rust`, `nv codegen hybrid --target rust` and the `generated.rs` round trip. Cross-language codegen tests compile a fixture crate that applies the macro to the spec directly.
3. **Every spec module gets a caller client in all 5 foreign languages**, whatever its `impl`:
   - Runtime primitive: one generated C ABI entry that lets the host side call the existing `RuntimeHostRouter` / `HostServiceRegistry` (`service_id`, `method_id`, request bytes, completion), with the same `NvHostStatus`, cancellation and `owner_tag` isolation as app→host calls. It is declared in `packages/core/abi` (NvAbi), never hand-mirrored.
   - Same-language implementation registered → the client calls it in process (no FFI hop).
   - Codegen: one "client over transport" emitter shape per target. It replaces and merges the Swift `<Name>HybridClient` and the TS `<Name>DirectWasmClient`. Transports: in-process, runtime router, WASM exports.
   - Native idioms: errors → `throws` (Swift), `Result`/exceptions (Kotlin), exceptions (Dart, TS), `std::expected` (C++). Events → `AsyncSequence` / `Flow` / `Stream` / `AsyncIterable` / callback plus RAII subscription.
4. **Kotlin: both transports behind one generated client.** The generated Kotlin client targets a small `NvTransport` interface:
   - JNI on Android (ART has no `java.lang.foreign`), using `@CriticalNative` / `@FastNative` for scalar or non-blocking calls. Also the default on JVM 11+.
   - FFM (`java.lang.foreign`, JDK 22+) on the desktop JVM: no C glue, and `Linker.Option.critical` for short calls.
   - Measured on HotSpot JDK 27 (aarch64): standard FFM is 2.8–3.7× faster than JNI for native implementations and 1.3–1.4× faster when the implementation calls back into Java. `Linker.Option.critical` is not used: it is illegal with upcalls and gains 0–2 ns where legal. An OpenJ9 run showed the opposite, but OpenJ9's FFM is not representative. Shipped: `FfmNvTransport` (Multi-Release JAR, `META-INF/versions/22`) for JDK 22+, and `JniNvTransport` for Android and JDK 11–21 (`9a56e5b437`).
5. **Modules without a spec get one.** Each gets an `impl = "rust"` spec and a caller API in every language, after the pilot proves the shape.
6. **Docs are produced by the emitters.** Each target emitter returns its generated code *and* the API items it exposes (signature in that language, `///` docs carried from the spec). These feed per-language `ApiIndex` shards. `/api` follows `DocsLanguage`; Rust keeps rustdoc.
7. **Module guides:** `<LangTabs>` snippets are included from compiled per-language examples (`packages/modules/<cap>/examples/<lang>/`) that CI builds and runs. No hand-typed signatures. `nativeview-docs-site check` plus `[INV:langtabs-complete]` fail when a spec module's page lacks a language.
8. **UI components:** the per-language API is the `nv codegen export` wrapper (SwiftUI / Compose / Flutter / Web / RN), documented through the same `<LangTabs>`.

## Phases

| # | Work | Exit check |
| :--- | :--- | :--- |
| 0 ✅ | Dart FFI suite green (generated `FieldSpec.resourceKind`, updated `NvSceneView` layout locks); codegen deletes `*.generated.*` files it no longer writes under its owned roots (`e1567b298d`, `ae4b7e14b2`) | All 5 `scripts/host-runtimes.sh` suites green |
| 0b ✅ | Remove the Rust codegen target (decision 2); tests compile specs through the macro via `nativeview_test_support::Rustc::build_hybrid_spec_lib` (`1c6e00ea58`, `c919d6a8b7`, `7ccfde589b`) | no `HybridTarget::Rust` |
| 1 | Runtime host-side invoke entry + completion, alloc-guarded, benchmarked | router tests + C++ caller test |
| 2 | Unified caller-client emitter for 5 languages + Kotlin transports; pilot **clipboard** | per-language client tests against `MemoryHostServices`; live on iOS Sim, Android Emu, Web, Flutter, macOS |
| 3 | Emitter-produced per-language `ApiIndex`, `/api` language switch, `<LangTabs>` include-from-example + check | docs-site screenshots in all 6 languages |
| 4 | Roll out to the other 20 spec modules (parallel by family) | same checks per module |
| 5 | Specs for spec-less modules (decision 5) | same |
| 6 | UI component export docs per language | screenshots + check |
