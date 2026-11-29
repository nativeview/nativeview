# Backlog

Open roadmap for `native-view-engine`, ordered from active P0/P1 work to Flagship/Vision items. Completed milestones live in [docs/CHANGELOG.md](./CHANGELOG.md); full clean-slate capability coverage lives in [docs/ui-maturity-audit.md](./ui-maturity-audit.md).

---

## P1 — Direct Typed Render ABI, Interaction Primitives & Host Parity (from [quality-audit.md](./quality-audit.md))

- [ ] **Track 1B-2 — Host-Owned `packages/core/runtime` Follow-Ups (Platform Adapters; Slices 1–4 + Apple opt-in native-view & camera adapters landed)**
  - **Android emulator / Compose instrumentation CI**: add real emulator / Compose instrumentation runs in CI (JNI/Robolectric/Compose JVM suites already run in `check-all.sh`).
  - Dart / TS wasm32 `SceneReader`s read the row-index layout in tests only: wire them to a wasm32 `libnve_runtime` publisher once one exists (the browser shell lays out in the DOM and publishes no scene).

- [ ] **One Apple image cache for SwiftUI and UIKit/AppKit hosts (Slice 1B follow-up)**
  - `hosts/swiftui-kit` (`NveImageCache.swift`) and `hosts/apple-common` (`AppleImageCache`) still implement the same bucket/LRU/generation/failure/parking algorithm twice (policy constants are already generated from `nve_abi::image`); every review round re-finds drift between them. The design is not the blocker: one core returning `CGImage` + natural size serves both (`NSImage`/`UIImage` wrap `CGImage`), and the retained-mode callback protocol is a superset of the immediate-mode revision wake. The only blocker is packaging: SwiftPM rejects sources outside the package root, and Swift C++ interop would be viral to every importer. Path: move the core into a package both SwiftPM and CMake build, expose it through a small `extern "C"` API (opaque handle, `CGImageRef` + size out-params, C callback + context), and delete the Swift copy.

- [ ] **Direct-First Hybrid FFI, Generic `ByteTransport`, Lock-Free `ServiceSlots` & Host-Service Decoupling (Windows MSVC Verification; Phases 1–5 landed)**
  - **Live Windows MSVC verification**: run live MSVC `/W4 /WX` verification of `packages/modules/*/cxx/windows` + `hosts/windows-shell` on `samuel-pc`.

- [ ] **Track 3B — Native Host Linkage, Hardware Vulkan/D3D12 Verification & OS Parity (Post-Track 1B-2)**
  - Run live MSVC `/W4 /WX` & native Win32 keyboard/IME/UIA (`nve_accessibility_windows.dll`) verification on Windows (`samuel-pc`; implementation + portable/zero-alloc tests landed in `75d4dbb1`), bind direct-FFI host services (Direct-First Phase 4) across native hosts directly against `libnve_runtime` (zero throwaway C++/JNI/Swift rewrites), and run real hardware Vulkan/D3D12 Skia parity tests on Linux/Windows GPUs (`samuel-pc`).

- [ ] **TV, Watch & Spatial Platform Backends — On-Device TV & Android TV Host Follow-Ups (`f08be669` landed)**
  - Engine (`nve-tv`), backend key interceptor, `nve-tv-web` controller, Kitchen Sink `?tv=1` / `#nve-tv-toggle` dogfooding, live injected `navigator.getGamepads()` Chrome CDP E2E, and Tizen 6.5 / webOS UA emulation E2E (`tv_gamepad_e2e.mjs`) are landed; remaining: physical on-device Tizen/webOS hardware validation and Android TV host forwarding of Back (consumed by the Activity).

---

## P1 — UI & OS Capability Maturity (from [ui-maturity-audit.md](./ui-maturity-audit.md))

- [ ] **Layout-neutral `outline` focus-ring primitive (removes the focus exemption in the border-width guard)**
  - Today every focus ring is drawn as a border (`ControlColors::focused` → 2px, `on_focus_visible_with(|p| p.border(2.0, …))` in `interactive.rs`, `tooltip.rs`, `bottom_sheet.rs`, `split_pane.rs`), so focusing a control shifts layout by 1–2px. `packages/tools/arch-invariants/src/state_border_guard.rs` temporarily exempts `focus` conditions and `on_focus*_with` patches.
  - Add an `outline { width, color, offset }` style that never affects layout across `TypedStyle` / `PendingStylePatch` state rules, `nve-tables` visual table + codegen ABI (6 host languages), web CSS `outline`/`outline-offset`, Skia raster (stroke outside/inside the border box, damage rect inflated by width+offset), and native hosts (Apple/Android/GTK/Qt/Win32 scene readers).
  - Move every `nve-ui` focus ring onto it, delete the guard's focus exemption, and promote the guard to `[INV:ui-focus-ring-outline]` (focus never changes border width) with a Skia↔web pixel parity test and a Chrome CDP keyboard-Tab zero-jump check.

