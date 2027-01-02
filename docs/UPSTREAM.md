# Upstream Issues (`docs/UPSTREAM.md`)

Known bugs, quirks, and footguns discovered in upstream dependencies or platform toolkits, along with our local mitigations. Whenever an agent or delegate hits a real upstream issue, append a concise entry here with exact version/file/workaround details.

---

### React Native Yoga (`yogacore`)

- **`StyleValuePool` float-to-int overflow UB on large scalars**
  - **Observed**: `StyleValuePool::isIntegerPackable` does `static_cast<int32_t>(f)` before its range check, so any setter value with `|v| >= 2^31` (or `±inf` on number setters such as `flexGrow`) is float-cast-overflow UB (`StyleValuePool.h:182` under UBSan).
  - **Upstream**: fixed by react/yoga#2075 (`3a201ff4`, 2026-11-26), not yet in a release (v3.2.2) nor in React Native's vendored copy.
  - **Mitigation**: `packages/modules/layout-yoga/c_api/shim.cpp` only forwards finite, non-negative size values into Yoga setters. Style scalars with `|v| >= 2^31` are not range-clamped there yet: keep them out of Yoga-laid-out trees (the default Taffy engine is unaffected) until the upstream fix ships.
- **Detached `YGNodeRef` returns `NaN` layout metrics**
  - **Observed**: Reading `YGNodeLayoutGet{Left,Top,Width,Height}` on a node that was never laid out or was detached returns `NaN`, which triggers AppKit's `_NSViewValidateGeometry` `SIGTRAP` if forwarded into `NSView.frame`.
  - **Mitigation**: `packages/modules/layout-yoga/c_api/shim.cpp` (`sanitize_finite`) maps non-finite `YGNodeLayoutGet*` results to `0.0f` before they become `NvLayoutRect`s, so hosts never see `NaN` frames.
- **A percentage minimum along the main axis resolves against the grandparent**
  - **Observed**: `CalculateLayout.cpp` (`resolveFlexibleLength`) bounds a flex item with `mainAxisOwnerSize`, the size of the container of its container. `min-height: 50%` in a column of 100 px in a column of 200 px is 100 px high.
  - **Mitigation**: `packages/modules/layout-yoga/src/sizing_ratio.rs` (`apply_dual_min_aspect_ratio`) gives Yoga pixels for items with an `aspect-ratio` and for replaced leaves, whose limits it resolves in a second pass anyway; guarded by `overlay_fit::ratio_in_containers::an_image_follows_the_limits_of_its_parent_without_allocating`.
  - **Residual**: all other items (`docs/BACKLOG.md`).
- **An item whose minimum fills the container keeps its neighbours from shrinking**
  - **Observed**: If the minimum of one flex item plus a gap is larger than the container, all items of the line keep their basis and overflow. CSS Flexbox §9.7 freezes that item and lets the others shrink.
  - **Mitigation**: `packages/modules/layout-yoga/src/sizing_ratio.rs` (`apply_ratio_after_main_size`) gives an item that has an automatic minimum through its `aspect-ratio` this size as its basis, and neither grows nor shrinks it; guarded by `chrome_trees::ratio_boxes_are_where_chrome_puts_them`.
  - **Residual**: a `min-width` or `min-height` that the app sets.
- **Percentage widths resolve against `FitContent` upper bound during flex-basis measurement**
  - **Observed**: In `CalculateLayout.cpp` (`computeFlexBasisForChildren` / `computeFlexBasisForChild`), Yoga passes finite `availableInnerWidth` as `ownerWidth` even when `widthSizingMode == SizingMode::FitContent` (indefinite auto width), so a descendant with `width: 100%` inside an auto-sized (`flex-basis: auto`) flex item of a wrapping row resolves to the outer row's full width instead of behaving as `auto` per CSS Sizing Level 3 §5.2.1.
  - **Mitigation**: Give wrapping responsive flex columns that contain percentage-sized descendants an explicit `flex_basis` (e.g. `flex_basis_px(200.0)` alongside `min_width_px(200.0).flex_grow(1.0)`) so both Taffy and Yoga resolve a definite column basis symmetrically.
- **A box without height takes the whole width that it may have**
  - **Observed**: When the height available to a box is 0, `CalculateLayout.cpp` (`measureNodeWithFixedSize`) does not measure what is in it and returns the available width. A tab with `max-width: 200px` and a title of 35 px is then 200 px wide, in a browser 51 px.
  - **Mitigation**: none. Such a box shows nothing, and with any height its width is right. `clipped_parity::yoga_does_not_measure_what_lies_in_a_box_without_height` fails once Yoga measures it, and the parity test of the kitchen sink leaves these boxes out.

### `web-transport-quinn 0.14.0` vs `rind-rustls 0.23.4`

- **Observed**: `rind-rustls 0.23.4` changed `rind_rustls::default_provider()` from returning `Option<CryptoProvider>` to returning `CryptoProvider` directly, breaking `web-transport-quinn 0.14.0` (`src/crypto.rs:61`, `.map(Arc::new)`) on fresh lockfile resolves.
- **Mitigation**: `packages/core/wire/Cargo.toml` constrains `rind-rustls = ">=0.23.0, <0.23.4"` so crates.io consumers resolve `0.23.3` until `web-transport-quinn` ships a compatible release.

### rust-analyzer (`0.4.3133`): string-parsed proc-macro output gets out-of-file spans

- **Observed**: `codeLens/resolve` (impls lens) panics `line-index … invalid offset` on every `#[derive(NvAbi)]` type whose expansion is long. rust-analyzer's proc-macro server `TokenStream::from_str` (`crates/proc-macro-api/src/token_stream.rs`, `SpanLike::derive_ranged`) keeps the call-site anchor but sets each token's range to its byte offset inside the parsed string, so ranges point past the derive and often past EOF. rustc gives such tokens `Span::call_site()`.
- **Upstream**: rust-lang/rust-analyzer#22482 (open); still on master `efc6ca7`. Contradicts `impl FromStr for TokenStream` ("All tokens in the parsed stream get `Span::call_site()` spans").
- **Mitigation**: `packages/core/abi-macros/src/lib.rs` (`parse_at_call_site`) re-spans every parsed token to `Span::call_site()`. Any new proc-macro that emits via `str::parse::<TokenStream>()` must do the same.

### kache (`0.28.1`, global `build.rustc-wrapper` in `~/.cargo/config.toml`): build-script runs replayed across checkouts

- **Observed**: kache's build-script run cache (default on macOS/Linux) did not bind a run to the checkout when its `cargo:rerun-if-changed` inputs were absolute paths, so a run recorded in one worktree was replayed in another together with its `OUT_DIR` files. `nativeview-docs-site`'s `embedded_docs_content.generated.rs` then held `include_str!("<other worktree>/docs/content/…")`, and everything building it (`cargo run -p nativeview-cli -- codegen abi`) failed with 37 `couldn't read …/t3-<deleted worktree>/docs/content/*.mdx` once that worktree was removed; `cargo clean -p` did not help because the cache re-served the output.
- **Upstream**: kunobi-ninja/kache#1420, fixed by PR #1425 (first released in v1.0.0, 2026-10-05). Related: #1853 (replayed paths outside `OUT_DIR` that no longer exist), #1688 (dep-info naming the storing worktree's target dir, cosmetic).
- **Mitigation**: build scripts declare `rerun-if-changed` paths relative to the package and write no absolute path into `OUT_DIR` (`include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../…"))`); `examples/nativeview-docs-site/tests/build_script_outputs.rs` locks both. Upgrade kache to ≥ 1.0.0. Escape hatches for one build: `KACHE_BUILD_SCRIPT_CACHE=0` (build-script run cache only; it has no config-file key), `KACHE_DISABLED=1`, or bypass the wrapper with `RUSTC_WRAPPER= cargo …` / `CARGO_BUILD_RUSTC_WRAPPER= cargo …`.

### kache: workspace crates replayed from another worktree, hangs and incremental sweeps under load

