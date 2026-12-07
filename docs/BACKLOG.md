# Backlog

Open roadmap for `native-view-engine`, ordered from active P0/P1 work to Flagship/Vision items. Completed milestones live in [docs/CHANGELOG.md](./CHANGELOG.md); full L0–L4 & clean-slate Tier 1–3 capability coverage lives in [docs/progress.json](./progress.json).

---

## P0 — `v0.1.0` External Registry Bootstrap & Tag Cut ([docs/design/release-pipeline.md](./design/release-pipeline.md) §12)

- [ ] **One-time external registry bootstrap & `v0.1.0-rc.1` → `v0.1.0` launch**: all code, manifests, packaging scripts, and `.github/workflows/release.yml` are landed on `main`; remaining manual org/registry setup steps before cutting `v0.1.0-rc.1`:
  - Create public repos `github.com/nativeview/homebrew-tap` and `github.com/nativeview/nativeview-swift`, configure GitHub App `nativeview-release-bot` (`RELEASE_BOT_APP_ID`, `RELEASE_BOT_PRIVATE_KEY`), and create the tag-protected `release` GitHub Environment.
  - Request temporary crates.io new-crate publish burst increase from `help@crates.io` for the 65 Wave 1 `nativeview-*` crates (at least 7 days before tagging).
  - Bootstrap `@nativeview` org on npmjs.com, `io.github.nativeview` namespace + 4096-bit RSA GPG key on Sonatype Central Portal (`MAVEN_CENTRAL_*`, `GPG_SIGNING_KEY`, `GPG_PASSPHRASE`), and verified `nativeview.dev` publisher on pub.dev.
  - Cut `v0.1.0-rc.1` to verify Stages 1–5 and idempotent re-runs across all 7 channels, transition crates.io / npm / pub.dev to tokenless OIDC Trusted Publishing and revoke bootstrap tokens, then push signed annotated tag `v0.1.0`.

---

## Ported from old local branches (unverified)

21 local-only `t3/*` branches (4–12 days old) were classified change by change and deleted locally; each stays on `origin/backup/t3/<name>`. Every unique live commit from those branches has been ported onto `main`; only the unadopted `wasm-size` research prototypes remain listed below.

- [ ] **wasm-size research prototypes** (not adopted): `hosts/web-raw` (raw 0-import ABI + `nv_dom.js`), `hosts/web-min` (counter floor shell), the `nv_dom.js` CommandBuffer interpreter with its `WebDomMirror` parity suite, and the stage-6 fine-grained kernel / template compiler stay on their backup refs (cited in [research/wasm-size/README.md](./research/wasm-size/README.md)). Re-port only if stage 3 (JS interpreter) or template extraction is scheduled.

## P1 — Direct Typed Render ABI, Interaction Primitives & Host Parity (from [progress.json](./progress.json))

- [ ] **Declarative haptics S7 follow-ups ([docs/design/declarative-haptics.md](./design/declarative-haptics.md))**: S0–S6 shipped (`nv.haptic` 1-word 4-trigger table, X1 interceptors, `NodeHapticExt` / `view!` props, `HapticsSpec::{interaction, prepare}`, Apple singleton generator cache, Android `View.performHapticFeedback` + Compose `HapticFeedbackType`, Web `WebTableCaps::DECORATION` + `HapticWebSystem` iOS switch overlay + PWM `nv_policy!`, `Switch` C1, Windows `SimpleHapticsController`, Flutter/Dart). Remaining future items: CSS Haptics `resolve_style` emitter behind `CSS.supports` once a browser ships it, and scroll-snap firing on `HapticTrigger::Snap` once core scroll-snap events exist.

