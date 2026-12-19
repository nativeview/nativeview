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
   - JNI on Android (ART has no `java.lang.foreign`) and JVM 11–21. `@CriticalNative` / `@FastNative` are not used: every router entry point can take Rust locks, block on drains or call back into Java, and `host-java` is shared Java 11 code that also runs on desktop JVMs.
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
| 1 ✅ | Runtime host-side invoke entry + completion, alloc-guarded, benchmarked (`7f52b7a027`, ABI v23) | router tests + C++ caller test |
| 2 ✅ | Unified caller-client emitter for 5 languages + Kotlin JNI/FFM transports; pilot **clipboard** (`b9d527068f`, `158ad763d0`, `9a56e5b437`); events pilot **system-env**, test discovery (`4b8f867aa8`, `a65965c500`, `556223e600`); review fixes + API renames in progress | real-transport client tests per language; live on iOS Sim, Android Emu, Web, Flutter, macOS |
| 3 ✅ | Emitter-produced per-language `ApiIndex`, `/api` language switch, `<LangTabs>` include-from-example, `<LangOnly>`, `[INV:langtabs-complete]`, `[INV:spec-docs-language-neutral]` (`64391a26cc` … `5cb25a7c67`) | docs-site screenshots in all 6 languages |
| 4 | Roll out to the other 20 spec modules (parallel by family) | same checks per module |
| 5 | Specs for spec-less modules (decision 5) | same |
| 6 | UI component export docs per language | screenshots + check |
| 7 ✅ | Delete the legacy `binding = "vtable"` module emitters (`vtable_emitter.rs`, `<Pascal>HybridClient` across C/C++, Swift, Kotlin, Dart, and TypeScript), `HybridBinding::Vtable`, `HybridModuleSpec::c_name`, `HybridViewSpec::binding`, `NvHybridOwnedBytes`, and legacy Dart/Swift/TS vtable runtime helpers; migrate hybrid test fixtures onto `binding = "direct"` and simplify `#[nv_hybrid_view]` emission to pure `<View>Props` / `<View><Event>Event` data types paired with `nv codegen export` wrappers (`031dc0de3f`, `67ca870976`, plus runtime/docs cleanup) | zero `HybridBinding::Vtable`, `<Pascal>HybridClient`, or `NvHybridOwnedBytes` left; `hybrid-spec`, `codegen`, `abi`, and `host-{swift,ts,dart}` suites green |
| 8 ✅ | Node-API transport for Node / Bun / Deno / Electron under the unchanged TS clients (`packages/core/host-ts/napi/` + `napi_transport.ts`): plain `node_api.h` v8 addon over `libnv_runtime` + per-module `impl = "rust"` cdylibs + `libnv_os_modules` (`nv_os_modules_runtime_attach`). Requests borrow `TypedArray` (0 copies); async completions, push events, and `> 4 KiB` pooled sync replies return external `ArrayBuffer`s via `NvOwnedBuf` (Electron V8 sandbox fallback performs one documented copy + immediate release). Default resolution: native addon when present on Node/Bun/Deno/Electron (`NV_TS_TRANSPORT=wasm` overrides), otherwise WASM; browsers keep WASM | Measured on Node 26.1.0 & Bun 1.4.4 (darwin/arm64): N-API beats routed WASM 1.17×–3.21× on Node (0 B, 1 KiB, 1 MiB, `media-fit`, `storage 128 B`, 64 KiB push events) and 1.35×–3.00× on Bun (`media-fit`, `storage 64 KiB`, 64 KiB push events); live tests pass against `libnv_runtime`, `media-fit`, `storage`, `clipboard`, and `system-env` |

## Automatic registration & default transport contract

Every generated `<Pascal>Client()` resolves its backend through one shared `NvServiceRegistry` (`nv::host::ServiceRegistry` in C++) for **both** `impl = "host"` (platform-implemented) and `impl = "rust"` (Rust-implemented) modules. No per-app boilerplate is required: adding the module package is enough.

