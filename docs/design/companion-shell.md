# Native View Companion Shell — Architecture & Design

**Status:** Phases 0–3 shipped (all 5 OS shells, `nv dev --companion`, `nv build --companion`, release CI); 5-OS live release QA open in `docs/BACKLOG.md`
**Backlog Item:** [docs/BACKLOG.md](../BACKLOG.md) — *Native View Companion Shell*
**Related Docs:** [docs/architecture.md](../architecture.md), [docs/design/release-pipeline.md](./release-pipeline.md), [docs/iteration-speed.md](../iteration-speed.md), [docs/research/wasm-size/boundary.md](../research/wasm-size/boundary.md)

---

## 1. Goals, Locked Decisions & Non-Goals

### Product Vision

The **Native View Companion Shell** is a single downloadable native application across **iOS, macOS, Android, Windows, and Linux** that unifies two workflows in one host:

1. **Zero-server universal URL loading (`nv://open?url=...` + Universal/App Links + QR + URL bar)**: Open any Native View Engine site or app hosted on static storage (such as `https://nativeview.org/docs/modules/camera` on GitHub Pages) natively on real UIKit, AppKit, Jetpack Compose, Win32/Direct2D, and GTK4 views with real device capabilities (`camera`, `motion`, `haptics`, `notifications`, `charts`, `media-picker`, `webview`, `video`, etc.).
2. **First-class local development live reload (`nv://pair?...`)**: Scan or open any `cargo nv dev` / `cargo nv pair` QR code or deep link to stream `NV02` scene deltas and bidirectional Direct-FFI host RPCs over QUIC / WebTransport / WSS directly from a workstation.

### Locked Architectural Decisions

| Axis | Decision | Rationale |
| :--- | :--- | :--- |
| **Guest ABI & Engine** | Dual-backend `GuestBackend` over one raw `wasm32-unknown-unknown` linear-memory NV ABI (`nv_host` imports + `nv_guest` exports): Apple `JavaScriptCore.framework` (`engine-jsc`) on iOS/macOS/tvOS/visionOS, and `wasmi` 2.0.x (`engine-wasmi`) on Android/Windows/Linux/watchOS | One `.wasm` binary serves all 5 OSes. Remote native `dlopen()` is ruled out by security (raw process RCE bypassing every origin/permission check), OS enforcement (iOS AMFI, Android API 29+ SELinux blocking `dlopen` in app data, notarized macOS Hardened Runtime Library Validation, Windows MSIX integrity), and a 7× cross-compile matrix. Layout, text shaping, compositing, GPU paint, shaders, declarative motion, image decoding, and native OS views all run at native machine speed outside WASM; WASM executes reactive state diffs and guest `MotionValue` tracks. On Apple platforms, `nativeview-companion` enables only `engine-jsc` (zero `wasmi` in `.ipa`/App Clip/macOS companion archives), linking the system `JavaScriptCore.framework` (0 bytes of VM overhead, Wasm LLInt on iOS, OMG JIT on macOS) with pre-instantiation Memory/Table limit clamping and deterministic `wasmparser` fuel instrumentation. On Android/Windows/Linux, `wasmi` 2.0.x provides a pure-Rust interpreter with zero C/sys/JIT/`fnv`/`serde_json`. |
| **Native Host Shells** | All-native OS shells over `libnv_runtime`: `hosts/ios-shell` (UIKit), `hosts/macos-shell` (AppKit), `packages/packs/standard-android` (Compose `NvHostActivity`), `hosts/windows-shell` (Win32+D2D), `hosts/gtk-shell` (GTK4) | Real platform views (`UIView`, `NSView`, Compose, Win32, GTK4) plus real `WebView`, `Video`, and `Camera`. All 5 already support atomic live switching on `SurfaceRuntime` (`attach_app` ↔ `pair_connect`). Closing their small module/deep-link gaps benefits every NativeView app built via `nv build`. |
| **iOS Distribution (v1)** | TestFlight / developer distribution for v1 | Using Apple's system `JavaScriptCore.framework` (`engine-jsc`) avoids embedding a third-party bytecode interpreter and aligns with the WebKit/JSC runtime requirement in App Store Review Guidelines 2.5.2 and 4.7. However, arbitrary third-party URL execution still triggers Guideline 4.7 (mini-app catalog, age-rating, and in-app purchase rules) and 2.5.2 review scrutiny, so v1 ships via TestFlight / developer distribution while retaining per-origin consent (4.7.3) and system-JSC execution so a scoped App Store Developer Companion channel can ship later without architectural changes. |
| **Escape Hatch UX** | Host-isolated Dev Sheet (shake on mobile, `Cmd/Ctrl+Shift+K` + OS menu bar on desktop, optional dismissible corner pill) | Zero persistent chrome stealing safe-area or full-screen immersion; rendered in an isolated host-owned surface so a hung, trapped, or hostile guest cannot block exit or spoof permissions. |
| **Rollout & Signing** | All 5 OSes in lockstep from Phase 2; full CI signing pipeline with graceful unsigned/ad-hoc fallback when CI secrets are unset | Keeps platform parity across desktop and mobile from day one without blocking CI before Apple/Android/Windows production certificates are provisioned. |

### Non-Goals

- Running untrusted remote native `.dylib` / `.so` / `.dll` binaries from `https://` URLs. (Local desktop `--dylib` loading already exists in `libnv_runtime` for local developer files on disk.)
- Embedding `wasmi` or Companion Launcher code inside `packages/core/runtime` (standalone NativeView apps built with `nv build` must pay zero binary or dependency overhead).
- Implementing WASI Preview 2 / Component Model (`wit-bindgen`) in v1.
- Shipping a public third-party consumer app store catalog inside the iOS App Store build.

---

## 2. System Architecture & Layer Placement

```
┌────────────────────────────────────────────────────────────────────────────┐
│ Thin OS Companion Hosts (iOS UIKit · macOS AppKit · Android Compose ·      │
│                          Windows Win32/D2D · Linux GTK4)                   │
│  • 1–2 thin call-site hooks in hosts/* (real glue in companion/{os})       │
│  • Native OS modules registered in DirectHostRegistry + WireBridgeRegistry │
│  • Primary SurfaceRuntime (Launcher / WasmGuestApp / PairSession)          │
│  • Secondary host-owned SurfaceRuntime (Dev Sheet modal/popover/app-scene) │
└──────────────────────────┬───────────────────────────────┬─────────────────┘
                           │ Unified Companion staticlib   │ (or libnv_companion_android.so
                           │ re-exporting NvRuntimeApi +   │  with JNI bindings on Android)
                           │ nv_companion_* C ABI          │
                           ▼                               ▼
┌────────────────────────────────────┐   ┌───────────────────────────────────┐
│ packages/core/runtime              │   │ packages/framework/companion      │
│ (libnv_runtime — ZERO WASM)        │◄──│  • runtime/ (single staticlib     │
│  • SurfaceRuntime + LaidOutScene   │   │    combining runtime + companion) │
│  • NvSceneView + SceneReader       │   │  • CompanionController (router)   │
│  • ReconnectingWireClient (nv pair)│   │  • CompanionLauncherApp (view!)   │
│  • Shared DirectWireDispatcher     │   │  • DevSheetApp (view!, isolated)  │
│  • DirectHostRegistry / EventHub   │   │  • {apple,android,windows,gtk}/   │
└────────────────────────────────────┘   └─────────────────┬─────────────────┘
                                                           ▼
                                         ┌───────────────────────────────────┐
                                         │ packages/framework/guest-wasm     │
                                         │  • WasmGuestApp: RuntimeApp       │
                                         │  • GuestBackend: Apple JSC        │
                                         │    (engine-jsc) / wasmi 2.0.x     │
                                         │    (engine-wasmi) w/ fuel + RAM   │
                                         │  • OriginPolicyProxy (19+ mods)   │
                                         │  • NV02 URI/Image sanitizer       │
                                         │  • ManifestLoader (shared         │
                                         │    JsonScanner) + SHA-256 Cache   │
                                         └─────────────────┬─────────────────┘
                                                           │ 5 non-re-entrant nv_host imports
                                                           │ 10 nv_guest exports
                                                           ▼
                                         ┌───────────────────────────────────┐
                                         │ Guest .wasm (wasm32-unknown-      │
                                         │              unknown, ~200-350KB) │
                                         │  • export_nv_wasm_app!(MyApp)     │
                                         │  • ReactiveSurface -> NV02 / NV0V │
                                         │  • Wire<Mod>Client<WasmHostTrans> │
                                         └───────────────────────────────────┘
```