- [ ] **Pluggable & Composable Engine Seams ([docs/design/pluggable-engines.md](./design/pluggable-engines.md))**: execute the remaining 5-tier zero-overhead pluggability roadmap (Ranks 1–4 landed: `nativeview-physics` + `ScrollPhysicsEngine` + `packages/modules/scroll-physics`; unified `FocusTraversalPolicy` + `SpatialFocusPolicy` + `focus_traverse`; `SurfaceRuntime` `InputChain` + `dispatch_events_ex` + `shortcuts`/`tv` runtime adapters; unified `FrameTickRegistry` + `FrameWaker` + `tick_ex` + pluggable `VsyncPacer` & all-platform host pacing; unified `MemoryPressureHub` + `notify_memory_pressure` + `AssetSource` / `ResourceDecoder` / `AsyncResourceState` / `ResourceWorkerPool`):
  - **Rank 5** (P5a + P5b + P5c landed — see [docs/design/pluggable-engines.md](./design/pluggable-engines.md) §7 and [docs/CHANGELOG.md](./CHANGELOG.md)):
    - **Remaining Windows verification**: host suites for the Windows-only migrated hosts (Win32 runtime on Windows, RNW `NvRnwComponentView` raw forwarding) still need a Windows run on `samuel-pc`.
  - **Ranks 6 & 7 landed** (see [docs/design/pluggable-engines.md](./design/pluggable-engines.md) §§8–9 and [docs/CHANGELOG.md](./CHANGELOG.md)): `LeafMeasureHook` / `DragPayloadContributor` / `LeafHitTestHook` `SlotRegistry` seams + multi-extension `TypedStyle::extension`, `wasm32`-clean `FontSource` / `FontSourceChain` + `TextMeasurer` baseline/caret/hit-test metrics, and Skia-free `packages/core/compositor` (`nativeview-compositor`).

- [ ] **Examples + Runnable Example Apps for Every Module Across Every Platform**
  - Every capability module under `packages/modules/*` MUST ship colocated runnable examples and platform-native example apps (`packages/modules/<cap>/example/`) covering every platform it supports (Web/WASM, Desktop Skia/macOS/Windows/Linux, iOS Simulator `.app`/`.appex`, Android Emulator APK, Windows 11, Flutter/RN where applicable) so anyone can test each module end-to-end on real OS runtimes.
  - **First reference app (`packages/modules/widgets/example/`)**: shared `view!` widget provider (`todos`, `focus`, `status` exercising `widgets`, `gauge`, `progress`, `date-text`, `toggle`, `svg`) with runnable iOS Simulator `.app` + WidgetKit `.appex`, Android Emulator zero-AndroidX APK (`arm64-v8a` JNI + `NvAppWidgetProvider`), and Windows 11 Adaptive Cards 1.5 / MSIX `IWidgetProvider`.
  - **Remaining modules needing dedicated per-platform example apps or live host-app showcase screens**: `blur` (Apple / Flutter — Web standalone showcase landed), `haptics` (Apple / Android / Windows / Flutter — Skia desktop + Web standalone showcase landed), `clipboard` (Apple / Android / Windows / Linux GTK4+Qt6 / Flutter — Skia desktop + Web standalone showcase landed), `storage` (C++ host — Skia desktop WAL + Web standalone showcase landed), `linking` (Apple / Android / Windows / Linux — Skia desktop + Web standalone showcase landed), `desktop-menu` (macOS / Windows / Linux GTK4+Qt6 — pure-spec Skia desktop standalone showcase landed), `system-env` (Apple / Android / Windows / Linux GTK4+Qt6 / Dart — pure-spec Skia desktop + Web standalone showcase landed), `filesystem` (Apple / Android / Windows / Linux — pure-spec Skia desktop standalone showcase landed), `secure-store` (Apple / Android / Windows / Linux — pure-spec Skia desktop standalone showcase landed), `tv` (Android TV / tvOS / Tizen / webOS — pure-spec Skia desktop standalone showcase landed), `accessibility` (VoiceOver / TalkBack / Win32 UIA / AT-SPI — pure-spec Skia desktop AccessKit showcase landed), `webview` (Apple / Android / Flutter — pure-spec Skia desktop + Web standalone showcase landed), `video` (Apple / Android / Flutter — pure-spec Skia desktop + Web standalone showcase landed) (`widgets`, `camera`, `app-scene`, `canvas`, `svg`, `motion`, `blur`, `haptics`, `clipboard`, `storage`, `linking`, `desktop-menu`, `system-env`, `filesystem`, `secure-store`, `tv`, `accessibility`, `webview`, and `video` standalone example apps are landed).