1. **Resolution order inside `<Pascal>Client()`**:
   - Trigger the module package's lazy registration hook (`NvServiceRegistry.ensureModuleLoaded(SERVICE_ID)` — zero startup cost; nothing runs until first client construction, and a single `swift_once`/lock guard runs it at most once).
   - **Methods**: explicit `registerProvider` override → lazy `registerDefaultProviderFactory` (`impl = "host"`, zero FFI hop) → `defaultTransport` (`RuntimeRouterTransport` / `JniNvTransport` / `FfmNvTransport` / `WasmServiceRouter`, lazily attaching one shared headless runtime transport for standalone `impl = "rust"` modules when no UI surface exists yet).
   - **Events**: explicit `defaultTransport` → explicit `registerEventTransport(SERVICE_ID)` → lazy `registerDefaultEventTransportFactory(SERVICE_ID)` (`NvLocalEventHub`, wired to OS observers only when subscribed to standalone without a runtime).
   - **Unconfigured**: when neither provider nor transport is registered, all 5 languages fail with the **exact same status `Unsupported (-2)`** (`DirectError.unavailable` in Swift, `DirectException(UNSUPPORTED)` in Kotlin/Dart, `DirectError(NV_MOD_UNSUPPORTED)` in C++, `DirectError(ModStatus.Unsupported)` in TS) and an actionable message naming the missing package — for **both** methods and event streams (never a silent empty stream: `AsyncThrowingStream` in Swift, throwing `Flow` in Kotlin, `Stream.error` in Dart, `Expected<EventSubscription, DirectError>` in C++, throwing `AsyncIterable` in TS).
   - **Tests**: `NvServiceRegistry.clear()` clears overrides, active defaults, and suppresses default factories (so unconfigured tests see nothing); `NvServiceRegistry.restoreDefaults()` re-enables module-registered defaults. `unregisterProvider(id)` removes only explicit overrides, leaving auto-registered defaults intact.

2. **Per-language module registration hook (same pattern for `impl = "host"` and `impl = "rust"`):**
   - **Swift**: add `swiftSettings: [.define("NV_MODULE_AUTOREGISTER")]` on the Swift module target in `Package.swift` and implement `internal func _nvEnsure<Pascal>Registered()` (backed by a `private let _once: Void = { ... }()`) calling `NvServiceRegistry.shared.registerDefaultProviderFactory` / `registerDefaultEventTransportFactory` (for `impl = "host"`) or `registerDefaultModuleLoader` loading the dylib + `NvDefaultRuntimeTransport.ensureAttached()` (for `impl = "rust"`). `NvRuntimeSession.init` sets `defaultTransport`; `NvDirectOsModules` registers its live host instances.
   - **Android / Kotlin**: add `androidx.startup:startup-runtime` + `AndroidManifest.xml` `<provider android:name="androidx.startup.InitializationProvider" tools:node="merge">` + `-keep` rule in `consumer-rules.pro` and an `Initializer<Unit>` registering lazy factories/loaders on `NvServiceRegistry` (and for `impl = "rust"`, loading `nv_runtime` + `nv_android_shell` + `nativeview_<cap>` + `NvDefaultTransportFactory.ensureHeadlessRuntimeTransport()`). Pure desktop JVM JARs may also supply `META-INF/services/io.github.nativeview.host.NvModuleRegistrar`. `RuntimeSurface` installs `NvDefaultTransportFactory.create(...)` (`FfmNvTransport` on JDK 22+ desktop, `JniNvTransport` on Android/JDK 11–21) as `defaultTransport`; `NvAndroidDirectHosts` registers its live Android hosts.
   - **Dart / Flutter**: declare `dartPluginClass: Nv<Pascal>FlutterPlugin` in the module's Flutter plugin `pubspec.yaml` and implement `static void registerWith()` registering lazy factories/loaders on `NvServiceRegistry` (called automatically by Flutter's `GeneratedPluginRegistrant` before `main()`). For `impl = "rust"`, the loader opens `libnativeview_<cap>` and calls `NvDefaultRuntimeTransport.ensureAttached()`. `RuntimeSession` sets `defaultTransport`; `NvDirectOsModules` registers its live hosts.
   - **C++**: pass `AUTOREGISTER` to `nv_define_os_module(...)` (which propagates `-Wl,-u,_nv_<name>_<plat>_autoregister_anchor` / `/INCLUDE:...` and aliases `nv::<name>` to the active OS leaf), and define the static registrar + `extern "C" void nv_<name>_<plat>_autoregister_anchor() {}` calling `nv::host::ServiceRegistry::register_default_provider_factory<Provider>` (type-safe via `std::type_index`, leaky singleton, DSO-exported `state()`). For `impl = "rust"`, `libnativeview_<cap>` already auto-registers onto `libnv_runtime` on load, and `<Pascal>Client{}` lazily calls `ServiceRegistry::ensure_linked_runtime_transport()`. `RuntimeSession` / host shells install `RuntimeRouterTransport` as `default_transport`.
   - **Web / TypeScript**: register lazy factories/loaders at module top level in `packages/modules/<cap>/js/web.ts` (and declare `"sideEffects": ["./dist/js/web.js", "./dist/js/index.js"]` in `package.json`). For `impl = "rust"`, auto-register onto `getDefaultWasmRouter()` (`NvServiceRegistry.defaultTransport()`).