- **Observed (2026-11-29)**: in a fresh scratch `CARGO_TARGET_DIR`, kache served `nativeview-codegen` compiled in another worktree, so `cargo xtask codegen abi --check` "verified" with a binary lacking newly added Askama templates. Under heavy parallel load kache hung and swept `incremental.kache-auto` dirs under running builds.
- **Upstream**: kunobi-ninja/kache#2073 (daemon hangs/fails compiles under load, open), #1635 (adaptive incremental dirs), PR #1491 (incremental sweep vs. live builds).
- **Mitigation**: `nativeview-codegen`'s `build.rs` embeds the bytes of every template into the same compilation as the Askama code, and `cargo xtask codegen abi` fails via `verify_embedded_templates` when they differ from the checkout's `templates/` (changed / not embedded / removed). Per-worktree `CARGO_TARGET_DIR` and `BUILD_ROOT` ([iteration-speed.md](iteration-speed.md#local-acceleration-configuration)). Reliable escape hatch: `RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo …`.

### Robolectric native graphics (`robolectric 4.14.1`, `@GraphicsMode(NATIVE)`, macOS arm64)

- **Symptom**: the test JVM aborts (exit 134, test shown as `SKIPPED`) with `JniConstants F … Class not found: java/nio/FloatBuffer` (or `ShortBuffer`) when the first native image decode runs on background threads, e.g. the bitmap cache's decode pool.
- **Cause**: the native runtime resolves its `java.nio` classes lazily on first use; concurrent first use off the main thread makes `FindClass` fail fatally. No upstream Robolectric issue found; the same abort is reported downstream (e.g. ivanDsky/PuzzleBox#1325, biskyt/MyTVPlayer#60).
- **Mitigation**: tests inject `ManualExecutor` (`packages/backends/android/src/testFixtures/kotlin/io/github/nativeview/android/`) into `NvBitmapCache`, which runs decodes on the test's main thread at fixed points. That also makes the tests deterministic. Any future Robolectric test that decodes on real worker threads must first decode one image on the main thread.

### Chromium `ServiceWorkerRegistration.getNotifications()` (observed on Chrome 159.0.8154.59, headless)

- **Observed**: `getNotifications()` deletes every stored persistent notification the display service does not list yet (`PlatformNotificationContextImpl::DoReadAllNotificationDataForServiceWorkerRegistration`). `showNotification` stores the record before the display is posted, so a read that overlaps a show (or lands right after it resolves) drops that notification from every later `getNotifications()` result for good, although it stays on screen. Polling during a show reproduces it reliably: an immediate read after `showNotification` returned `[]` forever, one 500 ms later listed it. `ServiceWorker.deliverPushMessage` (CDP) also returns before the worker's `push` handler runs.
- **Mitigation**: `packages/modules/notifications/web/js/host.js` (`SYNC_QUIET_MS`) never calls `getNotifications()` while one of its own shows is in flight, or within 2 s after a show settled or a push was relayed (the worker shows pushes right after relaying them); the cached delivered ids answer `list_delivered` meanwhile. `packages/modules/notifications/example/web/e2e.mjs` reads the list once per show, after the host's shows settled.

### `TextDecoder` / `TextEncoder` and wasm memory (Chrome, Firefox, Node 26)

- **`TextDecoder.decode` rejects `SharedArrayBuffer` views**
  - **Observed**: The Encoding Standard takes `AllowSharedBufferSource`, but Chrome still throws `TypeError: The provided ArrayBufferView value must not be shared` ([whatwg/encoding#172](https://github.com/whatwg/encoding/issues/172)), and Firefox's `AllowSharedBufferSource` WebIDL support is [bug 1696216](https://bugzilla.mozilla.org/show_bug.cgi?id=1696216). Node accepts shared views.
  - **Mitigation**: `DirectWasmHost` (`packages/core/host-ts/src/runtime/direct_wasm.ts`) detects shared memory at `attach` and copies with `slice()` before decoding. Non-shared memory decodes in place.
- **Non-ASCII `encodeInto` / `decode` are slow in V8**
  - **Observed** (Node 26.1): roughly 2–9 ns per UTF-16 unit for non-ASCII text, against ~0.1 ns for ASCII; `String.prototype.isWellFormed` costs ~1 ns per non-ASCII unit. A hand-written JS encoder loop is not faster beyond ~64 units.
  - **Mitigation**: none needed; large non-ASCII strings are bound by this, not by the binding (`hybrid_ts_wasm_bench`).

### WebAssembly JS String Builtins (`builtins: ['js-string']`)

- **Status**: Chrome 130+, Firefox 134+, Node 24+; Safari 26.2+ ([WebKit, Safari 26.6 notes](https://webkit.org/blog/18178/webkit-features-for-safari-26-6/)). On Safari 26.2–26.5, `compileStreaming` / `instantiateStreaming` reject the builtins option (WebKit bug 308136); use `new WebAssembly.Module`. Feature-tracking pages still list Safari as unsupported.
- **Use**: none yet (ADR-017: no generated path forwards a JS string through Rust). An engine without the builtins needs a polyfill import object.

### Rust `std` on `wasm32-unknown-unknown`

- **`std::time::Instant::now()` panics at runtime**
  - **Observed**: Calling `std::time::Instant::now()` during a frame commit causes an immediate runtime panic when booted in browser WASM (`hosts/web-shell`).
  - **Mitigation**: Commit timing is target-gated (`#[cfg(not(target_arch = "wasm32"))]` in `packages/backends/web-runtime/src/session/app.rs`); browser frame time comes from the host `rAF` timestamp.

### Homebrew `lld 23` and Objective-C class selector stubs (macOS arm64)

- **Observed**: with `-fuse-ld=…/ld64.lld` in the global `~/.cargo/config.toml`, every binary that contains Skia fails to link: `ld64.lld: error: undefined symbol: objc_msgSendClass$new$_OBJC_CLASS_$_MTLRenderPassDescriptor`, from `GrMtlGpu.o` in the prebuilt archive of `skia-bindings 0.157.0` with the features `metal` and `webp`. New Clang versions call class methods through stubs that the linker has to create. `lld` creates them since version 24 (llvm/llvm-project#238486), Apple's `ld` already does.
- **Mitigation**: link with Apple's `ld`, which is what happens without that setting. For a single run, `CCC_OVERRIDE_OPTIONS="x-fuse-ld=/opt/homebrew/opt/lld/bin/ld64.lld" FLINT_DAEMON=0 cargo …` drops the option from the link step only, so nothing else is built again.

### Xcode 27 / CoreSimulator / Swift 6.4 (`swiftlang-6.4.0.34.1`)

- **`Simulator.app` replaced by `DeviceHub.app`**
  - **Observed**: In Xcode 27, `/Applications/Xcode.app/Contents/Developer/Applications/Simulator.app` is absent (`open -a Simulator` fails with `Unable to find application named 'Simulator'`); the Simulator GUI lives at `/Applications/Xcode.app/Contents/Applications/DeviceHub.app`.
  - **Mitigation**: `cargo nv run -t ios-sim` (`packages/tools/cli/src/build/apple/ios_bundle/simctl.rs::resolve_simulator_gui_app`) checks `$DEV_DIR/Applications/Simulator.app` first, falls back to `$DEV_DIR/../Applications/DeviceHub.app`, and keeps GUI launch non-fatal so `xcrun simctl install` and `launch` always succeed.
- **`swift-frontend -O` leaks ~32 GB RAM compiling `Collection` with compile-time `2^32` `endIndex`**
  - **Observed**: Under Apple Swift 6.4 (`swiftlang-6.4.0.34.1`, macOS 27.2.0), compiling a zero-sized `Collection`/`RandomAccessCollection` whose `endIndex` is a computed constant `Int(UInt32.max) + 1` under `-O` or `-Osize` (with or without `-wmo`, even if the type is unreferenced) causes `swift-frontend` to spin at 100% CPU and consume ~32 GB RSS (8 B per element; scales linearly). Cause: SIL `ObjectOutliner.getInitialization` eagerly allocates one slot per tail element of the `alloc_ref [tail_elems $UInt8 * 4294967296]` in the specialized `_copyCollectionToContiguousArray`. Reported: swiftlang/swift#94725 (repro: `docs/research/upstream-repros/swift-collection-endindex-oom`). https://github.com/swiftlang/swift/issues/94725
  - **Mitigation**: Keep `endIndex` as a stored `let endIndex: Int` property (`packages/core/host-swift/Tests/NativeViewHostTests/BinCodec.swift`, `HugeBytes(endIndex: Int(UInt32.max) + 1)`), which drops peak `swift-frontend` RSS from ~32 GB to ~155 MB and compile time to ~1.2 s.
- **Synthesized `Equatable` warns on a `Double` field named `nan`**
  - **Observed**: For `struct S: Equatable { var nan: Double }`, the compiler-synthesized `==` compares `lhs.nan == rhs.nan`, and the comparison lint misreads it as the static `.nan` (`<unknown>:0: warning: '.nan' == '.nan' is always false`), so `-warnings-as-errors` fails the build. Generated hybrid structs synthesize `Equatable`, so a spec field `nan: f64` hits it.
  - **Mitigation**: Avoid a `Double` / `Float` field named `nan` (the Swift e2e fixture uses `not_a_number`).
- **Clang importer drops C arrays of more than 4,096 elements**
  - **Observed**: `lib/ClangImporter/ImportType.cpp` imports a C array `T a[N]` as an `N`-tuple and returns no type when `N > 4096` (SR-4548, swiftlang/swift#47125), so such a struct field silently vanishes from Swift; `T a[1]` imports as a plain `T` (a 1-tuple), and nested arrays as nested tuples that compile slowly well below the cap.
  - **Mitigation**: hybrid validation caps every `[T; N]` at 4,096 elements with all dimensions multiplied (`MAX_FIXED_ARRAY_ELEMENTS`, `packages/core/hybrid-spec/src/schema/validate/types.rs`); the generated Swift copies C arrays through `withUnsafe(Mutable)Bytes(of:)`, so the `N = 1` scalar import needs no special case.

### macOS 27 SkyLight under AddressSanitizer

- **Intermittent `global-buffer-overflow` creating an `NSWindow`**
  - **Observed**: About 1 in 8 runs of the ASan-instrumented `macos_os_modules_test` aborts inside `-[NSWindow initWithContentRect:…]`. The overflowing read is the private SkyLight's `memcpy` in `SLSCopyRegionSerializedBytes` (← `SLSSetWindowOpaqueShape` ← `SLSNewWindowWithOpaqueShape`), with no NV frame below `NvMacWindowManager openWindowWithSurfaceId:`. No public report was found (searched 2026-11-29). It is the same class as ASan false positives on OS-owned globals (google/sanitizers#274).
  - **Mitigation**: none yet. Re-run the test; do not treat it as an NV memory bug unless an NV frame appears in the stack.

### GTK 4 (`gtk4 4.24.2`)

- **`gtk_fixed_get_child_position` returns the last *allocated* offset, not the put/move position**
  - **Observed**: In GTK 4.24.2 (unchanged on main), `gtk_fixed_get_child_position` uses `gtk_widget_compute_point`, i.e. the child's allocation: it returns `(0, 0)` until the first size-allocate (e.g. headless CTest fixtures) and the old position after `gtk_fixed_move` until the next allocation. Mapping/rooting is irrelevant. The docs promise the put/move translation. Reported: GNOME/gtk#8579 (repro: `docs/research/upstream-repros/gtk-fixed-child-position-unmapped`).
  - **Mitigation**: Read child translation from `gtk_fixed_get_child_transform` + `gsk_transform_to_translate` (see `hosts/gtk-shell/tests/basic.cpp`).
  - https://gitlab.gnome.org/GNOME/gtk/-/work_items/8579
- **macOS GDK backend logs a `gdk_surface_thaw_updates` CRITICAL when a hidden toplevel is shown again**
  - **Observed**: On macOS (`gtk4 4.24.2`, unchanged on main), `gdk_macos_surface_constructed` freezes updates once, `_gdk_macos_surface_show` thaws on every unmapped -> mapped transition, and hide never re-freezes. Every show after a hide logs `gdk_surface_thaw_updates: assertion 'surface->update_freeze_count > 0' failed` (repro: `docs/research/upstream-repros/gtk-macos-reshow-thaw-updates`). Rendering is unaffected.
  - **Mitigation**: Every hide goes through `nv::gtk::hide_toplevel` (`packages/backends/gtk/WindowManager.cpp`: `NvGtkWindowManager::native_hibernate` and `hosts/gtk-shell/tests/window_manager.cpp`), which on a macOS GDK display unrealizes the hidden window after unmapping it. The next `gtk_window_present` realizes a fresh surface whose construction freeze balances the show's thaw, so no CRITICAL is logged and none is suppressed (`G_DEBUG=fatal-criticals` stays usable). Linux backends keep their surface. Remove once GTK re-freezes on hide.
- **macOS GDK backend crashes on `gdk_clipboard_set_content(cb, NULL)`**
  - **Observed**: On macOS (`gtk4 4.24.2`), calling the documented `gdk_clipboard_set_content(cb, NULL)` clear API emits `Gdk-CRITICAL` assertions (`GDK_IS_CONTENT_PROVIDER (provider)`) inside `_gdk_macos_clipboard_claim` and dereferences a `NULL` formats pointer inside `-[GdkMacosPasteboardItemDataProvider types]` (`SEGV` under ASan).
  - **Mitigation**: On `#if defined(__APPLE__)`, `packages/modules/clipboard/gtk/Core.cpp` (`GtkClipboardHost::clear`) sets an empty union provider (`gdk_content_provider_new_union(nullptr, 0)`) instead of `nullptr`, exposing zero formats/types so `hasText()` returns `false`, `readText()` returns `nullopt`, and `readTextAsync()` resolves to `(OK, nullopt)` cleanly without crashing GDK-macOS; Linux/Wayland/X11 continues calling `gdk_clipboard_set_content(cb, nullptr)`.
- **`g_main_context_invoke_full()` runs callbacks synchronously off-thread when default `GMainContext` is unowned, and `g_cancellable_cancel()` runs `GtkFileDialog` teardown synchronously on the caller's thread**
  - **Observed**: Between `g_main_context_iteration` calls (e.g. pumped hosts or tests), `g_main_context_invoke_full(g_main_context_default(), ...)` temporarily acquires the unowned default context on the calling worker thread and executes UI work off-thread. Similarly, calling `g_cancellable_cancel()` off-thread on a `GtkFileDialog` cancellable synchronously triggers `gtk_native_dialog_hide` / `gtk_file_chooser_native_quartz_hide` -> AppKit `-[NSSavePanel _reallyDoOrderWindow:]` (`SIGTRAP`) off the main thread.
  - **Mitigation**: `cxx/include/nv/os_modules/ui_dispatch_gtk.hpp` always marshals off-thread work and `cancel_g_cancellable_on_gtk_main()` via `g_idle_source_new()` + `g_source_set_priority(..., G_PRIORITY_DEFAULT)` + `g_source_attach(..., g_main_context_default())` so callbacks execute strictly on the thread iterating the default `GMainContext`.

### AppKit (macOS 14+, observed on macOS 27.2)

- **Cooperative activation: a process started from a shell cannot activate itself**
  - **Observed**: `-[NSApplication activate]` (and the deprecated `activateIgnoringOtherApps:`, now a no-op flag) in `applicationDidFinishLaunching:` leaves `NSApp.isActive == NO` and `keyWindow == nil` for `hosts/macos-shell/build/nv_macos_shell` launched from a terminal: the system only grants activation the active app yields or a user action.
  - **Mitigation**: `NvAppleContainerView` returns YES from `acceptsFirstMouse:`, so the first click on the inactive window both activates it and presses (`macos_hit_test_test`). Launching through LaunchServices (`open`) activates normally.
- **AppKit attaches its own `NSControlGestureRecognizer` to `NSTextField`s in a live window**
  - **Observed**: A non-editable label gains a recognizer it was never given once its window handles a click, so a `gestureRecognizers.count > 0` "is pressable" test made pass-through labels swallow hits.
  - **Mitigation**: Pressable views carry `NvAppleNodePressRecognizer`; pass-through views check for that class (`nv::apple::takes_node_presses`).
- **`NSTextFieldCell` pads its text by a private, alignment-dependent inset**
  - **Observed**: A borderless wrapping label lays out its text 2 pt in from each side, but 4 pt per side when the paragraph is centered (`cellSize` = text width + 4 pt left / right / natural / justified, + 8 pt centered; independent of font and size). A measurer adding a fixed 4 pt made every centered label (buttons, badges) wrap its last word or glyph onto a hidden second line: "Compac", "Dange", "en-".
  - **Mitigation**: `NvLabelCell` (`packages/backends/apple/appkit/LabelField.mm`) sizes and draws on `NvAppleTextLayout`, and selects through its own field editor on the same container and baselines, (`packages/backends/apple`), the zero-inset TextKit layout `native_paragraph_measure` and the hit test use; `macos_text_fit_test` asserts no ink outside the measured box.
- **An unbezeled `NSTextField` lays text out 2 pt inside its cell's drawing rect, and the field editor ignores `drawingRectForBounds:`**
  - **Observed**: `drawingRectForBounds:` reports no horizontal inset for a borderless, unbezeled cell, yet glyphs (drawn and edited) start 2 pt further in (the text field line fragment padding); a cell overriding `drawingRectForBounds:` draws there, but `editWithFrame:` / `selectWithFrame:` place the field editor from the frame they are given.
  - **Mitigation**: `NvInputCell` (`packages/modules/text-input/apple/MacInputField.mm`) widens the CSS content box by that padding (`kTextFieldLinePadding`) and shifts the editor's frame by its drawing rect's offset from the stock one; `macos_text_fit_test` pins drawn and edited glyphs to the CSS content box.

### TextKit / Core Animation (macOS + iOS)

- **A fixed line height puts all its leading above the glyphs**
  - **Observed**: With `minimumLineHeight == maximumLineHeight`, TextKit sets the baseline at line height minus the font's natural descent (rounded as TextKit rounds it), so text sits low in its line box; CSS 2.1 §10.8.1 splits the leading evenly. A 15 pt button label at line height 22.5 drew 2.6 pt low. `NSBaselineOffsetAttributeName` is no fix: `boundingRect` / `usedRect` shrink the line by the offset, and negative offsets are ignored.
  - **Mitigation**: `NvAppleTextLayout` is the `NSLayoutManagerDelegate` of its own stack and sets each fixed line's baseline in `layoutManager:shouldSetLineFragmentRect:…baselineOffset:` from the fonts TextKit set on that line (fallbacks included); line rects, and so the measured size, are unchanged, and drawing, hit-testing and the field-editor frame read the same layout. `macos_text_fit_test` checks every line's cap top and baseline (soft-wrapped, hard-broken, `max_lines`, mixed sizes) and hit-test-vs-ink.
- **`NSStringDrawing` and `NSLayoutManager` break justified lines differently**
  - **Observed**: At a container width equal to a justified paragraph's own measured width, `boundingRectWithSize:` keeps a line that an `NSLayoutManager` stack wraps (e.g. "WWW iii 000" at its min-content width), so a box measured with one clips text drawn with the other.
  - **Mitigation**: `attributed_text_size` measures with the very `NvAppleTextLayout` labels draw (about 1–2x the cost of `boundingRect`).
- **`cornerRadius` above half the shorter side draws nothing**
  - **Observed**: A layer whose `cornerRadius` exceeds half its shorter side renders neither background nor border in the window server (`renderInContext:` still draws it), so `radius.full` (999) pills vanished; CSS scales such radii down (Backgrounds 3 §5.5).
  - **Mitigation**: `nv::apple::apply_corner_radius` clamps to half the shorter side, on style application and on every frame change in the reconciler; `macos_shell_test` rejects oversized radii across the kitchen-sink and studio apps.

### Qt 6 (`qtbase` / `qtdeclarative 6.12`, Homebrew split kegs)

- **Software scene graph: nodes added under a plain `QSGNode` render with identity state**
  - **Observed**: `QSGSoftwareRenderableNodeUpdater::updateNodes` seeds a node added after the first frame from `m_stateMap[parent]`, which only transform / opacity / clip / root nodes record (`BasicNodeType` just recurses). A child appended later to a plain `QSGNode` therefore draws at the origin with opacity 1 and no clip (RHI renderers are unaffected).
  - **Mitigation**: Every container whose children change after attachment is an identity `QSGTransformNode` or another state node; renderables are retained and updated in place (`packages/backends/qt/SGBuilder.cpp`).
- **Software scene graph: `QSGClipNode` honours `clipRect()` only**
  - **Observed**: Non-rectangular clip geometry (rounded `overflow` clips) is ignored by the software adaptation; RHI backends stencil it.
  - **Mitigation**: None needed at runtime; `QT_QUICK_BACKEND=software` tests assert the clip node's geometry and check corner pixels on RHI backends only (`hosts/qt-shell/tests/quick/core.cpp`).
- **`QAccessible::deleteAccessibleInterface` posts `ObjectDestroyed` itself**
  - **Observed**: Posting it manually before deleting reports every removed node twice; handlers receiving it may query the interface (and its owner) synchronously, including during the owner's destructor.
  - **Mitigation**: Only delete the interface; `NvQtQuickItem::impl()` is null during teardown so node interfaces turn invalid instead of dereferencing it.
- **Split Homebrew kegs: `find_package(Qt6 COMPONENTS Quick)` fails with only `CMAKE_PREFIX_PATH`**
  - **Observed**: Qt6 resolves components next to `Qt6Config.cmake` (qtbase) only; `Qt6Quick` lives in the `qtdeclarative` keg.
  - **Mitigation**: `hosts/qt-shell/CMakeLists.txt` also appends the kegs to `QT_ADDITIONAL_PACKAGES_PREFIX_PATH`.
- **Qt Widgets clip children to their parent for painting and mouse delivery**
  - **Observed**: A `QWidget` child never paints or receives mouse events outside its parent's rect (no `overflow: visible` equivalent), so content overflowing an `overflow: visible` node is neither visible nor hittable in `NvQtWidget` (Qt Quick's host-side `pick_in`, GTK 4's `gtk_widget_do_pick` with `GTK_OVERFLOW_VISIBLE`, Windows' `NvWinVisualTree::hit_test` and Apple's `NvAppleContainerView` all follow CSS).
  - **Mitigation**: None in Qt Widgets; use the Qt Quick item for CSS-exact overflow.
- **`QT_QPA_PLATFORM=offscreen`: `QStyleHints::setColorScheme` is a no-op**
  - **Observed**: Under the `offscreen` QPA plugin (`Qt 6.12`), `QGuiApplication::styleHints()->setColorScheme(Qt::ColorScheme::Dark)` leaves `colorScheme()` at `Qt::ColorScheme::Unknown` and does not emit `colorSchemeChanged`.
  - **Mitigation**: `QtSystemEnvHost` observes both `QStyleHints::colorSchemeChanged` (for real desktop QPA plugins) and `QEvent::ApplicationPaletteChange` (`QPalette::Accent`), and `hosts/qt-shell/tests/direct_modules.cpp` tests live `QGuiApplication::setPalette` + `QStyleHints::setColorScheme` when supported by the active QPA.

### Eclipse OpenJ9 (`openj9 0.59.0` / OpenJDK 25.0.3) + Android SDK `d8` (`build-tools 36.0.0`)

- **GC stack-slot assertion (`ScavengerRootScanner.hpp:105`) during `d8` dexing**
  - **Observed**: When Eclipse OpenJ9 0.59.0 is the default `java` on `PATH` on macOS arm64, Android `build-tools/36.0.0/d8` crashes inside `ForkJoinPool` (`com/android/tools/r8/internal/n30.<init>(I)V`) with `Misaligned object` / `j9mm.479 ** ASSERTION FAILED ** at .../openj9/runtime/gc_glue_java/ScavengerRootScanner.hpp:105` and hangs for ~70s writing multi-GB core/javacore/snap dumps.
  - **Cause**: `j9localmap_LocalBitsForPC` (`runtime/stackmap/localmap.c`) always marks slot 0 of every `<init>` as an object, even after R8's `n30.<init>(I)V` legally `istore_0`s an int there; any GC in that frame scans the int. Every GC policy and `-Xint` fail; 0.59.0–0.63.0 and master affected. Reported: eclipse-openj9/openj9#25271 (repro: `docs/research/upstream-repros/openj9-d8-scavenger-assert`).
  - **Mitigation**: `cargo nv build/run -t android` (`packages/tools/cli/src/build/android/tools.rs`) detects OpenJ9 and switches `JAVA_HOME`/`PATH` to an installed HotSpot/JBR JDK (e.g., Android Studio JBR or Adoptium Temurin) before invoking `javac`/`d8`/`apksigner`/`gradlew`, and fails with a clear error when none is installed (no OpenJ9 option avoids the crash).

### iOS 27 Simulator SDK (`iPhoneSimulator27.0.sdk`, iOS 27.0 `24A434`)

- **Fatal `SIGTRAP` at launch without `UIScene` lifecycle adoption**
  - **Observed**: Apps linked against `iPhoneSimulator27.0.sdk` that still create a `UIWindow` in `UIApplicationDelegate` without `UIApplicationSceneManifest` / `UIWindowSceneDelegate` trap immediately on launch inside `UIKitCore`'s `___UIApplicationEvaluateRuntimeIssueForNoSceneLifecycleAdoption_block_invoke` (`EXC_BREAKPOINT` / `SIGTRAP`).
  - **Mitigation**: `packages/tools/cli/src/manifest_emit.rs::emit_ios_info_plist` emits `UIApplicationSceneManifest` (`NvIosSceneDelegate`) + `UILaunchScreen` into generated iOS `Info.plist` bundles, and `hosts/ios-shell/main.mm` creates the `UIWindow` via `initWithWindowScene:` inside `UIWindowSceneDelegate`'s `scene:willConnectToSession:options:`.
- **`WidgetRenderer_Default` interactive widget transition freezes on deep `_ConditionalContent` generic trees and `ProgressView(timerInterval:countsDown:)`**
  - **Observed**: On iOS 27.0 (`24A434`), two separate `WidgetRenderer_Default` interactive transition bugs leave tapped `Toggle(isOn:intent:)` / `Button(intent:)` controls visually dimmed or lagging 1 tap behind mid-blur even though `AppIntent.perform()` and `chronod` archive reloads succeed in ~120 ms: (1) recursive compile-time generic `switch` trees (`NvWidgetDepthStep` depth ≥ 4, expanding `4^N` `_ConditionalContent` branches) break transition diffing; (2) any interactive widget containing `ProgressView(timerInterval:countsDown:)` freezes/lags 1 tap behind on reload (reproduced with a single widget instance and a minimal Apple `StaticConfiguration` widget).
  - **Mitigation**: `NvWidgetNodeView` (`packages/modules/widgets/apple/Sources/NativeViewWidgetsProviderApple/Views.swift`) renders a concrete single-level `@ViewBuilder` tree with stable `ForEach` child/overlay identities (`NvWidgetChildIdentity`) and `NvWidgetLeafNodeView` (eliminating both `4^N` compile-time depth-unrolled `_ConditionalContent` fan-out and `AnyView` type erasure) while keeping `.containerBackground(for: .widget)` and `.widgetURL(_:)` concretely hoisted on `NvWidgetRootView`, attaches `.overlay` / `.privacySensitive(true)` / `.widgetAccentable(true)` only when active (`ViewModifiers.swift`), and passes `snapshotEpochS: scene.effectiveEpochS` to `NvProgressView` (`packages/modules/progress/apple/Sources/NativeViewProgressApple/View.swift`) only when `!scene.family.isLiveActivity && scene.root.hasInteractiveControls` is `true` so interactive home-screen widgets render determinate `ProgressView(value:total:)` while interactive Live Activities, non-interactive widgets, and standard apps retain live ticking `ProgressView(timerInterval:countsDown:)`.

### UIKit / Core Animation (`CAAnimation`)

- **`layer` holds the target value, not what is on screen**
  - **Observed**: During an animation, `view.layer` (the model layer) already holds the final value. A new animation whose `fromValue` is read from `view.layer` makes an interrupted animation jump to the old target and then animate from there.
  - **Mitigation**: Read `fromValue` from `view.layer.presentationLayer` (`layer.presentation()` in Swift). Fall back to `layer` when it is `nil`, which happens before the first commit. Then set the model value to the new target. This lets any animation be interrupted without a visible jump. To keep velocity across the interruption, use additive animations or a spring that carries the current velocity.

- **No public Qt blur that works under a plain `QGuiApplication`**
  - **Observed**: `QGraphicsBlurEffect` / `QGraphicsDropShadowEffect` need a `QGraphicsScene`, which segfaults without a `QApplication`, and the Qt Quick host runs embedded in `QGuiApplication` apps. `qt_blurImage` is exported from `QtGui` but no public or private header declares it. `MultiEffect` / `RectangularShadow` (`QtQuick.Effects`) are `QQuickItem`s and cannot interleave with one item's `QSGNode` tree. Measured: `QGraphicsBlurEffect` (`QualityHint`) is about Gaussian with `radius ≈ 2.1 sigma` (1.62 without the hint), and a 400×300 blur costs about 40 ms.
  - **Mitigation**: Box shadows blur through Qt SVG's `feGaussianBlur` (Qt ≥ 6.8, `QtGui` only, the SVG 1.1 three-box Gaussian in device pixels, `stdDeviation = blur / 2` exactly). Only a small rounded-rect mask is blurred, cached per style and stretched as a nine-patch (`packages/backends/qt/Shadow.cpp`).
- **Qt SVG 6.7.0 `feGaussianBlur` is off-center, and every version ignores `edgeMode`**
  - **Observed**: In 6.7.0, each of the three box passes uses the same window, `[i - d/2, i + d/2 - 1]`. For an even `d` this shifts the blur by 1.5 device pixels, and the per-pixel loop costs O(d). 6.8.0 adds a summed-area table and the spec's alternating left-biased, right-biased and centered `d + 1` windows. In every version, `edgeMode` is unused and coverage falls off toward the edges of the filter region (`qsvgfilter.cpp`).
  - **Mitigation**: `hosts/qt-shell` requires Qt 6.8; `test_symmetric_blur` pins a centered even window at blur 8. Masks keep a 3-sigma transparent margin inside the filter region.

### GCC (`x86_64-w64-mingw32-g++ 16.2.0`)

- **`-Wdangling-reference` flags a view's span accessor called on a temporary view**
  - **Observed**: `for (const NvOverlayItem& ov : tree.top_layer().overlays())` fails `-Werror`: GCC assumes the returned `std::span` may point into the temporary `TopLayerPolicy`, although it borrows the tree's storage. Known false positive class: GCC PR 109642 / PR 110358; GCC 14 added `[[gnu::no_dangling]]` for it. MSVC and Clang never warn, so only the MinGW cross-build sees it.
  - **Mitigation**: `TopLayerPolicy::overlays()` is marked `NV_BORROWS_VIEWED` (`[[gnu::no_dangling]]` where `__has_cpp_attribute` reports it; Clang rejects the unknown attribute under `-Werror`).
  - https://gcc.gnu.org/bugzilla/show_bug.cgi?id=110358
- **`#pragma once` treats a header rewritten mid-compile as a new file**
  - **Observed**: GCC identifies a `#pragma once` file by its contents plus mtime. When `nativeview-cli codegen abi` (run by a concurrent CMake configure) rewrote `DesktopMenuHybridSpec.generated.hpp` with identical bytes between two includes of one translation unit, the second include was processed again: `multiple definition of 'enum class nv::hybrid::MenuItemKind'`.
  - **Mitigation**: `nativeview-cli codegen abi` writes a generated file only when its content changed (also avoids recompiling every dependent TU per configure).

### Windows 11 + MSVC `19.51` + Cargo `1.100.0`

- **Cargo `1.100.0` per-unit `build-dir` layout + Windows 32 KiB `CreateProcessW` limit (`OS error 206`)**
  - **Observed**: Cargo `1.100.0` places `.rlib`s under `target/<profile>/build/<pkg>/<hash>/out/` instead of flat `target/<profile>/deps/`. Passing every `-L dependency=...` directory on the `rustc` command line exceeds Windows' 32,767-char `CreateProcessW` limit (`ERROR_FILENAME_EXCED_RANGE`).
  - **Mitigation**: `packages/core/codegen/tests/common/rustc.rs` scans both layouts and passes dependency flags via a `rustc @response_file`.
- **MSVC `mspdbsrv.exe` `C1090` RPC failure on concurrent Ninja `/Zi /FS` builds**
  - **Observed**: Running two independent Ninja MSVC builds concurrently in the same session can fail with `C1090` (`0x0000071A` / `0x000006BA`) when one build exits while another writes PDBs.
  - **Mitigation**: Serialize MSVC Ninja builds or use `/Z7` / `Release` without shared PDBs.
- **Direct2D effects need an `ID2D1DeviceContext`: legacy render targets reach it only through `QueryInterface`**
  - **Observed**: `ID2D1HwndRenderTarget`, `ID2D1DCRenderTarget` and WIC targets have no `CreateEffect` / `DrawImage`. On Windows 8+ they implement `ID2D1DeviceContext` through `QueryInterface`. One report on a compatibility layer (not Windows itself) has the call fail with `E_NOINTERFACE` (`Univers4craft/winlux#1085`). The `Shadow` effect's color is straight alpha, but `Flood` passes its color on unchanged, so it must already be premultiplied before it reaches `Composite`. `Composite` input 0 is the destination. The Gaussian standard deviation ends at 250 DIPs; `decode_box_shadows` seals blur at 256, which is sigma 128.
  - **Mitigation**: `paint_visual_tree_d2d` queries for `ID2D1DeviceContext` once per frame and paints no shadows without it. `test_shadow_effect_pixels` fails if the query fails. Shadow shapes are recorded into command lists by a second context on the same `ID2D1Device` (no `SetTarget` while layers are pushed). Verified live on Windows 11 at scale 2 (2026-12-17): kitchen-sink shadows, squircle shadows and the Filters card.
- **Direct2D evaluates effect graphs when the command list plays back, not when `DrawImage` is called**
  - **Observed** (Windows 11 `10.0.26300`, 2026-12-17): drawing one `ID2D1Effect` chain twice in a frame, once in the main pass and once inside a backdrop's replay command list, ends the frame with `EndDraw` → `D2DERR_INVALID_GRAPH_CONFIGURATION` (`0x8899001E`) and a blank window. Releasing or resetting an effect's input right after `DrawImage` fails the same way, because the graph is only evaluated at `EndDraw`.
  - **Mitigation**: `D2DPaintCache` keeps a small pool of effect graphs per filtered node (one per use in a frame), keeps their inputs set until after `EndDraw`, and resets them in `end_frame()`. `test_filter_under_backdrop` (`hosts/windows-shell/tests/rendering/d2d_filters.cpp`) fails without it.
- **DirectWrite: any `IDWriteTypography` on a range, even an empty one, turns off the default `kern` / `liga` / `clig` / `calt` features**
  - **Observed** (Windows 11, Segoe UI): a paragraph with an empty typography object measured 486.7 DIPs against 464.3 without it, so clamped text wrapped onto an extra line.
  - **Mitigation**: `apply_features` (`nv/windows/text_measurer.hpp`) sets no typography for runs without features and adds the four defaults (unless the run sets them) when it does. `test_run_features_keep_defaults` (`d2d_text_runs.cpp`) checks the width.
- **Windows `core.autocrlf = true` vs LF-only generated ABI drift checks**
  - **Observed**: Checking out generated `.h`/`.dart`/`.java`/`.ts` ABI bindings with CRLF on Windows trips byte-for-byte drift checks against LF generator output.
  - **Mitigation**: `packages/core/codegen/tests/{rn_spec,hybrid}.rs` and `packages/tools/cli/src/codegen.rs` normalize `\r\n` to `\n` before comparison.

### WebAssembly size toolchain (rustc nightly 2026-09-28/10-20, wasm-bindgen 0.2.130, binaryen 133, wizer 10, wasm-snip 0.4)

- **`strip = "symbols"` drops `target_features`; wasm-opt then rejects the module and build scripts silently ship unoptimized wasm**
  - **Observed**: wasm-ld `--strip-all` removes the `target_features` custom section. Since Rust 1.87 (LLVM 20) wasm32-unknown-unknown emits bulk-memory and nontrapping-fptoint by default, so `wasm-opt -Oz` fails validation (`memory.copy operations require bulk memory`, rust-lang/rust#141080); our old `build.sh` caught the failure and shipped the unoptimized file. wasm-bindgen 0.2.130 additionally warns and falls back to the non-externref JS glue (+6.5 KB raw).
  - **Mitigation**: `[profile.wasm-release] strip = "debuginfo"`; names are removed by `wasm-opt --strip-debug` after wasm-bindgen (wasm-bindgen#5205/#5382 track detection without the section).
- **binaryen `-Oz`/`-Os`/`-O2+` make brotli/gzip output larger on LLVM `-Oz` input**
  - **Observed**: raw −7 % but brotli +1.1 %, gzip +1.6 %. Culprits measured pass-by-pass: inlining-optimizing, local-cse, memory-packing, coalesce/simplify-locals, const-hoisting, and function reordering (random function order costs +4 KB brotli / +22 KB gzip). binaryen#4322 is open since 2021.
  - **Mitigation**: `hosts/web-shell/build.sh` runs an explicit compression-neutral pass list and sorts functions by size before it.
- **binaryen drops the `name` section unless `-g` is passed** — later name-based tools (function sorting, twiggy) see `$N` indices only. Run name-based rewrites before wasm-opt.
- **wasm-snip 0.4.0 cannot parse externref modules** (`failed to parse code section: found type anyref, expected i32`; its walrus is pre-reference-types). No snipping is needed any more; the size-sorted function order is an in-process pass on the binary (`packages/tools/web-pack/src/func_sort.rs`).
- **Wizer 10 cannot pre-initialize wasm-bindgen output** (`unsupported ref.null instruction`, reference types unsupported). On the raw pre-bindgen module it runs, but the heap snapshot grows the data section 96 KB → 348 KB (+61 KB brotli) and cannot remove the render code (still needed at runtime). Mitigation: Wizer step removed from `build.sh`.
- **`-Zvirtual-function-elimination` ICEs with `-Zbuild-std`** (`llvm.type.checked.load intrinsic must be lowered by the LowerTypeTests pass`, rust-lang/rust#164267, fix PR #164290). Passing it only to the final crate builds but saves just 0.3 KB brotli; not used.
- **`panic_immediate_abort` build-std feature is gone** (nightly ≥ 2025-09-24): use `-Zunstable-options -Cpanic=immediate-abort` with `-Zbuild-std` (rust-lang/rust#146317). A Cargo profile `panic = "immediate-abort"` additionally needs `-Zpanic-immediate-abort` (cargo 1.101.0-nightly 2026-10-12); `build.sh` passes the rustflag instead so stable Cargo still parses the workspace.
- **rustc ≥ 1.96 no longer passes `--allow-undefined` on wasm32-unknown-unknown**: a raw `unsafe extern "C" { fn f(..); }` import fails with `rust-lld: undefined symbol: f`. Mitigation: `#[link(wasm_import_module = "env")]` on import blocks (rust-lang/rust#149868).
- **wasm-ld keeps padded 5-byte LEB128 relocations in the final binary**: wasm-bindgen (walrus) and wasm-opt re-encode silently, so a pipeline without them is 7.4 % larger raw (+1.25 KB brotli on the counter). Mitigation: `-C link-arg=--compress-relocations` (no debuginfo) or any binaryen round trip.
- **`core::fmt` float printing and `str::parse::<f32>` cost ~30 KB of wasm** (Grisu + Dragon4, Eisel-Lemire + 10 KB pow5 table), pulled in by the style string → f32 → CSS string round trip. Mitigation: never `{}`/`{:.N}` floats or `.parse::<f32>()` in wasm-linked code; a fixed-point codec (prototype `nativeview_abi::num`, −12.7 KB br) or moving CSS formatting to JS removes both.
- **wasm-bindgen 0.2.130 leaves closure descriptor `Debug` strings in `.rodata`** of the final module (~2 KB, e.g. `Closure(Closure { owned: true, function: Function { arguments: [NamedExternref("MouseEvent")] … })`). Disappears with a raw-export boundary.
- **twiggy 0.7 `dominators`/`paths` stop at `table[0]`** for every vtable / fn-pointer reached function, hiding why fmt impls and closures are retained. Mitigation: follow `i32.const <slot>` and rodata vtable edges in `wasm-tools print` output by hand.
- **Symbol names can blame a crate that is not linked**: after fat LTO, identical monomorphisations are merged and keep the first instantiating crate's mangled name. The std built by `-Zbuild-std` makes `<[u8]>::starts_with` show up as `…14rustc_demangle` in the name section although its callers are nativeview-dioxus/nativeview-abi and no demangler code ships. Check callers before chasing such a symbol.
- **wasm-split (`0.7.x` / `0.8.0-alpha.1`) crashes under fat LTO + `codegen-units = 1`** (walrus GC assertion `!self.dead.contains(&id)`; tracked in DioxusLabs/dioxus PRs `#5668`, `#5795`, `#5991`, `#6042`), and split routes render twice under SSR hydration (discussion `#5287`). Mitigation: not adopted; lazy islands (`packages/modules/island`) load independently built ES/WASM bundles via `document.__nvHost` until upstream `wasm-split` stabilizes.

### Browsers (Chrome 13x): synchronous events inside DOM mutations

- **Removing a focused `<input>` fires `blur` synchronously, mid-mutation** (spec violation since whatwg/html#8392; Gecko/WebKit comply; tracked as crbug 41484175, fix behind the not-yet-default `OmitBlurEventOnElementRemoval` flag)
  - **Observed**: a host that dispatches DOM events into Rust immediately gets re-entered while a frame is still being applied; with `RefCell` this is a `BorrowMutError` panic (`unreachable` under immediate-abort).
  - **Mitigation**: `hosts/web-shell` uses `try_borrow_mut` so the event waits for the next pump; a JS-side CommandBuffer interpreter must queue events raised during `apply` and flush them afterwards (prototype `nv_dom.js`, branch `t3/reduce-wasm-js-boundary`).
- **CSS `anchor-scope` browser support**: Safari/WebKit and older Chromium versions lack full `anchor-scope` support for isolating CSS anchor names across multiple surfaces in one document. Mitigation: `packages/backends/web/src/document_host/scope.rs` (`write_scoped_anchor_ident`) and `packages/backends/web/src/overlay_anchor/mod.rs` namespace anchor names per surface `data-nv-scope` + node so multiple surfaces on one page never collide even without `anchor-scope`.

### Browsers without `moveBefore()`: moving an open top-layer element

- **A reorder / retag through `insertBefore()` runs the removing steps** on the moved subtree: a modal `<dialog>` leaves the top layer (keeps `open`, loses `:modal`) and an open `[popover]` is hidden. `moveBefore()` (Chrome 133+) preserves both.
  - **Mitigation**: `nativeview-backend-web` (`dom_move.rs`) uses `moveBefore()` when available, else re-syncs every plugin node of the moved subtree in Step 6 (`queue_connected_sync_subtree`).
  - **Residual (per HTML, Chrome-verified)**: that re-sync must call `showModal()` again, which runs "hide all popovers" and light-dismisses OPEN AUTO popovers elsewhere (manual popovers survive); apps observe it through the bridged target-only `toggle` close, exactly like a user light dismiss.

### Taffy (`taffy 0.17.0`)

- **`SIMPLE_FLEX_1D` mirrors one exact Taffy release**
  - **Observed**: `packages/core/layout/src/taffy_store/flex1d` re-implements `compute/flexbox.rs` for non-wrapping 1D containers with exact parity. A semver-compatible lockfile bump (0.16.0 to 0.16.1, which made a content-based cross height indefinite for item percentages and stopped treating a fit-content cross width as definite only against definite available space) silently broke the seeded differential fuzzers.
  - **Mitigation**: the workspace pins `taffy = "=0.17.0"`; a Taffy upgrade must re-diff `compute/flexbox.rs` against the kernel and keep `flex1d/tests` (`randomized`, `adversarial`, `definiteness`) green.

- **`compute_leaf_layout` drops `style.aspect_ratio` under `SizingMode::ContentSize`**
  - **Observed**: When Flexbox measures a leaf item's hypothetical cross size (`compute/flexbox.rs` passes `SizingMode::ContentSize` with `known_dimensions` populated from `flex-basis`), `compute/leaf.rs` resets `aspect_ratio` to `None`, so an empty leaf with `flex-basis` + `aspect-ratio` (and `width`/`height: auto`) collapses to `0` on the cross axis.
  - **Upstream**: DioxusLabs/taffy#804 (open; still on main `497de49`; candidate fixes #1081, #1213, #1215). Also hits `flex-grow` + `aspect-ratio`.
  - **Mitigation**: `packages/core/layout/src/taffy_store/view.rs` (`LayoutView::aspect_ratio_content_size`) transfers the single known axis through `aspect_ratio` in the empty-leaf measure function (non-text and empty `TextContent` leaves), matching Taffy's `box-sizing` semantics: border-box transfers then subtracts resolved padding + border, content-box subtracts first and transfers the content size; non-finite results fall back to 0; guarded by `taffy_store/tests.rs::empty_leaf_aspect_ratio_with_flex_basis_and_flex_grow_resolves_the_cross_axis`. (Restored after the DOD NodeStore rewrite `cc116031` dropped the original `taffy_engine.rs` workaround.)
- **A limit of one axis also narrows a set size of the other one, if there is an `aspect-ratio`**
  - **Observed**: Block, flex, grid and out-of-flow layout run `maybe_apply_aspect_ratio` on `min_size` and `max_size`, whatever the preferred size is. A box with `width: 100%`, `aspect-ratio: 2` and `max-height: 220px` in a column of 447 px is 440 px wide. Browsers leave it at 447 px, because CSS Sizing 4 carries a limit over only into an automatic size.
  - **Upstream**: DioxusLabs/taffy#1418 (open). 0.17.0 fixed the stretched cross size only (#1458).
  - **Mitigation**: `packages/core/layout/src/taffy_store/style/ratio.rs` gives the axis with a set size a maximum that no box reaches, so Taffy has nothing to fill in (a percentage for a percentage, which is no size as long as its parent has none); guarded by the tests in the same file.
  - **Residual**: a `min-*` still carries over (`width: 100px`, ratio 2, `min-height: 80px` is 160 px wide). A minimum of 0 would stop that too, and would also switch off the automatic minimum size of flex items.
- **A wrapping container that fits its contents is too narrow by its padding**
  - **Observed**: `determine_container_main_size` (`compute/flexbox.rs`) takes `max(longest line + padding and border, available space)` if there is more than one line, but the available space there is already without padding and border. A row with `max-width: 260px`, `padding: 0 4px` and lines of 250.35 and 200 px is 258 px wide, in browsers 260 px.
  - **Mitigation**: none. Give the container a width if its edge is visible.
- **No `Display::Contents`**
  - **Observed**: `taffy::Display` has only `Block`/`FlowRoot`/`Flex`/`Grid`/`None`; the low-level `LayoutPartialTree` API has no contents flattening, so a `display: contents` node laid out as a flex box.
  - **Mitigation**: `taffy_store/contents.rs` `BoxChildren` exposes Taffy a flattened child list for parents with contents children (rebuilt with inheritance on structural/`display` changes); contents nodes get a zero rect at the parent box origin, never clip (`snapshot.rs::node_clips_overflow`) or paint a box (`snapshot.rs::box_visual`), are never out of flow, are transparent to hit testing (`hit_test.rs`, hits bubble to them), never stop `mark_dirty`, and keep no hoisted or flattened list.
- **`compute_root_layout` re-runs the root positioning pass for unclaimed `position: fixed` boxes on a full cache hit**
  - **Observed**: `compute/mod.rs` clones the cached root output's `OofCandidates` (`Box<Vec>`) and re-lays out every unclaimed fixed box into fresh `hoisted`/`unclaimed` `Vec`s on every call, even when nothing changed (16 heap allocations/frame for 100 fixed toasts; scales with fixed-box count).
  - **Mitigation**: `packages/core/layout/src/taffy_store/mod.rs` tracks `layout_dirty` (set by every cache invalidation, viewport/root change, measurer swap, `invalidate_all`, reset; cleared only after a completed pass) and skips `compute_root_layout` + the rounding walk on clean frames, returning `false` per the `StoreLayoutEngine::compute_layout` self-gating contract (the single clean-frame gate; `HeadlessBackend::commit` relies on it instead of its own effect scan, which previously already spared it this cost); guarded by `packages/core/layout/tests/suite/zero_alloc/taffy_hoisted.rs` and `taffy_store/clean_frame_tests.rs`. Dirty passes still pay Taffy's per-pass scratch (~241 allocations/frame on the 1k-node `taffy_relayout_1k_hoisted` fixture).

### AccessKit (`accesskit_winit 0.34.2` / `accesskit_unix 0.24.1`)

- **`Adapter::with_event_loop_proxy` panics if the `winit::Window` is already visible**
  - **Observed**: Constructing `accesskit_winit::Adapter::with_event_loop_proxy(event_loop, &window, proxy)` on a visible window triggers an immediate `assert!(!window.is_visible())` panic.
  - **Mitigation**: `packages/backends/skia-desktop/src/host/multi_window.rs` (`build_window_attributes`) creates every OS window with `.with_visible(false)`, attaches `Adapter::with_event_loop_proxy` in `spawn_os_window`, and only then calls `window.set_visible(true)`.
- **`accesskit_unix 0.24.1` pulls `zbus 5.19` with unmaintained standalone `zvariant`/`zvariant_derive`/`zbus_names` advisories**
  - **Observed**: `cargo deny check` reports `RUSTSEC-2026-0370`, `RUSTSEC-2026-0371`, and `RUSTSEC-2026-0372` (`zvariant*`/`zbus_names` merged into `zbus 6.0.0`) with no upstream `accesskit_unix` release on `zbus 6` yet.
  - **Mitigation**: Tracked in `deny.toml` `[advisories].ignore` until `accesskit_unix` upgrades to `zbus 6`.

### Hyper HTTP/2 (`hyperium/h2 0.4.21`), WESL lexer (`logos-codegen 0.16.2`), & Wasmtime Cranelift (`gimli 0.33.0`)

- **Unconditional `fnv 1.0.7` dependency with no feature flag to disable it**
  - **Observed**: Enabling `hyper/http2` + `hyper-util/server-auto` in `packages/framework/http-hyper` pulls `h2 0.4.21`, which unconditionally depends on `fnv 1.0.7` for HPACK header hashing; `genai 0.7` (`packages/framework/ai-genai`) always enables `reqwest/http2`, reaching the same `h2 -> fnv` edge. Separately, `wesl 0.6.0` (`packages/modules/shader/compiler`, `packages/modules/shader/macros`, `packages/tools/cli`, and `packages/tools/xtask`) depends on `wgsl-parse -> logos 0.16 -> logos-derive -> logos-codegen 0.16.2`, whose proc-macro crate depends on `fnv 1.0.7` at compile time only (never linked into any runtime or `wasm32` artifact). Additionally, `wasmtime 51.0.1` (`cranelift` feature in `packages/framework/guest-wasm` and `packages/framework/companion*`) enables `wasmtime-environ/compile` and `cranelift-codegen` unwind emission, which pull `gimli 0.33.0` with the `write` feature (`dep:fnv`).
  - **Mitigation**: `packages/tools/arch-invariants/src/dag/rpc.rs` (`check_zero_fnv_crate_dep`) narrows exemptions strictly to `h2 -> fnv` on optional HTTP/2 server transport crates and the `packages/framework/ai-genai` HTTP LLM client, `logos-codegen -> fnv` on `packages/modules/shader/compiler`, `packages/modules/shader/macros`, `packages/tools/cli`, and `packages/tools/xtask`, and `gimli -> fnv` on `packages/framework/guest-wasm` and `packages/framework/companion*` ONLY when every active non-dev incoming edge into `fnv` comes exclusively from that upstream wrapper. `deny.toml` mirrors it with `{ crate = "fnv", wrappers = ["h2", "logos-codegen", "gimli"] }`.
  - **Upstream**: hyperium/h2#1022 (open) proposes replacing the HPACK FNV hasher; remove each exemption once its upstream crate drops `fnv`.

### macOS Continuity Camera (`AVCapturePhotoOutput`, macOS 27 + iOS 27.2.1 iPhone 15 Pro Max)

- **Embedded `kCGImageAuxiliaryDataTypeHDRGainMap` is unrotated and uncropped relative to the primary JPEG**
  - **Observed**: Capturing a still photo via `AVCapturePhotoOutput` (`[photo fileDataRepresentation]`) from Continuity Camera (which reports `deviceType == AVCaptureDeviceTypeExternal`, not `.continuityCamera`) produces an upright, cropped primary JPEG (`1920×1440`, `Orientation: 1`), while the appended MPF `kCGImageAuxiliaryDataTypeHDRGainMap` (`960×720`, `HDRGainMapHeadroom ≈ 4.7×`) retains the raw 90°-rotated, uncropped sensor frame. On HDR/XDR displays, Preview/Finder/Chromium composite the rotated gain map over the upright image, producing a sideways "burn-in" ghost.
  - **Mitigation**: `packages/modules/camera/apple/Sources/NativeViewCameraAppleCore/photo_exif.m` (`nv_cam_apple_sanitize_photo_data_ns`) strips `kCGImageAuxiliaryDataTypeHDRGainMap` (preserving EXIF when `preserve_exif` is enabled and taking a zero-copy fast path when no gain map is present) unconditionally on macOS (`TARGET_OS_OSX`) and whenever `!opts->enable_hdr` on iOS; covered by `testExifExtractionAndOrientationPreservingStripping` in `Core.swift`.

### Chromium Background Fetch (Chrome 159.0.8154.113)

- **`redirect: 'error'` of the request is ignored**
  - **Observed**: `registration.backgroundFetch.fetch(id, [new Request(url, { redirect: 'error', headers: { Authorization } })])` follows a `302`, also to another origin (after a CORS preflight), and sends the target every header including `Authorization`. The Fetch Standard has such a request fail at the first redirect. `responseReady` of the record then has no usable response.
  - **Mitigation**: `packages/modules/http/web/js/transfer.js` (`_fetchInBackground`) delegates only sessions using `HttpAndHttps` and the default redirect policy. Requests with any of `ORIGIN_BOUND_HEADERS` stay in the page. For delegated and reattached transfers, `background.js` (`checkResponse`) rejects observable redirects and unexpected response URLs. The redirect target may already have received custom headers such as `X-Api-Key` and the POST body.

### Chromium / Blink (`@container` size queries)

- **Lower range bounds match up to 1/64px early**
  - **Observed**: Blink compares size-feature bounds with `LayoutUnit::Epsilon()` slack ([Chromium 41299917](https://issues.chromium.org/issues/41299917), [stylex#1970](https://github.com/meta/stylex/pull/1970)): `@container (320px <= width)` matches a 319.984375px (`LayoutUnit`) content box, while `(width < 300px)` still stacks at 299.984375px (live CDP E2E, Chrome DPR 2).
  - **Mitigation**: NV emits half-open range syntax (`(Npx <= width < Mpx)`, no `.98px` dead zone) and evaluates natively with exact `min <= w < max + 1`, so Web and native agree everywhere except the sub-1/64px band below a lower bound. `hosts/web-shell/e2e/kitchen_sink/container_query.mjs` probes edges outside that band.

### `cosmic-text` (`0.19.0`)

- **`Wrap::None` drops an initial opposite-direction BiDi span (such as leading digits in RTL text)**
  - **Observed**: `ShapeLine::layout_to_buffer` routes `Wrap::None` through `layout_line` with `start_opt = None` (`src/shape.rs:2316-2325`), which turns into `SpanWordGlyphPos::ZERO` (`shape.rs:1750-1754`). When the first span's BiDi level runs opposite the paragraph direction (e.g. European digits leading a Hebrew or Arabic line such as `"12 רחוב הרצל"`, `"3 פריטים"`, or `"12 شارع"`), `shape.rs:1595-1610` and `:1945-1946` construct `(ZERO, ZERO)` and `add_to_visual_line` (`:1665`) discards it, drawing the leading digits at `0 px`.
  - **Mitigation**: `packages/core/text/src/variations/buffer.rs` (`ShapedText`) routes unconstrained (`width.is_none()`) `Wrap::None` lines whose first span runs opposite `line.shape.rtl` through `Wrap::Word`, which keeps the span and still produces a single visual line without a width bound.