### Single-`staticlib` Linkage & Placement (Invariant Audit)

Linking two Rust `staticlib` archives (`libnv_runtime.a` + `libnv_companion.a`) into one native executable causes duplicate `std` / `__rust_alloc` / panic-handler symbol collisions. Similarly, `packages/core/host-java/jni` (`libnv_android_shell.so`) lives inside `packages/core/*` and cannot depend on `packages/framework/*`, while `HOST_PROD_LOC` and `APPROVED_HOST_CMAKE_TARGETS` are shrink-only ratchets.

To satisfy every invariant cleanly:

| Crate / Location | Responsibility | Invariants Satisfied |
| :--- | :--- | :--- |
| `packages/core/codec` | Lift shared `JsonScanner` (currently in [protocol_json.rs](../../packages/framework/rpc/src/protocol_json.rs:80)) so manifest parsing reuses one `#![forbid(unsafe_code)]` RFC 8259 scanner. | `[INV:core-zero-native-cxx]`. |
| `packages/core/abi` (`src/sink/bridges.rs`, `src/sink/wasm_host.rs`) | Add `WasmHostTransport: ByteTransport` calling the non-re-entrant `nv_host` linear-memory imports alongside `export_wasm_direct_alloc!()`. | Pure Rust, zero C/sys deps, zero `serde_json`. |
| `packages/core/engine` (`src/app/wasm_export.rs`) | Add `export_nv_wasm_app!(MyApp)` alongside `export_nv_app!`, adapting any `NvApp` to the raw WASM guest exports (`NV02`, `NV0V`, `NVHB`, `TickDemand`, `NodePublishOverride`, `NvBinValue` props, pointer captures, Direct-FFI callbacks). | `wasm32`-clean, zero `wasm-bindgen`/`web-sys`, zero module deps. Distinct macro name keeps `[INV:app-export-leaf-only]` unambiguous (guest WASM crates remain leaf `cdylib`s). |
| `packages/core/runtime` | **Zero WASM deps.** Only universal engine improvements: (1) factor the shared `DirectWireDispatcher` (call dispatch, `HostOpsKeepAlive`, 256 in-flight cap, `method_id == 0` cancel, `DirectEventHub` observation) from [pair/rpc/mod.rs](../../packages/core/runtime/src/pair/rpc/mod.rs:1) so `pair/rpc` and `WasmGuestApp` share one core; (2) `nv://pair` close-request wire reply (`NvWireKind::DispatchOutcome`); (3) `RuntimeApp::set_host_platform(PlatformOs, PlatformKind)`. | Keeps standalone app binaries free of `wasmi`/HTTP/Companion bloat (`[INV:companion-runtime-zero-wasm]`). |
| `packages/modules/http` | Standalone Direct-FFI module (`interface_id = 0x0023`) backed by **one** shared SSRF-hardened HTTP/1.1 + `rustls` transport (extracted from [image/src/http_source.rs](../../packages/modules/image/src/http_source.rs:51), zero `h2`, zero `fnv`) shared across `image`, `http`, and `guest-wasm`, with all-platform host leaves per `[INV:direct-ffi-specs-discovered]`. | All-platforms parity; zero HTTP stack duplication; zero `fnv`. |
| `packages/framework/guest-wasm` | `WasmGuestApp: RuntimeApp`, dual `GuestBackend` (`engine-jsc` over Apple `JavaScriptCore.framework` + `wasmparser` fuel/limit clamping on iOS/macOS/tvOS/visionOS; `engine-wasmi` over `wasmi` 2.0.x on Android/Windows/Linux/watchOS), `OriginPolicyProxy` over `DirectWireDispatcher` + `DirectWireBridgeRegistry`, `NV02` `ImageSrc`/font URI sanitizer, `PermissionStore` (via `nativeview-storage`), `ManifestLoader` (via shared `JsonScanner`), SHA-256 + `ETag` brotli cache. **Never** enables `<mod>/native` (`ALLOWED_OS_NATIVE_CONSUMERS`). | May depend on `packages/core/runtime` and root `packages/modules/*` specs. Apple companion builds compile with `default-features = false, features = ["engine-jsc"]` (zero `wasmi` in the link graph). Ships `[[bench]]` + `CountingAlloc` guard for both engines. Zero `serde_json`, zero `fnv`. |
| `packages/framework/companion` | `CompanionLauncherApp` + `DevSheetApp` (`nativeview-view` + `nativeview-ui`), `CompanionController`, `nv_companion_*` C ABI, **unified Rust staticlib leaf** `companion/runtime/` (re-exporting `nv_runtime_get_interface` + `nv_companion_*` as ONE `staticlib`, passed via `-DNV_RUNTIME_PREBUILT_LIB=...` on Apple/Windows/Linux so zero duplicate Rust `std`), plus per-OS native glue in `companion/{apple,android,windows,gtk}/` (Android ships `libnv_companion_android.so` with JNI entrypoints + Compose launcher glue, keeping `packages/core/host-java` framework-free). **Never** enables `<mod>/native`. | Avoids dual Rust `staticlib` collisions; keeps `hosts/*` under `HOST_PROD_LOC` ceilings; zero new `hosts/*` Cargo manifests (`APPROVED_HOST_CARGO_TOMLS`) or non-`IMPORTED` host CMake libraries (`APPROVED_HOST_CMAKE_TARGETS`). `<= 650` lines/file, `<= 16` `.rs` files/dir, `[INV:no-stutter-names]`, `[[bench]]` + `CountingAlloc`. |
| `hosts/{ios,macos,windows,gtk}-shell` & `packages/packs/standard-android` | Only 1–2 tiny opt-in call-site hooks (~5–15 LOC each behind `-DNV_ENABLE_COMPANION=ON`) delegating to `packages/framework/companion/{apple,android,windows,gtk}`. | Preserves shrink-only `HOST_PROD_LOC` ceilings across all 5 shells. |
| `examples/companion` | Top-level `nativeview.toml` packaging manifest (`org.nativeview.companion`, icons, splash, permissions, URL schemes, Associated Domains / App Links) consumed by `nv build -t ios\|macos\|android\|windows\|linux --companion`. | Reuses `nv build` directly; zero library code in `hosts/`. |

---

## 3. Guest WASM ABI Contract (`nv_guest` v1)

### 3.1 Why a Single `ByteTransport` Seam Replaces Per-Module Bindings

All 19 Direct-FFI modules (`clipboard`, `filesystem`, `secure-store`, `linking`, `system-env`, `notifications`, `haptics`, `desktop-menu`, `storage`, `camera`, `app-scene`, `webview`, `video`, `widgets`, `share`, `web-auth`, `gpu-canvas`, `splash`, `media-picker`, plus new `http` `0x0023`) already code-generate:

- **Guest client**: `wire::Wire<Name>Client<T: ByteTransport>` implementing `<Name>Backend` / `<Name>AsyncBackend` (including `#[batchable]` command buffers via `NV_DIRECT_METHOD_SUBMIT_BATCH = 0x0001_0000` and async cancellation via `method_id = 0`).
- **Host dispatcher**: `wire_to_direct_<snake>` registered in `DirectWireBridgeRegistry::global()` ([bridge.rs](../../packages/core/abi/src/sink/wire/bridge.rs:38)), invoked via `invoke_with_call_id` ([bridge.rs](../../packages/core/abi/src/sink/wire/bridge.rs:94)).

Because `ByteTransport` (`nativeview_codec::transport`) takes pure `(service_id: u32, method_id: u32, req: &[u8])` slices, the guest ABI needs **zero per-module imports or WIT interfaces**.

### 3.2 Host Imports (`#[link(wasm_import_module = "nv_host")]`) — Strictly Non-Re-Entrant

All imports use explicit `wasm_import_module = "nv_host"` (required by Rust >= 1.96 `wasm32-unknown-unknown` linker behavior). **The host NEVER calls back into any guest export (such as `nv_hybrid_alloc`) during a host import** — eliminating re-entrancy deadlocks, mid-call fuel traps, and overlapping-pointer memory corruption.

