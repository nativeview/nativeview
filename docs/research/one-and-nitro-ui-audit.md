# Comparative Audit: `onejs/one` (v3.2.6) & `margelo/nitro-ui` (v0.6.1) vs. Native View Engine

*Audited 2026-12-11 from full repository code, commit histories, issues, and PRs of [`onejs/one`](https://github.com/onejs/one) (`v3.2.6`, `3e2e8a5d4`, 2,619 recent commits) and [`margelo/nitro-ui`](https://github.com/margelo/nitro-ui) (`v0.6.1`, 768 commits).*

---

## 1. `onejs/one` (v3.2.6)

### Architecture
- **Evolution**: Started as Vite + React Native (`vxrn`, v1), moved to direct Swift/Kotlin imports + Rolldown + Bun AOT (v2), and in v3 replaced every layer below React with a ~97 MB single-binary CLI (`one`), a shared C++ core engine (`peach-engine`, ~399k LOC), Bun AOT machine-code compilation, a native C++ CSS cascade, and thin OS hosts (UIKit/SwiftUI, AppKit, Material 3/Compose + Dawn/Vulkan, GTK 4/Wayland, Windows Composition, plus 3-tier Web: 22 KB DOM, 165 KB Wasm core, or 2.9 MB `Stage` Skia `OffscreenCanvas` worker).
- **Flat C ABI & Transactional Commits (`peach_core.h`, `node_table.cpp`)**: Plain C ABI, `uint64_t` handles packing 32-bit slot + 21-bit generation (exact JS 53-bit integer, permanently retired after 2M generations). React appends 12-word `Uint32Array` rows + 8-byte-aligned payloads and commits once per frame (`peach_txn_begin/apply`) with staging-overlay validation. `PEACH_HOST_IMPORT` expands to JS imports in Wasm and direct `extern "C"` symbols under `PEACH_HOST_DIRECT_DISPATCH`.
- **Frame Loop (`frame_record.h`)**: 128-byte dual-cache-line `FrameRecord` with an even-odd seqlock on line 0 and producer demand flags on line 1; idle apps arm zero frames.
- **Native CSS Cascade (`native/core/css/`, `oneStyleCompiler.ts`)**: Build-time compiled binary rule sets with R-to-L selector opcodes, a masked counting Bloom filter for ancestor matching (tracking only features referenced by ancestor selectors), and dependency-tracked invalidation (custom-property root switch dropped 500 ms → 1.8 ms; 22,201/22,685 Tailwind v4 utilities match Chromium).
- **Layout (`native/layout/`)**: One node arena serving Yoga flexbox, SwiftUI proposal layout, and CSS block/inline/float/grid. Evaluated and rejected Taffy (17.4 ms vs Yoga's 12.4 ms on navigation; 164/627 Yoga conformance mismatches).
- **Routing & Render Modes (`one-route-manifest`, `one-v3/src/router/`)**: Single manifest generating TS, Swift, and Kotlin route bindings. Per-route/folder `+ssg`, `+ssr`, `+spa`, `+api` modes; `web.hydrate: 'load' | 'paint' | 'intent'` with an inline early-tap queue (`earlyLinkTaps.ts`) and pointer-down prefetch; hidden-screen lifecycle (`keep` / `pause` / `unmount`, oldest-first eviction on iOS memory warning); adaptive `Presentations` (`sheet`, `modal`, `adaptive`), `Split`, and `Drawer`.
- **Bundler, AOT & OTA (`one-bundler`, `one-native-engine`)**: Unified Bun + Oxc pipeline; Bun AOT compiles JS/TS to native machine code (6.5–24× over JIT-off JSC); post-tree-shake binary-level native reachability pruning (`iosLinkSet.ts`) links only used Apple SDK frameworks; partial OTA updates (`#1246`) swap only changed modules while keeping unchanged modules AOT and rolling back if root layout fails to render.
- **DX, Testing & Agent Tooling**: `one check` (static portability/CSS/TS linter with `--format json` and `--fix`), `one test` (same test runs on headless virtual-clock core + Web/iOS/macOS/Android/Linux), `one verify` (390px/1024px light/dark a11y + horizontal overflow + 200% text scaling + scroll FPS audit), `one mcp` (zero-dep stdio MCP server), bundled offline `.one/docs/`, and in-app circled-screenshot feedback reports.

### Production Lessons, Bugs & Tradeoffs
- **App Store / Play Store rejections**: Unused linked sensitive APIs triggered ITMS-90683 (`#1215`, `#1250`, `#1327`, PR `#1311`); Android 16 KB page-size alignment failures in third-party native deps (`#1245`, PR `#1247`); R8 stripping reflected constructors under minify (`#1261`, PR `#1262`); prebuilt Swift xcframeworks tied to an exact Xcode beta build broke newer Xcode releases (`#1339`).
- **Memory & engine fixes**: Cut iPad photo-list memory from ~37 MB to 30.2 MB (below UIKit's 33.7 MB) via (1) 2-channel 16-bit gray+alpha B&W text rasters, (2) dropping TextKit layout stacks on passive paragraphs and rebuilding lazily on hit-test/selection, and (3) capping `node_table` growth to 25% above 2,048 slots.
- **Subtle bugs**: `std::chrono::steady_clock` advances during macOS sleep while `CADisplayLink` pauses (use `mach_absolute_time`); HarfBuzz shaping at 1 font unit rounds variable-font kerning (shape at 1/64 font unit); first-frame sheet layout flash when presenting before synchronous sheet measurement (PR `#1328`); `JSValueUnprotect` from main thread crashing JSC GC (`#1291`).
- **Open tradeoffs & gaps**: 31.76 MB iOS release download (JSC + Bun + ICU); 10k-node CSS mount 604 ms vs Chromium 17.3 ms; fixed 768 MiB Wasm shared heap + Stage Wasm OOB (`#1366`, `#1355`); open requests for live `one mcp` inspect/tap/screenshot (`#1336`), cross-platform geometry/style snapshots (`#1358`), and composable gesture negotiation (`#1348`).

---

## 2. `margelo/nitro-ui` (v0.6.1)

### Architecture
- **Core thesis**: Runs `react-reconciler` (mutation mode) synchronously on the OS main/UI thread inside Hermes / Static Hermes, talking directly to UIKit and Android Views/Fragments via `nitro-core` + `nitrogen` (`"environment": "bare"`, zero React Native/Fabric) and Static Hermes C FFI (`nitro-ffigen`).
- **Pluggable C Layout (`nitro-ui-layout`, `Layout.h`)**: Lynx Starlight (default, replaced Yoga in PR `#623`: 14.57 ms vs 35.62 ms on single-leaf update in 5,461 views on iOS; 30.04 ms vs 54.87 ms on Android) or Yoga. JS calls `globalThis.nitroLayout.NLSet*` via compiled Static Hermes C FFI (zero JSI boxing), and `NLApplyLayout(root)` invokes native `NLFrameCallback` directly in Swift/Kotlin with zero JS round-trip.
- **Self-Initiated Native Relayout (`NLLayoutIfNeeded`, PR `#1268`)**: Native controls (e.g., self-sizing `TextInput`) call `invalidateLayout()` → `NLLayoutIfNeeded(node)` inside `viewDidLayoutSubviews` (iOS) / `Choreographer` pre-draw (Android), solving only the owning root with cached viewport bounds and zero JS round-trip.
- **Prop & Style Coalescing**: 32-bit bitmask in `LayoutPropSetters.ts` deduplicates shorthand/edge layout FFI calls; grouped prop setters batch multi-axis transforms; colors pack to `u32` `0xRRGGBBAA`; `afterUpdate()` runs only when a native prop changed (`#1212`). Active PRs (`#1386`, `#1388`, `#1389`) add build-time style splitting (`{ layout, style, text }`) and dependency bitmasks.
- **Rendering Fast Paths**:
  - **iOS single-line CoreText (`TextLine.swift`, PR `#1214`)**: `CTLine` + `kCTForegroundColorFromContextAttributeName` drawn into a `CALayer` sublayer jumped 1,600 label updates/frame from 1–38 FPS (`UILabel`, stalled in UIKit accessibility) to 55–60 FPS.
  - **Android shared shadow masks (`ShadowMaskCache.kt`, PR `#1218`)**: Root-scoped 1 MiB LRU cache of blurred `ALPHA_8` silhouette bitmaps keyed by geometry, replacing per-view `RenderEffect`.
  - **Android hardware bitmaps (`#1217`)**: `androidEnableHardwareBitmap` halves displayed image RAM (with snapshot fallback caveat `#1216`).
- **List Recycling (`List.tsx`, `ListDataSource.ts`)**: Imperative external `ListDataSource` passes only metadata `(id, type, version, width?, height?)` across native boundary to `UICollectionView`/`RecyclerView`, skips native diffs when `id`+`version` match (`#1117`, `#1208`), and warns in `__DEV__` when row bind exceeds 8.3 ms.
- **Paired Hardware-Counter Performance CI (`scripts/performance/`)**: Alternating 64 AB/BA Release runs on Android 15 ARM64 measuring `perf_event_open` retired instructions (0.00% A/A variance) + frame-deadline jank with Bonferroni-corrected median CIs.
- **DX & Agent Tooling**: `nitro-ui debug devices|call|watch` domain-based CLI debugger (PR `#1385`), bundled `package-docs.md` in CLI (`#921`), structured diagnostic IDs with `SKILL.md` repair links (`#596`), and `nitro-ui-harness` on-device test runner.

### Production Lessons, Bugs & Tradeoffs
- **JS/GC Ceiling**: Even with typed `react-reconciler` Fibers under Static Hermes (PR `#1378`), ~40% of mount CPU time is Hermes GC (26% main-thread copying Fibers out of young gen). Chat benchmark memory: NitroUI 48 MB vs native 22 MB (`#1127`). Issues `#537`/`#538` and `#917` explore compiling TS to ART or swapping React for SolidJS signals.
- **Recurring Pitfalls**:
  - Per-view Android `OnTouchListener` breaks nested/simultaneous gestures (RFC `#813` proposes a root `GestureArbiter`).
  - Native swipe-back / rapid push-pop / reset desyncs JS router state from `UINavigationController` (`#932`, `#933`, `#1251`).
  - Starlight pixel-rounding clips the last glyph on 420 dpi Android (`#867`, PR `#1383`) without `ceil` to physical pixels.
  - Taffy evaluation (`#1124`) noted 12 patches needed for browser parity (`aspect-ratio`, intrinsic sizes, automatic min size).
  - Missing surface area: accessibility (`#838`), blur (`#859`), rich text spans (`#1029`), `zIndex`/`hitSlop` (`#1226`), exit animations (`#1143`).

---

## 3. Side-by-Side Comparison with Native View Engine (NV)

| Dimension | `onejs/one` v3.2.6 | `margelo/nitro-ui` v0.6.1 | Native View Engine (NV) |
| --- | --- | --- | --- |
| **Runtime / Memory** | JS/TS + React (custom reconciler) on Bun AOT/JSC (~31 MB iOS binary floor, GC heap) | JS/TS + React on Hermes / Static Hermes (~40% mount CPU in GC, 48 MB chat floor) | Rust (`view!` + `nativeview-reactive` signals), zero VDOM, zero GC, flat `NodeStore` word tables |
| **Core ABI** | Flat C ABI (`peach_core.h`), generational `u64` handles, 12-word batched commits | Per-object JSI `HybridObject` + Static Hermes C FFI (`nitro-ffigen`) for layout | Single flat `NvSceneView` / `SceneReader` + generated C ABI (`#[derive(NvAbi)]`, `#[nativeview_hybrid_spec]`) |
| **Layout** | Yoga + SwiftUI + CSS block/grid/inline in C++; rejected Taffy | Lynx Starlight (default) or Yoga behind C `Layout.h`; Taffy under evaluation | `TaffyStoreLayout` (default) + opt-in `layout-yoga`, zero FFI hop over `NodeStore` |
| **Platform Parity** | iOS, macOS, Android, Linux GTK4, Windows (early beta), 3-tier Web | iOS, Android (Web WASM PR `#1111` & Catalyst PR `#1299` in progress) | Web, Skia, C++/GTK4/Qt6/Windows, Apple AppKit/UIKit/SwiftUI, Android Views/Compose, Flutter, TUI (in progress) |
| **Virtual Lists** | Native scroll + React | Native `UICollectionView`/`RecyclerView` + imperative `ListDataSource` | Pure sans-IO `nativeview-virtual-list` (Fenwick `SizeModel`, `AnchorEngine`, `StickToEnd`, `RenderStack`, Grid/Masonry/Sliver) |
| **Routing & Web** | Unified manifest, `+ssg`/`+ssr`/`+spa`/`+api`, `intent` hydration, `Keep`/`Pause`/`Unmount` | `@react-navigation/core` + native iOS/Android stacks/tabs/splits/sheets | `nativeview-router` (typed `define_routes!`, stack/tabs/modals/guards/deep-links) + Light-DOM & DSD streaming SSR (no SSG/SPA/intent hydration or `Pause` lifecycle yet) |
| **Testing & Agent DX** | `one check`, `one test` (headless + OS), `one verify`, `one mcp`, circled feedback | `nitro-ui-harness`, `nitro-ui debug`, hardware-counter AB/BA perf CI | `nv doctor/dev/build/run/docs/shader/codegen`, `CountingAlloc`, `nativeview-bench` (no `nv check`, `nv verify`, `nv mcp`, or retired-instruction AB/BA CI yet) |

---

## 4. Actionable Takeaways Added to `docs/BACKLOG.md`

1. **Host Rendering & Native Relayout Fast Paths**: iOS single-line CoreText `CALayer` fast path (`CTLine` + `kCTForegroundColorFromContextAttributeName`), lazy TextKit stack teardown & 2-channel B&W text rasters, Android shared `ALPHA_8` shadow-mask LRU cache & `Bitmap.Config.HARDWARE` image decoding policy, self-initiated native relayout (`invalidateLayout` in `viewDidLayoutSubviews`/`Choreographer`) + synchronous first-frame sheet measurement, high-DPI text width `ceil` + HarfBuzz 1/64 font-unit shaping, and macOS sleep-safe `mach_absolute_time` frame clock.
2. **Layout Conformance & Style Invalidation**: Continuous browser/Yoga flexbox conformance & navigation benchmarks on `TaffyStoreLayout`; profile-gated dependency-tracked custom-property & masked-Bloom-filter ancestor invalidation.
3. **Router, Hidden-Screen Lifecycle & Multi-Mode Web**: `Keep`/`Pause`/`Unmount` hidden-screen lifecycle with memory-warning LRU eviction; native adaptive `Sheet`/`Split`/`Drawer` presentations with a single-authoritative transition state machine; per-route `SSG`/`SSR`/`SPA` render modes, `intent` hydration with early-tap queue, and route prefetching.
4. **DX, Verification & Agent Tooling**: `nv check` static portability linter, `nv verify` multi-viewport a11y/overflow/200%-scale/FPS audit, `nv mcp` + `nv debug devices|call|watch` live runtime inspector, structured diagnostic IDs with repair links, and cross-platform geometry/computed-style snapshots in `nv test`.
5. **Release Packaging Hygiene**: Per-capability & sub-permission link-time reachability pruning (ITMS-90683), Android 16 KB page-size alignment check, R8 keep rules, and Swift `BUILD_LIBRARY_FOR_DISTRIBUTION=YES` on distributed xcframeworks.
6. **Hardware-Counter Paired Release Benchmarking**: Alternating A/B/B/A Release runs with `perf_event_open` retired-instruction counters.
7. **`hosts/nitro-ui-kit` Upgrade**: Bump `@nativeview/nitro-ui` kit from `margelo/nitro-ui` `0.3.0` to `0.6.1`.