- [ ] **Backend slimming (approved plan)**: execute remaining follow-ups of [docs/design/backend-slimming.md](./design/backend-slimming.md) (S2–S6, S7a, and Modular Hosts + Q1=C Closure M0–M6-4b landed: all 13/13 backends extracted and module-free, all 7 optional capability tables extracted into standalone modules, 14 universal core tables locked by `[INV:core-tables-minimal-box-set]`) on the S0 placement guards (`arch-invariants/src/placement/`).
  - Guards not in S0 because they have nothing to check yet: `NO_FFI_TARGETS` (S8, Flutter web Dart copy).
  - `nv_policy!` follow-ups: close-request keys stay in the scene-fact readers (string vocabulary with `isCloseRequestKey`, guarded by `close_request_guard`), not `nv_policy!` (integer families only).
- [ ] **Tooling: `kache` compiler wrapper** (global `~/.cargo/config.toml` `rustc-wrapper`) stalled one proc-macro compile for 29 min and moved `target/*/incremental` directories mid-build, failing many crates. Agents currently verify with `RUSTC_WRAPPER= CARGO_INCREMENTAL=0`. Root-cause or scope the wrapper so cache hits never mutate a live target dir.

- [ ] **Track 1B-2 — Host-Owned `packages/core/runtime` Follow-Ups (Platform Adapters; Slices 1–4 + Apple opt-in native-view & camera adapters landed)**
  - **Android emulator / Compose instrumentation CI**: add real emulator / Compose instrumentation runs in CI (JNI/Robolectric/Compose JVM suites already run in `check-all.sh`).
  - Dart / TS wasm32 `SceneReader`s read the row-index layout in tests only: wire them to a wasm32 `libnv_runtime` publisher once one exists (the browser shell lays out in the DOM and publishes no scene).

- [ ] **`nv.svg` native follow-ups ([INV:svg-native-every-host] + `layout_direction` RTL `mirror_directional` landed)**
  - Run the Direct2D `nv.svg` pixel suite (`d2d_svg.cpp`) live on Windows (`samuel-pc`).

- [ ] **Skia renderer: promote hot plugin pictures to GPU textures only if replay is the bottleneck ([INV:plugins-native-skia])**
  - The picture cache is verified and finished (see CHANGELOG). Automated Apple Silicon Metal GPU runs (`cargo bench -p nativeview-bench --features skia-metal --bench skia_gpu`, `SyncCpu::Yes`, `0.0` Rust allocs/frame warm) measure `svg_complex/1024` warm at `1.32 ms` (vs `10.75 ms` cold), `svg_icons64/24` warm at `512.5 µs`, `ui_cards/1k_cards` warm at `4.00 ms`, and `canvas_recorded/stress5k_1024` warm at `7.81 ms` (all under the `8.33 ms` 120 Hz frame budget). Cache a texture per hot node only if a heavier GPU workload confirms replay, not upload or layout, dominates.

- [ ] **Direct-First Hybrid FFI, Generic `ByteTransport`, Lock-Free `ServiceSlots` & Host-Service Decoupling (Windows MSVC Verification; Phases 1–5 landed)**
  - **Live Windows MSVC verification**: run live MSVC `/W4 /WX` verification of `packages/modules/*/windows` + `hosts/windows-shell` on `samuel-pc`.

- [ ] **Track 3B — Native Host Linkage, Hardware Vulkan/D3D12 Verification & OS Parity (Post-Track 1B-2)**
  - Run live MSVC `/W4 /WX` & native Win32 keyboard/IME/UIA (`nativeview_accessibility_windows.dll`) verification on Windows (`samuel-pc`; implementation + portable/zero-alloc tests landed in `75d4dbb1`), bind direct-FFI host services (Direct-First Phase 4) across native hosts directly against `libnv_runtime` (zero throwaway C++/JNI/Swift rewrites), and run real hardware Vulkan/D3D12 Skia parity tests on Linux/Windows GPUs (`samuel-pc`).

- [ ] **TV, Watch & Spatial Platform Backends — Physical On-Device Tizen/webOS Follow-Ups (`f08be669` landed)**
  - Engine (`nativeview-tv`), backend key interceptor, `nativeview-tv-web` controller, Kitchen Sink `?tv=1` / `#nv-tv-toggle` dogfooding, live injected `navigator.getGamepads()` Chrome CDP E2E, Tizen 6.5 / webOS UA emulation E2E (`tv_gamepad.mjs`), Android TV Activity Back/Gamepad-B forwarding (Robolectric verified), and Apple TV `tvOS` remote/Menu/spatial-focus tests + `AppleTVSimulator` SDK compile checks are landed; remaining: physical on-device Tizen/webOS hardware validation.