## Phase 4 rollout checklist (per spec module)

Every `binding = "direct"` spec module (`packages/modules/<cap>/src/spec.rs`) already receives generated `<Pascal>Client` code in all 5 foreign languages from `cargo xtask codegen abi`. Module-family delegates follow this exact per-module checklist (reference pilots: `clipboard` for request/reply + async/cancel, `system-env` for `#[event]` streams):

1. **Client tests (auto-discovered by `scripts/module-sdk-tests.sh` & `scripts/host-runtimes.sh` — zero registration lists):**
   - **C++20**: `packages/modules/<cap>/cxx/tests/client_test.cpp` — cover in-process host, wire `ServiceTransport`, live `libnv_runtime` `RuntimeRouterTransport` (via `#include <nv/host/testing/runtime_loader.hpp>`), errors, async/cancel, and (if `#[event]`) RAII `EventSubscription`, multi-subscriber, retained replay, and lifetime safety.
   - **Swift 6**: `packages/modules/<cap>/apple/Tests/<TestTarget>/Client.swift` (ensure `NativeViewHostAbi` is in `Package.swift` test target deps) — cover `init(inProcess:)`, `init(transport:)`, live `NvRuntimeRouterTransport` (via `NvRuntimeLibrary.openFromEnv()`), errors, `async throws`/cancellation, and (if `#[event]`) `AsyncSequence` multi-subscriber, buffering policy, and `Task.cancel()`.
   - **Kotlin/Android**: `packages/modules/<cap>/android/src/test/kotlin/io/github/nativeview/<pkg>/<Pascal>ClientTest.kt` (ensure Robolectric + JUnit deps in `android/build.gradle.kts`) — cover in-process `Android<Pascal>Host`, `NvTransport` wire round-trip, `Result` + `suspend` wrappers, and (if `#[event]`) `EventFlow` `subscribe`, `buffered(N).collect`, multi-subscriber, and cleanup.
   - **Dart**: `packages/modules/<cap>/dart/test/client_test.dart` — cover `Dart<Pascal>Host.toClient()`, `<Pascal>Client.transport(...)`, live `RuntimeSession.routerTransport()` (`NV_RUNTIME_LIB`), and (if `#[event]`) `Stream` pause/resume buffering, `cancel()`, multi-subscriber, and malformed frame resilience.
   - **TypeScript**: `packages/modules/<cap>/js/test/client.test.ts` (update `js/tsconfig.json` `paths` + `include` for `test/*.ts` and `host-ts/test/node.d.ts`) — cover `fromHost`, `fromTransport`, `AbortSignal` cancel, and (if `#[event]`) `AsyncIterable`, `NvEventChannel` bounded `maxBuffer`, early `break`, and multi-subscriber.
   - Fix any codegen or transport bug in the shared emitter (`packages/core/codegen`) or `packages/core/host-*`, never per module.
2. **Compiled standalone examples (auto-discovered & executed by `scripts/module-sdk-tests.sh`):**
   - `packages/modules/<cap>/examples/cpp/main.cpp`
   - `packages/modules/<cap>/examples/swift/Package.swift` + `Sources/<Pascal>SwiftExample/main.swift`
   - `packages/modules/<cap>/examples/kotlin/Main.kt` (standalone desktop JVM, zero Android SDK imports)
   - `packages/modules/<cap>/examples/dart/main.dart`
   - `packages/modules/<cap>/examples/typescript/main.ts`
3. **Showcase dogfooding:** update the module's existing showcase controllers (`example/{macos,android,flutter,web}/`) to call `<Pascal>Client` instead of hand-encoding wire frames or calling internal host thunks directly.
4. **Docs `<LangTabs>` from compiled examples:** update `packages/modules/<cap>/docs/*.mdx` to include snippets via `file=` + `region=` from `packages/modules/<cap>/examples/<lang>/` (plus Rust example), remove `<cap>` from the `[INV:langtabs-complete]` allowlist, and verify `cargo xtask docs-site check`.
5. **Verification & landing:**
   - Run `scripts/module-sdk-tests.sh <cap>` (verifies all 5 languages' client tests + compiled examples).
   - Run live OS checks on macOS, iOS Simulator, Android Emulator (T3 `device_*` tools), Web (Chrome CDP), and Flutter.
   - Commit & `land` in small slices; run `test_changed` (`scripts/module-sdk-tests.sh --files ...` runs automatically via `.pi/land.json` and `scripts/test-affected.sh`) and fix any red forward.