- [ ] **Tier-1 Core Controls Follow-Ups (Slice C landed)**
  - `Tabs` (`TabsContext::register_tab`) keeps the render-order roster that broke `RadioGroup` on keyed reorders (Dioxus re-runs moved children in pre-move order; never unregisters): make it data-driven like `RadioGroup` or derive order from the live tree.
  - Focus event delivery diverges: Web `focusin`/`focusout` reach the nearest ancestor listener, native hosts (`DioxusSurface`, `skia-shell`) only the target. Pick one semantics for all hosts and guard it.
  - Named `Slider` / `RangeSlider` sync into `FormController` but emit no 0-JS SSR form value (`[INV:slider-no-text-input]` forbids hidden `TextInput` rows): add a non-text form-value primitive for SSR `<form>` submissions.
  - Live CDP coverage of `Select` `Escape` layering inside `<Dialog closedby="any">` (the `should_prevent_default_escape_for_popup` decision is unit-tested only).
  - Four crates carry their own `tests/support/counting_alloc.rs` (`nve-ui` borrows `nve-layout`'s via `#[path]`): extract one shared dev-only test-support crate.

- [ ] **Desktop OS Polish Follow-Ups (Frameless Titlebar Drag / Snap Layouts, Linux D-BusMenu & Live Windows Verification)**
  - Live layout inspector (`3ce3a177`), internal + external OS file drag-and-drop (Slice B), and Direct-FFI native menu bars, context menus & system tray (`packages/modules/desktop-menu`, zero GTK3/`muda`/`tray-icon`, Slice C + Round-1 hardening across all 7 desktop/web hosts, incl. async `g_bus_watch_name` + pure GIO `org.kde.StatusNotifierItem` export on GTK4) are landed; remaining work is optional `com.canonical.dbusmenu` export for Linux SNI tray submenus, custom frameless titlebar drag / Windows 11 Snap Layouts, and live Windows Win32 (`samuel-pc`) + Linux desktop runtime verification.

- [ ] **Deep-Link Delivery Follow-Ups**
  - `nve-router` (`RouterProvider` / `TabRouterProvider`, Mobile Navigation Slice 2) must drain `take_pending_url()` on mount and on `url_received` (bounded to `MAX_PENDING_URLS`), the way `examples/studio-workspace` already does.
  - `hosts/skia-shell` has no inbound OS deep-link source (`NativeLinking::take_pending_url` returns `None`); the Qt and Win32 linking leaves and the Android APK path are not run on macOS (desktop JNI + Robolectric only).

- [ ] **CSS `@container` Query Follow-Ups (size queries landed)**
  - Named containers (`container-name`, `@container <name> (...)`) and container-relative units (`cqw`/`cqh`/`cqi`/`cqb`).
  - Native stacking/hit-test inputs (`SceneStackingStyleSource`: `opacity`, `z-index`, `isolation`, `display`) still read base + state rules only: `show_on` / `@media` / `@container`-hidden nodes get zero boxes from `TaffyStoreLayout` (nothing paints or hits) but Skia still visits them, and responsive `opacity`/`z-index` do not reach stacking; route them through `StoreLayoutEngine::visit_responsive_patches` like `effective_visual`, cover in Skia E2E (`ks-mobile-nav` at 1280px), and drop the manual `Display::None` patch-up in `examples/kitchen-sink/tests/parity_yoga.rs` once Yoga evaluates `@media`.
  - `display: contents` box-children flattening honors `@media` but not `@container` `display` patches; opt-in `layout-yoga` evaluates neither `@media` nor `@container`.
  - Verify OS-widget native hosts (UIKit/Android Views/GTK/Qt) receive `@container` paint overrides through `libnve_runtime`'s published scene (layout rects already come from `TaffyStoreLayout`).

- [ ] **Real-Yoga CI Coverage for `nve-layout-yoga`**
  - Without `RN_REACT_COMMON_DIR` every Yoga test skips and `cfg(nve_has_rn_yoga)` sources are never compiled, which hid a `c_api/yoga_shim.cpp` use-before-declaration build break (fixed with Slice B). Against RN `main` `ReactCommon/yoga`, 3 tests also fail on `origin/main`: `measure_root` min-width/aspect-ratio (got 300x150, want 120x60), `paragraph_yoga_tests` inline counter width growth, and `parity_units` `font_size 0` zero-height. Pin an RN Yoga revision, fetch it in `check-all.sh`, set `NVE_REQUIRE_YOGA=1`, and root-cause those 3.

- [ ] **Deferred OS Capability Modules (Deleted Pure-L0 Stubs)**
  - The 7 pure-L0 stub crates (`audio`, `fonts`, `location`, `notifications`, `sensors`, `share`, `web-auth`) were deleted in Step 1 Part B because they had zero real OS implementations. Re-introduce each module only when backed by real OS APIs (CoreAudio/WASAPI/AAudio, CoreText/DirectWrite/Fontconfig, CoreLocation/FusedLocation, UNUserNotificationCenter/WinRT Toast/NotificationManagerCompat, CoreMotion/SensorManager, UIActivityViewController/Android ShareSheet, ASWebAuthenticationSession/CustomTabs) and verified on real targets.

- [ ] **Native `WebView` & `VideoPlayer` Adapters for Windows / GTK / Qt / Flutter**
  - Apple `packages/modules/native-views/apple` ships real `NSVisualEffectView`/`WKWebView`/`AVPlayer`, Windows ships real DWM blur, and Flutter ships real `BackdropFilter`. Counter-only `nullptr` WebView/VideoPlayer stubs and self-blur hacks were removed from Windows/GTK/Qt/Flutter; implement real WebView2/MediaFoundation, WebKitGTK/GStreamer, QtWebEngine/QtMultimedia, and platform-view adapters when needed.

- [ ] **Foreign Framework `<Island>` Compositor Runtime**
  - Spec-only `packages/core/interop/src/handoff.rs` was deleted in Step 1 Part B because zero runtime mounting existed. Design and build real native view-hierarchy and GPU texture handoff (`IOSurface`/`AHardwareBuffer`/`DXGI`/`DMA-BUF`) only when an end-to-end host compositor requires it.

---

## Postponed / Long-Horizon

- [ ] **L4 Gold-Standard Standalone Cross-Platform Camera (`react-native-vision-camera` Bar)**
  - `packages/modules/camera` intentionally retains only the typed `CameraPreview` `NativeViewSpec`, 40B `#[repr(C)]` `CameraFrameWireLayout`, and pluggable VisionCamera v5 hybrid adapter contracts (`@protocol NveVisionCameraAppleBridge`, `NveVisionCameraAdapter.kt`, `HybridCameraSession`). All incomplete standalone platform stubs (`NativeCamera`, `InMemoryLinuxCameraBridge`, `InMemoryWindowsMediaCaptureBridge`, standalone `AVCaptureSession`/`CameraX`/`getUserMedia` wrappers) were removed.
  - Shipping a true L4 standalone cross-platform camera requires a dedicated multi-milestone effort covering:
    - Real hardware device/lens discovery (wide, ultra-wide, telephoto, logical multi-cam, continuity/external cameras) and explicit format negotiation (4K, HDR10/Dolby Vision, 60/120/240fps, aspect ratios, stabilization modes).
    - Lifetime-safe zero-copy GPU frame processors (`CVPixelBufferRetain`/`Release`, `AHardwareBuffer_acquire`/`release`, `ID3D11Texture2D`, PipeWire `DMA-BUF`, Web `requestVideoFrameCallback`) with synchronous worklet/callback backpressure.
    - Production photo capture (RAW/HEIF/JPEG, flash, HDR, quality/speed prioritization, EXIF/orientation) and hardware video+audio muxing (`AVAssetWriter`, `MediaCodec`/`MediaMuxer`, Media Foundation Sink Writer, GStreamer/PipeWire) with pause/resume and disk-full recovery.
    - Full camera controls (tap-to-focus/exposure metering, ISO/shutter/EV, optical/digital zoom ramps, torch, OIS/EIS, sensor/device rotation handling) and OS lifecycle hardening (backgrounding, phone call / audio-session interruptions, thermal throttling, permissions).
    - Real physical device QA matrix across iOS, Android (LEGACY/LIMITED/FULL/LEVEL_3), macOS, Windows, Linux, and Web browsers.

---

## Flagship / Vision (Remaining Work Only)

- [ ] **Fullstack Server↔Client DX — Slice 3 (Slice 2A `nve-rpc-wire` `89a67c3f` & Slice 2B `nve-http-wasip2` `ff1e7bf5` landed)**
  - **Slice 3 — Multi-Language Client Codegen & Ergonomic Macros (Demand-Driven)**: Add optional `#[nve::service]` / `#[nve::query]` sugar only where real app usage proves clear ergonomic wins over `procedures!`, and emit typed Swift/Kotlin/Dart/TypeScript CBOR RPC clients from shared procedure descriptors if polyglot hosts need direct server calls.

- [ ] **Flagship Local-First Workspace & Messaging App (`examples/studio-workspace`)**
  - Core modules (`nve-ui`, `nve-router`, `nve-host-services` + `nve-clipboard` + `nve-system-env`, Environment `TraitKey`s, unified `nve-sync` / `nve-sync-dioxus` / `nve-sync-web` / `nve-studio-sync-server` 3-tier multiplayer with live remote cursors and 0-JS HTTP/2 DSD, 100k Fenwick stream, Docs editor, Meta Workbench, binary `WorkspaceState` v4 + `StateFile`) and live `/examples/studio/` GitHub Pages deploy are landed; next step is wiring live OS host services + opt-in `<NativeView<CameraPreview>>` / `BlurSurface` in Studio.