| Import | Signature | Semantics |
| :--- | :--- | :--- |
| `nv_host_call` | `(service_id: u32, schema_hash: u64, method_id: u32, req_ptr: u32, req_len: u32, resp_ptr: u32, resp_cap: u32, resp_len_out: u32, async_req_id: u64) -> i32` | Unified sync/async/cancel Direct-FFI call through `OriginPolicyProxy` → shared `DirectWireDispatcher` → `DirectWireBridgeRegistry::get(service_id, schema_hash)`. Request and reply payloads are hard-capped at `MAX_HOST_RPC_PAYLOAD_BYTES` (4 MiB). **Sync (`async_req_id == 0`)**: guest passes its own scratch buffer `(resp_ptr, resp_cap)`; if `reply.len() <= resp_cap`, host copies directly, writes `reply.len()` to `resp_len_out`, and returns `NvModStatus` (`0 = Ok`, `1 = OkNone`, `<0` error). If `reply.len() > resp_cap`, host stashes the single pending reply, writes `reply.len()` to `resp_len_out`, and returns `NV_GUEST_STATUS_BUFFER_TOO_SMALL = 2`; guest then allocates and calls `nv_host_take_reply`. **Async (`async_req_id != 0, method_id != 0`)**: starts op; completion returns later via `nv_guest_direct_msg`. **Cancel (`method_id == 0`)**: cancels `async_req_id`. Also routes policy-checked `NV_IFACE_HOST = 5` `SERVICE_WINDOW` calls (e.g. `METHOD_WINDOW_SET_INSPECTOR`), blocking arbitrary `SERVICE_CHANNEL`. |
| `nv_host_take_reply` | `(resp_ptr: u32, resp_len: u32) -> i32` | Non-re-entrant drain of the single stashed synchronous reply following `BufferTooSmall`. Clears the stash immediately; fails with `InvalidArg` if length mismatches or no reply is pending. |
| `nv_host_wake` | `()` | Triggers the surface's `WakeBridge` when guest async work or timers become ready. |
| `nv_host_clock_ms` | `(kind: u32) -> u64` | Integer milliseconds (no `f64` precision loss, `NaN`, or negative values). `kind = 0`: monotonic clock (ms since surface start, drives `FrameClock` / `nativeview-timer` / `motion`). `kind = 1`: UTC wall clock (ms since Unix epoch, drives `date-text` / `crdt` HLC). |
| `nv_host_log` | `(level: u32, ptr: u32, len: u32)` | Appends bounded UTF-8 log record (`Error`/`Warn`/`Info`/`Debug`) to the host Dev Sheet ring buffer (4 KiB/message, 512 messages/session). |

### 3.3 Guest Exports (`export_nv_wasm_app!`)

Packed slice return `u64 = ((len as u64) << 32) | (ptr as u64)` points to a reusable guest buffer valid until the next `nv_guest_*` call (matching `NvSurfaceApi::render`).

| Export | Signature | Semantics |
| :--- | :--- | :--- |
| `nv_guest_abi_info` | `(out_ptr: u32) -> u32` | Writes 16-byte header `{ abi_version: u32 (= 1), flags: u32, table_schema_hash: u64 (= nativeview_tables::tables::core_tables_schema_hash()) }` to `out_ptr`. Host validates **before** `nv_guest_create`; any mismatch aborts cleanly with a user-visible "Update Required / Incompatible ABI" screen instead of mis-decoding `NV02` tables. |
| `nv_hybrid_alloc` / `nv_hybrid_free` | `(len: u32) -> u32`, `(ptr: u32, len: u32)` | Reuses `nativeview_abi::export_wasm_direct_alloc!()` for 8-byte-aligned linear-memory buffers written by the host (events, props, completions). |
| `nv_guest_create` | `(surface_id: u32, platform_os: u32, platform_kind: u32, color_scheme: u32, dpr_bits: u32) -> u32` | Instantiates `NvApp`, seeds runtime `PlatformOs`, `PlatformKind`, `ColorScheme`, DPR, and binds `WasmHostTransport` as the active Direct-FFI and `NV_IFACE_HOST` backend. Returns opaque non-zero handle (`0` = init failed). |
| `nv_guest_destroy` | `(handle: u32)` | Drops guest app instance cleanly on normal detach (never invoked after a `wasmi` trap). |
| `nv_guest_render` | `(handle: u32, frame_id: u64) -> u64` | Calls `app.render_frame(frame_id)`, encodes `NV02` delta/keyframe into reusable guest buffer, returns packed `(ptr, len)` (`0` = `Clean`). |
| `nv_guest_dispatch` | `(handle: u32, ev_ptr: u32, ev_len: u32) -> u32` | Decodes `NV0V` v2 `EventBatch`, dispatches into app, returns `DispatchResult` bitflags (`DIRTY`, `CLOSE_REQUEST`, `UNCONSUMED_KEY`, `KEY_DEFAULT_PREVENTED`). |
| `nv_guest_drain_captures` | `(handle: u32) -> u64` | **Mandatory** (`NV_IFACE_POINTER` parity for `Slider`, `DragController`, `docs-site`, `kitchen-sink`). Returns packed `(ptr, len)` of compact `PointerCaptureRequest` records emitted during the last dispatch. |
| `nv_guest_tick` | `(handle: u32, now_ms: u64, phase_flags: u32) -> u64` | `phase_flags` bit `0`: poll async tasks; bit `1`: run `app.tick(now_ms)` & guest timer wheel. Returns lossless bit-packed `u64`: `kind = ret & 0x3` (`0 = TickDemand::Idle`, `1 = TickDemand::NextFrame`, `2 = TickDemand::AfterMs(after_ms)`), `dirty = (ret >> 2) & 1`, `has_overrides = (ret >> 3) & 1`, `after_ms = (ret >> 8) as u32`. `WasmGuestApp` caches the returned `TickDemand` across `dispatch`/`tick`/`direct_msg`/`render` so `RuntimeApp::tick_demand(&self, now_ms)` is O(1) and side-effect-free. |
| `nv_guest_collect_overrides` | `(handle: u32, now_ms: u64) -> u64` | Called by `WasmGuestApp`'s host-side `FrameTickHook` **only** when `has_overrides == 1` (zero idle cost). Evaluates guest `MotionValues::global()` tracks and imperative `DeclarativeMotionHandle` commands, returning packed `(ptr, len)` of binary `NodePublishOverride` records + settled masks applied natively to `SurfaceRuntime`'s publish pass. Declarative `nv.motion` / `nv.res.presence` / `nv.res.layout_projection` tables run directly on the host via `DeclarativeMotionTickHook` installed automatically by `WasmGuestApp::install_tick_hooks`. |
| `nv_guest_set_props` | `(handle: u32, kind: u32, ptr: u32, len: u32) -> u32` | `kind = 0`: `NvBinValue` prop map (e.g. `route`, `initial_props`); `kind = 1`: `ColorScheme` update (`ptr` = scheme enum); `kind = 2`: `restore_state(&[u8])`. Returns `1` if dirty. |
| `nv_guest_snapshot` | `(handle: u32) -> u64` | Separate `-> u64` export returning packed `(ptr, len)` serialized app state (`0` if unsupported). |
| `nv_guest_direct_msg` | `(handle: u32, msg_kind: u32, id_or_service: u64, status_or_event: i32, flags: u32, ptr: u32, len: u32) -> u32` | `msg_kind = 0`: Direct-FFI async completion `(local_req_id, status, payload)`; `msg_kind = 1`: Direct-FFI push event `(service_id, event_id, flags, payload)`; `msg_kind = 2`: `NV_IFACE_HOST = 5` canonical `NVHB` v1 batch (delivers `SERVICE_WINDOW` `SafeAreaInsets` and `KeyboardInsets` so mobile layout avoidance works on every WASM guest). Returns `1` if dirty. |

*(Optional `nv_guest_drain_emitted` mirrors `NV_IFACE_COMPONENT::drain_emitted_events` for embedded/component apps such as `studio-workspace`; `RuntimeApp::measure_surface` defaults to `None` so `SurfaceRuntime` falls back cleanly to `StoreLayoutEngine::measure_root`.)*

### 3.4 Assets, Images, Fonts, Timers & Outbound HTTP