---

- [ ] **Host conformance single spec ([docs/design/host-conformance.md](./design/host-conformance.md), [INV:host-conformance-single-source])**: spec crate, C++/Java/JS codegen, and live 15/15 0-skip runners (core layout, hit-test, input, a11y, paint, top-layer light-dismiss / modal Escape + focus restore, vertical scroll offset + overflow clipping, `@container` visual override, and `:focus` `StateRules` visual override) for `skia-shell`, macOS AppKit, GTK4, Qt 6 Widgets, Android Views (Robolectric `@GraphicsMode(NATIVE)`), and Web (real Chrome CDP) landed (`PENDING_RUNNER_CEILING = 1`). Remaining:
  - Runner for Windows (implement the a11y probe through `IUIAutomation` in the test target, not a skip).
  - Grow the spec for remaining families (components paint, desktop-menu dump, Direct-FFI module calls) and delete each host's hand-written duplicates, mapping every deleted assertion in the design doc's §6.

## P1 — Verify on `samuel-pc`: `85dadd4bb`, `e94aeea86` (merged unbuilt from `t3/widgets-windows-verify` + `t3/windows-msvc-fixes`)

- [ ] **MSVC `/W4 /WX` build**: `packages/modules/widgets/example/windows` (WIN32 subsystem + `/ENTRY:mainCRTStartup`, `/bigobj`, `attach_parent_console_if_needed`), `packages/modules/widgets/windows` + `packages/modules/toggle/windows` (+ their `test_adaptive_card_emitter` / `test_toggle_adaptive_card`), `packages/backends/windows` + `hosts/windows-shell` (new `nv/host/scrollbar.hpp`, `NvWinHost::scrollbar_*`). Fix any warning at the root.
- [ ] **Widgets Board render** (`build.ps1`, packaged with the VCLibs / WindowsAppRuntime 1.8 dependencies): no console window on COM activation; `--preview` prints to the parent console; text buttons are native `Action.Execute` (accent → `positive`, attention → `destructive`); checked toggles `emphasis` + green `good` checkmark in light and dark mode; `container_relative_shape` roots without double border / rounded corners; SpaceAround/SpaceEvenly/Center gauge rows evenly spread. The emitter changes (`has_border` no longer blocks the native button path, toggles no longer `accent`) may break existing `test_adaptive_card_emitter` expectations: update them to the new output.
- [ ] **windows-shell scroll tests**: `nv_windows_shell_test` (`test_scroll_containers`, new `test_scrollbar_thumbs`) and the D2D suite (new `test_scrollbar_thumb_pixels`); live: drag a thumb, click a track, release outside the window, Alt+Tab mid-drag (capture loss ends it).
- [ ] **Core + gate**: `cargo test -p nativeview-layout -p nativeview-runtime` (`scroll::scrollbar_thumbs`, `scrollbar_c_api`), clippy, `cargo xtask codegen abi --check`, arch-invariants LOC ratchet (`packages/core/host-cxx` re-measure).

## P1 — UI & OS Capability Maturity (from [progress.json](./progress.json))

- [ ] **`nv.native_component` remaining OS-host verification & dogfood example (`L2` — Web Chrome CDP, Skia, macOS AppKit, iOS Simulator UIKit, Android Emulator `Pixel_10` Views & Compose, GTK4, Qt 6 Widgets+Quick, C++ core, Dart, Flutter verified)**
  - Run the remaining OS-host leaf end to end on Windows (`samuel-pc`, mingw-compiled only: `WinNativeChildHook` HWND placement, `STATIC` placeholder, `DestroyWindow` on unmount).
  - Add a dogfood example that imports a real RN component (`nv codegen import-rn`) and registers a factory on each host.