- **Sanitized Images, Assets & Fonts (Zero Global Chain Registration)**:
  - `AssetSourceChain::global()` and `FontSourceChain::global()` are process-wide and native image decoders (`loader.rs`, Apple `decoder.m`, Android `NvBitmapDecoder.java`, GTK, Windows) accept arbitrary `file://` URIs and unfiltered URLs. Therefore, **`WasmGuestApp` NEVER registers untrusted guest sources on global chains.**
  - Instead, before publishing any `NV02` commit from a guest into `SurfaceRuntime`, `WasmGuestApp` inspects and sanitizes every `nv.res.image_src` and font URI in the delta:
    1. Rejects `file://`, `nv-path://`, `data:` over cap, and non-`https://`/`asset://` schemes (unless local dev mode).
    2. Rewrites `asset://<rel>` (strictly rejecting `..` / path traversal) against `manifest.asset_base`, and resolves remote `https://` image/font URLs through the host's **SSRF-hardened, origin-partitioned asset fetcher** (using `ephemeralSessionConfiguration` on Apple and per-origin cache namespaces cleared on "Clear Origin Data") — handing native decoders either an origin-partitioned cache file or pre-fetched encoded bytes. Image pixel buffers never cross WASM linear memory, and one guest cannot read local files, probe internal IPs, or poison another origin's (or the Launcher's) asset cache.
- **Timers (`packages/framework/timer`)**: On non-browser `wasm32`, replace `setTimeout` with a zero-dep guest timer wheel polled inside `nv_guest_tick(now_ms)` whose earliest remaining delay feeds directly into `TickDemand::AfterMs(u32)` (and invokes `nv_host_wake()` when a newly armed timer shortens the deadline).
- **Outbound HTTP / RPC / Query (`packages/modules/http`, `0x0023`)**: Backed by the single shared SSRF-hardened HTTP/1.1 + `rustls` transport (zero `h2`, zero `fnv`). Inside the guest, `GuestHttpTransport: nativeview_rpc::Transport` wraps `WireHttpClient<WasmHostTransport>` — enabling `nativeview-query`, `nativeview-rpc`, and `docs` search/API index fetches identically in WASM guests and over `nv://pair`.

### 3.5 Required `cfg(target_arch = "wasm32")` Cleanup (Phase 0 Unblocker)

Today `packages/core/*` and `packages/modules/*` root crates are free of `wasm-bindgen`/`web-sys`, but **6** framework crates conflate `target_arch = "wasm32"` with "running in a browser DOM":

1. **`packages/framework/ui`** ([Cargo.toml](../../packages/framework/ui/Cargo.toml:69)): Gate `wasm-bindgen` + `web-sys` behind `feature = "web-dom"` (enabled by browser shells, disabled for WASM guests and WASI P2). Replace `web_sys::window()` calls in `form/draft.rs` (optional draft storage hook), `shortcuts.rs` (runtime `PlatformOs`), and `components/interactive.rs` (`FrameClock` / `nv_host_clock_ms`). Replace `cfg!(target_arch = "wasm32")` DOM shortcuts in `native_button.rs`, `pressable.rs`, `form_view.rs`, `primitives/mod.rs`, and form controls with runtime `PlatformKind::is_web()`.
2. **`packages/framework/i18n`** ([Cargo.toml](../../packages/framework/i18n/Cargo.toml:25)): Gate `wasm-bindgen` / `wasm_intl.rs` behind `feature = "web-dom"`; use the pure-Rust formatting backend on non-browser `wasm32`.
3. **`packages/framework/router`** ([Cargo.toml](../../packages/framework/router/Cargo.toml:38)): Gate `wasm-bindgen`/`web-sys` (`WebHistoryBackend`, `console::warn_1`) behind `feature = "web-dom"`; memory router + `set_props("route", ...)` run with zero browser deps.
4. **`packages/framework/timer`** ([Cargo.toml](../../packages/framework/timer/Cargo.toml:20)): Gate `wasm-bindgen`/`js-sys` (`src/wasm.rs`) behind `feature = "web-dom"`; provide the guest deadline wheel when `cfg(all(target_arch = "wasm32", not(feature = "web-dom")))`.
5. **`packages/framework/http-web`** & **`packages/framework/virtual-list`**: Gate `http-web` JS deps on `cfg(all(target_arch = "wasm32", not(target_os = "wasi")))` + `feature = "web-dom"`; switch `virtual-list` `enable_web_coord_compression` from `cfg!(target_arch = "wasm32")` to runtime `PlatformKind::is_web()`.
6. **`PlatformOs` & `PlatformKind`** ([interop/src/traits/types.rs](../../packages/core/interop/src/traits/types.rs:25), [style/src/tokens/env.rs](../../packages/core/style/src/tokens/env.rs:43)): Support runtime host override (seeded in `nv_guest_create`) so the same `.wasm` binary reports `PlatformOs::Ios` on iPhone, `PlatformOs::MacOs` on Mac, `PlatformOs::Android` on Android, `PlatformOs::Windows` on Windows, and `PlatformOs::Linux` on Linux.

---

## 4. Manifest, Caching & Security Sandbox

### 4.1 Manifest Discovery & Schema

When the Companion opens `https://example.com/some/route` (via `nv://open?url=...`, Universal/App Link, QR scan, or URL bar):

1. Validate and normalize the URL: reject `userinfo@` credentials, reject non-`https://` (except explicit loopback / local dev mode), and format IDNA hostnames as ASCII punycode alongside Unicode in UI confirmation sheets.
2. Fetch `https://<origin>/.well-known/nativeview.json` via the SSRF-hardened HTTP/1.1 + `rustls` client (cached via `ETag` / `Cache-Control`).
3. If `404`, fetch the target HTML page (capped at 256 KiB, `Accept: text/html`) and scan `<head>` for `<link rel="nativeview-manifest" href="...">` (must resolve within the same origin unless explicitly signed).
4. Parse using the lifted `#![forbid(unsafe_code)]` `JsonScanner` in `packages/core/codec` (strict 1 MiB / depth-16 / 1,024-field limits; zero `serde_json`).

```json
{
  "schema_version": 1,
  "app_id": "org.nativeview.docs",
  "name": "Native View Docs & Showcase",
  "guest_abi_version": 1,
  "table_schema_hash": "0x...",
  "asset_base": "https://nativeview.org/",
  "routes": [
    {
      "prefix": "/examples/studio",
      "wasm": {
        "url": "/companion/studio.wasm",
        "sha256": "e3b0c442...",
        "size_bytes": 284120,
        "ed25519_sig": "base64..."
      }
    },
    {
      "prefix": "/",
      "wasm": {
        "url": "/companion/docs.wasm",
        "sha256": "9f86d081...",
        "size_bytes": 342800,
        "ed25519_sig": "base64..."
      }
    }
  ],
  "required_modules": ["image", "svg", "canvas", "motion", "camera", "haptics"],
  "optional_modules": ["clipboard", "share", "notifications"],
  "permissions": {
    "camera": "Preview live native camera capture in the Camera module playground.",
    "http": ["https://nativeview.org"]
  }
}
```

### 4.2 SSRF Hardening, Decompression Caps, Integrity & Trust Tiers

- **Unified SSRF-Hardened Dialer** (used by `ManifestLoader`, `.wasm` fetches, `http` `0x0023`, and guest `ImageSrc` / font fetches):
  - Resolves DNS once, validates **every** resolved `IpAddr` against a full non-global deny-list (IPv4 `0.0.0.0/8`, `10.0.0.0/8`, `100.64.0.0/10` CGNAT, `127.0.0.0/8`, `169.254.0.0/16`, `172.16.0.0/12`, `192.168.0.0/16`, multicast/broadcast; IPv6 `::`, `::1`, `fc00::/7`, `fe80::/10`, multicast, and IPv4-mapped IPv6 `::ffff:0:0/96` unwrapped and checked against the IPv4 rules), connects directly to the validated `SocketAddr` (passing hostname only for TLS SNI / `Host` to prevent DNS rebinding), and **re-validates every 3xx redirect hop** (max 5 redirects).
  - Plain `http://` and loopback/LAN targets are permitted only for explicit local developer mode with a visible "Unverified Local" badge.
- **Decompression Bomb & Size Caps**: Request `Accept-Encoding: br, gzip`, stream-decompress with a hard **16 MiB** decompressed ceiling (and matching `manifest.wasm.size_bytes` check) BEFORE instantiating, verify SHA-256 over the exact decompressed `.wasm` bytes, and store content-addressed at `<companion_cache>/wasm/<sha256>.wasm`.
- **Signatures & Trust Tiers**:
  - **Verified Official (`nativeview.org`)**: Companion bundles pinned Ed25519 release public key(s) and verifies `ed25519_sig` over canonical `(app_id, origin, route_prefix, sha256)`.
  - **Third-Party HTTPS Origin**: First-visit confirmation sheet showing ASCII/Unicode origin, requested capabilities, and origin-isolated sandbox guarantees; key-pinning / TOFU warning if an origin's declared signing key changes.
  - **Local `nv://pair` Session**: Uses existing `nativeview-wire` 13-day ECDSA P-256 `cert_hash` SHA-256 pin + 128-bit constant-time Bearer token.

### 4.3 Compute, Memory & Trap-Teardown Sandbox (`engine-jsc` / `engine-wasmi`)

Both `GuestBackend` implementations enforce identical compute, memory, and trap-teardown guarantees:

- **Fuel metering**: Bounded fuel per call (`250M` ops for `nv_guest_create`; `50M` ops default for `render` / `dispatch` / `tick` / `collect_overrides`). On `engine-wasmi`, `wasmi` tracks fuel natively in the interpreter. On Apple `engine-jsc`, a `wasmparser` pre-instantiation pass injects deterministic fuel-decrement checks at function entries and loop headers (enabled by default via `WasmGuestLimits::jsc_fuel_instrumentation`; verified first-party signed bundles may opt out when retaining Memory/Table caps only). Exhaustion traps cleanly (`GuestTrapKind::FuelExhausted`) and presents a host-owned "App Unresponsive" recovery screen (Reload / Inspect Logs / Return Home).
- **Memory & Table Limits**: Linear memory is capped at **64 MiB** default (configurable up to 128 MiB in developer settings), 32,768 elements per WebAssembly table, single instance per surface. On `engine-wasmi`, `StoreLimits` (`ResourceLimiter`) enforces growth limits at runtime. On Apple `engine-jsc`, pre-instantiation bytecode rewriting validates initial sizes and clamps declared/unbounded `Memory` and `Table` maximums before `WebAssembly.Instance` construction.
- **Unconditional Trap & Detach Cleanup**: Because a trapped WASM instance cannot safely execute `nv_guest_destroy` or `nv_hybrid_free`, `WasmGuestApp::drop` and the trap handler unconditionally:
  1. Call `DirectHostRegistry::global().notify_surface_teardown(token)` (releasing `camera`, `webview`, `video`, `media-picker`, `gpu-canvas` sessions).
  2. Cancel all in-flight guest async operations via `DirectWireDispatcher` (`method_id == 0`) and fence late async completions by `(origin_id, reload_gen)` so "Clear Origin Data" never races in-flight `storage`/`secure-store` writes.
  3. Close any non-`surface_scoped` resources tracked in `OriginPolicyProxy`.

### 4.4 Per-Origin `OriginPolicyProxy` Matrix (All 20 Direct-FFI Modules)

- **Cryptographic `origin_id`**: `SHA-256(canonical_origin)[0..16]` (128-bit hex, 32 chars — immune to subdomain/port collision attacks that affect 64-bit `xxh64`).
- **Inbound Event Filtering (`DirectEventHub` Isolation)**: Because `DirectEventHub` broadcasts `SurfaceToken::NULL` events and replays `NV_DIRECT_EVENT_FLAG_RETAINED` snapshots across surfaces, **every** event entering `WasmGuestApp::dispatch_direct_event` passes through `OriginPolicyProxy::filter_event(origin_id, ...)`, verifying origin ownership (notification mapping table, `session_id`/`picker_id` tables) and dropping unrouted `linking`/`desktop-menu`/`app-scene` broadcasts and cross-origin retained snapshots.
- **Permission Store**: Every grant is stored per `(origin_id, capability)` in Companion-owned `nativeview-storage` WAL and enforced before invoking `DirectWireDispatcher`, regardless of OS-level grant.

| Module (`interface_id`) | Policy Tier | Per-Origin Isolation & Proxy Rules |
| :--- | :--- | :--- |
| `haptics` (`0x0016`), `splash` (`0x0021`), `gpu-canvas` (`0x0020`), `system-env` (`0x0014`) | **Auto-granted** | Safe presentation / read-only theme & locale (`system-env` strips any host username/machine ID). `gpu-canvas` is `surface_scoped` and tears down on detach/trap. |
| `storage` (`0x0018`) | **Auto-granted (isolated + quota)** | Proxy instantiates an origin-dedicated `DirectStorageEngine::with_root_dir(<companion_data>/origins/<origin_id>/storage)` and enforces a **32 MiB per-origin disk quota** in `OriginPolicyProxy` (or via a `max_bytes` cap added to `KvStoreManager`). |
| `secure-store` (`0x0012`) | **Auto-granted (isolated)** | Proxy rewrites `service` → `nv-guest:<origin_id>:<service>` (leaving `account` untouched to respect Windows CredMan's 513-char username limit) and records written `(service, account)` keys in the origin's index for deterministic "Clear Origin Data". |
| `filesystem` (`0x0011`) | **Unsupported in WASM guests (v1)** | `FilesystemSpec` ([filesystem/src/spec.rs](../../packages/modules/filesystem/src/spec.rs:65)) exposes only `standard_path`, `pick_files`, and `save_file` (no file I/O ops, and WASM guests have no `std::fs`). Return `NvModStatus::Unsupported` in v1; guests persist data via `storage` and select media via `media-picker`. (Optional Phase 4: extend `FilesystemSpec` with sandboxed file-handle read/write/list across all platforms.) |
| `camera` (`0x0019`) | **Per-origin prompt** (camera + mic separately) | `surface_scoped` auto-teardown on detach/trap. Proxy enforces per-origin grant in `check_permission`/`request_permission`/`open_session`, enforces `session_id` ownership, **rewrites/sandboxes** `PhotoCaptureOptions.output_path`, `SnapshotOptions.output_path`, and `RecordingOptions.output_path` strictly inside `origins/<origin_id>/tmp/`, and validates `set_background_replacement_url` through the origin asset policy (no `file://` or internal URLs). |
| `media-picker` (`0x0022`) | **User-gesture gated** | `surface_scoped`. Proxy scopes `picker_id` per guest and copies/stages returned `uri_or_path` / `thumbnail_uri` into `origins/<origin_id>/tmp/` so WASM guests and `ImageCache` never touch raw host paths or Android `content://` URIs. |
| `notifications` (`0x0015`) | **Per-origin prompt (local only)** | Proxy maintains a host-side mapping table `(origin_id, guest_id) ↔ opaque_os_id` (and `(origin_id, guest_channel) ↔ opaque_os_channel`) respecting OS 128 B / 64 B caps with zero hash-collision risk. Strips/filters on reads and `DirectEventHub` events; **rewrites `cancel_all()`** to cancel only that origin's tracked IDs; blocks `file://` attachments outside origin sandbox; **denies** bundle-global `register_push`, `unregister_push`, `set_badge_count`, and `set_foreground_presentation`. |
| `webview` (`0x001B`) | **Per-origin prompt + OS-leaf partition** | **Phase 0 OS-leaf extension**: add `data_partition: Option<String>` and `ephemeral: bool` to `WebViewConfig` ([webview/src/spec.rs](../../packages/modules/webview/src/spec.rs:58)), wired across Apple (`WKWebsiteDataStore.dataStore(forIdentifier:)` on iOS 17+/macOS 14+, falling back to `.nonPersistent()` on older OSes), Android (`WebViewCompat.setProfile` when `WebViewFeature.MULTI_PROFILE` is supported, else ephemeral/deny), Windows (`CoreWebView2ControllerOptions::put_ProfileName`), and GTK (`webkit_network_session_new` / `_new_ephemeral()`). Proxy forces `data_partition = Some(origin_id)`, enforces `session_id` ownership, rejects `file://` navigation, restricts `load_html` `base_url` to `None`/`about:blank`/same-origin, and gates `evaluate_script` to same-origin pages (or denies). |
| `linking` (`0x0013`) | **Filtered** | Proxy restricts `open_url`/`can_open_url` to `https://`, `http://`, `mailto:`, `tel:` (**explicitly blocking `nv://`**, `file://`, and arbitrary custom schemes so guests cannot hijack Companion navigation/pairing) and routes incoming `nv://open` deep links into a per-origin queue instead of the process-global `PendingUrlQueue`. |
| `clipboard` (`0x0010`) | **Write on gesture; prompt on read** | Proxy gates `read_*` behind user gesture + per-origin consent and **blocks `read_files`/`write_files`** (prevents host path disclosure/exfiltration). |
| `share` (`0x001E`) | **User-gesture gated** | Proxy requires foreground active guest and validates/rewrites every `file_paths` entry to strictly reside within `origins/<origin_id>/`. |
| `web-auth` (`0x001F`) | **Foreground-only + forced ephemeral** | Proxy restricts `authenticate`/`cancel_session` to the active foreground guest, forces `ephemeral_session = true` (prevents cross-origin SSO cookie leakage), and scopes `callback_scheme` to `nv-auth://<origin_id>/...`. |
| `http` (`0x0023`, new) | **Same-origin auto; cross-origin allowlist/prompt** | Automatically permits requests to the guest's own origin plus user-approved origins from manifest `permissions.http`. Enforces the unified SSRF-hardened dialer (full IPv4+IPv6 deny-list, DNS-rebinding defense, per-hop redirect validation, 16 MiB cap). |
| `video` (`0x001C`) | **Auto-granted (URL-filtered)** | `surface_scoped`. Proxy enforces `session_id` ownership, allows only origin-sandboxed media or SSRF-validated `https://` URLs matching `permissions.http` / same-origin (blocking `file://` and internal LAN URLs). |
| `desktop-menu` (`0x0017`), `app-scene` (`0x001A`), `widgets` (`0x001D`) | **Restricted / Denied for untrusted guests** | Untrusted guests cannot hijack the Companion tray icon, call `request_app_quit`, switch `AppPresence::Accessory`, or overwrite system home-screen widgets. `app-scene` `set_surface_title` and read-only `list_displays` are allowed; multi-window secondary surfaces are opt-in on desktop. |

---

## 5. Unified Protocol, `nativeview.org` Integration & Companion UX

### 5.1 Canonical URI & Universal/App Link Routing

All entry points funnel through one parser in `packages/framework/companion`:

| Incoming URI | Action |
| :--- | :--- |
| `nv://pair?host=<addr>&quic=<udp>&wss=<tcp>&token=<tok>&w=<width>&h=<height>&cert_hash=<hex>` | Connects `SurfaceRuntime::pair_connect` over QUIC→WSS Happy Eyeballs with pinned SHA-256 cert and Bearer token; records entry in Recent Dev Sessions. |
| `nv://open?url=https%3A%2F%2Fnativeview.org%2Fdocs%2Fmodules%2Fcamera` | Resolves origin manifest, verifies/loads cached `.wasm`, validates `nv_guest_abi_info`, attaches `WasmGuestApp`, sets `route = "/docs/modules/camera"` via `set_props`, records in Recent Apps. |
| `https://nativeview.org/<path>` (Universal Link / Android App Link) | Same as `nv://open?url=https://nativeview.org/<path>`. If the Companion Shell is not installed, the OS opens `https://nativeview.org/<path>` normally in the browser. |
| `nv://home` | Detaches active guest or paired session and returns to `CompanionLauncherApp`. |

### 5.2 `nativeview.org` Static Publishing & Docs Handoff

In `.github/workflows/docs.yml` + `examples/nativeview-docs-site`:

1. Add a `wasm-guest` build step (`cargo nv build -p nativeview-docs-site -t wasm-guest`, plus `studio` and `kitchen-sink` guest `.wasm` bundles) emitting precompressed `.wasm` (+ `.br`) artifacts in `dist/docs/companion/`.
2. Emit `dist/docs/.well-known/nativeview.json` (with `sha256` and optional Ed25519 signature), `dist/docs/.well-known/apple-app-site-association` (Apple Team ID + `org.nativeview.companion`, paths `["/docs/*", "/examples/*", "/open"]`), and `dist/docs/.well-known/assetlinks.json` (Android signing cert SHA-256 + `org.nativeview.companion`).
3. **Zero-friction QR handoff**: `DeviceHandoffQr` ([qr.rs](../../packages/framework/docs/src/primitives/qr.rs:192)) already renders `https://nativeview.org/<current-route>` on every interactive stage. With Universal/App Links live, scanning that exact QR code with the phone camera or Companion QR scanner launches `nativeview.org` natively at that exact route and playground. Add an **"Open in Native View"** action (`nv://open?url=...`) + Companion download link inside `DocsWorkbench` ([workbench.rs](../../packages/framework/docs/src/shell/workbench.rs)).

### 5.3 Local `cargo nv dev` Upgrades

- **Fix `nv://pair` close-request routing**: Add `NvWireKind::DispatchOutcome` (carrying `DispatchResult::CLOSE_REQUEST` + `KeyOutcome` for the dispatched `EventBatch`) so native paired clients route `Escape` / Android `Back` through `LaidOutScene::dispatch_routing_close_request`.
- **`cargo nv dev --companion` / `[c]` TTY shortcut**: Launch an already-installed Companion Shell directly with the live `nv://pair?...` URI (`xcrun simctl openurl booted <uri>`, `xcrun devicectl device process launch`, `adb shell am start -a android.intent.action.VIEW -d <uri>`, macOS `open`, Windows `start`, Linux `xdg-open`) — zero per-app host compilation needed.
- **LAN mDNS / Bonjour discovery (`_nativeview-dev._udp.local`)**: Optional TXT advertisement from `nv dev` carrying `{name, host, quic, wss}` (never advertising the Bearer token over mDNS — tapping a discovered workstation prompts for a 6-digit pairing PIN or QR scan).

### 5.4 Companion Launcher UI & Host-Isolated Dev Sheet

Authored in `nativeview-view` + `nativeview-ui` (`packages/framework/companion`), linked statically into the Companion binary (`SurfaceRuntime::attach_app` / `nv_runtime_attach_app_interface`):

- **Home Screen**:
  - **URL / Pair Bar**: Accepts `https://...`, `nv://open?...`, or `nv://pair?...` with instant paste & go.
  - **Scan QR Button**: Opens live native camera preview (`packages/modules/camera` with barcode/QR scanning) that auto-recognizes `nv://pair`, `nv://open`, and `https://` URLs with haptic feedback (`haptics`) and bounding-box overlay (`orientation.rs`).
  - **Featured Showcase**: One-tap cards for `nativeview.org` Docs, Camera & Motion Playgrounds, Kitchen Sink, and Studio Workspace.
  - **Local Dev Servers & Recent**: Recently opened URLs and paired sessions with one-tap reconnect and delete.
  - **Permissions & Storage Inspector**: Lists every visited origin, cached `.wasm` size, `storage` / `secure-store` footprint, per-capability toggle switches, and a "Clear Origin Data" action.
- **Host-Isolated Dev Sheet** (secondary host-owned `SurfaceRuntime` — never part of the guest tree; on desktop, hosted as a native secondary surface via `packages/modules/app-scene` `Sheet`/`FloatingPanel` where supported instead of duplicating per-OS windowing boilerplate):
  - **Triggers**: Shake gesture on iOS/Android, `Cmd/Ctrl+Shift+K` + OS Menu Bar (`Companion → Dev Sheet`) on desktop, plus an optional dismissible corner pill.
  - **Contents**: Origin & signature/trust badge (or paired workstation host + QUIC/WSS RTT), Reload App, Open Permissions, Console Log viewer (`nv_host_log`), Live Telemetry (FPS, guest RAM / 64 MiB, fuel usage), Copy Deep Link, and **Exit to Companion Home**.

---

## 6. Per-OS Native Host Wiring (All 5 OSes in Lockstep)

Every shell already drives `libnv_runtime` and supports atomic `SurfaceRuntime` switching. Native Companion glue lives in `packages/framework/companion/{apple,android,windows,gtk}` with only 1–2 thin opt-in call sites in `hosts/*` / `standard-android` so `HOST_PROD_LOC` ceilings remain intact:

| OS & Host | Existing Foundation | Concrete Additions Required |
| :--- | :--- | :--- |
| **iOS** (`hosts/ios-shell`, UIKit) | Live `SurfaceRuntime` switching, Universal Links (`continueUserActivity:`), `nv://pair` interception, `camera` preview plugin, `share`, `web-auth`, `splash`. | Link unified `companion/runtime` staticlib (`-DNV_RUNTIME_PREBUILT_LIB`); enable full `NV_MODULES` (`camera`, `blur`, `charts`, `gauge`, `date-text`, `shader`, `video`, `webview`, `native-component`, `http`); add `AVCaptureMetadataOutput` QR scanning to `packages/modules/camera/apple`; emit `applinks:nativeview.org` entitlement; wire `motionEnded:` shake → native `UIViewController` sheet hosting `DevSheetApp` in `companion/apple`; route `nv://open` + Universal Links into `nv_companion_open_url`. |
| **macOS** (`hosts/macos-shell`, AppKit) | Live `SurfaceRuntime` switching, `application:openURLs:` + `continueUserActivity:`, `desktop-menu`, `app-scene`, `camera` preview plugin. | Link unified `companion/runtime` staticlib; enable full `NV_MODULES`; handle `nv://open` and `nv://pair` through the registered `nv` URL scheme; register `Cmd+Shift+K` + `Companion` menu item opening a secondary `app-scene` `FloatingPanel`/`Sheet` hosting `DevSheetApp`. HTTPS Universal Links require a matching macOS provisioning profile that authorizes Associated Domains. |
| **Android** (`packages/packs/standard-android` Compose + `packages/framework/companion/android`) | Compose `NvSurfaceController` live switching, `nv://pair` intent handling, 23 Compose components, 7 Direct-FFI hosts, `video`/`webview` Gradle deps already present. | Build `libnv_companion_android.so` (unified companion runtime + JNI `Java_io_github_nativeview_companion_*`) and Compose app glue in `packages/framework/companion/android` (keeping `packages/core/host-java` framework-free); register `video` & `webview` in `composeRegistry()`, and wire `camera` (`AndroidCameraHost` + `PreviewView` + Y-plane QR scan), `media-picker`, `notifications`, `share`, `web-auth`, `http` into `NvHostActivity`; expose `detachApp`/`unpair` on `NvRuntimeHost`; emit `<intent-filter>` for `nv://` + `android:autoVerify="true"` HTTPS App Links in `manifest/emit.rs`; add `SensorManager` shake trigger + Compose `ModalBottomSheet` hosting `DevSheetApp`. |
| **Windows** (`hosts/windows-shell`, Win32 + Direct2D) | Live `SurfaceRuntime` switching, 22 default modules incl. `webview`/`video`/`notifications`/`share`/`web-auth`, UIA accessibility. | Link unified `companion/runtime` staticlib; wire existing `packages/modules/linking/windows` `WM_COPYDATA` single-instance listener/forwarder + `nv://open`/`nv://pair` routing in `companion/windows`; emit `uap:Protocol Name="nv"` in `AppxManifest.xml` (plus unpackaged `HKCU` registration helper); add Windows camera preview plugin (`packages/modules/camera/windows` D2D frame sink) + QR decoder on `FrameLease`; wire `Ctrl+Shift+K` + menu bar → secondary `app-scene` panel hosting `DevSheetApp`. |
| **Linux** (`hosts/gtk-shell`, GTK4) | Live `SurfaceRuntime` switching, `G_APPLICATION_HANDLES_OPEN` D-Bus single-instance deep links, 22 default modules incl. `webview`/`video`. | Link unified `companion/runtime` staticlib; route `GApplication::open` `nv://open`/`nv://pair` URIs in `companion/gtk`; emit `.desktop` file (`MimeType=x-scheme-handler/nv;`) + AppImage desktop hook; add Linux camera preview plugin (`packages/modules/camera/linux` PipeWire/V4L2 → `GdkTexture`) + QR decoder on `FrameLease`; wire `Ctrl+Shift+K` + menu action → secondary `app-scene` / GTK4 dialog hosting `DevSheetApp`. |

### Camera Barcode / QR Scanning Extension (`packages/modules/camera`)

Extend `packages/modules/camera` cleanly so every NativeView app gets native QR/barcode scanning:

- Add `BarcodeFormat` (`Qr`, `Aztec`, `DataMatrix`, `Ean13`, `Code128`, etc.), `BarcodeScanConfig { enabled: bool, formats: Vec<BarcodeFormat>, throttle_ms: u32 }` on `CameraSessionConfig`, and `BarcodeDetectedEvent { session_id, format, value, bounds_norm: [f32; 4] }` emitted via Direct-FFI events.
- **Apple**: Native `AVCaptureMetadataOutput` (hardware-accelerated, zero CPU pixel copy).
- **Android**: CameraX `ImageAnalysis` → pure-Rust `rqrr` (no Play Services dependency, F-Droid friendly) over `ImageProxy` luma (`Y`) plane (zero RGB conversion).
- **Windows / Linux / Skia**: Pure-Rust `rqrr` running on `FrameLease::map_cpu()` luma plane inside the existing `CameraFrameProcessor` worker thread (off UI thread).
- **Web**: `BarcodeDetector` API with graceful fallback.

---

## 7. Distribution, Packaging & CI Signing Pipeline

Extend `packages/tools/cli/src/build/` (so every NativeView app benefits, including multi-ABI Android and `.aab` packaging) and add `.github/workflows/companion-release.yml` (installing the 5-OS Rust targets explicitly in CI via `dtolnay/rust-toolchain`, mirroring `release.yml`):

| Platform | Deliverable Artifact | Packaging Mechanism (added to `nv build`) | Signing & Upload (Graceful Fallback When Secrets Unset) |
| :--- | :--- | :--- | :--- |
| **macOS** | `NativeViewCompanion-v<ver>-universal.dmg` (arm64 + x64) | `lipo` universal `macos-shell` + unified `companion/runtime` → `.app` bundle → `hdiutil create` `.dmg` | Signed with `APPLE_DEV_ID_CERT_P12` + hardened runtime → `xcrun notarytool submit --wait` (`APPLE_ASC_API_KEY_*`) → `xcrun stapler staple`. **Fallback**: ad-hoc signed `.dmg` clearly marked unsigned. |
| **iOS** | `NativeViewCompanion-v<ver>.ipa` + TestFlight build | `xcodebuild archive` → `xcodebuild -exportArchive` (`method: app-store-connect`) | `APPLE_IOS_DIST_CERT_P12` + `APPLE_IOS_PROVISIONING_PROFILE` → upload to TestFlight via App Store Connect API (`APPLE_ASC_API_KEY_*`). **Fallback**: builds & uploads `ios-sim` `.app.zip` artifact for Simulator testing. |
| **Android** | `NativeViewCompanion-v<ver>.apk` + `.aab` (multi-ABI `arm64-v8a` + `x86_64`) | Generated `com.android.application` Gradle project over `packages/framework/companion/android` + `standard-android` running `assembleRelease` + `bundleRelease` | `ANDROID_KEYSTORE_BASE64` + `ANDROID_KEY_ALIAS` + passwords via `apksigner` / `jarsigner`. **Fallback**: debug-signed multi-ABI `.apk`. |
| **Windows** | `NativeViewCompanion-v<ver>-x64.msix` (+ portable `.zip`) | Stage `windows-shell` + `AppxManifest.xml` (with `uap:Protocol Name="nv"`) → `MakeAppx pack` | `WINDOWS_SIGN_PFX_BASE64` + `WINDOWS_SIGN_PFX_PASSWORD` via `signtool` + RFC-3161 timestamp (`http://timestamp.digicert.com`). **Fallback**: unsigned `.msix` + portable `.zip`. |
| **Linux** | `NativeViewCompanion-v<ver>-{x86_64,aarch64}.AppImage` | AppDir (`gtk-shell`, unified runtime, icons, `org.nativeview.companion.desktop` with `MimeType=x-scheme-handler/nv;`) → `appimagetool` | `GPG_SIGNING_KEY` + `GPG_PASSPHRASE` (already configured in `release.yml`) detached `.asc` signature. **Fallback**: unsigned `.AppImage`. |

All 5 artifacts publish to GitHub Releases alongside `SHA256SUMS.txt` + SLSA L3 provenance (`actions/attest-build-provenance@v2`), linked from a new `nativeview.org/download` page.

---

## 8. Phased Rollout Plan & Verification Gates

Each phase lands as small, independently verified slices (live OS runtime verification + multi-pass adversarial review before moving on):

### Phase 0 — Universal Engine Unblockers

1. **Non-browser `wasm32` framework cleanup**: Gate `wasm-bindgen`/`web-sys`/`js-sys` behind `web-dom` in `nativeview-{ui,i18n,router,timer,http-web}`; switch `virtual-list` and `ui` DOM checks to runtime `PlatformOs`/`PlatformKind`; verify `cargo check --target wasm32-unknown-unknown --no-default-features` on `nativeview-ui`, `nativeview-router`, `nativeview-timer`, `nativeview-docs`, and `nativeview-docs-site`.
2. **Shared foundations (zero duplication)**: Lift `JsonScanner` into `packages/core/codec`; factor shared `DirectWireDispatcher` from `packages/core/runtime/src/pair/rpc/mod.rs`; extract one SSRF-hardened HTTP/1.1 + `rustls` dialer from `packages/modules/image/src/http_source.rs`.
3. **Multi-origin `WebView` isolation**: Add `data_partition: Option<String>` and `ephemeral: bool` to `WebViewConfig` across Apple (iOS 17+/macOS 14+ partition + `.nonPersistent()` fallback), Android (`WebViewCompat.setProfile` + fallback), Windows, GTK, Qt, and Flutter leaves with live isolation tests.
4. **Cross-platform QR / barcode scanning (`packages/modules/camera`)**: Extend `CameraSpec` with `BarcodeScanConfig` + `BarcodeDetectedEvent`; implement across Apple (`AVCaptureMetadataOutput`), Android (`ImageAnalysis` Y-plane + `rqrr`), Windows/Linux/Skia (`rqrr` on `FrameLease`), and Web (`BarcodeDetector`).
5. **Direct-FFI `http` capability (`packages/modules/http`)**: Minimal `HttpSpec` (`interface_id = 0x0023`) over the shared SSRF-hardened HTTP/1.1 + `rustls` dialer with all-platform leaves + `nativeview_rpc::Transport` adapter.
6. **Close-request routing over `nv://pair`**: Add `NvWireKind::DispatchOutcome` so `Escape` / Android `Back` closes overlays cleanly on paired thin clients.

### Phase 1 — Guest WASM ABI & `wasmi` Runner

1. Implement non-re-entrant `WasmHostTransport` (`packages/core/abi`), `export_nv_wasm_app!` (`packages/core/engine`, incl. `nv_guest_abi_info`, `nv_guest_drain_captures`, `nv_guest_collect_overrides`, `nv_guest_snapshot`, and `NVHB` v1 `SERVICE_WINDOW` delivery), and `nv build -t wasm-guest` (`packages/tools/cli`, applying the `wasm-size` optimization pipeline: `strip = "debuginfo"`, compression-tuned `wasm-opt`, `sort-funcs`, brotli).
2. Build `packages/framework/guest-wasm`:
   - `WasmGuestApp: RuntimeApp` over `wasmi` 2.0.x with fuel + `ResourceLimiter` budgets, host `DeclarativeMotionTickHook` + `nv_guest_collect_overrides`, and unconditional trap teardown + generation fencing.
   - `ManifestLoader` (using shared `JsonScanner`) + `ETag`/SHA-256 cache with 16 MiB streaming decompression cap + Ed25519 signature verification.
   - `OriginPolicyProxy` (128-bit SHA-256 `origin_id`, `DirectEventHub` event filtering, 32 MiB `storage` quota, all 20 Direct-FFI modules) + `NV02` `ImageSrc`/font URI sanitizer.
3. **End-to-end Milestone 1 verification**: Compile `nativeview-docs-site` and `kitchen-sink` to `.wasm` guests, load them from a local static HTTPS server via `WasmGuestApp` on `macos-shell` and `ios-shell` Simulator, verify interactive navigation, `set_props("route", "/docs/modules/camera")`, `MotionValue` + declarative animations, safe-area/keyboard `NVHB` insets, native haptics/camera/storage/webview isolation, SSRF/file-URI rejection, fuel-exhaustion recovery, and 0-alloc steady-state host tick (`CountingAlloc`).

### Phase 2 — Unified Companion Shell Across All 5 OSes (Lockstep)

1. Build `packages/framework/companion`: `CompanionLauncherApp`, `DevSheetApp`, `CompanionController`, unified `companion/runtime` staticlib, and thin per-OS host glue (`companion/{apple,android,windows,gtk}`).
2. Wire Companion mode + gap closures across **all 5 OS native shells** in lockstep (`ios-shell`, `macos-shell`, Android Compose + `libnv_companion_android.so`, `windows-shell`, `gtk-shell`) while staying within `HOST_PROD_LOC` ceilings.
3. Wire `nativeview.org`: publish `/.well-known/nativeview.json`, `apple-app-site-association`, `assetlinks.json`, and guest `.wasm` bundles in `.github/workflows/docs.yml`; add "Open in Native View" action in `DocsWorkbench`.
4. Upgrade `cargo nv dev`: add `--companion` / `[c]` instant launch + mDNS `_nativeview-dev._udp.local` discovery.
5. **End-to-end Milestone 2 verification**: Live OS verification on macOS AppKit, iOS Simulator, Android Emulator, Windows (`samuel-pc`), and Linux GTK4 — scanning a `nativeview.org/docs/modules/camera` QR code opens the page natively, scanning a `cargo nv dev` QR code live-reloads via `nv://pair`, and the Dev Sheet exits/reloads cleanly even if a guest infinite-loops.

### Phase 3 — 5-OS Packaging, Signing & Release Pipeline

1. Extend `nv build` + `nativeview.toml` with macOS `.dmg`, iOS `archive`/`-exportArchive`/TestFlight upload, Android multi-ABI (`arm64-v8a` + `x86_64`) `.apk` + `.aab`, Windows `MakeAppx` `.msix`, and Linux `.AppImage` + `.desktop` (`x-scheme-handler/nv`).
2. Add `.github/workflows/companion-release.yml` with full signing & notarization + graceful unsigned/ad-hoc fallback when CI secrets are unset + SLSA provenance + `nativeview.org/download` page.
3. Clean-room install verification across all 5 OSes (macOS `.dmg`, iOS TestFlight, Android `.apk`, Windows `.msix`, Linux `.AppImage`).

---

## 9. Mechanical Invariants to Add (`packages/tools/arch-invariants`)

| Invariant ID | Enforcement Rule |
| :--- | :--- |
| `[INV:companion-runtime-zero-wasm]` | `packages/core/runtime` must never depend (directly or transitively) on `wasmi`, `wasmtime`, `nativeview-guest-wasm`, or `nativeview-companion`. |
| `[INV:wasm-guest-zero-web-sys]` | `nativeview-{ui,i18n,router,timer,virtual-list,docs}` with `--no-default-features` on `wasm32-unknown-unknown` must have zero transitive edges to `wasm-bindgen`, `web-sys`, or `js-sys`. |
| `[INV:origin-proxy-covers-all-direct-modules]` | Every discovered `#[nv_hybrid_module(binding = "direct")]` crate under `packages/modules/*` must have an explicit policy classification entry in `OriginPolicyProxy` (deny-by-default for unknown IDs; CI fails when a new module is added without a sandbox policy decision). |

---

## 10. Docs Pages from the Site

Not built: it needs the `http` service on every system, which only the next Companion release can bring (`docs/BACKLOG.md`, "Next Companion release").

Today the guest of `nativeview.org` embeds 1.76 MB of pages and 0.51 MB of search index, both deflated. That is 34 % of its download. The site publishes the same data for browsers: `pages/manifest.nv-nav` (199 KB), one `pages/<slug>.<hash>.nv-page` for each page (the largest has 131 KB) and `search.nv-idx` (1.2 MB). Each fits into the 4 MiB that a guest may pass over `nv_host_call`.

1. **One loader for browser and guest** over `HttpAsyncBackend`: `BrowserHttpClient` in the browser, `WireHttpClient` in a guest. It replaces the `fetch` closures in `wasm/remote.rs` and `wasm/search_index.rs`.
2. **States**: a page is loading, ready, offline or failed. The title comes from the navigation in each of them, and the last two offer "Try again". Search finds titles from the navigation until its index is there. Leaving a page cancels its request.
3. **Nothing embedded**: `embedded_page`, the blobs for navigation and search, `CompiledSite::with_page_loader` and their half of `build.rs` go.
4. **Versions**: the guest loads `pages/manifest.nv-nav` at the start and takes page paths only from it, so a stored guest never asks for a hash that the site no longer has. A newer `PAGE_VERSION` than the guest knows is a failed page that offers to load the app again.
5. **Offline**: opened pages, the navigation and the search index go to the storage of the origin (32 MiB), and above 16 MiB the page that was not used for the longest time goes first. The landing page stays embedded for a first start without network.

Publish such a guest only after the new Companion is out. In an older one, docs pages would stay in the failed state on every system but Android.