- [ ] **Close-Request Host Follow-Ups ([INV:close-request-single-path] landed across all 9 native hosts + Web; SwiftUI/UIKit/Flutter focus, Tab-trap & modal opener restore parity landed)**
  - Win32 / Direct2D top-layer paths (`Overlay.cpp` focus, D2D scrim) are tested only through the portable core on macOS: run `nv_windows_shell_test` on `samuel-pc`.
  - Native `nv pair` client: the pair server never routes close requests (the paired host owns the scene; the Web client's browser close watchers close natively). A future native pair client needs a wire message carrying the app's `DispatchResult::CLOSE_REQUEST` for the dispatched `EventBatch`, routed client-side through `LaidOutScene::dispatch_routing_close_request`.

- [ ] **Desktop OS Polish Follow-Ups (Live Windows MSVC & Linux Wayland Verification, Win32 Acrylic/Mica Backdrop, Frameless Titlebar Drag / Snap Layouts)**
  - Live layout inspector (`3ce3a177`), internal + external OS file drag-and-drop (Slice B), `packages/modules/desktop-menu` v2 (incl. pure-GIO Linux `com.canonical.dbusmenu`, multi-DPI `icon_frames`, screen-space `TrayAnchorRect`, split left/right clicks, Win32 `NOTIFYICON_VERSION_4` + `TaskbarCreated`), and multi-surface `packages/modules/app-scene` (ADR-015, Slices 0–5) are landed; remaining work is live Windows MSVC `/W4 /WX` verification of `app-scene`/`desktop-menu` v2 on `samuel-pc` (MinGW-w64 `-Werror` 62/62 verified), live Linux desktop/Wayland `gtk4-layer-shell` runtime verification, optional Win32 `IDCompositionDevice` premultiplied Acrylic/Mica backdrop in `NvWinHostWindow`, and custom frameless titlebar drag / Windows 11 Snap Layouts.

- [ ] **Deep-Link Delivery Follow-Ups**
  - `hosts/skia-shell` now ships unified opt-in inbound OS deep-link hooks across macOS (`kAEGetURL`), Linux (CLI URI capture + POSIX `AF_UNIX` single-instance IPC listener/forwarder in `linux/core.c`), and Windows (CLI URI capture + Win32 `WM_COPYDATA` `HWND_MESSAGE` listener/forwarder in `windows/core.c`) via `NativeLinking::install_os_deep_link_guard`; remaining work is live off-machine Win32, Linux GIO/desktop, and Android APK runtime verification (macOS live `AF_UNIX` + `kAEGetURL`, desktop JNI + Robolectric, and MinGW-w64/C11 `-Werror` cross-checks verified).

- [ ] **CSS `@container` Query Follow-Ups (size queries, named containers, container-relative units, & zero-ABI-bump native OS-widget visual/transform/typography overrides landed)**
  - The opt-in Yoga engine evaluates neither `@media` nor `@container` (debug builds warn once per engine).
  - Writing modes: `ContainerEnv` treats inline-size as width; it needs logical axes once NV gains vertical writing modes.

- [ ] **Deferred OS Capability Modules (Deleted Pure-L0 Stubs)**
  - The 7 pure-L0 stub crates (`audio`, `fonts`, `location`, `notifications`, `sensors`, `share`, `web-auth`) were deleted in Step 1 Part B because they had zero real OS implementations. Re-introduce each module only when backed by real OS APIs (CoreAudio/WASAPI/AAudio, CoreText/DirectWrite/Fontconfig, CoreLocation/FusedLocation, UNUserNotificationCenter/WinRT Toast/NotificationManagerCompat, CoreMotion/SensorManager, UIActivityViewController/Android ShareSheet, ASWebAuthenticationSession/CustomTabs) and verified on real targets.

- [ ] **Native `WebView` & `VideoPlayer` Adapters for Windows / GTK / Qt / Flutter**
  - Apple `packages/modules/{blur,webview,video}/apple` ships real `NSVisualEffectView`/`WKWebView`/`AVPlayer`, Windows ships real DWM blur, and Flutter ships real `BackdropFilter`. Counter-only `nullptr` WebView/VideoPlayer stubs and self-blur hacks were removed from Windows/GTK/Qt/Flutter; implement real WebView2/MediaFoundation, WebKitGTK/GStreamer, QtWebEngine/QtMultimedia, and platform-view adapters when needed.

- [ ] **Foreign Framework `<Island>` Compositor Runtime**
  - Spec-only `packages/core/interop/src/handoff.rs` was deleted in Step 1 Part B because zero runtime mounting existed. Design and build real native view-hierarchy and GPU texture handoff (`IOSurface`/`AHardwareBuffer`/`DXGI`/`DMA-BUF`) only when an end-to-end host compositor requires it.

---

## Postponed / Long-Horizon

- [ ] **Cross-Platform Camera — Live Hardware QA & Post-Slice-5 Follow-Ups (Slices 0–5 Implementation Landed)**
  - Plan: [docs/design/camera.md](./design/camera.md). Slices 0–5 implementation (consolidated L4 `camera.nv.rs` spec + `CAMERA_POLICY`, Skia Metal `P010`/D3D12/Vulkan external-texture importers & CPU `P010`/`Yuv420_888` decode, Apple/Web L4, Android CameraX `1.5.3` + `-Xcheck:jni`, pure-Dart `camera/dart` + Flutter `TextureLayer`/`camera/flutter`, Windows MF/D3D11 pure-C11 core, and Linux PipeWire/Portal/V4L2 pure-C11 core) is landed (see [CHANGELOG.md](./CHANGELOG.md)).
  - **Windows hardware & MSVC QA (`samuel-pc`)**: run live MSVC `/W4 /WX` build + D3D12 shared NT handle importer + real webcam capture/recording/3A/disk-full QA for `packages/modules/camera/windows` and `hosts/windows-shell` (`-DNV_ENABLE_CAMERA=ON`).
  - **Native Linux CI & hardware QA**: run live PipeWire (`org.freedesktop.portal.Camera` + `SPA_DATA_DmaBuf` modifier negotiation) and V4L2 (`VIDIOC_EXPBUF`) CI + real webcam QA with Vulkan DMA-BUF import across `skia-shell`, `gtk-shell`, and `qt-shell`.
  - **Physical mobile device QA**: run on-device camera matrix across physical iOS (ProRAW/HDR10 `P010`/HEVC Main10/multi-cam/thermal/interruption) and physical Android devices spanning `LEGACY`, `LIMITED`, `FULL`, and `LEVEL_3` hardware levels (CameraX `1.5.3`, `AHardwareBuffer`→Vulkan, Flutter `SurfaceProducer`).
  - **Preview geometry / orientation follow-up (optional)**: add a `stream_config_changed` event (or `RotationCoordinator` surface-geometry notification) if dynamic sensor/preview aspect-ratio and rotation transitions need push updates to host preview surfaces beyond current layout/table state.

- [ ] **Cross-Platform `<ShaderView>` / Portable Shader Effects (`packages/modules/shader`)**
  - Standalone opt-in module for custom GPU fragment/effect shaders (typed uniform buffers via `FlatResource`, zero core/backend coupling), lowering one portable shader authoring/IR subset to each host's native consumer: SkSL (`SkRuntimeEffect` on Skia, `RuntimeShader`/AGSL on Android 13+), WGSL/GLSL ES 3.00 (WebGPU/WebGL2 on Web), MSL/Metal AIR (Apple / SwiftUI `[[stitchable]]` / `CAMetalLayer`), SPIR-V/GLSL (Flutter Impeller, Qt 6 `qsb`, GTK4), and DXBC/D3D12 interop (Windows).
  - **Build-time path (default candidate)**: pure-Rust `naga` (already `wasm32`-clean with WGSL, GLSL ES 3.00, SPIR-V, MSL, HLSL) plus a small SkSL/AGSL backend for `nv codegen` / proc-macro emission, paired with Skia's persistent pipeline cache (`fPersistentCache`) or Graphite precompile.
  - **Runtime / SDUI / Studio node-graph path (watch list)**: re-evaluate [Shokado](https://shokado.org/) (zero-dep MIT C structured-SSA IR, untrusted-input sandbox, runtime linking, CPU VM for headless tests, direct SPIR-V/AIR/DXIL without LLVM/DXC) if we add wire-delivered SDUI shaders or a Studio visual shader graph — would require WGSL, GLSL ES 3.00, SkSL/AGSL, and broader DXIL/Metal coverage (either upstreamed or contributed).

- [ ] **Native Enriched Markdown Renderer & Rich-Text Input (`enriched-markdown` Bar)**
  - Reference benchmark: [software-mansion/enriched-markdown](https://github.com/software-mansion/enriched-markdown) (MIT, native text rendering & rich-text editing with Markdown output, zero WebViews). NV already has full CommonMark/GFM/MDX parsing, incremental `StreamingMarkdownParser` (`O(tail)` per chunk, immutable committed prefix, speculative inline closing, `finish()` bit-exact parity), and `limn-hl` zero-copy streaming syntax highlighting (`each_highlight_token`) in `nativeview-mdx` (`L3`), docs-oriented renderers in `nativeview-docs`, and engine-level inline rich-text paragraphs (`NvParagraphSpan`) + native selectable text; this covers promoting and extending them into first-class reusable app primitives (standalone opt-in module / `nativeview-ui` surface, zero core/backend coupling).
  - **Read-only `<MarkdownView>` (landed in `nativeview-docs`)**: standalone `MarkdownView`, thread-safe incremental `StreamingMarkdownView` + `StreamingMarkdownHandle` (wired to `StreamingMarkdownParser` for zero-churn tail-only LLM streaming), `MarkdownCallbacks` (`on_link`, `on_link_context_menu` with `(href, label, x, y)` on links/autolinks/heading anchors, `on_copy_code`, `custom_block` override), explicit `LayoutDirection` RTL support, and Dynamic Type (`text_scale` / `scaled_control_px`) scaling are landed on the shared `BlocksView`/`InlinesView`/`HighlightedCodeView` renderer without requiring a `DocsShell`.
  - **Rich-text `<MarkdownInput>`**: live-styled native text editor (headings, lists, inline formatting, links, mentions) outputting clean Markdown, built on NV's native text-input / IME / UAX #29 selection primitives instead of a WebView.
  - **Opt-in heavy add-ons** (separate feature/crates so apps not using them pay zero binary size): block & inline **LaTeX math** (e.g., [RaTeX](https://ratex.lites.dev/) or native math layout with spoken-text screen-reader labels) and **tree-sitter** AST/semantic syntax highlighting for fenced code blocks (beyond `nativeview-mdx`'s lightweight `limn-hl` lexical highlighter).

- [ ] **Layout Specialization & AOT Style Packing — Tier 2 (`PackedStyle` & Virtualization, Profile-Gated; Tier 1 `StyleView`/containment/`changed_rects`/Skia+Runtime O(changed) resync & Tier 2 `SIMPLE_FLEX_1D` zero-alloc kernel landed)**
  - Gate on real profiles showing `view!` style authoring (not text shaping or GPU rasterization) as the next bottleneck.
  - **AOT `const` `PackedStyle` + `Theme`-cached `Rc` presets**: `const fn` builder emitting `&'static [u32]` `RowPatch` words (`IntoAttributeValue` with zero `Rc` alloc, O(1) `ptr_eq` skip, single `apply_row_patch`), paired with `Theme`-cached presets for `nativeview-ui` (where ~26% of styles are theme-token-only vs ~40–48% pure literals in apps).
  - **Virtualization & niche SIMD kernels**: list/grid virtualization so offscreen rows skip layout entirely; avoid general per-component machine-code AOT layout (49% of UI nodes are dynamic text leaves, L1i thrashing, breaks Tier-1 `RowPatch` hot reload & `NV02`/`cdylib` ABI).

- [ ] **General Element Anchoring, `anchor-fill` Geometry Glide/Morph & Resolved-Fallback Queries (Inspiration: [Anchored Auto Layout](https://nerdy.dev/anchored-auto-layout))**
  - Extend NV's existing top-layer `nv.overlay` anchoring (`packages/core/layout/src/overlay.rs`, `packages/backends/web/src/overlay_anchor.rs`), `nv.motion` declarative springs, and `@container` size queries with three general cross-platform layout/motion primitives (Web lowers to native CSS Anchor Positioning + `@container anchored(...)`; native hosts resolve in `nativeview-layout` + `nv.motion` publish-time overrides):
  - **In-tree element anchoring + subtree `anchor_scope`**: anchor any positioned node to another element (flex item, grid cell, tab trigger) with locally scoped anchor names (`anchor-scope: all` per repeated row/card without unique global IDs) and `anchor-fill` size matching (`anchor-size()`).
  - **Interruptible anchor-retarget & layout-morph transitions (`matchedGeometryEffect` / `layoutId` / "move the cheese")**: smoothly interpolate `(x, y, width, height)` when an element retargets to a different anchor (tab/segmented-control pill, hover highlight) or when pinned via `anchor-fill` to snapping grid↔list layout cells — driven via `nv.motion` publish-time overrides (0 per-frame Taffy relayout, spring-interruptible) on native hosts and CSS inset/size transitions on Web, honoring `prefers-reduced-motion`.
  - **Resolved-fallback styling (`@container anchored(fallback: ...)`)**: let descendants (e.g. tooltip arrows, popover carets) style declaratively based on which collision fallback (`flip-block` / `flip-inline` / resolved side) won, without app-level re-renders.

- [ ] **React Native GPUI & Loom Interop (`streetwriters/react-native-gpui` & `streetwriters/Loom`)**
  - Desktop React Native interop with [streetwriters/react-native-gpui](https://github.com/streetwriters/react-native-gpui) (macOS/Windows/Linux desktop RN rendered on Zed's Rust GPUI) and [streetwriters/Loom](https://github.com/streetwriters/Loom) (Streetwriters' C++ React Native renderer). Keep Loom strictly as an external host renderer we export into — never adopt Loom's C++ shadow tree inside NV core (ADR-004, ADR-008, `[INV:single-scene-abi]`, `[INV:core-zero-native-cxx]`).
  - **Model A island export (`nv codegen export`)**: extend `ExportTarget` / `ExportRnOutput` (`packages/core/codegen`) with a desktop `react-native-gpui` + Loom host target that mounts `nv_runtime::SurfaceRuntime` over `SceneReadGuard` + `NvBinValue` props/events and bridges `NV_IFACE_LAYOUT` (`measure_surface` / `on_intrinsic_size_invalidated`) into Loom's C++ leaf measurement/registration API. Isolate the GPUI adapter crate from the default workspace `Cargo.lock` so `react-native-gpui`'s `GPUI_PIN.md` git pin cannot churn core builds; prefer painting `NvSceneView` slabs directly with GPUI primitives over an offscreen Skia texture blit to avoid GPU context/drop-order conflicts and preserve foreign child-slot interleaving.
  - **Desktop TurboModule & host-component import (`nv codegen import-rn`)**: emit Rust/C++ adapters for `react-native-gpui` TurboModules (`react-native-gpui-modules`) without booting Hermes/JS, and wire `nv.native_component` slot factories when hosted inside `react-native-gpui`.
  - **Optional standalone GPUI backend (demand-gated)**: evaluate a standalone `StoreBackend` / `NvSceneView` GPUI host only if a real user workload justifies full all-platform module-leaf parity (`canvas`, `svg`, `charts`, `blur`, `video`, `text-input`, `inspector`, `gpu-canvas`) and `Placement-Growth` approval.
  - **Pre-design upstream inspection**: verify `streetwriters/Loom`'s custom host-component registration, prop/event delivery, and leaf measure C++ ABI (and whether it targets mobile as well as desktop), plus `streetwriters/react-native-gpui`'s Rust host-component registration trait, pinned `gpui` revision, and TurboModule FFI surface.

---

## Flagship / Vision (Remaining Work Only)

- [ ] **Fullstack Server↔Client DX — Slice 3 (Slice 2A `nativeview-rpc-wire` `89a67c3f` & Slice 2B `nativeview-http-wasip2` `ff1e7bf5` landed)**
  - **Slice 3 — Multi-Language Client Codegen & Ergonomic Macros (Demand-Driven)**: Add optional `#[nv::service]` / `#[nv::query]` sugar only where real app usage proves clear ergonomic wins over `procedures!`, and emit typed Swift/Kotlin/Dart/TypeScript CBOR RPC clients from shared procedure descriptors if polyglot hosts need direct server calls.

- [ ] **Flagship Local-First Workspace & Messaging App (`examples/studio-workspace`)**
  - Core modules (`nativeview-ui`, `nativeview-router`, `nativeview-host-services` + `nativeview-clipboard` + `nativeview-system-env` + `nativeview-filesystem` + `nativeview-secure-store`, opt-in `blur` `BlurSurfaceCard` + `camera` `CameraHuddleStage` Direct-FFI leaves, Environment `TraitKey`s, unified `nativeview-sync` / `nativeview-sync-view` / `nativeview-sync-web` / `nativeview-studio-sync-server` 3-tier multiplayer with live remote cursors and 0-JS HTTP/2 DSD, 100k Fenwick stream, Docs editor, Meta Workbench, binary `WorkspaceState` v4 + `StateFile`) and live `/examples/studio/` GitHub Pages deploy are landed; remaining follow-up is live physical-webcam / OS-blur visual QA across macOS/iOS/Android/Windows hosts.
